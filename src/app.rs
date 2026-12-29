//! Board state, editing sessions, and the actions the window can take.

use std::collections::HashMap;
use std::time::Duration;

use jiff::{Zoned, civil::Date};
use rune::{Key, KeyEvent, PointerPress, PopupItem, PopupMenu, PopupMenuRequest, TextEdit, Tx};
use rune_kit::{DateFieldState, DateValue};

use crate::model::{Board, Card, Column, SortMode, ThemeMode, normalize_tags};
use crate::store::{Stamp, Store};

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
    pub board: Board,
    pub store: Store,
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
    pub confirm_days: Option<u32>,
    /// Column id whose menu is open.
    pub column_menu: Option<u64>,
    pub menu: Option<PopupMenuRequest>,
    pub drag_over_card: Option<u64>,
    pub drag_over_column: Option<u64>,
    /// Board card faded after being checked off but not yet archived.
    pub now: f64,
    next_watch: f64,
    pub dirty: bool,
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

impl App {
    pub fn launch() -> Self {
        Self::with_store(Store::default())
    }

    pub fn with_store(store: Store) -> Self {
        let mut board = store.load();
        board.prune_archive();
        let stamp = store.stamp();
        let delay_input = TextEdit::new(format_delay(board.check_delay));
        let days_input = TextEdit::new(board.archive_days.to_string());
        Self {
            board,
            store,
            stamp,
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
            dirty: false,
        }
    }

    /// Called at the start of every frame: archive due cards, animate fades, watch the file.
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
        if self.pending.is_empty() {
            tx.wake_at(self.next_watch);
        }

        if self.dirty {
            self.save_now();
            changed = true;
        }
        changed
    }

    pub fn on_exit(&mut self) {
        for id in self.pending.keys().copied().collect::<Vec<_>>() {
            self.board.archive_card(id);
        }
        self.pending.clear();
        self.save_now();
    }

    pub fn save_now(&mut self) {
        match self.store.save(&self.board) {
            Ok(stamp) => {
                self.stamp = Some(stamp);
                self.dirty = false;
            }
            Err(e) => eprintln!(
                "kanban: failed to save {}: {e}",
                self.store.path().display()
            ),
        }
    }

    /// Reload the board when `kanban-mcp` or a hand edit changed the file.
    pub fn sync_from_disk(&mut self) -> bool {
        let stamp = self.store.stamp();
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        let mut board = self.store.load();
        board.prune_archive();
        self.delay_input = TextEdit::new(format_delay(board.check_delay));
        self.days_input = TextEdit::new(board.archive_days.to_string());
        self.confirm_days = None;
        self.board = board;
        self.dirty = false;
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
        self.settings_open = true;
        tx.instant();
    }

    pub fn close_settings(&mut self, tx: &mut Tx) {
        self.settings_open = false;
        self.confirm_days = None;
        tx.blur();
        tx.instant();
    }

    pub fn set_theme(&mut self, mode: ThemeMode, tx: &mut Tx) {
        if self.board.theme != mode {
            self.board.theme = mode;
            self.save_now();
            tx.instant();
        }
    }

    pub fn apply_delay_text(&mut self) {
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
        tx.copy(self.store.path().display().to_string());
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
