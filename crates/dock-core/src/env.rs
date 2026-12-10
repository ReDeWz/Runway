use crate::error::DockResult;
use crate::models::{EcoProfile, EnvEntry, ServiceRuntime};
use std::collections::BTreeMap;
use std::path::Path;

/// Parse a `.env` file into ordered key/value entries while tolerating comments,
/// `export KEY=VALUE` prefixes, and single/double quotes.
pub fn parse_env_content(content: &str) -> Vec<EnvEntry> {
    let mut entries = Vec::new();
    let mut pending_comment: Option<String> = None;

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            pending_comment = None;
            continue;
        }
        if let Some(comment) = trimmed.strip_prefix('#') {
            pending_comment = Some(comment.trim().to_string());
            continue;
        }

        let stripped = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        if let Some((raw_key, raw_val)) = stripped.split_once('=') {
            let key = raw_key.trim();
            if key.is_empty() {
                continue;
            }
            let value = unquote_env_value(raw_val.trim());
            entries.push(EnvEntry {
                key: key.to_string(),
                value,
                comment: pending_comment.take(),
            });
        }
    }

    entries
}

fn unquote_env_value(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        return raw[1..raw.len() - 1].to_string();
    }
    // Strip inline unquoted comment (` # ...`)
    if let Some(idx) = raw.find(" #") {
        return raw[..idx].trim_end().to_string();
    }
    raw.to_string()
}

/// Read a `.env` file from disk if present.
pub fn read_env_file(path: &Path) -> DockResult<Vec<EnvEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(parse_env_content(&text))
}

/// Update or write a `.env` file while preserving existing comments and formatting
/// for untouched lines.
pub fn write_env_file(path: &Path, entries: &[EnvEntry]) -> DockResult<()> {
    let mut desired: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in entries {
        if !entry.key.trim().is_empty() {
            desired.insert(entry.key.trim(), entry.value.as_str());
        }
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if path.exists() {
        let existing = std::fs::read_to_string(path)?;
        for raw_line in existing.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                out_lines.push(raw_line.to_string());
                continue;
            }
            let without_export = trimmed.strip_prefix("export ").unwrap_or(trimmed);
            if let Some((raw_key, _)) = without_export.split_once('=') {
                let key = raw_key.trim();
                if let Some(new_val) = desired.get(key) {
                    out_lines.push(format_env_pair(key, new_val));
                    seen.insert(key.to_string());
                }
                // Keys omitted from `entries` are removed cleanly.
            } else {
                out_lines.push(raw_line.to_string());
            }
        }
    }

    for entry in entries {
        let key = entry.key.trim();
        if key.is_empty() || seen.contains(key) {
            continue;
        }
        if let Some(comment) = &entry.comment {
            if !comment.is_empty() {
                out_lines.push(format!("# {}", comment));
            }
        }
        out_lines.push(format_env_pair(key, &entry.value));
    }

    if let Some(parent) = path.parent() {
        if !parent.exists() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut serialized = out_lines.join("\n");
    if !serialized.ends_with('\n') && !serialized.is_empty() {
        serialized.push('\n');
    }
    std::fs::write(path, serialized)?;
    Ok(())
}

fn format_env_pair(key: &str, value: &str) -> String {
    let needs_quotes = value.contains(' ')
        || value.contains('#')
        || value.contains('\t')
        || value.starts_with('"')
        || value.starts_with('\'');
    if needs_quotes {
        format!("{}=\"{}\"", key, value.replace('"', "\\\""))
    } else {
        format!("{}={}", key, value)
    }
}

/// Build the effective runtime environment map for a service, combining:
/// 1. Loaded `.env` file (if configured)
/// 2. Eco Mode memory limits & telemetry suppression
/// 3. Explicit per-service `extra_env` overrides (highest priority)
/// 4. Resolved port environment variable (when dynamically or explicitly bound)
pub fn build_service_env(
    env_file_path: Option<&Path>,
    extra_env: &BTreeMap<String, String>,
    eco: &EcoProfile,
    runtime: &ServiceRuntime,
    port_env_var: Option<&str>,
    resolved_port: Option<u16>,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();

    if let Some(path) = env_file_path {
        if let Ok(entries) = read_env_file(path) {
            for e in entries {
                env.insert(e.key, e.value);
            }
        }
    }

    if eco.disable_telemetry {
        env.entry("NEXT_TELEMETRY_DISABLED".to_string())
            .or_insert_with(|| "1".to_string());
        env.entry("NG_CLI_ANALYTICS".to_string())
            .or_insert_with(|| "false".to_string());
        env.entry("ASTRO_TELEMETRY_DISABLED".to_string())
            .or_insert_with(|| "1".to_string());
        env.entry("NUXT_TELEMETRY_DISABLED".to_string())
            .or_insert_with(|| "1".to_string());
        env.entry("DO_NOT_TRACK".to_string())
            .or_insert_with(|| "1".to_string());
    }

    match runtime {
        ServiceRuntime::Node
        | ServiceRuntime::Npm
        | ServiceRuntime::Pnpm
        | ServiceRuntime::Yarn
        | ServiceRuntime::Bun => {
            if let Some(limit_mb) = eco.node_max_old_space_mb {
                let flag = format!("--max-old-space-size={}", limit_mb);
                let existing = env.get("NODE_OPTIONS").cloned().unwrap_or_default();
                if !existing.contains("--max-old-space-size") {
                    let merged = if existing.trim().is_empty() {
                        flag
                    } else {
                        format!("{} {}", existing.trim(), flag)
                    };
                    env.insert("NODE_OPTIONS".to_string(), merged);
                }
            }
        }
        ServiceRuntime::Maven | ServiceRuntime::Gradle => {
            let mut flags = Vec::new();
            if let Some(xms) = eco.java_xms_mb {
                flags.push(format!("-Xms{}m", xms));
            }
            if let Some(xmx) = eco.java_xmx_mb {
                flags.push(format!("-Xmx{}m", xmx));
            }
            if !flags.is_empty() {
                let existing = env.get("JAVA_TOOL_OPTIONS").cloned().unwrap_or_default();
                if !existing.contains("-Xmx") {
                    let merged = if existing.trim().is_empty() {
                        flags.join(" ")
                    } else {
                        format!("{} {}", existing.trim(), flags.join(" "))
                    };
                    env.insert("JAVA_TOOL_OPTIONS".to_string(), merged);
                }
            }
        }
        _ => {}
    }

    for (k, v) in extra_env {
        env.insert(k.clone(), v.clone());
    }

    if let (Some(var_name), Some(port)) = (port_env_var, resolved_port) {
        if !var_name.trim().is_empty() {
            env.insert(var_name.to_string(), port.to_string());
        }
    }

    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_and_updates_env_file_preserving_comments() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(".env.local");
        std::fs::write(
            &path,
            "# Database config\nPORT=3000\nexport DB_URL=\"postgres://localhost:5432/app\"\nAPI_KEY=secret # inline\n",
        )
        .unwrap();

        let mut parsed = read_env_file(&path).unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].key, "PORT");
        assert_eq!(parsed[0].value, "3000");
        assert_eq!(parsed[1].value, "postgres://localhost:5432/app");
        assert_eq!(parsed[2].value, "secret");

        parsed[0].value = "3001".to_string();
        parsed.push(EnvEntry {
            key: "NEW_VAR".to_string(),
            value: "hello world".to_string(),
            comment: Some("Added by Ranway".to_string()),
        });
        write_env_file(&path, &parsed).unwrap();

        let updated_raw = std::fs::read_to_string(&path).unwrap();
        assert!(updated_raw.contains("# Database config"));
        assert!(updated_raw.contains("PORT=3001"));
        assert!(updated_raw.contains("NEW_VAR=\"hello world\""));
    }

    #[test]
    fn injects_eco_mode_limits_for_node_and_java() {
        let eco = EcoProfile {
            node_max_old_space_mb: Some(768),
            java_xms_mb: Some(128),
            java_xmx_mb: Some(512),
            disable_telemetry: true,
            ..Default::default()
        };

        let node_env = build_service_env(
            None,
            &BTreeMap::new(),
            &eco,
            &ServiceRuntime::Npm,
            Some("PORT"),
            Some(3015),
        );
        assert_eq!(
            node_env.get("NODE_OPTIONS").map(String::as_str),
            Some("--max-old-space-size=768")
        );
        assert_eq!(
            node_env.get("NEXT_TELEMETRY_DISABLED").map(String::as_str),
            Some("1")
        );
        assert_eq!(node_env.get("PORT").map(String::as_str), Some("3015"));

        let java_env = build_service_env(
            None,
            &BTreeMap::new(),
            &eco,
            &ServiceRuntime::Maven,
            Some("SERVER_PORT"),
            Some(8085),
        );
        assert_eq!(
            java_env.get("JAVA_TOOL_OPTIONS").map(String::as_str),
            Some("-Xms128m -Xmx512m")
        );
        assert_eq!(
            java_env.get("SERVER_PORT").map(String::as_str),
            Some("8085")
        );
    }
}
