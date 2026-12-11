use crate::error::{DockError, DockResult};
use crate::models::{HealthCheck, HealthCheckKind, LogEntry, LogStream, RuntimeStatus};
use chrono::Utc;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::broadcast;

#[cfg(windows)]
mod win_job {
    use crate::error::{DockError, DockResult};
    use std::mem::size_of;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_ALL_ACCESS};

    /// Owns a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    /// When dropped or explicitly terminated, Windows guarantees every descendant
    /// process in the job tree (`cmd.exe`, `node.exe`, `esbuild.exe`, `java.exe`, etc.)
    /// is terminated immediately with zero zombie processes left behind.
    pub struct JobGuard {
        handle: HANDLE,
    }

    // HANDLE is safe to send/sync across threads when guarded by synchronization.
    unsafe impl Send for JobGuard {}
    unsafe impl Sync for JobGuard {}

    impl JobGuard {
        pub fn create_and_assign(pid: u32) -> DockResult<Self> {
            unsafe {
                let job = CreateJobObjectW(null_mut(), null_mut());
                if job.is_null() {
                    return Err(DockError::Process(
                        "CreateJobObjectW failed to allocate Windows job".to_string(),
                    ));
                }

                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(job);
                    return Err(DockError::Process(
                        "SetInformationJobObject failed".to_string(),
                    ));
                }

                let proc_handle = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
                if proc_handle.is_null() {
                    CloseHandle(job);
                    return Err(DockError::Process(format!(
                        "OpenProcess failed for PID {}",
                        pid
                    )));
                }

                let assigned = AssignProcessToJobObject(job, proc_handle);
                CloseHandle(proc_handle);
                if assigned == 0 {
                    CloseHandle(job);
                    return Err(DockError::Process(format!(
                        "AssignProcessToJobObject failed for PID {}",
                        pid
                    )));
                }

                Ok(Self { handle: job })
            }
        }

        pub fn terminate_tree(&self) {
            unsafe {
                if !self.handle.is_null() {
                    let _ = TerminateJobObject(self.handle, 1);
                }
            }
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.handle.is_null() {
                    let _ = TerminateJobObject(self.handle, 1);
                    CloseHandle(self.handle);
                    self.handle = null_mut();
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod win_job {
    use crate::error::DockResult;
    pub struct JobGuard;
    impl JobGuard {
        pub fn create_and_assign(_pid: u32) -> DockResult<Self> {
            Ok(Self)
        }
        pub fn terminate_tree(&self) {}
    }
}

use win_job::JobGuard;

/// Bounded per-service ring buffer keeping RAM strictly capped regardless of stdout volume.
pub struct LogStore {
    max_per_service: usize,
    seq: AtomicU64,
    buffers: Mutex<HashMap<String, VecDeque<LogEntry>>>,
    tx: broadcast::Sender<LogEntry>,
}

impl LogStore {
    pub fn new(max_per_service: usize) -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            max_per_service: max_per_service.max(200),
            seq: AtomicU64::new(1),
            buffers: Mutex::new(HashMap::new()),
            tx,
        }
    }

    pub fn push(&self, project_id: &str, service_id: &str, stream: LogStream, line: String) {
        let Some(line) = clean_log_line(&line) else { return };
        let entry = LogEntry {
            id: self.seq.fetch_add(1, Ordering::Relaxed),
            timestamp_ms: Utc::now().timestamp_millis(),
            service_id: service_id.to_string(),
            project_id: project_id.to_string(),
            stream,
            line,
        };
        {
            let mut map = self.buffers.lock().expect("log store poisoned");
            let buf = map
                .entry(service_id.to_string())
                .or_insert_with(|| VecDeque::with_capacity(self.max_per_service.min(512)));
            if buf.len() >= self.max_per_service {
                buf.pop_front();
            }
            buf.push_back(entry.clone());
        }
        let _ = self.tx.send(entry);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LogEntry> {
        self.tx.subscribe()
    }

    pub fn get_logs(&self, service_id: &str, after_id: Option<u64>, limit: usize) -> Vec<LogEntry> {
        let map = self.buffers.lock().expect("log store poisoned");
        let Some(buf) = map.get(service_id) else {
            return Vec::new();
        };
        let matching: Vec<&LogEntry> = buf
            .iter()
            .filter(|e| after_id.map_or(true, |cursor| e.id > cursor))
            .collect();
        let start = if limit > 0 { matching.len().saturating_sub(limit) } else { 0 };
        matching[start..].iter().copied().cloned().collect()
    }

    pub fn get_project_logs(&self, project_id: &str, limit: usize) -> Vec<LogEntry> {
        let map = self.buffers.lock().expect("log store poisoned");
        let mut refs: Vec<&LogEntry> = map
            .values()
            .flat_map(|q| q.iter())
            .filter(|e| e.project_id == project_id)
            .collect();
        refs.sort_unstable_by_key(|e| e.id);
        let start = if limit > 0 { refs.len().saturating_sub(limit) } else { 0 };
        refs[start..].iter().copied().cloned().collect()
    }

    pub fn clear(&self, service_id: &str) {
        let mut map = self.buffers.lock().expect("log store poisoned");
        if let Some(buf) = map.get_mut(service_id) {
            buf.clear();
        }
    }
}

pub struct ManagedProcess {
    pub service_id: String,
    pub project_id: String,
    pub pid: u32,
    pub resolved_port: Option<u16>,
    pub started_at: String,
    pub status: RuntimeStatus,
    pub exit_code: Option<i32>,
    pub last_error: Option<String>,
    job: Option<JobGuard>,
    child: Option<Arc<tokio::sync::Mutex<Child>>>,
}

pub struct ProcessManager {
    processes: Arc<Mutex<HashMap<String, ManagedProcess>>>,
    logs: Arc<LogStore>,
}

impl ProcessManager {
    pub fn new(logs: Arc<LogStore>) -> Self {
        Self {
            processes: Arc::new(Mutex::new(HashMap::new())),
            logs,
        }
    }

    pub fn logs(&self) -> Arc<LogStore> {
        Arc::clone(&self.logs)
    }

    /// Spawn a shell command inside a Windows Job Object with `CREATE_NO_WINDOW`.
    pub async fn spawn_command(
        &self,
        project_id: &str,
        service_id: &str,
        working_dir: &Path,
        command_line: &str,
        env_vars: &BTreeMap<String, String>,
        resolved_port: Option<u16>,
    ) -> DockResult<u32> {
        if !working_dir.exists() {
            return Err(DockError::NotFound(format!(
                "Working directory does not exist: {}",
                working_dir.display()
            )));
        }

        // Cleanly stop any existing process for this service ID first.
        let _ = self.stop(service_id).await;

        self.logs.push(
            project_id,
            service_id,
            LogStream::System,
            format!(
                "[Ranway] Starting in {}: {}",
                working_dir.display(),
                command_line
            ),
        );

        let mut cmd = build_shell_command(command_line, working_dir);
        cmd.envs(env_vars)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            DockError::Process(format!("Failed to spawn '{}': {}", command_line, e))
        })?;

        let pid = child.id().ok_or_else(|| {
            DockError::Process("Spawned process did not return a PID".to_string())
        })?;

        // Attach to Windows Job Object immediately so the full tree can always be cleaned up.
        let job = match JobGuard::create_and_assign(pid) {
            Ok(j) => Some(j),
            Err(e) => {
                self.logs.push(
                    project_id,
                    service_id,
                    LogStream::System,
                    format!("[Ranway] Note: Job Object attach skipped ({})", e),
                );
                None
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child_arc = Arc::new(tokio::sync::Mutex::new(child));

        {
            let mut guard = self.processes.lock().expect("processes lock poisoned");
            guard.insert(
                service_id.to_string(),
                ManagedProcess {
                    service_id: service_id.to_string(),
                    project_id: project_id.to_string(),
                    pid,
                    resolved_port,
                    started_at: Utc::now().to_rfc3339(),
                    status: RuntimeStatus::Running,
                    exit_code: None,
                    last_error: None,
                    job,
                    child: Some(Arc::clone(&child_arc)),
                },
            );
        }

        if let Some(out) = stdout {
            let logs_c = Arc::clone(&self.logs);
            let pid_s = project_id.to_string();
            let sid_s = service_id.to_string();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    logs_c.push(&pid_s, &sid_s, LogStream::Stdout, line);
                }
            });
        }

        if let Some(err) = stderr {
            let logs_c = Arc::clone(&self.logs);
            let pid_s = project_id.to_string();
            let sid_s = service_id.to_string();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    logs_c.push(&pid_s, &sid_s, LogStream::Stderr, line);
                }
            });
        }

        // Background exit watcher
        let procs_c = Arc::clone(&self.processes);
        let logs_c = Arc::clone(&self.logs);
        let pid_s = project_id.to_string();
        let sid_s = service_id.to_string();
        let child_wait = Arc::clone(&child_arc);
        tokio::spawn(async move {
            let status_res = {
                let mut ch = child_wait.lock().await;
                ch.wait().await
            };
            let (code, msg) = match status_res {
                Ok(st) => (st.code(), format!("[Ranway] Process exited with code {:?}", st.code())),
                Err(e) => (None, format!("[Ranway] Process wait error: {}", e)),
            };

            let mut guard = procs_c.lock().expect("processes lock poisoned");
            if let Some(proc_entry) = guard.get_mut(&sid_s) {
                if proc_entry.pid == pid {
                    let was_stopping = proc_entry.status == RuntimeStatus::Stopping;
                    proc_entry.exit_code = code;
                    proc_entry.child = None;
                    proc_entry.job = None;
                    if was_stopping || code == Some(0) {
                        proc_entry.status = RuntimeStatus::Stopped;
                    } else {
                        proc_entry.status = RuntimeStatus::Error;
                        proc_entry.last_error = Some(msg.clone());
                    }
                    logs_c.push(&pid_s, &sid_s, LogStream::System, msg);
                }
            }
        });

        Ok(pid)
    }

    pub async fn stop(&self, service_id: &str) -> DockResult<()> {
        let (job, child_opt, pid_opt, project_id) = {
            let mut guard = self.processes.lock().expect("processes lock poisoned");
            let Some(entry) = guard.get_mut(service_id) else {
                return Ok(());
            };
            if entry.status == RuntimeStatus::Stopped {
                return Ok(());
            }
            entry.status = RuntimeStatus::Stopping;
            (
                entry.job.take(),
                entry.child.take(),
                Some(entry.pid),
                entry.project_id.clone(),
            )
        };

        self.logs.push(
            &project_id,
            service_id,
            LogStream::System,
            "[Ranway] Stopping process tree...".to_string(),
        );

        // Terminate the entire Windows Job Object tree cleanly & immediately.
        if let Some(j) = job {
            j.terminate_tree();
            drop(j);
        } else if let Some(pid) = pid_opt {
            // Fallback taskkill /T /F if Job Object wasn't attached
            #[cfg(windows)]
            {
                let mut tk = Command::new("taskkill");
                tk.args(["/PID", &pid.to_string(), "/T", "/F"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(windows)]
                {
                    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
                    tk.creation_flags(CREATE_NO_WINDOW);
                }
                let _ = tk.status().await;
            }
            #[cfg(not(windows))]
            let _ = pid;
        }

        if let Some(child_arc) = child_opt {
            let mut ch = child_arc.lock().await;
            let _ = tokio::time::timeout(Duration::from_secs(2), ch.kill()).await;
            let _ = tokio::time::timeout(Duration::from_secs(2), ch.wait()).await;
        }

        {
            let mut guard = self.processes.lock().expect("processes lock poisoned");
            if let Some(entry) = guard.get_mut(service_id) {
                entry.status = RuntimeStatus::Stopped;
                entry.last_error = None;
            }
        }

        Ok(())
    }

    pub async fn stop_all(&self) {
        let ids: Vec<String> = {
            let guard = self.processes.lock().expect("processes lock poisoned");
            guard.keys().cloned().collect()
        };
        for id in ids {
            let _ = self.stop(&id).await;
        }
    }

    pub fn snapshot(&self, service_id: &str) -> Option<(RuntimeStatus, u32, Option<u16>, String, Option<i32>, Option<String>)> {
        let guard = self.processes.lock().expect("processes lock poisoned");
        guard.get(service_id).map(|p| {
            (
                p.status.clone(),
                p.pid,
                p.resolved_port,
                p.started_at.clone(),
                p.exit_code,
                p.last_error.clone(),
            )
        })
    }

    pub fn running_pids(&self) -> HashMap<String, u32> {
        let guard = self.processes.lock().expect("processes lock poisoned");
        guard
            .iter()
            .filter(|(_, p)| matches!(p.status, RuntimeStatus::Running | RuntimeStatus::Starting))
            .map(|(k, p)| (k.clone(), p.pid))
            .collect()
    }
}

/// Wait until a TCP port or HTTP endpoint responds, or until `timeout` expires.
pub async fn wait_for_health_check(check: &HealthCheck) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(check.timeout_secs.max(2));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .ok();

    while tokio::time::Instant::now() < deadline {
        match check.kind {
            HealthCheckKind::Tcp => {
                if TcpStream::connect((check.host.as_str(), check.port))
                    .await
                    .is_ok()
                {
                    return true;
                }
            }
            HealthCheckKind::Http => {
                if let Some(ref c) = client {
                    let path = check.path.as_deref().unwrap_or("/");
                    let url = format!("http://{}:{}{}", check.host, check.port, path);
                    if let Ok(resp) = c.get(&url).send().await {
                        if resp.status().as_u16() < 500 {
                            return true;
                        }
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
    false
}

fn build_shell_command(command_line: &str, working_dir: &Path) -> Command {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/D", "/S", "/C", command_line])
            .current_dir(working_dir)
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", command_line]).current_dir(working_dir);
        cmd
    }
}

/// Turns raw terminal output into a plain log line: removes ANSI escape sequences
/// (colors, cursor/erase codes) and, for `\r`-redrawn progress output (cargo, npm),
/// keeps only the final visible frame. Returns `None` when nothing visible remains.
fn clean_log_line(raw: &str) -> Option<String> {
    let mut plain = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
            continue;
        }
        match chars.peek() {
            // CSI: ESC [ params... final byte in @..~
            Some('[') => {
                chars.next();
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            // OSC: ESC ] ... terminated by BEL or ESC \
            Some(']') => {
                chars.next();
                while let Some(n) = chars.next() {
                    if n == '\x07' || (n == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {
                chars.next();
            }
        }
    }
    plain
        .split('\r')
        .rev()
        .find(|seg| !seg.trim().is_empty())
        .map(|seg| seg.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn strips_ansi_color_codes_from_log_lines() {
        let store = LogStore::new(10);
        store.push("p", "s", LogStream::Stdout, "  \x1b[32m\x1b[1mVITE\x1b[22m v8.3.5\x1b[39m  ready".into());
        assert_eq!(store.get_logs("s", None, 10)[0].line, "  VITE v8.3.5  ready");
    }

    #[test]
    fn keeps_only_final_frame_of_carriage_return_progress() {
        let store = LogStore::new(10);
        let raw = "\x1b[1m\x1b[96m    Building\x1b[0m [=>  ] 4/384: proc-ma\r                    \r\x1b[1m\x1b[92m   Compiling\x1b[0m phf v0.14.0";
        store.push("p", "s", LogStream::Stderr, raw.into());
        assert_eq!(store.get_logs("s", None, 10)[0].line, "   Compiling phf v0.14.0");
    }

    #[test]
    fn drops_lines_that_are_blank_after_cleanup() {
        let store = LogStore::new(10);
        store.push("p", "s", LogStream::Stdout, "   \r\x1b[2K".into());
        store.push("p", "s", LogStream::Stdout, "".into());
        assert!(store.get_logs("s", None, 10).is_empty());
    }

    #[test]
    fn ring_buffer_caps_memory_at_max_lines() {
        let store = LogStore::new(200);
        for i in 0..350 {
            store.push("p1", "s1", LogStream::Stdout, format!("line-{}", i));
        }
        let logs = store.get_logs("s1", None, 500);
        assert_eq!(logs.len(), 200);
        assert_eq!(logs.first().unwrap().line, "line-150");
        assert_eq!(logs.last().unwrap().line, "line-349");
    }

    #[tokio::test]
    async fn spawns_captures_stdout_and_terminates_tree_cleanly() {
        let dir = tempdir().unwrap();
        let logs = Arc::new(LogStore::new(200));
        let mgr = ProcessManager::new(Arc::clone(&logs));

        let pid = mgr
            .spawn_command(
                "proj-test",
                "svc-test",
                dir.path(),
                "echo DEVDOCK_READY && ping -n 10 127.0.0.1 >nul",
                &BTreeMap::new(),
                None,
            )
            .await
            .unwrap();
        assert!(pid > 0);

        tokio::time::sleep(Duration::from_millis(450)).await;
        let captured = logs.get_logs("svc-test", None, 50);
        assert!(
            captured.iter().any(|l| l.line.contains("DEVDOCK_READY")),
            "Expected stdout capture, got: {:?}",
            captured
        );

        mgr.stop("svc-test").await.unwrap();
        let snap = mgr.snapshot("svc-test").unwrap();
        assert_eq!(snap.0, RuntimeStatus::Stopped);
    }
}
