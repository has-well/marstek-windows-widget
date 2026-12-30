//! Colors and text styles.

use marstek_core::display::{Severity, StatusIcon};

use crate::canvas::{Color, TextStyle};

pub const WHITE: Color = Color::hex(0xFF_FFFF);
pub const TEXT: Color = Color::hex(0xEF_EFEF);
pub const SECONDARY: Color = Color::hex(0xA3_A9B5);
pub const ACCENT: Color = Color::hex(0x6A_ABF1);
pub const CARD: [(f32, Color); 3] = [
    (0.0, Color::hex(0x26_2D3A)),
    (0.55, Color::hex(0x1B_1F27)),
    (1.0, Color::hex(0x16_191F)),
];
pub const POPUP: Color = Color::hex(0x26_2B35);
pub const POPUP_BORDER: Color = Color::hex(0x43_4A58);
pub const AXIS: Color = Color::hex(0x33_3945);
pub const MARKER_BORDER: Color = Color::hex(0x19_1C23);
pub const CHARGE: Color = Color::hex(0x33_8CED);
pub const LOAD: Color = Color::hex(0xE7_6624);
pub const GRID: Color = Color::hex(0x00_A888);
pub const SOLAR: Color = Color::hex(0xD2_8E05);

pub const BODY: TextStyle = TextStyle {
    size: 12.0,
    is_bold: false,
    is_icon: false,
    is_wrapped: true,
};
pub const TITLE: TextStyle = TextStyle {
    size: 12.0,
    is_bold: true,
    is_icon: false,
    is_wrapped: false,
};
pub const STATUS: TextStyle = TextStyle {
    is_wrapped: true,
    ..TITLE
};
pub const LABEL: TextStyle = TextStyle {
    size: 11.0,
    is_bold: false,
    is_icon: false,
    is_wrapped: false,
};
pub const DETAIL: TextStyle = TextStyle {
    is_wrapped: true,
    ..LABEL
};
pub const PERCENT: TextStyle = TextStyle { size: 30.0, ..TITLE };
pub const TIME: TextStyle = TextStyle { size: 20.0, ..TITLE };
pub const VALUE: TextStyle = TextStyle { size: 17.0, ..TITLE };
pub const ICON: TextStyle = TextStyle {
    size: 12.0,
    is_bold: false,
    is_icon: true,
    is_wrapped: false,
};

/// Characters of the font Segoe MDL2 Assets.
pub mod glyph {
    pub const REFRESH: &str = "\u{E72C}";
    pub const MENU: &str = "\u{E712}";
    pub const HIDE: &str = "\u{E8BB}";
    pub const HOME: &str = "\u{E80F}";
    pub const POWER: &str = "\u{E945}";
    pub const SUN: &str = "\u{E706}";
    pub const CHARGING: &str = "\u{E83E}";
}

/// Colors of the ring: both ends of the gradient and the empty part.
pub fn ring_colors(severity: Severity) -> [Color; 3] {
    match severity {
        Severity::Critical => [Color::hex(0xEB_6263), Color::hex(0xDC_3C3D), Color::hex(0x4A_2529)],
        Severity::Warning => [Color::hex(0xFB_B315), Color::hex(0xE0_9A05), Color::hex(0x4A_3C1C)],
        Severity::Neutral | Severity::Good => [ACCENT, Color::hex(0x25_7DE0), Color::hex(0x22_385A)],
    }
}

/// Color of a status.
pub fn severity_color(severity: Severity) -> Color {
    match severity {
        Severity::Good => Color::hex(0x0A_AC23),
        Severity::Warning => Color::hex(0xFB_B315),
        Severity::Critical => Color::hex(0xDC_3C3D),
        Severity::Neutral => SECONDARY,
    }
}

/// Icon of a status.
pub fn status_glyph(icon: StatusIcon) -> &'static str {
    match icon {
        StatusIcon::Ok => "\u{E73E}",
        StatusIcon::Warning => "\u{E7BA}",
        StatusIcon::Battery => "\u{E83F}",
        StatusIcon::Sun => glyph::SUN,
        StatusIcon::Info => "\u{E946}",
        StatusIcon::Updating => "\u{E895}",
    }
}
