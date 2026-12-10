use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct GpuSample {
    pub available: bool,
    pub name: Option<String>,
    pub util_percent: f32,
    pub vram_used_mb: f64,
    pub vram_total_mb: f64,
    pub temp_c: Option<u32>,
    pub process_vram_mb: HashMap<u32, f64>,
}

#[cfg(windows)]
mod nvml_win {
    use super::GpuSample;
    use std::collections::HashMap;
    use std::ffi::{c_char, c_void, CStr};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

    type NvmlReturn = i32;
    type NvmlDevice = *mut c_void;
    const NVML_SUCCESS: NvmlReturn = 0;
    const NVML_TEMPERATURE_GPU: u32 = 0;

    #[repr(C)]
    #[derive(Default)]
    struct NvmlUtilization {
        gpu: u32,
        memory: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct NvmlMemory {
        total: u64,
        free: u64,
        used: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlProcessInfoV2 {
        pid: u32,
        used_gpu_memory: u64,
        gpu_instance_id: u32,
        compute_instance_id: u32,
    }

    type FnInit = unsafe extern "C" fn() -> NvmlReturn;
    type FnShutdown = unsafe extern "C" fn() -> NvmlReturn;
    type FnGetHandleByIndex = unsafe extern "C" fn(u32, *mut NvmlDevice) -> NvmlReturn;
    type FnGetName = unsafe extern "C" fn(NvmlDevice, *mut c_char, u32) -> NvmlReturn;
    type FnGetUtil = unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn;
    type FnGetMem = unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn;
    type FnGetTemp = unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> NvmlReturn;
    type FnGetProcs =
        unsafe extern "C" fn(NvmlDevice, *mut u32, *mut NvmlProcessInfoV2) -> NvmlReturn;

    /// Zero-subprocess NVIDIA NVML monitor loaded dynamically from `nvml.dll`.
    /// Sampling GPU util, VRAM, temperature, and per-PID VRAM takes ~0.05 ms with 0 child processes.
    pub struct GpuMonitor {
        lib: HMODULE,
        device: NvmlDevice,
        gpu_name: Option<String>,
        fn_shutdown: Option<FnShutdown>,
        fn_get_util: Option<FnGetUtil>,
        fn_get_mem: Option<FnGetMem>,
        fn_get_temp: Option<FnGetTemp>,
        fn_get_compute_procs: Option<FnGetProcs>,
        fn_get_graphics_procs: Option<FnGetProcs>,
    }

    unsafe impl Send for GpuMonitor {}
    unsafe impl Sync for GpuMonitor {}

    impl GpuMonitor {
        pub fn new() -> Self {
            unsafe {
                let lib = LoadLibraryA(b"nvml.dll\0".as_ptr());
                if lib.is_null() {
                    return Self::empty();
                }

                let init: Option<FnInit> = load_fn(lib, b"nvmlInit_v2\0")
                    .or_else(|| load_fn(lib, b"nvmlInit\0"));
                let shutdown: Option<FnShutdown> = load_fn(lib, b"nvmlShutdown\0");
                let get_handle: Option<FnGetHandleByIndex> =
                    load_fn(lib, b"nvmlDeviceGetHandleByIndex_v2\0")
                        .or_else(|| load_fn(lib, b"nvmlDeviceGetHandleByIndex\0"));

                let (Some(init_fn), Some(handle_fn)) = (init, get_handle) else {
                    FreeLibrary(lib);
                    return Self::empty();
                };

                if init_fn() != NVML_SUCCESS {
                    FreeLibrary(lib);
                    return Self::empty();
                }

                let mut device: NvmlDevice = null_mut();
                if handle_fn(0, &mut device) != NVML_SUCCESS || device.is_null() {
                    if let Some(sd) = shutdown {
                        sd();
                    }
                    FreeLibrary(lib);
                    return Self::empty();
                }

                let gpu_name = load_fn::<FnGetName>(lib, b"nvmlDeviceGetName\0").and_then(|f| {
                    let mut buf = [0i8; 96];
                    if f(device, buf.as_mut_ptr(), buf.len() as u32) == NVML_SUCCESS {
                        CStr::from_ptr(buf.as_ptr())
                            .to_str()
                            .ok()
                            .map(|s| s.to_string())
                    } else {
                        None
                    }
                });

                let fn_get_util = load_fn(lib, b"nvmlDeviceGetUtilizationRates\0");
                let fn_get_mem = load_fn(lib, b"nvmlDeviceGetMemoryInfo\0");
                let fn_get_temp = load_fn(lib, b"nvmlDeviceGetTemperature\0");
                let fn_get_compute_procs =
                    load_fn(lib, b"nvmlDeviceGetComputeRunningProcesses_v3\0")
                        .or_else(|| load_fn(lib, b"nvmlDeviceGetComputeRunningProcesses_v2\0"));
                let fn_get_graphics_procs =
                    load_fn(lib, b"nvmlDeviceGetGraphicsRunningProcesses_v3\0")
                        .or_else(|| load_fn(lib, b"nvmlDeviceGetGraphicsRunningProcesses_v2\0"));

                Self {
                    lib,
                    device,
                    gpu_name,
                    fn_shutdown: shutdown,
                    fn_get_util,
                    fn_get_mem,
                    fn_get_temp,
                    fn_get_compute_procs,
                    fn_get_graphics_procs,
                }
            }
        }

        fn empty() -> Self {
            Self {
                lib: null_mut(),
                device: null_mut(),
                gpu_name: None,
                fn_shutdown: None,
                fn_get_util: None,
                fn_get_mem: None,
                fn_get_temp: None,
                fn_get_compute_procs: None,
                fn_get_graphics_procs: None,
            }
        }

        pub fn sample(&self) -> GpuSample {
            if self.device.is_null() {
                return GpuSample::default();
            }
            unsafe {
                let mut util = NvmlUtilization::default();
                let util_pct = self
                    .fn_get_util
                    .filter(|f| f(self.device, &mut util) == NVML_SUCCESS)
                    .map(|_| util.gpu as f32)
                    .unwrap_or(0.0);

                let mut mem = NvmlMemory::default();
                let (used_mb, total_mb) = self
                    .fn_get_mem
                    .filter(|f| f(self.device, &mut mem) == NVML_SUCCESS)
                    .map(|_| {
                        (
                            (mem.used as f64) / (1024.0 * 1024.0),
                            (mem.total as f64) / (1024.0 * 1024.0),
                        )
                    })
                    .unwrap_or((0.0, 0.0));

                let mut temp = 0u32;
                let temp_c = self
                    .fn_get_temp
                    .filter(|f| {
                        f(self.device, NVML_TEMPERATURE_GPU, &mut temp) == NVML_SUCCESS
                    })
                    .map(|_| temp);

                let mut process_vram_mb: HashMap<u32, f64> = HashMap::new();
                for getter in [self.fn_get_compute_procs, self.fn_get_graphics_procs]
                    .into_iter()
                    .flatten()
                {
                    let mut buf = [NvmlProcessInfoV2::default(); 64];
                    let mut count = buf.len() as u32;
                    let rc = getter(self.device, &mut count, buf.as_mut_ptr());
                    // 0 = SUCCESS, 7 = INSUFFICIENT_SIZE (partial fill still valid for first 64)
                    if rc == NVML_SUCCESS || rc == 7 {
                        let n = (count as usize).min(buf.len());
                        for item in &buf[..n] {
                            // u64::MAX means NVML_VALUE_NOT_AVAILABLE on WDDM
                            if item.pid > 0 && item.used_gpu_memory < (1u64 << 50) {
                                let mb = (item.used_gpu_memory as f64) / (1024.0 * 1024.0);
                                let entry = process_vram_mb.entry(item.pid).or_insert(0.0);
                                if mb > *entry {
                                    *entry = mb;
                                }
                            }
                        }
                    }
                }

                GpuSample {
                    available: total_mb > 0.0,
                    name: self.gpu_name.clone(),
                    util_percent: util_pct,
                    vram_used_mb: (used_mb * 10.0).round() / 10.0,
                    vram_total_mb: (total_mb * 10.0).round() / 10.0,
                    temp_c,
                    process_vram_mb,
                }
            }
        }
    }

    impl Drop for GpuMonitor {
        fn drop(&mut self) {
            unsafe {
                if !self.lib.is_null() {
                    if let Some(sd) = self.fn_shutdown {
                        sd();
                    }
                    FreeLibrary(self.lib);
                    self.lib = null_mut();
                    self.device = null_mut();
                }
            }
        }
    }

    unsafe fn load_fn<T>(lib: HMODULE, symbol: &[u8]) -> Option<T> {
        let ptr = GetProcAddress(lib, symbol.as_ptr())?;
        Some(std::mem::transmute_copy(&ptr))
    }
}

#[cfg(not(windows))]
mod nvml_win {
    use super::GpuSample;
    pub struct GpuMonitor;
    impl GpuMonitor {
        pub fn new() -> Self {
            Self
        }
        pub fn sample(&self) -> GpuSample {
            GpuSample::default()
        }
    }
}

pub use nvml_win::GpuMonitor;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_gpu_without_panicking_and_detects_nvidia_when_present() {
        let mon = GpuMonitor::new();
        let s = mon.sample();
        if std::path::Path::new(r"C:\Windows\System32\nvml.dll").exists() {
            assert!(s.available, "Expected NVML GPU to be detected");
            assert!(s.vram_total_mb > 1000.0);
            assert!(s.name.is_some());
        }
    }
}
