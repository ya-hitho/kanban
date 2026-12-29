//! kanban: a small, native kanban board.

#![forbid(unsafe_code)]

pub mod agent;
mod app;
mod desktop;
pub mod model;
pub mod settings;
pub mod store;
mod theme;
mod ui;
#[cfg(test)]
mod ui_tests;
pub mod workspace;

use app::App;
use rune::{AppSpec, CloseResponse, QuitResponse, Titlebar, Tx};

pub fn spec() -> AppSpec<App> {
    AppSpec {
        min_size: Some((860.0, 560.0)),
        families: ("Inter", "ui-monospace"),
        poll: Some(App::poll),
        on_key: Some(App::key),
        ..AppSpec::without_init("Kanban", (1280.0, 800.0), ui::view)
    }
}

pub fn build_with(init: impl FnOnce() -> App + 'static) -> rune::App<App> {
    rune::App::new_with(spec(), init)
        .titlebar(Titlebar::new(ui::BAR_H))
        // Wheel notches ease briefly on a critically damped spring, so they move smoothly and
        // stop firmly without sliding on. Trackpad scrolling stops when the fingers lift.
        .wheel_glide(true)
        .wheel_curve(rune::WheelCurve::Spring(rune::Spring::new(0.12, 0.0)))
        .trackpad_momentum(false)
        .on_popup_menu(|s: &mut App, request, _| s.menu = Some(request))
        .on_close_request(|s, _tx| {
            if s.dirty {
                s.request_close_prompt(false);
                CloseResponse::Defer
            } else {
                CloseResponse::Close
            }
        })
        .on_quit_request(|s, _tx| {
            if s.dirty {
                s.request_close_prompt(true);
                QuitResponse::Defer
            } else {
                QuitResponse::Quit
            }
        })
        .on_close(leave)
        .on_quit(leave)
}

pub fn build(init: fn() -> App) -> rune::App<App> {
    build_with(init)
}

/// Keeps everything typed so far before the window goes.
fn leave(s: &mut App, _tx: &mut Tx) {
    s.on_exit();
}

pub fn start() {
    desktop::ensure_desktop_entry();
    rune::set_app_id(desktop::APP_ID);
    build_with(App::launch).run();
}

/// Entry point for the binary. Headless agent operations never start the GUI.
pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("agent") {
        std::process::exit(agent::main(&args[1..]));
    }
    start();
}
