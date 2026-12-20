//! Pre-rendered bitmaps: calm dark canvas, minimalist atmospheric Vice City dusk cover
//! (with optional local override at `%LOCALAPPDATA%\victory-rx580\banner.png|jpg`),
//! and restrained soft warmth behind the primary PLAY CTA.

use std::path::PathBuf;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use super::gfx::{Gfx, Rect, Res, col};
use super::theme;
use crate::config::data_dir;

pub const WIN_W: f32 = 1160.0;
pub const WIN_H: f32 = 700.0;
pub const BANNER_W: f32 = 912.0;
pub const BANNER_H: f32 = 304.0;
pub const GLOW_W: f32 = 240.0;
pub const GLOW_H: f32 = 96.0;

pub fn ensure_baked(gfx: &Gfx, res: &Res) {
    if res.bg.borrow().is_none() {
        let bmp = res.bake(gfx, WIN_W, WIN_H, draw_background);
        *res.bg.borrow_mut() = bmp;
    }
    if res.banner.borrow().is_none() {
        let custom = find_custom_banner().and_then(|p| res.load_bitmap_file(&p));
        let bmp = custom.or_else(|| res.bake(gfx, BANNER_W, BANNER_H, draw_vice_banner));
        *res.banner.borrow_mut() = bmp;
    }
    if res.glow.borrow().is_none() {
        let bmp = res.bake(gfx, GLOW_W, GLOW_H, draw_cta_glow);
        *res.glow.borrow_mut() = bmp;
    }
}

fn find_custom_banner() -> Option<PathBuf> {
    let dir = data_dir();
    for name in ["banner.png", "banner.jpg", "banner.jpeg", "banner.webp"] {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Clean matte dark canvas with only a barely perceptible top-to-bottom depth shift.
fn draw_background(r: &Res) {
    r.fill_vgrad(
        Rect::new(0.0, 0.0, WIN_W, WIN_H),
        &[(0.0, theme::BG1, 1.0), (0.45, theme::BG0, 1.0), (1.0, 0x0A080F, 1.0)],
    );
}

/// Subtle warm drop-glow used strictly behind the primary PLAY button.
fn draw_cta_glow(r: &Res) {
    let (cx, cy) = (GLOW_W * 0.5, GLOW_H * 0.5);
    r.fill_radial(
        cx,
        cy,
        108.0,
        38.0,
        &[(0.0, theme::CORAL_PINK, 0.36), (0.55, theme::ORANGE, 0.14), (1.0, theme::BG0, 0.0)],
    );
}

/// Minimalist atmospheric Vice City dusk artwork — restrained twilight horizon without noisy clipart.
fn draw_vice_banner(r: &Res) {
    let w = BANNER_W;
    let h = BANNER_H;
    let horizon = h * 0.68;

    // Deep editorial twilight gradient.
    r.fill_vgrad(
        Rect::new(0.0, 0.0, w, horizon),
        &[
            (0.0, 0x110C1B, 1.0),
            (0.36, 0x1F1330, 1.0),
            (0.70, 0x451D4A, 1.0),
            (0.90, 0x8E345A, 1.0),
            (1.0, 0xC95C65, 1.0),
        ],
    );

    // Soft off-center atmospheric sunset diffusion (no harsh stripes or clipart silhouettes).
    let sx = w * 0.72;
    let sy = horizon - 8.0;
    r.fill_radial(
        sx,
        sy,
        360.0,
        190.0,
        &[
            (0.0, theme::YELLOW, 0.42),
            (0.32, theme::ORANGE, 0.24),
            (0.65, theme::CORAL_PINK, 0.10),
            (1.0, 0x1F1330, 0.0),
        ],
    );
    r.clip(Rect::new(0.0, 0.0, w, horizon));
    r.fill_radial(
        sx,
        sy + 26.0,
        74.0,
        74.0,
        &[(0.0, 0xFFD28E, 0.92), (0.55, theme::ORANGE, 0.65), (1.0, theme::CORAL_PINK, 0.0)],
    );
    // Whisper-thin distant coastal cloud bands.
    r.fill_radial(w * 0.34, horizon * 0.66, 220.0, 16.0, &[(0.0, theme::CORAL_PINK, 0.14), (1.0, theme::CORAL_PINK, 0.0)]);
    r.fill_radial(w * 0.78, horizon * 0.54, 180.0, 14.0, &[(0.0, theme::YELLOW, 0.11), (1.0, theme::YELLOW, 0.0)]);
    r.unclip();

    // Calm twilight ocean below horizon.
    r.fill_vgrad(
        Rect::new(0.0, horizon, w, h - horizon),
        &[
            (0.0, 0x261334, 1.0),
            (0.28, 0x170E24, 1.0),
            (1.0, 0x0E0A16, 1.0),
        ],
    );

    // Subtle warm horizon glint & diffused water sheen.
    r.fill_radial(
        sx,
        horizon + 12.0,
        175.0,
        34.0,
        &[(0.0, theme::ORANGE, 0.24), (0.5, theme::CORAL_PINK, 0.08), (1.0, 0x0E0A16, 0.0)],
    );
    r.line(0.0, horizon, w, horizon, 1.0, col(theme::YELLOW, 0.18));

    // Smooth dark bottom & left scrim so hero typography stays razor-sharp.
    r.fill_vgrad(
        Rect::new(0.0, h * 0.42, w, h * 0.58),
        &[(0.0, theme::BG0, 0.0), (0.58, theme::BG0, 0.48), (1.0, 0x0C0A12, 0.94)],
    );
    r.fill_radial(
        0.0,
        h,
        w * 0.55,
        h * 0.85,
        &[(0.0, 0x0C0A12, 0.72), (1.0, 0x0C0A12, 0.0)],
    );
}

pub fn draw_cached(r: &Res, slot: &std::cell::RefCell<Option<ID2D1Bitmap>>, dst: Rect, opacity: f32, cover: bool) {
    if let Some(bmp) = slot.borrow().as_ref() {
        if cover {
            r.bitmap_cover(bmp, dst, opacity);
        } else {
            r.bitmap(bmp, dst, opacity);
        }
    }
}

pub fn draw_cached_rounded(
    r: &Res,
    slot: &std::cell::RefCell<Option<ID2D1Bitmap>>,
    dst: Rect,
    rad: f32,
    opacity: f32,
) {
    if let Some(bmp) = slot.borrow().as_ref() {
        r.bitmap_cover_rounded(bmp, dst, rad, opacity);
    }
}
