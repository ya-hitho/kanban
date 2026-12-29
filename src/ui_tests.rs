//! Behavior tests against the real Rune runtime with no screen.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rune::{CloseResponse, Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{App, AppPaths};
use crate::model::{Archived, Board, Card, ThemeMode};
use crate::settings::Settings;
use crate::store::Store;
use crate::workspace;

struct Window {
    rt: Runtime<App>,
    #[allow(dead_code)]
    clipboard: rune::clipboard::MemoryClipboard,
    dir: PathBuf,
    workspace: PathBuf,
    settings_path: PathBuf,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "kanban-ui-{tag}-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Window {
    fn from_paths(dir: PathBuf, paths: AppPaths) -> Self {
        let workspace = paths.default_workspace_root.clone();
        let settings_path = paths.settings_path.clone();
        let app = crate::build_with(move || App::with_paths(paths));
        let mut rt = app.headless_runtime((1280.0, 800.0), Env::new(false, 2.0));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        let mut w = Self {
            rt,
            clipboard,
            dir,
            workspace,
            settings_path,
        };
        w.frames(4);
        w
    }

    fn paths(dir: &Path, workspace: PathBuf, data_dir: PathBuf) -> AppPaths {
        AppPaths {
            settings_path: dir.join("config/kanban/settings.json"),
            data_dir,
            default_workspace_root: workspace,
        }
    }

    fn with_board(board: Board) -> Self {
        let dir = temp_dir("board");
        let workspace = dir.join("Projects");
        let data_dir = dir.join("data");
        let alpha = workspace.join("alpha");
        std::fs::create_dir_all(alpha.join(".kanban")).unwrap();
        Store::new(workspace::board_path(&alpha))
            .save(&board)
            .expect("save test board");
        let settings = Settings {
            schema_version: 1,
            workspace_root: workspace.clone(),
            theme: ThemeMode::Dark,
            active_project: Some("alpha".into()),
            legacy_board_migrated: true,
        };
        let paths = Self::paths(&dir, workspace.clone(), data_dir.clone());
        std::fs::create_dir_all(paths.settings_path.parent().unwrap()).unwrap();
        settings.save(&paths.settings_path).unwrap();
        Self::from_paths(dir, paths)
    }

    fn default_with_cards() -> Self {
        let mut b = Board::default();
        let first = b.columns[0].id;
        let second = b.columns[1].id;
        b.next_id = 11;
        b.add_card(
            first,
            "Card A",
            "Some description",
            None,
            Some([229, 72, 77]),
            vec!["planning".into()],
        )
        .unwrap();
        b.add_card(first, "Card B", "", None, None, vec!["research".into()])
            .unwrap();
        b.next_id = 21;
        b.add_card(second, "Second Card", "", None, None, vec![])
            .unwrap();
        Self::with_board(b)
    }

    fn board_path(&self, project: &str) -> PathBuf {
        workspace::board_path(&self.workspace.join(project))
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.rt.frame(1.0 / 60.0);
        }
    }

    fn click(&mut self, key: &str) {
        self.rt.click(key);
        self.frames(2);
    }

    fn press(&mut self, key: Key, mods: Mods) {
        let mut ev = KeyEvent::from(key);
        ev.mods = mods;
        self.rt.key(ev);
        self.frames(1);
    }

    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '\n' => self.press(Key::Enter, Mods::NONE),
                _ => self.press(Key::Text(c.to_string()), Mods::NONE),
            }
        }
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.rt.pointer_move(from.0, from.1);
        self.rt.pointer_down(from.0, from.1);
        self.frames(1);
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            self.rt
                .pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.frames(1);
        }
        self.rt.pointer_up(to.0, to.1);
        self.frames(3);
    }

    fn center(&self, key: &str) -> (f32, f32) {
        self.rt
            .find(key)
            .unwrap_or_else(|| panic!("missing element {key}"))
    }
}

#[test]
fn rename_saves_on_enter_and_releases_focus() {
    let mut w = Window::default_with_cards();
    w.rt.update(|app, tx| app.start_rename(0, tx));
    w.frames(2);
    w.keys("!");
    w.press(Key::Enter, Mods::NONE);
    w.frames(2);
    assert!(w.rt.state.renaming.is_none(), "rename box should close");
    assert_eq!(w.rt.state.board.columns[0].title, "To do!");
}

#[test]
fn rename_escape_cancels() {
    let mut w = Window::default_with_cards();
    w.rt.update(|app, tx| app.start_rename(0, tx));
    w.frames(2);
    w.keys("xyz");
    w.press(Key::Escape, Mods::NONE);
    w.frames(2);
    assert!(w.rt.state.renaming.is_none());
    assert_eq!(w.rt.state.board.columns[0].title, "To do");
}

#[test]
fn add_column_starts_rename_and_persists() {
    let mut w = Window::default_with_cards();
    w.click("add-column");
    w.frames(2);
    assert!(w.rt.state.renaming.is_some());
    w.keys("Ideas");
    w.press(Key::Enter, Mods::NONE);
    w.frames(2);
    assert_eq!(w.rt.state.board.columns.len(), 4);
    assert_eq!(w.rt.state.board.columns[3].title, "Ideas");
    let saved = w.rt.state.store.as_ref().unwrap().load();
    assert_eq!(saved.columns[3].title, "Ideas");
    let text = std::fs::read_to_string(w.board_path("alpha")).unwrap();
    assert!(text.contains("\"schema_version\": 1"));
    assert!(!text.contains("\"theme\""));
}

#[test]
fn new_card_saves_from_editor() {
    let mut w = Window::default_with_cards();
    w.click("add-card-1");
    w.frames(2);
    assert!(w.rt.state.editor.is_some());
    assert!(
        w.rt.state
            .editor
            .as_ref()
            .unwrap()
            .is_new(&w.rt.state.board)
    );
    w.keys("Buy milk");
    w.click("editor-save");
    w.frames(2);
    assert!(w.rt.state.editor.is_none());
    let cards = &w.rt.state.board.columns[0].cards;
    assert_eq!(cards.len(), 3);
    assert_eq!(cards[2].title, "Buy milk");
}

#[test]
fn new_card_saves_with_ctrl_enter() {
    let mut w = Window::default_with_cards();
    w.click("add-card-1");
    w.frames(2);
    w.keys("Ctrl card");
    w.press(Key::Enter, Mods::CTRL);
    w.frames(2);
    assert!(w.rt.state.editor.is_none());
    assert!(
        w.rt.state.board.columns[0]
            .cards
            .iter()
            .any(|c| c.title == "Ctrl card")
    );
}

#[test]
fn new_card_escape_discards() {
    let mut w = Window::default_with_cards();
    w.click("add-card-1");
    w.frames(2);
    w.keys("Not saved");
    w.press(Key::Escape, Mods::NONE);
    w.frames(2);
    assert!(w.rt.state.editor.is_none());
    assert_eq!(w.rt.state.board.columns[0].cards.len(), 2);
}

#[test]
fn edit_button_opens_editor_and_saves_changes() {
    let mut w = Window::default_with_cards();
    w.click("edit-card-11");
    w.frames(2);
    assert!(w.rt.state.editor.is_some());
    assert_eq!(w.rt.state.editor.as_ref().unwrap().title.text, "Card A");
    w.click("color-blue");
    w.frames(1);
    w.click("editor-save");
    w.frames(2);
    assert_eq!(
        w.rt.state.board.columns[0].cards[0].color,
        Some([62, 99, 221])
    );
}

#[test]
fn check_off_archives_after_delay_and_untick_cancels() {
    let mut b = Board {
        check_delay: 0.25,
        ..Default::default()
    };
    let first = b.columns[0].id;
    let id = b
        .add_card(first, "Task", "", None, None, vec![])
        .unwrap()
        .id;
    let mut w = Window::with_board(b);
    w.click(&format!("card-check-{id}"));
    w.frames(1);
    assert!(w.rt.state.pending_progress(id).is_some());
    w.click(&format!("card-check-{id}"));
    w.frames(30);
    assert!(w.rt.state.board.find(id).is_some());
    w.click(&format!("card-check-{id}"));
    w.frames(30);
    assert!(w.rt.state.board.find(id).is_none());
    assert_eq!(w.rt.state.board.archive[0].card.id, id);
}

#[test]
fn filter_hides_non_matching_cards() {
    let mut w = Window::default_with_cards();
    assert!(w.rt.find("card-11").is_some());
    assert!(w.rt.find("card-12").is_some());
    w.click("filter");
    w.keys("research");
    w.frames(2);
    assert!(w.rt.find("card-11").is_none());
    assert!(w.rt.find("card-12").is_some());
    w.click("clear-filter");
    w.frames(2);
    assert!(w.rt.find("card-11").is_some());
}

#[test]
fn edit_button_does_not_drag_card() {
    let mut w = Window::default_with_cards();
    let from = w.center("edit-card-12");
    let to = w.center("card-wrap-11");
    w.drag(from, to);
    let ids: Vec<u64> = w.rt.state.board.columns[0]
        .cards
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(
        ids,
        vec![11, 12],
        "dragging the edit button must not move the card"
    );
}

#[test]
fn card_body_drags_to_another_column() {
    let mut w = Window::default_with_cards();
    let from = w.center("card-11");
    let col = w.center("column-2");
    let to = (col.0, col.1 + 200.0);
    w.drag(from, to);
    let first: Vec<u64> = w.rt.state.board.columns[0]
        .cards
        .iter()
        .map(|c| c.id)
        .collect();
    let second: Vec<u64> = w.rt.state.board.columns[1]
        .cards
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(first, vec![12]);
    assert_eq!(second, vec![21, 11]);
}

#[test]
fn drag_card_onto_another_inserts_before_it() {
    let mut w = Window::default_with_cards();
    let from = w.center("card-12");
    let to = w.center("card-wrap-11");
    w.drag(from, to);
    let ids: Vec<u64> = w.rt.state.board.columns[0]
        .cards
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids, vec![12, 11]);
}

#[test]
fn archive_restore_and_delete() {
    let mut b = Board::default();
    let first = b.columns[0].id;
    let card = b
        .add_card(first, "Archived one", "", None, None, vec![])
        .unwrap();
    b.push_archive(card.clone(), "To do".into());
    let second = b
        .add_card(first, "Archived two", "", None, None, vec![])
        .unwrap();
    b.push_archive(second.clone(), "To do".into());
    let mut w = Window::with_board(b);
    w.click("archive-toggle");
    w.frames(2);
    assert_eq!(w.rt.state.board.archive.len(), 2);
    w.click(&format!("restore-archive-{}", second.id));
    w.frames(2);
    assert_eq!(w.rt.state.board.archive.len(), 1);
    assert!(
        w.rt.state.board.columns[0]
            .cards
            .iter()
            .any(|c| c.id == second.id)
    );
    w.click(&format!("delete-archive-{}", card.id));
    w.frames(2);
    assert!(w.rt.state.board.archive.is_empty());
}

#[test]
fn settings_changes_theme_and_confirms_archive_retention() {
    let mut b = Board {
        archive_days: 30,
        ..Default::default()
    };
    b.archive.push(Archived {
        card: Card {
            id: 99,
            title: "Old".into(),
            ..Default::default()
        },
        column: "Done".into(),
        archived_at: jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * 10),
    });
    let mut w = Window::with_board(b);
    w.click("open-settings");
    w.frames(2);
    assert!(w.rt.state.settings_open);
    w.click("theme-light");
    w.frames(2);
    assert_eq!(w.rt.state.settings.theme, ThemeMode::Light);
    let saved_settings = Settings::load(&w.settings_path).unwrap().0;
    assert_eq!(saved_settings.theme, ThemeMode::Light);
    w.rt.update(|app, tx| {
        app.days_input = rune::TextEdit::new("5");
        app.apply_days(tx);
    });
    w.frames(2);
    assert_eq!(w.rt.state.confirm_days, Some(5));
    w.click("confirm-delete");
    w.frames(2);
    assert_eq!(w.rt.state.board.archive_days, 5);
    assert!(
        w.rt.state.board.archive.is_empty(),
        "old archived card pruned"
    );
}

#[test]
fn workspace_lists_switches_and_creates_board_lazily() {
    let mut w = Window::default_with_cards();
    assert!(w.rt.find("project-alpha").is_some());
    assert!(w.rt.find("project-title").is_some());

    let beta = w.workspace.join("beta");
    std::fs::create_dir_all(beta.join(".kanban")).unwrap();
    let mut beta_board = Board::default();
    let first = beta_board.columns[0].id;
    beta_board
        .add_card(first, "Beta task", "", None, None, vec![])
        .unwrap();
    Store::new(workspace::board_path(&beta))
        .save(&beta_board)
        .unwrap();
    std::fs::create_dir_all(w.workspace.join("Gamma")).unwrap();

    w.click("refresh-projects");
    w.frames(2);
    assert!(w.rt.find("project-beta").is_some());
    assert!(w.rt.find("project-Gamma").is_some());

    w.click("project-beta");
    w.frames(2);
    assert_eq!(w.rt.state.active_project.as_deref(), Some("beta"));
    assert!(
        w.rt.state.board.columns[0]
            .cards
            .iter()
            .any(|c| c.title == "Beta task")
    );
    let saved_settings = Settings::load(&w.settings_path).unwrap().0;
    assert_eq!(saved_settings.active_project.as_deref(), Some("beta"));

    // A project without a board file shows the default board and creates nothing yet.
    w.click("project-Gamma");
    w.frames(2);
    assert_eq!(w.rt.state.active_project.as_deref(), Some("Gamma"));
    assert_eq!(w.rt.state.board.columns.len(), 3);
    let gamma_board = w.board_path("Gamma");
    assert!(!gamma_board.exists(), "viewing must not create the board");
    w.rt.update(|app, _tx| app.on_exit());
    assert!(
        !gamma_board.exists(),
        "closing untouched project writes nothing"
    );

    w.click("add-card-1");
    w.frames(2);
    w.keys("Gamma task");
    w.click("editor-save");
    w.frames(2);
    assert!(gamma_board.exists(), "first save creates the board file");
    let text = std::fs::read_to_string(&gamma_board).unwrap();
    assert!(text.contains("\"schema_version\": 1"));
    assert!(!text.contains("\"theme\""));
}

#[test]
fn folder_disappears_falls_back_to_first_remaining_project() {
    let mut w = Window::default_with_cards();
    let beta = w.workspace.join("beta");
    std::fs::create_dir_all(&beta).unwrap();
    w.click("refresh-projects");
    w.frames(2);
    w.click("project-beta");
    w.frames(2);
    assert_eq!(w.rt.state.active_project.as_deref(), Some("beta"));
    std::fs::remove_dir_all(&beta).unwrap();
    w.click("refresh-projects");
    w.frames(2);
    assert_eq!(w.rt.state.active_project.as_deref(), Some("alpha"));
    assert!(w.rt.find("project-beta").is_none());
}

#[test]
fn workspace_root_apply_and_empty_state() {
    let mut w = Window::default_with_cards();
    let other = w.dir.join("OtherProjects");
    let delta = other.join("delta");
    std::fs::create_dir_all(delta.join(".kanban")).unwrap();
    let mut board = Board::default();
    let first = board.columns[0].id;
    board
        .add_card(first, "Delta task", "", None, None, vec![])
        .unwrap();
    Store::new(workspace::board_path(&delta))
        .save(&board)
        .unwrap();

    w.click("open-settings");
    w.frames(2);
    w.rt.update(|app, _| {
        app.root_input = rune::TextEdit::new(other.display().to_string());
    });
    w.click("settings-apply-root");
    w.frames(2);
    assert_eq!(w.rt.state.active_project.as_deref(), Some("delta"));
    assert!(w.rt.find("project-delta").is_some());
    let saved = Settings::load(&w.settings_path).unwrap().0;
    assert_eq!(saved.workspace_root, other);
    assert_eq!(saved.active_project.as_deref(), Some("delta"));

    // Missing/wild path is allowed and shows the empty state.
    w.rt.update(|app, _| {
        app.root_input = rune::TextEdit::new(w_missing_path().display().to_string());
    });
    w.click("settings-apply-root");
    w.frames(2);
    assert_eq!(w.rt.state.active_project, None);
    assert!(w.rt.state.projects.is_empty());
    assert!(w.rt.find("empty-workspace").is_some());
    assert!(w.rt.find("empty-settings").is_some());
    assert!(w.rt.find("workspace-empty-path").is_some());
}

fn w_missing_path() -> PathBuf {
    std::env::temp_dir().join(format!("kanban-missing-workspace-{}", std::process::id()))
}

#[test]
fn migration_copies_legacy_board_once_with_backup_and_theme() {
    let dir = temp_dir("migrate");
    let workspace = dir.join("Projects");
    let data_dir = dir.join("data");
    let idgn = workspace.join("idgn");
    std::fs::create_dir_all(&idgn).unwrap();
    let legacy_dir = data_dir.join("kanban");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_path = legacy_dir.join("board.json");
    let legacy_text = r#"{
  "theme": "Dark",
  "next_id": 10,
  "columns": [{"id": 1, "title": "In progress", "cards": [{"id": 2, "title": "Form Biodata Generus", "description": "IDGN"}]}],
  "archive": [],
  "archive_days": 7,
  "check_delay": 1.5
}"#;
    std::fs::write(&legacy_path, legacy_text).unwrap();
    let paths = Window::paths(&dir, workspace.clone(), data_dir.clone());

    let w = Window::from_paths(dir.clone(), paths);
    let target = workspace::board_path(&idgn);
    assert!(target.exists());
    assert_eq!(w.rt.state.active_project.as_deref(), Some("idgn"));
    assert_eq!(w.rt.state.settings.theme, ThemeMode::Dark);
    assert!(w.rt.state.settings.legacy_board_migrated);
    assert_eq!(w.rt.state.board.archive_days, 7);
    assert_eq!(w.rt.state.board.check_delay, 1.5);
    assert_eq!(
        w.rt.state.board.columns[0].cards[0].title,
        "Form Biodata Generus"
    );
    assert_eq!(w.rt.state.board.schema_version, 1);
    let migrated = std::fs::read_to_string(&target).unwrap();
    assert!(migrated.contains("\"schema_version\": 1"));
    assert!(!migrated.contains("\"theme\""));
    let backup = legacy_dir.join("board.json.pre-workspace.bak");
    assert_eq!(std::fs::read_to_string(backup).unwrap(), legacy_text);
    assert!(!legacy_path.exists());
    let saved = Settings::load(&w.settings_path).unwrap().0;
    assert!(saved.legacy_board_migrated);
    assert_eq!(saved.theme, ThemeMode::Dark);
}

#[test]
fn migration_does_not_overwrite_existing_project_board() {
    let dir = temp_dir("migrate-existing");
    let workspace = dir.join("Projects");
    let data_dir = dir.join("data");
    let idgn = workspace.join("idgn");
    std::fs::create_dir_all(idgn.join(".kanban")).unwrap();
    let target = workspace::board_path(&idgn);
    let mut existing = Board::default();
    let first = existing.columns[0].id;
    existing
        .add_card(first, "Existing task", "", None, None, vec![])
        .unwrap();
    Store::new(&target).save(&existing).unwrap();
    let before = std::fs::read_to_string(&target).unwrap();
    let legacy_dir = data_dir.join("kanban");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_path = legacy_dir.join("board.json");
    std::fs::write(
        &legacy_path,
        r#"{"theme":"Light","columns":[{"id":1,"title":"Old","cards":[]}]}"#,
    )
    .unwrap();
    let paths = Window::paths(&dir, workspace, data_dir);
    let w = Window::from_paths(dir, paths);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), before);
    assert!(
        legacy_path.exists(),
        "existing target leaves old file alone"
    );
    assert_eq!(w.rt.state.board.columns[0].cards[0].title, "Existing task");
}

#[test]
fn corrupt_board_warns_backs_up_and_clears_after_save() {
    let dir = temp_dir("corrupt");
    let workspace = dir.join("Projects");
    let alpha = workspace.join("alpha");
    std::fs::create_dir_all(alpha.join(".kanban")).unwrap();
    let board_path = workspace::board_path(&alpha);
    std::fs::write(&board_path, "{ broken").unwrap();
    let settings = Settings {
        schema_version: 1,
        workspace_root: workspace.clone(),
        theme: ThemeMode::Dark,
        active_project: Some("alpha".into()),
        legacy_board_migrated: true,
    };
    let paths = Window::paths(&dir, workspace, dir.join("data"));
    std::fs::create_dir_all(paths.settings_path.parent().unwrap()).unwrap();
    settings.save(&paths.settings_path).unwrap();
    let mut w = Window::from_paths(dir, paths);
    assert!(w.rt.state.board_warning.is_some());
    assert!(w.rt.find("board-warning").is_some());
    let bak = board_path.with_extension("json.bak");
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), "{ broken");
    w.rt.update(|app, tx| app.add_column(tx));
    w.frames(2);
    assert!(w.rt.state.board_warning.is_none());
    assert!(w.rt.find("board-warning").is_none());
    let text = std::fs::read_to_string(&board_path).unwrap();
    assert!(text.contains("\"schema_version\": 1"));
}

#[test]
fn save_failure_shows_error_and_retry_closes_and_saves() {
    let dir = temp_dir("save-fail");
    let workspace = dir.join("Projects");
    let alpha = workspace.join("alpha");
    std::fs::create_dir_all(&alpha).unwrap();
    let blocker = alpha.join(".kanban");
    std::fs::write(&blocker, "not a directory").unwrap();
    let settings = Settings {
        schema_version: 1,
        workspace_root: workspace.clone(),
        theme: ThemeMode::Dark,
        active_project: Some("alpha".into()),
        legacy_board_migrated: true,
    };
    let paths = Window::paths(&dir, workspace, dir.join("data"));
    std::fs::create_dir_all(paths.settings_path.parent().unwrap()).unwrap();
    settings.save(&paths.settings_path).unwrap();
    let mut w = Window::from_paths(dir, paths);
    w.rt.update(|app, tx| app.add_column(tx));
    w.frames(2);
    assert!(w.rt.state.dirty);
    assert!(w.rt.state.save_error.is_some());
    assert!(w.rt.find("save-error").is_some());

    let response = w.rt.request_close();
    assert_eq!(response, CloseResponse::Defer);
    w.frames(2);
    assert!(w.rt.state.close_prompt);
    assert!(w.rt.find("close-retry").is_some());
    assert!(w.rt.find("close-cancel").is_some());
    assert!(w.rt.find("close-discard").is_some());
    // Retrying still fails while the blocker exists; the prompt stays open.
    w.click("close-retry");
    w.frames(2);
    assert!(w.rt.state.dirty);
    assert!(w.rt.state.close_prompt);

    std::fs::remove_file(&blocker).unwrap();
    w.click("close-retry");
    w.frames(2);
    assert!(!w.rt.state.dirty);
    assert!(w.rt.state.save_error.is_none());
    assert!(w.board_path("alpha").exists());
    assert!(!w.rt.state.close_prompt);
}

#[test]
fn discard_close_skips_saving() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("discard");
    let workspace = dir.join("Projects");
    let alpha = workspace.join("alpha");
    std::fs::create_dir_all(alpha.join(".kanban")).unwrap();
    let board_path = workspace::board_path(&alpha);
    Store::new(&board_path).save(&Board::default()).unwrap();
    let before = std::fs::read_to_string(&board_path).unwrap();
    let settings = Settings {
        schema_version: 1,
        workspace_root: workspace.clone(),
        theme: ThemeMode::Dark,
        active_project: Some("alpha".into()),
        legacy_board_migrated: true,
    };
    let paths = Window::paths(&dir, workspace, dir.join("data"));
    std::fs::create_dir_all(paths.settings_path.parent().unwrap()).unwrap();
    settings.save(&paths.settings_path).unwrap();
    let mut w = Window::from_paths(dir, paths);
    let kanban_dir = alpha.join(".kanban");
    std::fs::set_permissions(&kanban_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    w.rt.update(|app, tx| app.add_column(tx));
    w.frames(2);
    assert!(w.rt.state.dirty);
    std::fs::set_permissions(&kanban_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    w.rt.update(|app, _tx| app.request_close_prompt(false));
    w.frames(2);
    w.click("close-cancel");
    w.frames(2);
    assert!(!w.rt.state.close_prompt);
    assert!(w.rt.state.dirty);
    w.rt.update(|app, _tx| app.request_close_prompt(false));
    w.frames(2);
    w.click("close-discard");
    w.frames(2);
    assert!(w.rt.state.discard_on_exit);
    assert_eq!(
        std::fs::read_to_string(&board_path).unwrap(),
        before,
        "discarding must not save the unsaved column"
    );
}

#[test]
fn external_change_reloads_board() {
    let b = Board::default();
    let mut w = Window::with_board(b);
    let store = w.rt.state.store.clone().unwrap();
    let card = store
        .update(|b| b.add_card(1, "From external edit", "", None, None, vec![]))
        .unwrap();
    w.rt.state.pending.insert(card.id, 0.0);
    w.rt.state.pending.insert(9999, 0.0);
    w.rt.state.dirty = true;
    w.rt.update(|app, _tx| {
        app.sync_from_disk();
    });
    assert!(
        w.rt.state.board.columns[0]
            .cards
            .iter()
            .any(|c| c.title == "From external edit")
    );
    assert!(!w.rt.state.dirty, "disk is now the source of truth");
    assert!(
        w.rt.state.pending.contains_key(&card.id),
        "existing card keeps its timer"
    );
    assert!(
        !w.rt.state.pending.contains_key(&9999),
        "stale timer for a missing card is dropped"
    );
}

#[test]
fn loads_old_board_format() {
    let b: Board = serde_json::from_str(
        r#"{"theme":"Light","next_id":5,"columns":[{"id":1,"title":"A","cards":[{"id":2,"title":"x"}]}]}"#,
    )
    .unwrap();
    assert_eq!(b.schema_version, 1);
    assert_eq!((b.archive_days, b.check_delay, b.next_id), (0, 2.5, 5));
    assert_eq!(b.columns.len(), 1);
    assert_eq!(b.columns[0].cards[0].title, "x");

    let settings: Settings = serde_json::from_str(
        r#"{"workspace_root":"/tmp/Projects","theme":"Light","active_project":"x"}"#,
    )
    .unwrap();
    assert_eq!(settings.schema_version, 1);
    assert_eq!(settings.theme, ThemeMode::Light);
    assert_eq!(settings.active_project.as_deref(), Some("x"));
}

#[test]
fn board_serialization_field_order_and_settings_json() {
    let b = Board::default();
    let text = serde_json::to_string_pretty(&b).unwrap();
    let pos = |needle: &str| text.find(needle).unwrap();
    assert!(pos("\"schema_version\"") < pos("\"next_id\""));
    assert!(pos("\"next_id\"") < pos("\"columns\""));
    assert!(pos("\"columns\"") < pos("\"archive\""));
    assert!(pos("\"archive\"") < pos("\"archive_days\""));
    assert!(pos("\"archive_days\"") < pos("\"check_delay\""));
    assert!(!text.contains("\"theme\""));
}

#[test]
fn archive_retention() {
    let mut b = Board::default();
    for days_ago in [1, 10] {
        b.archive.push(Archived {
            card: Card::default(),
            column: "x".into(),
            archived_at: jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * days_ago),
        });
    }
    assert_eq!(b.expired_count(0), 0, "0 = keep forever");
    assert_eq!(b.expired_count(5), 1);
    b.archive_days = 5;
    b.prune_archive();
    assert_eq!(b.archive.len(), 1);
}
