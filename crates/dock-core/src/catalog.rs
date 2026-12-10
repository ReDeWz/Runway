use crate::error::{DockError, DockResult};
use crate::models::{AppSettings, LaunchPreset, Project};
use crate::ports::CatalogPort;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct CatalogStore {
    db_path: PathBuf,
    conn: Mutex<Connection>,
    projects_cache: Mutex<Option<Vec<Project>>>,
}

impl CatalogStore {
    pub fn open(db_path: &Path) -> DockResult<Self> {
        if let Some(parent) = db_path.parent() {
            if !parent.exists() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;

        let store = Self {
            db_path: db_path.to_path_buf(),
            conn: Mutex::new(conn),
            projects_cache: Mutex::new(None),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn migrate(&self) -> DockResult<()> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS projects (
                id TEXT PRIMARY KEY,
                root_path TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                favorite INTEGER NOT NULL DEFAULT 0,
                payload_json TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                last_launched_at TEXT
            );

            CREATE TABLE IF NOT EXISTS presets (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS kv_settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS extensions_state (
                id TEXT PRIMARY KEY,
                enabled INTEGER NOT NULL DEFAULT 1,
                updated_at TEXT NOT NULL
            );
            "#,
        )?;
        Ok(())
    }

    pub fn list_projects(&self) -> DockResult<Vec<Project>> {
        if let Some(cached) = self.projects_cache.lock().expect("cache poisoned").as_ref() {
            return Ok(cached.clone());
        }
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT payload_json FROM projects ORDER BY favorite DESC, lower(name) ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut projects = Vec::new();
        for row in rows {
            let json = row?;
            let project: Project = serde_json::from_str(&json)?;
            projects.push(project);
        }
        *self.projects_cache.lock().expect("cache poisoned") = Some(projects.clone());
        Ok(projects)
    }

    pub fn get_project(&self, id: &str) -> DockResult<Project> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let json: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM projects WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        match json {
            Some(payload) => Ok(serde_json::from_str(&payload)?),
            None => Err(DockError::NotFound(format!("Project {}", id))),
        }
    }

    pub fn find_by_root_path(&self, root_path: &str) -> DockResult<Option<Project>> {
        let norm = normalize_path_key(root_path);
        let all = self.list_projects()?;
        Ok(all
            .into_iter()
            .find(|p| normalize_path_key(&p.root_path) == norm))
    }

    pub fn upsert_project(&self, mut project: Project) -> DockResult<Project> {
        let now = Utc::now().to_rfc3339();
        if project.created_at.is_empty() {
            project.created_at = now.clone();
        }
        project.updated_at = now;
        let payload = serde_json::to_string(&project)?;

        let conn = self.conn.lock().expect("catalog mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO projects (id, root_path, name, favorite, payload_json, updated_at, last_launched_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                root_path = excluded.root_path,
                name = excluded.name,
                favorite = excluded.favorite,
                payload_json = excluded.payload_json,
                updated_at = excluded.updated_at,
                last_launched_at = excluded.last_launched_at
            "#,
            params![
                project.id,
                project.root_path,
                project.name,
                if project.favorite { 1 } else { 0 },
                payload,
                project.updated_at,
                project.last_launched_at
            ],
        )?;
        *self.projects_cache.lock().expect("cache poisoned") = None;
        Ok(project)
    }

    pub fn delete_project(&self, id: &str) -> DockResult<()> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let affected = conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        if affected == 0 {
            return Err(DockError::NotFound(format!("Project {}", id)));
        }
        *self.projects_cache.lock().expect("cache poisoned") = None;
        Ok(())
    }

    pub fn mark_launched(&self, id: &str) -> DockResult<Project> {
        let mut project = self.get_project(id)?;
        project.last_launched_at = Some(Utc::now().to_rfc3339());
        self.upsert_project(project)
    }

    pub fn list_presets(&self) -> DockResult<Vec<LaunchPreset>> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let mut stmt = conn.prepare("SELECT payload_json FROM presets ORDER BY lower(name) ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut presets = Vec::new();
        for row in rows {
            presets.push(serde_json::from_str(&row?)?);
        }
        Ok(presets)
    }

    pub fn upsert_preset(&self, preset: LaunchPreset) -> DockResult<LaunchPreset> {
        let payload = serde_json::to_string(&preset)?;
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO presets (id, name, payload_json, created_at)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                payload_json = excluded.payload_json
            "#,
            params![preset.id, preset.name, payload, preset.created_at],
        )?;
        Ok(preset)
    }

    pub fn delete_preset(&self, id: &str) -> DockResult<()> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        conn.execute("DELETE FROM presets WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_settings(&self) -> DockResult<AppSettings> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let value: Option<String> = conn
            .query_row(
                "SELECT value_json FROM kv_settings WHERE key = 'app_settings'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match value {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> DockResult<()> {
        let json = serde_json::to_string(settings)?;
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO kv_settings (key, value_json) VALUES ('app_settings', ?1)
            ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json
            "#,
            params![json],
        )?;
        Ok(())
    }

    pub fn get_extension_enabled_override(&self, id: &str) -> DockResult<Option<bool>> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let val: Option<i32> = conn
            .query_row(
                "SELECT enabled FROM extensions_state WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val.map(|v| v != 0))
    }

    pub fn list_enabled_extension_ids(&self) -> DockResult<Vec<String>> {
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        let mut stmt = conn.prepare("SELECT id FROM extensions_state WHERE enabled = 1")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> DockResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("catalog mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO extensions_state (id, enabled, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled, updated_at = excluded.updated_at
            "#,
            params![id, if enabled { 1 } else { 0 }, now],
        )?;
        Ok(())
    }
}

impl CatalogPort for CatalogStore {
    fn list_projects(&self) -> DockResult<Vec<Project>> {
        self.list_projects()
    }
    fn get_project(&self, id: &str) -> DockResult<Project> {
        self.get_project(id)
    }
    fn upsert_project(&self, project: Project) -> DockResult<Project> {
        self.upsert_project(project)
    }
    fn delete_project(&self, id: &str) -> DockResult<()> {
        self.delete_project(id)
    }
    fn list_presets(&self) -> DockResult<Vec<LaunchPreset>> {
        self.list_presets()
    }
    fn upsert_preset(&self, preset: LaunchPreset) -> DockResult<LaunchPreset> {
        self.upsert_preset(preset)
    }
    fn delete_preset(&self, id: &str) -> DockResult<()> {
        self.delete_preset(id)
    }
    fn get_settings(&self) -> DockResult<AppSettings> {
        self.get_settings()
    }
    fn save_settings(&self, settings: &AppSettings) -> DockResult<()> {
        self.save_settings(settings)
    }
    fn list_enabled_extension_ids(&self) -> DockResult<Vec<String>> {
        self.list_enabled_extension_ids()
    }
    fn set_extension_enabled(&self, id: &str, enabled: bool) -> DockResult<()> {
        self.set_extension_enabled(id, enabled)
    }
}

pub fn normalize_path_key(path: &str) -> String {
    path.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EcoProfile, ProjectCategory};
    use tempfile::tempdir;

    fn sample_project(id: &str, name: &str, root: &str, fav: bool) -> Project {
        Project {
            id: id.to_string(),
            name: name.to_string(),
            root_path: root.to_string(),
            category: ProjectCategory::Web,
            tags: vec!["next".to_string()],
            description: "Sample".to_string(),
            favorite: fav,
            auto_open_browser: true,
            subdomain: Some(name.to_lowercase()),
            eco_profile: EcoProfile::default(),
            services: Vec::new(),
            databases: Vec::new(),
            created_at: String::new(),
            updated_at: String::new(),
            last_launched_at: None,
        }
    }

    #[test]
    fn crud_projects_and_settings_roundtrip() {
        let dir = tempdir().unwrap();
        let store = CatalogStore::open(&dir.path().join("catalog.db")).unwrap();

        let p1 = store
            .upsert_project(sample_project("p1", "Zeta", r"E:\Zeta", false))
            .unwrap();
        let p2 = store
            .upsert_project(sample_project("p2", "Alpha", r"E:\Alpha", true))
            .unwrap();

        let list = store.list_projects().unwrap();
        assert_eq!(list.len(), 2);
        // Favorites come first
        assert_eq!(list[0].id, p2.id);
        assert_eq!(list[1].id, p1.id);

        assert!(store.find_by_root_path(r"e:/alpha/").unwrap().is_some());

        let launched = store.mark_launched("p1").unwrap();
        assert!(launched.last_launched_at.is_some());

        store.delete_project("p1").unwrap();
        assert_eq!(store.list_projects().unwrap().len(), 1);

        let mut settings = store.get_settings().unwrap();
        assert_eq!(settings.theme, "dark");
        settings.theme = "white".to_string();
        settings.proxy_port = 8888;
        store.save_settings(&settings).unwrap();
        assert_eq!(store.get_settings().unwrap().proxy_port, 8888);
        assert_eq!(store.get_settings().unwrap().theme, "white");
    }
}
