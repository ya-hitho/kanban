//! Workspace and board state, editing sessions, and the actions the window can take.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::{Zoned, civil::Date};
use rune::{Key, KeyEvent, PointerPress, PopupItem, PopupMenu, PopupMenuRequest, TextEdit, Tx};
use rune_kit::{DateFieldState, DateValue};

use crate::model::{Board, Card, Column, SCHEMA_VERSION, SortMode, ThemeMode, normalize_tags};
use crate::settings::{self, Settings};
use crate::store::{Stamp, Store};
use crate::workspace::{self, Project};

/// Filesystem locations used by the app. Tests inject temporary paths here.
#[derive(Clone, Debug)]
pub struct AppPaths {
    pub settings_path: PathBuf,
    /// Base XDG data directory, e.g. `~/.local/share`.
    pub data_dir: PathBuf,
    pub default_workspace_root: PathBuf,
}

impl AppPaths {
    pub fn defaults() -> Self {
        Self {
            settings_path: settings::path(),
            data_dir: dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")),
            default_workspace_root: dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Projects"),
        }
    }

    pub fn legacy_board(&self) -> PathBuf {
        self.data_dir.join("kanban").join("board.json")
    }

    pub fn legacy_backup(&self) -> PathBuf {
        self.data_dir
            .join("kanban")
            .join("board.json.pre-workspace.bak")
    }
}

#[derive(Clone)]
pub struct Editor {
    pub card: Card,
    pub title: TextEdit,
    pub description: TextEdit,
    pub tags: TextEdit,
    pub has_due: bool,
    pub due: DateFieldState,
    pub col: usize,
}

impl Editor {
    pub fn is_new(&self, board: &Board) -> bool {
        board.find(self.card.id).is_none()
    }
}

pub struct App {
    pub settings: Settings,
    pub settings_path: PathBuf,
    pub settings_error: Option<String>,
    pub projects: Vec<Project>,
    pub active_project: Option<String>,
    pub board: Board,
    pub board_warning: Option<String>,
    pub save_error: Option<String>,
    pub store: Option<Store>,
    /// Board file state as of our last load or save, to detect external edits.
    pub stamp: Option<Stamp>,
    /// card id -> board clock time it was checked off.
    pub pending: HashMap<u64, f64>,
    pub editor: Option<Editor>,
    /// Column id currently being renamed.
    pub renaming: Option<u64>,
    pub rename_input: TextEdit,
    pub filter: TextEdit,
    pub show_archive: bool,
    pub archive_width: f32,
    pub settings_open: bool,
    pub delay_input: TextEdit,
    pub days_input: TextEdit,
    pub root_input: TextEdit,
    pub confirm_days: Option<u32>,
    /// Column id whose menu is open.
    pub column_menu: Option<u64>,
    pub menu: Option<PopupMenuRequest>,
    pub drag_over_card: Option<u64>,
    pub drag_over_column: Option<u64>,
    /// Board card faded after being checked off but not yet archived.
    pub now: f64,
    next_watch: f64,
    next_scan: f64,
    /// Board changes exist in memory that could not be saved.
    pub dirty: bool,
    /// The user chose Discard in the failed-save close prompt.
    pub discard_on_exit: bool,
    pub close_prompt: bool,
    close_prompt_quit: bool,
}

fn format_delay(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

pub fn today() -> Date {
    Zoned::now().date()
}

pub fn date_to_value(d: Date) -> DateValue {
    DateValue::new(i32::from(d.year()), d.month() as u8, d.day() as u8)
        .unwrap_or_else(|| DateValue::new(2026, 1, 1).expect("valid date"))
}

pub fn value_to_date(v: DateValue) -> Option<Date> {
    Date::new(v.year() as i16, v.month() as i8, v.day() as i8).ok()
}

pub fn due_label(due: Date, today: Date) -> (String, i32) {
    let days = (due - today).get_days();
    let text = match days {
        d if d < 0 => format!("{due} · overdue"),
        0 => format!("{due} · today"),
        1 => format!("{due} · tomorrow"),
        _ => format!("{due}"),
    };
    (text, days)
}

fn migrate_legacy_board(
    old: &Path,
    target: &Path,
    backup: &Path,
) -> crate::model::Result<Option<ThemeMode>> {
    if !old.exists() || target.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(old)?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    let theme = value
        .get("theme")
        .and_then(|v| serde_json::from_value::<ThemeMode>(v.clone()).ok());
    let mut board: Board = serde_json::from_value(value)?;
    board.schema_version = SCHEMA_VERSION;
    if let Some(parent) = backup.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(old, backup)?;
    Store::new(target).save(&board)?;
    let _ = fs::remove_file(old);
    Ok(Some(theme.unwrap_or_default()))
}

impl App {
    pub fn launch() -> Self {
        Self::with_paths(AppPaths::defaults())
    }

    pub fn with_paths(paths: AppPaths) -> Self {
        let mut settings_error = None;
        let (mut settings, existed) = match Settings::load(&paths.settings_path) {
            Ok((settings, existed)) => (settings, existed),
            Err(e) => {
                settings_error = Some(format!(
                    "Could not read settings {}: {e}",
                    paths.settings_path.display()
                ));
                (Settings::default(), true)
            }
        };
        if !existed {
            settings.workspace_root = paths.default_workspace_root.clone();
        }

        let mut active_project = settings.active_project.clone();
        let board = Board::default();
        let delay_input = TextEdit::new(format_delay(board.check_delay));
        let days_input = TextEdit::new(board.archive_days.to_string());
        let mut app = App {
            root_input: TextEdit::new(settings.workspace_root.display().to_string()),
            settings,
            settings_path: paths.settings_path.clone(),
            settings_error,
            projects: Vec::new(),
            active_project: None,
            board,
            board_warning: None,
            save_error: None,
            store: None,
            stamp: None,
            pending: HashMap::new(),
            editor: None,
            renaming: None,
            rename_input: TextEdit::new(""),
            filter: TextEdit::new(""),
            show_archive: false,
            archive_width: 340.0,
            settings_open: false,
            delay_input,
            days_input,
            confirm_days: None,
            column_menu: None,
            menu: None,
            drag_over_card: None,
            drag_over_column: None,
            now: 0.0,
            next_watch: 0.5,
            next_scan: 2.0,
            dirty: false,
            discard_on_exit: false,
            close_prompt: false,
            close_prompt_quit: false,
        };

        let mut settings_changed = false;
        let mut migration_failed = false;
        if !existed {
            let old = paths.legacy_board();
            if old.exists() {
                let target_dir = app.settings.workspace_root.join("idgn");
                let target = workspace::board_path(&target_dir);
                let target_exists = target.exists();
                match migrate_legacy_board(&old, &target, &paths.legacy_backup()) {
                    Ok(Some(theme)) => {
                        app.settings.theme = theme;
                        app.settings.active_project = Some("idgn".into());
                        app.settings.legacy_board_migrated = true;
                        active_project = Some("idgn".into());
                        settings_changed = true;
                    }
                    Ok(None) if target_exists => {
                        // Never overwrite an existing project board. Leave both files alone.
                        app.settings.active_project = Some("idgn".into());
                        active_project = Some("idgn".into());
                        settings_changed = true;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        migration_failed = true;
                        app.settings_error = Some(format!(
                            "Could not migrate legacy board {}: {e}",
                            old.display()
                        ));
                    }
                }
            }
            if !migration_failed {
                settings_changed = true;
            }
        }

        app.projects = workspace::scan(&app.settings.workspace_root);
        let active = active_project
            .filter(|name| app.projects.iter().any(|p| p.name == *name))
            .or_else(|| app.projects.first().map(|p| p.name.clone()));
        app.active_project = active;
        if app.settings.active_project != app.active_project {
            app.settings.active_project = app.active_project.clone();
            settings_changed = true;
        }
        app.load_active_board();

        if settings_changed && !migration_failed {
            app.save_settings();
        }
        app
    }

    pub fn save_settings(&mut self) {
        match self.settings.save(&self.settings_path) {
            Ok(()) => self.settings_error = None,
            Err(e) => {
                self.settings_error = Some(format!(
                    "Could not save settings {}: {e}",
                    self.settings_path.display()
                ));
            }
        }
    }

    fn load_active_board(&mut self) {
        self.editor = None;
        self.renaming = None;
        self.rename_input = TextEdit::new("");
        self.filter = TextEdit::new("");
        self.confirm_days = None;
        self.column_menu = None;
        self.menu = None;
        self.drag_over_card = None;
        self.drag_over_column = None;
        self.pending.clear();
        self.dirty = false;
        self.discard_on_exit = false;
        self.close_prompt = false;
        self.close_prompt_quit = false;
        self.save_error = None;
        self.board_warning = None;

        if let Some(name) = self.active_project.clone()
            && let Some(project) = self.projects.iter().find(|p| p.name == name)
        {
            let store = project.store();
            let report = store.load_report();
            self.board = report.board;
            self.board.prune_archive();
            self.stamp = store.stamp();
            self.store = Some(store);
            self.board_warning = report.warning;
        } else {
            self.active_project = None;
            self.board = Board::default();
            self.store = None;
            self.stamp = None;
        }
        self.delay_input = TextEdit::new(format_delay(self.board.check_delay));
        self.days_input = TextEdit::new(self.board.archive_days.to_string());
    }

    fn flush_pending_on_leave(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        for id in self.pending.keys().copied().collect::<Vec<_>>() {
            self.board.archive_card(id);
        }
        self.pending.clear();
        self.save_now();
    }

    pub fn select_project(&mut self, name: &str, tx: &mut Tx) {
        if self.active_project.as_deref() == Some(name) {
            return;
        }
        if !self.projects.iter().any(|p| p.name == name) {
            return;
        }
        self.flush_pending_on_leave();
        if self.dirty {
            self.save_now();
            if self.dirty {
                tx.instant();
                return;
            }
        }
        self.active_project = Some(name.to_string());
        self.settings.active_project = self.active_project.clone();
        self.save_settings();
        self.load_active_board();
        tx.instant();
    }

    /// Rescan the workspace root. Returns true when the project list or active project changed.
    pub fn rescan_workspace(&mut self) -> bool {
        let projects = workspace::scan(&self.settings.workspace_root);
        let mut changed = projects != self.projects;
        self.projects = projects;

        let active_present = self
            .active_project
            .as_ref()
            .is_some_and(|name| self.projects.iter().any(|p| p.name == *name));
        if active_present {
            return changed;
        }
        let next = self.projects.first().map(|p| p.name.clone());
        if self.active_project != next {
            self.active_project = next;
            self.settings.active_project = self.active_project.clone();
            self.save_settings();
            self.load_active_board();
            changed = true;
        }
        changed
    }

    pub fn refresh_workspace(&mut self, tx: &mut Tx) {
        self.rescan_workspace();
        tx.instant();
    }

    pub fn apply_workspace_root(&mut self, tx: &mut Tx) {
        if self.dirty {
            self.save_now();
            if self.dirty {
                tx.instant();
                return;
            }
        }
        self.flush_pending_on_leave();
        let root = settings::normalize_root(&self.root_input.text);
        self.root_input = TextEdit::new(root.display().to_string());
        let remembered = self.settings.active_project.clone();
        self.settings.workspace_root = root;
        self.projects = workspace::scan(&self.settings.workspace_root);
        let active = remembered
            .filter(|name| self.projects.iter().any(|p| p.name == *name))
            .or_else(|| self.projects.first().map(|p| p.name.clone()));
        self.active_project = active;
        self.settings.active_project = self.active_project.clone();
        self.save_settings();
        self.load_active_board();
        tx.instant();
    }

    pub fn browse_workspace_root(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Choose workspace folder".into(),
            directory: Some(self.settings.workspace_root.clone()),
            ..Default::default()
        };
        tx.open_folder(options, |s: &mut App, result, tx| match result {
            Ok(Some(path)) => {
                s.root_input = TextEdit::new(path.display().to_string());
                tx.instant();
            }
            Ok(None) => {}
            Err(e) => {
                s.settings_error = Some(format!("Could not choose folder: {e}"));
                tx.instant();
            }
        });
    }

    /// Called at the start of every frame: archive due cards, animate fades, watch files.
    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        self.now = clock;
        let mut changed = false;

        let delay = self.board.check_delay.max(0.01);
        let due_ids: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, t)| clock - **t >= delay)
            .map(|(id, _)| *id)
            .collect();
        if !due_ids.is_empty() {
            for id in due_ids {
                self.pending.remove(&id);
                self.board.archive_card(id);
                changed = true;
            }
            if changed {
                self.save_now();
            }
        }
        if !self.pending.is_empty() {
            tx.wake_after(Duration::from_millis(16));
            changed = true;
        }

        if clock >= self.next_watch {
            self.next_watch = clock + 0.4;
            if self.sync_from_disk() {
                changed = true;
            }
        }
        if clock >= self.next_scan {
            self.next_scan = clock + 2.0;
            if self.rescan_workspace() {
                changed = true;
            }
        }
        if self.pending.is_empty() {
            tx.wake_at(self.next_watch.min(self.next_scan));
        }
        changed
    }

    pub fn on_exit(&mut self) {
        if self.discard_on_exit {
            return;
        }
        if self.store.is_none() {
            return;
        }
        let had_pending = !self.pending.is_empty();
        if had_pending {
            for id in self.pending.keys().copied().collect::<Vec<_>>() {
                self.board.archive_card(id);
            }
            self.pending.clear();
        }
        if had_pending || self.dirty {
            self.save_now();
        }
    }

    pub fn save_now(&mut self) {
        let Some(store) = self.store.clone() else {
            return;
        };
        match store.save(&self.board) {
            Ok(stamp) => {
                self.stamp = Some(stamp);
                self.dirty = false;
                self.save_error = None;
                self.board_warning = None;
            }
            Err(e) => {
                self.dirty = true;
                self.save_error = Some(format!("Could not save {}: {e}", store.path().display()));
            }
        }
    }

    pub fn request_close_prompt(&mut self, from_quit: bool) {
        self.close_prompt = true;
        self.close_prompt_quit = from_quit;
    }

    pub fn cancel_close_prompt(&mut self, tx: &mut Tx) {
        if self.close_prompt_quit {
            tx.cancel_quit();
        }
        self.close_prompt = false;
        self.close_prompt_quit = false;
        tx.instant();
    }

    pub fn discard_and_close(&mut self, tx: &mut Tx) {
        self.dirty = false;
        self.discard_on_exit = true;
        self.close_prompt = false;
        self.close_prompt_quit = false;
        tx.close_window();
    }

    pub fn retry_save_and_close(&mut self, tx: &mut Tx) {
        self.save_now();
        if self.dirty {
            tx.instant();
            return;
        }
        self.close_prompt = false;
        self.close_prompt_quit = false;
        tx.close_window();
    }

    /// Reload the board when a hand edit or future agent changed the file.
    pub fn sync_from_disk(&mut self) -> bool {
        let Some(store) = self.store.clone() else {
            return false;
        };
        let stamp = store.stamp();
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        let report = store.load_report();
        let mut board = report.board;
        board.prune_archive();
        self.delay_input = TextEdit::new(format_delay(board.check_delay));
        self.days_input = TextEdit::new(board.archive_days.to_string());
        self.confirm_days = None;
        self.board = board;
        self.board_warning = report.warning;
        self.dirty = false;
        self.save_error = None;
        self.pending.retain(|id, _| self.board.find(*id).is_some());
        if let Some(id) = self.renaming
            && !self.board.columns.iter().any(|c| c.id == id)
        {
            self.renaming = None;
        }
        if let Some(id) = self.column_menu
            && !self.board.columns.iter().any(|c| c.id == id)
        {
            self.column_menu = None;
        }
        if let Some(ed) = &self.editor
            && !ed.is_new(&self.board)
            && self.board.find(ed.card.id).is_none()
        {
            self.editor = None;
        }
        true
    }

    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let ctrl = ev.mods.ctrl || ev.mods.cmd;
        if self.close_prompt {
            if matches!(&ev.key, Key::Escape) {
                self.cancel_close_prompt(tx);
                return true;
            }
            return false;
        }
        if self.editor.is_some() {
            if matches!(&ev.key, Key::Escape) {
                self.close_editor(tx);
                return true;
            }
            if ctrl && matches!(&ev.key, Key::Enter) {
                self.save_editor(tx);
                return true;
            }
        }
        false
    }

    // ----- Columns -----

    pub fn add_column(&mut self, tx: &mut Tx) {
        if self.store.is_none() {
            return;
        }
        self.board.add_column("New column");
        let id = self.board.columns.last().map(|c| c.id).unwrap_or(0);
        self.renaming = Some(id);
        self.rename_input = TextEdit::new("");
        self.save_now();
        tx.focus("column-rename", false);
        tx.instant();
    }

    pub fn start_rename(&mut self, ci: usize, tx: &mut Tx) {
        let Some(col) = self.board.columns.get(ci) else {
            return;
        };
        self.column_menu = None;
        self.renaming = Some(col.id);
        self.rename_input = TextEdit::new(col.title.clone());
        tx.focus("column-rename", false);
        tx.instant();
    }

    pub fn commit_rename(&mut self, tx: &mut Tx) {
        let Some(id) = self.renaming.take() else {
            return;
        };
        let title = self.rename_input.text.trim();
        if !title.is_empty()
            && let Some(col) = self.board.columns.iter_mut().find(|c| c.id == id)
            && col.title != title
        {
            col.title = title.to_string();
            self.save_now();
        }
        tx.blur();
        tx.instant();
    }

    pub fn cancel_rename(&mut self, tx: &mut Tx) {
        self.renaming = None;
        tx.blur();
        tx.instant();
    }

    /// Keys while the column rename field has focus.
    pub fn rename_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if matches!(&ev.key, Key::Escape) {
            self.cancel_rename(tx);
            return true;
        }
        false
    }

    pub fn move_column(&mut self, ci: usize, delta: isize) {
        let j = ci as isize + delta;
        if j >= 0 && (j as usize) < self.board.columns.len() {
            self.board.columns.swap(ci, j as usize);
            self.save_now();
        }
    }

    pub fn delete_column(&mut self, ci: usize) {
        if ci >= self.board.columns.len() {
            return;
        }
        let col = self.board.columns.remove(ci);
        let col_id = col.id;
        for card in col.cards {
            self.pending.remove(&card.id);
            self.board.push_archive(card, col.title.clone());
        }
        if self.renaming == Some(col_id) {
            self.renaming = None;
        }
        if self.column_menu == Some(col_id) {
            self.column_menu = None;
        }
        self.save_now();
    }

    pub fn set_column_sort(&mut self, ci: usize, mode: SortMode) {
        if let Some(col) = self.board.columns.get_mut(ci)
            && col.sort != mode
        {
            col.sort = mode;
            self.save_now();
        }
    }

    pub fn set_column_color(&mut self, ci: usize, color: Option<[u8; 3]>) {
        if let Some(col) = self.board.columns.get_mut(ci)
            && col.color != color
        {
            col.color = color;
            self.save_now();
        }
    }

    pub fn column_menu_for(&self, ci: usize) -> PopupMenu {
        let current = self.board.columns.get(ci).and_then(|c| c.color);
        let mut colors =
            PopupMenu::new().item(PopupItem::new("color:none", "None").checked(current.is_none()));
        for (i, (name, c)) in crate::ui::PALETTE.iter().enumerate() {
            colors = colors
                .item(PopupItem::new(format!("color:{i}"), *name).checked(current == Some(*c)));
        }
        PopupMenu::new()
            .item(PopupItem::new("rename", "Rename"))
            .item(PopupItem::new("left", "Move left"))
            .item(PopupItem::new("right", "Move right"))
            .separator()
            .submenu("Border color", colors)
            .separator()
            .item(PopupItem::new("delete", "Delete column").destructive(true))
    }

    pub fn apply_column_menu(&mut self, ci: usize, picked: Option<&str>, tx: &mut Tx) {
        match picked {
            Some("rename") => self.start_rename(ci, tx),
            Some("left") => self.move_column(ci, -1),
            Some("right") => self.move_column(ci, 1),
            Some("delete") => self.delete_column(ci),
            Some("color:none") => self.set_column_color(ci, None),
            Some(id) if id.starts_with("color:") => {
                if let Ok(index) = id["color:".len()..].parse::<usize>()
                    && let Some((_, color)) = crate::ui::PALETTE.get(index)
                {
                    self.set_column_color(ci, Some(*color));
                }
            }
            _ => {}
        }
    }

    // ----- Cards -----

    pub fn toggle_card(&mut self, id: u64, tx: &mut Tx) {
        if self.pending.remove(&id).is_none() {
            self.pending.insert(id, self.now);
            tx.wake_after(Duration::from_millis(16));
        }
        tx.instant();
    }

    pub fn pending_progress(&self, id: u64) -> Option<f32> {
        let t = *self.pending.get(&id)?;
        let p = ((self.now - t) / self.board.check_delay.max(0.01)).clamp(0.0, 1.0) as f32;
        Some(p)
    }

    pub fn open_new_card(&mut self, ci: usize, tx: &mut Tx) {
        if ci >= self.board.columns.len() {
            return;
        }
        let card = Card {
            id: self.board.new_id(),
            ..Default::default()
        };
        let due = today();
        self.editor = Some(Editor {
            title: TextEdit::new(""),
            description: TextEdit::new(""),
            tags: TextEdit::new(""),
            has_due: false,
            due: DateFieldState::new(Some(date_to_value(due))),
            card,
            col: ci,
        });
        tx.focus("editor-title", false);
        tx.instant();
    }

    pub fn open_edit_card(&mut self, id: u64, tx: &mut Tx) {
        let Some((ci, i)) = self.board.find(id) else {
            return;
        };
        let card = self.board.columns[ci].cards[i].clone();
        let due = card.due.unwrap_or_else(today);
        self.editor = Some(Editor {
            title: TextEdit::new(card.title.clone()),
            description: TextEdit::new(card.description.clone()),
            tags: TextEdit::new(card.tags.join(", ")),
            has_due: card.due.is_some(),
            due: DateFieldState::new(Some(date_to_value(due))),
            card,
            col: ci,
        });
        tx.instant();
    }

    pub fn close_editor(&mut self, tx: &mut Tx) {
        self.editor = None;
        tx.blur();
        tx.instant();
    }

    pub fn save_editor(&mut self, tx: &mut Tx) {
        let Some(mut ed) = self.editor.take() else {
            return;
        };
        let title = ed.title.text.trim().to_string();
        if title.is_empty() {
            self.editor = Some(ed);
            return;
        }
        ed.card.title = title;
        ed.card.description = ed.description.text.clone();
        ed.card.due = if ed.has_due {
            ed.due.value().and_then(value_to_date)
        } else {
            None
        };
        ed.card.tags = normalize_tags(ed.tags.text.split(',').map(|t| t.to_string()));
        if let Some((ci, i)) = self.board.find(ed.card.id) {
            self.board.columns[ci].cards[i] = ed.card;
        } else if let Some(col) = self.board.columns.get_mut(ed.col) {
            col.cards.push(ed.card);
        }
        self.save_now();
        tx.blur();
        tx.instant();
    }

    pub fn delete_editor_card(&mut self, tx: &mut Tx) {
        let Some(ed) = self.editor.take() else { return };
        if self.board.find(ed.card.id).is_some() {
            self.board.take(ed.card.id);
            self.pending.remove(&ed.card.id);
            self.save_now();
        }
        tx.blur();
        tx.instant();
    }

    pub fn editor_input_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if matches!(&ev.key, Key::Escape) {
            self.close_editor(tx);
            return true;
        }
        let ctrl = ev.mods.ctrl || ev.mods.cmd;
        if ctrl && matches!(&ev.key, Key::Enter) {
            self.save_editor(tx);
            return true;
        }
        false
    }

    pub fn delete_card(&mut self, id: u64) {
        self.board.take(id);
        self.pending.remove(&id);
        self.save_now();
    }

    pub fn move_card_action(&mut self, card: u64, to_col: usize, before: Option<u64>) {
        if self.board.find(card).is_none() || to_col >= self.board.columns.len() {
            return;
        }
        if before == Some(card) {
            return;
        }
        let Some((_, c)) = self.board.take(card) else {
            return;
        };
        let col = &mut self.board.columns[to_col];
        let at = before
            .and_then(|t| col.cards.iter().position(|k| k.id == t))
            .unwrap_or(col.cards.len());
        col.cards.insert(at, c);
        self.drag_over_card = None;
        self.drag_over_column = None;
        self.save_now();
    }

    pub fn card_menu(&self, id: u64) -> PopupMenu {
        let checked = self.pending.contains_key(&id);
        PopupMenu::new()
            .item(PopupItem::new("edit", "Edit"))
            .item(PopupItem::new(
                "toggle",
                if checked { "Undo check" } else { "Mark done" },
            ))
            .separator()
            .item(PopupItem::new("delete", "Delete").destructive(true))
    }

    pub fn apply_card_menu(&mut self, id: u64, picked: Option<&str>, tx: &mut Tx) {
        match picked {
            Some("edit") => self.open_edit_card(id, tx),
            Some("toggle") => self.toggle_card(id, tx),
            Some("delete") => self.delete_card(id),
            _ => {}
        }
    }

    pub fn show_card_menu(&mut self, id: u64, at: PointerPress, tx: &mut Tx) {
        tx.popup_menu(self.card_menu(id), at, move |s: &mut App, picked, tx| {
            s.apply_card_menu(id, picked, tx);
        });
    }

    // ----- Archive -----

    pub fn restore_archived(&mut self, index: usize) {
        if index < self.board.archive.len() {
            self.board.restore(index);
            self.save_now();
        }
    }

    pub fn delete_archived(&mut self, index: usize) {
        if index < self.board.archive.len() {
            self.board.archive.remove(index);
            self.save_now();
        }
    }

    pub fn clear_archive(&mut self) {
        self.board.clear_archive();
        self.save_now();
    }

    // ----- Settings -----

    pub fn open_settings(&mut self, tx: &mut Tx) {
        self.delay_input = TextEdit::new(format_delay(self.board.check_delay));
        self.days_input = TextEdit::new(self.board.archive_days.to_string());
        self.root_input = TextEdit::new(self.settings.workspace_root.display().to_string());
        self.settings_open = true;
        tx.instant();
    }

    pub fn close_settings(&mut self, tx: &mut Tx) {
        self.settings_open = false;
        self.confirm_days = None;
        self.settings_error = None;
        tx.blur();
        tx.instant();
    }

    pub fn set_theme(&mut self, mode: ThemeMode, tx: &mut Tx) {
        if self.settings.theme != mode {
            self.settings.theme = mode;
            self.save_settings();
            tx.instant();
        }
    }

    pub fn apply_delay_text(&mut self) {
        if self.store.is_none() {
            return;
        }
        let text = self.delay_input.text.trim();
        if let Ok(v) = text.parse::<f64>()
            && (0.0..=60.0).contains(&v)
            && (v - self.board.check_delay).abs() > 1e-9
        {
            self.board.check_delay = v;
            self.save_now();
        }
    }

    pub fn days_draft(&self) -> Option<u32> {
        self.days_input
            .text
            .trim()
            .parse::<u32>()
            .ok()
            .map(|d| d.min(3650))
    }

    pub fn apply_days(&mut self, tx: &mut Tx) {
        if self.store.is_none() {
            return;
        }
        let Some(days) = self.days_draft() else {
            return;
        };
        let current = self.board.archive_days;
        if days == current {
            return;
        }
        let reducing = days != 0 && (current == 0 || days < current);
        if reducing {
            self.confirm_days = Some(days);
            tx.instant();
        } else {
            self.board.archive_days = days;
            self.days_input = TextEdit::new(days.to_string());
            self.save_now();
            tx.instant();
        }
    }

    pub fn confirm_archive_days(&mut self, tx: &mut Tx) {
        if self.store.is_none() {
            return;
        }
        if let Some(days) = self.confirm_days.take() {
            self.board.archive_days = days;
            self.board.prune_archive();
            self.days_input = TextEdit::new(days.to_string());
            self.save_now();
            tx.instant();
        }
    }

    pub fn cancel_confirm_days(&mut self, tx: &mut Tx) {
        self.confirm_days = None;
        self.days_input = TextEdit::new(self.board.archive_days.to_string());
        tx.instant();
    }

    pub fn copy_data_path(&self, tx: &mut Tx) {
        if let Some(store) = &self.store {
            tx.copy(store.path().display().to_string());
        }
    }

    pub fn active_board_path(&self) -> Option<&Path> {
        self.store.as_ref().map(|s| s.path())
    }

    // ----- Filtering -----

    pub fn matches_filter(&self, card: &Card) -> bool {
        card.matches_text(&self.filter.text)
    }

    pub fn filtered_columns(&self) -> Vec<(usize, &Column)> {
        self.board.columns.iter().enumerate().collect()
    }

    // ----- Watch helper for tests -----

    pub fn set_now(&mut self, now: f64) {
        self.now = now;
    }
}
