use crate::api_scanner::{
    is_api_candidate_ext, is_openapi_candidate, CollectedSource, StaticApiScanner,
};
use crate::error::{DockError, DockResult};
use crate::models::{
    ApiEndpoint, CodeSearchMatch, FileMetric, LanguageStat, ModuleCluster, Project,
    ProjectFileContent, ProjectInspection, ServiceKind, TopologyEdge3D, TopologyNode3D,
};
use crate::ports::ProjectInspectorPort;
use chrono::Utc;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

const ARTIFACT_DIRS: &[&str] = &[
    "node_modules", ".git", "target", ".next", "dist", "build", "out", ".angular",
    ".nuxt", ".svelte-kit", ".venv", "venv", "__pycache__", ".gradle", ".idea", ".vs",
    "obj", "vendor", ".turbo", ".nx", ".cache", ".worktrees", ".pnpm-store", "coverage",
];
const MAX_RETURNED_FILES: usize = 2500;
const MAX_LINE_COUNT_BYTES: u64 = 1024 * 1024;
const MAX_ARTIFACT_STAT_BUDGET: usize = 12_000;
const NTFS_CLUSTER_SIZE: u64 = 4096;

#[cfg(windows)]
fn is_reparse_dir(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    (meta.file_attributes() & 0x0400) != 0
}

#[cfg(not(windows))]
fn is_reparse_dir(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Fast single-pass Rust filesystem, code topology, editor, and grep adapter.
#[derive(Default)]
pub struct FsProjectInspector {
    api_scanner: StaticApiScanner,
}

impl FsProjectInspector {
    pub fn new() -> Self {
        Self { api_scanner: StaticApiScanner::new() }
    }
}

impl ProjectInspectorPort for FsProjectInspector {
    fn inspect_project(&self, project: &Project, include_artifacts: bool) -> DockResult<ProjectInspection> {
        let root = Path::new(&project.root_path);
        if !root.is_dir() {
            return Err(DockError::NotFound(format!("Project root not found: {}", project.root_path)));
        }

        let started = Instant::now();
        let (mut total_files, mut source_files, mut total_dirs) = (0usize, 0usize, 0usize);
        let (mut total_bytes, mut total_disk_bytes, mut source_bytes, mut artifact_bytes) = (0u64, 0u64, 0u64, 0u64);
        let (mut total_lines, mut code_lines) = (0usize, 0usize);

        let mut lang_acc: HashMap<&'static str, (usize, u64, usize, usize)> = HashMap::new();
        let mut mod_acc: HashMap<String, (usize, u64, u64, usize, HashMap<&'static str, usize>)> = HashMap::new();
        let mut files_out: Vec<FileMetric> = Vec::with_capacity(512);
        let mut openapi_sources: Vec<CollectedSource> = Vec::new();
        let mut api_sources: Vec<CollectedSource> = Vec::new();

        let mut stack = vec![(root.to_path_buf(), false)];
        let mut artifact_budget = MAX_ARTIFACT_STAT_BUDGET;

        while let Some((dir, in_artifact)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() { continue; }
                let path = entry.path();
                if ft.is_dir() {
                    if std::fs::symlink_metadata(&path).map(|sm| is_reparse_dir(&sm)).unwrap_or(false) { continue; }
                    total_dirs += 1;
                    let name_lower = entry.file_name().to_string_lossy().to_lowercase();
                    let next_art = in_artifact || ARTIFACT_DIRS.contains(&name_lower.as_str());
                    if next_art && !include_artifacts {
                        if artifact_budget > 0 {
                            let (art_sz, art_files, used) = quick_dir_bytes(&path, 3, artifact_budget.min(3_000));
                            artifact_budget = artifact_budget.saturating_sub(used);
                            artifact_bytes += art_sz;
                            total_bytes += art_sz;
                            total_files += art_files;
                            total_disk_bytes += align_cluster(art_sz);
                        }
                        continue;
                    }
                    stack.push((path, next_art));
                    continue;
                }
                if !ft.is_file() { continue; }
                let Ok(meta) = entry.metadata() else { continue };

                let bytes = meta.len();
                let disk_bytes = align_cluster(bytes);
                total_files += 1;
                total_bytes += bytes;
                total_disk_bytes += disk_bytes;
                if in_artifact { artifact_bytes += bytes; } else { source_files += 1; source_bytes += bytes; }

                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                let name = entry.file_name().to_string_lossy().to_string();
                let name_lower = name.to_lowercase();
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                let (language, is_binary) = classify_language(&name, &ext);

                let skip_loc = name_lower.ends_with(".min.js") || name_lower.ends_with(".min.css")
                    || name_lower.ends_with("-lock.json") || name_lower.ends_with(".lock")
                    || name_lower == "pnpm-lock.yaml";

                // Single disk read: counts LOC AND feeds API/DTO scanner in one pass!
                let (lines, loc) = if !in_artifact && !is_binary && !skip_loc && bytes <= MAX_LINE_COUNT_BYTES {
                    if let Ok(raw) = std::fs::read(&path) {
                        if !raw[..raw.len().min(2048)].contains(&0) {
                            let counts = count_bytes_lines(&raw);
                            if bytes <= 768 * 1024 && !name_lower.ends_with(".d.ts") && is_api_candidate_ext(&ext) {
                                let in_test_dir = rel.split('/').any(|s| matches!(s, "test" | "tests" | "__tests__"));
                                if !in_test_dir && api_sources.len() < 4500 {
                                    if is_openapi_candidate(&rel, &name_lower, &ext) {
                                        let text = String::from_utf8_lossy(&raw).into_owned();
                                        if text.contains("paths:") || text.contains("\"paths\"") {
                                            openapi_sources.push((rel.clone(), ext.clone(), text));
                                        }
                                    } else if !matches!(ext.as_str(), "json" | "yaml" | "yml") {
                                        api_sources.push((rel.clone(), ext.clone(), String::from_utf8_lossy(&raw).into_owned()));
                                    }
                                }
                            }
                            counts
                        } else { (0, 0) }
                    } else { (0, 0) }
                } else { (0, 0) };

                if !in_artifact {
                    total_lines += lines;
                    code_lines += loc;
                    let le = lang_acc.entry(language).or_insert((0, 0, 0, 0));
                    le.0 += 1; le.1 += bytes; le.2 += lines; le.3 += loc;

                    let me = mod_acc.entry(top_module_key(&rel)).or_insert_with(|| (0, 0, 0, 0, HashMap::new()));
                    me.0 += 1; me.1 += bytes; me.2 += disk_bytes; me.3 += loc;
                    *me.4.entry(language).or_insert(0) += loc.max(1);
                }

                if !in_artifact || include_artifacts {
                    let directory = rel.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_else(|| ".".into());
                    files_out.push(FileMetric {
                        rel_path: rel, name, directory, extension: ext, language: language.to_string(),
                        bytes, disk_bytes, lines, code_lines: loc, is_binary, is_artifact: in_artifact,
                    });
                }
            }
        }

        files_out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        let truncated_files = files_out.len() > MAX_RETURNED_FILES;
        files_out.truncate(MAX_RETURNED_FILES);

        let denom = code_lines.max(1) as f32;
        let mut languages: Vec<LanguageStat> = lang_acc.into_iter().map(|(l, (f, b, ln, lc))| LanguageStat {
            language: l.to_string(), files: f, bytes: b, lines: ln, code_lines: lc,
            percent_code: ((lc as f32 / denom) * 1000.0).round() / 10.0,
        }).collect();
        languages.sort_by(|a, b| b.code_lines.cmp(&a.code_lines).then_with(|| b.bytes.cmp(&a.bytes)));

        let (mut mod_disk, mut mod_langs) = (HashMap::new(), HashMap::new());
        let mut modules: Vec<ModuleCluster> = mod_acc.into_iter().map(|(name, (files, bytes, disk_b, loc, lmap))| {
            let mut lv: Vec<(&'static str, usize)> = lmap.into_iter().collect();
            lv.sort_by(|a, b| b.1.cmp(&a.1));
            let tw = lv.iter().map(|(_, v)| *v).sum::<usize>().max(1) as f32;
            mod_disk.insert(name.clone(), disk_b);
            mod_langs.insert(name.clone(), lv.iter().take(4).map(|(k, v)| format!("{} ({:.0}%)", k, (*v as f32 / tw) * 100.0)).collect());
            ModuleCluster {
                rel_path: name.clone(), kind: infer_module_kind(&name), name,
                files, bytes, code_lines: loc,
                primary_language: lv.first().map(|(k, _)| (*k).to_string()).unwrap_or_else(|| "Other".into()),
            }
        }).collect();
        modules.sort_by(|a, b| b.code_lines.cmp(&a.code_lines).then_with(|| b.bytes.cmp(&a.bytes)));
        modules.truncate(24);

        let api_endpoints = self.api_scanner.discover_from_collected(&openapi_sources, &api_sources);
        let (nodes_3d, edges_3d) = build_3d_topology(project, &modules, &mod_disk, &mod_langs, &api_endpoints);

        Ok(ProjectInspection {
            project_id: project.id.clone(), project_name: project.name.clone(), root_path: project.root_path.clone(),
            scanned_at: Utc::now().to_rfc3339(), scan_duration_ms: started.elapsed().as_millis() as u64,
            total_files, source_files, total_dirs, total_bytes, total_disk_bytes, source_bytes, artifact_bytes,
            total_lines, code_lines, languages, modules, files: files_out, truncated_files,
            nodes_3d, edges_3d, api_endpoints,
        })
    }

    fn read_project_file(&self, project: &Project, rel_path: &str) -> DockResult<ProjectFileContent> {
        let target = resolve_confined_path(Path::new(&project.root_path), rel_path)?;
        let meta = std::fs::metadata(&target)?;
        if !meta.is_file() {
            return Err(DockError::InvalidConfig(format!("Path is not a file: {}", rel_path)));
        }
        let (bytes, disk_bytes) = (meta.len(), align_cluster(meta.len()));
        let name = target.file_name().and_then(|s| s.to_str()).unwrap_or(rel_path).to_string();
        let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let (language, ext_bin) = classify_language(&name, &ext);
        let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "ico" | "bmp");
        let clean_rel = rel_path.replace('\\', "/");

        if is_image {
            let data_uri = (bytes <= 2 * 1024 * 1024).then(|| {
                std::fs::read(&target).ok().map(|raw| {
                    format!("data:{};base64,{}", mime_guess::from_ext(&ext).first_or_octet_stream(), base64_encode(&raw))
                })
            }).flatten();
            return Ok(ProjectFileContent {
                rel_path: clean_rel, name, language: language.into(), bytes, disk_bytes,
                lines: 0, code_lines: 0, is_binary: true, is_image: true,
                truncated: bytes > 2 * 1024 * 1024, content: String::new(), data_uri,
            });
        }

        const MAX_EDITOR_BYTES: u64 = 1024 * 1024;
        let raw = if bytes > MAX_EDITOR_BYTES {
            use std::io::Read;
            let mut buf = vec![0u8; MAX_EDITOR_BYTES as usize];
            let n = std::fs::File::open(&target)?.read(&mut buf)?;
            buf.truncate(n);
            buf
        } else {
            std::fs::read(&target)?
        };
        if ext_bin || raw[..raw.len().min(2048)].contains(&0) {
            return Ok(ProjectFileContent {
                rel_path: clean_rel, name, language: language.into(), bytes, disk_bytes,
                lines: 0, code_lines: 0, is_binary: true, is_image: false,
                truncated: false, content: String::new(), data_uri: None,
            });
        }
        let (lines, code_lines) = count_bytes_lines(&raw);
        Ok(ProjectFileContent {
            rel_path: clean_rel, name, language: language.into(), bytes, disk_bytes,
            lines, code_lines, is_binary: false, is_image: false,
            truncated: bytes > MAX_EDITOR_BYTES, content: String::from_utf8_lossy(&raw).into_owned(), data_uri: None,
        })
    }

    fn write_project_file(&self, project: &Project, rel_path: &str, content: &str) -> DockResult<ProjectFileContent> {
        let target = resolve_confined_path(Path::new(&project.root_path), rel_path)?;
        std::fs::write(&target, content.as_bytes())?;
        self.read_project_file(project, rel_path)
    }

    fn search_project_content(&self, project: &Project, query: &str, max_results: usize) -> DockResult<Vec<CodeSearchMatch>> {
        let q = query.trim();
        if q.len() < 2 { return Ok(Vec::new()); }
        let needle: Vec<u8> = q.bytes().map(|b| b.to_ascii_lowercase()).collect();
        let root = Path::new(&project.root_path);
        if !root.is_dir() {
            return Err(DockError::NotFound(format!("Project root not found: {}", project.root_path)));
        }
        let limit = max_results.clamp(1, 300);
        let mut matches = Vec::with_capacity(limit.min(64));
        let mut stack = vec![root.to_path_buf()];
        let mut scanned = 0usize;

        'walk: while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() { continue; }
                let path = entry.path();
                if ft.is_dir() {
                    if std::fs::symlink_metadata(&path).map(|sm| is_reparse_dir(&sm)).unwrap_or(false) { continue; }
                    if !ARTIFACT_DIRS.contains(&entry.file_name().to_string_lossy().to_lowercase().as_str()) {
                        stack.push(path);
                    }
                    continue;
                }
                if !ft.is_file() { continue; }
                let name = entry.file_name().to_string_lossy().to_string();
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                let (language, is_bin) = classify_language(&name, &ext);
                if is_bin || entry.metadata().map(|m| m.len() > 512 * 1024).unwrap_or(true) { continue; }
                scanned += 1;
                if scanned > 6000 { break 'walk; }

                let Ok(raw) = std::fs::read(&path) else { continue };
                if raw[..raw.len().min(1024)].contains(&0) || find_ascii_ci(&raw, &needle).is_none() { continue; }

                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                for (idx, line_bytes) in raw.split(|&b| b == b'\n').enumerate() {
                    if let Some(col) = find_ascii_ci(line_bytes, &needle) {
                        let snippet: String = String::from_utf8_lossy(line_bytes).trim().chars().take(180).collect();
                        matches.push(CodeSearchMatch {
                            rel_path: rel.clone(), line_number: idx + 1, column: col + 1,
                            line_text: snippet, language: language.into(),
                        });
                        if matches.len() >= limit { break 'walk; }
                    }
                }
            }
        }
        Ok(matches)
    }
}

/// Zero-allocation ASCII case-insensitive byte search (`needle` must already be lowercase).
fn find_ascii_ci(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() { return None; }
    let first = needle[0];
    let end = haystack.len() - needle.len();
    for i in 0..=end {
        if haystack[i].to_ascii_lowercase() == first
            && haystack[i..i + needle.len()].iter().zip(needle).all(|(a, &b)| a.to_ascii_lowercase() == b)
        {
            return Some(i);
        }
    }
    None
}

fn resolve_confined_path(root: &Path, rel_path: &str) -> DockResult<std::path::PathBuf> {
    let clean = rel_path.trim().trim_start_matches(['/', '\\']);
    if clean.is_empty() || clean.contains("..") {
        return Err(DockError::InvalidConfig("Invalid relative file path".into()));
    }
    let root_canon = std::fs::canonicalize(root)?;
    let target_canon = std::fs::canonicalize(root_canon.join(clean))?;
    if !target_canon.starts_with(&root_canon) {
        return Err(DockError::InvalidConfig("Access denied: path escapes project root".into()));
    }
    Ok(target_canon)
}

fn base64_encode(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for ch in input.chunks(3) {
        let v = ((ch[0] as u32) << 16)
            | (if ch.len() > 1 { (ch[1] as u32) << 8 } else { 0 })
            | (if ch.len() > 2 { ch[2] as u32 } else { 0 });
        out.push(T[((v >> 18) & 63) as usize] as char);
        out.push(T[((v >> 12) & 63) as usize] as char);
        out.push(if ch.len() > 1 { T[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if ch.len() > 2 { T[(v & 63) as usize] as char } else { '=' });
    }
    out
}

fn build_3d_topology(
    project: &Project,
    modules: &[ModuleCluster],
    mod_disk: &HashMap<String, u64>,
    mod_langs: &HashMap<String, Vec<String>>,
    api_endpoints: &[ApiEndpoint],
) -> (Vec<TopologyNode3D>, Vec<TopologyEdge3D>) {
    let (mut nodes, mut edges) = (Vec::new(), Vec::new());
    let ep_count_for = |prefix: &str| -> usize {
        if prefix == "." || prefix == "(root)" {
            return api_endpoints.iter().filter(|e| !e.source_file.contains('/')).count();
        }
        let pl = prefix.to_lowercase();
        let slash = format!("{}/", pl);
        api_endpoints.iter().filter(|e| { let s = e.source_file.to_lowercase(); s == pl || s.starts_with(&slash) }).count()
    };

    for db in &project.databases {
        nodes.push(TopologyNode3D {
            id: db.id.clone(), label: db.name.clone(), subtitle: format!("{:?} · :{}", db.provider, db.port),
            kind: "database".into(), layer: 0, rel_path: db.compose_file.clone(),
            files: 0, bytes: 0, disk_bytes: 0, code_lines: 0, port: (db.port > 0).then_some(db.port),
            active: false, memory_mb: 0.0, cpu_percent: 0.0,
            runtime: Some(format!("{} ({:?})", db.engine.display_name(), db.provider)),
            command: Some(format!("{}:{}/{}", db.host, db.port, db.database_name)),
            languages: vec![db.engine.display_name().into()], endpoints_count: 0,
        });
    }

    let (mut backends, mut frontends) = (Vec::new(), Vec::new());
    for svc in &project.services {
        let (kind, layer) = match svc.kind {
            ServiceKind::Backend => ("backend", 1u8),
            ServiceKind::Worker | ServiceKind::Script => ("worker", 1u8),
            ServiceKind::StaticSite => ("static", 2u8),
            ServiceKind::Frontend | ServiceKind::Desktop => ("frontend", 2u8),
        };
        if layer == 1 { backends.push(svc.id.clone()); } else { frontends.push(svc.id.clone()); }

        let wdir = svc.working_dir.replace('\\', "/");
        let matched = modules.iter().find(|m| wdir != "." && (m.rel_path.eq_ignore_ascii_case(&wdir) || wdir.to_lowercase().starts_with(&m.rel_path.to_lowercase())));
        let rel_path = matched.map(|m| m.rel_path.clone()).or_else(|| (wdir != ".").then_some(wdir));
        let endpoints_count = rel_path.as_deref().map(&ep_count_for).unwrap_or_else(|| if layer == 1 { api_endpoints.len() } else { 0 });

        nodes.push(TopologyNode3D {
            id: svc.id.clone(), label: svc.name.clone(),
            subtitle: format!("{:?}{}", svc.runtime, svc.port.map(|p| format!(" · :{}", p)).unwrap_or_default()),
            kind: kind.into(), layer, rel_path,
            files: matched.map(|m| m.files).unwrap_or(0), bytes: matched.map(|m| m.bytes).unwrap_or(0),
            disk_bytes: matched.and_then(|m| mod_disk.get(&m.rel_path).copied()).unwrap_or(0),
            code_lines: matched.map(|m| m.code_lines).unwrap_or(0), port: svc.port,
            active: false, memory_mb: 0.0, cpu_percent: 0.0,
            runtime: Some(format!("{:?}", svc.runtime)), command: Some(svc.dev_command.clone()),
            languages: matched.and_then(|m| mod_langs.get(&m.rel_path).cloned()).unwrap_or_default(),
            endpoints_count,
        });
        for dep in &svc.depends_on {
            edges.push(TopologyEdge3D { from: svc.id.clone(), to: dep.clone(), label: "depends".into(), active: false });
        }
    }

    if edges.is_empty() {
        for fe in &frontends { for be in &backends { edges.push(TopologyEdge3D { from: fe.clone(), to: be.clone(), label: "HTTP / API".into(), active: false }); } }
        let consumers = if !backends.is_empty() { &backends } else { &frontends };
        for c in consumers { for db in &project.databases { edges.push(TopologyEdge3D { from: c.clone(), to: db.id.clone(), label: "DB".into(), active: false }); } }
    }

    let anchor = backends.first().or_else(|| frontends.first()).cloned();
    for m in modules.iter().take(10) {
        let mod_id = format!("mod:{}", m.rel_path);
        nodes.push(TopologyNode3D {
            id: mod_id.clone(), label: m.name.clone(),
            subtitle: format!("{} · {} files · {} LOC", m.primary_language, m.files, m.code_lines),
            kind: "module".into(), layer: 3, rel_path: Some(m.rel_path.clone()),
            files: m.files, bytes: m.bytes, disk_bytes: mod_disk.get(&m.rel_path).copied().unwrap_or(0),
            code_lines: m.code_lines, port: None, active: false, memory_mb: 0.0, cpu_percent: 0.0,
            runtime: Some(m.primary_language.clone()), command: None,
            languages: mod_langs.get(&m.rel_path).cloned().unwrap_or_default(),
            endpoints_count: ep_count_for(&m.rel_path),
        });
        if let Some(ref a) = anchor {
            edges.push(TopologyEdge3D { from: a.clone(), to: mod_id, label: "module".into(), active: false });
        }
    }
    (nodes, edges)
}

fn align_cluster(bytes: u64) -> u64 {
    if bytes == 0 { 0 } else { bytes.div_ceil(NTFS_CLUSTER_SIZE) * NTFS_CLUSTER_SIZE }
}

fn quick_dir_bytes(dir: &Path, max_depth: usize, max_entries: usize) -> (u64, usize, usize) {
    let (mut sum, mut files, mut visited) = (0u64, 0usize, 0usize);
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((cur, depth)) = stack.pop() {
        if visited >= max_entries { break; }
        let Ok(rd) = std::fs::read_dir(&cur) else { continue };
        for entry in rd.flatten() {
            visited += 1;
            if visited > max_entries { return (sum, files, visited); }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() { continue; }
            if ft.is_file() {
                if let Ok(m) = entry.metadata() { sum += m.len(); files += 1; }
            } else if ft.is_dir() && depth < max_depth {
                let p = entry.path();
                if !std::fs::symlink_metadata(&p).map(|sm| is_reparse_dir(&sm)).unwrap_or(false) {
                    stack.push((p, depth + 1));
                }
            }
        }
    }
    (sum, files, visited)
}

fn count_bytes_lines(bytes: &[u8]) -> (usize, usize) {
    let (mut total, mut code) = (0usize, 0usize);
    for raw_line in bytes.split(|&b| b == b'\n') {
        total += 1;
        let s = raw_line.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(raw_line.len());
        let t = &raw_line[s..];
        if !t.is_empty() && !t.starts_with(b"//") && !t.starts_with(b"#") && !t.starts_with(b"*") && !t.starts_with(b"/*") {
            code += 1;
        }
    }
    if bytes.ends_with(b"\n") && total > 0 { total -= 1; }
    (total, code)
}

fn top_module_key(rel: &str) -> String {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() <= 1 { "(root)".into() }
    else if matches!(parts[0], "apps" | "crates" | "packages" | "src") && parts.len() >= 3 { format!("{}/{}", parts[0], parts[1]) }
    else { parts[0].into() }
}

fn infer_module_kind(name: &str) -> String {
    let l = name.to_lowercase();
    if ["front", "web", "ui", "client"].iter().any(|k| l.contains(k)) { "frontend".into() }
    else if ["back", "api", "server", "core"].iter().any(|k| l.contains(k)) { "backend".into() }
    else if ["db", "sql", "prisma", "supabase"].iter().any(|k| l.contains(k)) { "database".into() }
    else { "module".into() }
}

fn classify_language(name: &str, ext: &str) -> (&'static str, bool) {
    match ext {
        "ts" | "mts" | "cts" => ("TypeScript", false), "tsx" => ("TSX", false),
        "js" | "mjs" | "cjs" => ("JavaScript", false), "jsx" => ("JSX", false),
        "rs" => ("Rust", false), "java" => ("Java", false), "kt" | "kts" => ("Kotlin", false),
        "py" => ("Python", false), "go" => ("Go", false), "html" | "htm" => ("HTML", false),
        "css" | "scss" | "sass" | "less" => ("CSS", false), "json" => ("JSON", false),
        "yml" | "yaml" => ("YAML", false), "toml" => ("TOML", false), "xml" => ("XML", false),
        "sql" => ("SQL", false), "md" | "mdx" => ("Markdown", false),
        "sh" | "bat" | "cmd" | "ps1" => ("Shell", false), "vue" => ("Vue", false),
        "svelte" => ("Svelte", false), "astro" => ("Astro", false),
        "c" | "h" | "cpp" | "hpp" => ("C/C++", false), "cs" => ("C#", false), "php" => ("PHP", false),
        "svg" => ("SVG", false),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "ico" | "bmp" => ("Image", true),
        "glb" | "gltf" | "fbx" | "obj" | "blend" | "bbmodel" | "blockymodel" => ("3D Asset", true),
        "woff" | "woff2" | "ttf" | "otf" | "eot" => ("Font", true),
        "mp3" | "wav" | "ogg" | "mp4" | "webm" => ("Media", true),
        "exe" | "dll" | "so" | "dylib" | "jar" | "class" | "wasm" | "zip" | "rar" | "7z" | "gz" | "pdf" | "db" | "sqlite" => ("Binary", true),
        _ if name.eq_ignore_ascii_case("Dockerfile") || name.eq_ignore_ascii_case("Makefile") => ("Config", false),
        _ => ("Other", false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detector::inspect_project_folder;
    use tempfile::tempdir;

    #[test]
    fn analyzes_files_bytes_loc_languages_and_3d_topology() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/app.ts"), "// comment\nexport function hello() {\n  return 42;\n}\n").unwrap();
        std::fs::write(dir.path().join("index.html"), "<html><body>Hi</body></html>\n").unwrap();

        let proj = inspect_project_folder(dir.path()).unwrap();
        let inspector = FsProjectInspector::new();
        let report = inspector.inspect_project(&proj, false).unwrap();

        assert_eq!(report.source_files, 2);
        assert!(report.total_bytes > 50);
        assert!(report.total_disk_bytes >= 8192);
        assert!(report.code_lines >= 4);
        assert!(report.languages.iter().any(|l| l.language == "TypeScript"));
        assert!(!report.nodes_3d.is_empty());

        let file = inspector.read_project_file(&proj, "src/app.ts").unwrap();
        assert!(file.content.contains("return 42"));
        assert!(inspector.read_project_file(&proj, "../escape.txt").is_err());

        let updated = inspector.write_project_file(&proj, "src/app.ts", "export const answer = 99;\n").unwrap();
        assert!(updated.content.contains("99"));

        let hits = inspector.search_project_content(&proj, "ANSWER", 20).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rel_path, "src/app.ts");
        assert_eq!(hits[0].line_number, 1);
    }
}
