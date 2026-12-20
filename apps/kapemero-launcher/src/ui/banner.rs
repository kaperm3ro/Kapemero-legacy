//! Pre-rendered bitmaps: ambient dark-void canvas, Vice City procedural hero banner
//! (with optional runtime local override at `%LOCALAPPDATA%\victory-rx580\banner.png|jpg`),
//! and the soft radial glow behind the primary "JOGAR" CTA.

use std::path::PathBuf;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use super::gfx::{Gfx, Rect, Res, col};
use super::theme;
use crate::config::data_dir;

pub const WIN_W: f32 = 1280.0;
pub const WIN_H: f32 = 760.0;
pub const BANNER_W: f32 = 692.0;
pub const BANNER_H: f32 = 304.0;
pub const GLOW_W: f32 = 310.0;
pub const GLOW_H: f32 = 120.0;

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

/// Dark-void canvas (`#090512` → `#11071F`) with restrained radial ambient glows behind the bento cards.
fn draw_background(r: &Res) {
    r.fill_vgrad(
        Rect::new(0.0, 0.0, WIN_W, WIN_H),
        &[(0.0, theme::BG0, 1.0), (0.55, theme::BG1, 1.0), (1.0, theme::BG0, 1.0)],
    );
    // Subtle violet ambient glow behind main hero card.
    r.fill_radial(
        390.0,
        300.0,
        520.0,
        380.0,
        &[(0.0, theme::VIOLET, 0.42), (0.55, theme::PURPLE, 0.14), (1.0, theme::BG0, 0.0)],
    );
    // Restrained magenta glow upper-right behind hardware/cache cards.
    r.fill_radial(
        1060.0,
        190.0,
        380.0,
        300.0,
        &[(0.0, theme::MAGENTA, 0.20), (0.5, theme::VIOLET, 0.10), (1.0, theme::BG0, 0.0)],
    );
    // Whisper of warm sunset coral behind bottom-right favorites card.
    r.fill_radial(
        980.0,
        660.0,
        360.0,
        240.0,
        &[(0.0, theme::CORAL_PINK, 0.12), (0.5, theme::VIOLET, 0.06), (1.0, theme::BG0, 0.0)],
    );
    // Soft violet halo anchoring the floating pill sidebar.
    r.fill_radial(
        56.0,
        360.0,
        140.0,
        360.0,
        &[(0.0, theme::PURPLE, 0.18), (1.0, theme::BG0, 0.0)],
    );
}

/// Soft pre-rendered radial glow placed behind the "JOGAR" CTA; animated purely by `opacity`.
fn draw_cta_glow(r: &Res) {
    let (cx, cy) = (GLOW_W * 0.5, GLOW_H * 0.5);
    r.fill_radial(
        cx - 35.0,
        cy,
        130.0,
        50.0,
        &[(0.0, theme::MAGENTA, 0.65), (0.55, theme::CORAL_PINK, 0.22), (1.0, theme::BG0, 0.0)],
    );
    r.fill_radial(
        cx + 42.0,
        cy,
        125.0,
        48.0,
        &[(0.0, theme::ORANGE, 0.58), (0.5, theme::YELLOW, 0.22), (1.0, theme::BG0, 0.0)],
    );
}

/// Original procedural Vice City sunset coastal artwork (no copyrighted assets).
fn draw_vice_banner(r: &Res) {
    let w = BANNER_W;
    let h = BANNER_H;
    let horizon = h * 0.67;

    // Twilight Vice City sky.
    r.fill_vgrad(
        Rect::new(0.0, 0.0, w, horizon),
        &[
            (0.0, 0x130829, 1.0),
            (0.28, theme::VIOLET, 1.0),
            (0.56, theme::PURPLE, 1.0),
            (0.76, theme::MAGENTA, 1.0),
            (0.91, theme::CORAL_PINK, 1.0),
            (1.0, theme::ORANGE, 1.0),
        ],
    );

    // Subtle upper twilight stars.
    let stars: [(f32, f32, f32, f32); 20] = [
        (0.08, 0.12, 1.1, 0.55), (0.14, 0.22, 0.9, 0.40), (0.21, 0.09, 1.3, 0.65),
        (0.27, 0.19, 0.8, 0.35), (0.34, 0.11, 1.0, 0.45), (0.41, 0.07, 1.2, 0.50),
        (0.47, 0.17, 0.9, 0.35), (0.54, 0.10, 1.4, 0.60), (0.61, 0.21, 0.9, 0.40),
        (0.66, 0.08, 1.1, 0.50), (0.72, 0.16, 1.3, 0.55), (0.78, 0.11, 0.9, 0.35),
        (0.84, 0.20, 1.2, 0.60), (0.89, 0.09, 1.0, 0.45), (0.94, 0.16, 0.8, 0.35),
        (0.18, 0.31, 0.8, 0.28), (0.36, 0.28, 0.9, 0.30), (0.58, 0.29, 0.8, 0.28),
        (0.75, 0.27, 1.0, 0.32), (0.91, 0.28, 0.9, 0.30),
    ];
    for (sx, sy, sr, sa) in stars {
        r.fill_ellipse(w * sx, h * sy, sr, sr, col(theme::TEXT, sa));
    }

    // Soft atmospheric solar halo.
    let sun_x = w * 0.56;
    let sun_y = horizon - 18.0;
    let sun_r = 76.0;
    r.fill_radial(
        sun_x,
        sun_y,
        sun_r * 2.9,
        sun_r * 2.2,
        &[(0.0, theme::YELLOW, 0.50), (0.4, theme::CORAL_PINK, 0.24), (1.0, theme::VIOLET, 0.0)],
    );

    // Coastal sunset sun disc with clipped horizontal atmosphere stripes.
    r.clip(Rect::new(0.0, 0.0, w, horizon));
    r.fill_radial(
        sun_x,
        sun_y + 18.0,
        sun_r * 1.15,
        sun_r * 1.25,
        &[(0.0, theme::YELLOW, 1.0), (0.52, theme::ORANGE, 1.0), (1.0, theme::CORAL_PINK, 1.0)],
    );
    // Warm cloud / horizon bands across lower sun.
    for (dy, bh, alpha) in [(16.0, 4.0, 0.30), (27.0, 5.0, 0.42), (39.0, 6.0, 0.58), (52.0, 7.5, 0.72)] {
        r.fill_rect(
            Rect::new(sun_x - sun_r - 8.0, sun_y + dy, (sun_r + 8.0) * 2.0, bh),
            col(theme::MAGENTA, alpha * 0.75),
        );
    }
    r.unclip();

    // Soft pink-violet coastal clouds.
    draw_cloud_band(r, w * 0.22, horizon * 0.54, 150.0, 14.0, theme::CORAL_PINK, 0.20);
    draw_cloud_band(r, w * 0.77, horizon * 0.45, 165.0, 16.0, theme::CORAL, 0.18);
    draw_cloud_band(r, w * 0.46, horizon * 0.68, 190.0, 12.0, theme::YELLOW, 0.16);

    // Distant Leonida / Vice Beach skyline silhouette (back layer, softer purple).
    let back_city: &[(f32, f32, f32)] = &[
        (0.04, 24.0, 34.0), (0.09, 18.0, 48.0), (0.13, 28.0, 28.0), (0.19, 22.0, 56.0),
        (0.24, 30.0, 38.0), (0.30, 18.0, 62.0), (0.34, 24.0, 44.0), (0.40, 22.0, 30.0),
        (0.68, 22.0, 32.0), (0.73, 20.0, 54.0), (0.78, 26.0, 40.0), (0.83, 18.0, 68.0),
        (0.88, 26.0, 46.0), (0.93, 22.0, 36.0),
    ];
    for &(px, bw, bh) in back_city {
        r.fill_rect(Rect::new(w * px, horizon - bh, bw, bh + 2.0), col(0x28104B, 0.90));
    }

    // Foreground skyline silhouette + tiny warm sunset/cyan window glints.
    let front_city: &[(f32, f32, f32)] = &[
        (0.00, 36.0, 46.0), (0.06, 26.0, 62.0), (0.11, 32.0, 38.0), (0.16, 20.0, 74.0),
        (0.21, 34.0, 42.0), (0.28, 24.0, 50.0), (0.35, 30.0, 28.0), (0.42, 22.0, 20.0),
        (0.71, 28.0, 24.0), (0.76, 24.0, 58.0), (0.81, 30.0, 48.0), (0.86, 22.0, 82.0),
        (0.91, 32.0, 54.0), (0.96, 30.0, 40.0),
    ];
    for (idx, &(px, bw, bh)) in front_city.iter().enumerate() {
        let bx = w * px;
        let by = horizon - bh;
        r.fill_rect(Rect::new(bx, by, bw, bh + 2.0), col(0x140824, 0.98));
        // Rooftop neon rim highlight.
        r.fill_rect(
            Rect::new(bx, by, bw, 1.5),
            col(if idx % 2 == 0 { theme::CORAL_PINK } else { theme::YELLOW }, 0.35),
        );
        // Tiny warm lit windows.
        let cols = ((bw - 6.0) / 6.0).floor() as i32;
        let rows = ((bh - 10.0) / 7.0).floor() as i32;
        for row in 0..rows {
            for cc in 0..cols {
                let seed = (idx * 37 + (row as usize) * 13 + (cc as usize) * 7) % 11;
                if seed == 0 || seed == 3 {
                    let wc = if seed == 0 { theme::YELLOW } else { theme::CORAL_PINK };
                    r.fill_rect(
                        Rect::new(bx + 4.0 + cc as f32 * 6.0, by + 6.0 + row as f32 * 7.0, 2.5, 3.0),
                        col(wc, 0.55),
                    );
                }
            }
        }
    }

    // Ocean bay with sunset reflection.
    r.fill_vgrad(
        Rect::new(0.0, horizon, w, h - horizon),
        &[
            (0.0, 0x2F1054, 1.0),
            (0.22, 0x1D0936, 1.0),
            (0.65, 0x110622, 1.0),
            (1.0, 0x090512, 1.0),
        ],
    );
    // Shimmering horizon reflection bands directly beneath sun.
    for i in 0..16 {
        let t = i as f32 / 15.0;
        let ry = horizon + 4.0 + t * (h - horizon - 14.0);
        let rw = (sun_r * 1.9 * (1.0 - t * 0.55)) + ((i % 3) as f32) * 14.0;
        let shift = ((i as f32 * 2.1).sin()) * 9.0;
        let rc = if t < 0.35 {
            theme::YELLOW
        } else if t < 0.65 {
            theme::CORAL_PINK
        } else {
            theme::MAGENTA
        };
        r.fill_rr(
            Rect::new(sun_x - rw * 0.5 + shift, ry, rw, 1.8 + t * 1.5),
            1.2,
            col(rc, 0.42 * (1.0 - t * 0.5)),
        );
    }

    // Beach foreground curves.
    r.fill_poly(
        &[
            (0.0, h),
            (0.0, horizon + 48.0),
            (w * 0.16, horizon + 60.0),
            (w * 0.34, h),
        ],
        col(0x0D0518, 0.96),
    );
    r.fill_poly(
        &[
            (w, h),
            (w, horizon + 42.0),
            (w * 0.84, horizon + 62.0),
            (w * 0.68, h),
        ],
        col(0x0D0518, 0.96),
    );

    // Iconic silhouetted Vice City palms flanking left and right.
    draw_palm(r, (42.0, h + 6.0), (112.0, h - 102.0), (156.0, 62.0), 10.0, 1.0);
    draw_palm(r, (12.0, h + 10.0), (54.0, h - 68.0), (88.0, 124.0), 7.5, 0.82);
    draw_palm(r, (w - 44.0, h + 8.0), (w - 110.0, h - 98.0), (w - 168.0, 56.0), 10.5, 1.05);
    draw_palm(r, (w - 14.0, h + 12.0), (w - 60.0, h - 62.0), (w - 92.0, 134.0), 7.0, 0.78);

    // Subtle dark gradient scrim at bottom so hero text & badges stay crisp.
    r.fill_vgrad(
        Rect::new(0.0, h * 0.50, w, h * 0.50),
        &[(0.0, theme::BG0, 0.0), (0.62, theme::BG0, 0.38), (1.0, 0x16092B, 0.92)],
    );
    // Subtle inner top sheen.
    r.fill_vgrad(
        Rect::new(0.0, 0.0, w, 46.0),
        &[(0.0, theme::BG0, 0.42), (1.0, theme::BG0, 0.0)],
    );
}

fn draw_cloud_band(r: &Res, cx: f32, cy: f32, w: f32, h: f32, rgb: u32, a: f32) {
    r.fill_radial(cx, cy, w * 0.55, h * 1.4, &[(0.0, rgb, a), (1.0, rgb, 0.0)]);
    r.fill_radial(cx + w * 0.24, cy + 4.0, w * 0.34, h, &[(0.0, rgb, a * 0.8), (1.0, rgb, 0.0)]);
}

fn draw_palm(r: &Res, base: (f32, f32), ctrl: (f32, f32), crown: (f32, f32), trunk_w: f32, scale: f32) {
    let dark = col(0x0B0414, 0.98);
    let rim = col(theme::CORAL_PINK, 0.24);
    // Subtle warm rim stroke behind trunk + solid dark trunk.
    r.stroke_curve((base.0 + 1.5, base.1), (ctrl.0 + 1.5, ctrl.1), (crown.0 + 1.0, crown.1), trunk_w * 0.72, rim);
    r.stroke_curve(base, ctrl, crown, trunk_w, dark);

    // 7 sweeping curved palm fronds.
    let fronds: &[(f32, f32, f32, f32)] = &[
        (-66.0, -28.0, -96.0, 26.0),
        (-50.0, -48.0, -82.0, -8.0),
        (-18.0, -56.0, -42.0, -46.0),
        (16.0, -54.0, 44.0, -42.0),
        (52.0, -44.0, 86.0, -2.0),
        (68.0, -18.0, 96.0, 32.0),
        (24.0, -10.0, 56.0, 44.0),
    ];
    for &(c1x, c1y, tx, ty) in fronds {
        let tip = (crown.0 + tx * scale, crown.1 + ty * scale);
        let c1 = (crown.0 + c1x * scale, crown.1 + c1y * scale);
        let c2 = (crown.0 + c1x * 0.65 * scale, crown.1 + (c1y + 18.0) * scale);
        r.fill_bezier_leaf(crown, c1, tip, c2, dark);
    }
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
