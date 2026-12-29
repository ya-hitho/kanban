use crate::model::{Board, Error, Result};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// File metadata used by the GUI to notice external changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    ino: u64,
}

/// A loaded board and an optional user-facing load warning (for a corrupt file).
pub struct LoadedBoard {
    pub board: Board,
    pub warning: Option<String>,
}

/// The board file plus its sidecar lock. Every writer takes the lock, loads the latest
/// file, mutates it, and writes atomically, so a future agent or second instance can
/// share the JSON file safely.
#[derive(Clone, Debug)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stamp(&self) -> Option<Stamp> {
        let meta = fs::metadata(&self.path).ok()?;
        Some(Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
            ino: meta.ino(),
        })
    }

    fn lock_file(&self) -> Result<File> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut lock_name = self.path.as_os_str().to_os_string();
        lock_name.push(".lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(PathBuf::from(lock_name))?;
        file.lock()?;
        Ok(file)
    }

    /// Forgiving load used by the GUI: a broken file is copied to `board.json.bak`
    /// and a fresh default board is returned with a warning.
    pub fn load_report(&self) -> LoadedBoard {
        let path = &self.path;
        match fs::read_to_string(path) {
            Ok(s) => match serde_json::from_str::<Board>(&s) {
                Ok(board) => LoadedBoard {
                    board,
                    warning: None,
                },
                Err(e) => {
                    let bak = path.with_extension("json.bak");
                    let backup_note = match fs::copy(path, &bak) {
                        Ok(_) => format!("Backup saved as {}.", bak.display()),
                        Err(copy_err) => format!("Could not save backup: {copy_err}."),
                    };
                    LoadedBoard {
                        board: Board::default(),
                        warning: Some(format!(
                            "Could not parse {}: {e} {backup_note}",
                            path.display()
                        )),
                    }
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => LoadedBoard {
                board: Board::default(),
                warning: None,
            },
            Err(e) => LoadedBoard {
                board: Board::default(),
                warning: Some(format!("Could not read {}: {e}", path.display())),
            },
        }
    }

    /// Forgiving load without the warning, for callers that only need the board.
    pub fn load(&self) -> Board {
        self.load_report().board
    }

    /// Strict load for tools: a parse or I/O error is returned instead of being
    /// replaced by a default board. A missing file is a default board.
    pub fn load_strict(&self) -> Result<Board> {
        match fs::read_to_string(&self.path) {
            Ok(s) => Ok(serde_json::from_str(&s)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Board::default()),
            Err(e) => Err(Error::Io(e)),
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&Board) -> Result<T>) -> Result<T> {
        let board = self.load_strict()?;
        f(&board)
    }

    /// Atomically replace the board file, taking the cross-process lock.
    pub fn save(&self, board: &Board) -> Result<Stamp> {
        let _guard = self.lock_file()?;
        self.save_locked(board)
    }

    fn save_locked(&self, board: &Board) -> Result<Stamp> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut tmp_name = self.path.as_os_str().to_os_string();
        tmp_name.push(format!(".{}.tmp", std::process::id()));
        let tmp = PathBuf::from(tmp_name);
        fs::write(&tmp, serde_json::to_string_pretty(board)?)?;
        fs::rename(&tmp, &self.path)?;
        self.stamp()
            .ok_or_else(|| Error::Io(io::Error::other("board file missing after save")))
    }

    /// Lock, reload the latest file, apply `f`, and save. Nothing is written if `f`
    /// returns an error.
    pub fn update<T>(&self, f: impl FnOnce(&mut Board) -> Result<T>) -> Result<T> {
        let _guard = self.lock_file()?;
        let mut board = match fs::read_to_string(&self.path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Board::default(),
            Err(e) => return Err(Error::Io(e)),
        };
        let out = f(&mut board)?;
        self.save_locked(&board)?;
        Ok(out)
    }
}

#[cfg(test)]
pub(crate) fn temp_store(tag: &str) -> (Store, PathBuf) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "kanban-test-{}-{}-{}",
        tag,
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    (Store::new(dir.join("board.json")), dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_roundtrip_and_stamps() {
        let (store, dir) = temp_store("store");
        let initial = store.stamp();
        assert!(initial.is_none());

        let card = store
            .update(|b| b.add_card(1, "Persisted", "", None, None, vec![]))
            .unwrap();
        let first = store.stamp().unwrap();
        assert_ne!(Some(first), initial);
        assert_eq!(store.load_strict().unwrap().columns[0].cards[0].id, card.id);

        store
            .update(|b| {
                b.update_card(
                    card.id,
                    crate::model::CardPatch {
                        title: Some("Changed".into()),
                        ..Default::default()
                    },
                )
            })
            .unwrap();
        assert_ne!(store.stamp().unwrap(), first);
        assert_eq!(
            store.load_strict().unwrap().columns[0].cards[0].title,
            "Changed"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_update_leaves_file_untouched() {
        let (store, dir) = temp_store("error");
        store.save(&Board::default()).unwrap();
        let before = fs::read_to_string(store.path()).unwrap();
        assert!(store.update(|b| b.delete_card(12345).map(|_| ())).is_err());
        assert_eq!(fs::read_to_string(store.path()).unwrap(), before);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_file_is_not_clobbered_by_tools() {
        let (store, dir) = temp_store("broken");
        fs::write(store.path(), "{ not json").unwrap();
        assert!(store.load_strict().is_err());
        assert!(store.update(|b| b.create_column("X").map(|_| ())).is_err());
        assert_eq!(fs::read_to_string(store.path()).unwrap(), "{ not json");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_file_backs_up_and_warns_in_gui_load() {
        let (store, dir) = temp_store("broken-gui");
        fs::write(store.path(), "{ not json").unwrap();
        let loaded = store.load_report();
        let warning = loaded.warning.expect("corrupt file reports a warning");
        assert!(warning.contains("Could not parse"));
        assert!(loaded.board.columns.len() == 3);
        assert_eq!(
            fs::read_to_string(store.path().with_extension("json.bak")).unwrap(),
            "{ not json"
        );
        let _ = fs::remove_dir_all(dir);
    }
}
