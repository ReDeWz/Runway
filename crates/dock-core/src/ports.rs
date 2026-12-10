use crate::error::DockResult;
use crate::models::{
    ApiEndpoint, ApiProbeRequest, ApiProbeResponse, AppSettings, CodeSearchMatch,
    ExtensionManifest, LaunchPreset, Project, ProjectFileContent, ProjectInspection,
};
use std::path::Path;

/// Hexagonal Port — Persistent project/extension catalog storage.
pub trait CatalogPort: Send + Sync {
    fn list_projects(&self) -> DockResult<Vec<Project>>;
    fn get_project(&self, id: &str) -> DockResult<Project>;
    fn upsert_project(&self, project: Project) -> DockResult<Project>;
    fn delete_project(&self, id: &str) -> DockResult<()>;
    fn list_presets(&self) -> DockResult<Vec<LaunchPreset>>;
    fn upsert_preset(&self, preset: LaunchPreset) -> DockResult<LaunchPreset>;
    fn delete_preset(&self, id: &str) -> DockResult<()>;
    fn get_settings(&self) -> DockResult<AppSettings>;
    fn save_settings(&self, settings: &AppSettings) -> DockResult<()>;
    fn list_enabled_extension_ids(&self) -> DockResult<Vec<String>>;
    fn set_extension_enabled(&self, id: &str, enabled: bool) -> DockResult<()>;
}

/// Hexagonal Port — Deep filesystem, code topology, file viewer/editor, and content search.
pub trait ProjectInspectorPort: Send + Sync {
    fn inspect_project(
        &self,
        project: &Project,
        include_artifacts: bool,
    ) -> DockResult<ProjectInspection>;

    fn read_project_file(
        &self,
        project: &Project,
        rel_path: &str,
    ) -> DockResult<ProjectFileContent>;

    fn write_project_file(
        &self,
        project: &Project,
        rel_path: &str,
        content: &str,
    ) -> DockResult<ProjectFileContent>;

    fn search_project_content(
        &self,
        project: &Project,
        query: &str,
        max_results: usize,
    ) -> DockResult<Vec<CodeSearchMatch>>;
}

/// Hexagonal Port — Multi-stack REST / OpenAPI endpoint discovery & live probing.
pub trait ApiDiscoveryPort: Send + Sync {
    fn discover_endpoints(&self, root: &Path) -> DockResult<Vec<ApiEndpoint>>;
}

/// Hexagonal Port — Extension catalog loader (built-in + custom manifests on disk).
pub trait ExtensionRegistryPort: Send + Sync {
    fn list_extensions(&self) -> DockResult<Vec<ExtensionManifest>>;
    fn set_enabled(&self, id: &str, enabled: bool) -> DockResult<ExtensionManifest>;
    fn create_custom_extension(
        &self,
        name: &str,
        description: &str,
        command: String,
    ) -> DockResult<ExtensionManifest>;
}

/// Helper contract signature for live HTTP endpoint testing (avoids browser CORS issues).
#[allow(dead_code)]
pub type ApiProbeFn = fn(&ApiProbeRequest) -> DockResult<ApiProbeResponse>;
