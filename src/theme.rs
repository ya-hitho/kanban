//! Colours, type, and icons shared with tablenote's visual language.

use rune::{Color, TextStyle};

/// How many times faster than Rune's defaults everything in the window moves and fades.
pub const PACE: f32 = 2.5;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color,
    pub sidebar: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    pub line: Color,
    pub edge: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub hover: Color,
    pub press: Color,
    pub field: Color,
    pub panel: Color,
    pub danger: Color,
}

pub fn theme(dark: bool) -> Theme {
    let c = Color::srgb;
    if dark {
        Theme {
            dark,
            bg: c(0x1C1C1E),
            sidebar: c(0x262628),
            text: c(0xF2F2F5),
            muted: c(0xA1A1A8),
            faint: c(0x75757C),
            line: c(0x2D2D30),
            edge: c(0x37373A),
            accent: c(0x34C15A),
            on_accent: c(0x06270F),
            hover: Color::srgba(0xFFFFFF12),
            press: Color::srgba(0xFFFFFF1F),
            field: Color::srgba(0xFFFFFF14),
            panel: c(0x2C2C2F),
            danger: c(0xFF6961),
        }
    } else {
        Theme {
            dark,
            bg: c(0xFFFFFF),
            sidebar: c(0xF5F5F7),
            text: c(0x1D1D1F),
            muted: c(0x6E6E73),
            faint: c(0x98989D),
            line: c(0xEBEBEE),
            edge: c(0xE1E1E5),
            accent: c(0x1F9D4D),
            on_accent: c(0xFFFFFF),
            hover: Color::srgba(0x0000000D),
            press: Color::srgba(0x0000001A),
            field: Color::srgba(0x0000000D),
            panel: c(0xFFFFFF),
            danger: c(0xD70015),
        }
    }
}

impl Theme {
    /// The fill of the board behind the columns.
    pub fn board_bg(&self) -> Color {
        self.bg
    }

    /// A column panel, close to tablenote's sidebar surface.
    pub fn column(&self) -> Color {
        self.sidebar
    }

    /// A card inside a column.
    pub fn card(&self) -> Color {
        self.panel
    }

    pub fn on_fill(&self) -> Color {
        self.accent.alpha(0.13)
    }
}

pub const fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

/// Convert an `[r, g, b]` triple stored in the board file to a Rune colour.
pub fn rgb(rgb: [u8; 3]) -> Color {
    Color::srgb_u8(rgb[0], rgb[1], rgb[2])
}

/// Blend a column/card colour toward the background so borders and stripes stay calm.
pub fn tint_on(c: [u8; 3], background: Color, amount: f32) -> Color {
    rgb(c).mix(background, amount)
}

/// Stable pastel ink for a tag, derived from its bytes.
pub fn tag_colors(tag: &str, t: &Theme) -> (Color, Color, Color) {
    let hue = tag
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)))
        % 360;
    let (r, g, b) = hsv_to_rgb(hue as f32 / 360.0, 0.55, 0.78);
    let base = Color::srgb_u8(r, g, b);
    let fill = base.alpha(if t.dark { 0.20 } else { 0.14 });
    let border = base.alpha(if t.dark { 0.48 } else { 0.42 });
    let ink = base.mix(t.text, if t.dark { 0.35 } else { 0.20 });
    (fill, border, ink)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let u = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match (i as i32).rem_euclid(6) {
        0 => (v, u, p),
        1 => (q, v, p),
        2 => (p, v, u),
        3 => (p, q, v),
        4 => (u, p, v),
        _ => (v, p, q),
    };
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

macro_rules! icons {
    ($($name:ident $body:literal;)*) => {
        $(pub static $name: Icon = Icon::svg(stringify!($name), concat!(
            r#"<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        ));)*
    };
}

pub mod icons {
    use rune::Icon;
    icons! {
        PLUS r#"<path d="M10 4.5v11M4.5 10h11"/>"#;
        SEARCH r#"<circle cx="8.75" cy="8.75" r="5"/><path d="M12.5 12.5l4 4"/>"#;
        ARCHIVE r#"<rect x="3" y="4" width="14" height="4" rx="1.2"/><path d="M4.5 8v7a1.5 1.5 0 0 0 1.5 1.5h8a1.5 1.5 0 0 0 1.5-1.5V8M8 11.5h4"/>"#;
        SETTINGS r#"<circle cx="10" cy="10" r="2.5"/><path d="M10 2.75l1.1 1.9 2.2.35 1.85 2.05-.45 2.2 1.3 1.75-1.3 1.75.45 2.2L13.3 15l-2.2.35L10 17.25l-1.1-1.9-2.2-.35L4.85 13l.45-2.2L4 9.05l1.3-1.75-.45-2.2L6.7 5l2.2-.35z"/>"#;
        MORE r#"<circle cx="4.5" cy="10" r="1.1" fill="currentColor" stroke="none"/><circle cx="10" cy="10" r="1.1" fill="currentColor" stroke="none"/><circle cx="15.5" cy="10" r="1.1" fill="currentColor" stroke="none"/>"#;
        EDIT r#"<path d="M13.8 3.9l2.3 2.3-8.6 8.6-3 .7.7-3zM12.3 5.4l2.3 2.3"/>"#;
        TRASH r#"<path d="M3.5 5.5h13M7.5 5.5V4.5a2 2 0 0 1 2-2h1a2 2 0 0 1 2 2v1M5 5.5l.75 9.6a1.5 1.5 0 0 0 1.5 1.4h5.5a1.5 1.5 0 0 0 1.5-1.4L15 5.5M8 8.5v5M10 8.5v5M12 8.5v5"/>"#;
        RESTORE r#"<path d="M4.5 8.5h7.25a4 4 0 0 1 0 8H8M7.5 5.25L4.25 8.5l3.25 3.25"/>"#;
        CHECK r#"<path d="M4.5 10.5l3.5 3.5 7.5-8"/>"#;
        CALENDAR r#"<rect x="3" y="4.5" width="14" height="12" rx="2"/><path d="M3 8.5h14M7 2.75v3M13 2.75v3"/>"#;
        CLOSE r#"<path d="M6 6l8 8M14 6l-8 8"/>"#;
        CHEVRON r#"<path d="M6.5 8.25L10 11.75l3.5-3.5"/>"#;
        COPY r#"<rect x="7" y="7" width="9.5" height="9.5" rx="2"/><path d="M4.75 13A1.75 1.75 0 0 1 3.5 11.25V5.5a2 2 0 0 1 2-2h5.75A1.75 1.75 0 0 1 13 4.75"/>"#;
        REFRESH r#"<path d="M16 10a6 6 0 1 1-1.75-4.25M16 3.75v3.5h-3.5"/>"#;
        FOLDER r#"<path d="M3 6.5a1.5 1.5 0 0 1 1.5-1.5h3.2l1.6 2h6.2A1.5 1.5 0 0 1 17 8.5v6a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 14.5z"/>"#;
        ALERT r#"<path d="M10 3l7.5 13h-15zM10 8v3.5M10 14h.01"/>"#;
    }
}
