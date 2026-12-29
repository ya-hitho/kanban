//! The Rune window: top bar, board of columns and cards, archive, and dialogs.

use rune::{
    Align, Color, Cursor, Cx, Drag, DragPayload, El, Icon, PayloadHover, Phase, PointerEvent,
    PointerPress, PopupItem, PopupMenu, ScrollSpec, Tx, col, el, icon, row, text, text_input,
};
use rune_kit::{DateField, Dialog, Kit, Menu, MenuMetrics, ScrollBar};

use crate::app::{App, today};
use crate::model::{Card, SortMode, ThemeMode};
use crate::theme::{PACE, Theme, font, icons, rgb, tag_colors, theme, tint_on};

pub const BAR_H: f32 = 52.0;
const COLUMN_W: f32 = 360.0;
const COLUMN_GAP: f32 = 16.0;
const BOARD_PAD: f32 = 20.0;
const ARCHIVE_MIN: f32 = 280.0;
const ARCHIVE_MAX: f32 = 520.0;

/// Drag payload for a card.
pub struct CardDrag(pub u64);

pub const PALETTE: [(&str, [u8; 3]); 8] = [
    ("Red", [229, 72, 77]),
    ("Orange", [242, 140, 40]),
    ("Yellow", [230, 190, 40]),
    ("Green", [70, 167, 88]),
    ("Teal", [18, 165, 148]),
    ("Blue", [62, 99, 221]),
    ("Purple", [142, 78, 198]),
    ("Pink", [214, 64, 159]),
];

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    cx.keyboard_focus_only();
    let system_dark = cx.system_dark();
    let dark = app.settings.theme.is_dark(system_dark);
    let t = theme(dark);
    let mut kit = Kit::neutral(dark);
    kit.c.bg_accent = t.accent;
    kit.metrics.menu = Some(MenuMetrics {
        padding: 4.0,
        separator_above: 4.0,
        separator_below: 4.0,
        fill: Some(t.panel),
        ..MenuMetrics::kit(&kit)
    });
    let hair = if cx.env().scale >= 1.5 { 0.5 } else { 1.0 };

    let mut layer = Vec::new();
    let main = if let Some(name) = &app.active_project {
        main_area(app, name, &t, &kit, hair)
    } else {
        empty_workspace(app, &t)
    };
    let mut root = row()
        .key("app")
        .w_full()
        .h_full()
        .fill(t.board_bg())
        .child(sidebar_impl(app, &t, &kit))
        .child(main)
        .on_window_focus(|s: &mut App, focused, tx: &mut Tx| {
            if focused && s.rescan_workspace() {
                tx.instant();
            }
        });

    editor_dialog(app, &t, &kit, &mut layer);
    settings_dialog(app, &t, &kit, &mut layer);
    confirm_dialog(app, &t, &kit, &mut layer);
    close_confirm_dialog(app, &t, &kit, &mut layer);
    if let Some(req) = &app.menu {
        let mut menu_layer = Vec::new();
        Menu::from_popup_menu(
            "menu",
            req,
            |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
                s.menu = None;
                tx.resolve_popup_menu(picked);
            },
        )
        .build(&kit, &mut menu_layer);
        layer.extend(menu_layer);
    }
    root = root.children(layer);
    root.time_scale(PACE)
}

// ---------- Shared controls ----------

fn button(t: &Theme, key: &str, label: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .focusable(true)
        .h(36.0)
        .min_w(36.0)
        .px(12.0)
        .gap(8.0)
        .center()
        .radius(9.0)
        .hover(t.hover)
        .press(t.press)
}

fn icon_button(t: &Theme, key: &str, label: &str, glyph: &'static Icon) -> El {
    button(t, key, label)
        .w(36.0)
        .px(0.0)
        .child(icon(glyph, 18.0).color(t.muted))
}

fn primary_button(t: &Theme, key: &str, label: &str, glyph: Option<&'static Icon>) -> El {
    let mut b = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .focusable(true)
        .h(38.0)
        .px(16.0)
        .gap(8.0)
        .center()
        .radius(10.0)
        .fill(t.accent)
        .hover(t.accent.mix(t.bg, 0.14))
        .press(t.accent.mix(t.bg, 0.24));
    if let Some(g) = glyph {
        b = b.child(icon(g, 17.0).color(t.on_accent));
    }
    b.child(
        text(label.to_string())
            .font(font(13.0, 600.0))
            .color(t.on_accent),
    )
}

fn label(t: &Theme, s: impl Into<String>) -> El {
    text(s.into()).font(font(14.0, 600.0)).color(t.text)
}

fn hint(t: &Theme, s: impl Into<String>) -> El {
    text(s.into()).font(font(13.0, 400.0)).color(t.muted).wrap()
}

fn divider(t: &Theme, hair: f32) -> El {
    el().w_full().h(hair).fill(t.edge)
}

fn icon_text_button(
    t: &Theme,
    key: &str,
    label_text: &str,
    glyph: &'static Icon,
    ink: Color,
) -> El {
    button(t, key, label_text)
        .px(12.0)
        .gap(7.0)
        .child(icon(glyph, 16.0).color(ink))
        .child(
            text(label_text.to_string())
                .font(font(13.0, 500.0))
                .color(ink),
        )
}

// ---------- Sidebar ----------

fn sidebar_impl(app: &App, t: &Theme, kit: &Kit) -> El {
    let mut list = col()
        .key("project-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(12.0)
        .gap(4.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if app.projects.is_empty() {
        list = list.child(
            text("No projects")
                .font(font(13.0, 400.0))
                .color(t.faint)
                .px(10.0)
                .py(8.0),
        );
    } else {
        let rows: Vec<El> = app
            .projects
            .iter()
            .map(|project| {
                let active = app.active_project.as_deref() == Some(project.name.as_str());
                let name = project.name.clone();
                let name_for_press = name.clone();
                let mut row_el = row()
                    .key(format!("project-{}", project.name))
                    .role("button")
                    .label(format!("Open project {name}"))
                    .help(name.clone())
                    .focusable(true)
                    .w_full()
                    .h(40.0)
                    .px(12.0)
                    .radius(9.0)
                    .items_center()
                    .gap(8.0)
                    .hover(t.hover)
                    .press(t.press)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        if s.active_project.as_deref() != Some(name_for_press.as_str()) {
                            s.select_project(&name_for_press, tx);
                        }
                    })
                    .child(
                        text(name)
                            .font(font(14.0, if active { 600.0 } else { 500.0 }))
                            .color(if active { t.text } else { t.muted })
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    );
                if active {
                    row_el = row_el
                        .fill(t.on_fill())
                        .child(el().size(7.0, 7.0).radius(4.0).fill(t.accent));
                }
                row_el
            })
            .collect();
        list = list.children(rows);
    }
    let list = list.scroll_bar(kit);

    let header = row()
        .w_full()
        .h(BAR_H)
        .px(20.0)
        .items_center()
        .child(
            text("Kanban")
                .key("brand")
                .font(font(17.0, 600.0))
                .color(t.text),
        )
        .key("sidebar-header")
        .pipe(|bar| {
            col()
                .w_full()
                .child(bar)
                .child(el().w_full().h(1.0).fill(t.edge))
        });

    let footer = col()
        .key("sidebar-footer")
        .w_full()
        .padding(12.0)
        .gap(4.0)
        .child(el().w_full().h(1.0).fill(t.edge))
        .child(
            sidebar_action(t, "refresh-projects", "Refresh", &icons::REFRESH)
                .on_press(|s: &mut App, tx: &mut Tx| s.refresh_workspace(tx)),
        )
        .child(
            sidebar_action(t, "open-settings", "Settings", &icons::SETTINGS)
                .on_press(|s: &mut App, tx: &mut Tx| s.open_settings(tx)),
        );

    col()
        .key("sidebar")
        .w(248.0)
        .shrink_by(0.0)
        .h_full()
        .fill(t.sidebar)
        .child(header)
        .child(list)
        .child(footer)
}

fn sidebar_action(t: &Theme, key: &str, label_text: &str, glyph: &'static Icon) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(label_text.to_string())
        .help(label_text.to_string())
        .focusable(true)
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .radius(9.0)
        .hover(t.hover)
        .press(t.press)
        .child(icon(glyph, 17.0).color(t.muted))
        .child(
            text(label_text.to_string())
                .font(font(13.0, 500.0))
                .color(t.muted),
        )
}

fn empty_workspace(app: &App, t: &Theme) -> El {
    col()
        .key("empty-workspace")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center()
        .gap(12.0)
        .padding(32.0)
        .child(
            text("No projects in this workspace")
                .font(font(17.0, 600.0))
                .color(t.text),
        )
        .child(
            text(app.settings.workspace_root.display().to_string())
                .key("workspace-empty-path")
                .font(font(13.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
        .child(
            text("Create a project folder here or choose another workspace folder in Settings.")
                .font(font(13.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
        .child(
            primary_button(t, "empty-settings", "Open Settings", None)
                .mt(6.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.open_settings(tx)),
        )
}

// ---------- Top bar ----------

fn main_area(app: &App, project_name: &str, t: &Theme, kit: &Kit, hair: f32) -> El {
    let mut main = col()
        .key("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(top_bar(app, project_name, t, hair));
    if let Some(warning) = &app.board_warning {
        main = main.child(notice_bar(
            t,
            "board-warning",
            warning,
            Color::srgb(0xF2_8C_28),
        ));
    }
    if let Some(error) = &app.save_error {
        main = main.child(notice_bar(t, "save-error", error, t.danger));
    }
    main.child(content(app, t, kit))
}

fn notice_bar(t: &Theme, key: &str, message: &str, ink: Color) -> El {
    row()
        .key(key.to_string())
        .role("alert")
        .label(message.to_string())
        .w_full()
        .px(20.0)
        .py(10.0)
        .gap(10.0)
        .items_start()
        .fill(ink.alpha(if t.dark { 0.16 } else { 0.10 }))
        .child(icon(&icons::ALERT, 16.0).color(ink))
        .child(
            text(message.to_string())
                .font(font(13.0, 500.0))
                .color(t.text)
                .wrap_anywhere()
                .grow(1.0)
                .min_w(0.0),
        )
}

fn top_bar(app: &App, project_name: &str, t: &Theme, hair: f32) -> El {
    let mut search = row()
        .key("filter-wrap")
        .h(38.0)
        .grow(1.0)
        .min_w(140.0)
        .max_w(320.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(10.0)
        .fill(t.field)
        .child(icon(&icons::SEARCH, 16.0).color(t.muted))
        .child(
            text_input(&app.filter, font(14.0, 400.0))
                .key("filter")
                .label("Filter cards")
                .placeholder("Filter by text or tag", t.muted)
                .single_line()
                .color(t.text)
                .caret(t.accent, t.accent.alpha(0.25))
                .align_y(Align::Center)
                .no_focus_ring()
                .grow(1.0)
                .h_full()
                .on_edit(|s: &mut App| &mut s.filter),
        );
    if !app.filter.text.is_empty() {
        search = search.child(
            el().key("clear-filter")
                .role("button")
                .label("Clear filter")
                .help("Clear filter")
                .focusable(true)
                .size(24.0, 24.0)
                .center()
                .radius(12.0)
                .hover(t.hover)
                .child(icon(&icons::CLOSE, 13.0).color(t.muted))
                .on_press(|s: &mut App| s.filter.clear()),
        );
    }

    let archive_count = app.board.archive.len();
    let mut archive_btn = row()
        .key("archive-toggle")
        .role("button")
        .label(format!("Archive, {archive_count} cards"))
        .focusable(true)
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(9.0)
        .hover(t.hover)
        .on_press(|s: &mut App, tx: &mut Tx| {
            s.show_archive = !s.show_archive;
            tx.instant();
        });
    if app.show_archive {
        archive_btn = archive_btn.fill(t.on_fill());
    }
    let archive_ink = if app.show_archive { t.accent } else { t.muted };
    archive_btn = archive_btn
        .child(icon(&icons::ARCHIVE, 17.0).color(archive_ink))
        .child(
            text("Archive")
                .font(font(13.0, 500.0))
                .color(if app.show_archive { t.text } else { t.muted }),
        )
        .child(
            el().h(22.0)
                .min_w(22.0)
                .px(6.0)
                .center()
                .radius(11.0)
                .fill(t.field)
                .child(
                    text(archive_count.to_string())
                        .font(font(12.0, 600.0))
                        .color(t.muted),
                ),
        );

    row()
        .key("topbar")
        .role("toolbar")
        .w_full()
        .h(BAR_H)
        .fill(t.bg)
        .items_center()
        .gap(12.0)
        .pl(20.0)
        .pr(16.0)
        .window_drag()
        .child(
            text(project_name.to_string())
                .key("project-title")
                .font(font(17.0, 600.0))
                .color(t.text)
                .help(project_name.to_string())
                .truncate()
                .max_w(220.0)
                .shrink_by(0.0)
                .pr(8.0),
        )
        .child(
            primary_button(t, "add-column", "Add column", Some(&icons::PLUS))
                .h(36.0)
                .px(14.0)
                .label("Add column")
                .shrink_by(0.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.add_column(tx)),
        )
        .child(search)
        .child(el().grow(1.0))
        .child(archive_btn.shrink_by(0.0))
        .key("topbar-row")
        .pipe(|bar| {
            col()
                .w_full()
                .child(bar)
                .child(el().w_full().h(hair).fill(t.edge))
        })
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl<T> Pipe for T {}

// ---------- Board ----------

fn content(app: &App, t: &Theme, kit: &Kit) -> El {
    let mut r = row().key("content").w_full().grow(1.0).min_h(0.0);
    r = r.child(board(app, t, kit).grow(1.0).min_w(0.0));
    if app.show_archive {
        r = r.child(archive_splitter(app, t));
        r = r.child(archive_panel(app, t, kit));
    }
    r
}

fn board(app: &App, t: &Theme, kit: &Kit) -> El {
    let columns: Vec<El> = (0..app.board.columns.len())
        .map(|ci| column(app, ci, t, kit))
        .collect();
    if columns.is_empty() {
        return col()
            .key("empty-board")
            .w_full()
            .h_full()
            .center()
            .gap(12.0)
            .child(text("No columns yet").font(font(17.0, 600.0)).color(t.text))
            .child(
                text("Use + Column in the top bar to add one.")
                    .font(font(14.0, 400.0))
                    .color(t.muted),
            );
    }
    col()
        .key("board")
        .w_full()
        .h_full()
        .padding(BOARD_PAD)
        .child(
            row()
                .key("board-track")
                .h_full()
                .gap(COLUMN_GAP)
                .children(columns)
                .scroll_x()
                .scroll_bar_styled(rune_kit::ScrollBarStyle::from_kit(kit).horizontal())
                .grow(1.0)
                .min_h(0.0),
        )
}

fn column(app: &App, ci: usize, t: &Theme, kit: &Kit) -> El {
    let col_data = &app.board.columns[ci];
    let col_id = col_data.id;
    let title = col_data.title.clone();
    let renaming = app.renaming == Some(col_id);
    let over_column = app.drag_over_column == Some(col_id);

    // Header row 1: title, count, menu.
    let mut header = row().w_full().gap(10.0).items_center().min_h(40.0);
    if renaming {
        header = header.child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .h(40.0)
                .px(10.0)
                .items_center()
                .radius(9.0)
                .fill(t.field)
                .child(
                    text_input(&app.rename_input, font(16.0, 600.0))
                        .key("column-rename")
                        .label("Column name")
                        .single_line()
                        .color(t.text)
                        .caret(t.accent, t.accent.alpha(0.25))
                        .align_y(Align::Center)
                        .no_focus_ring()
                        .grow(1.0)
                        .h_full()
                        .on_edit(|s: &mut App| &mut s.rename_input)
                        .on_submit(|s: &mut App, tx: &mut Tx| s.commit_rename(tx))
                        .on_focus_change(|s: &mut App, on, tx| {
                            if !on {
                                s.commit_rename(tx);
                            }
                        })
                        .on_input_key(|s: &mut App, ev, tx| s.rename_key(ev, tx)),
                ),
        );
    } else {
        let edit_ci = ci;
        header = header
            .child(
                text(title.clone())
                    .key(format!("column-title-{col_id}"))
                    .font(font(16.0, 600.0))
                    .color(t.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .cursor(Cursor::Pointer)
                    .on_double_press(move |s: &mut App, tx: &mut Tx| s.start_rename(edit_ci, tx))
                    .help("Double-click to rename"),
            )
            .child(
                el().h(24.0)
                    .min_w(26.0)
                    .px(8.0)
                    .center()
                    .radius(12.0)
                    .fill(t.field)
                    .child(
                        text(col_data.cards.len().to_string())
                            .font(font(12.0, 600.0))
                            .color(t.muted),
                    ),
            );
    }
    let menu_ci = ci;
    let menu_key = format!("column-menu-{col_id}");
    let menu_anchor = menu_key.clone();
    header = header.child(
        icon_button(t, &menu_key, "Column menu", &icons::MORE)
            .size(36.0, 36.0)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                let menu = s.column_menu_for(menu_ci);
                tx.popup_menu(menu, menu_anchor.clone(), move |s: &mut App, picked, tx| {
                    s.apply_column_menu(menu_ci, picked, tx);
                });
            }),
    );

    // Header row 2: sort selector.
    let sort_ci = ci;
    let sort_label = col_data.sort.label();
    let sort_key = format!("column-sort-{col_id}");
    let sort_anchor = sort_key.clone();
    let sort_btn = button(t, &sort_key, "Sort cards")
        .h(34.0)
        .px(10.0)
        .gap(6.0)
        .child(text("Sort:").font(font(12.0, 500.0)).color(t.muted))
        .child(
            text(sort_label.to_string())
                .font(font(13.0, 500.0))
                .color(t.text),
        )
        .child(icon(&icons::CHEVRON, 14.0).color(t.muted))
        .on_press(move |_s: &mut App, tx: &mut Tx| {
            tx.popup_menu(
                sort_menu(),
                sort_anchor.clone(),
                move |s: &mut App, picked, _tx| {
                    let mode = match picked {
                        Some("Title") => SortMode::Title,
                        Some("Due date") => SortMode::DueDate,
                        Some("Manual") => SortMode::Manual,
                        _ => return,
                    };
                    s.set_column_sort(sort_ci, mode);
                },
            );
        });

    // Cards.
    let order = col_data.display_order();
    let mut card_els = Vec::new();
    for i in order {
        let card = &col_data.cards[i];
        if !app.matches_filter(card) {
            continue;
        }
        card_els.push(card_outer(app, ci, col_id, card, t));
    }
    let mut cards = col()
        .key(format!("cards-{col_id}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if card_els.is_empty() {
        let message = if app.filter.text.trim().is_empty() {
            "No cards yet"
        } else {
            "No cards match this filter"
        };
        cards = cards.child(
            text(message)
                .font(font(13.0, 400.0))
                .color(t.faint)
                .w_full()
                .py(12.0)
                .align(Align::Center),
        );
    } else {
        cards = cards.children(card_els);
    }
    let cards = cards.scroll_bar(kit);

    let add_ci = ci;
    let add_btn = row()
        .key(format!("add-card-{col_id}"))
        .role("button")
        .label(format!("Add card to {title}"))
        .help("Add card")
        .focusable(true)
        .w_full()
        .h(42.0)
        .gap(8.0)
        .items_center()
        .justify_center()
        .radius(10.0)
        .border(1.0, t.line)
        .hover(t.hover)
        .press(t.press)
        .child(icon(&icons::PLUS, 16.0).color(t.muted))
        .child(text("Add card").font(font(13.0, 500.0)).color(t.muted))
        .on_press(move |s: &mut App, tx: &mut Tx| s.open_new_card(add_ci, tx));

    let border_color = if over_column {
        t.accent
    } else if let Some(c) = col_data.color {
        tint_on(c, t.column(), if t.dark { 0.25 } else { 0.35 })
    } else {
        t.line
    };
    let fill = if over_column {
        t.column().mix(t.accent, if t.dark { 0.07 } else { 0.04 })
    } else {
        t.column()
    };

    col()
        .key(format!("column-{col_id}"))
        .role("group")
        .label(format!("{title} column"))
        .w(COLUMN_W)
        .shrink_by(0.0)
        .h_full()
        .fill(fill)
        .radius(14.0)
        .border(
            if col_data.color.is_some() || over_column {
                2.0
            } else {
                1.0
            },
            border_color,
        )
        .padding(16.0)
        .gap(12.0)
        .child(header)
        .child(row().w_full().gap(8.0).items_center().child(sort_btn))
        .child(divider(t, 1.0))
        .child(cards)
        .child(add_btn)
        .accepts_payload(|_: &App, p: &DragPayload| p.is::<CardDrag>())
        .on_payload_hover(move |s: &mut App, h: &PayloadHover, tx: &mut Tx| {
            if h.over() {
                s.drag_over_column = Some(col_id);
                s.drag_over_card = None;
            } else if s.drag_over_column == Some(col_id) {
                s.drag_over_column = None;
            }
            tx.instant();
        })
        .on_payload_drop_as(
            move |s: &mut App, d: &CardDrag, _p: PointerEvent, tx: &mut Tx| {
                s.drag_over_card = None;
                s.drag_over_column = None;
                let Some(ci) = s.board.columns.iter().position(|c| c.id == col_id) else {
                    return;
                };
                let same_col = s.board.find(d.0).map(|(c, _)| c) == Some(ci);
                let col = &s.board.columns[ci];
                let blocked = same_col && !col.cards.is_empty() && col.sort != SortMode::Manual;
                if !blocked {
                    s.move_card_action(d.0, ci, None);
                }
                tx.instant();
            },
        )
}

fn sort_menu() -> PopupMenu {
    PopupMenu::new()
        .item(PopupItem::new("Manual", "Manual"))
        .item(PopupItem::new("Title", "Title"))
        .item(PopupItem::new("Due date", "Due date"))
}

fn card_outer(app: &App, ci: usize, col_id: u64, card: &Card, t: &Theme) -> El {
    let card_id = card.id;
    let manual = app.board.columns[ci].sort == SortMode::Manual;
    let over_card = app.drag_over_card == Some(card_id);
    let card_el = card_view(app, card, t);
    let mut wrap = col().key(format!("card-wrap-{card_id}")).w_full().gap(4.0);
    if over_card && manual {
        wrap = wrap.child(
            el().w_full()
                .h(3.0)
                .radius(2.0)
                .fill(t.accent)
                .a11y_hidden(),
        );
    }
    wrap.child(card_el)
        .accepts_payload(move |s: &App, p: &DragPayload| {
            p.is::<CardDrag>()
                && s.board
                    .columns
                    .get(ci)
                    .is_some_and(|c| c.sort == SortMode::Manual)
                && p.downcast_ref::<CardDrag>().is_some_and(|d| d.0 != card_id)
        })
        .on_payload_hover(move |s: &mut App, h: &PayloadHover, tx: &mut Tx| {
            if h.over() {
                s.drag_over_card = Some(card_id);
                s.drag_over_column = Some(col_id);
            } else if s.drag_over_card == Some(card_id) {
                s.drag_over_card = None;
            }
            tx.instant();
        })
        .on_payload_drop_as(
            move |s: &mut App, d: &CardDrag, _p: PointerEvent, tx: &mut Tx| {
                if d.0 != card_id {
                    s.move_card_action(d.0, ci, Some(card_id));
                }
                s.drag_over_card = None;
                s.drag_over_column = None;
                tx.instant();
            },
        )
}

fn card_view(app: &App, card: &Card, t: &Theme) -> El {
    let id = card.id;
    let progress = app.pending_progress(id);
    let checked = progress.is_some();
    let fade = 1.0 - progress.unwrap_or(0.0) * 0.7;

    let mut top = row().w_full().gap(10.0).items_start();
    top = top.child(card_checkbox(t, id, checked));
    top = top.child({
        let title = card.title.clone();
        let mut title_el = text(title.clone())
            .key(format!("card-title-{id}"))
            .font(font(15.0, 600.0))
            .color(if checked { t.muted } else { t.text })
            .wrap()
            .grow(1.0)
            .min_w(0.0);
        if checked {
            title_el = title_el.strike(0, title.len(), None);
        }
        title_el
    });
    let edit_btn = button(t, "edit-card", "Edit card")
        .key(format!("edit-card-{id}"))
        .size(34.0, 34.0)
        .px(0.0)
        .on_press(move |s: &mut App, tx: &mut Tx| s.open_edit_card(id, tx));
    let edit_btn = edit_btn.child(icon(&icons::EDIT, 16.0).color(t.muted));
    top = top.child(edit_btn);

    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .padding(16.0)
        .child(top);

    if !card.description.trim().is_empty() {
        body = body.child(
            text(card.description.clone())
                .font(font(14.0, 400.0))
                .color(t.muted)
                .wrap()
                .w_full(),
        );
    }

    if card.due.is_some() || !card.tags.is_empty() {
        let mut meta = row().w_full().gap(8.0).flex_wrap().items_center();
        if let Some(due) = card.due {
            meta = meta.child(due_badge(t, due));
        }
        for tag in &card.tags {
            meta = meta.child(tag_chip(t, tag));
        }
        body = body.child(meta);
    }

    let mut inner = row().w_full().min_w(0.0);
    if let Some(c) = card.color {
        inner = inner.child(
            el().w(5.0)
                .h_full()
                .fill(rgb(c))
                .shrink_by(0.0)
                .a11y_hidden(),
        );
    }
    inner = inner.child(body);

    col()
        .key(format!("card-{id}"))
        .role("group")
        .label(card.title.clone())
        .w_full()
        .fill(t.card())
        .radius(12.0)
        .border(
            1.0,
            if app.drag_over_card == Some(id) {
                t.line.mix(t.accent, 0.4)
            } else {
                t.line
            },
        )
        .shadow(
            5.0,
            14.0,
            if t.dark {
                Color::srgba(0x0000_0026)
            } else {
                Color::srgba(0x0000_0014)
            },
        )
        .clip_soft(12.0)
        .opacity(fade)
        .on_double_press(move |s: &mut App, tx: &mut Tx| s.open_edit_card(id, tx))
        .on_secondary_press(move |s: &mut App, at: PointerPress, tx: &mut Tx| {
            s.show_card_menu(id, at, tx)
        })
        .drag_payload(CardDrag(id))
        .drag_threshold(6.0)
        .drag_preview_opacity(0.85)
        .drag_ghost_offset(0.0, 0.0)
        .on_payload_drag_start(|s: &mut App, _p: &DragPayload, tx: &mut Tx| {
            s.drag_over_card = None;
            s.drag_over_column = None;
            tx.instant();
        })
        .on_payload_drag_end(|s: &mut App, _o, tx: &mut Tx| {
            s.drag_over_card = None;
            s.drag_over_column = None;
            tx.instant();
        })
        .child(inner)
}

fn card_checkbox(t: &Theme, id: u64, checked: bool) -> El {
    let (fill, border, mark) = if checked {
        (t.accent, t.accent, t.on_accent)
    } else {
        (Color::TRANSPARENT, t.faint, t.on_accent)
    };
    el().key(format!("card-check-{id}"))
        .role("checkbox")
        .label("Mark done")
        .help("Mark done (moves to archive)")
        .checked(checked)
        .focusable(true)
        .size(34.0, 34.0)
        .center()
        .radius(8.0)
        .hover(t.hover)
        .press(t.press)
        .on_press(move |s: &mut App, tx: &mut Tx| s.toggle_card(id, tx))
        .child(
            el().size(22.0, 22.0)
                .center()
                .radius(6.0)
                .fill(fill)
                .border(1.5, border)
                .child(icon(&icons::CHECK, 14.0).color(mark).opacity(if checked {
                    1.0
                } else {
                    0.0
                })),
        )
}

fn due_badge(t: &Theme, due: jiff::civil::Date) -> El {
    let (text_value, _) = crate::app::due_label(due, today());
    let days = (due - today()).get_days();
    let (ink, bg_alpha) = match days {
        d if d < 0 => (t.danger, 0.15),
        0 | 1 => (Color::srgb(0xF2_8C_28), 0.16),
        _ => (t.muted, 0.0),
    };
    let mut b = row()
        .key("due-badge")
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .child(icon(&icons::CALENDAR, 14.0).color(ink))
        .child(text(text_value).font(font(12.5, 500.0)).color(ink));
    if bg_alpha > 0.0 {
        b = b.fill(ink.alpha(bg_alpha));
    } else {
        b = b.fill(t.field);
    }
    b
}

fn tag_chip(t: &Theme, tag: &str) -> El {
    let (fill, border, ink) = tag_colors(tag, t);
    el().h(26.0)
        .px(10.0)
        .center()
        .radius(13.0)
        .fill(fill)
        .border(1.0, border)
        .child(text(tag.to_string()).font(font(12.0, 500.0)).color(ink))
}

// ---------- Archive ----------

fn archive_splitter(app: &App, t: &Theme) -> El {
    let _ = app;
    el().key("archive-splitter")
        .role("separator")
        .label("Resize archive")
        .w(6.0)
        .h_full()
        .fill(Color::TRANSPARENT)
        .hover(t.hover)
        .cursor(Cursor::ResizeColumn)
        .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| match d.phase {
            Phase::Down => d.set_data_rect([s.archive_width, 0.0, 0.0, 0.0]),
            Phase::Move => {
                let start = d.data_rect()[0];
                s.archive_width = (start - d.dx).clamp(ARCHIVE_MIN, ARCHIVE_MAX);
                tx.instant();
            }
            Phase::Up if d.cancelled() => {
                s.archive_width = d.data_rect()[0].clamp(ARCHIVE_MIN, ARCHIVE_MAX);
                tx.instant();
            }
            Phase::Up => {}
        })
}

fn archive_panel(app: &App, t: &Theme, kit: &Kit) -> El {
    let width = app.archive_width.max(ARCHIVE_MIN);
    let mut header = row()
        .w_full()
        .h(48.0)
        .px(20.0)
        .items_center()
        .gap(8.0)
        .child(
            text("Archive")
                .font(font(16.0, 600.0))
                .color(t.text)
                .grow(1.0),
        );
    if !app.board.archive.is_empty() {
        header = header.child(
            icon_text_button(t, "clear-archive", "Clear all", &icons::TRASH, t.danger)
                .h(34.0)
                .px(10.0)
                .on_press(|s: &mut App| s.clear_archive()),
        );
    }

    let mut list = col()
        .key("archive-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(16.0)
        .gap(12.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if app.board.archive.is_empty() {
        list = list.child(
            text("Checked-off cards end up here.")
                .font(font(13.0, 400.0))
                .color(t.muted)
                .wrap()
                .mt(8.0),
        );
    } else {
        let tz = jiff::tz::TimeZone::system();
        let entries: Vec<El> = app
            .board
            .archive
            .iter()
            .enumerate()
            .map(|(i, a)| archive_entry(t, i, a, &tz))
            .collect();
        list = list.children(entries);
    }
    let list = list.scroll_bar(kit);

    row()
        .key("archive-panel")
        .w(width)
        .shrink_by(0.0)
        .h_full()
        .fill(t.sidebar)
        .child(
            col()
                .w_full()
                .h_full()
                .child(header)
                .child(divider(t, 1.0))
                .child(list),
        )
}

fn archive_entry(
    t: &Theme,
    index: usize,
    a: &crate::model::Archived,
    tz: &jiff::tz::TimeZone,
) -> El {
    let when = a
        .archived_at
        .to_zoned(tz.clone())
        .strftime("%Y-%m-%d %H:%M")
        .to_string();
    col()
        .key(format!("archive-{}", a.card.id))
        .w_full()
        .fill(t.card())
        .radius(10.0)
        .border(1.0, t.line)
        .padding(14.0)
        .gap(8.0)
        .child(
            text(a.card.title.clone())
                .font(font(14.0, 600.0))
                .color(t.text)
                .wrap()
                .w_full(),
        )
        .child(
            text(format!("from {} · {when}", a.column))
                .font(font(12.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    icon_text_button(
                        t,
                        &format!("restore-archive-{}", a.card.id),
                        "Restore",
                        &icons::RESTORE,
                        t.text,
                    )
                    .h(34.0)
                    .px(10.0)
                    .on_press(move |s: &mut App| s.restore_archived(index)),
                )
                .child(
                    icon_text_button(
                        t,
                        &format!("delete-archive-{}", a.card.id),
                        "Delete",
                        &icons::TRASH,
                        t.danger,
                    )
                    .h(34.0)
                    .px(10.0)
                    .on_press(move |s: &mut App| s.delete_archived(index)),
                ),
        )
}

// ---------- Editor dialog ----------

fn text_field_box(t: &Theme, input: El) -> El {
    row()
        .w_full()
        .h(44.0)
        .px(12.0)
        .items_center()
        .radius(10.0)
        .fill(t.field)
        .child(input.grow(1.0).min_w(0.0).h_full().no_focus_ring())
}

fn editor_dialog(app: &App, t: &Theme, kit: &Kit, layer: &mut Vec<El>) {
    let Some(ed) = &app.editor else { return };
    let is_new = ed.is_new(&app.board);
    let title_text = if is_new { "New card" } else { "Edit card" };
    let mut ed_layer = Vec::new();

    let title_input = text_input(&ed.title, font(14.0, 400.0))
        .key("editor-title")
        .label("Title")
        .placeholder("What needs to be done?", t.faint)
        .single_line()
        .color(t.text)
        .caret(t.accent, t.accent.alpha(0.25))
        .align_y(Align::Center)
        .on_edit(|s: &mut App| &mut s.editor.as_mut().expect("editor").title)
        .on_input_key(|s: &mut App, ev, tx| s.editor_input_key(ev, tx));

    let description_input = text_input(&ed.description, font(14.0, 400.0))
        .key("editor-description")
        .label("Description")
        .placeholder("Add details...", t.faint)
        .wrap_anywhere()
        .return_inserts_newline(true)
        .color(t.text)
        .caret(t.accent, t.accent.alpha(0.25))
        .on_edit(|s: &mut App| &mut s.editor.as_mut().expect("editor").description)
        .on_input_key(|s: &mut App, ev, tx| s.editor_input_key(ev, tx));

    let tags_input = text_input(&ed.tags, font(14.0, 400.0))
        .key("editor-tags")
        .label("Tags")
        .placeholder("comma, separated", t.faint)
        .single_line()
        .color(t.text)
        .caret(t.accent, t.accent.alpha(0.25))
        .align_y(Align::Center)
        .on_edit(|s: &mut App| &mut s.editor.as_mut().expect("editor").tags)
        .on_input_key(|s: &mut App, ev, tx| s.editor_input_key(ev, tx));

    let due_field = DateField::new(&ed.due)
        .key("editor-due")
        .label("Due date")
        .width(Some(190.0))
        .height(42.0)
        .text_style(font(14.0, 400.0))
        .disabled(!ed.has_due)
        .on_edit(|s: &mut App| &mut s.editor.as_mut().expect("editor").due)
        .build(kit, &mut ed_layer);

    let mut due_row = row().w_full().gap(12.0).items_center();
    due_row = due_row.child(switch(
        t,
        "editor-due-toggle",
        "Has due date",
        ed.has_due,
        |s: &mut App| {
            if let Some(e) = &mut s.editor {
                e.has_due = !e.has_due;
            }
        },
    ));
    due_row = due_row.child(
        text("Include due date")
            .font(font(13.0, 400.0))
            .color(if ed.has_due { t.text } else { t.muted }),
    );
    due_row = due_row.child(due_field);

    let mut color_row = row().w_full().gap(10.0).flex_wrap().items_center();
    let selected = ed.card.color;
    color_row = color_row.child(color_none_chip(t, selected.is_none()));
    for (name, c) in PALETTE {
        color_row = color_row.child(color_swatch(t, name, c, selected == Some(c)));
    }

    let can_save = !ed.title.text.trim().is_empty();
    let mut actions = row().w_full().gap(10.0).items_center();
    if !is_new {
        actions = actions.child(
            icon_text_button(t, "editor-delete", "Delete", &icons::TRASH, t.danger)
                .h(38.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.delete_editor_card(tx)),
        );
    }
    actions = actions
        .child(el().grow(1.0))
        .child(
            text("Ctrl+Enter to save")
                .font(font(12.0, 400.0))
                .color(t.muted),
        )
        .child(
            primary_button(t, "editor-save", "Save", None)
                .opacity(if can_save { 1.0 } else { 0.45 })
                .on_press(|s: &mut App, tx: &mut Tx| s.save_editor(tx)),
        );

    let body = col()
        .w_full()
        .padding(24.0)
        .gap(16.0)
        .child(
            col()
                .gap(8.0)
                .child(label(t, "Title"))
                .child(text_field_box(t, title_input)),
        )
        .child(
            col().gap(8.0).child(label(t, "Description")).child(
                row()
                    .w_full()
                    .h(138.0)
                    .px(12.0)
                    .py(10.0)
                    .items_start()
                    .radius(10.0)
                    .fill(t.field)
                    .child(
                        description_input
                            .grow(1.0)
                            .min_w(0.0)
                            .h_full()
                            .no_focus_ring(),
                    ),
            ),
        )
        .child(col().gap(8.0).child(label(t, "Due date")).child(due_row))
        .child(col().gap(8.0).child(label(t, "Color")).child(color_row))
        .child(
            col()
                .gap(8.0)
                .child(label(t, "Tags"))
                .child(text_field_box(t, tags_input)),
        )
        .child(divider(t, 1.0))
        .child(actions);

    Dialog::new("card-editor", title_text)
        .open(true)
        .width(580.0)
        .fit()
        .body_padded(false)
        .on_close_tx(|s: &mut App, tx: &mut Tx| s.close_editor(tx))
        .child(body)
        .build(kit, layer);
    layer.extend(ed_layer);
}

fn color_none_chip(t: &Theme, selected: bool) -> El {
    let mut b = el()
        .key("color-none")
        .role("radio")
        .label("No color")
        .checked(selected)
        .focusable(true)
        .h(36.0)
        .px(14.0)
        .center()
        .radius(9.0)
        .border(
            if selected { 1.5 } else { 1.0 },
            if selected { t.accent } else { t.line },
        )
        .hover(t.hover)
        .child(
            text("None")
                .font(font(13.0, 500.0))
                .color(if selected { t.text } else { t.muted }),
        )
        .on_press(|s: &mut App| {
            if let Some(e) = &mut s.editor {
                e.card.color = None;
            }
        });
    if selected {
        b = b.fill(t.on_fill());
    }
    b
}

fn color_swatch(t: &Theme, name: &str, color: [u8; 3], selected: bool) -> El {
    let mut b = el()
        .key(format!("color-{}", name.to_lowercase()))
        .role("radio")
        .label(name.to_string())
        .help(name.to_string())
        .checked(selected)
        .focusable(true)
        .size(36.0, 36.0)
        .center()
        .radius(18.0)
        .border(
            if selected { 2.0 } else { 1.0 },
            if selected { t.accent } else { t.line },
        )
        .hover(t.hover)
        .press_scale(0.92)
        .child(el().size(24.0, 24.0).radius(12.0).fill(rgb(color)))
        .on_press(move |s: &mut App| {
            if let Some(e) = &mut s.editor {
                e.card.color = Some(color);
            }
        });
    if selected {
        b = b.fill(t.on_fill());
    }
    b
}

fn switch(t: &Theme, key: &str, label_text: &str, on: bool, toggle: fn(&mut App)) -> El {
    let track = if on { t.accent } else { t.edge };
    let knob = if on { Color::WHITE } else { t.muted };
    row()
        .key(key.to_string())
        .role("switch")
        .label(label_text.to_string())
        .checked(on)
        .focusable(true)
        .w(46.0)
        .h(28.0)
        .radius(14.0)
        .fill(track)
        .pl(if on { 21.0 } else { 3.0 })
        .pr(if on { 3.0 } else { 21.0 })
        .items_center()
        .on_press(move |s: &mut App| toggle(s))
        .child(el().size(22.0, 22.0).radius(11.0).fill(knob))
}

// ---------- Settings dialog ----------

fn settings_dialog(app: &App, t: &Theme, kit: &Kit, layer: &mut Vec<El>) {
    if !app.settings_open {
        return;
    }
    let mut theme_row = row().gap(4.0).padding(4.0).radius(10.0).fill(t.field);
    for mode in ThemeMode::ALL {
        let selected = app.settings.theme == mode;
        let mut b = el()
            .key(format!("theme-{}", mode.label().to_lowercase()))
            .role("radio")
            .label(format!("{} theme", mode.label()))
            .checked(selected)
            .focusable(true)
            .h(34.0)
            .px(16.0)
            .center()
            .radius(8.0)
            .hover(t.hover)
            .child(
                text(mode.label())
                    .font(font(13.0, if selected { 600.0 } else { 500.0 }))
                    .color(if selected { t.on_accent } else { t.text }),
            )
            .on_press(move |s: &mut App, tx: &mut Tx| s.set_theme(mode, tx));
        if selected {
            b = b.fill(t.accent);
        }
        theme_row = theme_row.child(b);
    }

    let root_input = text_input(&app.root_input, font(14.0, 400.0))
        .key("settings-root")
        .label("Workspace root")
        .single_line()
        .color(t.text)
        .caret(t.accent, t.accent.alpha(0.25))
        .align_y(Align::Center)
        .no_focus_ring()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .on_edit(|s: &mut App| &mut s.root_input)
        .on_submit(|s: &mut App, tx: &mut Tx| s.apply_workspace_root(tx));

    let root_box = row()
        .w_full()
        .h(44.0)
        .grow(1.0)
        .min_w(0.0)
        .px(12.0)
        .items_center()
        .radius(10.0)
        .fill(t.field)
        .child(root_input);

    let browse_btn = button(t, "settings-browse", "Browse")
        .h(44.0)
        .px(14.0)
        .gap(7.0)
        .child(icon(&icons::FOLDER, 16.0).color(t.muted))
        .child(text("Browse").font(font(13.0, 500.0)).color(t.text))
        .on_press(|s: &mut App, tx: &mut Tx| s.browse_workspace_root(tx));

    let apply_root = primary_button(t, "settings-apply-root", "Apply", None)
        .h(44.0)
        .on_press(|s: &mut App, tx: &mut Tx| s.apply_workspace_root(tx));

    let mut workspace = col()
        .gap(10.0)
        .child(label(t, "Workspace"))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(root_box)
                .child(browse_btn)
                .child(apply_root),
        )
        .child(hint(
            t,
            "Projects are non-hidden folders in this workspace. Changes apply when you press Apply.",
        ));
    if let Some(error) = &app.settings_error {
        workspace = workspace.child(
            text(error.clone())
                .key("settings-error")
                .font(font(13.0, 500.0))
                .color(t.danger)
                .wrap_anywhere(),
        );
    }

    let has_active = app.store.is_some();
    let delay_input = text_input(&app.delay_input, font(14.0, 400.0))
        .key("settings-delay")
        .label("Archive check delay in seconds")
        .single_line()
        .color(t.text)
        .caret(t.accent, t.accent.alpha(0.25))
        .align_y(Align::Center)
        .no_focus_ring()
        .grow(1.0)
        .h_full()
        .on_edit(|s: &mut App| {
            s.apply_delay_text();
            &mut s.delay_input
        });

    let days_input = text_input(&app.days_input, font(14.0, 400.0))
        .key("settings-days")
        .label("Archive retention in days")
        .single_line()
        .color(t.text)
        .caret(t.accent, t.accent.alpha(0.25))
        .align_y(Align::Center)
        .no_focus_ring()
        .grow(1.0)
        .h_full()
        .on_edit(|s: &mut App| &mut s.days_input)
        .on_submit(|s: &mut App, tx: &mut Tx| s.apply_days(tx));

    let draft = app.days_draft();
    let can_apply = draft.is_some() && draft != Some(app.board.archive_days);

    let archive_section = if has_active {
        col()
            .gap(12.0)
            .child(label(t, "Archive"))
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .items_center()
                    .child(
                        text("Move checked-off cards to archive after")
                            .font(font(13.0, 400.0))
                            .color(t.muted)
                            .grow(1.0)
                            .wrap(),
                    )
                    .child(
                        row()
                            .w(110.0)
                            .h(42.0)
                            .px(12.0)
                            .gap(6.0)
                            .items_center()
                            .radius(10.0)
                            .fill(t.field)
                            .child(delay_input)
                            .child(text("s").font(font(13.0, 400.0)).color(t.muted)),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .items_center()
                    .child(
                        text("Keep archived cards for")
                            .font(font(13.0, 400.0))
                            .color(t.muted)
                            .grow(1.0),
                    )
                    .child(
                        row()
                            .w(110.0)
                            .h(42.0)
                            .px(12.0)
                            .gap(6.0)
                            .items_center()
                            .radius(10.0)
                            .fill(t.field)
                            .child(days_input)
                            .child(text("days").font(font(13.0, 400.0)).color(t.muted)),
                    )
                    .child(
                        button(t, "settings-apply-days", "Apply")
                            .h(42.0)
                            .px(14.0)
                            .opacity(if can_apply { 1.0 } else { 0.45 })
                            .child(text("Apply").font(font(13.0, 600.0)).color(t.text))
                            .on_press(|s: &mut App, tx: &mut Tx| s.apply_days(tx)),
                    ),
            )
            .child(hint(t, "0 days = keep forever"))
    } else {
        col()
            .gap(8.0)
            .child(label(t, "Archive"))
            .child(hint(t, "No active project."))
    };

    let data_section = if let Some(path) = app.active_board_path() {
        col().gap(10.0).child(label(t, "Data file")).child(
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .child(
                    text(path.display().to_string())
                        .key("data-file-path")
                        .font(font(12.5, 400.0))
                        .color(t.muted)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap_anywhere(),
                )
                .child(
                    icon_button(t, "copy-path", "Copy data file path", &icons::COPY)
                        .on_press(|s: &mut App, tx: &mut Tx| s.copy_data_path(tx)),
                ),
        )
    } else {
        col()
            .gap(8.0)
            .child(label(t, "Data file"))
            .child(hint(t, "No active project."))
    };

    let body = col()
        .w_full()
        .padding(24.0)
        .gap(18.0)
        .child(
            col()
                .gap(10.0)
                .child(label(t, "Appearance"))
                .child(theme_row),
        )
        .child(divider(t, 1.0))
        .child(workspace)
        .child(divider(t, 1.0))
        .child(archive_section)
        .child(divider(t, 1.0))
        .child(data_section)
        .child(divider(t, 1.0))
        .child(
            col().gap(6.0).child(label(t, "About")).child(
                text(format!("Kanban v{}", env!("CARGO_PKG_VERSION")))
                    .font(font(13.0, 500.0))
                    .color(t.text),
            ),
        )
        .child(
            row().w_full().justify_end().child(
                primary_button(t, "settings-done", "Done", None)
                    .on_press(|s: &mut App, tx: &mut Tx| s.close_settings(tx)),
            ),
        );

    Dialog::new("settings", "Settings")
        .open(true)
        .width(580.0)
        .fit()
        .body_padded(false)
        .on_close_tx(|s: &mut App, tx: &mut Tx| s.close_settings(tx))
        .child(body)
        .build(kit, layer);
}

fn close_confirm_dialog(app: &App, t: &Theme, kit: &Kit, layer: &mut Vec<El>) {
    if !app.close_prompt {
        return;
    }
    let detail = app
        .save_error
        .clone()
        .unwrap_or_else(|| "The last board change could not be saved.".into());
    let body = col()
        .w_full()
        .padding(24.0)
        .gap(12.0)
        .child(
            text("Your last board change could not be saved. Closing now will lose it.")
                .font(font(14.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
        .child(
            text(detail)
                .key("close-save-error")
                .font(font(13.0, 500.0))
                .color(t.danger)
                .wrap_anywhere(),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .justify_end()
                .pt(8.0)
                .child(
                    button(t, "close-cancel", "Cancel")
                        .h(38.0)
                        .child(text("Cancel").font(font(13.0, 500.0)).color(t.text))
                        .on_press(|s: &mut App, tx: &mut Tx| s.cancel_close_prompt(tx)),
                )
                .child(
                    button(t, "close-discard", "Discard")
                        .h(38.0)
                        .child(text("Discard").font(font(13.0, 500.0)).color(t.danger))
                        .on_press(|s: &mut App, tx: &mut Tx| s.discard_and_close(tx)),
                )
                .child(
                    primary_button(t, "close-retry", "Retry", None)
                        .on_press(|s: &mut App, tx: &mut Tx| s.retry_save_and_close(tx)),
                ),
        );

    Dialog::alert("close-confirm", "Unsaved changes?")
        .open(true)
        .width(500.0)
        .fit()
        .body_padded(false)
        .on_close_tx(|s: &mut App, tx: &mut Tx| s.cancel_close_prompt(tx))
        .child(body)
        .build(kit, layer);
}

fn confirm_dialog(app: &App, t: &Theme, kit: &Kit, layer: &mut Vec<El>) {
    let Some(days) = app.confirm_days else { return };
    let n = app.board.expired_count(days);
    let body = col()
        .w_full()
        .padding(24.0)
        .gap(12.0)
        .child(
            text(format!(
                "Archived cards older than {days} days will be deleted permanently."
            ))
            .font(font(14.0, 400.0))
            .color(t.muted)
            .wrap(),
        )
        .child(
            text(format!("{n} card(s) will be deleted now."))
                .font(font(14.0, 600.0))
                .color(t.text),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .justify_end()
                .pt(8.0)
                .child(
                    button(t, "confirm-cancel", "Cancel")
                        .h(38.0)
                        .child(text("Cancel").font(font(13.0, 500.0)).color(t.text))
                        .on_press(|s: &mut App, tx: &mut Tx| s.cancel_confirm_days(tx)),
                )
                .child(
                    primary_button(t, "confirm-delete", "Delete and apply", None)
                        .fill(t.danger)
                        .hover(t.danger.mix(t.bg, 0.14))
                        .press(t.danger.mix(t.bg, 0.24))
                        .on_press(|s: &mut App, tx: &mut Tx| s.confirm_archive_days(tx)),
                ),
        );

    Dialog::alert("confirm-days", "Shorten archive time?")
        .open(true)
        .width(460.0)
        .fit()
        .body_padded(false)
        .on_close_tx(|s: &mut App, tx: &mut Tx| s.cancel_confirm_days(tx))
        .child(body)
        .build(kit, layer);
}
