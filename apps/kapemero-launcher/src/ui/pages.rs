//! Bento Grid layout, navigation shell, and all four tabs (Jogar, Gráficos, Hardware, Logs).

use super::anim::{Anim, id, pulse};
use super::banner::{self, BANNER_H, BANNER_W, WIN_H, WIN_W};
use super::gfx::{Align, Font, Rect, Res, col};
use super::theme;
use super::widgets::{self, Input};
use crate::bench::Summary;
use crate::config::{
    AMBIENT_RANGE, FG_FLOW_LABELS, FG_LABELS, FLOOR_RANGE, LOCKED_FLAGS, LauncherConfig,
    MIPS_MAX_UI, Profile, RESOLUTIONS, RiskLevel, SCALE_RANGE, SHARPEN_RANGE,
};
use crate::health::Health;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Play,
    Graphics,
    Hardware,
    Logs,
}

impl Tab {
    pub const ALL: [(Tab, &str, &str); 4] = [
        (Tab::Play, "\u{E80F}", "Jogar"),
        (Tab::Graphics, "\u{E790}", "Gráficos"),
        (Tab::Hardware, "\u{E7F4}", "Hardware"),
        (Tab::Logs, "\u{E8A5}", "Logs"),
    ];
    pub fn idx(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GraphicsMode {
    Quick,
    Advanced,
}

pub enum Action {
    Play,
    Benchmark,
    Save,
    ApplyLive,
    OpenLogs,
    OpenSkip,
    OpenShaders,
    OpenStreamCache,
    RescanCaches,
    RefreshReport,
    OpenLatestReport,
    BrowseGame,
    BrowseVictory,
    Minimize,
    Close,
}

pub struct UiState {
    pub tab: Tab,
    pub gfx_mode: GraphicsMode,
    pub search: String,
    pub search_focused: bool,
    pub scroll: f32,
    pub game_running: bool,
    pub status: String,
    pub status_warn: bool,
    pub report_path: String,
    pub report_full_path: Option<std::path::PathBuf>,
    pub report_text: String,
    pub report_summary: Summary,
    pub version_label: String,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            tab: Tab::Play,
            gfx_mode: GraphicsMode::Quick,
            search: String::new(),
            search_focused: false,
            scroll: 0.0,
            game_running: false,
            status: "Pronto. Invariantes RX 580 e Sandy Bridge travados com segurança.".into(),
            status_warn: false,
            report_path: String::new(),
            report_full_path: None,
            report_text: "Nenhum relatório de benchmark encontrado ainda.\nClique em \"Benchmark\" na aba Jogar ou Logs para medir FPS e GPU ms.".into(),
            report_summary: Summary::default(),
            version_label: "v0.1.0".into(),
        }
    }
}

impl UiState {
    pub fn set_status(&mut self, msg: impl Into<String>, warn: bool) {
        self.status = msg.into();
        self.status_warn = warn;
    }

    pub fn switch_tab(&mut self, tab: Tab, anim: &mut Anim) {
        if self.tab != tab {
            self.tab = tab;
            self.scroll = 0.0;
            anim.set(id("page_enter"), 0.0);
        }
    }
}

pub const SEARCH_RECT: Rect = Rect::new(306.0, 23.0, 316.0, 40.0);
pub const TITLE_DRAG_ZONE: Rect = Rect::new(98.0, 0.0, 1080.0, 74.0);

fn matches_query(query: &str, hay: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || hay.to_lowercase().contains(&q)
}

fn short_cpu(full: &str) -> String {
    if full.is_empty() {
        return "Detectando...".into();
    }
    full.replace("Intel(R) Core(TM) ", "")
        .replace("(R)", "")
        .replace("CPU @ ", "")
        .replace("  ", " ")
        .trim()
        .to_owned()
}

fn short_gpu(full: &str) -> String {
    if full.is_empty() {
        return "Detectando...".into();
    }
    full.replace("AMD ", "").replace("Radeon ", "").replace("Series", "").trim().to_owned()
}

pub fn render_app(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    cfg: &mut LauncherConfig,
    health: &Health,
    actions: &mut Vec<Action>,
) {
    // 1. Pre-rendered ambient Vice City background.
    r.reset_transform();
    banner::draw_cached(r, &r.bg, Rect::new(0.0, 0.0, WIN_W, WIN_H), 1.0, false);

    // Subtle outer window rim.
    r.stroke_rr(Rect::new(0.5, 0.5, WIN_W - 1.0, WIN_H - 1.0), 18.0, 1.0, col(theme::PURPLE, 0.45));

    // 2. Floating pill sidebar (left).
    draw_sidebar(r, anim, inp, ui, health);

    // 3. Clean top bar (brand, search pill, Quick/Advanced filter pills, status chip, window buttons).
    draw_topbar(r, anim, inp, ui, health, actions);

    // 4. Page transition (opacity + subtle Y slide, GPU-light).
    let enter = anim.to(id("page_enter"), 1.0, 14.0);
    r.set_alpha(enter.clamp(0.0, 1.0));
    r.translate(0.0, (1.0 - enter) * 12.0);

    match ui.tab {
        Tab::Play => draw_play_page(r, anim, inp, ui, cfg, health, actions),
        Tab::Graphics => draw_graphics_page(r, anim, inp, ui, cfg, actions),
        Tab::Hardware => draw_hardware_page(r, anim, inp, ui, cfg, health, actions),
        Tab::Logs => draw_logs_page(r, anim, inp, ui, actions),
    }

    r.reset_transform();
    r.set_alpha(1.0);

    // 5. Floating tooltip on top of everything.
    widgets::draw_tooltip(r, inp, WIN_W, WIN_H);
}

fn draw_sidebar(r: &Res, anim: &mut Anim, inp: &mut Input, ui: &mut UiState, health: &Health) {
    let sb = Rect::new(18.0, 18.0, 74.0, WIN_H - 36.0);
    r.fill_rr(sb, 34.0, col(theme::CARD_BASE, 0.90));
    r.fill_rr(sb, 34.0, col(theme::VIOLET, 0.30));
    r.stroke_rr(sb, 34.0, 1.0, col(theme::PURPLE, 0.58));

    // Top brand emblem circle.
    let top_cx = sb.center().0;
    r.fill_rr_grad(Rect::new(top_cx - 21.0, sb.y + 18.0, 42.0, 42.0), 21.0, 1.0);
    r.stroke_rr(Rect::new(top_cx - 21.0, sb.y + 18.0, 42.0, 42.0), 21.0, 1.0, col(theme::YELLOW, 0.45));
    r.text(
        "K",
        Rect::new(top_cx - 21.0, sb.y + 18.0, 42.0, 42.0),
        Font::text(18.0, 700),
        col(0xFFFFFF, 1.0),
        Align::Center,
    );

    // Sliding active indicator behind the selected nav item.
    let active_idx = anim.to(id("nav_active"), ui.tab.idx() as f32, 16.0);
    let nav_y0 = sb.y + 128.0;
    let nav_step = 78.0;
    let iy = nav_y0 + active_idx * nav_step;
    let ind = Rect::new(sb.x + 11.0, iy, 52.0, 52.0);
    r.fill_rr(ind, 18.0, col(theme::MAGENTA, 0.26));
    r.stroke_rr_grad(ind, 18.0, 1.35, 0.95);
    // Tiny left magenta bar.
    r.fill_rr(Rect::new(sb.x + 3.0, iy + 14.0, 3.5, 24.0), 2.0, col(theme::CORAL_PINK, 0.95));

    for (i, &(tab, glyph, label)) in Tab::ALL.iter().enumerate() {
        let y = nav_y0 + i as f32 * nav_step;
        let btn = Rect::new(sb.x + 8.0, y, 58.0, 68.0);
        let icon_r = Rect::new(sb.x + 11.0, y, 52.0, 52.0);
        let active = ui.tab == tab;
        let hot = btn.contains(inp.mx, inp.my);
        let h = anim.to(id(&format!("nav_h_{i}")), if hot { 1.0 } else { 0.0 }, 15.0);

        if hot && !active {
            r.fill_rr(icon_r, 18.0, col(theme::VIOLET, 0.42 * h));
            r.stroke_rr(icon_r, 18.0, 1.0, col(theme::MAGENTA, 0.45 * h));
        }
        let fg = if active {
            theme::TEXT
        } else if hot {
            theme::TEXT
        } else {
            theme::MUTED
        };
        r.text(glyph, icon_r, Font::icon(20.0), col(fg, 1.0), Align::Center);
        r.text(
            label,
            Rect::new(sb.x + 2.0, y + 51.0, sb.w - 4.0, 16.0),
            Font::text(10.0, if active { 700 } else { 600 }),
            col(if active { theme::CORAL_PINK } else { fg }, 0.95),
            Align::Center,
        );
        if hot && inp.pressed {
            ui.switch_tab(tab, anim);
        }
    }

    // Footer avatar + version + health dot.
    let av = Rect::new(top_cx - 18.0, sb.bottom() - 68.0, 36.0, 36.0);
    r.fill_rr(av, 18.0, col(theme::VIOLET, 0.65));
    r.stroke_rr(av, 18.0, 1.2, col(theme::MAGENTA, 0.80));
    r.text("RX", av, Font::text(11.0, 700), col(theme::TEXT, 1.0), Align::Center);

    let dot_col = if ui.game_running {
        theme::MAGENTA
    } else if health.admin || !health.agility_ok || !health.game_ok {
        theme::WARN
    } else {
        theme::OK
    };
    r.fill_ellipse(av.right() - 4.0, av.bottom() - 4.0, 5.5, 5.5, col(theme::CARD_BASE, 1.0));
    r.fill_ellipse(av.right() - 4.0, av.bottom() - 4.0, 4.0, 4.0, col(dot_col, 1.0));

    r.text(
        &ui.version_label,
        Rect::new(sb.x + 2.0, sb.bottom() - 28.0, sb.w - 4.0, 16.0),
        Font::text(9.5, 600),
        col(theme::MUTED, 0.85),
        Align::Center,
    );
}

fn draw_topbar(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    health: &Health,
    actions: &mut Vec<Action>,
) {
    // Brand label.
    r.text(
        "KAPEMERO",
        Rect::new(112.0, 21.0, 118.0, 24.0),
        Font::text(17.0, 700),
        col(theme::TEXT, 1.0),
        Align::Left,
    );
    r.text(
        "LEGACY EDITION",
        Rect::new(112.0, 42.0, 140.0, 16.0),
        Font::text(9.5, 700),
        col(theme::CORAL_PINK, 0.92),
        Align::Left,
    );

    // Search pill.
    let sr = SEARCH_RECT;
    let s_hot = sr.contains(inp.mx, inp.my);
    let focus_a = anim.to(id("search_focus"), if ui.search_focused || s_hot { 1.0 } else { 0.0 }, 15.0);
    r.fill_rr(sr, 20.0, col(theme::CARD_BASE, 0.86));
    r.fill_rr(sr, 20.0, col(theme::VIOLET, 0.25 + 0.12 * focus_a));
    r.stroke_rr(
        sr,
        20.0,
        1.0 + 0.3 * focus_a,
        col(if ui.search_focused { theme::MAGENTA } else { theme::PURPLE }, 0.52 + 0.40 * focus_a),
    );
    r.text("\u{E721}", Rect::new(sr.x + 12.0, sr.y, 24.0, sr.h), Font::icon(14.0), col(theme::MUTED, 0.95), Align::Center);

    let clear_r = Rect::new(sr.right() - 32.0, sr.y + 6.0, 26.0, 28.0);
    let text_r = Rect::new(sr.x + 38.0, sr.y, sr.w - 72.0, sr.h);
    if ui.search.is_empty() {
        let placeholder = if ui.search_focused { "Digite para filtrar (ex: sombras, ambient)..." } else { "Buscar opção ou flag..." };
        r.text_ellipsis(placeholder, text_r, Font::text(12.0, 400), col(theme::MUTED, 0.72), Align::Left);
    } else {
        r.text_ellipsis(&ui.search, text_r, Font::text(12.5, 600), col(theme::TEXT, 1.0), Align::Left);
        if clear_r.contains(inp.mx, inp.my) {
            r.fill_ellipse(clear_r.center().0, clear_r.center().1, 10.0, 10.0, col(theme::MAGENTA, 0.30));
            if inp.pressed {
                ui.search.clear();
            }
        }
        r.text("\u{E711}", clear_r, Font::icon(10.0), col(theme::MUTED, 1.0), Align::Center);
    }
    if inp.pressed {
        ui.search_focused = sr.contains(inp.mx, inp.my) && !(clear_r.contains(inp.mx, inp.my) && !ui.search.is_empty());
    }

    // Filter pills matching reference ("Popular" / "Following").
    let p_quick = Rect::new(638.0, 24.0, 146.0, 38.0);
    let p_adv = Rect::new(794.0, 24.0, 112.0, 38.0);
    let q_active = ui.gfx_mode == GraphicsMode::Quick && (ui.tab == Tab::Graphics || ui.tab == Tab::Play);
    let a_active = ui.gfx_mode == GraphicsMode::Advanced && ui.tab == Tab::Graphics;
    if widgets::pill_button(r, anim, inp, "top_quick", p_quick, "Presets Rápidos", q_active) {
        ui.gfx_mode = GraphicsMode::Quick;
        ui.switch_tab(Tab::Graphics, anim);
    }
    if widgets::pill_button(r, anim, inp, "top_adv", p_adv, "Avançado", a_active) {
        ui.gfx_mode = GraphicsMode::Advanced;
        ui.switch_tab(Tab::Graphics, anim);
    }

    // Compact status chip.
    let (chip_txt, chip_fg) = if health.admin {
        ("ADMIN · Alerta DxCache", theme::CORAL_PINK)
    } else if !health.agility_ok {
        ("D3D12Core Ausente", theme::ERR)
    } else if !health.game_ok {
        ("Jogo não localizado", theme::WARN)
    } else {
        ("Sessão Normal · OK", theme::OK)
    };
    let st_r = Rect::new(974.0, 27.0, 186.0, 32.0);
    r.fill_rr(st_r, 16.0, col(theme::CARD_BASE, 0.80));
    r.stroke_rr(st_r, 16.0, 0.9, col(chip_fg, 0.50));
    r.fill_ellipse(st_r.x + 15.0, st_r.center().1, 4.0, 4.0, col(chip_fg, 1.0));
    r.text(
        chip_txt,
        Rect::new(st_r.x + 24.0, st_r.y, st_r.w - 30.0, st_r.h),
        Font::text(11.0, 600),
        col(chip_fg, 0.98),
        Align::Left,
    );

    // Window minimize / close buttons.
    if widgets::icon_btn(r, anim, inp, "win_min", Rect::new(1174.0, 25.0, 38.0, 36.0), "\u{E921}", false, theme::MAGENTA, "Minimizar") {
        actions.push(Action::Minimize);
    }
    if widgets::icon_btn(r, anim, inp, "win_close", Rect::new(1220.0, 25.0, 38.0, 36.0), "\u{E8BB}", false, theme::CORAL_PINK, "Fechar") {
        actions.push(Action::Close);
    }
}

fn draw_play_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    cfg: &mut LauncherConfig,
    health: &Health,
    actions: &mut Vec<Action>,
) {
    // --- Main Hero Card (Left/Center) ---
    let hero = widgets::card(r, anim, inp, "hero_card", Rect::new(110.0, 86.0, 712.0, 514.0), 28.0, false);
    let ban_r = Rect::new(hero.x + 12.0, hero.y + 12.0, BANNER_W, BANNER_H);
    banner::draw_cached_rounded(r, &r.banner, ban_r, 20.0, 1.0);
    // Crisp banner border.
    r.stroke_rr(ban_r, 20.0, 1.0, col(theme::MAGENTA, 0.35));

    // Top-left subtle badge over banner.
    let bw = widgets::badge(r, ban_r.x + 16.0, ban_r.y + 16.0, "GRAND THEFT AUTO VI  ·  SERIES S LEGACY", theme::TEXT, theme::BG0);
    widgets::badge(r, ban_r.x + 24.0 + bw, ban_r.y + 16.0, if cfg.mesh_vs { "MESH-VS ON" } else { "MESH-VS OFF" }, theme::YELLOW, theme::VIOLET);

    // Hero copy inside bottom of banner card.
    r.text(
        "Vice City · Otimização Legacy",
        Rect::new(hero.x + 26.0, ban_r.bottom() - 62.0, 520.0, 30.0),
        Font::text(24.0, 700),
        col(theme::TEXT, 1.0),
        Align::Left,
    );
    r.text(
        &format!("Preset ativo: {}  ·  ScreenProbes & Clear preservados", cfg.profile_label()),
        Rect::new(hero.x + 26.0, ban_r.bottom() - 32.0, 560.0, 22.0),
        Font::text(12.5, 600),
        col(theme::MUTED, 0.96),
        Align::Left,
    );

    // Chips row below banner.
    let cy = ban_r.bottom() + 18.0;
    if widgets::chip(r, anim, inp, "chip_res", Rect::new(hero.x + 24.0, cy, 108.0, 30.0), cfg.output(), theme::PURPLE) {
        cfg.resolution_idx = (cfg.resolution_idx + 1) % RESOLUTIONS.len();
    }
    if widgets::chip(r, anim, inp, "chip_scale", Rect::new(hero.x + 140.0, cy, 122.0, 30.0), &format!("Escala {:.2}", cfg.render_scale), theme::CORAL_PINK) {
        ui.switch_tab(Tab::Graphics, anim);
    }
    if widgets::chip(
        r,
        anim,
        inp,
        "chip_fg",
        Rect::new(hero.x + 270.0, cy, 124.0, 30.0),
        &format!("FrameGen {}", cfg.fg_label()),
        if cfg.fg_mode_idx > 0 { theme::YELLOW } else { theme::PURPLE },
    ) {
        cfg.fg_mode_idx = (cfg.fg_mode_idx + 1) % FG_LABELS.len();
        actions.push(Action::ApplyLive);
    }
    if widgets::chip(
        r,
        anim,
        inp,
        "chip_mips",
        Rect::new(hero.x + 402.0, cy, 106.0, 30.0),
        &format!("Mips drop {}", cfg.drop_mips),
        if cfg.drop_mips == 0 { theme::WARN } else { theme::PURPLE },
    ) {
        ui.switch_tab(Tab::Graphics, anim);
    }

    // Gentle status/risk line above CTA.
    let risks = cfg.risks();
    let (line_txt, line_col) = if let Some(w) = risks.iter().find(|k| k.level == RiskLevel::Warn) {
        (format!("⚠ {}", w.text), theme::WARN)
    } else {
        (ui.status.clone(), if ui.status_warn { theme::WARN } else { theme::MUTED })
    };
    r.text_ellipsis(
        &line_txt,
        Rect::new(hero.x + 26.0, cy + 44.0, hero.w - 52.0, 22.0),
        Font::text(12.0, 400),
        col(line_col, 0.96),
        Align::Left,
    );

    // Primary CTA ("JOGAR") with pulsing pre-rendered radial glow + Benchmark pill.
    let glow_a = if ui.game_running {
        0.35
    } else {
        0.55 + 0.30 * pulse(anim.time(), 2.4)
    };
    let cta_y = hero.bottom() - 78.0;
    let cta_label = if ui.game_running { "\u{25CF}  EM EXECUÇÃO" } else { "\u{25B6}   JOGAR" };
    if widgets::cta_play(r, anim, inp, Rect::new(hero.x + 24.0, cta_y, 232.0, 54.0), cta_label, glow_a) {
        actions.push(Action::Play);
    }
    if widgets::secondary_btn(
        r,
        anim,
        inp,
        "btn_bench_hero",
        Rect::new(hero.x + 272.0, cta_y + 2.0, 156.0, 50.0),
        "Benchmark",
        theme::CORAL_PINK,
    ) {
        actions.push(Action::Benchmark);
    }
    if widgets::secondary_btn(
        r,
        anim,
        inp,
        "btn_live_hero",
        Rect::new(hero.x + 440.0, cta_y + 2.0, 150.0, 50.0),
        "Aplicar Ao Vivo",
        theme::MAGENTA,
    ) {
        actions.push(Action::ApplyLive);
    }
    // Hint next to buttons.
    r.text(
        "Pausa VFX\nao iniciar",
        Rect::new(hero.right() - 108.0, cta_y + 4.0, 88.0, 44.0),
        Font::text(10.5, 600),
        col(theme::MUTED, 0.72),
        Align::Right,
    );

    // --- Quick Profile Card (Bottom-Left) ---
    let prof_card = widgets::card(r, anim, inp, "prof_strip", Rect::new(110.0, 614.0, 712.0, 128.0), 24.0, false);
    r.text(
        "PERFIL RÁPIDO",
        Rect::new(prof_card.x + 22.0, prof_card.y + 14.0, 200.0, 20.0),
        Font::text(11.0, 700),
        col(theme::CORAL_PINK, 0.95),
        Align::Left,
    );
    let active_p = cfg.active_profile();
    let delta_hint = active_p.map_or("Personalizado", |p| p.blurb());
    r.text_ellipsis(
        delta_hint,
        Rect::new(prof_card.x + 150.0, prof_card.y + 14.0, prof_card.w - 172.0, 20.0),
        Font::text(11.5, 400),
        col(theme::MUTED, 0.90),
        Align::Right,
    );

    let gap = 12.0;
    let pw = (prof_card.w - 44.0 - gap * 3.0) / 4.0;
    for (i, p) in Profile::ALL.into_iter().enumerate() {
        let pr = Rect::new(prof_card.x + 22.0 + i as f32 * (pw + gap), prof_card.y + 44.0, pw, 66.0);
        let is_act = active_p == Some(p);
        let hot = pr.contains(inp.mx, inp.my);
        let h = anim.to(id(&format!("qp_{i}")), if hot { 1.0 } else { 0.0 }, 16.0);
        let dpr = pr.offset(0.0, -1.5 * h);
        r.fill_rr(dpr, 16.0, col(theme::BG0, 0.62));
        if is_act {
            r.fill_rr(dpr, 16.0, col(theme::MAGENTA, 0.22));
            r.stroke_rr_grad(dpr, 16.0, 1.35, 0.96);
        } else {
            r.fill_rr(dpr, 16.0, col(theme::VIOLET, 0.22 + 0.18 * h));
            r.stroke_rr(dpr, 16.0, 1.0, col(if h > 0.15 { theme::MAGENTA } else { theme::PURPLE }, 0.45 + 0.35 * h));
        }
        r.text(p.short(), Rect::new(dpr.x + 12.0, dpr.y + 11.0, dpr.w - 24.0, 22.0), Font::text(13.5, 700), col(theme::TEXT, 1.0), Align::Left);
        let (dg, dv) = p.delta();
        r.text(
            &format!("GPU {dg}  ·  VRAM {dv}"),
            Rect::new(dpr.x + 12.0, dpr.y + 36.0, dpr.w - 24.0, 18.0),
            Font::text(10.5, 600),
            col(if is_act { theme::YELLOW } else { theme::MUTED }, 0.92),
            Align::Left,
        );
        if hot && inp.pressed {
            cfg.apply_profile(p);
            ui.set_status(format!("Perfil '{}' aplicado.", p.name()), false);
        }
    }

    // --- Center Vertical Quick-Action Column ---
    let qx = 836.0;
    let qitems: [(&str, &str, &str, u32, fn(&mut UiState, &mut Anim, &mut Vec<Action>)); 6] = [
        ("qa_logs", "\u{E838}", "Abrir pasta de logs", theme::MAGENTA, |_, _, a| a.push(Action::OpenLogs)),
        ("qa_skip", "\u{E70F}", "Abrir skip.txt ao vivo", theme::CORAL_PINK, |_, _, a| a.push(Action::OpenSkip)),
        ("qa_cache", "\u{E72C}", "Reescanear caches SSD / shaders", theme::ORANGE, |_, _, a| a.push(Action::RescanCaches)),
        ("qa_gfx", "\u{E790}", "Gráficos & Aparência", theme::MAGENTA, |u, an, _| u.switch_tab(Tab::Graphics, an)),
        ("qa_hw", "\u{E7F4}", "Hardware & Travas de Segurança", theme::YELLOW, |u, an, _| u.switch_tab(Tab::Hardware, an)),
        ("qa_save", "\u{E74E}", "Salvar configuração agora", theme::OK, |_, _, a| a.push(Action::Save)),
    ];
    let q_total = qitems.len() as f32;
    let q_h = 58.0;
    let q_gap = (658.0 - q_total * q_h) / (q_total - 1.0);
    for (i, (key, glyph, tip, accent, cb)) in qitems.into_iter().enumerate() {
        let qr = Rect::new(qx, 86.0 + i as f32 * (q_h + q_gap), 62.0, q_h);
        if widgets::icon_btn(r, anim, inp, key, qr, glyph, false, accent, tip) {
            cb(ui, anim, actions);
        }
    }

    // --- Right Modular Cards ---
    let rx = 912.0;
    let rw = 350.0;

    // 1. Hardware Card.
    let hw_c = widgets::card(r, anim, inp, "rc_hw", Rect::new(rx, 86.0, rw, 198.0), 24.0, true);
    r.text("HARDWARE DETECTADO", Rect::new(hw_c.x + 20.0, hw_c.y + 16.0, 220.0, 18.0), Font::text(10.5, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
    r.text_ellipsis(&short_cpu(&health.cpu), Rect::new(hw_c.x + 20.0, hw_c.y + 42.0, rw - 40.0, 22.0), Font::text(13.5, 700), col(theme::TEXT, 1.0), Align::Left);
    r.text_ellipsis(
        &format!("{}  ·  {} MB VRAM", short_gpu(&health.gpu), health.vram_mb),
        Rect::new(hw_c.x + 20.0, hw_c.y + 68.0, rw - 40.0, 20.0),
        Font::text(12.5, 600),
        col(theme::YELLOW, 0.95),
        Align::Left,
    );
    r.text(
        &format!("RAM Total: {:.1} GB  ·  Alvo: Sandy Bridge + Polaris", health.ram_mb as f64 / 1024.0),
        Rect::new(hw_c.x + 20.0, hw_c.y + 92.0, rw - 40.0, 18.0),
        Font::text(11.0, 400),
        col(theme::MUTED, 0.92),
        Align::Left,
    );
    r.line(hw_c.x + 20.0, hw_c.y + 122.0, hw_c.right() - 20.0, hw_c.y + 122.0, 1.0, col(theme::PURPLE, 0.35));
    let agility_c = if health.agility_ok { theme::OK } else { theme::ERR };
    let game_c = if health.game_ok { theme::OK } else { theme::WARN };
    widgets::badge(r, hw_c.x + 20.0, hw_c.y + 138.0, if health.agility_ok { "D3D12Core ✔" } else { "D3D12Core ✕" }, agility_c, agility_c);
    widgets::badge(r, hw_c.x + 124.0, hw_c.y + 138.0, if health.game_ok { "GTA VI ✔" } else { "GTA VI ✕" }, game_c, game_c);
    widgets::badge(r, hw_c.x + 206.0, hw_c.y + 138.0, "Travas 5/5 OK", theme::CORAL_PINK, theme::VIOLET);
    r.text(
        "Use a aba Hardware para caminhos, caches e travas.",
        Rect::new(hw_c.x + 20.0, hw_c.y + 168.0, rw - 40.0, 18.0),
        Font::text(10.5, 400),
        col(theme::MUTED, 0.78),
        Align::Left,
    );

    // 2. Cache Card.
    let ca_c = widgets::card(r, anim, inp, "rc_cache", Rect::new(rx, 298.0, rw, 214.0), 24.0, true);
    r.text("CACHE & INTEGRIDADE", Rect::new(ca_c.x + 20.0, ca_c.y + 16.0, 220.0, 18.0), Font::text(10.5, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
    let scan_lbl = if health.scanned { "Atualizado" } else { "Lendo..." };
    r.text(scan_lbl, Rect::new(ca_c.right() - 100.0, ca_c.y + 16.0, 80.0, 18.0), Font::text(10.5, 600), col(theme::MUTED, 0.85), Align::Right);

    let cache_rows = [
        ("Shader Cache", format!("{:.0} MB ({} arq.)", health.shader_mb, health.shader_files), (health.shader_mb / 2500.0) as f32, health.shader_mb > 10.0),
        ("AMD DxCache", format!("{:.1} MB", health.dx_mb), (health.dx_mb / 64.0).min(1.0) as f32, !health.admin),
        ("SSD Stream Cache", format!("{:.1} GB", health.stream_gb), (health.stream_gb / 24.0).min(1.0) as f32, health.stream_ok),
    ];
    for (i, (label, val, frac, ok)) in cache_rows.into_iter().enumerate() {
        let ry = ca_c.y + 42.0 + i as f32 * 41.0;
        r.text(label, Rect::new(ca_c.x + 20.0, ry, 160.0, 18.0), Font::text(12.0, 600), col(theme::TEXT, 0.95), Align::Left);
        r.text(
            &format!("{val} {}", if ok { "✔" } else { "⚠" }),
            Rect::new(ca_c.x + 160.0, ry, rw - 180.0, 18.0),
            Font::text(11.5, 600),
            col(if ok { theme::OK } else { theme::WARN }, 0.95),
            Align::Right,
        );
        widgets::progress_bar(r, Rect::new(ca_c.x + 20.0, ry + 22.0, rw - 40.0, 6.0), frac, if ok { theme::CORAL_PINK } else { theme::WARN });
    }
    if widgets::secondary_btn(r, anim, inp, "btn_rescan_home", Rect::new(ca_c.x + 20.0, ca_c.bottom() - 40.0, 148.0, 28.0), "Verificar caches", theme::ORANGE) {
        actions.push(Action::RescanCaches);
    }

    // 3. Favorites & Live FrameGen Card.
    let fav_c = widgets::card(r, anim, inp, "rc_fav", Rect::new(rx, 526.0, rw, 216.0), 24.0, true);
    r.text("FRAMEGEN & FAVORITOS", Rect::new(fav_c.x + 20.0, fav_c.y + 15.0, 200.0, 18.0), Font::text(10.5, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
    widgets::badge(r, fav_c.right() - 78.0, fav_c.y + 14.0, "AO VIVO", theme::CORAL_PINK, theme::CORAL_PINK);

    if let Some(m) = widgets::segmented(r, anim, inp, "home_fg_seg", Rect::new(fav_c.x + 20.0, fav_c.y + 42.0, rw - 40.0, 34.0), &FG_LABELS, cfg.fg_mode_idx) {
        cfg.fg_mode_idx = m;
        actions.push(Action::ApplyLive);
    }

    let favs = [Profile::Equilibrado, Profile::Leve, Profile::MaxFps];
    for (i, p) in favs.into_iter().enumerate() {
        let fr = Rect::new(fav_c.x + 18.0, fav_c.y + 88.0 + i as f32 * 38.0, rw - 36.0, 32.0);
        let is_act = cfg.active_profile() == Some(p);
        let hot = fr.contains(inp.mx, inp.my);
        if hot || is_act {
            r.fill_rr(fr, 11.0, col(if is_act { theme::MAGENTA } else { theme::VIOLET }, if is_act { 0.24 } else { 0.34 }));
            r.stroke_rr(fr, 11.0, 0.9, col(if is_act { theme::CORAL_PINK } else { theme::PURPLE }, 0.65));
        }
        r.fill_ellipse(fr.x + 16.0, fr.center().1, 5.0, 5.0, col(if is_act { theme::YELLOW } else { theme::PURPLE }, 1.0));
        r.text(p.name(), Rect::new(fr.x + 30.0, fr.y, 195.0, fr.h), Font::text(12.0, 600), col(theme::TEXT, 0.96), Align::Left);
        r.text(p.delta().0, Rect::new(fr.right() - 74.0, fr.y, 64.0, fr.h), Font::text(11.0, 700), col(theme::YELLOW, 0.90), Align::Right);
        if hot && inp.pressed {
            cfg.apply_profile(p);
            ui.set_status(format!("Preset '{}' aplicado.", p.name()), false);
        }
    }
}

fn draw_graphics_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    cfg: &mut LauncherConfig,
    actions: &mut Vec<Action>,
) {
    let area = Rect::new(110.0, 86.0, 1152.0, 606.0);
    let mut y = area.y;

    // Risk / cache warning banner when applicable.
    let risks = cfg.risks();
    if !risks.is_empty() {
        let has_warn = risks.iter().any(|k| k.level == RiskLevel::Warn);
        let bc = if has_warn { theme::WARN } else { theme::CORAL_PINK };
        let banner_r = Rect::new(area.x, y, area.w, 40.0);
        r.fill_rr(banner_r, 14.0, col(bc, 0.14));
        r.stroke_rr(banner_r, 14.0, 1.0, col(bc, 0.58));
        let joined = risks.iter().map(|k| k.text.as_str()).collect::<Vec<_>>().join("   •   ");
        r.text_ellipsis(
            &format!("{}  {joined}", if has_warn { "⚠" } else { "ℹ" }),
            banner_r.inset(8.0),
            Font::text(11.8, 600),
            col(if has_warn { theme::YELLOW } else { theme::TEXT }, 0.98),
            Align::Left,
        );
        y += 52.0;
    }

    let q = ui.search.clone();
    if ui.gfx_mode == GraphicsMode::Quick {
        // Row of 4 Bento preset cards.
        let gap = 14.0;
        let pw = (area.w - gap * 3.0) / 4.0;
        let active_p = cfg.active_profile();
        if matches_query(&q, "preset perfil intacta equilibrado leve sombras nuvens maximo fps") {
            for (i, p) in Profile::ALL.into_iter().enumerate() {
                let pr = Rect::new(area.x + i as f32 * (pw + gap), y, pw, 98.0);
                let dpr = widgets::card(r, anim, inp, &format!("g_prof_{i}"), pr, 20.0, true);
                let is_act = active_p == Some(p);
                if is_act {
                    r.stroke_rr_grad(dpr, 20.0, 1.5, 1.0);
                    widgets::badge(r, dpr.right() - 62.0, dpr.y + 12.0, "ATIVO", theme::YELLOW, theme::MAGENTA);
                }
                r.text(p.name(), Rect::new(dpr.x + 16.0, dpr.y + 12.0, dpr.w - 84.0, 22.0), Font::text(13.5, 700), col(theme::TEXT, 1.0), Align::Left);
                r.paragraph(p.blurb(), Rect::new(dpr.x + 16.0, dpr.y + 38.0, dpr.w - 32.0, 34.0), Font::text(10.8, 400), col(theme::MUTED, 0.92));
                let (dg, dv) = p.delta();
                r.text(&format!("GPU {dg}  ·  VRAM {dv}"), Rect::new(dpr.x + 16.0, dpr.bottom() - 24.0, dpr.w - 32.0, 18.0), Font::text(10.5, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
                if pr.contains(inp.mx, inp.my) && inp.pressed {
                    cfg.apply_profile(p);
                    ui.set_status(format!("Preset '{}' aplicado.", p.name()), false);
                }
            }
            y += 112.0;
        }

        // 2x2 Bento control cards.
        let cw = (area.w - 14.0) * 0.5;
        let ch = (area.bottom() - y - 14.0).max(200.0) * 0.5;

        // Card 1: Nitidez & Resolução.
        let c1 = widgets::card(r, anim, inp, "gfx_res", Rect::new(area.x, y, cw, ch), 24.0, false);
        r.text("NITIDEZ & RESOLUÇÃO", Rect::new(c1.x + 20.0, c1.y + 14.0, 300.0, 20.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
        let mut cy = c1.y + 42.0;
        if matches_query(&q, "resolucao output 720p 900p 1080p") {
            r.text("Resolução de Saída", Rect::new(c1.x + 20.0, cy + 4.0, 180.0, 22.0), Font::text(12.5, 600), col(theme::TEXT, 1.0), Align::Left);
            if let Some(i) = widgets::segmented(r, anim, inp, "seg_res", Rect::new(c1.right() - 310.0, cy, 290.0, 32.0), &RESOLUTIONS, cfg.resolution_idx) {
                cfg.resolution_idx = i;
            }
            cy += 42.0;
        }
        if matches_query(&q, "escala render scale victory_render_scale resolucao interna") {
            if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_scale", Rect::new(c1.x + 12.0, cy, c1.w - 24.0, 48.0), "Escala de Renderização", &format!("{:.2}x", cfg.render_scale), false, cfg.render_scale, SCALE_RANGE) {
                cfg.render_scale = (nv * 100.0).round() / 100.0;
            }
            cy += 52.0;
        }
        if matches_query(&q, "nitidez sharpen victory_sharpen")
            && let Some(nv) = widgets::slider_row(r, anim, inp, "sl_sharp", Rect::new(c1.x + 12.0, cy, c1.w - 24.0, 48.0), "Nitidez (Sharpen)", &format!("{:.2}", cfg.sharpen), true, cfg.sharpen, SHARPEN_RANGE)
        {
            cfg.sharpen = (nv * 100.0).round() / 100.0;
        }

        // Card 2: Iluminação & Aparência (No-RT).
        let c2 = widgets::card(r, anim, inp, "gfx_light", Rect::new(area.x + cw + 14.0, y, cw, ch), 24.0, false);
        r.text("ILUMINAÇÃO & APARÊNCIA (NO-RT)", Rect::new(c2.x + 20.0, c2.y + 14.0, 340.0, 20.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
        let mut ly = c2.y + 42.0;
        if matches_query(&q, "luz ambiente ambient victory_ambient iluminacao") {
            if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_amb", Rect::new(c2.x + 12.0, ly, c2.w - 24.0, 48.0), "Luz Ambiente", &format!("{:.2}", cfg.ambient), true, cfg.ambient, AMBIENT_RANGE) {
                cfg.ambient = (nv * 100.0).round() / 100.0;
            }
            ly += 52.0;
        }
        if matches_query(&q, "aniso anisotropico filtro victory_aniso") {
            r.text("Filtro Anisotrópico", Rect::new(c2.x + 20.0, ly + 4.0, 180.0, 22.0), Font::text(12.5, 600), col(theme::TEXT, 1.0), Align::Left);
            let aniso_lbls = ["2x", "4x", "8x", "16x"];
            if let Some(i) = widgets::segmented(r, anim, inp, "seg_aniso", Rect::new(c2.right() - 260.0, ly, 240.0, 30.0), &aniso_lbls, cfg.aniso_idx) {
                cfg.aniso_idx = i;
            }
            ly += 40.0;
        }
        if matches_query(&q, "mips texturas drop_mips victory_texture_drop_mips vram") {
            r.text("Redução de Mips (VRAM)", Rect::new(c2.x + 20.0, ly + 4.0, 200.0, 22.0), Font::text(12.5, 600), col(theme::TEXT, 1.0), Align::Left);
            let mip_lbls = ["0 (Máx)", "1 (Rec.)", "2 (Leve)"];
            if let Some(i) = widgets::segmented(r, anim, inp, "seg_mips", Rect::new(c2.right() - 260.0, ly, 240.0, 30.0), &mip_lbls, cfg.drop_mips.min(MIPS_MAX_UI) as usize) {
                cfg.drop_mips = i as u32;
            }
        }

        // Card 3: Frame Generation (Same-Card RX 580).
        let c3 = widgets::card(r, anim, inp, "gfx_fg", Rect::new(area.x, y + ch + 14.0, cw, ch), 24.0, false);
        r.text("FRAME GENERATION (RX 580 SAME-CARD)", Rect::new(c3.x + 20.0, c3.y + 14.0, 360.0, 20.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
        widgets::badge(r, c3.right() - 78.0, c3.y + 14.0, "AO VIVO", theme::CORAL_PINK, theme::CORAL_PINK);
        let mut fy = c3.y + 48.0;
        if matches_query(&q, "framegen fg frame generation optical flow 2x 3x") {
            r.text("Multiplicador", Rect::new(c3.x + 20.0, fy + 5.0, 150.0, 22.0), Font::text(12.5, 600), col(theme::TEXT, 1.0), Align::Left);
            if let Some(i) = widgets::segmented(r, anim, inp, "seg_fg", Rect::new(c3.right() - 310.0, fy, 290.0, 34.0), &FG_LABELS, cfg.fg_mode_idx) {
                cfg.fg_mode_idx = i;
            }
            fy += 46.0;
            r.text("Fluxo Óptico", Rect::new(c3.x + 20.0, fy + 5.0, 150.0, 22.0), Font::text(12.5, 600), col(theme::TEXT, 1.0), Align::Left);
            if let Some(i) = widgets::segmented(r, anim, inp, "seg_fg_flow", Rect::new(c3.right() - 310.0, fy, 290.0, 32.0), &FG_FLOW_LABELS, cfg.fg_flow_idx) {
                cfg.fg_flow_idx = i;
            }
            fy += 44.0;
            r.paragraph(
                "Custo real medido na RX 580 2048SP: ~2,0 ms por quadro interpolado em mundo 3D (máscara de HUD ativa, piso 0 FPS).",
                Rect::new(c3.x + 20.0, fy, c3.w - 40.0, 44.0),
                Font::text(11.0, 400),
                col(theme::MUTED, 0.90),
            );
        }

        // Card 4: Cortes Seguros de GPU ms.
        let c4 = widgets::card(r, anim, inp, "gfx_skips", Rect::new(area.x + cw + 14.0, y + ch + 14.0, cw, ch), 24.0, false);
        r.text("SOMBRAS & CORTES SEGUROS DE GPU MS", Rect::new(c4.x + 20.0, c4.y + 14.0, 360.0, 20.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
        let row_h = ((ch - 48.0) / 4.0).min(46.0);
        let mut sy = c4.y + 40.0;
        let toggles = [
            ("tg_cable", "Sombras de Cabos/Fios", "Pula sombras finas (-1,6 ms GPU; fios seguem visíveis)", true, cfg.skip_cable_shadow, "cable"),
            ("tg_far", "Sombras Ultra-Distantes", "Pula cascatas FarShadow no horizonte", true, cfg.skip_far_shadow, "far"),
            ("tg_fog", "Névoa Volumétrica Pesada", "Mantém névoa atmosférica simples", true, cfg.skip_fog_vol, "fog"),
            ("tg_dof", "Depth of Field (Blur)", "Remove desfoque de lente e reduz GPU ms", true, cfg.skip_dof, "dof"),
        ];
        for (key, title, sub, live, val, tag) in toggles {
            if !matches_query(&q, &format!("{title} {sub}")) {
                continue;
            }
            if widgets::toggle_row(r, anim, inp, key, Rect::new(c4.x + 12.0, sy, c4.w - 24.0, row_h), title, sub, live, val) {
                match tag {
                    "cable" => cfg.skip_cable_shadow = !cfg.skip_cable_shadow,
                    "far" => cfg.skip_far_shadow = !cfg.skip_far_shadow,
                    "fog" => cfg.skip_fog_vol = !cfg.skip_fog_vol,
                    "dof" => cfg.skip_dof = !cfg.skip_dof,
                    _ => {}
                }
            }
            sy += row_h;
        }
    } else {
        // Advanced mode: 2-column Bento grid (Engine & Lighting Tweaks + Read-Only Locked Safety Flags).
        let cw = (area.w - 14.0) * 0.5;
        let ch = area.bottom() - y;

        let left = widgets::card(r, anim, inp, "adv_engine", Rect::new(area.x, y, cw, ch), 24.0, false);
        r.text("AJUSTES AVANÇADOS & MOTOR", Rect::new(left.x + 20.0, left.y + 16.0, 320.0, 20.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
        let mut ay = left.y + 48.0;
        if matches_query(&q, "ambient floor piso luz victory_ambient_floor") {
            if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_floor", Rect::new(left.x + 14.0, ay, left.w - 28.0, 50.0), "Piso de Luz Ambiente", &format!("{:.2}", cfg.ambient_floor), false, cfg.ambient_floor, FLOOR_RANGE) {
                cfg.ambient_floor = (nv * 100.0).round() / 100.0;
            }
            ay += 58.0;
        }
        let adv_toggles = [
            ("tg_half", "Sombras Half-Res (VICTORY_HALF_SHADOW)", "Alivia largura de banda da RX 580 8 GB", false, cfg.half_shadow, "half"),
            ("tg_gloss", "Correção Brilho de Piso (FLOOR_GLOSS_FIX)", "Evita reflexos estourados sem RT", false, cfg.floor_gloss_fix, "gloss"),
            ("tg_meshvs", "Mesh as Vertex Shader (VICTORY_MESH_VS)", "+20% FPS após cache; 1º boot compila ~1.200 PSOs", false, cfg.mesh_vs, "meshvs"),
            ("tg_prelude", "Prelude Batching (VICTORY_PRELUDE_BATCH)", "Agrupa cópias CPU→GPU (-45% preparo)", false, cfg.prelude_batch, "prelude"),
        ];
        for (key, title, sub, live, val, tag) in adv_toggles {
            if !matches_query(&q, &format!("{title} {sub}")) {
                continue;
            }
            if widgets::toggle_row(r, anim, inp, key, Rect::new(left.x + 12.0, ay, left.w - 24.0, 52.0), title, sub, live, val) {
                match tag {
                    "half" => cfg.half_shadow = !cfg.half_shadow,
                    "gloss" => cfg.floor_gloss_fix = !cfg.floor_gloss_fix,
                    "meshvs" => cfg.mesh_vs = !cfg.mesh_vs,
                    "prelude" => cfg.prelude_batch = !cfg.prelude_batch,
                    _ => {}
                }
            }
            ay += 58.0;
        }
        r.paragraph(
            "Nota: alterações de resolução, escala, mips, aniso, Mesh-VS e Prelude Batching aplicam ao reiniciar o jogo. FrameGen, nitidez, luz ambiente e skips aplicam ao vivo.",
            Rect::new(left.x + 20.0, left.bottom() - 62.0, left.w - 40.0, 48.0),
            Font::text(11.0, 400),
            col(theme::MUTED, 0.85),
        );

        let right = widgets::card(r, anim, inp, "adv_locks", Rect::new(area.x + cw + 14.0, y, cw, ch), 24.0, false);
        r.text("TRAVAS DE SEGURANÇA (FIXAS NO CÓDIGO)", Rect::new(right.x + 20.0, right.y + 16.0, 360.0, 20.0), Font::text(11.0, 700), col(theme::YELLOW, 0.95), Align::Left);
        widgets::badge(r, right.right() - 88.0, right.y + 14.0, "IMUTÁVEL", theme::YELLOW, theme::VIOLET);
        let mut ky = right.y + 50.0;
        for (k, v, why) in LOCKED_FLAGS {
            if !matches_query(&q, &format!("{k} {why}")) {
                continue;
            }
            let rr = Rect::new(right.x + 18.0, ky, right.w - 36.0, 62.0);
            r.fill_rr(rr, 14.0, col(theme::BG0, 0.56));
            r.stroke_rr(rr, 14.0, 0.9, col(theme::PURPLE, 0.50));
            r.text("\u{E72E}", Rect::new(rr.x + 10.0, rr.y + 10.0, 22.0, 22.0), Font::icon(14.0), col(theme::YELLOW, 0.95), Align::Center);
            r.text(&format!("{k} = {v}"), Rect::new(rr.x + 38.0, rr.y + 8.0, rr.w - 50.0, 20.0), Font::text(12.5, 700), col(theme::TEXT, 1.0), Align::Left);
            r.paragraph(why, Rect::new(rr.x + 38.0, rr.y + 30.0, rr.w - 50.0, 28.0), Font::text(10.8, 400), col(theme::MUTED, 0.90));
            ky += 70.0;
        }
    }

    // Bottom action bar for Gráficos.
    let bar_y = 702.0;
    if widgets::cta_play(r, anim, inp, Rect::new(110.0, bar_y, 178.0, 40.0), "Salvar Config", 0.35) {
        actions.push(Action::Save);
    }
    if widgets::secondary_btn(r, anim, inp, "gfx_apply_live", Rect::new(300.0, bar_y, 172.0, 40.0), "Aplicar Ao Vivo", theme::CORAL_PINK) {
        actions.push(Action::ApplyLive);
    }
    r.text_ellipsis(
        &ui.status,
        Rect::new(492.0, bar_y, 760.0, 40.0),
        Font::text(12.0, 600),
        col(if ui.status_warn { theme::WARN } else { theme::MUTED }, 0.95),
        Align::Left,
    );
}

fn draw_hardware_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    cfg: &LauncherConfig,
    health: &Health,
    actions: &mut Vec<Action>,
) {
    let x = 110.0;
    let w = 1152.0;
    let cw = (w - 14.0) * 0.5;

    // Top-left: Hardware info.
    let hw = widgets::card(r, anim, inp, "hw_main", Rect::new(x, 86.0, cw, 206.0), 24.0, false);
    r.text("HARDWARE DETECTADO", Rect::new(hw.x + 22.0, hw.y + 16.0, 260.0, 18.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
    let rows = [
        ("Processador (CPU)", if health.cpu.is_empty() { "Detectando..." } else { &health.cpu }),
        ("Placa de Vídeo (GPU)", &format!("{} ({} MB VRAM)", health.gpu, health.vram_mb)),
        ("Memória RAM", &format!("{:.1} GB", health.ram_mb as f64 / 1024.0)),
        ("Privilégios", if health.admin { "ADMINISTRADOR (isola DxCache!)" } else { "Sessão Normal (OK)" }),
    ];
    for (i, (k, v)) in rows.into_iter().enumerate() {
        let ry = hw.y + 48.0 + i as f32 * 36.0;
        r.text(k, Rect::new(hw.x + 22.0, ry, 175.0, 22.0), Font::text(12.0, 600), col(theme::MUTED, 0.92), Align::Left);
        r.text_ellipsis(
            v,
            Rect::new(hw.x + 195.0, ry, hw.w - 218.0, 22.0),
            Font::text(12.5, 700),
            col(if i == 3 && health.admin { theme::ERR } else { theme::TEXT }, 1.0),
            Align::Right,
        );
    }

    // Top-right: Caches.
    let ca = widgets::card(r, anim, inp, "hw_cache", Rect::new(x + cw + 14.0, 86.0, cw, 206.0), 24.0, false);
    r.text("CACHES & SAÚDE", Rect::new(ca.x + 22.0, ca.y + 16.0, 260.0, 18.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
    let crows = [
        ("Shader Cache (victory)", format!("{:.1} MB · {} arquivos", health.shader_mb, health.shader_files), health.shader_mb > 1.0, Action::OpenShaders),
        ("AMD DxCache", format!("{:.1} MB", health.dx_mb), !health.admin, Action::OpenLogs),
        ("SSD Stream Cache", format!("{:.2} GB · {} arq.", health.stream_gb, health.stream_files), health.stream_ok, Action::OpenStreamCache),
    ];
    for (i, (k, v, ok, _)) in crows.into_iter().enumerate() {
        let ry = ca.y + 48.0 + i as f32 * 36.0;
        r.text(k, Rect::new(ca.x + 22.0, ry, 195.0, 22.0), Font::text(12.0, 600), col(theme::MUTED, 0.92), Align::Left);
        r.text_ellipsis(
            &format!("{v}  {}", if ok { "✔" } else { "⚠" }),
            Rect::new(ca.x + 215.0, ry, ca.w - 238.0, 22.0),
            Font::text(12.5, 700),
            col(if ok { theme::OK } else { theme::WARN }, 0.98),
            Align::Right,
        );
    }
    if widgets::secondary_btn(r, anim, inp, "hw_rescan", Rect::new(ca.x + 22.0, ca.bottom() - 46.0, 158.0, 32.0), "Verificar Agora", theme::ORANGE) {
        actions.push(Action::RescanCaches);
    }
    if widgets::secondary_btn(r, anim, inp, "hw_open_sh", Rect::new(ca.x + 190.0, ca.bottom() - 46.0, 164.0, 32.0), "Abrir Shader Cache", theme::MAGENTA) {
        actions.push(Action::OpenShaders);
    }
    if widgets::secondary_btn(r, anim, inp, "hw_open_st", Rect::new(ca.x + 364.0, ca.bottom() - 46.0, 166.0, 32.0), "Abrir Stream Cache", theme::CORAL_PINK) {
        actions.push(Action::OpenStreamCache);
    }

    // Middle: Executable & folder paths.
    let pa = widgets::card(r, anim, inp, "hw_paths", Rect::new(x, 306.0, w, 174.0), 24.0, false);
    r.text("ARQUIVOS DO JOGO & MOTOR", Rect::new(pa.x + 22.0, pa.y + 14.0, 300.0, 18.0), Font::text(11.0, 700), col(theme::CORAL_PINK, 0.95), Align::Left);
    let path_rows = [
        ("GTA VI (.exe)", &cfg.game_exe, health.game_ok, Some(Action::BrowseGame), "br_game"),
        ("Motor victory.exe", &cfg.victory_exe, health.victory_ok && health.agility_ok, Some(Action::BrowseVictory), "br_vic"),
        ("Cache SSD Stream", &cfg.stream_cache_dir, health.stream_ok, None, "br_st"),
    ];
    for (i, (label, val, ok, act, key)) in path_rows.into_iter().enumerate() {
        let ry = pa.y + 46.0 + i as f32 * 40.0;
        r.text(label, Rect::new(pa.x + 22.0, ry, 145.0, 28.0), Font::text(12.0, 600), col(theme::MUTED, 0.94), Align::Left);
        let box_r = Rect::new(pa.x + 170.0, ry, pa.w - 320.0, 28.0);
        r.fill_rr(box_r, 10.0, col(theme::BG0, 0.65));
        r.stroke_rr(box_r, 10.0, 0.9, col(if ok { theme::PURPLE } else { theme::ERR }, 0.65));
        r.text_ellipsis(val, box_r.inset(6.0), Font::text(11.5, 400), col(theme::TEXT, 0.95), Align::Left);
        if let Some(a) = act {
            if widgets::secondary_btn(r, anim, inp, key, Rect::new(pa.right() - 134.0, ry, 112.0, 28.0), "Procurar...", theme::MAGENTA) {
                actions.push(a);
            }
        } else {
            widgets::badge(r, pa.right() - 118.0, ry + 5.0, if ok { "OK ✔" } else { "AUSENTE" }, if ok { theme::OK } else { theme::WARN }, if ok { theme::OK } else { theme::WARN });
        }
    }

    // Bottom: Locked safety flags.
    let lk = widgets::card(r, anim, inp, "hw_locks", Rect::new(x, 494.0, w, 248.0), 24.0, false);
    r.text("TRAVAS DE SEGURANÇA ENFORCED (IMUTÁVEIS)", Rect::new(lk.x + 22.0, lk.y + 14.0, 380.0, 18.0), Font::text(11.0, 700), col(theme::YELLOW, 0.95), Align::Left);
    let col_w = (lk.w - 44.0 - 12.0) * 0.5;
    for (i, (k, v, why)) in LOCKED_FLAGS.into_iter().enumerate() {
        let col_i = i % 2;
        let row_i = i / 2;
        let rr = Rect::new(lk.x + 22.0 + col_i as f32 * (col_w + 12.0), lk.y + 42.0 + row_i as f32 * 64.0, col_w, 56.0);
        r.fill_rr(rr, 14.0, col(theme::BG0, 0.56));
        r.stroke_rr(rr, 14.0, 0.9, col(theme::PURPLE, 0.48));
        r.text("\u{E72E}", Rect::new(rr.x + 12.0, rr.y + 9.0, 20.0, 20.0), Font::icon(13.0), col(theme::YELLOW, 0.95), Align::Center);
        r.text(&format!("{k} = {v}"), Rect::new(rr.x + 38.0, rr.y + 7.0, rr.w - 48.0, 18.0), Font::text(12.0, 700), col(theme::TEXT, 1.0), Align::Left);
        r.text_ellipsis(why, Rect::new(rr.x + 38.0, rr.y + 28.0, rr.w - 48.0, 18.0), Font::text(10.8, 400), col(theme::MUTED, 0.90), Align::Left);
    }
    // Balance the 2x3 grid with an explicit ScreenProbes & Clear visual guarantee card.
    let note_r = Rect::new(lk.x + 22.0 + col_w + 12.0, lk.y + 42.0 + 2.0 * 64.0, col_w, 56.0);
    r.fill_rr(note_r, 14.0, col(theme::MAGENTA, 0.12));
    r.stroke_rr(note_r, 14.0, 0.9, col(theme::CORAL_PINK, 0.45));
    r.text("\u{E73E}", Rect::new(note_r.x + 12.0, note_r.y + 9.0, 20.0, 20.0), Font::icon(13.0), col(theme::OK, 0.98), Align::Center);
    r.text("ScreenProbes & Clear = ATIVOS", Rect::new(note_r.x + 38.0, note_r.y + 7.0, note_r.w - 48.0, 18.0), Font::text(12.0, 700), col(theme::OK, 1.0), Align::Left);
    r.text_ellipsis("Nenhuma lista de skip do launcher remove iluminação global ou céu.", Rect::new(note_r.x + 38.0, note_r.y + 28.0, note_r.w - 48.0, 18.0), Font::text(10.8, 400), col(theme::MUTED, 0.92), Align::Left);
    let _ = ui;
}

fn draw_logs_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let x = 110.0;
    let w = 1152.0;
    let gap = 14.0;
    let kw = (w - gap * 3.0) / 4.0;
    let s = &ui.report_summary;

    let kpis = [
        ("FPS MÉDIO (3D)", if s.samples > 0 { format!("{:.2}", s.mean_fps) } else { "—".into() }, format!("Mediana {:.2}  ·  n={}", s.median_fps, s.samples), theme::YELLOW),
        ("FRAMETIME", if s.samples > 0 { format!("{:.1} ms", s.mean_ms) } else { "—".into() }, format!("Mín {:.2} / Máx {:.2} FPS", s.min_fps, s.max_fps), theme::CORAL_PINK),
        ("MESH-VS PIPELINES", s.vs_mesh.to_string(), "vs_mesh=true registrados".into(), theme::MAGENTA),
        ("ERROS NO LOG", s.errors.to_string(), if s.errors == 0 { "Limpo ✔".into() } else { "Verifique o relatório".into() }, if s.errors == 0 { theme::OK } else { theme::ERR }),
    ];
    for (i, (label, big, sub, accent)) in kpis.into_iter().enumerate() {
        let kc = widgets::card(r, anim, inp, &format!("log_kpi_{i}"), Rect::new(x + i as f32 * (kw + gap), 86.0, kw, 114.0), 22.0, true);
        r.text(label, Rect::new(kc.x + 18.0, kc.y + 14.0, kw - 36.0, 18.0), Font::text(10.0, 700), col(theme::MUTED, 0.90), Align::Left);
        r.text(&big, Rect::new(kc.x + 18.0, kc.y + 38.0, kw - 36.0, 38.0), Font::text(28.0, 700), col(accent, 1.0), Align::Left);
        r.text_ellipsis(&sub, Rect::new(kc.x + 18.0, kc.y + 80.0, kw - 36.0, 18.0), Font::text(11.0, 600), col(theme::MUTED, 0.88), Align::Left);
    }

    // Action row.
    let ay = 216.0;
    if widgets::cta_play(r, anim, inp, Rect::new(x, ay, 210.0, 42.0), "Rodar Benchmark", 0.30) {
        actions.push(Action::Benchmark);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_folder", Rect::new(x + 224.0, ay, 148.0, 42.0), "Abrir Pasta", theme::MAGENTA) {
        actions.push(Action::OpenLogs);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_report", Rect::new(x + 384.0, ay, 162.0, 42.0), "Abrir Relatório", theme::CORAL_PINK) {
        actions.push(Action::OpenLatestReport);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_skip", Rect::new(x + 558.0, ay, 152.0, 42.0), "Abrir skip.txt", theme::ORANGE) {
        actions.push(Action::OpenSkip);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_refresh", Rect::new(x + 722.0, ay, 126.0, 42.0), "Atualizar", theme::OK) {
        actions.push(Action::RefreshReport);
    }

    // Report preview card (scrollable).
    let rc = widgets::card(r, anim, inp, "log_body", Rect::new(x, 274.0, w, 468.0), 24.0, false);
    r.text(
        &if ui.report_path.is_empty() { "RELATÓRIO DE BENCHMARK".to_owned() } else { format!("RELATÓRIO  ·  {}", ui.report_path) },
        Rect::new(rc.x + 22.0, rc.y + 16.0, rc.w - 44.0, 20.0),
        Font::text(11.0, 700),
        col(theme::CORAL_PINK, 0.95),
        Align::Left,
    );
    let body = Rect::new(rc.x + 22.0, rc.y + 44.0, rc.w - 44.0, rc.h - 60.0);
    r.fill_rr(body, 14.0, col(theme::BG0, 0.68));
    r.stroke_rr(body, 14.0, 0.9, col(theme::PURPLE, 0.42));
    let line_count = ui.report_text.lines().count().max(1) as f32;
    let max_scroll = (line_count * 17.5 - body.h + 48.0).max(0.0);
    if body.contains(inp.mx, inp.my) && inp.wheel != 0.0 {
        ui.scroll = (ui.scroll - inp.wheel * 0.25).clamp(0.0, max_scroll);
    } else if ui.scroll > max_scroll {
        ui.scroll = max_scroll;
    }
    r.clip(body.inset(10.0));
    r.mono_paragraph(&ui.report_text, body.inset(14.0).offset(0.0, -ui.scroll), 12.0, col(theme::TEXT, 0.94));
    r.unclip();
}
