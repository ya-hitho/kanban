//! Behavior tests against the real Rune runtime with no screen.

use std::path::PathBuf;

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::App;
use crate::model::{Archived, Board, Card, ThemeMode};
use crate::store::{self, Store};

struct Window {
    rt: Runtime<App>,
    #[allow(dead_code)]
    clipboard: rune::clipboard::MemoryClipboard,
    dir: PathBuf,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Window {
    fn with_store(store: Store, dir: PathBuf) -> Self {
        let init_store = store.clone();
        let app = crate::build_with(move || App::with_store(init_store));
        let mut rt = app.headless_runtime((1280.0, 800.0), Env::new(false, 2.0));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        let mut w = Self { rt, clipboard, dir };
        w.frames(4);
        w
    }

    fn with_board(board: Board) -> Self {
        let (store, dir) = store::temp_store("ui");
        store.save(&board).expect("save test board");
        Self::with_store(store, dir)
    }

    fn default_with_cards() -> Self {
        let mut b = Board {
            theme: ThemeMode::Dark,
            ..Default::default()
        };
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
    let saved = w.rt.state.store.load();
    assert_eq!(saved.columns[3].title, "Ideas");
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
    // Change color through the palette, then save.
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
        theme: ThemeMode::Dark,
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
    // Untick before the delay cancels it.
    w.click(&format!("card-check-{id}"));
    w.frames(30);
    assert!(w.rt.state.board.find(id).is_some());
    // Tick again and let it expire.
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
    // Drop on the empty lower part of the In progress column.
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
    let mut b = Board {
        theme: ThemeMode::Dark,
        ..Default::default()
    };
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
        theme: ThemeMode::Dark,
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
    assert_eq!(w.rt.state.board.theme, ThemeMode::Light);
    // Reducing retention opens the confirmation dialog.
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
fn column_color_menu_applies_palette() {
    let mut w = Window::default_with_cards();
    w.rt.update(|app, tx| app.apply_column_menu(0, Some("color:0"), tx));
    w.frames(1);
    assert_eq!(w.rt.state.board.columns[0].color, Some([229, 72, 77]));
    w.rt.update(|app, tx| app.apply_column_menu(0, Some("color:none"), tx));
    w.frames(1);
    assert_eq!(w.rt.state.board.columns[0].color, None);
}

#[test]
fn external_change_reloads_board() {
    let b = Board {
        theme: ThemeMode::Dark,
        ..Default::default()
    };
    let mut w = Window::with_board(b);
    let store = w.rt.state.store.clone();
    let card = store
        .update(|b| b.add_card(1, "From MCP", "", None, None, vec![]))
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
            .any(|c| c.title == "From MCP")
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
    assert_eq!(b.theme, ThemeMode::Light);
    assert_eq!((b.archive_days, b.check_delay, b.next_id), (0, 2.5, 5));
    assert_eq!(b.columns.len(), 1);
    assert_eq!(b.columns[0].cards[0].title, "x");

    let b: Board = serde_json::from_str(r#"{"theme":"Dark","columns":[]}"#).unwrap();
    assert_eq!(b.theme, ThemeMode::Dark);
    let b: Board = serde_json::from_str(r#"{"columns":[]}"#).unwrap();
    assert_eq!(b.theme, ThemeMode::System);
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
