use crate::catalog::CatalogStore;
use crate::detector::slugify;
use crate::error::{DockError, DockResult};
use crate::models::{ExtensionAction, ExtensionKind, ExtensionManifest};
use crate::ports::ExtensionRegistryPort;
use std::path::PathBuf;
use std::sync::Arc;

/// Manages built-in extensions plus user-authored custom JSON extensions loaded from
/// `<extensions_dir>/<slug>/extension.json`.
pub struct ExtensionRegistry {
    catalog: Arc<CatalogStore>,
    extensions_dir: PathBuf,
}

impl ExtensionRegistry {
    pub fn new(catalog: Arc<CatalogStore>, extensions_dir: PathBuf) -> Self {
        Self {
            catalog,
            extensions_dir,
        }
    }

    pub fn extensions_dir(&self) -> &PathBuf {
        &self.extensions_dir
    }

    fn builtin_manifests(&self) -> Vec<ExtensionManifest> {
        vec![
            ExtensionManifest {
                id: "project-inspector".to_string(),
                name: "Project Inspector (Files, 3D & API)".to_string(),
                version: "1.0.0".to_string(),
                author: "Ranway Core".to_string(),
                category: "Analysis".to_string(),
                description: "Inspect every file, byte size, disk footprint, lines of code, interactive 3D architecture model, and Swagger-style REST API explorer for any linked project.".to_string(),
                kind: ExtensionKind::Builtin,
                enabled: true,
                capabilities: vec![
                    "project_action".to_string(),
                    "workspace_view".to_string(),
                    "3d_model".to_string(),
                    "swagger_api".to_string(),
                ],
                actions: Vec::new(),
                manifest_path: None,
            },
            ExtensionManifest {
                id: "platform-rest-api".to_string(),
                name: "Ranway Platform REST API".to_string(),
                version: "1.0.0".to_string(),
                author: "Ranway Core".to_string(),
                category: "API & Automation".to_string(),
                description: "Expose and test Ranway's local Swagger/OpenAPI REST API (/_devdock/api/*) to inspect projects, metrics, and runtime state from scripts or external tools.".to_string(),
                kind: ExtensionKind::Builtin,
                enabled: true,
                capabilities: vec!["swagger_api".to_string(), "platform_api".to_string()],
                actions: Vec::new(),
                manifest_path: None,
            },
        ]
    }

    fn load_custom_manifests(&self) -> Vec<ExtensionManifest> {
        let mut out = Vec::new();
        if !self.extensions_dir.is_dir() {
            return out;
        }
        let Ok(rd) = std::fs::read_dir(&self.extensions_dir) else {
            return out;
        };
        for entry in rd.flatten() {
            let manifest_file = entry.path().join("extension.json");
            if !manifest_file.is_file() {
                continue;
            }
            if let Ok(raw) = std::fs::read_to_string(&manifest_file) {
                if let Ok(mut parsed) = serde_json::from_str::<ExtensionManifest>(&raw) {
                    parsed.kind = ExtensionKind::CustomCommand;
                    parsed.manifest_path = Some(manifest_file.to_string_lossy().to_string());
                    out.push(parsed);
                }
            }
        }
        out
    }
}

impl ExtensionRegistryPort for ExtensionRegistry {
    fn list_extensions(&self) -> DockResult<Vec<ExtensionManifest>> {
        let mut all = self.builtin_manifests();
        all.extend(self.load_custom_manifests());

        for ext in &mut all {
            if let Some(override_enabled) = self.catalog.get_extension_enabled_override(&ext.id)? {
                ext.enabled = override_enabled;
            }
        }
        Ok(all)
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> DockResult<ExtensionManifest> {
        self.catalog.set_extension_enabled(id, enabled)?;
        self.list_extensions()?
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| DockError::NotFound(format!("Extension {}", id)))
    }

    fn create_custom_extension(
        &self,
        name: &str,
        description: &str,
        command: String,
    ) -> DockResult<ExtensionManifest> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(DockError::InvalidConfig(
                "Extension name cannot be empty".to_string(),
            ));
        }
        let id = slugify(clean_name);
        if id.is_empty() {
            return Err(DockError::InvalidConfig("Invalid extension name".to_string()));
        }

        let dir = self.extensions_dir.join(&id);
        std::fs::create_dir_all(&dir)?;
        let manifest_path = dir.join("extension.json");

        let manifest = ExtensionManifest {
            id: id.clone(),
            name: clean_name.to_string(),
            version: "0.1.0".to_string(),
            author: "User Custom".to_string(),
            category: "Custom Tool".to_string(),
            description: if description.trim().is_empty() {
                "Custom project command extension".to_string()
            } else {
                description.trim().to_string()
            },
            kind: ExtensionKind::CustomCommand,
            enabled: true,
            capabilities: vec!["project_action".to_string()],
            actions: vec![ExtensionAction {
                id: "run".to_string(),
                label: format!("Run {}", clean_name),
                command,
                description: "Executes inside the selected project directory".to_string(),
            }],
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        };

        std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
        self.catalog.set_extension_enabled(&id, true)?;
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn toggles_builtin_and_creates_custom_extension() {
        let dir = tempdir().unwrap();
        let store = Arc::new(CatalogStore::open(&dir.path().join("cat.db")).unwrap());
        let reg = ExtensionRegistry::new(store, dir.path().join("extensions"));

        let list = reg.list_extensions().unwrap();
        assert!(list.iter().any(|e| e.id == "project-inspector" && e.enabled));

        let disabled = reg.set_enabled("project-inspector", false).unwrap();
        assert!(!disabled.enabled);

        let custom = reg
            .create_custom_extension("Git Status", "Show git status", "git status -s".to_string())
            .unwrap();
        assert_eq!(custom.id, "git-status");
        assert!(reg.list_extensions().unwrap().iter().any(|e| e.id == "git-status"));
    }
}
