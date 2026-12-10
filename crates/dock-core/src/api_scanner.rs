use crate::error::DockResult;
use crate::models::{ApiEndpoint, ApiProbeRequest, ApiProbeResponse};
use crate::ports::ApiDiscoveryPort;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

const SKIP_API_DIRS: &[&str] = &[
    "node_modules", ".git", "target", ".next", "dist", "build", "out", ".gradle",
    ".venv", "venv", "__pycache__", "vendor", ".worktrees", ".cache", "coverage",
    "test", "tests", "__tests__",
];

type DtoFields = Vec<(String, String)>;
type DtoIndex = HashMap<String, DtoFields>;
pub type CollectedSource = (String, String, String); // (rel_path, ext, content)

static PROBE_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn http_client() -> &'static reqwest::Client {
    PROBE_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .pool_max_idle_per_host(4)
            .build()
            .expect("reqwest probe client")
    })
}

/// Multi-stack REST / OpenAPI endpoint scanner with DTO schema resolution.
#[derive(Default)]
pub struct StaticApiScanner;

impl StaticApiScanner {
    pub fn new() -> Self {
        Self
    }

    /// Analyze already-read files from a single filesystem walk (zero redundant disk I/O).
    pub fn discover_from_collected(
        &self,
        openapi_files: &[CollectedSource],
        source_files: &[CollectedSource],
    ) -> Vec<ApiEndpoint> {
        let mut dto_index: DtoIndex = HashMap::new();
        for (_, ext, raw) in source_files {
            match ext.as_str() {
                "java" | "kt" => index_java_dtos(raw, &mut dto_index),
                "ts" => index_brace_dtos(raw, false, &mut dto_index),
                "rs" => index_brace_dtos(raw, true, &mut dto_index),
                "py" => index_python_dtos(raw, &mut dto_index),
                _ => {}
            }
        }

        let mut endpoints = Vec::new();
        let mut seen: HashMap<(String, String), usize> = HashMap::new();

        for (rel, ext, raw) in source_files {
            if is_nextjs_api_file(rel) {
                parse_nextjs_route(raw, rel, &mut endpoints, &mut seen);
                continue;
            }
            match ext.as_str() {
                "java" | "kt" if raw.contains("Mapping") => {
                    parse_spring_controller(raw, rel, &dto_index, &mut endpoints, &mut seen);
                }
                "ts" | "js" | "mjs" | "cjs" => {
                    if raw.contains("@Controller") || raw.contains("@Get(") || raw.contains("@Post(") {
                        parse_nestjs_controller(raw, rel, &dto_index, &mut endpoints, &mut seen);
                    }
                    if raw.contains(".get(") || raw.contains(".post(") || raw.contains(".put(")
                        || raw.contains(".patch(") || raw.contains(".delete(") || raw.contains("/api/")
                    {
                        parse_node_routes(raw, rel, &mut endpoints, &mut seen);
                    }
                }
                "py" if raw.contains("@app.") || raw.contains("@router.") => {
                    parse_python_routes(raw, rel, &dto_index, &mut endpoints, &mut seen);
                }
                "rs" if raw.contains(".route(") || raw.contains("#[get(") || raw.contains("#[post(") => {
                    parse_rust_routes(raw, rel, &mut endpoints, &mut seen);
                }
                _ => {}
            }
        }

        for (rel, ext, raw) in openapi_files {
            parse_openapi_spec(raw, ext, rel, &mut endpoints, &mut seen);
        }

        endpoints.sort_by(|a, b| {
            a.group.cmp(&b.group).then_with(|| a.path.cmp(&b.path)).then_with(|| a.method.cmp(&b.method))
        });
        endpoints
    }
}

pub fn is_api_candidate_ext(ext: &str) -> bool {
    matches!(ext, "java" | "kt" | "ts" | "js" | "mjs" | "cjs" | "py" | "rs" | "json" | "yaml" | "yml")
}

pub fn is_openapi_candidate(rel: &str, fname_lower: &str, ext: &str) -> bool {
    matches!(ext, "json" | "yaml" | "yml")
        && (fname_lower.contains("openapi") || fname_lower.contains("swagger")
            || rel.contains("/openapi/") || rel.starts_with("contracts/"))
}

impl ApiDiscoveryPort for StaticApiScanner {
    fn discover_endpoints(&self, root: &Path) -> DockResult<Vec<ApiEndpoint>> {
        let mut openapi_files = Vec::new();
        let mut source_files = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        let mut scanned = 0usize;

        'walk: while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() { continue; }
                let path = entry.path();
                let fname = entry.file_name().to_string_lossy().to_lowercase();
                if ft.is_dir() {
                    if !fname.starts_with('.') && !SKIP_API_DIRS.contains(&fname.as_str()) {
                        stack.push(path);
                    }
                    continue;
                }
                if !ft.is_file() || fname.ends_with(".min.js") || fname.ends_with(".d.ts") { continue; }
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if !is_api_candidate_ext(&ext) { continue; }
                let Ok(meta) = entry.metadata() else { continue };
                if meta.len() > 768 * 1024 { continue; }
                scanned += 1;
                if scanned > 4500 { break 'walk; }

                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                if is_openapi_candidate(&rel, &fname, &ext) {
                    if let Ok(raw) = std::fs::read_to_string(&path) {
                        if raw.contains("paths:") || raw.contains("\"paths\"") {
                            openapi_files.push((rel, ext, raw));
                        }
                    }
                } else if !matches!(ext.as_str(), "json" | "yaml" | "yml") {
                    if let Ok(raw) = std::fs::read_to_string(&path) {
                        source_files.push((rel, ext, raw));
                    }
                }
            }
        }
        Ok(self.discover_from_collected(&openapi_files, &source_files))
    }
}

#[derive(Default)]
struct EndpointMeta {
    query_params: Vec<String>,
    request_dto: Option<String>,
    sample_body: Option<String>,
    empty_body: Option<String>,
    sample_response: Option<String>,
}

fn push_endpoint(
    out: &mut Vec<ApiEndpoint>,
    seen: &mut HashMap<(String, String), usize>,
    method: &str,
    path: String,
    group: String,
    summary: String,
    source_file: &str,
    source_line: usize,
    framework: &str,
    mut meta: EndpointMeta,
) {
    let clean_path = normalize_api_path(&path);
    let m = method.to_uppercase();
    if !matches!(m.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") { return; }

    if matches!(m.as_str(), "POST" | "PUT" | "PATCH") && (meta.sample_body.is_none() || meta.empty_body.is_none()) {
        let (lit, empty) = infer_fallback_body(&clean_path, &summary);
        meta.sample_body.get_or_insert(lit);
        meta.empty_body.get_or_insert(empty);
    }
    meta.sample_response.get_or_insert_with(|| infer_fallback_response(&m, &clean_path, &summary));

    let key = (m.clone(), clean_path.clone());
    if let Some(&idx) = seen.get(&key) {
        let ex = &mut out[idx];
        if ex.summary.is_empty() && !summary.is_empty() { ex.summary = summary; }
        if ex.query_params.is_empty() && !meta.query_params.is_empty() { ex.query_params = meta.query_params; }
        if ex.request_dto.is_none() { ex.request_dto = meta.request_dto; }
        if meta.sample_body.is_some() && (ex.sample_body.is_none() || framework == "OpenAPI") { ex.sample_body = meta.sample_body; }
        if meta.empty_body.is_some() && (ex.empty_body.is_none() || framework == "OpenAPI") { ex.empty_body = meta.empty_body; }
        if meta.sample_response.is_some() && framework == "OpenAPI" { ex.sample_response = meta.sample_response; }
        return;
    }

    let path_params = extract_path_params(&clean_path);
    seen.insert(key, out.len());
    out.push(ApiEndpoint {
        id: format!("{}:{}", m, clean_path),
        group, method: m, path: clean_path, summary,
        source_file: source_file.to_string(), source_line,
        framework: framework.to_string(), path_params,
        query_params: meta.query_params, request_dto: meta.request_dto,
        sample_body: meta.sample_body, empty_body: meta.empty_body,
        sample_response: meta.sample_response,
    });
}

// --- DTO / Schema Indexers ---

fn take_ident(s: &str) -> String {
    s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

fn index_java_dtos(raw: &str, index: &mut DtoIndex) {
    if raw.contains("record ") {
        let bytes = raw.as_bytes();
        let mut pos = 0usize;
        while let Some(rel) = raw[pos..].find("record ") {
            let start = pos + rel + 7;
            pos = start;
            if start > 7 && { let c = bytes[start - 8] as char; c.is_alphanumeric() || c == '_' } {
                continue;
            }
            let rest = &raw[start..];
            let name = take_ident(rest);
            if name.is_empty() { continue; }
            let mut after = rest[name.len()..].trim_start();
            if after.starts_with('<') {
                let Some(gt) = after.find('>') else { continue };
                after = after[gt + 1..].trim_start();
            }
            if let Some(inner) = extract_balanced_parens(after) {
                let fields = parse_java_param_list(inner);
                if !fields.is_empty() { index.entry(name).or_insert(fields); }
            }
        }
    }
    if raw.contains("class ") && raw.contains("private ") {
        let mut cur: Option<String> = None;
        let mut fields = Vec::new();
        for line in raw.lines() {
            let t = line.trim();
            if let Some(p) = t.find("class ") {
                if let Some(prev) = cur.take() {
                    if !fields.is_empty() { index.entry(prev).or_insert(std::mem::take(&mut fields)); }
                }
                let name = take_ident(&t[p + 6..]);
                let l = name.to_lowercase();
                if ["request", "dto", "response", "body", "payload", "command"].iter().any(|s| l.ends_with(s)) {
                    cur = Some(name);
                    fields.clear();
                }
            } else if cur.is_some() && t.starts_with("private ") && !t.contains("static ") && !t.contains('(') && t.ends_with(';') {
                let decl = t.trim_start_matches("private ").trim_start_matches("final ").trim_end_matches(';');
                if let Some((ty, nm)) = split_type_and_name(decl.split('=').next().unwrap_or(decl)) {
                    fields.push((nm, ty));
                }
            }
        }
        if let Some(prev) = cur {
            if !fields.is_empty() { index.entry(prev).or_insert(fields); }
        }
    }
}

/// Shared brace-block DTO indexer for TypeScript (`interface`/`type`) and Rust (`struct`).
fn index_brace_dtos(raw: &str, is_rust: bool, index: &mut DtoIndex) {
    if is_rust && (!raw.contains("struct ") || (!raw.contains("Deserialize") && !raw.contains("Serialize"))) { return; }
    if !is_rust && !raw.contains("interface ") && !raw.contains("type ") { return; }

    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let t = lines[i].trim();
        let name = if is_rust {
            t.strip_prefix("pub struct ").or_else(|| t.strip_prefix("struct "))
                .filter(|r| r.contains('{')).map(take_ident)
        } else {
            t.strip_prefix("export interface ").or_else(|| t.strip_prefix("interface "))
                .or_else(|| t.strip_prefix("export type ").or_else(|| t.strip_prefix("type ")).filter(|_| t.contains("= {")))
                .filter(|_| t.contains('{')).map(take_ident)
        };
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            let mut fields = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with('}') {
                let fl = lines[i].trim();
                if !fl.starts_with('#') && !fl.starts_with("//") {
                    if let Some((k, v)) = fl.split_once(':') {
                        let key = k.trim().trim_end_matches('?').trim_start_matches("readonly ").trim_start_matches("pub ").trim();
                        let val = v.trim().trim_end_matches([';', ',']).trim();
                        if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_') && !val.is_empty() {
                            fields.push((key.to_string(), val.to_string()));
                        }
                    }
                }
                i += 1;
            }
            if !fields.is_empty() { index.entry(name).or_insert(fields); }
        }
        i += 1;
    }
}

fn index_python_dtos(raw: &str, index: &mut DtoIndex) {
    if !raw.contains("BaseModel") && !raw.contains("@dataclass") { return; }
    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let t = lines[i].trim();
        if let Some(rest) = t.strip_prefix("class ") {
            if rest.contains("BaseModel") || (i > 0 && lines[i - 1].contains("@dataclass")) {
                let name = take_ident(rest);
                let mut fields = Vec::new();
                i += 1;
                while i < lines.len() && (lines[i].starts_with([' ', '\t']) || lines[i].trim().is_empty()) {
                    let fl = lines[i].trim();
                    if !fl.starts_with(['#']) && !fl.starts_with("def ") && !fl.starts_with("class ") {
                        if let Some((k, v)) = fl.split_once(':') {
                            let key = k.trim();
                            let ty = v.split('=').next().unwrap_or(v).trim();
                            if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_') {
                                fields.push((key.to_string(), ty.to_string()));
                            }
                        }
                    }
                    i += 1;
                }
                if !name.is_empty() && !fields.is_empty() { index.entry(name).or_insert(fields); }
                continue;
            }
        }
        i += 1;
    }
}

fn extract_balanced_parens(s: &str) -> Option<&str> {
    if !s.starts_with('(') { return None; }
    let mut depth = 0i32;
    for (i, b) in s.bytes().enumerate() {
        if b == b'(' { depth += 1; } else if b == b')' { depth -= 1; if depth == 0 { return Some(&s[1..i]); } }
    }
    None
}

fn parse_java_param_list(inner: &str) -> DtoFields {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let (mut p, mut a) = (0i32, 0i32);
    for ch in inner.chars() {
        match ch {
            '(' => { p += 1; cur.push(ch); }
            ')' => { p -= 1; cur.push(ch); }
            '<' => { a += 1; cur.push(ch); }
            '>' => { a -= 1; cur.push(ch); }
            ',' if p == 0 && a == 0 => {
                if let Some((ty, nm)) = split_type_and_name(&strip_java_annotations(&cur)) { fields.push((nm, ty)); }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if let Some((ty, nm)) = split_type_and_name(&strip_java_annotations(&cur)) { fields.push((nm, ty)); }
    fields
}

fn strip_java_annotations(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '@' {
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '.')) { i += 1; }
            while i < chars.len() && chars[i].is_whitespace() { i += 1; }
            if i < chars.len() && chars[i] == '(' {
                let mut d = 1i32;
                i += 1;
                while i < chars.len() && d > 0 {
                    if chars[i] == '(' { d += 1; } else if chars[i] == ')' { d -= 1; }
                    i += 1;
                }
            }
            out.push(' ');
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn split_type_and_name(s: &str) -> Option<(String, String)> {
    let c = s.trim();
    let ws = c.rfind(char::is_whitespace)?;
    let (ty, nm) = (c[..ws].trim(), c[ws + 1..].trim());
    if nm.is_empty() || ty.is_empty() || !nm.chars().all(|ch| ch.is_alphanumeric() || ch == '_') { return None; }
    let ty = ty.trim_start_matches("final ").trim_start_matches("val ").trim_start_matches("var ").trim();
    Some((ty.to_string(), nm.to_string()))
}

// --- JSON Example & Empty Template Generators ---

fn simple_type_name(ty: &str) -> String {
    let base = ty.trim().trim_end_matches(['?']).trim_end_matches("[]").split('<').next().unwrap_or(ty).trim();
    base.rsplit('.').next().unwrap_or(base).trim().to_string()
}

fn unwrap_list_inner(ty: &str) -> Option<String> {
    let t = ty.trim();
    if let Some(b) = t.strip_suffix("[]") { return Some(b.trim().to_string()); }
    for p in ["List<", "Set<", "Collection<", "Array<", "Vec<", "list[", "Optional<List<"] {
        if let Some(r) = t.strip_prefix(p) { return Some(r.trim_end_matches(['>', ']']).trim().to_string()); }
    }
    None
}

fn unwrap_optional(ty: &str) -> String {
    let t = ty.trim().trim_end_matches('?');
    for p in ["Optional<", "Option<", "Optional["] {
        if let Some(r) = t.strip_prefix(p) { return r.trim_end_matches(['>', ']']).trim().to_string(); }
    }
    t.split('|').next().unwrap_or(t).trim().to_string()
}

fn build_dto_json_pair(dto_name: &str, index: &DtoIndex) -> Option<(String, String)> {
    let clean = simple_type_name(dto_name);
    if !index.contains_key(&clean) { return None; }
    Some((
        serde_json::to_string_pretty(&synth_dto(&clean, index, true, 0)).unwrap_or_default(),
        serde_json::to_string_pretty(&synth_dto(&clean, index, false, 0)).unwrap_or_default(),
    ))
}

fn synth_dto(name: &str, index: &DtoIndex, literal: bool, depth: usize) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    if depth < 3 {
        if let Some(fields) = index.get(name) {
            for (fname, ftype) in fields {
                map.insert(fname.clone(), synth_field(fname, ftype, index, literal, depth + 1));
            }
        }
    }
    serde_json::Value::Object(map)
}

fn synth_field(fname: &str, raw_ty: &str, index: &DtoIndex, literal: bool, depth: usize) -> serde_json::Value {
    let unwrapped = unwrap_optional(raw_ty);
    if let Some(elem) = unwrap_list_inner(&unwrapped) {
        let es = simple_type_name(&elem);
        if index.contains_key(&es) && depth < 3 {
            return serde_json::Value::Array(vec![synth_dto(&es, index, literal, depth + 1)]);
        }
        return if literal { serde_json::Value::Array(vec![synth_scalar(fname, &es, true)]) } else { serde_json::json!([]) };
    }
    let s = simple_type_name(&unwrapped);
    if index.contains_key(&s) && depth < 3 { return synth_dto(&s, index, literal, depth + 1); }
    synth_scalar(fname, &s, literal)
}

fn synth_scalar(field_name: &str, simple_ty: &str, literal: bool) -> serde_json::Value {
    let (ty_l, fn_l) = (simple_ty.to_lowercase(), field_name.to_lowercase());
    if matches!(ty_l.as_str(), "boolean" | "bool") { return serde_json::Value::Bool(literal); }
    if matches!(ty_l.as_str(), "int" | "integer" | "long" | "short" | "byte" | "i32" | "i64" | "u32" | "u64" | "usize") {
        let n = if !literal { 0 } else if fn_l.contains("limit") || fn_l.contains("size") { 20 }
            else if fn_l.contains("expires") || fn_l.contains("ttl") { 3600 }
            else if fn_l.contains("port") { 8080 } else { 1 };
        return serde_json::json!(n);
    }
    if matches!(ty_l.as_str(), "double" | "float" | "bigdecimal" | "number" | "f32" | "f64") {
        return if literal { serde_json::json!(19.99) } else { serde_json::json!(0) };
    }
    if ty_l.contains("map") || matches!(ty_l.as_str(), "jsonnode" | "object" | "record") {
        return if literal { serde_json::json!({ "key": "value" }) } else { serde_json::json!({}) };
    }
    if !literal { return serde_json::Value::String(String::new()); }

    const RULES: &[(&[&str], &str)] = &[
        (&["birthdate"], "1998-06-15"),
        (&["timestamp", "datetime"], "2026-01-15T12:00:00Z"),
        (&["email"], "dev@example.com"),
        (&["password"], "StrongPass123!"),
        (&["token"], "tok_example_9f8a7b6c5d4e3f2a"),
        (&["username"], "demo_dev"),
        (&["displayname"], "Ranway Demo"),
        (&["url", "uri"], "https://example.com"),
        (&["placement"], "homepage_hero"),
        (&["code"], "CODE_2026"),
        (&["version"], "2026-01"),
        (&["status"], "ACTIVE"),
        (&["title"], "Example Title"),
        (&["desc", "summary", "bio"], "Sample description payload"),
        (&["event"], "page_view"),
    ];
    let sample = if ty_l == "localdate" || fn_l.ends_with("date") { "1998-06-15".to_string() }
        else if ty_l == "instant" || fn_l == "ts" || fn_l.ends_with("at") { "2026-01-15T12:00:00Z".to_string() }
        else if ty_l == "uuid" || fn_l == "id" || fn_l.ends_with("id") { "01948a2b-7c3d-7e10-9f4a-123456789abc".to_string() }
        else if fn_l == "login" { "dev@example.com".to_string() }
        else if fn_l == "handle" { "demo_dev".to_string() }
        else if fn_l == "name" { "Ranway Demo".to_string() }
        else if fn_l == "locale" { "es-ES".to_string() }
        else if fn_l == "country" { "ES".to_string() }
        else if fn_l == "path" { "/v1/items/demo".to_string() }
        else if fn_l == "kind" || fn_l == "type" { "page_view".to_string() }
        else if let Some((_, val)) = RULES.iter().find(|(keys, _)| keys.iter().any(|k| fn_l.contains(k))) {
            (*val).to_string()
        } else {
            format!("example_{}", field_name)
        };
    serde_json::Value::String(sample)
}

fn infer_fallback_body(path: &str, summary: &str) -> (String, String) {
    let ctx = format!("{} {}", path, summary).to_lowercase();
    let (lit, empty) = if ctx.contains("login") || ctx.contains("signin") {
        (serde_json::json!({ "email": "dev@example.com", "password": "StrongPass123!" }), serde_json::json!({ "email": "", "password": "" }))
    } else if ctx.contains("register") || ctx.contains("signup") {
        (serde_json::json!({ "email": "dev@example.com", "password": "StrongPass123!", "name": "Ranway User" }), serde_json::json!({ "email": "", "password": "", "name": "" }))
    } else if ctx.contains("confirm") || ctx.contains("verify") || ctx.contains("token") || ctx.contains("refresh") {
        (serde_json::json!({ "token": "tok_example_9f8a7b6c5d4e3f2a" }), serde_json::json!({ "token": "" }))
    } else if ctx.contains("event") || ctx.contains("analytics") {
        (serde_json::json!({ "events": [{ "kind": "page_view", "ts": "2026-01-15T12:00:00Z", "path": "/" }] }), serde_json::json!({ "events": [{ "kind": "", "ts": "", "path": "" }] }))
    } else {
        (serde_json::json!({ "name": "Example Item", "description": "Sample payload", "enabled": true }), serde_json::json!({ "name": "", "description": "", "enabled": false }))
    };
    (serde_json::to_string_pretty(&lit).unwrap_or_default(), serde_json::to_string_pretty(&empty).unwrap_or_default())
}

fn infer_fallback_response(method: &str, path: &str, summary: &str) -> String {
    let val = if method == "DELETE" {
        serde_json::json!({ "deleted": true, "path": path })
    } else if path.contains('{') || matches!(method, "POST" | "PUT" | "PATCH") {
        serde_json::json!({ "id": "01948a2b-7c3d-7e10-9f4a-123456789abc", "status": "OK", "operation": if summary.is_empty() { path } else { summary } })
    } else {
        serde_json::json!({ "items": [{ "id": "01948a2b-7c3d-7e10-9f4a-123456789abc", "name": "Example Item" }], "total": 1 })
    };
    serde_json::to_string_pretty(&val).unwrap_or_default()
}

// --- OpenAPI / Swagger Spec Parser ---

fn parse_openapi_spec(raw: &str, ext: &str, rel: &str, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let doc: Option<serde_json::Value> = if ext == "json" {
        serde_json::from_str(raw).ok()
    } else {
        serde_yaml::from_str::<serde_yaml::Value>(raw).ok().and_then(|y| serde_json::to_value(y).ok())
    };
    let Some(doc) = doc else { return };
    let Some(paths) = doc.get("paths").and_then(|v| v.as_object()) else { return };

    for (route, methods_val) in paths {
        let Some(methods_obj) = methods_val.as_object() else { continue };
        for (method, op) in methods_obj {
            let m = method.to_uppercase();
            if !matches!(m.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") { continue; }
            let summary = op.get("summary").or_else(|| op.get("operationId")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let group = op.get("tags").and_then(|v| v.as_array()).and_then(|a| a.first()).and_then(|v| v.as_str())
                .map(str::to_string).unwrap_or_else(|| group_from_path(route));
            let mut meta = EndpointMeta::default();

            if let Some(params) = op.get("parameters").and_then(|v| v.as_array()) {
                for p in params {
                    let r = resolve_ref(&doc, p);
                    if r.get("in").and_then(|v| v.as_str()) == Some("query") {
                        if let Some(n) = r.get("name").and_then(|v| v.as_str()) { meta.query_params.push(n.to_string()); }
                    }
                }
            }
            if let Some(rb) = op.get("requestBody").map(|n| resolve_ref(&doc, n)) {
                if let Some(jm) = rb.get("content").and_then(|c| c.get("application/json")) {
                    if let Some(sc) = jm.get("schema") {
                        meta.request_dto = sc.get("$ref").and_then(|v| v.as_str()).and_then(|r| r.rsplit('/').next()).map(str::to_string);
                        let lit = jm.get("example").cloned().unwrap_or_else(|| synth_openapi(&doc, sc, true, 0));
                        let emp = synth_openapi(&doc, sc, false, 0);
                        meta.sample_body = Some(serde_json::to_string_pretty(&lit).unwrap_or_default());
                        meta.empty_body = Some(serde_json::to_string_pretty(&emp).unwrap_or_default());
                    }
                }
            }
            if let Some(resps) = op.get("responses").and_then(|v| v.as_object()) {
                for code in ["200", "201", "202"] {
                    if let Some(jm) = resps.get(code).map(|n| resolve_ref(&doc, n)).and_then(|r| r.get("content")).and_then(|c| c.get("application/json")) {
                        if let Some(sc) = jm.get("schema") {
                            let v = jm.get("example").cloned().unwrap_or_else(|| synth_openapi(&doc, sc, true, 0));
                            meta.sample_response = Some(serde_json::to_string_pretty(&v).unwrap_or_default());
                            break;
                        }
                    }
                }
            }
            push_endpoint(out, seen, &m, route.clone(), group, summary, rel, 1, "OpenAPI", meta);
        }
    }
}

fn resolve_ref<'a>(doc: &'a serde_json::Value, node: &'a serde_json::Value) -> &'a serde_json::Value {
    node.get("$ref").and_then(|v| v.as_str()).and_then(|r| r.strip_prefix('#')).and_then(|p| doc.pointer(p)).unwrap_or(node)
}

fn synth_openapi(doc: &serde_json::Value, schema: &serde_json::Value, literal: bool, depth: usize) -> serde_json::Value {
    if depth >= 4 { return serde_json::json!({}); }
    let r = resolve_ref(doc, schema);
    if literal {
        if let Some(v) = r.get("example").or_else(|| r.get("default")) { return v.clone(); }
    }
    if let Some(all_of) = r.get("allOf").and_then(|v| v.as_array()) {
        let mut merged = serde_json::Map::new();
        for sub in all_of {
            if let serde_json::Value::Object(m) = synth_openapi(doc, sub, literal, depth + 1) { merged.extend(m); }
        }
        return serde_json::Value::Object(merged);
    }
    let ty = r.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if ty == "array" || r.get("items").is_some() {
        return r.get("items").map(|it| serde_json::Value::Array(vec![synth_openapi(doc, it, literal, depth + 1)])).unwrap_or_else(|| serde_json::json!([]));
    }
    if let Some(props) = r.get("properties").and_then(|v| v.as_object()) {
        let mut map = serde_json::Map::new();
        for (k, ps) in props {
            let rp = resolve_ref(doc, ps);
            let val = if rp.get("properties").is_some() || rp.get("items").is_some() || rp.get("allOf").is_some() || ps.get("$ref").is_some() {
                synth_openapi(doc, ps, literal, depth + 1)
            } else if literal && rp.get("example").is_some() {
                rp["example"].clone()
            } else if literal && rp.get("enum").and_then(|v| v.as_array()).and_then(|a| a.first()).is_some() {
                rp["enum"][0].clone()
            } else {
                synth_scalar(k, rp.get("type").and_then(|v| v.as_str()).unwrap_or("string"), literal)
            };
            map.insert(k.clone(), val);
        }
        return serde_json::Value::Object(map);
    }
    synth_scalar("value", if ty.is_empty() { "string" } else { ty }, literal)
}

// --- Multi-Stack Route Parsers ---

fn parse_spring_controller(raw: &str, rel: &str, dto_index: &DtoIndex, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let (mut prefix, mut class_seen, group) = (String::new(), false, file_stem_group(rel));
    let lines: Vec<&str> = raw.lines().collect();
    const MAPS: &[(&str, &str)] = &[
        ("@GetMapping", "GET"), ("@PostMapping", "POST"), ("@PutMapping", "PUT"),
        ("@PatchMapping", "PATCH"), ("@DeleteMapping", "DELETE"),
    ];
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if !class_seen && ["public class ", "class ", "public interface ", "final class "].iter().any(|p| t.starts_with(p)) {
            class_seen = true;
        }
        if !class_seen && t.contains("@RequestMapping") {
            if let Some(p) = extract_first_quoted(t) { prefix = p; }
            continue;
        }
        let method = MAPS.iter().find(|(ann, _)| t.contains(ann)).map(|(_, m)| *m).or_else(|| {
            (class_seen && t.contains("@RequestMapping")).then(|| {
                ["POST", "PUT", "PATCH", "DELETE"].into_iter().find(|m| t.contains(m)).unwrap_or("GET")
            })
        });
        let Some(method) = method else { continue };

        let sig = collect_java_sig(&lines, idx + 1);
        let summary = sig.find('(').and_then(|p| sig[..p].split_whitespace().last()).unwrap_or("").to_string();
        let mut meta = EndpointMeta { query_params: extract_spring_query_params(&sig), ..Default::default() };
        if let Some(dto_ty) = extract_spring_request_body_type(&sig) {
            meta.request_dto = Some(dto_ty.clone());
            if let Some((lit, emp)) = build_dto_json_pair(&dto_ty, dto_index) {
                meta.sample_body = Some(lit);
                meta.empty_body = Some(emp);
            }
        }
        if let Some(ret_ty) = extract_java_return_dto(&sig) {
            if let Some((lit_resp, _)) = build_dto_json_pair(&ret_ty, dto_index) { meta.sample_response = Some(lit_resp); }
        }
        push_endpoint(out, seen, method, join_paths(&prefix, &extract_first_quoted(t).unwrap_or_default()),
            group.clone(), summary, rel, idx + 1, "Spring Boot", meta);
    }
}

fn collect_java_sig(lines: &[&str], start: usize) -> String {
    let mut buf = String::new();
    for line in lines.iter().skip(start).take(10) {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || (t.starts_with('@') && !buf.contains('(')) { continue; }
        buf.push(' ');
        buf.push_str(t);
        if t.contains('{') || t.ends_with(';') { break; }
    }
    buf
}

fn extract_spring_request_body_type(sig: &str) -> Option<String> {
    let mut after = sig[sig.find("@RequestBody")? + 12..].trim_start();
    if after.starts_with('(') { after = after[after.find(')')? + 1..].trim_start(); }
    let clean = strip_java_annotations(after);
    let (ty, _) = split_type_and_name(&clean[..clean.find([',', ')']).unwrap_or(clean.len())])?;
    Some(simple_type_name(&ty))
}

fn extract_spring_query_params(sig: &str) -> Vec<String> {
    let mut params = Vec::new();
    let mut pos = 0;
    while let Some(rel) = sig[pos..].find("@RequestParam") {
        let start = pos + rel + 13;
        pos = start;
        let after = sig[start..].trim_start();
        if let Some(inner) = extract_balanced_parens(after) {
            let t = inner.trim();
            let explicit = if t.starts_with(['"', '\'']) { extract_first_quoted(t) }
                else { t.find("name").or_else(|| t.find("value")).filter(|&p| !t[p..].starts_with("defaultValue")).and_then(|p| extract_first_quoted(&t[p..])) };
            if let Some(q) = explicit.filter(|q| !q.is_empty()) {
                if !params.contains(&q) { params.push(q); }
                continue;
            }
        }
        let rest = if after.starts_with('(') { after.find(')').map(|c| &after[c + 1..]).unwrap_or(after) } else { after };
        let clean = strip_java_annotations(rest);
        if let Some((_, nm)) = split_type_and_name(&clean[..clean.find([',', ')']).unwrap_or(clean.len())]) {
            if !params.contains(&nm) { params.push(nm); }
        }
    }
    params
}

fn extract_java_return_dto(sig: &str) -> Option<String> {
    let tokens: Vec<&str> = sig[..sig.find('(')?].split_whitespace().collect();
    if tokens.len() < 2 { return None; }
    let ret = tokens[tokens.len() - 2];
    if matches!(ret, "void" | "Void" | "String") { return None; }
    for w in ["ResponseEntity<", "List<", "Page<"] {
        if let Some(inner) = ret.strip_prefix(w) { return Some(simple_type_name(inner.trim_end_matches('>'))); }
    }
    Some(simple_type_name(ret))
}

fn is_nextjs_api_file(rel: &str) -> bool {
    (rel.contains("/api/") || rel.starts_with("api/"))
        && (rel.ends_with("/route.ts") || rel.ends_with("/route.js") || rel.contains("pages/api/"))
}

fn parse_nextjs_route(raw: &str, rel: &str, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let tail = rel.split_once("/api/").map(|(_, t)| t).or_else(|| rel.strip_prefix("api/")).unwrap_or(rel);
    let trimmed = tail.trim_end_matches("/route.ts").trim_end_matches("/route.js")
        .trim_end_matches(".ts").trim_end_matches(".js").trim_end_matches("/index");
    let api_path = format!("/api/{}", trimmed.replace('[', "{").replace(']', "}").trim_start_matches('/'));
    let group = group_from_path(&api_path);
    let mut found = false;
    for (idx, line) in raw.lines().enumerate() {
        for m in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
            if line.contains(&format!("export async function {}", m))
                || line.contains(&format!("export function {}", m))
                || line.contains(&format!("export const {}", m))
            {
                found = true;
                push_endpoint(out, seen, m, api_path.clone(), group.clone(), format!("Next.js {} handler", m), rel, idx + 1, "Next.js", EndpointMeta::default());
            }
        }
    }
    if !found && rel.contains("pages/api/") {
        push_endpoint(out, seen, "GET", api_path, group, "Next.js Pages API handler".into(), rel, 1, "Next.js", EndpointMeta::default());
    }
}

fn parse_nestjs_controller(raw: &str, rel: &str, dto_index: &DtoIndex, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let (mut prefix, group) = (String::new(), file_stem_group(rel));
    let lines: Vec<&str> = raw.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.contains("@Controller(") { prefix = extract_first_quoted(t).unwrap_or_default(); }
        for (dec, m) in [("@Get(", "GET"), ("@Post(", "POST"), ("@Put(", "PUT"), ("@Patch(", "PATCH"), ("@Delete(", "DELETE")] {
            if t.contains(dec) {
                let mut meta = EndpointMeta::default();
                let sig = lines.iter().skip(idx + 1).take(4).copied().collect::<Vec<_>>().join(" ");
                if let Some(colon) = sig.find("@Body(").and_then(|b| sig[b..].find(':').map(|c| b + c + 1)) {
                    let ty = take_ident(sig[colon..].trim_start());
                    if let Some((lit, emp)) = build_dto_json_pair(&ty, dto_index) {
                        meta.request_dto = Some(ty); meta.sample_body = Some(lit); meta.empty_body = Some(emp);
                    }
                }
                push_endpoint(out, seen, m, join_paths(&prefix, &extract_first_quoted(t).unwrap_or_default()),
                    group.clone(), find_next_method_name(&lines, idx + 1).unwrap_or_default(), rel, idx + 1, "NestJS", meta);
            }
        }
    }
}

fn parse_node_routes(raw: &str, rel: &str, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let group = file_stem_group(rel);
    for (idx, line) in raw.lines().enumerate() {
        let t = line.trim();
        for (pat, m) in [(".get(", "GET"), (".post(", "POST"), (".put(", "PUT"), (".patch(", "PATCH"), (".delete(", "DELETE")] {
            if let Some(route) = t.find(pat).and_then(|p| extract_first_quoted(&t[p + pat.len()..])) {
                if route.starts_with('/') && route.len() < 120 {
                    push_endpoint(out, seen, m, route, group.clone(), String::new(), rel, idx + 1, "Node / Express", EndpointMeta::default());
                }
            }
        }
        if (t.contains("pathname === ") || t.contains("url === ") || t.contains("pathname.startsWith(")) && t.contains("/api/") {
            if let Some(route) = extract_first_quoted(t).filter(|r| r.starts_with("/api/")) {
                let m = ["POST", "DELETE", "PUT"].into_iter().find(|m| t.contains(m)).unwrap_or("GET");
                push_endpoint(out, seen, m, route, group.clone(), "Node HTTP handler".into(), rel, idx + 1, "Node HTTP", EndpointMeta::default());
            }
        }
    }
}

fn parse_python_routes(raw: &str, rel: &str, dto_index: &DtoIndex, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let group = file_stem_group(rel);
    let lines: Vec<&str> = raw.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if !t.starts_with('@') { continue; }
        for (pat, m) in [(".get(", "GET"), (".post(", "POST"), (".put(", "PUT"), (".patch(", "PATCH"), (".delete(", "DELETE"), (".route(", "GET")] {
            if t.contains(pat) {
                if let Some(route) = extract_first_quoted(t).filter(|r| r.starts_with('/')) {
                    let mut meta = EndpointMeta::default();
                    if let Some(def) = lines.get(idx + 1) {
                        for seg in def.split(',') {
                            if let Some((_, ty_raw)) = seg.split_once(':') {
                                let ty = simple_type_name(ty_raw.split([')', '=']).next().unwrap_or(ty_raw));
                                if let Some((lit, emp)) = build_dto_json_pair(&ty, dto_index) {
                                    meta.request_dto = Some(ty); meta.sample_body = Some(lit); meta.empty_body = Some(emp);
                                    break;
                                }
                            }
                        }
                    }
                    push_endpoint(out, seen, m, route, group.clone(), find_next_method_name(&lines, idx + 1).unwrap_or_default(), rel, idx + 1, "FastAPI / Flask", meta);
                }
            }
        }
    }
}

fn parse_rust_routes(raw: &str, rel: &str, out: &mut Vec<ApiEndpoint>, seen: &mut HashMap<(String, String), usize>) {
    let group = file_stem_group(rel);
    for (idx, line) in raw.lines().enumerate() {
        let t = line.trim();
        if t.contains(".route(") {
            if let Some(route) = extract_first_quoted(t).filter(|r| r.starts_with('/')) {
                let m = [("post(", "POST"), ("put(", "PUT"), ("delete(", "DELETE"), ("patch(", "PATCH")]
                    .into_iter().find(|(k, _)| t.contains(k)).map(|(_, m)| m).unwrap_or("GET");
                push_endpoint(out, seen, m, route, group.clone(), String::new(), rel, idx + 1, "Rust Axum", EndpointMeta::default());
            }
        }
        for (attr, m) in [("#[get(", "GET"), ("#[post(", "POST"), ("#[put(", "PUT"), ("#[patch(", "PATCH"), ("#[delete(", "DELETE")] {
            if t.starts_with(attr) {
                if let Some(route) = extract_first_quoted(t) {
                    push_endpoint(out, seen, m, route, group.clone(), String::new(), rel, idx + 1, "Rust Actix", EndpointMeta::default());
                }
            }
        }
    }
}

fn extract_first_quoted(s: &str) -> Option<String> {
    for q in ['"', '\''] {
        if let Some(st) = s.find(q) {
            if let Some(en) = s[st + 1..].find(q) { return Some(s[st + 1..st + 1 + en].to_string()); }
        }
    }
    None
}

fn find_next_method_name(lines: &[&str], start: usize) -> Option<String> {
    for line in lines.iter().skip(start).take(5) {
        let t = line.trim();
        if t.is_empty() || t.starts_with(['@']) || t.starts_with("//") { continue; }
        if let Some(p) = t.find('(') {
            if let Some(nm) = t[..p].split_whitespace().last() { return Some(nm.trim_start_matches("async ").to_string()); }
        }
    }
    None
}

fn join_paths(prefix: &str, sub: &str) -> String {
    let (p, s) = (prefix.trim().trim_end_matches('/'), sub.trim().trim_start_matches('/'));
    if p.is_empty() { format!("/{}", s) } else if s.is_empty() { p.to_string() } else { format!("{}/{}", p, s) }
}

fn normalize_api_path(p: &str) -> String {
    let mut s = p.trim().to_string();
    if !s.starts_with('/') { s.insert(0, '/'); }
    while s.contains("//") { s = s.replace("//", "/"); }
    if s.len() > 1 && s.ends_with('/') { s.pop(); }
    s
}

fn extract_path_params(path: &str) -> Vec<String> {
    path.split('/').filter_map(|seg| {
        seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')).or_else(|| seg.strip_prefix(':'))
            .filter(|s| !s.is_empty()).map(str::to_string)
    }).collect()
}

fn file_stem_group(rel: &str) -> String {
    Path::new(rel).file_stem().and_then(|s| s.to_str()).unwrap_or("api").to_string()
}

fn group_from_path(path: &str) -> String {
    path.split('/').find(|s| !s.is_empty() && *s != "api" && !s.starts_with('v')).unwrap_or("api").to_string()
}

/// Built-in Swagger/OpenAPI endpoint catalog describing DevDock's own local REST API.
pub fn devdock_platform_endpoints() -> Vec<ApiEndpoint> {
    const DEFS: &[(&str, &str, &str, &str)] = &[
        ("platform.health", "/_devdock/api/status", "Live CPU, RAM, GPU/VRAM, and running services snapshot",
         "{\n  \"telemetry\": { \"global_cpu_percent\": 18.4, \"used_ram_mb\": 19800, \"gpu_util_percent\": 3.0, \"running_projects\": 4 }\n}"),
        ("platform.projects", "/_devdock/api/projects", "List all linked projects, services, and database bindings",
         "[\n  { \"id\": \"...\", \"name\": \"acme-monorepo\", \"category\": \"monorepo\", \"services\": [] }\n]"),
        ("platform.projects", "/_devdock/api/projects/{id}", "Get full configuration and live state of a project",
         "{\n  \"id\": \"...\", \"name\": \"sample-api\", \"root_path\": \"C:\\\\Projects\\\\sample-api\", \"services\": []\n}"),
        ("platform.projects", "/_devdock/api/projects/{id}/inspect", "Run deep filesystem, LOC, 3D topology, and REST API analysis",
         "{\n  \"project_name\": \"sample-api\", \"source_files\": 272, \"code_lines\": 18773, \"total_bytes\": 144014040\n}"),
        ("platform.extensions", "/_devdock/api/extensions", "List installed Ranway built-in and custom extensions",
         "[\n  { \"id\": \"project-inspector\", \"name\": \"Project Inspector (Files, 3D & API)\", \"enabled\": true }\n]"),
        ("platform.network", "/_devdock/api/ports", "List all active listening TCP ports on Windows",
         "[\n  { \"port\": 3000, \"pid\": 12345, \"process_name\": \"node.exe\", \"managed_by_devdock\": false }\n]"),
        ("platform.openapi", "/_devdock/api/openapi.json", "Download OpenAPI 3.0 specification for Ranway Platform API",
         "{\n  \"openapi\": \"3.0.3\", \"info\": { \"title\": \"Ranway Local Platform REST API\", \"version\": \"0.1.0\" }\n}"),
    ];
    DEFS.iter().map(|(group, path, summary, resp)| ApiEndpoint {
        id: format!("GET:{}", path), group: (*group).into(), method: "GET".into(),
        path: (*path).into(), summary: (*summary).into(),
        source_file: "crates/dock-core/src/orchestrator.rs".into(), source_line: 88,
        framework: "Ranway REST".into(), path_params: extract_path_params(path),
        query_params: if path.ends_with("/inspect") { vec!["include_artifacts".into()] } else { vec![] },
        request_dto: None, sample_body: None, empty_body: None, sample_response: Some((*resp).into()),
    }).collect()
}

/// Execute a live HTTP request from Rust (pooled client, zero CORS issues).
pub async fn execute_api_probe(req: &ApiProbeRequest) -> DockResult<ApiProbeResponse> {
    let method = reqwest::Method::from_bytes(req.method.to_uppercase().as_bytes()).unwrap_or(reqwest::Method::GET);
    let mut builder = http_client().request(method, &req.url);
    for (k, v) in &req.headers {
        if !k.trim().is_empty() { builder = builder.header(k.trim(), v.trim()); }
    }
    if let Some(ref body) = req.body {
        if !body.trim().is_empty() {
            if !req.headers.keys().any(|k| k.eq_ignore_ascii_case("content-type")) {
                builder = builder.header("content-type", "application/json");
            }
            builder = builder.body(body.clone());
        }
    }
    let started = Instant::now();
    let resp = builder.send().await?;
    let duration_ms = started.elapsed().as_millis() as u64;
    let status = resp.status().as_u16();
    let status_text = resp.status().canonical_reason().unwrap_or("").to_string();
    let content_type = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("text/plain").to_string();
    let headers: BTreeMap<String, String> = resp.headers().iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|vs| (k.to_string(), vs.to_string()))).collect();
    let body = resp.text().await.unwrap_or_default();
    Ok(ApiProbeResponse { status, status_text, duration_ms, headers, body, content_type })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn discovers_spring_boot_dtos_with_literal_and_empty_examples_and_nextjs_routes() {
        let dir = tempdir().unwrap();
        let java_dir = dir.path().join("src/main/java/com/app");
        let next_dir = dir.path().join("app/api/users/[id]");
        std::fs::create_dir_all(&java_dir).unwrap();
        std::fs::create_dir_all(&next_dir).unwrap();

        std::fs::write(java_dir.join("Dtos.java"), "class Dtos {\n  record CreatePetRequest(@NotBlank String name, @Size(max = 254) String ownerEmail, int ageYears) {}\n  record PetResponse(String id, String name) {}\n}\n").unwrap();
        std::fs::write(java_dir.join("PetController.java"), "@RestController\n@RequestMapping(\"/api/pets\")\npublic class PetController {\n  @GetMapping\n  public List<PetResponse> listPets(@RequestParam(defaultValue = \"20\") int limit) { return List.of(); }\n  @PostMapping\n  public PetResponse createPet(@Valid @RequestBody CreatePetRequest request) { return null; }\n  @DeleteMapping(\"/{petId}\")\n  public void deletePet() {}\n}\n").unwrap();
        std::fs::write(next_dir.join("route.ts"), "export async function GET() {}\nexport async function PATCH() {}\n").unwrap();

        let eps = StaticApiScanner::new().discover_endpoints(dir.path()).unwrap();
        let post = eps.iter().find(|e| e.method == "POST" && e.path == "/api/pets").unwrap();
        assert_eq!(post.request_dto.as_deref(), Some("CreatePetRequest"));
        assert!(post.sample_body.as_deref().unwrap().contains("\"ownerEmail\": \"dev@example.com\""));
        assert!(post.empty_body.as_deref().unwrap().contains("\"ownerEmail\": \"\""));
        assert!(post.sample_response.as_deref().unwrap().contains("\"name\""));
        assert!(eps.iter().find(|e| e.method == "GET" && e.path == "/api/pets").unwrap().query_params.contains(&"limit".to_string()));
        assert!(eps.iter().any(|e| e.method == "DELETE" && e.path == "/api/pets/{petId}"));
        assert!(eps.iter().any(|e| e.method == "GET" && e.path == "/api/users/{id}"));
        assert!(eps.iter().any(|e| e.method == "PATCH" && e.path == "/api/users/{id}"));
    }
}
