//! Writes a per-user launcher and icon when the binary runs from a checkout.

pub const APP_ID: &str = "io.github.reedgraf.kanban";
const ICON_SVG: &str = include_str!("../assets/io.github.reedgraf.kanban.svg");
const DESKTOP_ENTRY: &str = include_str!("../assets/io.github.reedgraf.kanban.desktop");
/// Marks launcher files the app wrote itself, so it never overwrites one a package or `make install` put there.
const GENERATED_MARK: &str = "X-Kanban-Generated=true";

/// Wayland has no way for an app to set its window icon: the compositor looks up the `.desktop`
/// file named after the window's app id and uses its icon. When the binary is run without being
/// installed, write a per-user launcher and icon to ~/.local/share so the icon shows up.
pub fn ensure_desktop_entry() {
    let Some(data_home) = dirs::data_dir() else {
        return;
    };
    let rel = format!("applications/{APP_ID}.desktop");
    let system_dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    if system_dirs
        .split(':')
        .filter(|d| !d.is_empty())
        .any(|d| std::path::Path::new(d).join(&rel).exists())
    {
        return; // installed from a package
    }
    let desktop_path = data_home.join(&rel);
    let existing = std::fs::read_to_string(&desktop_path).ok();
    if existing
        .as_ref()
        .is_some_and(|e| !e.contains(GENERATED_MARK))
    {
        return; // installed with `make install PREFIX=~/.local`, or edited by the user
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // Desktop-entry quoting: `"`, `` ` ``, `$` and `\` get a backslash (doubled, since the value is
    // itself unescaped once), and `%` becomes `%%`.
    let mut exec = String::from("\"");
    for c in exe.display().to_string().chars() {
        match c {
            '"' | '`' | '$' | '\\' => exec.extend(['\\', '\\', c]),
            '%' => exec.push_str("%%"),
            c => exec.push(c),
        }
    }
    exec.push('"');
    let icon_path = data_home.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
    // Use the icon's absolute path rather than its theme name: long-running shells (e.g. Plasma's
    // taskbar) cache the icon theme at startup and won't see an icon folder created after that.
    let entry = DESKTOP_ENTRY
        .replace("Exec=kanban", &format!("Exec={exec}"))
        .replace(
            &format!("Icon={APP_ID}"),
            &format!("Icon={}", icon_path.display()),
        )
        + GENERATED_MARK
        + "\n";
    let write = |path: &std::path::Path, contents: &str| -> std::io::Result<()> {
        if std::fs::read_to_string(path).ok().as_deref() != Some(contents) {
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, contents)?;
        }
        Ok(())
    };
    if let Err(e) = write(&icon_path, ICON_SVG).and_then(|_| write(&desktop_path, &entry)) {
        eprintln!("kanban: could not install desktop entry: {e}");
    }
}
