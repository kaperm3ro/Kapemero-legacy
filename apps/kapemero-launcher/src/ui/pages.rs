//! Minimalist desktop shell and five focused tabs: Jogar, Gráficos, Sistema, Logs, and Ajuda.

use super::anim::{Anim, id};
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

pub const RAIL_W: f32 = 192.0;
pub const CONTENT_X: f32 = 220.0;
pub const CONTENT_W: f32 = 912.0;
pub const TITLE_DRAG_ZONE: Rect = Rect::new(RAIL_W, 0.0, WIN_W - RAIL_W - 88.0, 52.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Play,
    Graphics,
    Hardware,
    Logs,
    Help,
}

impl Tab {
    pub const ALL: [(Tab, &str, &str); 5] = [
        (Tab::Play, "\u{E80F}", "Jogar"),
        (Tab::Graphics, "\u{E790}", "Gráficos"),
        (Tab::Hardware, "\u{E7F4}", "Sistema"),
        (Tab::Logs, "\u{E8A5}", "Logs"),
        (Tab::Help, "\u{E897}", "Ajuda"),
    ];

    pub fn idx(self) -> usize {
        self as usize
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Play => "Início",
            Tab::Graphics => "Gráficos",
            Tab::Hardware => "Sistema",
            Tab::Logs => "Logs",
            Tab::Help => "Ajuda",
        }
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
    OpenConfigDir,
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
            scroll: 0.0,
            game_running: false,
            status: String::new(),
            status_warn: false,
            report_path: String::new(),
            report_full_path: None,
            report_text: "Nenhum relatório de benchmark encontrado.\nUse \"Benchmark\" na aba Jogar ou Logs para medir FPS e frametime.".into(),
            report_summary: Summary::default(),
            version_label: "v0.2.0".into(),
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
    r.reset_transform();
    banner::draw_cached(r, &r.bg, Rect::new(0.0, 0.0, WIN_W, WIN_H), 1.0, false);

    draw_sidebar(r, anim, inp, ui, health);
    draw_header(r, anim, inp, ui, actions);

    // Subtle page cross-fade (pure opacity + 6 px rise).
    let enter = anim.to(id("page_enter"), 1.0, 18.0);
    r.set_alpha(enter.clamp(0.0, 1.0));
    r.translate(0.0, (1.0 - enter) * 6.0);

    match ui.tab {
        Tab::Play => draw_play_page(r, anim, inp, ui, cfg, health, actions),
        Tab::Graphics => draw_graphics_page(r, anim, inp, ui, cfg, actions),
        Tab::Hardware => draw_hardware_page(r, anim, inp, cfg, health, actions),
        Tab::Logs => draw_logs_page(r, anim, inp, ui, actions),
        Tab::Help => draw_help_page(r, anim, inp, ui, actions),
    }

    r.reset_transform();
    r.set_alpha(1.0);

    // Crisp outer window hairline.
    r.stroke_rr(Rect::new(0.5, 0.5, WIN_W - 1.0, WIN_H - 1.0), 12.0, 1.0, col(theme::BORDER, 0.10));

    widgets::draw_tooltip(r, inp, WIN_W, WIN_H);
}

fn draw_sidebar(r: &Res, anim: &mut Anim, inp: &mut Input, ui: &mut UiState, health: &Health) {
    // Docked matte left rail with crisp 1px separator.
    r.fill_rect(Rect::new(0.0, 0.0, RAIL_W, WIN_H), col(theme::RAIL, 1.0));
    r.line(RAIL_W, 0.0, RAIL_W, WIN_H, 1.0, col(theme::BORDER, 0.07));

    // Brand wordmark with minimal vertical Vice City accent bar.
    r.fill_rr_grad(Rect::new(20.0, 25.0, 3.0, 26.0), 1.5, 1.0);
    r.text("KAPEMERO", Rect::new(32.0, 21.0, 140.0, 20.0), Font::text(14.5, 700), col(theme::TEXT, 1.0), Align::Left);
    r.text(
        &format!("Legacy · {}", ui.version_label),
        Rect::new(32.0, 40.0, 140.0, 16.0),
        Font::text(11.0, 400),
        col(theme::SUBTLE, 1.0),
        Align::Left,
    );

    // Clean vertical navigation list (5 tabs including Ajuda).
    let nav_y0 = 92.0;
    let nav_step = 42.0;
    let active_pos = anim.to(id("nav_active"), ui.tab.idx() as f32, 20.0);
    let ind_y = nav_y0 + active_pos * nav_step;

    r.fill_rr(Rect::new(12.0, ind_y, RAIL_W - 24.0, 36.0), 8.0, col(theme::BORDER, 0.07));
    r.fill_rr(Rect::new(12.0, ind_y + 9.0, 2.5, 18.0), 1.25, col(theme::CORAL_PINK, 0.96));

    for (i, &(tab, glyph, label)) in Tab::ALL.iter().enumerate() {
        let y = nav_y0 + i as f32 * nav_step;
        let row = Rect::new(12.0, y, RAIL_W - 24.0, 36.0);
        let active = ui.tab == tab;
        let hot = row.contains(inp.mx, inp.my);
        let h = anim.to(id(&format!("nav_h_{i}")), if hot { 1.0 } else { 0.0 }, 16.0);

        if hot && !active {
            r.fill_rr(row, 8.0, col(theme::BORDER, 0.04 * h));
        }

        let icon_col = if active {
            theme::CORAL_PINK
        } else if hot {
            theme::TEXT
        } else {
            theme::MUTED
        };
        let txt_col = if active || hot { theme::TEXT } else { theme::MUTED };
        r.text(glyph, Rect::new(row.x + 12.0, row.y, 20.0, row.h), Font::icon(14.5), col(icon_col, 1.0), Align::Center);
        r.text(
            label,
            Rect::new(row.x + 42.0, row.y, row.w - 48.0, row.h),
            Font::text(13.0, if active { 600 } else { 400 }),
            col(txt_col, 1.0),
            Align::Left,
        );

        if hot && inp.pressed {
            ui.switch_tab(tab, anim);
        }
    }

    // Quiet single-line environment status at bottom of rail.
    r.line(16.0, WIN_H - 56.0, RAIL_W - 16.0, WIN_H - 56.0, 1.0, col(theme::BORDER, 0.07));
    let (dot_col, st_txt, st_tip) = if ui.game_running {
        (theme::CORAL_PINK, "Em execução", "GTA VI rodando (modo baixo uso)")
    } else if health.admin {
        (theme::ERR, "Modo Admin", "Evite rodar como Administrador (isola AMD DxCache)")
    } else if !health.agility_ok {
        (theme::ERR, "Sem D3D12Core", "Coloque D3D12Core.dll em D3D12\\ ao lado do victory.exe")
    } else if !health.game_ok {
        (theme::WARN, "Configurar jogo", "Abra Sistema para apontar game_scarlett_master.exe")
    } else {
        (theme::OK, "Pronto", "Sessão normal · arquivos verificados")
    };
    let st_r = Rect::new(16.0, WIN_H - 44.0, RAIL_W - 32.0, 28.0);
    r.fill_ellipse(st_r.x + 8.0, st_r.center().1, 3.5, 3.5, col(dot_col, 1.0));
    r.text_ellipsis(st_txt, Rect::new(st_r.x + 20.0, st_r.y, st_r.w - 22.0, st_r.h), Font::text(11.5, 600), col(theme::MUTED, 0.96), Align::Left);
    if st_r.contains(inp.mx, inp.my) {
        inp.set_tooltip(st_r, st_tip);
    }
}

fn draw_header(r: &Res, anim: &mut Anim, inp: &mut Input, ui: &UiState, actions: &mut Vec<Action>) {
    if ui.tab != Tab::Play {
        r.text(
            ui.tab.title(),
            Rect::new(CONTENT_X, 16.0, 320.0, 24.0),
            Font::text(15.0, 600),
            col(theme::TEXT, 0.94),
            Align::Left,
        );
    }

    if widgets::win_btn(r, anim, inp, "win_min", Rect::new(WIN_W - 84.0, 12.0, 34.0, 28.0), "\u{E921}", false, "Minimizar") {
        actions.push(Action::Minimize);
    }
    if widgets::win_btn(r, anim, inp, "win_close", Rect::new(WIN_W - 46.0, 12.0, 34.0, 28.0), "\u{E8BB}", true, "Fechar") {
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
    // 1. Clean full-width cover art with focused title + PLAY CTA.
    let cover = Rect::new(CONTENT_X, 52.0, BANNER_W, BANNER_H);
    banner::draw_cached_rounded(r, &r.banner, cover, 12.0, 1.0);
    r.stroke_rr(cover, 12.0, 1.0, col(theme::BORDER, 0.10));

    r.text(
        "Grand Theft Auto VI",
        Rect::new(cover.x + 28.0, cover.bottom() - 80.0, 500.0, 36.0),
        Font::text(28.0, 700),
        col(0xFFFFFF, 1.0),
        Align::Left,
    );
    let summary_line = format!(
        "{}  ·  {}  ·  FrameGen {}",
        cfg.profile_label(),
        cfg.output(),
        cfg.fg_label()
    );
    r.text(
        &summary_line,
        Rect::new(cover.x + 28.0, cover.bottom() - 40.0, 520.0, 20.0),
        Font::text(12.5, 400),
        col(theme::TEXT, 0.80),
        Align::Left,
    );

    let cta_y = cover.bottom() - 68.0;
    if widgets::subtle_btn(
        r,
        anim,
        inp,
        "btn_bench_home",
        Rect::new(cover.right() - 294.0, cta_y, 114.0, 44.0),
        "Benchmark",
    ) {
        actions.push(Action::Benchmark);
    }
    let play_label = if ui.game_running { "Em execução" } else { "\u{25B6}  JOGAR" };
    if widgets::cta_play(r, anim, inp, Rect::new(cover.right() - 170.0, cta_y, 144.0, 44.0), play_label) {
        actions.push(Action::Play);
    }

    // 2. Clean two-column section below cover: Profiles (left) + FrameGen & Readiness (right).
    let row_y = cover.bottom() + 24.0;
    let left_w = 556.0;
    let right_x = CONTENT_X + left_w + 18.0;
    let right_w = CONTENT_W - left_w - 18.0;

    // Left: 2x2 quiet profile selector.
    r.text("PERFIL", Rect::new(CONTENT_X, row_y, 120.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);
    let active_p = cfg.active_profile();
    let grid_y = row_y + 26.0;
    let gap = 12.0;
    let pw = (left_w - gap) * 0.5;
    let ph = 98.0;
    let short_desc = [
        "100% dos passes originais",
        "Recomendado · -2 ms GPU",
        "Sem névoa volumétrica · -3 ms",
        "Escala 0.58 · mips 2 · -6 ms",
    ];
    for (i, p) in Profile::ALL.into_iter().enumerate() {
        let col_i = (i % 2) as f32;
        let row_i = (i / 2) as f32;
        let pr = Rect::new(CONTENT_X + col_i * (pw + gap), grid_y + row_i * (ph + gap), pw, ph);
        let is_act = active_p == Some(p);
        let hot = pr.contains(inp.mx, inp.my);
        let h = anim.to(id(&format!("prof_{i}")), if hot { 1.0 } else { 0.0 }, 16.0);

        r.fill_rr(pr, 10.0, col(theme::SURFACE, 0.98));
        if hot && !is_act {
            r.fill_rr(pr, 10.0, col(theme::BORDER, 0.03 * h));
        }
        if is_act {
            r.fill_rr(pr, 10.0, col(theme::CORAL_PINK, 0.06));
            r.stroke_rr(pr, 10.0, 1.25, col(theme::CORAL_PINK, 0.72));
            r.fill_ellipse(pr.right() - 18.0, pr.y + 22.0, 3.5, 3.5, col(theme::CORAL_PINK, 1.0));
        } else {
            r.stroke_rr(pr, 10.0, 1.0, col(theme::BORDER, 0.08 + 0.08 * h));
        }
        r.text(p.name(), Rect::new(pr.x + 16.0, pr.y + 18.0, pr.w - 44.0, 22.0), Font::text(13.5, 600), col(theme::TEXT, 1.0), Align::Left);
        r.text_ellipsis(
            short_desc[i],
            Rect::new(pr.x + 16.0, pr.y + 46.0, pr.w - 32.0, 18.0),
            Font::text(11.5, 400),
            col(theme::MUTED, 0.92),
            Align::Left,
        );
        let (dg, dv) = p.delta();
        r.text(
            &format!("GPU {dg}  ·  VRAM {dv}"),
            Rect::new(pr.x + 16.0, pr.bottom() - 26.0, pr.w - 32.0, 16.0),
            Font::text(10.5, 600),
            col(if is_act { theme::CORAL_PINK } else { theme::SUBTLE }, 0.96),
            Align::Left,
        );
        if hot && inp.pressed {
            cfg.apply_profile(p);
            ui.set_status(format!("Perfil '{}' selecionado.", p.name()), false);
        }
    }

    // Right: FrameGen (live) + concise 3-line readiness summary.
    r.text("FRAMEGEN & AMBIENTE", Rect::new(right_x, row_y, 220.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);
    let card = widgets::panel(r, Rect::new(right_x, grid_y, right_w, ph * 2.0 + gap));

    r.text("FrameGen ao vivo", Rect::new(card.x + 18.0, card.y + 16.0, 180.0, 18.0), Font::text(12.0, 600), col(theme::TEXT, 0.95), Align::Left);
    if let Some(m) = widgets::segmented(r, anim, inp, "home_fg", Rect::new(card.x + 18.0, card.y + 42.0, card.w - 36.0, 34.0), &FG_LABELS, cfg.fg_mode_idx) {
        cfg.fg_mode_idx = m;
        actions.push(Action::ApplyLive);
    }

    r.line(card.x + 18.0, card.y + 94.0, card.right() - 18.0, card.y + 94.0, 1.0, col(theme::BORDER, 0.07));

    let gpu_val = if health.gpu.is_empty() {
        "Detectando...".to_owned()
    } else {
        format!("{} · {} GB", short_gpu(&health.gpu), (health.vram_mb + 512) / 1024)
    };
    let cache_val = if health.scanned {
        format!("{:.1} GB Shaders · {:.1} GB SSD", health.shader_mb / 1024.0, health.stream_gb)
    } else {
        "Lendo caches...".to_owned()
    };
    let (ready_val, ready_col) = if health.admin {
        ("Sessão Admin (evite)", theme::ERR)
    } else if !health.game_ok || !health.agility_ok {
        ("Configurar em Sistema", theme::WARN)
    } else {
        ("GTA VI + D3D12Core OK", theme::OK)
    };

    let info_rows = [
        ("GPU", gpu_val, theme::TEXT),
        ("Caches", cache_val, theme::TEXT),
        ("Status", ready_val.to_owned(), ready_col),
    ];
    for (i, (k, v, vc)) in info_rows.into_iter().enumerate() {
        let ry = card.y + 108.0 + i as f32 * 30.0;
        r.text(k, Rect::new(card.x + 18.0, ry, 62.0, 20.0), Font::text(11.5, 400), col(theme::SUBTLE, 1.0), Align::Left);
        r.text_ellipsis(&v, Rect::new(card.x + 82.0, ry, card.w - 100.0, 20.0), Font::text(11.5, 600), col(vc, 0.96), Align::Right);
    }

    // Single quiet bottom line for warnings or action feedback.
    let risks = cfg.risks();
    let (foot_txt, foot_col) = if let Some(w) = risks.iter().find(|k| k.level == RiskLevel::Warn) {
        (w.text.as_str(), theme::WARN)
    } else if !ui.status.is_empty() {
        (ui.status.as_str(), if ui.status_warn { theme::WARN } else { theme::SUBTLE })
    } else {
        ("", theme::SUBTLE)
    };
    if !foot_txt.is_empty() {
        r.text_ellipsis(foot_txt, Rect::new(CONTENT_X, WIN_H - 36.0, CONTENT_W, 20.0), Font::text(11.5, 400), col(foot_col, 0.95), Align::Left);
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
    // Sub-header: Básico | Avançado switch (left) + Aplicar ao Vivo & Salvar (right).
    let sub_y = 54.0;
    let mode_idx = usize::from(ui.gfx_mode == GraphicsMode::Advanced);
    if let Some(i) = widgets::segmented(r, anim, inp, "gfx_mode_seg", Rect::new(CONTENT_X, sub_y, 204.0, 34.0), &["Básico", "Avançado"], mode_idx) {
        ui.gfx_mode = if i == 0 { GraphicsMode::Quick } else { GraphicsMode::Advanced };
    }
    if widgets::secondary_btn(r, anim, inp, "gfx_live", Rect::new(CONTENT_X + CONTENT_W - 234.0, sub_y, 128.0, 34.0), "Aplicar ao Vivo") {
        actions.push(Action::ApplyLive);
    }
    if widgets::accent_btn(r, anim, inp, "gfx_save", Rect::new(CONTENT_X + CONTENT_W - 96.0, sub_y, 96.0, 34.0), "Salvar") {
        actions.push(Action::Save);
    }

    let mut y = 104.0;

    // Only surface a warning strip when an actual RiskLevel::Warn condition is active.
    let warns: Vec<_> = cfg.risks().into_iter().filter(|k| k.level == RiskLevel::Warn).collect();
    if !warns.is_empty() {
        let wr = Rect::new(CONTENT_X, y, CONTENT_W, 34.0);
        r.fill_rr(wr, 8.0, col(theme::WARN, 0.10));
        r.stroke_rr(wr, 8.0, 1.0, col(theme::WARN, 0.42));
        let msg = warns.iter().map(|k| k.text.as_str()).collect::<Vec<_>>().join("  ·  ");
        r.text_ellipsis(&msg, wr.inset(8.0), Font::text(11.5, 600), col(theme::WARN, 0.98), Align::Left);
        y += 46.0;
    }

    let cw = (CONTENT_W - 16.0) * 0.5;
    let max_h = WIN_H - 44.0 - y;

    if ui.gfx_mode == GraphicsMode::Quick {
        let ch = max_h.min(440.0);
        // Left panel: Imagem e Iluminação.
        let left = widgets::panel(r, Rect::new(CONTENT_X, y, cw, ch));
        r.text("IMAGEM E ILUMINAÇÃO", Rect::new(left.x + 20.0, left.y + 18.0, 260.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

        let mut cy = left.y + 48.0;
        r.text("Resolução", Rect::new(left.x + 20.0, cy + 5.0, 120.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Left);
        if let Some(i) = widgets::segmented(r, anim, inp, "seg_res", Rect::new(left.right() - 270.0, cy, 250.0, 32.0), &RESOLUTIONS, cfg.resolution_idx) {
            cfg.resolution_idx = i;
        }
        cy += 52.0;

        if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_scale", Rect::new(left.x + 16.0, cy, left.w - 32.0, 48.0), "Escala de renderização", &format!("{:.2}x", cfg.render_scale), false, cfg.render_scale, SCALE_RANGE) {
            cfg.render_scale = (nv * 100.0).round() / 100.0;
        }
        cy += 62.0;

        if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_sharp", Rect::new(left.x + 16.0, cy, left.w - 32.0, 48.0), "Nitidez", &format!("{:.2}", cfg.sharpen), true, cfg.sharpen, SHARPEN_RANGE) {
            cfg.sharpen = (nv * 100.0).round() / 100.0;
        }
        cy += 62.0;

        if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_amb", Rect::new(left.x + 16.0, cy, left.w - 32.0, 48.0), "Luz ambiente", &format!("{:.2}", cfg.ambient), true, cfg.ambient, AMBIENT_RANGE) {
            cfg.ambient = (nv * 100.0).round() / 100.0;
        }
        cy += 66.0;

        r.text("Filtro anisotrópico", Rect::new(left.x + 20.0, cy + 5.0, 150.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Left);
        if let Some(i) = widgets::segmented(r, anim, inp, "seg_aniso", Rect::new(left.right() - 236.0, cy, 216.0, 30.0), &["2x", "4x", "8x", "16x"], cfg.aniso_idx) {
            cfg.aniso_idx = i;
        }
        cy += 48.0;

        r.text("Redução de mips", Rect::new(left.x + 20.0, cy + 5.0, 150.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Left);
        if let Some(i) = widgets::segmented(r, anim, inp, "seg_mips", Rect::new(left.right() - 236.0, cy, 216.0, 30.0), &["0 (Máx)", "1 (Rec.)", "2 (Leve)"], cfg.drop_mips.min(MIPS_MAX_UI) as usize) {
            cfg.drop_mips = i as u32;
        }

        // Right panel: FrameGen + 4 clean GPU cut toggles.
        let right = widgets::panel(r, Rect::new(CONTENT_X + cw + 16.0, y, cw, ch));
        r.text("FRAMEGEN E CORTES DE GPU", Rect::new(right.x + 20.0, right.y + 18.0, 280.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

        let mut ry = right.y + 48.0;
        r.text("FrameGen", Rect::new(right.x + 20.0, ry + 5.0, 100.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Left);
        let (fg_tw, _) = r.measure("FrameGen", Font::text(12.5, 600));
        r.fill_ellipse(right.x + 27.0 + fg_tw, ry + 15.0, 2.8, 2.8, col(theme::CORAL_PINK, 0.92));
        if let Some(i) = widgets::segmented(r, anim, inp, "seg_fg", Rect::new(right.right() - 246.0, ry, 226.0, 32.0), &FG_LABELS, cfg.fg_mode_idx) {
            cfg.fg_mode_idx = i;
        }
        ry += 46.0;

        r.text("Fluxo óptico", Rect::new(right.x + 20.0, ry + 5.0, 120.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.96), Align::Left);
        if let Some(i) = widgets::segmented(r, anim, inp, "seg_fg_flow", Rect::new(right.right() - 246.0, ry, 226.0, 30.0), &FG_FLOW_LABELS, cfg.fg_flow_idx) {
            cfg.fg_flow_idx = i;
        }
        ry += 48.0;

        r.line(right.x + 20.0, ry, right.right() - 20.0, ry, 1.0, col(theme::BORDER, 0.07));
        ry += 16.0;

        let toggles = [
            ("tg_cable", "Sombras de cabos e fios", "Economiza ~1,6 ms GPU mantendo fios visíveis", cfg.skip_cable_shadow, "cable"),
            ("tg_far", "Sombras ultra-distantes", "Remove cascatas FarShadow no horizonte", cfg.skip_far_shadow, "far"),
            ("tg_fog", "Névoa volumétrica pesada", "Mantém névoa atmosférica simples", cfg.skip_fog_vol, "fog"),
            ("tg_dof", "Depth of Field (blur)", "Remove desfoque de lente", cfg.skip_dof, "dof"),
        ];
        for (key, title, sub, val, tag) in toggles {
            if widgets::toggle_row(r, anim, inp, key, Rect::new(right.x + 12.0, ry, right.w - 24.0, 48.0), title, sub, true, val) {
                match tag {
                    "cable" => cfg.skip_cable_shadow = !cfg.skip_cable_shadow,
                    "far" => cfg.skip_far_shadow = !cfg.skip_far_shadow,
                    "fog" => cfg.skip_fog_vol = !cfg.skip_fog_vol,
                    "dof" => cfg.skip_dof = !cfg.skip_dof,
                    _ => {}
                }
            }
            ry += 54.0;
        }
    } else {
        let ch = max_h.min(454.0);
        // Advanced mode: Engine options (left) + Read-only safety invariants (right).
        let left = widgets::panel(r, Rect::new(CONTENT_X, y, cw, ch));
        r.text("MOTOR E ILUMINAÇÃO", Rect::new(left.x + 20.0, left.y + 18.0, 260.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

        let mut ay = left.y + 48.0;
        if let Some(nv) = widgets::slider_row(r, anim, inp, "sl_floor", Rect::new(left.x + 16.0, ay, left.w - 32.0, 48.0), "Piso de luz ambiente", &format!("{:.2}", cfg.ambient_floor), false, cfg.ambient_floor, FLOOR_RANGE) {
            cfg.ambient_floor = (nv * 100.0).round() / 100.0;
        }
        ay += 64.0;

        let adv_toggles = [
            ("tg_half", "Sombras Half-Res", "Reduz largura de banda de sombras na RX 580", cfg.half_shadow, "half"),
            ("tg_gloss", "Correção de brilho de piso", "Evita reflexos estourados sem Ray Tracing", cfg.floor_gloss_fix, "gloss"),
            ("tg_meshvs", "Mesh as Vertex Shader", "+20% FPS após cache; 1º boot compila ~1.200 PSOs", cfg.mesh_vs, "meshvs"),
            ("tg_prelude", "Prelude Batching", "Agrupa cópias CPU→GPU (-45% preparo)", cfg.prelude_batch, "prelude"),
        ];
        for (key, title, sub, val, tag) in adv_toggles {
            if widgets::toggle_row(r, anim, inp, key, Rect::new(left.x + 12.0, ay, left.w - 24.0, 48.0), title, sub, false, val) {
                match tag {
                    "half" => cfg.half_shadow = !cfg.half_shadow,
                    "gloss" => cfg.floor_gloss_fix = !cfg.floor_gloss_fix,
                    "meshvs" => cfg.mesh_vs = !cfg.mesh_vs,
                    "prelude" => cfg.prelude_batch = !cfg.prelude_batch,
                    _ => {}
                }
            }
            ay += 56.0;
        }

        let right = widgets::panel(r, Rect::new(CONTENT_X + cw + 16.0, y, cw, ch));
        r.text("TRAVAS DE SEGURANÇA (FIXAS)", Rect::new(right.x + 20.0, right.y + 18.0, 280.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

        let mut ky = right.y + 50.0;
        for (i, (k, v, why)) in LOCKED_FLAGS.into_iter().enumerate() {
            if i > 0 {
                r.line(right.x + 20.0, ky - 8.0, right.right() - 20.0, ky - 8.0, 1.0, col(theme::BORDER, 0.06));
            }
            r.text(&format!("{k} = {v}"), Rect::new(right.x + 20.0, ky, right.w - 40.0, 18.0), Font::text(12.0, 600), col(theme::TEXT, 0.96), Align::Left);
            r.text_ellipsis(why, Rect::new(right.x + 20.0, ky + 20.0, right.w - 40.0, 18.0), Font::text(11.0, 400), col(theme::MUTED, 0.88), Align::Left);
            ky += 58.0;
        }
        r.line(right.x + 20.0, ky - 8.0, right.right() - 20.0, ky - 8.0, 1.0, col(theme::BORDER, 0.06));
        r.text("ScreenProbes & Clear = ATIVOS", Rect::new(right.x + 20.0, ky, right.w - 40.0, 18.0), Font::text(12.0, 600), col(theme::OK, 0.96), Align::Left);
        r.text_ellipsis("Iluminação global e céu nunca são removidos pelo launcher.", Rect::new(right.x + 20.0, ky + 20.0, right.w - 40.0, 18.0), Font::text(11.0, 400), col(theme::MUTED, 0.88), Align::Left);
    }

    // Bottom quiet legend + status feedback.
    r.fill_ellipse(CONTENT_X + 4.0, WIN_H - 24.0, 2.8, 2.8, col(theme::CORAL_PINK, 0.92));
    r.text(
        "Aplica ao vivo sem reiniciar o jogo",
        Rect::new(CONTENT_X + 14.0, WIN_H - 34.0, 320.0, 20.0),
        Font::text(11.0, 400),
        col(theme::SUBTLE, 1.0),
        Align::Left,
    );
    if !ui.status.is_empty() {
        r.text_ellipsis(
            &ui.status,
            Rect::new(CONTENT_X + 340.0, WIN_H - 34.0, CONTENT_W - 340.0, 20.0),
            Font::text(11.5, 400),
            col(if ui.status_warn { theme::WARN } else { theme::MUTED }, 0.95),
            Align::Right,
        );
    }
}

fn draw_hardware_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    cfg: &LauncherConfig,
    health: &Health,
    actions: &mut Vec<Action>,
) {
    // 1. Hardware & Caches combined in one crisp, two-column panel.
    let top = widgets::panel(r, Rect::new(CONTENT_X, 54.0, CONTENT_W, 240.0));
    let mid_x = top.x + top.w * 0.5;
    r.line(mid_x, top.y + 18.0, mid_x, top.bottom() - 18.0, 1.0, col(theme::BORDER, 0.07));

    // Left half: Hardware.
    r.text("HARDWARE", Rect::new(top.x + 20.0, top.y + 18.0, 160.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);
    let hw_rows = [
        ("CPU", if health.cpu.is_empty() { "Detectando...".to_owned() } else { health.cpu.clone() }, theme::TEXT),
        ("GPU", if health.gpu.is_empty() { "Detectando...".to_owned() } else { format!("{} ({} MB)", short_gpu(&health.gpu), health.vram_mb) }, theme::TEXT),
        ("Memória", format!("{:.1} GB RAM", health.ram_mb as f64 / 1024.0), theme::TEXT),
        ("Sessão", if health.admin { "Administrador (evite)".to_owned() } else { "Normal (OK)".to_owned() }, if health.admin { theme::ERR } else { theme::OK }),
    ];
    for (i, (k, v, vc)) in hw_rows.into_iter().enumerate() {
        let ry = top.y + 52.0 + i as f32 * 40.0;
        r.text(k, Rect::new(top.x + 20.0, ry, 80.0, 20.0), Font::text(12.0, 400), col(theme::MUTED, 0.92), Align::Left);
        r.text_ellipsis(&v, Rect::new(top.x + 102.0, ry, mid_x - top.x - 122.0, 20.0), Font::text(12.0, 600), col(vc, 0.98), Align::Right);
    }

    // Right half: Caches.
    r.text("CACHES", Rect::new(mid_x + 22.0, top.y + 18.0, 160.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);
    let cache_rows = [
        ("Shader Cache", format!("{:.0} MB · {} arq.", health.shader_mb, health.shader_files), health.shader_mb > 1.0),
        ("AMD DxCache", format!("{:.1} MB", health.dx_mb), !health.admin),
        ("SSD Stream Cache", format!("{:.2} GB · {} arq.", health.stream_gb, health.stream_files), health.stream_ok),
    ];
    for (i, (k, v, ok)) in cache_rows.into_iter().enumerate() {
        let ry = top.y + 52.0 + i as f32 * 40.0;
        r.text(k, Rect::new(mid_x + 22.0, ry, 140.0, 20.0), Font::text(12.0, 400), col(theme::MUTED, 0.92), Align::Left);
        r.text_ellipsis(&v, Rect::new(mid_x + 164.0, ry, top.right() - mid_x - 184.0, 20.0), Font::text(12.0, 600), col(if ok { theme::OK } else { theme::WARN }, 0.96), Align::Right);
    }

    let by = top.bottom() - 46.0;
    if widgets::secondary_btn(r, anim, inp, "hw_rescan", Rect::new(mid_x + 22.0, by, 114.0, 30.0), "Verificar") {
        actions.push(Action::RescanCaches);
    }
    if widgets::secondary_btn(r, anim, inp, "hw_sh", Rect::new(mid_x + 146.0, by, 138.0, 30.0), "Abrir Shaders") {
        actions.push(Action::OpenShaders);
    }
    if widgets::secondary_btn(r, anim, inp, "hw_st", Rect::new(mid_x + 294.0, by, 142.0, 30.0), "Abrir Stream") {
        actions.push(Action::OpenStreamCache);
    }

    // 2. Executables & Folders panel.
    let paths = widgets::panel(r, Rect::new(CONTENT_X, 312.0, CONTENT_W, 250.0));
    r.text("ARQUIVOS E PASTAS", Rect::new(paths.x + 20.0, paths.y + 18.0, 240.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

    let path_rows = [
        ("GTA VI (.exe)", &cfg.game_exe, health.game_ok, Some(Action::BrowseGame), "br_game"),
        ("Motor victory.exe", &cfg.victory_exe, health.victory_ok && health.agility_ok, Some(Action::BrowseVictory), "br_vic"),
        ("Cache SSD Stream", &cfg.stream_cache_dir, health.stream_ok, None, "br_st"),
    ];
    for (i, (label, val, ok, act, key)) in path_rows.into_iter().enumerate() {
        let ry = paths.y + 52.0 + i as f32 * 44.0;
        r.text(label, Rect::new(paths.x + 20.0, ry, 134.0, 30.0), Font::text(12.0, 400), col(theme::MUTED, 0.94), Align::Left);
        let box_r = Rect::new(paths.x + 158.0, ry, paths.w - 294.0, 30.0);
        r.fill_rr(box_r, 7.0, col(theme::BG0, 0.90));
        r.stroke_rr(box_r, 7.0, 1.0, col(if ok { theme::BORDER } else { theme::ERR }, if ok { 0.09 } else { 0.65 }));
        let shown = if val.trim().is_empty() { "Não configurado — clique em Procurar..." } else { val.as_str() };
        let txt_col = if val.trim().is_empty() { theme::SUBTLE } else { theme::TEXT };
        r.text_ellipsis(shown, box_r.inset(6.0), Font::text(11.5, 400), col(txt_col, 0.94), Align::Left);
        if let Some(a) = act {
            if widgets::secondary_btn(r, anim, inp, key, Rect::new(paths.right() - 122.0, ry, 102.0, 30.0), "Procurar...") {
                actions.push(a);
            }
        } else {
            r.text(
                if ok { "OK" } else { "Ausente" },
                Rect::new(paths.right() - 122.0, ry, 102.0, 30.0),
                Font::text(12.0, 600),
                col(if ok { theme::OK } else { theme::WARN }, 0.96),
                Align::Center,
            );
        }
    }

    r.line(paths.x + 20.0, paths.bottom() - 56.0, paths.right() - 20.0, paths.bottom() - 56.0, 1.0, col(theme::BORDER, 0.07));
    let fy = paths.bottom() - 44.0;
    if widgets::secondary_btn(r, anim, inp, "sys_logs", Rect::new(paths.x + 20.0, fy, 126.0, 30.0), "Pasta de Logs") {
        actions.push(Action::OpenLogs);
    }
    if widgets::secondary_btn(r, anim, inp, "sys_skip", Rect::new(paths.x + 156.0, fy, 126.0, 30.0), "Abrir skip.txt") {
        actions.push(Action::OpenSkip);
    }
    if widgets::secondary_btn(r, anim, inp, "sys_cfg", Rect::new(paths.x + 292.0, fy, 170.0, 30.0), "Pasta Config / Banner") {
        actions.push(Action::OpenConfigDir);
    }
}

fn draw_logs_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    actions: &mut Vec<Action>,
) {
    // 1. Single quiet 4-column metrics bar.
    let strip = widgets::panel(r, Rect::new(CONTENT_X, 54.0, CONTENT_W, 78.0));
    let s = &ui.report_summary;
    let cw = CONTENT_W * 0.25;
    let kpis = [
        ("FPS MÉDIO (3D)", if s.samples > 0 { format!("{:.2}", s.mean_fps) } else { "—".into() }, format!("Mediana {:.2} · n={}", s.median_fps, s.samples), theme::TEXT),
        ("FRAMETIME", if s.samples > 0 { format!("{:.1} ms", s.mean_ms) } else { "—".into() }, if s.samples > 0 { format!("p95 {:.1} · p99 {:.1} ms", s.p95_ms, s.p99_ms) } else { "Sem amostras 3D".into() }, theme::TEXT),
        ("MESH-VS", s.vs_mesh.to_string(), if s.peak_shared_mb > 0.0 { format!("DDR3 spill {:.0} MB", s.peak_shared_mb) } else { "pipelines registrados".into() }, theme::TEXT),
        ("ERROS", s.errors.to_string(), if s.errors == 0 { "Nenhum erro".into() } else { "Verificar log".into() }, if s.errors == 0 { theme::OK } else { theme::ERR }),
    ];
    for (i, (label, big, sub, accent)) in kpis.into_iter().enumerate() {
        let kx = strip.x + i as f32 * cw;
        if i > 0 {
            r.line(kx, strip.y + 14.0, kx, strip.bottom() - 14.0, 1.0, col(theme::BORDER, 0.07));
        }
        r.text(label, Rect::new(kx + 18.0, strip.y + 10.0, cw - 28.0, 16.0), Font::text(10.0, 700), col(theme::SUBTLE, 1.0), Align::Left);
        r.text(&big, Rect::new(kx + 18.0, strip.y + 28.0, cw - 28.0, 26.0), Font::text(20.0, 700), col(accent, 1.0), Align::Left);
        r.text_ellipsis(&sub, Rect::new(kx + 18.0, strip.y + 54.0, cw - 28.0, 16.0), Font::text(10.5, 400), col(theme::MUTED, 0.88), Align::Left);
    }

    // 2. Action bar.
    let ay = 148.0;
    if widgets::accent_btn(r, anim, inp, "lg_bench", Rect::new(CONTENT_X, ay, 152.0, 34.0), "Rodar Benchmark") {
        actions.push(Action::Benchmark);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_refresh", Rect::new(CONTENT_X + 162.0, ay, 102.0, 34.0), "Atualizar") {
        actions.push(Action::RefreshReport);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_report", Rect::new(CONTENT_X + 274.0, ay, 134.0, 34.0), "Abrir Relatório") {
        actions.push(Action::OpenLatestReport);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_folder", Rect::new(CONTENT_X + 418.0, ay, 126.0, 34.0), "Pasta de Logs") {
        actions.push(Action::OpenLogs);
    }
    if widgets::secondary_btn(r, anim, inp, "lg_skip", Rect::new(CONTENT_X + 554.0, ay, 122.0, 34.0), "Abrir skip.txt") {
        actions.push(Action::OpenSkip);
    }

    // 3. Monospace log viewer.
    let rc = widgets::panel(r, Rect::new(CONTENT_X, 198.0, CONTENT_W, WIN_H - 222.0));
    let head = if ui.report_path.is_empty() {
        "RELATÓRIO".to_owned()
    } else {
        format!("RELATÓRIO  ·  {}", ui.report_path)
    };
    r.text_ellipsis(&head, Rect::new(rc.x + 18.0, rc.y + 14.0, rc.w - 36.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

    let body = Rect::new(rc.x + 16.0, rc.y + 40.0, rc.w - 32.0, rc.h - 56.0);
    r.fill_rr(body, 8.0, col(theme::BG0, 0.92));
    r.stroke_rr(body, 8.0, 1.0, col(theme::BORDER, 0.07));

    let line_count = ui.report_text.lines().count().max(1) as f32;
    let max_scroll = (line_count * 17.5 - body.h + 44.0).max(0.0);
    if body.contains(inp.mx, inp.my) && inp.wheel != 0.0 {
        ui.scroll = (ui.scroll - inp.wheel * 0.25).clamp(0.0, max_scroll);
    } else if ui.scroll > max_scroll {
        ui.scroll = max_scroll;
    }

    r.clip(body.inset(8.0));
    r.mono_paragraph(&ui.report_text, body.inset(12.0).offset(0.0, -ui.scroll), 11.8, col(theme::TEXT, 0.90));
    r.unclip();
}

fn draw_help_page(
    r: &Res,
    anim: &mut Anim,
    inp: &mut Input,
    ui: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let y = 54.0;
    let h = WIN_H - 80.0;
    let left_w = 480.0;
    let right_x = CONTENT_X + left_w + 16.0;
    let right_w = CONTENT_W - left_w - 16.0;

    // Left panel: 4-step getting started guide.
    let left = widgets::panel(r, Rect::new(CONTENT_X, y, left_w, h));
    r.text("COMO USAR — PASSO A PASSO", Rect::new(left.x + 22.0, left.y + 20.0, 300.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

    let steps = [
        (
            "01",
            "Coloque o D3D12Core.dll",
            "Copie o Microsoft Direct3D 12 Agility SDK (1.620.2+) para a pasta D3D12\\ ao lado do victory.exe. Este projeto não inclui arquivos do jogo.",
        ),
        (
            "02",
            "Aponte os executáveis em Sistema",
            "Abra a aba Sistema e selecione o game_scarlett_master.exe e o victory.exe. Se o victory.exe estiver na mesma pasta do launcher, ele é achado automaticamente.",
        ),
        (
            "03",
            "Abra sempre sem modo Administrador",
            "Rode o launcher em uma sessão normal do Windows. Abrir como Administrador isola o cache AMD DxCache e deixa o carregamento bem mais lento.",
        ),
        (
            "04",
            "Escolha um perfil e clique em JOGAR",
            "Na aba Jogar, selecione Equilibrado (recomendado para RX 580) ou Máximo FPS, ajuste o FrameGen (2x ou 3x) e clique em JOGAR.",
        ),
    ];

    let mut sy = left.y + 58.0;
    for (i, (num, title, desc)) in steps.into_iter().enumerate() {
        if i > 0 {
            r.line(left.x + 22.0, sy - 14.0, left.right() - 22.0, sy - 14.0, 1.0, col(theme::BORDER, 0.06));
        }
        r.text(num, Rect::new(left.x + 22.0, sy, 28.0, 22.0), Font::text(13.0, 700), col(theme::CORAL_PINK, 0.96), Align::Left);
        r.text(title, Rect::new(left.x + 54.0, sy, left.w - 76.0, 22.0), Font::text(13.5, 600), col(theme::TEXT, 1.0), Align::Left);
        r.paragraph(desc, Rect::new(left.x + 54.0, sy + 26.0, left.w - 76.0, 76.0), Font::text(12.0, 400), col(theme::MUTED, 0.94));
        sy += 128.0;
    }

    // Right top panel: In-game tips & system tray.
    let top_h = 304.0;
    let r_top = widgets::panel(r, Rect::new(right_x, y, right_w, top_h));
    r.text("DURANTE O JOGO (AO VIVO)", Rect::new(r_top.x + 22.0, r_top.y + 20.0, 260.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

    let tips = [
        ("Modo baixo uso (0% CPU)", "Ao iniciar o GTA VI, o launcher pausa toda a interface, libera memória e minimiza para a bandeja do Windows."),
        ("Menu rápido na bandeja", "Clique com o botão direito no ícone perto do relógio para trocar FrameGen (Off / 2x / 3x), Nitidez e Luz Ambiente sem fechar o jogo."),
        ("1º boot com Mesh-VS", "Na primeira vez com Mesh-VS ligado, o jogo compila cerca de 1.200 pipelines em disco. Nos boots seguintes o carregamento volta ao normal."),
    ];
    let mut ty = r_top.y + 52.0;
    for (title, body) in tips {
        r.text(title, Rect::new(r_top.x + 22.0, ty, r_top.w - 44.0, 20.0), Font::text(12.5, 600), col(theme::TEXT, 0.98), Align::Left);
        r.paragraph(body, Rect::new(r_top.x + 22.0, ty + 21.0, r_top.w - 44.0, 56.0), Font::text(11.5, 400), col(theme::MUTED, 0.92));
        ty += 80.0;
    }

    // Right bottom panel: Safety locks, custom cover & shortcuts.
    let bot_y = y + top_h + 16.0;
    let r_bot = widgets::panel(r, Rect::new(right_x, bot_y, right_w, h - top_h - 16.0));
    r.text("SEGURANÇA E CAPA CUSTOMIZADA", Rect::new(r_bot.x + 22.0, r_bot.y + 20.0, 300.0, 18.0), Font::text(11.0, 700), col(theme::SUBTLE, 1.0), Align::Left);

    r.paragraph(
        "Travas automáticas: flags que causam crash, explosão de polígonos ou rostos pretos na RX 580 e no i7-2600 (THIN, MESH_PACKED, SKIP_CLEAR) são bloqueadas internamente.",
        Rect::new(r_bot.x + 22.0, r_bot.y + 50.0, r_bot.w - 44.0, 62.0),
        Font::text(11.5, 400),
        col(theme::MUTED, 0.94),
    );
    r.paragraph(
        "Capa própria: salve uma imagem banner.png ou banner.jpg na pasta de configuração do launcher e reabra o programa.",
        Rect::new(r_bot.x + 22.0, r_bot.y + 118.0, r_bot.w - 44.0, 48.0),
        Font::text(11.5, 400),
        col(theme::MUTED, 0.94),
    );

    let by = r_bot.bottom() - 48.0;
    if widgets::secondary_btn(r, anim, inp, "help_sys", Rect::new(r_bot.x + 22.0, by, 164.0, 32.0), "Ir para Sistema") {
        ui.switch_tab(Tab::Hardware, anim);
    }
    if widgets::secondary_btn(r, anim, inp, "help_cfg", Rect::new(r_bot.x + 196.0, by, 198.0, 32.0), "Abrir Pasta Config / Banner") {
        actions.push(Action::OpenConfigDir);
    }
}
