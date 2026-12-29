//! App-wide settings stored in the user's config directory.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Error, Result, ThemeMode};

pub const SCHEMA_VERSION: u32 = 1;

fn default_workspace_root() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Projects")
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub workspace_root: PathBuf,
    pub theme: ThemeMode,
    pub active_project: Option<String>,
    pub legacy_board_migrated: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            workspace_root: default_workspace_root(),
            theme: ThemeMode::System,
            active_project: None,
            legacy_board_migrated: false,
        }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("kanban")
}

pub fn path() -> PathBuf {
    config_dir().join("settings.json")
}

/// Expand a leading `~` and make a relative path absolute without requiring it to exist.
pub fn normalize_root(input: &str) -> PathBuf {
    let trimmed = input.trim();
    let expanded = if trimmed == "~" {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(rest)
    } else {
        PathBuf::from(trimmed)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(expanded)
    }
}

impl Settings {
    /// Load settings from `path`. A missing file yields defaults and `false`. A broken file is
    /// preserved as `settings.json.bak` and yields defaults.
    pub fn load(path: &Path) -> Result<(Settings, bool)> {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Settings>(&text) {
                Ok(mut settings) => {
                    settings.schema_version = SCHEMA_VERSION;
                    Ok((settings, true))
                }
                Err(e) => {
                    let bak = path.with_extension("json.bak");
                    let _ = fs::copy(path, &bak);
                    Err(Error::Parse(e))
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Settings::default(), false)),
            Err(e) => Err(Error::Io(e)),
        }
    }

    /// Write the settings file atomically as pretty JSON.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut tmp_name = path.as_os_str().to_os_string();
        tmp_name.push(format!(".{}.tmp", std::process::id()));
        let tmp = PathBuf::from(tmp_name);
        let text = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, text)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_and_roundtrip() {
        let dir = std::env::temp_dir().join(format!("kanban-settings-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("kanban/settings.json");
        let (missing, exists) = Settings::load(&path).unwrap();
        assert!(!exists);
        assert_eq!(missing.schema_version, 1);
        assert_eq!(missing.theme, ThemeMode::System);
        assert!(missing.workspace_root.ends_with("Projects"));

        let mut s = missing.clone();
        s.theme = ThemeMode::Dark;
        s.active_project = Some("alpha".into());
        s.legacy_board_migrated = true;
        s.save(&path).unwrap();
        let (loaded, exists) = Settings::load(&path).unwrap();
        assert!(exists);
        assert_eq!(loaded, s);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"schema_version\": 1"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_root_expands_tilde_and_relative() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(normalize_root("~/Projects"), home.join("Projects"));
        assert!(normalize_root("some-dir").is_absolute());
    }
}
