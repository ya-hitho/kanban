# Kanban App in Rust

A small, native kanban board for Linux desktops, written in Rust with [Rune](https://github.com/anomalyco/rune).
It doesn't need a server, an account or a database: every project has one readable JSON board.

I was tired of seeing all these kanban apps that either don't satisfy my needs out of a kanban organizer or they run some bloated web based app like Electron. So I decided I needed one made my way.

## Features

- **Workspace and projects**: the sidebar lists projects from the workspace folder, by default `~/Projects`. Every non-hidden subdirectory is a project with its own board, archive, check-off delay and retention. The workspace root is configurable in Settings.
- **Columns (categories)**: add, rename (double-click the title), reorder and delete them.
  Give a column a **border color** from its `⋯` menu.
- **Cards** have a title, a description, an optional **due date**, a **color label** and any number of **tags**.
- **Check off cards**: tick a card's checkbox and it fades out over 2.5 seconds, then moves to its project's **Archive**.
  Untick it during those seconds to keep it. From the archive you can restore cards or delete them for good.
- **Sort each column** by manual order, title, or due date. Sorting only changes the view, so your manual order is kept.
- **Drag and drop** cards between columns. In a manually sorted column you can drop a card onto another card to put it just above that card.
- **Due date hints**: overdue dates show in red, and dates due today or tomorrow show in orange.
- **Filter** cards by any text in their title, description or tags.
- **Settings dialog**: pick the app-wide System, Light, or Dark theme, change the workspace folder, change the active project's check-off delay and archive retention, and see or copy the active board path.

Useful shortcuts: right-click a card for Edit/Mark done/Delete, double-click a card to edit it,
press `Enter` to save a column name, press `Ctrl+Enter` to save in the card editor, and press `Esc` to close it.
Add a card from the **+ Add card** button at the bottom of a column, and open the archive from the top bar.

## Workspace and boards

The sidebar is a live mirror of the workspace folder:

- The project name is the folder name.
- Hidden folders and plain files are ignored. Git is not required.
- The list rescans on window focus, every couple of seconds, and with the Refresh button.
- New project folders appear automatically. A project with no board yet opens with a fresh default board; its file is written only on the first change.

Each project board lives at:

```
<project>/.kanban/board.json
```

The board is pretty-printed JSON with stable field order: `schema_version`, `next_id`, `columns`, `archive`, `archive_days` and `check_delay`.
Cards use `id`, `title`, `description`, `due`, `color` and `tags`. Dates are ISO strings, and colors are `[r, g, b]` arrays.
The file is written atomically and is easy to back up, version, or edit by hand.

If a board file cannot be parsed, the original is preserved as `board.json.bak`, a warning appears above the board, and a fresh default board is shown.
If a save fails, the app keeps the change in memory, shows the error, and offers Cancel, Discard and Retry if you try to close the window.

## Agent planning

The OpenCode plugin in `~/.config/opencode/plugins/kanban.ts` exposes the board as typed tools (`kanban_read`, `kanban_card_*`, `kanban_column_*`) so plans, workflows, milestones and progress live in the project board instead of Markdown plan files. Its conventions are in the `kanban-planning` skill.

The plugin calls the installed `kanban` binary's headless agent subcommands:

```
kanban agent <operation> [--path <session-directory>]
```

Operations read and patch the same `<project>/.kanban/board.json` with the same lock and atomic writes as the app, and print JSON. Reading a missing board does not create a file; the first mutation creates the default board. A session inside a linked git worktree resolves to the main project board, and cards added there get a `worktree:<branch>` tag.

## App settings

App-wide settings live at:

```
~/.config/kanban/settings.json    ($XDG_CONFIG_HOME/kanban/settings.json)
```

They store the schema version, absolute workspace root, theme, last active project and the legacy migration flag.

On the first launch after upgrading from the single-board version, the old `~/.local/share/kanban/board.json` is copied to `~/Projects/idgn/.kanban/board.json` when that target does not already exist. Its theme seeds the app-wide theme, `idgn` opens as the active project, and the original is kept as `~/.local/share/kanban/board.json.pre-workspace.bak`. An existing project board is never overwritten.

## Installing

Each distro has its own package format, so you build the package on your own machine.
All builds need a Rust toolchain (1.85 or newer, for edition 2024), `clang` and `lld` for the linker configured in `.cargo/config.toml`, and the Rune build dependencies. Cargo fetches Rune from its pinned git revision. Use [rustup](https://rustup.rs) or your distro's `rust`/`cargo` package.

Run the tests with `cargo test`. A debug build can also write a headless screenshot: `cargo run -- --snap kanban.png`.
`local-ci ship` runs the format, lint, test and release build checks, then installs the app to `~/.local` through `make install PREFIX="$HOME/.local"`.

### Arch Linux, Manjaro, EndeavourOS, CachyOS

```sh
sudo pacman -S --needed base-devel rust clang lld libxkbcommon wayland vulkan-icd-loader vulkan-radeon xdg-desktop-portal xdg-desktop-portal-hyprland
git clone https://github.com/ReedGraf/kanban-app-rust.git kanban && cd kanban
make arch                      # runs makepkg in packaging/arch
sudo pacman -U packaging/arch/kanban-*.pkg.tar.zst
```

Replace `vulkan-radeon` with `vulkan-intel` or `vulkan-nouveau` for your GPU. Replace `xdg-desktop-portal-hyprland` with `xdg-desktop-portal-gtk` on other desktops.

### Debian, Ubuntu, Linux Mint, Pop!_OS

```sh
sudo apt install build-essential curl pkg-config clang lld libxkbcommon-dev libwayland-dev libvulkan-dev libx11-dev
curl https://sh.rustup.rs -sSf | sh     # Debian/Ubuntu's own cargo is often too old
cd kanban
make deb                       # installs cargo-deb if needed
sudo apt install ./target/debian/kanban_*.deb
```

### Fedora, RHEL, Rocky, AlmaLinux, openSUSE

```sh
# Fedora/RHEL:
sudo dnf install gcc rust cargo clang lld libxkbcommon-devel wayland-devel vulkan-loader-devel libX11-devel
# openSUSE:
sudo zypper install gcc rust cargo clang lld libxkbcommon-devel wayland-devel vulkan-devel libX11-devel

cd kanban
make rpm                       # installs cargo-generate-rpm if needed
sudo dnf install ./target/generate-rpm/kanban-*.rpm      # or: sudo zypper install ./target/generate-rpm/kanban-*.rpm
```

### Any other distro (Void, Gentoo, NixOS shell, Alpine…)

```sh
cd kanban
make install                   # installs into /usr/local (use sudo if needed)
# or install somewhere else:
make install PREFIX=$HOME/.local
```

To remove it, run `make uninstall` with the same `PREFIX`. You can also just run `cargo run --release` without installing.

**Running without installing:** Wayland only shows an app's icon if a matching launcher (`.desktop` file) is installed.
So when you run the binary straight from a build folder, it writes a launcher and icon for your user to
`~/.local/share/applications/io.github.reedgraf.kanban.desktop` and `~/.local/share/icons/hicolor/scalable/apps/`.
It skips this when the app is installed from a package, and it never overwrites a launcher it didn't create.
Delete those two files to remove it.

### Runtime requirements

The app renders with Vulkan through Rune and works on Wayland and X11. It needs `libxkbcommon`, `libwayland-client` and/or `libX11`, `libvulkan` with a Vulkan driver (Mesa or a vendor driver), and `xdg-desktop-portal` for file dialogs. A normal desktop install already has most of these.
The `.deb` and `.rpm` packages list their dependencies automatically.

## Project layout

```
src/main.rs            entry point for the kanban binary
src/lib.rs             Rune app setup, window spec, title bar, close handling and hooks
src/ui.rs              the Rune view: sidebar, top bar, columns, cards, archive and dialogs
src/app.rs             workspace state, board state, editing sessions and actions
src/settings.rs        app-wide settings file and path normalization
src/workspace.rs       project discovery in the workspace folder
src/theme.rs           colours, type, motion pace and SVG icons
src/ui_tests.rs        Rune headless UI, workspace and migration tests
src/model.rs           data model and board operations
src/store.rs           locked, atomic board file storage and change stamps
src/agent.rs           headless `kanban agent` operations for the OpenCode plugin
assets/                .desktop launcher and SVG icon
packaging/arch/        PKGBUILD for Arch-based distros
Cargo.toml             includes the cargo-deb and cargo-generate-rpm packaging metadata
Makefile               build, install, deb, rpm and arch targets
```

## License

MIT. See [LICENSE](LICENSE).

## AI Usage

Real Good AI REAL Rating

[![alt text](4rr.png)](https://www.realgoodai.org/real-rating)
