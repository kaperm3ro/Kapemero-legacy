//! Lightweight, GPU-accelerated Bento Grid widgets drawn through `ui::gfx::Res`.
//! Animations use only scalar `transform`/`opacity` values driven by `ui::anim::Anim`.

use super::anim::{Anim, id};
use super::gfx::{Align, Font, Rect, Res, col};
use super::theme;

#[derive(Default, Clone)]
pub struct Input {
    pub mx: f32,
    pub my: f32,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub wheel: f32,
    pub active_slider: Option<u32>,
    pub tooltip: Option<(Rect, String)>,
}

impl Input {
    pub fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
        self.wheel = 0.0;
    }

    pub fn set_tooltip(&mut self, anchor: Rect, text: impl Into<String>) {
        self.tooltip = Some((anchor, text.into()));
    }
}

/// Translucent dark-violet glass card with subtle hover lift (-2 px) and magenta rim layer.
pub fn card(r: &Res, anim: &mut Anim, inp: &Input, key: &str, rect: Rect, rad: f32, hoverable: bool) -> Rect {
    let cid = id(key);
    let hot = hoverable && rect.contains(inp.mx, inp.my);
    let h = anim.to(cid, if hot { 1.0 } else { 0.0 }, 15.0);
    let drect = rect.offset(0.0, -2.0 * h);

    // Dark base + translucent Deep Violet tint (keeps >= 7:1 text contrast with zero real-time blur).
    r.fill_rr(drect, rad, col(theme::CARD_BASE, 0.86));
    r.fill_rr(drect, rad, col(theme::VIOLET, 0.34 + 0.08 * h));
    // Subtle top edge highlight inside card.
    r.line(drect.x + rad * 0.85, drect.y + 1.0, drect.right() - rad * 0.85, drect.y + 1.0, 1.0, col(theme::TEXT, 0.08 + 0.05 * h));
    // Inactive subtle purple border.
    r.stroke_rr(drect, rad, 1.0, col(theme::PURPLE, 0.55));
    // Illuminated magenta rim fades in purely by opacity.
    if h > 0.01 {
        r.stroke_rr(drect, rad, 1.25, col(theme::MAGENTA, 0.72 * h));
    }
    drect
}

/// Pill filter / tab chip: signature gradient when active, dark glass when inactive.
pub fn pill_button(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    key: &str,
    rect: Rect,
    label: &str,
    active: bool,
) -> bool {
    let pid = id(key);
    let hot = rect.contains(inp.mx, inp.my);
    let h = anim.to(pid, if hot { 1.0 } else { 0.0 }, 16.0);
    let rad = rect.h * 0.5;
    if active {
        r.fill_rr_grad(rect, rad, 0.94 + 0.06 * h);
        r.stroke_rr(rect, rad, 1.0, col(theme::YELLOW, 0.45));
        r.text(label, rect, Font::text(12.5, 700), col(theme::TEXT, 1.0), Align::Center);
    } else {
        r.fill_rr(rect, rad, col(theme::CARD_BASE, 0.78));
        r.fill_rr(rect, rad, col(theme::VIOLET, 0.25 + 0.22 * h));
        r.stroke_rr(rect, rad, 1.0, col(if h > 0.2 { theme::MAGENTA } else { theme::PURPLE }, 0.50 + 0.35 * h));
        r.text(
            label,
            rect,
            Font::text(12.5, 600),
            col(if hot { theme::TEXT } else { theme::MUTED }, 1.0),
            Align::Center,
        );
    }
    hot && inp.pressed
}

/// Primary hero CTA ("JOGAR") with signature 135° gradient and pre-rendered radial glow pulsing opacity.
pub fn cta_play(
    r: &Res,
    anim: &mut Anim,
    inp: &Input,
    rect: Rect,
    label: &str,
    glow_opacity: f32,
) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let down = hot && inp.down;
    let h = anim.to(id("cta_play"), if hot { 1.0 } else { 0.0 }, 14.0);
    let drect = rect.offset(0.0, if down { 1.0 } else { -1.5 * h });
    let rad = drect.h * 0.5;

    // Pre-rendered glow bitmap modulated purely by opacity (zero animated box-shadow).
    if let Some(glow) = r.glow.borrow().as_ref() {
        let g = Rect::new(
            drect.x - 46.0,
            drect.y - 34.0,
            drect.w + 92.0,
            drect.h + 68.0,
        );
        r.bitmap(glow, g, (glow_opacity + 0.16 * h).clamp(0.0, 1.0));
    }

    r.fill_rr_grad(drect, rad, 1.0);
    // Warm sunlit top highlight sheen.
    r.stroke_rr(drect, rad, 1.25, col(theme::YELLOW, 0.55 + 0.30 * h));
    r.text(label, drect, Font::text(15.5, 700), col(0xFFFFFF, 1.0), Align::Center);
    hot && inp.pressed
}

pub fn secondary_btn(
    r: &Res,
    anim: &mut Anim,
    inp: &Input,
    key: &str,
    rect: Rect,
    label: &str,
    accent: u32,
) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 15.0);
    let drect = rect.offset(0.0, -1.0 * h);
    let rad = drect.h * 0.5;
    r.fill_rr(drect, rad, col(theme::CARD_BASE, 0.85));
    r.fill_rr(drect, rad, col(theme::VIOLET, 0.38 + 0.25 * h));
    r.stroke_rr(drect, rad, 1.1, col(if h > 0.15 { accent } else { theme::PURPLE }, 0.65 + 0.30 * h));
    r.text(label, drect, Font::text(13.0, 600), col(theme::TEXT, 0.95), Align::Center);
    hot && inp.pressed
}

pub fn icon_btn(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    key: &str,
    rect: Rect,
    glyph: &str,
    active: bool,
    accent: u32,
    tooltip: &str,
) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 15.0);
    let drect = rect.offset(0.0, -1.5 * h);
    let rad = 16.0_f32.min(drect.h * 0.5);

    if active {
        r.fill_rr(drect, rad, col(theme::MAGENTA, 0.24));
        r.stroke_rr(drect, rad, 1.25, col(theme::MAGENTA, 0.88));
    } else {
        r.fill_rr(drect, rad, col(theme::CARD_BASE, 0.78));
        r.fill_rr(drect, rad, col(theme::VIOLET, 0.32 + 0.24 * h));
        r.stroke_rr(drect, rad, 1.0, col(if h > 0.15 { accent } else { theme::PURPLE }, 0.45 + 0.45 * h));
    }
    let ic = if active || hot { theme::TEXT } else { theme::MUTED };
    r.text(glyph, drect, Font::icon(18.0), col(ic, 1.0), Align::Center);

    if hot && !tooltip.is_empty() {
        inp.set_tooltip(drect, tooltip);
    }
    hot && inp.pressed
}

pub fn badge(r: &Res, x: f32, y: f32, text: &str, fg: u32, bg: u32) -> f32 {
    let f = Font::text(10.0, 700);
    let (tw, _) = r.measure(text, f);
    let rect = Rect::new(x, y, tw + 14.0, 18.0);
    r.fill_rr(rect, 9.0, col(bg, 0.26));
    r.stroke_rr(rect, 9.0, 0.9, col(fg, 0.65));
    r.text(text, rect, f, col(fg, 1.0), Align::Center);
    rect.w
}

pub fn chip(r: &Res, anim: &mut Anim, inp: &Input, key: &str, rect: Rect, label: &str, accent: u32) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 16.0);
    let rad = rect.h * 0.5;
    r.fill_rr(rect, rad, col(theme::CARD_BASE, 0.76));
    r.fill_rr(rect, rad, col(accent, 0.12 + 0.14 * h));
    r.stroke_rr(rect, rad, 1.0, col(accent, 0.45 + 0.40 * h));
    r.text(label, rect, Font::text(11.5, 600), col(theme::TEXT, 0.95), Align::Center);
    hot && inp.pressed
}

pub fn progress_bar(r: &Res, rect: Rect, frac: f32, accent: u32) {
    let rad = rect.h * 0.5;
    r.fill_rr(rect, rad, col(theme::BG0, 0.65));
    let fw = (rect.w * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { rect.h } else { 0.0 });
    if fw > 0.0 {
        let fill = Rect::new(rect.x, rect.y, fw, rect.h);
        r.fill_rr_grad(fill, rad, 0.92);
        r.stroke_rr(fill, rad, 0.5, col(accent, 0.45));
    }
}

/// Interactive toggle switch row. Returns `true` if toggled this frame.
#[allow(clippy::too_many_arguments)]
pub fn toggle_row(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    key: &str,
    rect: Rect,
    title: &str,
    subtitle: &str,
    live: bool,
    value: bool,
) -> bool {
    let tid = id(key);
    let hot = rect.contains(inp.mx, inp.my);
    let t = anim.to(tid, if value { 1.0 } else { 0.0 }, 16.0);
    let h = anim.to(tid ^ 0x55aa, if hot { 1.0 } else { 0.0 }, 16.0);

    if h > 0.02 {
        r.fill_rr(rect, 12.0, col(theme::VIOLET, 0.28 * h));
    }

    let text_w = rect.w - 68.0;
    let title_r = Rect::new(rect.x + 8.0, rect.y + 4.0, text_w, 20.0);
    r.text_ellipsis(title, title_r, Font::text(13.0, 600), col(theme::TEXT, 1.0), Align::Left);
    if live {
        let (tw, _) = r.measure(title, Font::text(13.0, 600));
        let bx = (rect.x + 14.0 + tw).min(rect.right() - 108.0);
        badge(r, bx, rect.y + 5.0, "AO VIVO", theme::CORAL_PINK, theme::CORAL_PINK);
    }
    r.text_ellipsis(
        subtitle,
        Rect::new(rect.x + 8.0, rect.y + 23.0, text_w, 18.0),
        Font::text(11.0, 400),
        col(theme::MUTED, 0.92),
        Align::Left,
    );

    let sw = Rect::new(rect.right() - 50.0, rect.y + (rect.h - 24.0) * 0.5, 42.0, 24.0);
    r.fill_rr(sw, 12.0, col(theme::BG0, 0.85));
    r.stroke_rr(sw, 12.0, 1.0, col(theme::PURPLE, 0.70));
    if t > 0.02 {
        r.fill_rr_grad(sw, 12.0, t);
    }
    let kx = sw.x + 12.0 + t * 18.0;
    let ky = sw.y + 12.0;
    r.fill_ellipse(kx, ky, 8.5, 8.5, col(if value { 0xFFFFFF } else { theme::MUTED }, 1.0));

    hot && inp.pressed
}

/// Interactive slider row with gradient fill and animated thumb. Returns `Some(new_val)` when changed.
#[allow(clippy::too_many_arguments)]
pub fn slider_row(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    key: &str,
    rect: Rect,
    title: &str,
    value_text: &str,
    live: bool,
    val: f32,
    range: (f32, f32),
) -> Option<f32> {
    let sid = id(key);
    let track = Rect::new(rect.x + 8.0, rect.y + 30.0, rect.w - 16.0, 8.0);
    let grab = Rect::new(track.x - 8.0, track.y - 10.0, track.w + 16.0, 28.0);
    let hot = grab.contains(inp.mx, inp.my) || rect.contains(inp.mx, inp.my);

    let mut changed = None;
    if inp.pressed && grab.contains(inp.mx, inp.my) {
        inp.active_slider = Some(sid);
    }
    if inp.active_slider == Some(sid) {
        if inp.down {
            let f = ((inp.mx - track.x) / track.w).clamp(0.0, 1.0);
            let nv = range.0 + f * (range.1 - range.0);
            changed = Some(nv);
        } else {
            inp.active_slider = None;
        }
    }

    let shown = changed.unwrap_or(val);
    let frac = ((shown - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
    let anim_f = if inp.active_slider == Some(sid) {
        anim.set(sid, frac);
        frac
    } else {
        anim.to(sid, frac, 18.0)
    };
    let h = anim.to(sid ^ 0x1337, if hot || inp.active_slider == Some(sid) { 1.0 } else { 0.0 }, 16.0);

    let label_r = Rect::new(rect.x + 8.0, rect.y + 3.0, rect.w - 92.0, 22.0);
    r.text(title, label_r, Font::text(13.0, 600), col(theme::TEXT, 1.0), Align::Left);
    if live {
        let (tw, _) = r.measure(title, Font::text(13.0, 600));
        badge(r, rect.x + 16.0 + tw, rect.y + 5.0, "AO VIVO", theme::CORAL_PINK, theme::CORAL_PINK);
    }
    r.text(
        value_text,
        Rect::new(rect.right() - 78.0, rect.y + 3.0, 70.0, 22.0),
        Font::text(13.0, 700),
        col(theme::YELLOW, 1.0),
        Align::Right,
    );

    // Track background.
    r.fill_rr(track, 4.0, col(theme::BG0, 0.85));
    r.stroke_rr(track, 4.0, 0.8, col(theme::PURPLE, 0.55));
    // Signature gradient fill.
    let fw = (track.w * anim_f).max(4.0);
    r.fill_rr_grad(Rect::new(track.x, track.y, fw, track.h), 4.0, 1.0);
    // Thumb knob.
    let kx = track.x + track.w * anim_f;
    let ky = track.y + track.h * 0.5;
    if h > 0.05 {
        r.fill_ellipse(kx, ky, 12.0, 12.0, col(theme::CORAL_PINK, 0.25 * h));
    }
    r.fill_ellipse(kx, ky, 7.5 + 1.2 * h, 7.5 + 1.2 * h, col(0xFFFFFF, 1.0));
    r.stroke_ellipse(kx, ky, 7.5 + 1.2 * h, 7.5 + 1.2 * h, 1.8, col(theme::MAGENTA, 0.90));

    changed
}

/// Horizontal segmented selector. Returns `Some(index)` when clicked.
pub fn segmented(
    r: &Res,
    anim: &mut Anim,
    inp: &Input,
    key: &str,
    rect: Rect,
    items: &[&str],
    selected: usize,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let rad = rect.h * 0.5;
    r.fill_rr(rect, rad, col(theme::BG0, 0.72));
    r.stroke_rr(rect, rad, 1.0, col(theme::PURPLE, 0.55));

    let seg_w = (rect.w - 6.0) / items.len() as f32;
    let pos = anim.to(id(key), selected as f32, 18.0);
    let thumb = Rect::new(rect.x + 3.0 + pos * seg_w, rect.y + 3.0, seg_w, rect.h - 6.0);
    r.fill_rr_grad(thumb, thumb.h * 0.5, 0.95);
    r.stroke_rr(thumb, thumb.h * 0.5, 0.8, col(theme::YELLOW, 0.42));

    let mut picked = None;
    for (i, &label) in items.iter().enumerate() {
        let cell = Rect::new(rect.x + 3.0 + i as f32 * seg_w, rect.y + 3.0, seg_w, rect.h - 6.0);
        let is_sel = i == selected;
        let hot = cell.contains(inp.mx, inp.my);
        r.text(
            label,
            cell,
            Font::text(12.0, if is_sel { 700 } else { 600 }),
            col(if is_sel || hot { theme::TEXT } else { theme::MUTED }, 1.0),
            Align::Center,
        );
        if hot && inp.pressed {
            picked = Some(i);
        }
    }
    picked
}

/// Floating tooltip drawn last on top of all cards.
pub fn draw_tooltip(r: &Res, inp: &Input, win_w: f32, win_h: f32) {
    let Some((anchor, ref text)) = inp.tooltip else { return };
    let f = Font::text(11.5, 600);
    let (tw, _) = r.measure(text, f);
    let w = (tw + 20.0).min(360.0);
    let h = 28.0;
    let mut x = anchor.center().0 - w * 0.5;
    let mut y = anchor.y - h - 8.0;
    if y < 10.0 {
        y = anchor.bottom() + 8.0;
    }
    if x < 10.0 {
        x = 10.0;
    }
    if x + w > win_w - 10.0 {
        x = win_w - w - 10.0;
    }
    if y + h > win_h - 10.0 {
        y = anchor.y - h - 8.0;
    }
    let rect = Rect::new(x, y, w, h);
    r.fill_rr(rect, 10.0, col(0x0D051A, 0.96));
    r.stroke_rr(rect, 10.0, 1.1, col(theme::MAGENTA, 0.80));
    r.text(text, rect, f, col(theme::TEXT, 1.0), Align::Center);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_end_frame_clears_transient_events() {
        let mut inp = Input { pressed: true, released: true, wheel: 120.0, down: true, ..Default::default() };
        inp.end_frame();
        assert!(!inp.pressed && !inp.released && inp.wheel == 0.0 && inp.down);
    }
}
