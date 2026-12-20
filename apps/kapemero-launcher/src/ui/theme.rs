//! Vice City palette tokens (hierarchy fixed by the design plan).

pub const BG0: u32 = 0x090512;
pub const BG1: u32 = 0x11071F;
pub const VIOLET: u32 = 0x3B146B;
pub const PURPLE: u32 = 0x7B208F;
pub const MAGENTA: u32 = 0xC9349B;
pub const CORAL_PINK: u32 = 0xF36A78;
pub const CORAL: u32 = 0xF87572;
pub const ORANGE: u32 = 0xFF9B55;
pub const YELLOW: u32 = 0xFFB456;
pub const TEXT: u32 = 0xF4EAFB;
pub const MUTED: u32 = 0xB9A6D0;
pub const OK: u32 = 0x5EE6A8;
pub const WARN: u32 = 0xFFB456;
pub const ERR: u32 = 0xF36A78;
/// Darker card base so the translucent violet keeps text contrast above 7:1.
pub const CARD_BASE: u32 = 0x1A0B33;

pub const GRADIENT: [(f32, u32); 4] = [(0.0, VIOLET), (0.45, MAGENTA), (0.75, CORAL_PINK), (1.0, YELLOW)];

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
        assert!(contrast(TEXT, mix(CARD_BASE, VIOLET, 0.55)) >= 7.0);
        assert!(contrast(MUTED, CARD_BASE) >= 4.5);
        assert!(contrast(TEXT, MAGENTA) >= 3.0, "large bold text on the active pill");
    }

    #[test]
    fn mix_endpoints() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xFFFFFF, 1.0), 0xFFFFFF);
    }
}
