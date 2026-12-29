//! Workspace discovery: every non-hidden immediate subdirectory is a project.

use std::path::{Path, PathBuf};

use crate::store::Store;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub dir: PathBuf,
}

impl Project {
    pub fn board_path(&self) -> PathBuf {
        board_path(&self.dir)
    }

    pub fn store(&self) -> Store {
        Store::new(self.board_path())
    }
}

pub fn board_path(project_dir: &Path) -> PathBuf {
    project_dir.join(".kanban").join("board.json")
}

/// Project list for a workspace root, sorted case-insensitively by name. Missing or
/// unreadable roots produce an empty list.
pub fn scan(root: &Path) -> Vec<Project> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut projects = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !entry.path().is_dir() {
            continue;
        }
        projects.push(Project {
            name,
            dir: entry.path(),
        });
    }
    projects.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    projects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_filters_hidden_and_sorts() {
        let dir = std::env::temp_dir().join(format!("kanban-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("beta")).unwrap();
        std::fs::create_dir_all(dir.join("Alpha")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("file.txt"), "x").unwrap();

        let names: Vec<String> = scan(&dir).into_iter().map(|p| p.name).collect();
        assert_eq!(names, vec!["Alpha", "beta"]);
        assert_eq!(
            board_path(&dir.join("beta")),
            dir.join("beta").join(".kanban/board.json")
        );
        assert!(scan(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
