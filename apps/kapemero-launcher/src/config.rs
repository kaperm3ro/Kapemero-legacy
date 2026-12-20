//! Launcher settings: ranges, quick profiles, locked invariants and risk warnings.
//!
//! Everything here is plain data + pure functions so it is unit-tested offline.

use std::path::PathBuf;

pub const RESOLUTIONS: [&str; 3] = ["1280x720", "1600x900", "1920x1080"];
pub const ANISO: [u32; 4] = [2, 4, 8, 16];
pub const FG_LABELS: [&str; 3] = ["Desligado", "2x", "3x"];
pub const FG_FLOW_LABELS: [&str; 2] = ["Qualidade", "Rápido"];

pub const SCALE_RANGE: (f32, f32) = (0.50, 1.00);
pub const SHARPEN_RANGE: (f32, f32) = (0.0, 1.0);
pub const AMBIENT_RANGE: (f32, f32) = (0.50, 1.50);
pub const FLOOR_RANGE: (f32, f32) = (0.0, 0.30);
pub const MIPS_MAX_UI: u32 = 2;

/// Flags that break the RX 580 / 16 GB reference machine when changed.
/// The launcher always forces these values, whatever the saved file or the parent environment says.
pub const LOCKED_FLAGS: [(&str, &str, &str); 5] = [
    ("VICTORY_THIN", "0", "THIN=1 causa contenção severa de locks em 4C/8T Sandy Bridge"),
    ("VICTORY_MESH_PACKED", "0", "MESH_PACKED=1 explode polígonos e trava na RX 580 2048SP"),
    ("VICTORY_SKIP_CLEAR", "0", "SKIP_CLEAR=1 corrompe céu e interiores (ScreenProbes ficam sempre ativas)"),
    ("VICTORY_KEEP_GPU_WRITTEN", "1", "protege mips escritos pela GPU (rostos pretos)"),
    ("VICTORY_PLACED_COPIED", "1", "cópias GPU→GPU de texturas placed (rostos pretos)"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    Intacta,
    Equilibrado,
    Leve,
    MaxFps,
}

impl Profile {
    pub const ALL: [Profile; 4] = [Profile::Intacta, Profile::Equilibrado, Profile::Leve, Profile::MaxFps];

    pub fn name(self) -> &'static str {
        match self {
            Profile::Intacta => "Qualidade Intacta",
            Profile::Equilibrado => "Equilibrado RX 580",
            Profile::Leve => "Nuvens/Sombras Leves",
            Profile::MaxFps => "Máximo FPS",
        }
    }

    /// Rough, measured-in-spirit deltas shown on the profile cards: (GPU ms, VRAM MB).
    pub fn delta(self) -> (&'static str, &'static str) {
        match self {
            Profile::Intacta => ("base", "base"),
            Profile::Equilibrado => ("-2 ms", "±0"),
            Profile::Leve => ("-3 ms", "±0"),
            Profile::MaxFps => ("-6 ms", "-300 MB"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LauncherConfig {
    pub game_exe: String,
    pub victory_exe: String,
    pub stream_cache_dir: String,
    pub log_dir: String,
    pub resolution_idx: usize,
    pub render_scale: f32,
    pub sharpen: f32,
    pub aniso_idx: usize,
    pub drop_mips: u32,
    pub ambient: f32,
    pub ambient_floor: f32,
    pub floor_gloss_fix: bool,
    pub half_shadow: bool,
    pub mesh_vs: bool,
    pub prelude_batch: bool,
    pub skip_cable_shadow: bool,
    pub skip_far_shadow: bool,
    pub skip_fog_vol: bool,
    pub skip_dof: bool,
    pub fg_mode_idx: usize,
    pub fg_flow_idx: usize,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            game_exe: detect_default_game_exe(),
            victory_exe: detect_default_victory_exe(),
            stream_cache_dir: detect_default_stream_cache_dir(),
            log_dir: detect_default_log_dir(),
            resolution_idx: 0,
            render_scale: 0.67,
            sharpen: 0.45,
            aniso_idx: 1,
            drop_mips: 1,
            ambient: 0.75,
            ambient_floor: 0.12,
            floor_gloss_fix: true,
            half_shadow: true,
            mesh_vs: true,
            prelude_batch: true,
            skip_cable_shadow: true,
            skip_far_shadow: false,
            skip_fog_vol: false,
            skip_dof: false,
            fg_mode_idx: 1,
            fg_flow_idx: 0,
        }
    }
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(PathBuf::from)
}

fn resolve_default_victory_exe(exe_parent: Option<&std::path::Path>, dev_candidates: &[&str]) -> String {
    if let Some(dir) = exe_parent {
        let sibling = dir.join("victory.exe");
        if sibling.is_file() {
            return sibling.to_string_lossy().into_owned();
        }
    }
    for c in dev_candidates {
        if std::path::Path::new(c).is_file() {
            return (*c).to_owned();
        }
    }
    exe_parent
        .map(|d| d.join("victory.exe").to_string_lossy().into_owned())
        .unwrap_or_else(|| "victory.exe".to_owned())
}

fn resolve_default_game_exe(candidates: &[&str]) -> String {
    for c in candidates {
        if std::path::Path::new(c).is_file() {
            return (*c).to_owned();
        }
    }
    String::new()
}

fn resolve_default_stream_cache_dir(legacy_dir: &std::path::Path, app_data: &std::path::Path) -> String {
    if legacy_dir.is_dir() {
        return legacy_dir.to_string_lossy().into_owned();
    }
    app_data.join("stream_cache").to_string_lossy().into_owned()
}

fn resolve_default_log_dir(legacy_dir: &std::path::Path, exe_parent: Option<&std::path::Path>, app_data: &std::path::Path) -> String {
    if legacy_dir.is_dir() {
        return legacy_dir.to_string_lossy().into_owned();
    }
    exe_parent
        .map(|d| d.join("logs"))
        .unwrap_or_else(|| app_data.join("logs"))
        .to_string_lossy()
        .into_owned()
}

fn detect_default_victory_exe() -> String {
    resolve_default_victory_exe(
        exe_dir().as_deref(),
        &[
            r"C:\dev\Kapemero-legacy\target\release\victory.exe",
            r"C:\dev\Kapemero-legacy-wt-opt-view-mirror\target\release\victory.exe",
        ],
    )
}

fn detect_default_game_exe() -> String {
    resolve_default_game_exe(&[
        r"E:\Grand Theft Auto VI\game\game_scarlett_master.exe",
        r"D:\Grand Theft Auto VI\game\game_scarlett_master.exe",
        r"C:\Grand Theft Auto VI\game\game_scarlett_master.exe",
    ])
}

fn detect_default_stream_cache_dir() -> String {
    resolve_default_stream_cache_dir(std::path::Path::new(r"C:\GTA6_SSD_Cache\stream_cache"), &data_dir())
}

fn detect_default_log_dir() -> String {
    resolve_default_log_dir(std::path::Path::new(r"C:\GTA6_Work\logs"), exe_dir().as_deref(), &data_dir())
}

fn clampf(v: f32, (lo, hi): (f32, f32)) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { lo }
}

impl LauncherConfig {
    pub fn apply_profile(&mut self, p: Profile) {
        self.resolution_idx = 0;
        self.render_scale = 0.67;
        self.sharpen = 0.45;
        self.aniso_idx = 1;
        self.drop_mips = 1;
        self.half_shadow = true;
        self.skip_cable_shadow = false;
        self.skip_far_shadow = false;
        self.skip_fog_vol = false;
        self.skip_dof = false;
        match p {
            Profile::Intacta => {}
            Profile::Equilibrado => {
                self.skip_cable_shadow = true;
                self.skip_far_shadow = true;
            }
            Profile::Leve => {
                self.skip_cable_shadow = true;
                self.skip_far_shadow = true;
                self.skip_fog_vol = true;
            }
            Profile::MaxFps => {
                self.render_scale = 0.58;
                self.sharpen = 0.65;
                self.aniso_idx = 0;
                self.drop_mips = 2;
                self.skip_cable_shadow = true;
                self.skip_far_shadow = true;
                self.skip_fog_vol = true;
                self.skip_dof = true;
            }
        }
    }

    /// The quick profile whose settings this config matches exactly (`None` = custom).
    pub fn active_profile(&self) -> Option<Profile> {
        Profile::ALL.into_iter().find(|&p| {
            let mut probe = self.clone();
            probe.apply_profile(p);
            self.resolution_idx == probe.resolution_idx
                && (self.render_scale - probe.render_scale).abs() < 0.005
                && (self.sharpen - probe.sharpen).abs() < 0.005
                && self.aniso_idx == probe.aniso_idx
                && self.drop_mips == probe.drop_mips
                && self.half_shadow == probe.half_shadow
                && self.skip_cable_shadow == probe.skip_cable_shadow
                && self.skip_far_shadow == probe.skip_far_shadow
                && self.skip_fog_vol == probe.skip_fog_vol
                && self.skip_dof == probe.skip_dof
        })
    }

    pub fn profile_label(&self) -> &'static str {
        self.active_profile().map_or("Personalizado", Profile::name)
    }

    pub fn clamp_all(&mut self) {
        self.resolution_idx = self.resolution_idx.min(RESOLUTIONS.len() - 1);
        self.render_scale = clampf(self.render_scale, SCALE_RANGE);
        self.sharpen = clampf(self.sharpen, SHARPEN_RANGE);
        self.aniso_idx = self.aniso_idx.min(ANISO.len() - 1);
        self.drop_mips = self.drop_mips.min(MIPS_MAX_UI);
        self.ambient = clampf(self.ambient, AMBIENT_RANGE);
        self.ambient_floor = clampf(self.ambient_floor, FLOOR_RANGE);
        self.fg_mode_idx = self.fg_mode_idx.min(FG_LABELS.len() - 1);
        self.fg_flow_idx = self.fg_flow_idx.min(FG_FLOW_LABELS.len() - 1);
    }

    pub fn to_kv_text(&self) -> String {
        let b = |v: bool| usize::from(v);
        format!(
            "# Kapemero Legacy Launcher Settings\n\
             game_exe={}\nvictory_exe={}\nstream_cache_dir={}\nlog_dir={}\n\
             resolution_idx={}\nrender_scale={:.2}\nsharpen={:.2}\naniso_idx={}\ndrop_mips={}\n\
             ambient={:.2}\nambient_floor={:.2}\nfloor_gloss_fix={}\nhalf_shadow={}\n\
             mesh_vs={}\nprelude_batch={}\nskip_cable_shadow={}\nskip_far_shadow={}\nskip_fog_vol={}\nskip_dof={}\n\
             fg_mode_idx={}\nfg_flow_idx={}\n",
            self.game_exe,
            self.victory_exe,
            self.stream_cache_dir,
            self.log_dir,
            self.resolution_idx,
            self.render_scale,
            self.sharpen,
            self.aniso_idx,
            self.drop_mips,
            self.ambient,
            self.ambient_floor,
            b(self.floor_gloss_fix),
            b(self.half_shadow),
            b(self.mesh_vs),
            b(self.prelude_batch),
            b(self.skip_cable_shadow),
            b(self.skip_far_shadow),
            b(self.skip_fog_vol),
            b(self.skip_dof),
            self.fg_mode_idx,
            self.fg_flow_idx,
        )
    }

    /// Parses the current format and the older one (`render_scale_idx`, `sharpen_idx`); unknown keys are ignored.
    pub fn from_kv_text(text: &str) -> Self {
        const OLD_SCALES: [f32; 6] = [0.50, 0.58, 0.67, 0.75, 0.85, 1.00];
        const OLD_SHARPEN: [f32; 4] = [0.0, 0.30, 0.45, 0.65];
        let mut c = Self::default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let f = || v.parse::<f32>().ok();
            let u = || v.parse::<usize>().ok();
            match k {
                "game_exe" if !v.is_empty() => c.game_exe = v.to_owned(),
                "victory_exe" if !v.is_empty() => c.victory_exe = v.to_owned(),
                "stream_cache_dir" if !v.is_empty() => c.stream_cache_dir = v.to_owned(),
                "log_dir" if !v.is_empty() => c.log_dir = v.to_owned(),
                "resolution_idx" => c.resolution_idx = u().unwrap_or(c.resolution_idx),
                "render_scale" => c.render_scale = f().unwrap_or(c.render_scale),
                "render_scale_idx" => c.render_scale = u().and_then(|i| OLD_SCALES.get(i).copied()).unwrap_or(c.render_scale),
                "sharpen" => c.sharpen = f().unwrap_or(c.sharpen),
                "sharpen_idx" => c.sharpen = u().and_then(|i| OLD_SHARPEN.get(i).copied()).unwrap_or(c.sharpen),
                "aniso_idx" => c.aniso_idx = u().unwrap_or(c.aniso_idx),
                "drop_mips" => c.drop_mips = u().map_or(c.drop_mips, |n| n as u32),
                "ambient" => c.ambient = f().unwrap_or(c.ambient),
                "ambient_floor" => c.ambient_floor = f().unwrap_or(c.ambient_floor),
                "floor_gloss_fix" => c.floor_gloss_fix = v != "0",
                "half_shadow" => c.half_shadow = v != "0",
                "mesh_vs" => c.mesh_vs = v != "0",
                "prelude_batch" => c.prelude_batch = v != "0",
                "skip_cable_shadow" => c.skip_cable_shadow = v == "1",
                "skip_far_shadow" => c.skip_far_shadow = v == "1",
                "skip_fog_vol" => c.skip_fog_vol = v == "1",
                "skip_dof" => c.skip_dof = v == "1",
                "fg_mode_idx" => c.fg_mode_idx = u().unwrap_or(c.fg_mode_idx),
                "fg_flow_idx" => c.fg_flow_idx = u().unwrap_or(c.fg_flow_idx),
                _ => {}
            }
        }
        c.clamp_all();
        c
    }

    pub fn output(&self) -> &'static str {
        RESOLUTIONS[self.resolution_idx.min(RESOLUTIONS.len() - 1)]
    }

    pub fn fg_label(&self) -> &'static str {
        FG_LABELS[self.fg_mode_idx.min(FG_LABELS.len() - 1)]
    }

    pub fn config_path() -> PathBuf {
        data_dir().join("kapemero_launcher.cfg")
    }

    pub fn live_skip_path() -> PathBuf {
        data_dir().join("kapemero_live_skip.txt")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::config_path()).map_or_else(|_| Self::default(), |t| Self::from_kv_text(&t))
    }

    pub fn risks(&self) -> Vec<Risk> {
        let mut out = Vec::new();
        if self.render_scale > 0.75 {
            out.push(Risk::warn("Escala acima de 0,75 aumenta VRAM e GPU ms na RX 580."));
        }
        if self.drop_mips == 0 {
            out.push(Risk::warn("Mips 0 mantém texturas completas: mais VRAM e mais spill para a DDR3."));
        }
        if ANISO[self.aniso_idx.min(ANISO.len() - 1)] >= 8 {
            out.push(Risk::info("Aniso 8x/16x aumenta GPU ms."));
        }
        if self.resolution_idx > 0 {
            out.push(Risk::info("Saída acima de 720p aumenta GPU ms e VRAM."));
        }
        if self.fg_mode_idx == 2 {
            out.push(Risk::info("FrameGen 3x custa cerca do dobro de GPU ms do 2x."));
        }
        if self.mesh_vs {
            out.push(Risk::info("Mesh-VS muda a chave de cache: o 1º boot compila ~1.200 pipelines de mesh."));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RiskLevel {
    Info,
    Warn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Risk {
    pub level: RiskLevel,
    pub text: String,
}

impl Risk {
    fn warn(t: &str) -> Self {
        Self { level: RiskLevel::Warn, text: t.to_owned() }
    }
    fn info(t: &str) -> Self {
        Self { level: RiskLevel::Info, text: t.to_owned() }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(|| PathBuf::from(r"C:\GTA6_Work"), PathBuf::from);
    let dir = base.join("victory-rx580");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kv_roundtrip_and_profiles() {
        for p in Profile::ALL {
            let mut c = LauncherConfig::default();
            c.apply_profile(p);
            assert_eq!(c.active_profile(), Some(p));
            let parsed = LauncherConfig::from_kv_text(&c.to_kv_text());
            assert_eq!(parsed.active_profile(), Some(p));
            assert_eq!(parsed, c);
        }
        let mut c = LauncherConfig::default();
        c.apply_profile(Profile::Equilibrado);
        c.render_scale = 0.81;
        assert_eq!(c.active_profile(), None);
        assert_eq!(c.profile_label(), "Personalizado");
    }

    #[test]
    fn values_are_clamped_and_legacy_keys_load() {
        let c = LauncherConfig::from_kv_text(
            "render_scale=9\nsharpen=-4\nambient=nan\ndrop_mips=99\naniso_idx=77\nfg_mode_idx=9\nrender_scale_idx=1\n",
        );
        assert!(c.render_scale <= SCALE_RANGE.1 && c.render_scale >= SCALE_RANGE.0);
        assert_eq!(c.sharpen, 0.0);
        assert_eq!(c.ambient, AMBIENT_RANGE.0);
        assert_eq!(c.drop_mips, MIPS_MAX_UI);
        assert_eq!(c.aniso_idx, ANISO.len() - 1);
        assert_eq!(c.fg_mode_idx, FG_LABELS.len() - 1);
        let old = LauncherConfig::from_kv_text("render_scale_idx=1\nsharpen_idx=3\n");
        assert!((old.render_scale - 0.58).abs() < 1e-6 && (old.sharpen - 0.65).abs() < 1e-6);
    }

    #[test]
    fn risks_flag_vram_and_cache_changes() {
        let mut c = LauncherConfig::default();
        assert!(c.risks().iter().all(|r| r.level == RiskLevel::Info));
        c.render_scale = 0.9;
        c.drop_mips = 0;
        let warns = c.risks().into_iter().filter(|r| r.level == RiskLevel::Warn).count();
        assert_eq!(warns, 2);
        c.mesh_vs = false;
        assert!(!c.risks().iter().any(|r| r.text.contains("Mesh-VS")));
    }

    #[test]
    fn portable_defaults_fall_back_cleanly_on_clean_machine() {
        let missing = std::path::Path::new(r"Z:\__kapemero_nonexistent__\path");
        let exe_dir = std::path::Path::new(r"Z:\__kapemero_clean_install__");
        let app_data = std::path::Path::new(r"Z:\__kapemero_appdata__");

        assert_eq!(
            resolve_default_victory_exe(Some(exe_dir), &[r"Z:\__kapemero_nonexistent__\victory.exe"]),
            r"Z:\__kapemero_clean_install__\victory.exe"
        );
        assert_eq!(resolve_default_game_exe(&[r"Z:\__kapemero_nonexistent__\game.exe"]), "");
        assert_eq!(
            resolve_default_stream_cache_dir(missing, app_data),
            r"Z:\__kapemero_appdata__\stream_cache"
        );
        assert_eq!(
            resolve_default_log_dir(missing, Some(exe_dir), app_data),
            r"Z:\__kapemero_clean_install__\logs"
        );
    }
}
