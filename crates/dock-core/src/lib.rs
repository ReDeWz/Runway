pub mod api_scanner;
pub mod catalog;
pub mod database;
pub mod detector;
pub mod env;
pub mod error;
pub mod extensions;
pub mod gpu;
pub mod inspector;
pub mod models;
pub mod network;
pub mod orchestrator;
pub mod ports;
pub mod process;
pub mod telemetry;

/// Hexagonal architecture layer facades for clear boundaries and scalability.
pub mod domain {
    pub use crate::error::{DockError, DockResult};
    pub use crate::models::*;
    pub use crate::ports::*;
}

pub mod application {
    pub use crate::extensions::ExtensionRegistry;
    pub use crate::orchestrator::DevDockEngine;
}

pub mod adapters {
    pub use crate::api_scanner::{devdock_platform_endpoints, execute_api_probe, StaticApiScanner};
    pub use crate::catalog::CatalogStore;
    pub use crate::database::DatabaseOrchestrator;
    pub use crate::detector::{inspect_project_folder, scan_root_candidates};
    pub use crate::gpu::GpuMonitor;
    pub use crate::inspector::FsProjectInspector;
    pub use crate::network::{
        kill_external_pid, list_listening_ports, listening_ports_by_pid, LocalProxyServer,
        PortAllocator, StaticServerManager,
    };
    pub use crate::process::{LogStore, ProcessManager};
    pub use crate::telemetry::TelemetryMonitor;
}

pub use error::{DockError, DockResult};
pub use orchestrator::DevDockEngine;
