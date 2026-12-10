use crate::error::{DockError, DockResult};
use crate::models::{ListeningPortInfo, PortConflictInfo};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{SocketAddr, TcpListener};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, RwLock};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::net::TcpListener as AsyncTcpListener;
use tokio::sync::oneshot;

/// Check whether a local TCP port can currently be bound on IPv4 loopback.
pub fn is_port_free(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Coordinates port reservations across multiple simultaneously launching services
/// so concurrent starts never collide on the same port (e.g., two Next.js apps on 3000).
#[derive(Default)]
pub struct PortAllocator {
    reserved: Mutex<HashMap<String, u16>>,
}

impl PortAllocator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allocate(
        &self,
        service_id: &str,
        preferred: Option<u16>,
        auto_port: bool,
    ) -> DockResult<PortConflictInfo> {
        let mut map = self.reserved.lock().expect("port allocator poisoned");
        map.remove(service_id);
        let in_use: HashSet<u16> = map.values().copied().collect();

        let requested = preferred.unwrap_or(4100);
        if !in_use.contains(&requested) && is_port_free(requested) {
            map.insert(service_id.to_string(), requested);
            return Ok(PortConflictInfo {
                requested_port: requested,
                resolved_port: requested,
                reassigned: false,
            });
        }

        if !auto_port {
            return Err(DockError::PortConflict(format!(
                "Port {} is already in use and auto_port is disabled",
                requested
            )));
        }

        // Scan upwards for a clean free port
        let start = requested.saturating_add(1).max(1025);
        for candidate in start..=65000 {
            if !in_use.contains(&candidate) && is_port_free(candidate) {
                map.insert(service_id.to_string(), candidate);
                return Ok(PortConflictInfo {
                    requested_port: requested,
                    resolved_port: candidate,
                    reassigned: true,
                });
            }
        }

        Err(DockError::PortConflict(
            "Unable to find any available TCP port".to_string(),
        ))
    }

    pub fn release(&self, service_id: &str) {
        let mut map = self.reserved.lock().expect("port allocator poisoned");
        map.remove(service_id);
    }

    pub fn reserved_ports(&self) -> HashMap<String, u16> {
        self.reserved
            .lock()
            .expect("port allocator poisoned")
            .clone()
    }
}

struct RunningStaticServer {
    port: u16,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

/// Zero-Node static HTTP server implemented directly in Rust/Tokio.
/// Serves HTML/CSS/JS sites in < 1 MB RAM with clean MIME detection and optional SPA fallback.
#[derive(Default)]
pub struct StaticServerManager {
    servers: Mutex<HashMap<String, RunningStaticServer>>,
}

impl StaticServerManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start_site(
        &self,
        service_id: &str,
        root_dir: PathBuf,
        port: u16,
        spa_fallback: bool,
    ) -> DockResult<u16> {
        if !root_dir.exists() {
            return Err(DockError::NotFound(format!(
                "Static root directory does not exist: {}",
                root_dir.display()
            )));
        }

        // Stop any previous server under the same service_id
        self.stop_site(service_id);

        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let listener = AsyncTcpListener::bind(addr).await.map_err(|e| {
            DockError::PortConflict(format!("Cannot bind static server on {}: {}", addr, e))
        })?;
        let bound_port = listener.local_addr()?.port();

        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        let root_arc = Arc::new(root_dir);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => {
                        break;
                    }
                    accept_res = listener.accept() => {
                        let Ok((stream, _peer)) = accept_res else {
                            continue;
                        };
                        let root_clone = Arc::clone(&root_arc);
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |req: Request<Incoming>| {
                                let root = Arc::clone(&root_clone);
                                async move {
                                    Ok::<_, hyper::Error>(serve_static_request(req, &root, spa_fallback).await)
                                }
                            });
                            let _ = http1::Builder::new().serve_connection(io, svc).await;
                        });
                    }
                }
            }
        });

        let mut guard = self.servers.lock().expect("static servers poisoned");
        guard.insert(
            service_id.to_string(),
            RunningStaticServer {
                port: bound_port,
                shutdown_tx: Some(shutdown_tx),
            },
        );
        Ok(bound_port)
    }

    pub fn stop_site(&self, service_id: &str) -> bool {
        let mut guard = self.servers.lock().expect("static servers poisoned");
        if let Some(mut srv) = guard.remove(service_id) {
            if let Some(tx) = srv.shutdown_tx.take() {
                let _ = tx.send(());
            }
            true
        } else {
            false
        }
    }

    pub fn stop_all(&self) {
        let mut guard = self.servers.lock().expect("static servers poisoned");
        for (_, mut srv) in guard.drain() {
            if let Some(tx) = srv.shutdown_tx.take() {
                let _ = tx.send(());
            }
        }
    }

    pub fn is_running(&self, service_id: &str) -> Option<u16> {
        let guard = self.servers.lock().expect("static servers poisoned");
        guard.get(service_id).map(|s| s.port)
    }
}

async fn serve_static_request(
    req: Request<Incoming>,
    root: &Path,
    spa_fallback: bool,
) -> Response<Full<Bytes>> {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return text_response(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
    }

    let raw_path = req.uri().path();
    let decoded = percent_decode(raw_path);
    let safe_rel = sanitize_relative_path(&decoded);
    let mut candidate = root.join(&safe_rel);

    if candidate.is_dir() {
        let index_html = candidate.join("index.html");
        if index_html.is_file() {
            candidate = index_html;
        } else {
            return render_directory_index(&candidate, raw_path);
        }
    }

    if !candidate.exists() || !candidate.is_file() {
        // Try appending .html for clean static URLs
        let html_alt = root.join(format!("{}.html", safe_rel.to_string_lossy()));
        if html_alt.is_file() {
            candidate = html_alt;
        } else if spa_fallback {
            let fallback = root.join("index.html");
            if fallback.is_file() {
                candidate = fallback;
            } else {
                return text_response(StatusCode::NOT_FOUND, "404 Not Found");
            }
        } else {
            return text_response(StatusCode::NOT_FOUND, "404 Not Found");
        }
    }

    // Double check canonical containment against path traversal
    if let (Ok(canon_root), Ok(canon_file)) = (root.canonicalize(), candidate.canonicalize()) {
        if !canon_file.starts_with(&canon_root) {
            return text_response(StatusCode::FORBIDDEN, "403 Forbidden");
        }
    }

    let mime = mime_guess::from_path(&candidate)
        .first_or_octet_stream()
        .essence_str()
        .to_string();

    if req.method() == Method::HEAD {
        return Response::builder()
            .status(StatusCode::OK)
            .header("content-type", mime)
            .header("cache-control", "no-cache")
            .body(Full::new(Bytes::new()))
            .unwrap();
    }

    match tokio::fs::read(&candidate).await {
        Ok(data) => Response::builder()
            .status(StatusCode::OK)
            .header("content-type", mime)
            .header("cache-control", "no-cache")
            .header("access-control-allow-origin", "*")
            .body(Full::new(Bytes::from(data)))
            .unwrap(),
        Err(_) => text_response(StatusCode::INTERNAL_SERVER_ERROR, "Failed to read file"),
    }
}

fn sanitize_relative_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim_start_matches('/');
    let mut out = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        if let Component::Normal(seg) = comp {
            out.push(seg);
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn text_response(status: StatusCode, msg: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from(msg.to_string())))
        .unwrap()
}

fn render_directory_index(dir: &Path, req_path: &str) -> Response<Full<Bytes>> {
    let mut items: Vec<(bool, String)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            items.push((entry.path().is_dir(), name));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    let base = if req_path.ends_with('/') {
        req_path.to_string()
    } else {
        format!("{}/", req_path)
    };
    let mut list_html = String::new();
    for (is_dir, name) in items {
        let suffix = if is_dir { "/" } else { "" };
        let badge = if is_dir { "DIR" } else { "FILE" };
        let esc = html_escape(&name);
        list_html.push_str(&format!(
            "<li><span class='b'>{badge}</span><a href='{base}{esc}{suffix}'>{esc}{suffix}</a></li>"
        ));
    }

    let title = html_escape(req_path);
    let html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>Ranway Static · {title}</title>\
        <style>body{{margin:0;padding:28px;background:#ecf2f5;color:#182c39;font:14px/1.5 system-ui,sans-serif}}\
        main{{max-width:740px;margin:0 auto;background:#f8fbfd;border:1px solid #45617533;border-radius:2px;padding:18px 22px}}\
        h1{{margin:0 0 12px;font:650 13px ui-monospace,Consolas,monospace;letter-spacing:.12em;text-transform:uppercase;color:#245a75}}\
        ul{{list-style:none;padding:0;margin:0}}li{{display:flex;align-items:center;gap:10px;padding:6px 4px;border-top:1px solid #45617522}}\
        .b{{font:10px ui-monospace,Consolas,monospace;padding:1px 5px;border:1px solid #668fa6;border-radius:2px;color:#153f56;background:#39799c18}}\
        a{{color:#182c39;text-decoration:none;font-weight:600}}a:hover{{color:#245a75;text-decoration:underline}}</style></head>\
        <body><main><h1>RANWAY STATIC INDEX · {title}</h1><ul>{list_html}</ul></main></body></html>"
    );

    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/html; charset=utf-8")
        .body(Full::new(Bytes::from(html)))
        .unwrap()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Zero-subprocess map of PID -> sorted listening TCP IPv4 ports via Win32 `GetExtendedTcpTable`.
#[cfg(windows)]
pub fn listening_ports_by_pid() -> HashMap<u32, Vec<u16>> {
    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut result: HashMap<u32, Vec<u16>> = HashMap::new();
    let mut size: u32 = 0;

    unsafe {
        let rc = GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if rc != ERROR_INSUFFICIENT_BUFFER || size == 0 {
            return result;
        }
        let mut buf = vec![0u8; size as usize + 64];
        let mut buf_len = buf.len() as u32;
        let rc2 = GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut _,
            &mut buf_len,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if rc2 != 0 {
            return result;
        }

        let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let num = table.dwNumEntries as usize;
        let rows_ptr = &table.table[0] as *const MIB_TCPROW_OWNER_PID;
        for i in 0..num {
            let row = &*rows_ptr.add(i);
            let port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
            let pid = row.dwOwningPid;
            if pid > 0 && port > 0 {
                let entry = result.entry(pid).or_default();
                if !entry.contains(&port) {
                    entry.push(port);
                }
            }
        }
    }

    for ports in result.values_mut() {
        ports.sort_unstable();
    }
    result
}

#[cfg(not(windows))]
pub fn listening_ports_by_pid() -> HashMap<u32, Vec<u16>> {
    HashMap::new()
}

/// Inspect active TCP listening ports natively via Win32 `GetExtendedTcpTable` (zero subprocess overhead!)
/// and match them to process names & DevDock services.
pub fn list_listening_ports(managed_ports: &HashMap<u16, String>) -> DockResult<Vec<ListeningPortInfo>> {
    let by_pid = listening_ports_by_pid();
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());

    let self_pid = std::process::id();
    let mut by_port: BTreeMap<u16, ListeningPortInfo> = BTreeMap::new();

    for (pid, ports) in by_pid {
        let proc_name = sys
            .process(Pid::from_u32(pid))
            .map(|p| p.name().to_string_lossy().to_string())
            .unwrap_or_else(|| format!("PID {}", pid));

        for port in ports {
            if port == 0 || by_port.contains_key(&port) {
                continue;
            }
            let managed_name = managed_ports.get(&port).cloned();
            let managed = managed_name.is_some() || pid == self_pid;
            by_port.insert(
                port,
                ListeningPortInfo {
                    port,
                    address: format!("0.0.0.0:{}", port),
                    pid,
                    process_name: proc_name.clone(),
                    managed_by_devdock: managed,
                    service_name: managed_name.or_else(|| (pid == self_pid).then(|| "Ranway Embedded".into())),
                },
            );
        }
    }

    Ok(by_port.into_values().collect())
}

/// Safely terminate an external Windows process blocking a developer port (refuses system PIDs <= 4 or self).
pub fn kill_external_pid(pid: u32) -> DockResult<()> {
    if pid <= 4 || pid == std::process::id() {
        return Err(DockError::Process(format!(
            "Refusing to terminate protected PID {}",
            pid
        )));
    }
    let mut cmd = std::process::Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(DockError::Process(format!(
            "Failed to kill PID {}: {}",
            pid,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

pub type PlatformApiHandler = Arc<dyn Fn(&str, &str) -> (u16, String) + Send + Sync>;

/// Optional lightweight local reverse proxy allowing clean URLs like
/// `http://<slug>.localhost:<proxy_port>` without modifying Windows `hosts`,
/// plus DevDock's own local REST API under `/_devdock/api/*`.
pub struct LocalProxyServer {
    routes: Arc<RwLock<HashMap<String, u16>>>,
    api_handler: Arc<RwLock<Option<PlatformApiHandler>>>,
    state: Mutex<Option<(u16, oneshot::Sender<()>)>>,
}

impl Default for LocalProxyServer {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalProxyServer {
    pub fn new() -> Self {
        Self {
            routes: Arc::new(RwLock::new(HashMap::new())),
            api_handler: Arc::new(RwLock::new(None)),
            state: Mutex::new(None),
        }
    }

    pub fn set_platform_api_handler(&self, handler: PlatformApiHandler) {
        *self.api_handler.write().expect("api handler poisoned") = Some(handler);
    }

    pub fn register_route(&self, slug: &str, target_port: u16) {
        let key = slug.trim().to_lowercase();
        if key.is_empty() {
            return;
        }
        let mut map = self.routes.write().expect("proxy routes poisoned");
        map.insert(key, target_port);
    }

    pub fn unregister_route(&self, slug: &str) {
        let key = slug.trim().to_lowercase();
        let mut map = self.routes.write().expect("proxy routes poisoned");
        map.remove(&key);
    }

    pub fn active_port(&self) -> Option<u16> {
        self.state.lock().unwrap().as_ref().map(|(p, _)| *p)
    }

    pub async fn start(&self, preferred_port: u16) -> DockResult<u16> {
        if let Some(port) = self.active_port() {
            return Ok(port);
        }

        let listener = match AsyncTcpListener::bind(("127.0.0.1", preferred_port)).await {
            Ok(l) => l,
            Err(_) => AsyncTcpListener::bind(("127.0.0.1", 0)).await?,
        };
        let bound_port = listener.local_addr()?.port();
        let (tx, mut rx) = oneshot::channel::<()>();
        let routes = Arc::clone(&self.routes);
        let api_handler = Arc::clone(&self.api_handler);
        let client: Client<_, Full<Bytes>> = Client::builder(TokioExecutor::new()).build_http();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    res = listener.accept() => {
                        let Ok((stream, _)) = res else { continue; };
                        let routes_c = Arc::clone(&routes);
                        let api_c = Arc::clone(&api_handler);
                        let client_c = client.clone();
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |req: Request<Incoming>| {
                                let routes_inner = Arc::clone(&routes_c);
                                let api_inner = Arc::clone(&api_c);
                                let client_inner = client_c.clone();
                                async move {
                                    Ok::<_, hyper::Error>(proxy_request(req, &routes_inner, &api_inner, &client_inner).await)
                                }
                            });
                            let _ = http1::Builder::new().serve_connection(io, svc).await;
                        });
                    }
                }
            }
        });

        *self.state.lock().unwrap() = Some((bound_port, tx));
        Ok(bound_port)
    }

    pub fn stop(&self) {
        if let Some((_, tx)) = self.state.lock().unwrap().take() {
            let _ = tx.send(());
        }
    }
}

async fn proxy_request(
    req: Request<Incoming>,
    routes: &Arc<RwLock<HashMap<String, u16>>>,
    api_handler: &Arc<RwLock<Option<PlatformApiHandler>>>,
    client: &Client<hyper_util::client::legacy::connect::HttpConnector, Full<Bytes>>,
) -> Response<Full<Bytes>> {
    // Serve DevDock's own local REST API under `/_devdock/api/*`
    let req_path = req.uri().path().to_string();
    if req_path.starts_with("/_devdock/api") {
        let handler_opt = api_handler.read().expect("api handler poisoned").clone();
        if let Some(handler) = handler_opt {
            let method = req.method().as_str().to_string();
            let (code, body_json) = handler(&method, &req_path);
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
            return Response::builder()
                .status(status)
                .header("content-type", "application/json; charset=utf-8")
                .header("access-control-allow-origin", "*")
                .body(Full::new(Bytes::from(body_json)))
                .unwrap();
        }
    }

    let host_hdr = req
        .headers()
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let host_no_port = host_hdr.split(':').next().unwrap_or("").to_lowercase();
    let slug = host_no_port.strip_suffix(".localhost").unwrap_or("");

    let target_port = {
        let map = routes.read().expect("proxy routes poisoned");
        map.get(slug).copied()
    };

    let Some(port) = target_port else {
        let list = {
            let map = routes.read().expect("proxy routes poisoned");
            let mut items: Vec<String> = map
                .iter()
                .map(|(k, p)| format!("  - http://{}.localhost -> 127.0.0.1:{}", k, p))
                .collect();
            items.sort();
            items.join("\n")
        };
        let body = if list.is_empty() {
            "Ranway Local Proxy is running. No active project routes registered.".to_string()
        } else {
            format!("Ranway Local Proxy — Active routes:\n{}", list)
        };
        return text_response(StatusCode::NOT_FOUND, &body);
    };

    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let target_uri = format!("http://127.0.0.1:{}{}", port, path_and_query);
    let method = req.method().clone();
    let headers = req.headers().clone();

    let body_bytes = match req.into_body().collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(_) => Bytes::new(),
    };

    let mut builder = Request::builder().method(method).uri(target_uri);
    for (k, v) in headers.iter() {
        if k.as_str().eq_ignore_ascii_case("host") {
            continue;
        }
        builder = builder.header(k, v);
    }

    let upstream_req = match builder.body(Full::new(body_bytes)) {
        Ok(r) => r,
        Err(_) => return text_response(StatusCode::BAD_GATEWAY, "Invalid upstream request"),
    };

    match client.request(upstream_req).await {
        Ok(resp) => {
            let status = resp.status();
            let resp_headers = resp.headers().clone();
            let bytes = resp
                .into_body()
                .collect()
                .await
                .map(|c| c.to_bytes())
                .unwrap_or_default();
            let mut out = Response::builder().status(status);
            for (k, v) in resp_headers.iter() {
                out = out.header(k, v);
            }
            out.body(Full::new(bytes))
                .unwrap_or_else(|_| text_response(StatusCode::BAD_GATEWAY, "Proxy build error"))
        }
        Err(e) => text_response(
            StatusCode::BAD_GATEWAY,
            &format!("Ranway upstream unreachable on 127.0.0.1:{}: {}", port, e),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn port_allocator_prevents_collisions_across_services() {
        let alloc = PortAllocator::new();
        let first = alloc.allocate("svc-a", Some(45123), true).unwrap();
        let second = alloc.allocate("svc-b", Some(first.resolved_port), true).unwrap();
        assert_ne!(first.resolved_port, second.resolved_port);
        assert!(second.reassigned);

        // With auto_port=false, conflict errors cleanly
        let err = alloc.allocate("svc-c", Some(first.resolved_port), false);
        assert!(err.is_err());

        alloc.release("svc-a");
        let reused = alloc.allocate("svc-c", Some(first.resolved_port), false).unwrap();
        assert_eq!(reused.resolved_port, first.resolved_port);
    }

    #[tokio::test]
    async fn rust_static_server_serves_files_and_stops_cleanly() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<h1>Hello DevDock</h1>").unwrap();
        std::fs::write(dir.path().join("style.css"), "body { color: #182c39; }").unwrap();

        let mgr = StaticServerManager::new();
        let port = mgr
            .start_site("static-1", dir.path().to_path_buf(), 0, false)
            .await
            .unwrap();
        assert!(port > 0);

        let html = reqwest::get(format!("http://127.0.0.1:{}/", port))
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(html, "<h1>Hello DevDock</h1>");

        let css_resp = reqwest::get(format!("http://127.0.0.1:{}/style.css", port))
            .await
            .unwrap();
        assert_eq!(css_resp.status(), StatusCode::OK);
        assert!(css_resp
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/css"));

        assert!(mgr.stop_site("static-1"));
        assert!(mgr.is_running("static-1").is_none());
    }

    #[tokio::test]
    async fn static_server_renders_directory_index_and_proxy_routes_subdomain() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("landing.html"), "<p>Landing OK</p>").unwrap();

        let static_mgr = StaticServerManager::new();
        let target_port = static_mgr
            .start_site("static-idx", dir.path().to_path_buf(), 0, false)
            .await
            .unwrap();

        // Directory without index.html renders clickable index listing landing.html
        let idx_html = reqwest::get(format!("http://127.0.0.1:{}/", target_port))
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(idx_html.contains("landing.html"));

        // Local proxy routes `Host: demo.localhost` directly to `target_port`
        let proxy = LocalProxyServer::new();
        let proxy_port = proxy.start(0).await.unwrap();
        proxy.register_route("demo", target_port);

        let client = reqwest::Client::new();
        let proxied = client
            .get(format!("http://127.0.0.1:{}/landing.html", proxy_port))
            .header("Host", format!("demo.localhost:{}", proxy_port))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(proxied, "<p>Landing OK</p>");

        // Active listening ports scanner detects our live static port
        let mut managed = HashMap::new();
        managed.insert(target_port, "Static Demo".to_string());
        let ports = list_listening_ports(&managed).unwrap();
        assert!(ports.iter().any(|p| p.port == target_port && p.managed_by_devdock));

        proxy.stop();
        static_mgr.stop_all();
    }
}
