//! Minimalist, native-feeling desktop widgets drawn through `ui::gfx::Res`.
//! Restrained neutral surfaces with crisp hairline borders; gradient reserved for primary CTA.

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

/// Calm matte panel with 1px hairline border.
pub fn panel(r: &Res, rect: Rect) -> Rect {
    r.fill_rr(rect, 12.0, col(theme::SURFACE, 0.98));
    r.stroke_rr(rect, 12.0, 1.0, col(theme::BORDER, 0.08));
    rect
}

/// Primary hero CTA ("JOGAR") — the single warm Vice City gradient focal button.
pub fn cta_play(r: &Res, anim: &mut Anim, inp: &Input, rect: Rect, label: &str) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let down = hot && inp.down;
    let h = anim.to(id("cta_play"), if hot { 1.0 } else { 0.0 }, 16.0);
    let drect = rect.offset(0.0, if down { 1.0 } else { 0.0 });
    let rad = 9.0;

    if let Some(glow) = r.glow.borrow().as_ref() {
        let g = Rect::new(drect.x - 32.0, drect.y - 22.0, drect.w + 64.0, drect.h + 44.0);
        r.bitmap(glow, g, 0.42 + 0.25 * h);
    }

    r.fill_rr_grad(drect, rad, if down { 0.90 } else { 0.96 + 0.04 * h });
    r.stroke_rr(drect, rad, 1.0, col(theme::BORDER, 0.18 + 0.16 * h));
    r.text(label, drect, Font::text(14.5, 700), col(0xFFFFFF, 1.0), Align::Center);
    hot && inp.pressed
}

/// Clean neutral secondary button (dark elevated surface + subtle hairline).
pub fn secondary_btn(r: &Res, anim: &mut Anim, inp: &Input, key: &str, rect: Rect, label: &str) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let down = hot && inp.down;
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 16.0);
    let drect = rect.offset(0.0, if down { 1.0 } else { 0.0 });
    let rad = 8.0;

    r.fill_rr(drect, rad, col(theme::SURFACE_2, 0.92));
    if h > 0.01 {
        r.fill_rr(drect, rad, col(theme::BORDER, 0.05 * h));
    }
    r.stroke_rr(drect, rad, 1.0, col(theme::BORDER, 0.12 + 0.12 * h));
    r.text(
        label,
        drect,
        Font::text(12.5, 600),
        col(if hot { 0xFFFFFF } else { theme::TEXT }, 0.96),
        Align::Center,
    );
    hot && inp.pressed
}

/// Compact accented action button (solid coral accent, e.g. "Salvar").
pub fn accent_btn(r: &Res, anim: &mut Anim, inp: &Input, key: &str, rect: Rect, label: &str) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let down = hot && inp.down;
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 16.0);
    let drect = rect.offset(0.0, if down { 1.0 } else { 0.0 });
    let rad = 8.0;

    r.fill_rr(drect, rad, col(theme::CORAL_PINK, if down { 0.84 } else { 0.90 + 0.10 * h }));
    r.stroke_rr(drect, rad, 1.0, col(theme::BORDER, 0.16 * h));
    r.text(label, drect, Font::text(12.5, 700), col(0xFFFFFF, 1.0), Align::Center);
    hot && inp.pressed
}

/// Quiet translucent button intended for overlaying on cover art or inline toolbars.
pub fn subtle_btn(r: &Res, anim: &mut Anim, inp: &Input, key: &str, rect: Rect, label: &str) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 16.0);
    let rad = 8.0;
    r.fill_rr(rect, rad, col(theme::BG0, 0.62));
    if h > 0.01 {
        r.fill_rr(rect, rad, col(theme::BORDER, 0.08 * h));
    }
    r.stroke_rr(rect, rad, 1.0, col(theme::BORDER, 0.14 + 0.14 * h));
    r.text(label, rect, Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Center);
    hot && inp.pressed
}

/// Borderless native-style window caption button (`—`, `×`).
pub fn win_btn(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    key: &str,
    rect: Rect,
    glyph: &str,
    danger: bool,
    tooltip: &str,
) -> bool {
    let hot = rect.contains(inp.mx, inp.my);
    let h = anim.to(id(key), if hot { 1.0 } else { 0.0 }, 18.0);
    if h > 0.01 {
        let fill = if danger { col(theme::ERR, 0.78 * h) } else { col(theme::BORDER, 0.10 * h) };
        r.fill_rr(rect, 6.0, fill);
    }
    let ic = if hot { 0xFFFFFF } else { theme::MUTED };
    r.text(glyph, rect, Font::icon(11.0), col(ic, 1.0), Align::Center);
    if hot && !tooltip.is_empty() {
        inp.set_tooltip(rect, tooltip);
    }
    hot && inp.pressed
}

/// Interactive toggle switch row with optional quiet live-update dot (`live`).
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
    let t = anim.to(tid, if value { 1.0 } else { 0.0 }, 18.0);
    let h = anim.to(tid ^ 0x55aa, if hot { 1.0 } else { 0.0 }, 16.0);

    if h > 0.02 {
        r.fill_rr(rect, 8.0, col(theme::BORDER, 0.04 * h));
    }

    let text_w = rect.w - 60.0;
    let title_r = Rect::new(rect.x + 8.0, rect.y + 5.0, text_w, 19.0);
    r.text_ellipsis(title, title_r, Font::text(12.5, 600), col(theme::TEXT, 0.98), Align::Left);
    if live {
        let (tw, _) = r.measure(title, Font::text(12.5, 600));
        let dx = (rect.x + 15.0 + tw).min(rect.right() - 56.0);
        r.fill_ellipse(dx, rect.y + 14.5, 2.8, 2.8, col(theme::CORAL_PINK, 0.92));
    }
    r.text_ellipsis(
        subtitle,
        Rect::new(rect.x + 8.0, rect.y + 24.0, text_w, 17.0),
        Font::text(11.0, 400),
        col(theme::MUTED, 0.88),
        Align::Left,
    );

    let sw = Rect::new(rect.right() - 44.0, rect.y + (rect.h - 20.0) * 0.5, 36.0, 20.0);
    r.fill_rr(sw, 10.0, col(theme::BG0, 0.92));
    r.stroke_rr(sw, 10.0, 1.0, col(theme::BORDER, 0.14));
    if t > 0.02 {
        r.fill_rr(sw, 10.0, col(theme::CORAL_PINK, 0.92 * t));
    }
    let kx = sw.x + 10.0 + t * 16.0;
    let ky = sw.y + 10.0;
    r.fill_ellipse(kx, ky, 7.0, 7.0, col(if value { 0xFFFFFF } else { theme::MUTED }, 1.0));

    hot && inp.pressed
}

/// Interactive slider row with thin track and clean single-color accent fill.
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
    let track = Rect::new(rect.x + 4.0, rect.y + 30.0, rect.w - 8.0, 4.0);
    let grab = Rect::new(track.x - 8.0, track.y - 10.0, track.w + 16.0, 24.0);
    let hot = grab.contains(inp.mx, inp.my) || rect.contains(inp.mx, inp.my);

    let mut changed = None;
    if inp.pressed && grab.contains(inp.mx, inp.my) {
        inp.active_slider = Some(sid);
    }
    if inp.active_slider == Some(sid) {
        if inp.down {
            let f = ((inp.mx - track.x) / track.w).clamp(0.0, 1.0);
            changed = Some(range.0 + f * (range.1 - range.0));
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

    r.text(title, Rect::new(rect.x + 4.0, rect.y + 2.0, rect.w - 84.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Left);
    if live {
        let (tw, _) = r.measure(title, Font::text(12.5, 600));
        r.fill_ellipse(rect.x + 12.0 + tw, rect.y + 12.0, 2.8, 2.8, col(theme::CORAL_PINK, 0.92));
    }
    r.text(
        value_text,
        Rect::new(rect.right() - 72.0, rect.y + 2.0, 68.0, 20.0),
        Font::text(12.5, 600),
        col(theme::TEXT, 0.92),
        Align::Right,
    );

    // Track + clean single-color fill.
    r.fill_rr(track, 2.0, col(theme::BG0, 0.95));
    r.stroke_rr(track, 2.0, 0.8, col(theme::BORDER, 0.10));
    let fw = (track.w * anim_f).max(3.0);
    r.fill_rr(Rect::new(track.x, track.y, fw, track.h), 2.0, col(theme::CORAL_PINK, 0.95));

    let kx = track.x + track.w * anim_f;
    let ky = track.y + track.h * 0.5;
    let kr = 6.0 + 1.0 * h;
    r.fill_ellipse(kx, ky, kr, kr, col(0xFFFFFF, 1.0));
    r.stroke_ellipse(kx, ky, kr, kr, 1.2, col(theme::CORAL_PINK, 0.85));

    changed
}

/// Clean native segmented control (neutral inset track + elevated crisp active cell).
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
    r.fill_rr(rect, 8.0, col(theme::BG0, 0.92));
    r.stroke_rr(rect, 8.0, 1.0, col(theme::BORDER, 0.09));

    let pad = 3.0;
    let seg_w = (rect.w - pad * 2.0) / items.len() as f32;
    let pos = anim.to(id(key), selected as f32, 20.0);
    let thumb = Rect::new(rect.x + pad + pos * seg_w, rect.y + pad, seg_w, rect.h - pad * 2.0);
    r.fill_rr(thumb, 6.0, col(0x282238, 1.0));
    r.stroke_rr(thumb, 6.0, 1.0, col(theme::CORAL_PINK, 0.52));

    let mut picked = None;
    for (i, &label) in items.iter().enumerate() {
        let cell = Rect::new(rect.x + pad + i as f32 * seg_w, rect.y + pad, seg_w, rect.h - pad * 2.0);
        let is_sel = i == selected;
        let hot = cell.contains(inp.mx, inp.my);
        r.text(
            label,
            cell,
            Font::text(12.0, if is_sel { 600 } else { 400 }),
            col(if is_sel { 0xFFFFFF } else if hot { theme::TEXT } else { theme::MUTED }, 1.0),
            Align::Center,
        );
        if hot && inp.pressed {
            picked = Some(i);
        }
    }
    picked
}

/// Floating tooltip drawn last on top of all panels.
pub fn draw_tooltip(r: &Res, inp: &Input, win_w: f32, win_h: f32) {
    let Some((anchor, ref text)) = inp.tooltip else { return };
    let f = Font::text(11.0, 600);
    let (tw, _) = r.measure(text, f);
    let w = (tw + 18.0).min(340.0);
    let h = 26.0;
    let mut x = anchor.center().0 - w * 0.5;
    let mut y = anchor.y - h - 6.0;
    if y < 8.0 {
        y = anchor.bottom() + 6.0;
    }
    x = x.clamp(8.0, (win_w - w - 8.0).max(8.0));
    if y + h > win_h - 8.0 {
        y = anchor.y - h - 6.0;
    }
    let rect = Rect::new(x, y, w, h);
    r.fill_rr(rect, 6.0, col(0x0B0911, 0.96));
    r.stroke_rr(rect, 6.0, 1.0, col(theme::BORDER, 0.16));
    r.text(text, rect, f, col(theme::TEXT, 0.96), Align::Center);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_end_frame_clears_edges() {
        let mut i = Input { pressed: true, released: true, wheel: 120.0, down: true, ..Default::default() };
        i.end_frame();
        assert!(!i.pressed && !i.released && i.wheel == 0.0 && i.down);
    }
}
