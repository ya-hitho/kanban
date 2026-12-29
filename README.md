# Kanban App in Rust

A small, native kanban board for Linux desktops, written in Rust with [Rune](https://github.com/anomalyco/rune).
It doesn't need a server, an account or a database: your board is one readable JSON file.

I was tired of seeing all these kanban apps that either don't satisfty my needs out of a kanban organizer or they run some bloated web based app like Electron. So I decided I needed one made my way.

## Features

- **Columns (categories)**: add, rename (double-click the title), reorder and delete them.
  Give a column a **border color** from its `⋯` menu.
- **Cards** have a title, a description, an optional **due date**, a **color label** and any number of **tags**.
- **Check off cards**: tick a card's checkbox and it fades out over 2.5 seconds, then moves to the **Archive**.
  Untick it during those seconds to keep it. From the archive you can restore cards or delete them for good.
- **Sort each column** by manual order, title, or due date. Sorting only changes the view, so your manual order is kept.
- **Drag and drop** cards between columns. In a manually sorted column you can drop a card onto another card to put it just above that card.
- **Due date hints**: overdue dates show in red, and dates due today or tomorrow show in orange.
- **Filter** cards by any text in their title, description or tags.
- **Settings dialog** (⚙): pick System, Light, or Dark. Change the check-off delay and archive retention, and see or copy the data file path. Your choices are saved.

Useful shortcuts: right-click a card for Edit/Mark done/Delete, double-click a card to edit it,
press `Enter` to save a column name, press `Ctrl+Enter` to save in the card editor, and press `Esc` to close it.
Add a card from the **+ Add card** button at the bottom of a column, and open the archive from the top bar.

## Where your data lives

Everything is stored in a single pretty-printed JSON file:

```
~/.local/share/kanban/board.json     ($XDG_DATA_HOME/kanban/board.json)
```

The file is written atomically (to a temp file, then renamed) every time something changes.
It is easy to back up, sync or put under version control, and you can edit it by hand.
If the file can't be parsed, a copy is saved as `board.json.bak` and a fresh board is started, so nothing is overwritten.

## MCP server

`kanban-mcp` is a stdio MCP server for AI assistants such as OpenCode. It reads and writes the same
board file as the app, so it works when the app is closed. When the app is open, it reloads the board
when the file changes.

It exposes tools to read and search the board, create, edit, move, archive, restore and delete cards,
manage columns, and clear the archive. Permanent deletes are separate tools.

Example OpenCode configuration (`opencode.jsonc`):

```jsonc
"mcp": {
  "servers": {
    "kanban": {
      "type": "local",
      "disabled": true,
      "command": ["/home/you/.local/bin/kanban-mcp"],
      "environment": {}
    }
  }
}
```

`make install PREFIX=$HOME/.local` installs both `kanban` and `kanban-mcp`.
`cargo run --release --bin kanban-mcp` runs the server from a checkout.

## Installing

Each distro has its own package format, so you build the package on your own machine.
All builds need a Rust toolchain (1.85 or newer, for edition 2024), `clang` and `lld` for the linker configured in `.cargo/config.toml`, and the Rune build dependencies. Cargo fetches Rune from its pinned git revision. Use [rustup](https://rustup.rs) or your distro's `rust`/`cargo` package.

Run the tests with `cargo test`. A debug build can also write a headless screenshot: `cargo run -- --snap kanban.png`.
`local-ci ship` runs the format, lint, test and release build checks, then installs the app and MCP server to `~/.local` through `make install PREFIX="$HOME/.local"`.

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
src/lib.rs             Rune app setup, window spec, title bar and close handling
src/ui.rs              the Rune view: top bar, columns, cards, archive and dialogs
src/app.rs             board state, editing sessions and actions
src/theme.rs           colours, type, motion pace and SVG icons
src/ui_tests.rs        Rune headless UI and interaction tests
src/bin/kanban-mcp.rs  stdio entry point for the MCP server
src/model.rs           data model and board operations
src/store.rs           locked, atomic board file storage and change stamps
src/mcp.rs             MCP protocol and tools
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