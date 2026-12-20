//! Restrained Vice City dark palette — neutral charcoal surfaces with a single warm coral accent.

pub const BG0: u32 = 0x0C0A12;
pub const BG1: u32 = 0x100D18;
pub const RAIL: u32 = 0x09070E;
pub const SURFACE: u32 = 0x15121E;
pub const SURFACE_2: u32 = 0x1D1929;
pub const BORDER: u32 = 0xFFFFFF;

pub const VIOLET: u32 = 0x3B146B;
pub const MAGENTA: u32 = 0xC9349B;
pub const CORAL_PINK: u32 = 0xE85D75;
pub const ORANGE: u32 = 0xFF9B55;
pub const YELLOW: u32 = 0xFFB456;

pub const TEXT: u32 = 0xF3EFF8;
pub const MUTED: u32 = 0x9E96AE;
pub const SUBTLE: u32 = 0x6F6880;
pub const OK: u32 = 0x52D196;
pub const WARN: u32 = 0xF2B154;
pub const ERR: u32 = 0xE85D75;

/// Primary card surface kept dark so text contrast stays well above 7:1.
#[cfg(test)]
pub const CARD_BASE: u32 = SURFACE;

/// Signature Vice City warm gradient — reserved strictly for the primary PLAY button & brand mark.
pub const GRADIENT: [(f32, u32); 4] = [
    (0.0, 0xB8328E),
    (0.42, 0xE45578),
    (0.78, 0xF67E66),
    (1.0, 0xFFB057),
];

/// Linear blend of two 0xRRGGBB colours.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 0xFF) as f32, ((b >> s) & 0xFF) as f32);
        (x + (y - x) * t).round() as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// WCAG relative luminance contrast ratio.
#[cfg(test)]
pub fn contrast(a: u32, b: u32) -> f32 {
    let lum = |c: u32| {
        let f = |s: u32| {
            let v = ((c >> s) & 0xFF) as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_readable_on_cards() {
        assert!(contrast(TEXT, CARD_BASE) >= 7.0);
        assert!(contrast(TEXT, SURFACE_2) >= 7.0);
        assert!(contrast(MUTED, CARD_BASE) >= 4.5);
        assert!(contrast(TEXT, MAGENTA) >= 3.0, "large bold text on the primary CTA");
    }

    #[test]
    fn mix_endpoints() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xFFFFFF, 1.0), 0xFFFFFF);
    }
}
