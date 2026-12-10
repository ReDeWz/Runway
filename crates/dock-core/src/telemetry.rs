use crate::catalog::normalize_path_key;
use crate::gpu::GpuMonitor;
use crate::models::{Project, ServiceConfig, ServiceKind, ServiceRuntime, SystemTelemetry};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

#[derive(Debug, Clone, Default)]
pub struct TreeUsage {
    pub cpu_percent: f32,
    pub memory_mb: f64,
    pub gpu_memory_mb: f64,
    pub process_count: usize,
}

#[derive(Debug, Clone)]
pub struct ExternalServiceMatch {
    pub service_id: String,
    pub project_id: String,
    pub pid: u32,
    pub resolved_port: Option<u16>,
    pub usage: TreeUsage,
}

/// Ignored shell/IDE/system executables that must NEVER be mistaken for a running project server.
const IGNORED_EXES: &[&str] = &[
    "code.exe", "antigravity.exe", "cursor.exe", "explorer.exe", "cmd.exe", "powershell.exe",
    "pwsh.exe", "wt.exe", "windowsterminal.exe", "conhost.exe", "openconsole.exe", "git.exe",
    "ssh.exe", "ranway.exe", "devdock-app.exe", "devdock-cli.exe", "msedgewebview2.exe", "chrome.exe",
    "msedge.exe", "firefox.exe", "claude.exe", "chatgpt.exe", "codex.exe", "rg.exe",
    "searchhost.exe", "svchost.exe", "system", "idle",
];

const DEV_RUNTIME_EXES: &[&str] = &[
    "node.exe", "bun.exe", "deno.exe", "java.exe", "javaw.exe", "python.exe", "pythonw.exe",
    "uvicorn.exe", "cargo.exe", "go.exe", "electron.exe", "php.exe", "ruby.exe", "dotnet.exe",
    "postgres.exe", "mysqld.exe", "mariadbd.exe", "mongod.exe", "redis-server.exe",
    "valkey-server.exe", "esbuild.exe",
];

const SERVER_CMD_HINTS: &[&str] = &["vite", "next", "server", "uvicorn", "spring-boot", "bootrun", "ng serve"];

/// Efficient, on-demand process-tree + NVIDIA NVML GPU/VRAM + external project detector.
pub struct TelemetryMonitor {
    sys: Mutex<System>,
    gpu: GpuMonitor,
    self_pid: u32,
}

impl Default for TelemetryMonitor {
    fn default() -> Self { Self::new() }
}

fn proc_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_cwd(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
}

impl TelemetryMonitor {
    pub fn new() -> Self {
        let sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(sysinfo::CpuRefreshKind::everything())
                .with_memory(sysinfo::MemoryRefreshKind::everything())
                .with_processes(proc_refresh_kind()),
        );
        Self { sys: Mutex::new(sys), gpu: GpuMonitor::new(), self_pid: std::process::id() }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sample_with_external(
        &self,
        projects: &[Project],
        managed_service_pids: &HashMap<String, u32>,
        managed_static_ids: &HashSet<String>,
        db_root_pids: &HashMap<String, u32>,
        listening_by_pid: &HashMap<u32, Vec<u16>>,
        running_databases: usize,
        docker_available: bool,
    ) -> (HashMap<String, TreeUsage>, HashMap<String, TreeUsage>, Vec<ExternalServiceMatch>, SystemTelemetry) {
        let mut sys = self.sys.lock().expect("telemetry mutex poisoned");
        sys.refresh_memory();
        sys.refresh_cpu_usage();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, proc_refresh_kind());

        let gpu_sample = self.gpu.sample();
        let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
        for (pid, info) in sys.processes() {
            if let Some(parent) = info.parent() {
                children_map.entry(parent.as_u32()).or_default().push(pid.as_u32());
            }
        }

        let num_cpus = sys.cpus().len().max(1) as f32;
        let compute_tree = |root_pid: u32| -> TreeUsage {
            let mut visited = HashSet::new();
            let mut stack = vec![root_pid];
            let mut u = TreeUsage::default();
            while let Some(curr) = stack.pop() {
                if !visited.insert(curr) { continue; }
                if let Some(p) = sys.process(Pid::from_u32(curr)) {
                    u.cpu_percent += p.cpu_usage() / num_cpus;
                    u.memory_mb += (p.memory() as f64) / (1024.0 * 1024.0);
                    u.process_count += 1;
                }
                if let Some(&vram) = gpu_sample.process_vram_mb.get(&curr) {
                    u.gpu_memory_mb += vram;
                }
                if let Some(kids) = children_map.get(&curr) {
                    stack.extend(kids.iter().copied());
                }
            }
            u.cpu_percent = round1_f32(u.cpu_percent);
            u.memory_mb = round1(u.memory_mb);
            u.gpu_memory_mb = round1(u.gpu_memory_mb);
            u
        };

        let mut owned_pids = HashSet::from([self.self_pid]);
        for &root_pid in managed_service_pids.values().chain(db_root_pids.values()) {
            mark_tree_pids(root_pid, &children_map, &mut owned_pids);
        }

        let (mut managed_ram, mut managed_cpu) = (0.0, 0.0f32);
        let svc_usage: HashMap<String, TreeUsage> = managed_service_pids
            .iter()
            .map(|(sid, &pid)| {
                let u = compute_tree(pid);
                managed_ram += u.memory_mb;
                managed_cpu += u.cpu_percent;
                (sid.clone(), u)
            })
            .collect();
        let db_usage: HashMap<String, TreeUsage> = db_root_pids
            .iter()
            .map(|(did, &pid)| {
                let u = compute_tree(pid);
                managed_ram += u.memory_mb;
                managed_cpu += u.cpu_percent;
                (did.clone(), u)
            })
            .collect();

        let external_matches = detect_external_services(
            &sys,
            &children_map,
            &owned_pids,
            projects,
            managed_service_pids,
            managed_static_ids,
            listening_by_pid,
            &compute_tree,
        );

        let mut active_projects: HashSet<&str> = HashSet::new();
        for proj in projects {
            if proj.services.iter().any(|s| managed_service_pids.contains_key(&s.id) || managed_static_ids.contains(&s.id)) {
                active_projects.insert(proj.id.as_str());
            }
        }
        for ext in &external_matches {
            active_projects.insert(ext.project_id.as_str());
            managed_ram += ext.usage.memory_mb;
            managed_cpu += ext.usage.cpu_percent;
        }

        let (devdock_ram_mb, devdock_cpu_percent) = sys
            .process(Pid::from_u32(self.self_pid))
            .map(|p| ((p.memory() as f64) / (1024.0 * 1024.0), p.cpu_usage() / num_cpus))
            .unwrap_or((0.0, 0.0));

        let telemetry = SystemTelemetry {
            total_ram_mb: round1((sys.total_memory() as f64) / (1024.0 * 1024.0)),
            used_ram_mb: round1((sys.used_memory() as f64) / (1024.0 * 1024.0)),
            global_cpu_percent: round1_f32(sys.global_cpu_usage()),
            gpu_available: gpu_sample.available,
            gpu_name: gpu_sample.name,
            gpu_util_percent: round1_f32(gpu_sample.util_percent),
            vram_used_mb: gpu_sample.vram_used_mb,
            vram_total_mb: gpu_sample.vram_total_mb,
            gpu_temp_c: gpu_sample.temp_c,
            devdock_ram_mb: round1(devdock_ram_mb),
            devdock_cpu_percent: round1_f32(devdock_cpu_percent),
            managed_ram_mb: round1(managed_ram),
            managed_cpu_percent: round1_f32(managed_cpu),
            running_projects: active_projects.len(),
            running_services: managed_service_pids.len() + managed_static_ids.len() + external_matches.len(),
            external_running_services: external_matches.len(),
            running_databases,
            docker_available,
        };
        (svc_usage, db_usage, external_matches, telemetry)
    }
}

struct CandidateProc<'a> {
    pid: u32,
    parent_pid: Option<u32>,
    exe_lower: String,
    cwd_norm: String,
    cmd_norm: String,
    ports: &'a [u16],
}

#[allow(clippy::too_many_arguments)]
fn detect_external_services<F: Fn(u32) -> TreeUsage>(
    sys: &System,
    children_map: &HashMap<u32, Vec<u32>>,
    owned_pids: &HashSet<u32>,
    projects: &[Project],
    managed_service_pids: &HashMap<String, u32>,
    managed_static_ids: &HashSet<String>,
    listening_by_pid: &HashMap<u32, Vec<u16>>,
    compute_tree: &F,
) -> Vec<ExternalServiceMatch> {
    let mut candidates: Vec<CandidateProc<'_>> = Vec::new();
    let mut pid_to_idx: HashMap<u32, usize> = HashMap::new();

    for (pid, proc_info) in sys.processes() {
        let p = pid.as_u32();
        if owned_pids.contains(&p) || p <= 4 { continue; }
        let exe_lower = proc_info.name().to_string_lossy().to_lowercase();
        if IGNORED_EXES.contains(&exe_lower.as_str()) { continue; }
        let ports = listening_by_pid.get(&p).map(Vec::as_slice).unwrap_or(&[]);
        if ports.is_empty() && !DEV_RUNTIME_EXES.contains(&exe_lower.as_str()) { continue; }

        let cmd_norm = proc_info
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
            .replace('/', "\\")
            .to_lowercase();
        if cmd_norm.contains(".agent-bridge") || cmd_norm.contains("gradledaemon") { continue; }

        let cwd_norm = proc_info.cwd().map(|c| normalize_path_key(&c.to_string_lossy())).unwrap_or_default();
        pid_to_idx.insert(p, candidates.len());
        candidates.push(CandidateProc {
            pid: p,
            parent_pid: proc_info.parent().map(|pp| pp.as_u32()),
            exe_lower,
            cwd_norm,
            cmd_norm,
            ports,
        });
    }

    let mut claimed_pids: HashSet<u32> = HashSet::new();
    let mut matches: Vec<ExternalServiceMatch> = Vec::new();

    for proj in projects {
        let root_norm = normalize_path_key(&proj.root_path);
        if root_norm.len() < 4 { continue; }
        let root_prefix = format!("{}\\", root_norm);

        for svc in &proj.services {
            if managed_service_pids.contains_key(&svc.id)
                || managed_static_ids.contains(&svc.id)
                || svc.runtime == ServiceRuntime::RustStatic
            {
                continue;
            }
            let svc_dir = if svc.working_dir == "." || svc.working_dir.is_empty() {
                root_norm.clone()
            } else {
                normalize_path_key(&PathBuf::from(&proj.root_path).join(&svc.working_dir).to_string_lossy())
            };
            let svc_prefix = format!("{}\\", svc_dir);
            let name_l = svc.name.to_lowercase();
            let dev_l = svc.dev_command.to_lowercase();

            let best = candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| !claimed_pids.contains(&c.pid))
                .filter_map(|(idx, c)| {
                    let s = score_process(c, proj.services.len(), svc, &name_l, &dev_l, &root_norm, &root_prefix, &svc_dir, &svc_prefix);
                    (s > 0).then_some((s, idx))
                })
                .max_by_key(|(s, _)| *s);

            if let Some((_, best_idx)) = best {
                let matched = &candidates[best_idx];
                let mut root_pid = matched.pid;
                let mut curr_parent = matched.parent_pid;
                while let Some(pp) = curr_parent {
                    if let Some(&pidx) = pid_to_idx.get(&pp) {
                        let pc = &candidates[pidx];
                        let in_proj = path_matches(&pc.cwd_norm, &root_norm, &root_prefix) || pc.cmd_norm.contains(&root_norm);
                        if in_proj && !claimed_pids.contains(&pc.pid) {
                            root_pid = pc.pid;
                            curr_parent = pc.parent_pid;
                            continue;
                        }
                    }
                    break;
                }

                let resolved_port = matched
                    .ports
                    .first()
                    .copied()
                    .or_else(|| find_tree_listening_port(root_pid, children_map, listening_by_pid))
                    .or(svc.port);

                mark_tree_pids(root_pid, children_map, &mut claimed_pids);
                matches.push(ExternalServiceMatch {
                    service_id: svc.id.clone(),
                    project_id: proj.id.clone(),
                    pid: root_pid,
                    resolved_port,
                    usage: compute_tree(root_pid),
                });
            }
        }
    }
    matches
}

#[allow(clippy::too_many_arguments)]
fn score_process(
    c: &CandidateProc<'_>,
    proj_svc_count: usize,
    svc: &ServiceConfig,
    name_l: &str,
    dev_l: &str,
    root_norm: &str,
    root_prefix: &str,
    svc_dir: &str,
    svc_prefix: &str,
) -> i32 {
    let cwd_in_svc = path_matches(&c.cwd_norm, svc_dir, svc_prefix);
    let cmd_in_svc = c.cmd_norm.contains(svc_dir);
    let cwd_in_root = path_matches(&c.cwd_norm, root_norm, root_prefix);
    let cmd_in_root = c.cmd_norm.contains(root_norm);
    let port_exact = svc.port.is_some_and(|p| c.ports.contains(&p));

    if !(cwd_in_svc || cmd_in_svc || cwd_in_root || cmd_in_root) {
        if port_exact {
            let port = svc.port.unwrap_or(0);
            if port >= 4000 && !matches!(port, 5173 | 8080 | 8000) && dev_l.contains("server.js") && c.cmd_norm.contains("server.js") {
                return 60;
            }
        }
        return 0;
    }
    if !runtime_compatible(&c.exe_lower, &svc.runtime) {
        return 0;
    }

    let kw_match = service_keyword_matches(name_l, dev_l, &c.cmd_norm);
    let mut score = (if cwd_in_svc { 55 } else { 0 }) + (if cmd_in_svc { 45 } else { 0 });
    if proj_svc_count == 1 && (cwd_in_root || cmd_in_root) {
        score += 40;
    } else if proj_svc_count > 1 && !cwd_in_svc && !cmd_in_svc {
        if port_exact { score += 50; }
        else if kw_match { score += 35; }
        else { return 0; }
    }
    if !c.ports.is_empty() {
        score += 25 + if c.ports.iter().any(|&p| (80..49152).contains(&p)) { 25 } else { 0 };
    }
    if port_exact { score += 30; }
    if kw_match { score += 35; }

    let is_desktop_or_worker = matches!(svc.kind, ServiceKind::Desktop | ServiceKind::Worker);
    if c.ports.is_empty() && !is_desktop_or_worker && !SERVER_CMD_HINTS.iter().any(|h| c.cmd_norm.contains(h)) {
        return 0;
    }
    score
}

fn mark_tree_pids(root_pid: u32, children_map: &HashMap<u32, Vec<u32>>, set: &mut HashSet<u32>) {
    let mut stack = vec![root_pid];
    while let Some(curr) = stack.pop() {
        if set.insert(curr) {
            if let Some(kids) = children_map.get(&curr) {
                stack.extend(kids.iter().copied());
            }
        }
    }
}

fn path_matches(candidate: &str, dir: &str, dir_prefix: &str) -> bool {
    !candidate.is_empty() && (candidate == dir || candidate.starts_with(dir_prefix))
}

fn runtime_compatible(exe_lower: &str, runtime: &ServiceRuntime) -> bool {
    match runtime {
        ServiceRuntime::Node | ServiceRuntime::Npm | ServiceRuntime::Pnpm | ServiceRuntime::Yarn | ServiceRuntime::Bun => {
            matches!(exe_lower, "node.exe" | "bun.exe" | "deno.exe" | "electron.exe" | "esbuild.exe")
        }
        ServiceRuntime::Maven | ServiceRuntime::Gradle => matches!(exe_lower, "java.exe" | "javaw.exe"),
        ServiceRuntime::Python => matches!(exe_lower, "python.exe" | "pythonw.exe" | "uvicorn.exe"),
        ServiceRuntime::Cargo | ServiceRuntime::Go => exe_lower.ends_with(".exe"),
        ServiceRuntime::Shell | ServiceRuntime::Custom => true,
        ServiceRuntime::RustStatic => false,
    }
}

fn service_keyword_matches(name_l: &str, dev_l: &str, cmd_norm: &str) -> bool {
    const CHECKS: &[(&str, &str, &str)] = &[
        ("next", "next", "next"),
        ("vite", "vite", "vite"),
        ("angular", "ng ", "angular"),
        ("tauri", "tauri", "tauri"),
        ("electron", "electron", "electron"),
        ("astro", "astro", "astro"),
    ];
    CHECKS.iter().any(|(nk, dk, ck)| (name_l.contains(nk) || dev_l.contains(dk)) && cmd_norm.contains(ck))
        || (dev_l.contains("server.js") && cmd_norm.contains("server.js"))
        || (dev_l.contains("uvicorn") && cmd_norm.contains("uvicorn"))
}

fn find_tree_listening_port(
    root_pid: u32,
    children_map: &HashMap<u32, Vec<u32>>,
    listening_by_pid: &HashMap<u32, Vec<u16>>,
) -> Option<u16> {
    let (mut visited, mut stack) = (HashSet::new(), vec![root_pid]);
    while let Some(curr) = stack.pop() {
        if !visited.insert(curr) { continue; }
        if let Some(&first) = listening_by_pid.get(&curr).and_then(|v| v.first()) {
            return Some(first);
        }
        if let Some(kids) = children_map.get(&curr) {
            stack.extend(kids.iter().copied());
        }
    }
    None
}

fn round1(v: f64) -> f64 { (v * 10.0).round() / 10.0 }
fn round1_f32(v: f32) -> f32 { (v * 10.0).round() / 10.0 }
