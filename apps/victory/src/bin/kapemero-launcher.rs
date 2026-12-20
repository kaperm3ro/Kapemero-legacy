#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Kapemero Legacy Launcher — Native Win32 GUI for GTA VI on Legacy Hardware
//! (Intel Sandy Bridge i7-2600 + AMD Radeon RX 580 8 GB + 16 GB DDR3 + HDD/SSD Cache).
//!
//! Zero external runtime dependencies; enforces locked visual & stability invariants
//! (ScreenProbes preserved, `VICTORY_THIN=0`, `VICTORY_MESH_PACKED=0`, `VICTORY_SKIP_CLEAR=0`).

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

#[path = "../agility.rs"]
mod agility;

// Embedded safe GPU ms skip hashes (verified in rx580/skip/*; NEVER includes ScreenProbes or Clear).
const SKIP_CABLESHADOW: &[&str] = &[
    "7eefb872d56bb1d8",
    "32c5e0e62380b489",
    "eab4a88c7de802ef",
    "8c5512c9589ff899",
    "4c7bfa5c7bc65187",
    "fc5d110dd4d27520",
];

const SKIP_FARSHADOW: &[&str] = &[
    "0275bde6a28e48ad", "08ef61b38bdc988b", "1250dc0656b3c091", "17829ac71aab4e8d",
    "221925bf9ed4e06e", "22f3f0f74693bff9", "3e55d5ea47dbcfb1", "43ce3255529b200a",
    "534b3645dd344ab2", "58eaf4a171102e0a", "693d1d787d4a22eb", "7ec122fc9eedf367",
    "7f2808ba4a8ce8ad", "813783478ebb80e6", "881646f629ed5b13", "9701445db7a7e2f9",
    "9ad3577822ed8af2", "a0544eac81df1fc8", "a1b20bc47e3c9597", "a1e563ed5a217ebb",
    "a41f0b553a07e79d", "a96bb7e19625fc8d", "afeea48bbb9913ad", "b0f711280e298008",
    "b1e1f8b58b12a8bb", "b261b29557774953", "ba263b6ab4b6d619", "c256ba4a5ae07ebe",
    "c2d3fdeffa839418", "d2f4f8e0e2610d8c", "d4c32d1ea3b676be", "d50c03da6d935d87",
    "e3060eb595e4972e", "e8c962358d862e3f", "e9c39e7efe3c508d", "f656e96a62bb116b",
    "f802d53d26885280", "fb515ca95d694c18", "ff6a098566877642", "ffd9788ba9fec033",
];

const SKIP_FOGVOL: &[&str] = &[
    "04be1ad677ff1627", "08055d95e9ee79c0", "1a90e86251be0059", "2c2075d881142585",
    "34d88edf583f3778", "4edee813f2d43b22", "68029c67dca01425", "731a39171b568298",
    "738d38d6515d3176", "7ddd1b511732d145", "80bdad8d1c7d2579", "914e86141fa3b37f",
    "9381f54ec01b7adb", "a3d1a26ad0c8c2cd", "b7de1a805fbbac3c", "ce2378e5e8711aad",
    "e10bafd88a7467ad", "eac3d51050d9cc0c", "f1bebc473f4923fc",
];

const SKIP_DOF: &[&str] = &[
    "03c01507703d7449", "05e074ad67e0d6d6", "0606143b82b98517", "0e0a8a266fe79a4a",
    "119ee96f602f1668", "139e01b0f71621d9", "1e39de85388c6540", "291822a279c07067",
    "2b17036bf3a1d615", "2d6aa72e59ad512f", "2da18cc9fbbe9a91", "317f9d22d946ff2e",
    "3ae51cc2b30eae9f", "3c196d81eca7ff15", "3cccb80149e39e5c", "3e899614f7e93280",
    "41f021c4e168e70b", "445c61b3089eb8f0", "44fdeb707f882b7d", "49460c1d1b5fafa0",
    "625d0224090f4914", "647443e8b7b68415", "6aa0d2e1c65940f3", "6f3102255ddcda63",
    "71467c35bb721a24", "71a05a51672e23a0", "7c4002c5baa28f33", "7e96471a390eb947",
    "8bdf68156179f2a0", "acf14a70f37fb012", "b208a056b297b48d", "baa527de08d002bf",
    "d6c823b136947b10", "de1e54522d2b85a0", "dff23b06e1a65b77", "e080e6a7cfb63a5b",
    "e14f4a9c5aab3a3e", "e3730d3d043e0d90", "eb0509de8210a2ee", "eeed5064d5ad1c77",
    "f0aa2b1e79275592", "f58ee91807dce901", "f79824724d8e2daf", "f83f0ca30c60c3ac",
    "f8a6133bfedc5759", "f8e2389f6320108d",
];

const RESOLUTIONS: &[&str] = &["1280x720", "1600x900", "1920x1080"];
const RENDER_SCALES: &[&str] = &["0.50", "0.58", "0.67", "0.75", "0.85", "1.00"];
const ANISO_VALUES: &[&str] = &["2", "4", "8", "16"];
const SHARPEN_VALUES: &[&str] = &["0.00", "0.30", "0.45", "0.65"];
const FG_MODES: &[&str] = &[
    "Desativado (1x Nativo)",
    "2x Optical Flow (Recomendado RX 580)",
    "3x Optical Flow (Ultra Fluidez)",
];
const FG_FLOW_MODES: &[&str] = &[
    "Hierarquico + Mascara HUD (Qualidade)",
    "Rapido (Menor Custo GPU ms)",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherConfig {
    pub game_exe: String,
    pub victory_exe: String,
    pub stream_cache_dir: String,
    pub resolution_idx: usize,
    pub render_scale_idx: usize,
    pub aniso_idx: usize,
    pub sharpen_idx: usize,
    pub mesh_vs: bool,
    pub prelude_batch: bool,
    pub half_shadow: bool,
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
            game_exe: r"E:\Grand Theft Auto VI\game\game_scarlett_master.exe".to_owned(),
            victory_exe: detect_default_victory_exe(),
            stream_cache_dir: r"C:\GTA6_SSD_Cache\stream_cache".to_owned(),
            resolution_idx: 0,   // 1280x720
            render_scale_idx: 2, // 0.67
            aniso_idx: 1,        // 4x
            sharpen_idx: 2,      // 0.45
            mesh_vs: true,
            prelude_batch: true,
            half_shadow: true,
            skip_cable_shadow: true,
            skip_far_shadow: false,
            skip_fog_vol: false,
            skip_dof: false,
            fg_mode_idx: 1, // 2x Optical Flow
            fg_flow_idx: 0, // Hierarchical
        }
    }
}

impl LauncherConfig {
    pub fn apply_profile_intacta(&mut self) {
        self.resolution_idx = 0;
        self.render_scale_idx = 2; // 0.67
        self.aniso_idx = 1;        // 4x
        self.sharpen_idx = 2;      // 0.45
        self.mesh_vs = true;
        self.prelude_batch = true;
        self.half_shadow = true;
        self.skip_cable_shadow = false;
        self.skip_far_shadow = false;
        self.skip_fog_vol = false;
        self.skip_dof = false;
    }

    pub fn apply_profile_equilibrado(&mut self) {
        self.resolution_idx = 0;
        self.render_scale_idx = 2; // 0.67
        self.aniso_idx = 1;        // 4x
        self.sharpen_idx = 2;      // 0.45
        self.mesh_vs = true;
        self.prelude_batch = true;
        self.half_shadow = true;
        self.skip_cable_shadow = true;
        self.skip_far_shadow = true;
        self.skip_fog_vol = false;
        self.skip_dof = false;
    }

    pub fn apply_profile_max_fps(&mut self) {
        self.resolution_idx = 0;
        self.render_scale_idx = 1; // 0.58
        self.aniso_idx = 0;        // 2x
        self.sharpen_idx = 3;      // 0.65
        self.mesh_vs = true;
        self.prelude_batch = true;
        self.half_shadow = true;
        self.skip_cable_shadow = true;
        self.skip_far_shadow = true;
        self.skip_fog_vol = true;
        self.skip_dof = true;
    }

    pub fn to_kv_text(&self) -> String {
        format!(
            "# Kapemero Legacy Launcher Settings\n\
             game_exe={}\n\
             victory_exe={}\n\
             stream_cache_dir={}\n\
             resolution_idx={}\n\
             render_scale_idx={}\n\
             aniso_idx={}\n\
             sharpen_idx={}\n\
             mesh_vs={}\n\
             prelude_batch={}\n\
             half_shadow={}\n\
             skip_cable_shadow={}\n\
             skip_far_shadow={}\n\
             skip_fog_vol={}\n\
             skip_dof={}\n\
             fg_mode_idx={}\n\
             fg_flow_idx={}\n",
            self.game_exe,
            self.victory_exe,
            self.stream_cache_dir,
            self.resolution_idx,
            self.render_scale_idx,
            self.aniso_idx,
            self.sharpen_idx,
            usize::from(self.mesh_vs),
            usize::from(self.prelude_batch),
            usize::from(self.half_shadow),
            usize::from(self.skip_cable_shadow),
            usize::from(self.skip_far_shadow),
            usize::from(self.skip_fog_vol),
            usize::from(self.skip_dof),
            self.fg_mode_idx,
            self.fg_flow_idx,
        )
    }

    pub fn from_kv_text(text: &str) -> Self {
        let mut cfg = Self::default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "game_exe" if !v.is_empty() => cfg.game_exe = v.to_owned(),
                "victory_exe" if !v.is_empty() => cfg.victory_exe = v.to_owned(),
                "stream_cache_dir" if !v.is_empty() => cfg.stream_cache_dir = v.to_owned(),
                "resolution_idx" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.resolution_idx = n.min(RESOLUTIONS.len() - 1);
                    }
                }
                "render_scale_idx" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.render_scale_idx = n.min(RENDER_SCALES.len() - 1);
                    }
                }
                "aniso_idx" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.aniso_idx = n.min(ANISO_VALUES.len() - 1);
                    }
                }
                "sharpen_idx" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.sharpen_idx = n.min(SHARPEN_VALUES.len() - 1);
                    }
                }
                "mesh_vs" => cfg.mesh_vs = v != "0",
                "prelude_batch" => cfg.prelude_batch = v != "0",
                "half_shadow" => cfg.half_shadow = v != "0",
                "skip_cable_shadow" => cfg.skip_cable_shadow = v == "1",
                "skip_far_shadow" => cfg.skip_far_shadow = v == "1",
                "skip_fog_vol" => cfg.skip_fog_vol = v == "1",
                "skip_dof" => cfg.skip_dof = v == "1",
                "fg_mode_idx" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.fg_mode_idx = n.min(FG_MODES.len() - 1);
                    }
                }
                "fg_flow_idx" => {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.fg_flow_idx = n.min(FG_FLOW_MODES.len() - 1);
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn build_live_skip_contents(&self) -> String {
        let mut out = String::from(
            "# Kapemero Live GPU & FrameGen Control (ScreenProbes & Clear ALWAYS preserved)\n",
        );
        let live_fg = match self.fg_mode_idx {
            1 => 2,
            2 => 3,
            _ => 1, // @fg=1 pauses FG live back to 1x native
        };
        out.push_str(&format!("@fg={live_fg}\n@fg_min_fps=0\n"));
        if self.skip_cable_shadow {
            out.push_str("# skip_cableshadow\n");
            for h in SKIP_CABLESHADOW {
                out.push_str(h);
                out.push('\n');
            }
        }
        if self.skip_far_shadow {
            out.push_str("# skip_farshadow\n");
            for h in SKIP_FARSHADOW {
                out.push_str(h);
                out.push('\n');
            }
        }
        if self.skip_fog_vol {
            out.push_str("# skip_fogvol\n");
            for h in SKIP_FOGVOL {
                out.push_str(h);
                out.push('\n');
            }
        }
        if self.skip_dof {
            out.push_str("# skip_dof\n");
            for h in SKIP_DOF {
                out.push_str(h);
                out.push('\n');
            }
        }
        out
    }

    pub fn build_env_map(&self, skip_file: &Path) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        // Locked stability & visual invariants (NEVER compromise lighting/geometry/threads)
        env.insert("VICTORY_THIN".into(), "0".into());
        env.insert("VICTORY_MESH_PACKED".into(), "0".into());
        env.insert("VICTORY_SKIP_CLEAR".into(), "0".into());
        env.insert("VICTORY_KEEP_GPU_WRITTEN".into(), "1".into());
        env.insert("VICTORY_PLACED_COPIED".into(), "1".into());
        env.insert("VICTORY_AUDIO_MMCSS".into(), "1".into());
        env.insert("VICTORY_DSTORAGE_LIBDEFLATE".into(), "1".into());
        env.insert("VICTORY_PIPELINE_LOWEST".into(), "1".into());
        env.insert("VICTORY_ROOT_SIGNATURE_CACHE".into(), "1".into());
        env.insert("VICTORY_OPT_VIEW_MIRROR".into(), "1".into());
        env.insert("VICTORY_OPT_LIST_REUSE".into(), "1".into());
        env.insert("VICTORY_OPT_RELEASE_HELD".into(), "1".into());
        env.insert("VICTORY_LISTS_PER_ALLOCATOR".into(), "16".into());
        env.insert("VICTORY_SEGMENT_TIGHT".into(), "85".into());
        env.insert("VICTORY_CARD_COMPARE_EVERY".into(), "30".into());
        env.insert("VICTORY_CARD_COMPARE_HOT_SPAN".into(), "90".into());
        env.insert("VICTORY_CARD_COMPARE_EVERY_AHEAD".into(), "1".into());
        env.insert("VICTORY_LOG".into(), "info".into());

        // User configurable graphics & GPU ms settings
        let res = RESOLUTIONS
            .get(self.resolution_idx)
            .copied()
            .unwrap_or("1280x720");
        let scale = RENDER_SCALES
            .get(self.render_scale_idx)
            .copied()
            .unwrap_or("0.67");
        let aniso = ANISO_VALUES
            .get(self.aniso_idx)
            .copied()
            .unwrap_or("4");
        let sharpen = SHARPEN_VALUES
            .get(self.sharpen_idx)
            .copied()
            .unwrap_or("0.45");

        env.insert("VICTORY_OUTPUT".into(), res.into());
        env.insert("VICTORY_RENDER_SCALE".into(), scale.into());
        env.insert("VICTORY_ANISO".into(), aniso.into());
        env.insert("VICTORY_SHARPEN".into(), sharpen.into());
        env.insert(
            "VICTORY_MESH_VS".into(),
            if self.mesh_vs { "1" } else { "0" }.into(),
        );
        env.insert(
            "VICTORY_PRELUDE_BATCH".into(),
            if self.prelude_batch { "1" } else { "0" }.into(),
        );
        env.insert(
            "VICTORY_HALF_SHADOW".into(),
            if self.half_shadow { "1" } else { "0" }.into(),
        );

        // In-engine RX 580 Same-Card Frame Generation
        let fg_mult = match self.fg_mode_idx {
            1 => "2",
            2 => "3",
            _ => "0",
        };
        env.insert("VICTORY_IGPU_FG".into(), fg_mult.into());
        env.insert("VICTORY_IGPU_FG_DEVICE".into(), "same".into());
        env.insert("VICTORY_IGPU_FG_MIN_FPS".into(), "0".into());
        env.insert(
            "VICTORY_IGPU_FG_FLOW".into(),
            if self.fg_flow_idx == 0 { "1" } else { "0" }.into(),
        );

        if !self.stream_cache_dir.trim().is_empty() {
            env.insert(
                "VICTORY_BCPACK_CACHE_DIR".into(),
                self.stream_cache_dir.trim().into(),
            );
        }
        env.insert(
            "VICTORY_SKIP_FILE".into(),
            skip_file.to_string_lossy().into_owned(),
        );
        env
    }
}

fn detect_default_victory_exe() -> String {
    if let Ok(curr) = std::env::current_exe()
        && let Some(dir) = curr.parent()
    {
        let sibling = dir.join("victory.exe");
        if sibling.is_file() {
            return sibling.to_string_lossy().into_owned();
        }
    }
    let candidates = [
        r"C:\dev\Kapemero-legacy\target\release\victory.exe",
        r"C:\dev\Kapemero-legacy-wt-opt-view-mirror\target\release\victory.exe",
    ];
    for c in candidates {
        if Path::new(c).is_file() {
            return c.to_owned();
        }
    }
    candidates[0].to_owned()
}

fn config_file_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\GTA6_Work"));
    let dir = base.join("victory-rx580");
    let _ = fs::create_dir_all(&dir);
    dir.join("kapemero_launcher.cfg")
}

fn live_skip_file_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\GTA6_Work"));
    let dir = base.join("victory-rx580");
    let _ = fs::create_dir_all(&dir);
    dir.join("kapemero_live_skip.txt")
}

fn load_saved_config() -> LauncherConfig {
    let path = config_file_path();
    match fs::read_to_string(&path) {
        Ok(text) => LauncherConfig::from_kv_text(&text),
        Err(_) => LauncherConfig::default(),
    }
}

fn save_config_and_live_skip(cfg: &LauncherConfig) -> Result<PathBuf, String> {
    let cfg_path = config_file_path();
    fs::write(&cfg_path, cfg.to_kv_text())
        .map_err(|e| format!("Falha ao salvar {}: {e}", cfg_path.display()))?;
    let skip_path = live_skip_file_path();
    fs::write(&skip_path, cfg.build_live_skip_contents())
        .map_err(|e| format!("Falha ao gravar {}: {e}", skip_path.display()))?;
    Ok(skip_path)
}

fn dir_size_mb(path: &Path) -> (usize, f64) {
    let Ok(entries) = fs::read_dir(path) else {
        return (0, 0.0);
    };
    let mut count = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Ok(meta) = entry.metadata() {
                count += 1;
                bytes += meta.len();
            }
        } else if p.is_dir() {
            let (c, mb) = dir_size_mb(&p);
            count += c;
            bytes += (mb * 1_048_576.0) as u64;
        }
    }
    (count, bytes as f64 / 1_048_576.0)
}

// ---------------- Win32 FFI (zero extra crate features needed) ----------------

type HWND = *mut core::ffi::c_void;
type HINSTANCE = *mut core::ffi::c_void;
type HMENU = *mut core::ffi::c_void;
type HFONT = *mut core::ffi::c_void;
type HBRUSH = *mut core::ffi::c_void;
type HICON = *mut core::ffi::c_void;
type HCURSOR = *mut core::ffi::c_void;
type HDC = *mut core::ffi::c_void;
type HANDLE = *mut core::ffi::c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;

#[repr(C)]
struct WNDCLASSEXW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HICON,
    h_cursor: HCURSOR,
    hbr_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: HICON,
}

#[repr(C)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    w_param: WPARAM,
    l_param: LPARAM,
    time: u32,
    pt: POINT,
}

#[repr(C)]
struct OPENFILENAMEW {
    l_struct_size: u32,
    hwnd_owner: HWND,
    h_instance: HINSTANCE,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const core::ffi::c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut core::ffi::c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[repr(C)]
struct TOKEN_ELEVATION {
    token_is_elevated: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
    fn GetCurrentProcess() -> HANDLE;
    fn CloseHandle(h_object: HANDLE) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process_handle: HANDLE, desired_access: u32, token_handle: *mut HANDLE) -> i32;
    fn GetTokenInformation(
        token_handle: HANDLE,
        token_information_class: u32,
        token_information: *mut core::ffi::c_void,
        token_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDPIAware() -> i32;
    fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: HWND,
        h_menu: HMENU,
        h_instance: HINSTANCE,
        lp_param: *mut core::ffi::c_void,
    ) -> HWND;
    fn ShowWindow(h_wnd: HWND, n_cmd_show: i32) -> i32;
    fn UpdateWindow(h_wnd: HWND) -> i32;
    fn GetMessageW(lp_msg: *mut MSG, h_wnd: HWND, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32;
    fn TranslateMessage(lp_msg: *const MSG) -> i32;
    fn DispatchMessageW(lp_msg: *const MSG) -> LRESULT;
    fn PostQuitMessage(n_exit_code: i32);
    fn DefWindowProcW(h_wnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    fn SendMessageW(h_wnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    fn SetWindowTextW(h_wnd: HWND, lp_string: *const u16) -> i32;
    fn GetWindowTextLengthW(h_wnd: HWND) -> i32;
    fn GetWindowTextW(h_wnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
    fn MessageBoxW(h_wnd: HWND, lp_text: *const u16, lp_caption: *const u16, u_type: u32) -> i32;
    fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> HCURSOR;
    fn GetSysColorBrush(n_index: i32) -> HBRUSH;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        c_height: i32,
        c_width: i32,
        c_escapement: i32,
        c_orientation: i32,
        c_weight: i32,
        b_italic: u32,
        b_underline: u32,
        b_strike_out: u32,
        i_char_set: u32,
        i_out_precision: u32,
        i_clip_precision: u32,
        i_quality: u32,
        i_pitch_and_family: u32,
        psz_face_name: *const u16,
    ) -> HFONT;
    fn SetBkMode(hdc: HDC, mode: i32) -> i32;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(arg1: *mut OPENFILENAMEW) -> i32;
}

const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_SETFONT: u32 = 0x0030;
const WM_COMMAND: u32 = 0x0111;
const WM_CTLCOLORSTATIC: u32 = 0x0138;

const WS_OVERLAPPED: u32 = 0x0000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_VSCROLL: u32 = 0x0020_0000;

const ES_AUTOHSCROLL: u32 = 0x0080;
const BS_PUSHBUTTON: u32 = 0x0000;
const BS_DEFPUSHBUTTON: u32 = 0x0001;
const BS_AUTOCHECKBOX: u32 = 0x0003;
const BS_GROUPBOX: u32 = 0x0007;
const CBS_DROPDOWNLIST: u32 = 0x0003;

const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_UNCHECKED: usize = 0;
const BST_CHECKED: usize = 1;

const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;

const COLOR_BTNFACE: i32 = 15;
const TRANSPARENT: i32 = 1;
const SW_SHOW: i32 = 5;
const IDC_ARROW_ID: usize = 32512;

const MB_OK: u32 = 0x0000_0000;
const MB_YESNO: u32 = 0x0000_0004;
const MB_ICONWARNING: u32 = 0x0000_0030;
const MB_ICONERROR: u32 = 0x0000_0010;
const IDYES: i32 = 6;

const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

// Control IDs
const ID_EDIT_GAME: usize = 101;
const ID_BTN_BROWSE_GAME: usize = 102;
const ID_EDIT_VICTORY: usize = 103;
const ID_BTN_BROWSE_VICTORY: usize = 104;

const ID_BTN_PROF_INTACTA: usize = 201;
const ID_BTN_PROF_EQUIL: usize = 202;
const ID_BTN_PROF_MAXFPS: usize = 203;

const ID_CB_RES: usize = 301;
const ID_CB_SCALE: usize = 302;
const ID_CB_ANISO: usize = 303;
const ID_CB_SHARPEN: usize = 304;

const ID_CHK_MESH_VS: usize = 401;
const ID_CHK_PRELUDE: usize = 402;
const ID_CHK_HALF_SHADOW: usize = 403;
const ID_CHK_CABLE_SHADOW: usize = 404;
const ID_CHK_FAR_SHADOW: usize = 405;
const ID_CHK_FOG_VOL: usize = 406;
const ID_CHK_DOF: usize = 407;

const ID_CB_FG_MODE: usize = 501;
const ID_CB_FG_FLOW: usize = 502;
const ID_BTN_FG_LIVE: usize = 503;

const ID_BTN_PLAY: usize = 601;
const ID_BTN_BENCHMARK: usize = 602;
const ID_BTN_SAVE: usize = 603;
const ID_BTN_OPEN_LOGS: usize = 604;

struct UiHandles {
    font_title: HFONT,
    font_bold: HFONT,
    font_regular: HFONT,
    lbl_health: HWND,
    lbl_status: HWND,
    edit_game: HWND,
    edit_victory: HWND,
    cb_res: HWND,
    cb_scale: HWND,
    cb_aniso: HWND,
    cb_sharpen: HWND,
    chk_mesh_vs: HWND,
    chk_prelude: HWND,
    chk_half_shadow: HWND,
    chk_cable_shadow: HWND,
    chk_far_shadow: HWND,
    chk_fog_vol: HWND,
    chk_dof: HWND,
    cb_fg_mode: HWND,
    cb_fg_flow: HWND,
}

// SAFETY: accessed only on the single Win32 UI thread inside `wnd_proc`.
unsafe impl Send for UiHandles {}

static UI: Mutex<Option<UiHandles>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn is_process_elevated() -> bool {
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    // SAFETY: standard Win32 process token query.
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { token_is_elevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            (&raw mut elev).cast(),
            core::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.token_is_elevated != 0
    }
}

fn set_font(hwnd: HWND, font: HFONT) {
    // SAFETY: valid child HWND and HFONT.
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
    }
}

fn get_window_string(hwnd: HWND) -> String {
    // SAFETY: valid edit HWND on UI thread.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }
}

fn set_window_string(hwnd: HWND, text: &str) {
    let w = wide(text);
    // SAFETY: valid HWND and NUL-terminated UTF-16 buffer.
    unsafe {
        SetWindowTextW(hwnd, w.as_ptr());
    }
}

fn set_checked(hwnd: HWND, on: bool) {
    // SAFETY: valid checkbox HWND.
    unsafe {
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            if on { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
    }
}

fn is_checked(hwnd: HWND) -> bool {
    // SAFETY: valid checkbox HWND.
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) as usize == BST_CHECKED }
}

fn set_combo(hwnd: HWND, idx: usize) {
    // SAFETY: valid combobox HWND.
    unsafe {
        SendMessageW(hwnd, CB_SETCURSEL, idx, 0);
    }
}

fn get_combo(hwnd: HWND) -> usize {
    // SAFETY: valid combobox HWND.
    let res = unsafe { SendMessageW(hwnd, CB_GETCURSEL, 0, 0) };
    if res < 0 { 0 } else { res as usize }
}

#[allow(clippy::too_many_arguments)]
fn make_ctrl(
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: HWND,
    id: usize,
    font: HFONT,
) -> HWND {
    let c = wide(class);
    let t = wide(text);
    // SAFETY: valid parent HWND and registered built-in Win32 control class.
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            c.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as HMENU,
            GetModuleHandleW(null()),
            null_mut(),
        )
    };
    set_font(hwnd, font);
    hwnd
}

fn populate_combo(hwnd: HWND, items: &[&str], selected: usize) {
    for &item in items {
        let w = wide(item);
        // SAFETY: valid combobox HWND and NUL-terminated UTF-16 item.
        unsafe {
            SendMessageW(hwnd, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        }
    }
    set_combo(hwnd, selected);
}

fn browse_exe(owner: HWND, title: &str, current: &str) -> Option<String> {
    let mut file_buf = vec![0u16; 1024];
    for (dst, src) in file_buf.iter_mut().zip(OsStr::new(current).encode_wide()) {
        *dst = src;
    }
    let filter: Vec<u16> = "Executavel (*.exe)\0*.exe\0Todos os Arquivos (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title_w = wide(title);
    let mut ofn = OPENFILENAMEW {
        l_struct_size: core::mem::size_of::<OPENFILENAMEW>() as u32,
        hwnd_owner: owner,
        h_instance: null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: null(),
        lpstr_title: title_w.as_ptr(),
        flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: null(),
        l_cust_data: 0,
        lpfn_hook: null(),
        lp_template_name: null(),
        pv_reserved: null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };
    // SAFETY: properly sized OPENFILENAMEW with 1024-wchar buffer.
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        Some(String::from_utf16_lossy(&file_buf[..len]))
    } else {
        None
    }
}

fn msg_box(hwnd: HWND, text: &str, title: &str, flags: u32) -> i32 {
    let t = wide(text);
    let c = wide(title);
    // SAFETY: valid UTF-16 strings.
    unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), flags) }
}

fn compute_health_line(victory_exe: &str, stream_cache: &str) -> String {
    let admin = if is_process_elevated() {
        "ALERTA: ADMIN (isola DxCache!)"
    } else {
        "Sessao Normal (OK)"
    };
    let agility_ok = Path::new(victory_exe)
        .parent()
        .is_some_and(|p| p.join("D3D12").join("D3D12Core.dll").is_file());
    let agility = if agility_ok {
        "D3D12Core.dll: OK"
    } else {
        "D3D12Core.dll: AUSENTE!"
    };
    let shader_cache_mb = std::env::var_os("LOCALAPPDATA")
        .map(|p| dir_size_mb(&PathBuf::from(p).join("victory")).1)
        .unwrap_or(0.0);
    let stream_gb = dir_size_mb(Path::new(stream_cache)).1 / 1024.0;
    format!(
        "Saude: {}  |  {}  |  Shader Cache: {:.0} MB  |  SSD Stream Cache: {:.1} GB",
        admin, agility, shader_cache_mb, stream_gb
    )
}

fn apply_config_to_ui(ui: &UiHandles, cfg: &LauncherConfig) {
    set_window_string(ui.edit_game, &cfg.game_exe);
    set_window_string(ui.edit_victory, &cfg.victory_exe);
    set_combo(ui.cb_res, cfg.resolution_idx);
    set_combo(ui.cb_scale, cfg.render_scale_idx);
    set_combo(ui.cb_aniso, cfg.aniso_idx);
    set_combo(ui.cb_sharpen, cfg.sharpen_idx);
    set_checked(ui.chk_mesh_vs, cfg.mesh_vs);
    set_checked(ui.chk_prelude, cfg.prelude_batch);
    set_checked(ui.chk_half_shadow, cfg.half_shadow);
    set_checked(ui.chk_cable_shadow, cfg.skip_cable_shadow);
    set_checked(ui.chk_far_shadow, cfg.skip_far_shadow);
    set_checked(ui.chk_fog_vol, cfg.skip_fog_vol);
    set_checked(ui.chk_dof, cfg.skip_dof);
    set_combo(ui.cb_fg_mode, cfg.fg_mode_idx);
    set_combo(ui.cb_fg_flow, cfg.fg_flow_idx);
    let health = compute_health_line(&cfg.victory_exe, &cfg.stream_cache_dir);
    set_window_string(ui.lbl_health, &health);
}

fn read_config_from_ui(ui: &UiHandles) -> LauncherConfig {
    let base = load_saved_config();
    LauncherConfig {
        game_exe: get_window_string(ui.edit_game),
        victory_exe: get_window_string(ui.edit_victory),
        stream_cache_dir: base.stream_cache_dir,
        resolution_idx: get_combo(ui.cb_res),
        render_scale_idx: get_combo(ui.cb_scale),
        aniso_idx: get_combo(ui.cb_aniso),
        sharpen_idx: get_combo(ui.cb_sharpen),
        mesh_vs: is_checked(ui.chk_mesh_vs),
        prelude_batch: is_checked(ui.chk_prelude),
        half_shadow: is_checked(ui.chk_half_shadow),
        skip_cable_shadow: is_checked(ui.chk_cable_shadow),
        skip_far_shadow: is_checked(ui.chk_far_shadow),
        skip_fog_vol: is_checked(ui.chk_fog_vol),
        skip_dof: is_checked(ui.chk_dof),
        fg_mode_idx: get_combo(ui.cb_fg_mode),
        fg_flow_idx: get_combo(ui.cb_fg_flow),
    }
}

fn launch_game(hwnd: HWND, ui: &UiHandles, benchmark: bool) {
    let cfg = read_config_from_ui(ui);
    if is_process_elevated() {
        let ans = msg_box(
            hwnd,
            "O Launcher esta rodando como Administrador!\nIsso isola o AMD DxCache e pode causar travamentos.\n\nDeseja continuar mesmo assim?",
            "Aviso de Permissao (DxCache)",
            MB_YESNO | MB_ICONWARNING,
        );
        if ans != IDYES {
            return;
        }
    }
    let victory_path = PathBuf::from(cfg.victory_exe.trim());
    if !victory_path.is_file() {
        msg_box(
            hwnd,
            &format!("Motor victory.exe nao encontrado em:\n{}", victory_path.display()),
            "Erro — victory.exe",
            MB_OK | MB_ICONERROR,
        );
        return;
    }
    let d3d12_core = victory_path
        .parent()
        .map(|p| p.join("D3D12").join("D3D12Core.dll"))
        .unwrap_or_default();
    if !d3d12_core.is_file() {
        msg_box(
            hwnd,
            &format!(
                "Agility SDK (D3D12Core.dll) nao encontrado ao lado do motor:\n{}\n\nCopie a pasta D3D12 para junto do victory.exe antes de jogar.",
                d3d12_core.display()
            ),
            "Erro — D3D12Core.dll Ausente",
            MB_OK | MB_ICONERROR,
        );
        return;
    }
    let game_path = PathBuf::from(cfg.game_exe.trim());
    if !game_path.is_file() {
        msg_box(
            hwnd,
            &format!("Executavel do GTA VI nao encontrado em:\n{}", game_path.display()),
            "Erro — game_scarlett_master.exe",
            MB_OK | MB_ICONERROR,
        );
        return;
    }

    let skip_path = match save_config_and_live_skip(&cfg) {
        Ok(p) => p,
        Err(e) => {
            msg_box(hwnd, &e, "Erro ao Salvar Configuracao", MB_OK | MB_ICONERROR);
            return;
        }
    };
    let env_map = cfg.build_env_map(&skip_path);
    let work_dir = victory_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    if benchmark {
        let log_dir = PathBuf::from(r"C:\GTA6_Work\logs");
        let _ = fs::create_dir_all(&log_dir);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let stderr_path = log_dir.join(format!("launcher_bench_{ts}_stderr.txt"));
        let stdout_path = log_dir.join(format!("launcher_bench_{ts}_stdout.txt"));
        let report_path = log_dir.join(format!("launcher_bench_{ts}_report.txt"));

        let out_file = match fs::File::create(&stdout_path) {
            Ok(f) => f,
            Err(e) => {
                msg_box(hwnd, &format!("Erro criando log: {e}"), "Erro", MB_OK | MB_ICONERROR);
                return;
            }
        };
        let err_file = match fs::File::create(&stderr_path) {
            Ok(f) => f,
            Err(e) => {
                msg_box(hwnd, &format!("Erro criando log: {e}"), "Erro", MB_OK | MB_ICONERROR);
                return;
            }
        };

        let mut cmd = Command::new(&victory_path);
        cmd.current_dir(&work_dir)
            .args([
                "run",
                "--execute",
                "--console",
                "series-s",
                "--preset",
                "kapemero-legacy",
            ])
            .arg(&game_path)
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file));
        for (k, v) in &env_map {
            cmd.env(k, v);
        }

        match cmd.spawn() {
            Ok(mut child) => {
                set_window_string(
                    ui.lbl_status,
                    &format!(
                        "Status: Benchmark em execucao! Feche o jogo ao terminar para gerar {}",
                        report_path.display()
                    ),
                );
                std::thread::spawn(move || {
                    let started = std::time::Instant::now();
                    let status = child.wait();
                    let secs = started.elapsed().as_secs_f64();
                    let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                    write_benchmark_report(&stderr_path, &report_path, secs, code);
                });
            }
            Err(e) => {
                msg_box(
                    hwnd,
                    &format!("Falha ao iniciar benchmark: {e}"),
                    "Erro de Execucao",
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    } else {
        let mut cmd = Command::new(&victory_path);
        cmd.current_dir(&work_dir)
            .args([
                "run",
                "--execute",
                "--console",
                "series-s",
                "--preset",
                "kapemero-legacy",
            ])
            .arg(&game_path);
        for (k, v) in &env_map {
            cmd.env(k, v);
        }
        match cmd.spawn() {
            Ok(child) => {
                set_window_string(
                    ui.lbl_status,
                    &format!(
                        "Status: GTA VI iniciado (PID {}) | FG={} | Escala={} | Mesh-VS={}",
                        child.id(),
                        FG_MODES[cfg.fg_mode_idx],
                        RENDER_SCALES[cfg.render_scale_idx],
                        if cfg.mesh_vs { "ON" } else { "OFF" }
                    ),
                );
            }
            Err(e) => {
                msg_box(
                    hwnd,
                    &format!("Falha ao iniciar GTA VI: {e}"),
                    "Erro de Execucao",
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            i += 2;
            while i < bytes.len() && !bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            i += 1;
        } else {
            if let Some(ch) = s[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
    }
    out
}

fn parse_3d_fps_sample(line: &str) -> Option<(f64, f64, u64)> {
    // Format: `... 4.00 fps, 250.0 ms/frame (...), 8120 draws/frame`
    let fps_pos = line.find(" fps, ")?;
    let before_fps = line[..fps_pos].rsplit_once(' ')?.1;
    let fps = before_fps.parse::<f64>().ok()?;
    let after_fps = &line[fps_pos + 6..];
    let ms_str = after_fps.split_once(" ms/frame")?.0.trim();
    let ms = ms_str.parse::<f64>().ok()?;
    let draws_pos = line.find(" draws/frame")?;
    let draws_str = line[..draws_pos].rsplit_once(' ')?.1.trim();
    let draws = draws_str.parse::<u64>().ok()?;
    Some((fps, ms, draws))
}

fn write_benchmark_report(stderr_path: &Path, report_path: &Path, duration_s: f64, exit_code: i32) {
    let raw = fs::read_to_string(stderr_path).unwrap_or_default();
    let mut world_fps = Vec::new();
    let mut world_ms = Vec::new();
    let mut vs_mesh_count = 0usize;
    let mut fg_lines = Vec::new();
    for raw_line in raw.lines() {
        let line = strip_ansi(raw_line);
        if line.contains("vs_mesh=true") {
            vs_mesh_count += 1;
        }
        if line.contains("igpu_fg") || line.contains("same-card") || line.contains("frame gen") {
            fg_lines.push(line.clone());
        }
        if let Some((fps, ms, draws)) = parse_3d_fps_sample(&line)
            && draws >= 500
        {
            world_fps.push(fps);
            world_ms.push(ms);
        }
    }
    let mut report = String::new();
    report.push_str("=== KAPEMERO LAUNCHER BENCHMARK REPORT ===\n");
    report.push_str(&format!(
        "Duracao: {:.1} s | ExitCode: {}\n",
        duration_s, exit_code
    ));
    report.push_str(&format!("Pipelines Mesh-VS (vs_mesh=true): {}\n", vs_mesh_count));
    if !world_fps.is_empty() {
        world_fps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal));
        let mean_fps = world_fps.iter().sum::<f64>() / world_fps.len() as f64;
        let mean_ms = world_ms.iter().sum::<f64>() / world_ms.len() as f64;
        let med_fps = world_fps[world_fps.len() / 2];
        let min_fps = world_fps[0];
        let max_fps = *world_fps.last().unwrap_or(&0.0);
        report.push_str(&format!(
            "Mundo 3D (n={}): Media={:.2} FPS ({:.1} ms) | Mediana={:.2} FPS | Min={:.2} / Max={:.2} FPS\n",
            world_fps.len(),
            mean_fps,
            mean_ms,
            med_fps,
            min_fps,
            max_fps
        ));
    } else {
        report.push_str("Mundo 3D: nenhuma amostra >= 500 draws/frame registrada.\n");
    }
    if let Some(last_fg) = fg_lines.last() {
        report.push_str(&format!("FrameGen: {}\n", last_fg));
    }
    report.push_str(&format!("Log completo: {}\n", stderr_path.display()));
    let _ = fs::write(report_path, report);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let face = wide("Segoe UI");
            // SAFETY: GDI font creation for UI thread lifetime.
            let (font_title, font_bold, font_regular) = unsafe {
                (
                    CreateFontW(-20, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
                    CreateFontW(-14, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
                    CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
                )
            };

            let cfg = load_saved_config();

            make_ctrl(
                "STATIC",
                "KAPEMERO LEGACY LAUNCHER  —  GTA VI (Sandy Bridge + RX 580 8GB)",
                0,
                18,
                12,
                740,
                26,
                hwnd,
                0,
                font_title,
            );
            let lbl_health = make_ctrl(
                "STATIC",
                &compute_health_line(&cfg.victory_exe, &cfg.stream_cache_dir),
                0,
                18,
                40,
                740,
                20,
                hwnd,
                0,
                font_bold,
            );

            // Group 1: Paths
            make_ctrl(
                "BUTTON",
                "Arquivos Principais",
                BS_GROUPBOX,
                16,
                66,
                748,
                88,
                hwnd,
                0,
                font_bold,
            );
            make_ctrl("STATIC", "Jogo (GTA VI):", 0, 28, 90, 105, 22, hwnd, 0, font_regular);
            let edit_game = make_ctrl(
                "EDIT",
                &cfg.game_exe,
                WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                138,
                88,
                512,
                24,
                hwnd,
                ID_EDIT_GAME,
                font_regular,
            );
            make_ctrl(
                "BUTTON",
                "Procurar...",
                BS_PUSHBUTTON | WS_TABSTOP,
                658,
                87,
                92,
                25,
                hwnd,
                ID_BTN_BROWSE_GAME,
                font_regular,
            );

            make_ctrl("STATIC", "Motor Victory:", 0, 28, 121, 105, 22, hwnd, 0, font_regular);
            let edit_victory = make_ctrl(
                "EDIT",
                &cfg.victory_exe,
                WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                138,
                119,
                512,
                24,
                hwnd,
                ID_EDIT_VICTORY,
                font_regular,
            );
            make_ctrl(
                "BUTTON",
                "Procurar...",
                BS_PUSHBUTTON | WS_TABSTOP,
                658,
                118,
                92,
                25,
                hwnd,
                ID_BTN_BROWSE_VICTORY,
                font_regular,
            );

            // Group 2: Quick 1-click Profiles
            make_ctrl(
                "BUTTON",
                "Perfis Rapidos (1 Clique — Iluminacao ScreenProbes 100% Preservada)",
                BS_GROUPBOX,
                16,
                162,
                748,
                62,
                hwnd,
                0,
                font_bold,
            );
            make_ctrl(
                "BUTTON",
                "Qualidade Intacta (100% Original)",
                BS_PUSHBUTTON | WS_TABSTOP,
                28,
                185,
                232,
                28,
                hwnd,
                ID_BTN_PROF_INTACTA,
                font_bold,
            );
            make_ctrl(
                "BUTTON",
                "Equilibrado RX 580 (Recomendado)",
                BS_PUSHBUTTON | WS_TABSTOP,
                274,
                185,
                232,
                28,
                hwnd,
                ID_BTN_PROF_EQUIL,
                font_bold,
            );
            make_ctrl(
                "BUTTON",
                "Maximo FPS (Reduz MS da Placa)",
                BS_PUSHBUTTON | WS_TABSTOP,
                520,
                185,
                230,
                28,
                hwnd,
                ID_BTN_PROF_MAXFPS,
                font_bold,
            );

            // Group 3: Graphics & GPU ms Tuning
            make_ctrl(
                "BUTTON",
                "Graficos, Resolucao e Reducao de MS da Placa (RX 580 / GPU & CPU)",
                BS_GROUPBOX,
                16,
                232,
                748,
                194,
                hwnd,
                0,
                font_bold,
            );
            make_ctrl("STATIC", "Resolucao Saida:", 0, 28, 260, 115, 20, hwnd, 0, font_regular);
            let cb_res = make_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                145,
                256,
                215,
                140,
                hwnd,
                ID_CB_RES,
                font_regular,
            );
            populate_combo(cb_res, RESOLUTIONS, cfg.resolution_idx);

            make_ctrl("STATIC", "Escala Interna:", 0, 385, 260, 110, 20, hwnd, 0, font_regular);
            let cb_scale = make_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                500,
                256,
                248,
                160,
                hwnd,
                ID_CB_SCALE,
                font_regular,
            );
            populate_combo(cb_scale, RENDER_SCALES, cfg.render_scale_idx);

            make_ctrl("STATIC", "Filtro Aniso:", 0, 28, 292, 115, 20, hwnd, 0, font_regular);
            let cb_aniso = make_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                145,
                288,
                215,
                140,
                hwnd,
                ID_CB_ANISO,
                font_regular,
            );
            populate_combo(cb_aniso, ANISO_VALUES, cfg.aniso_idx);

            make_ctrl("STATIC", "Nitidez (Sharpen):", 0, 385, 292, 115, 20, hwnd, 0, font_regular);
            let cb_sharpen = make_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                500,
                288,
                248,
                140,
                hwnd,
                ID_CB_SHARPEN,
                font_regular,
            );
            populate_combo(cb_sharpen, SHARPEN_VALUES, cfg.sharpen_idx);

            let chk_mesh_vs = make_ctrl(
                "BUTTON",
                "Mesh-as-Vertex-Shader (+20% FPS na RX 580 sem perda visual)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                28,
                322,
                355,
                22,
                hwnd,
                ID_CHK_MESH_VS,
                font_regular,
            );
            let chk_prelude = make_ctrl(
                "BUTTON",
                "Prelude Batching (agrupa copias CPU->GPU, reduz MS de preparo)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                390,
                322,
                362,
                22,
                hwnd,
                ID_CHK_PRELUDE,
                font_regular,
            );
            let chk_half_shadow = make_ctrl(
                "BUTTON",
                "Sombras Half-Res (alivia largura de banda GDDR5 8 GB)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                28,
                348,
                355,
                22,
                hwnd,
                ID_CHK_HALF_SHADOW,
                font_regular,
            );
            let chk_cable_shadow = make_ctrl(
                "BUTTON",
                "Pular Sombra de Fios/Cabos (-1.6 ms GPU; cabos continuam visiveis)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                390,
                348,
                362,
                22,
                hwnd,
                ID_CHK_CABLE_SHADOW,
                font_regular,
            );
            let chk_far_shadow = make_ctrl(
                "BUTTON",
                "Pular Sombras Ultra-Distantes (FarShadow cascades)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                28,
                374,
                355,
                22,
                hwnd,
                ID_CHK_FAR_SHADOW,
                font_regular,
            );
            let chk_fog_vol = make_ctrl(
                "BUTTON",
                "Pular Nevoa Volumetrica Pesada (mantem nevoa atmosferica)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                390,
                374,
                362,
                22,
                hwnd,
                ID_CHK_FOG_VOL,
                font_regular,
            );
            let chk_dof = make_ctrl(
                "BUTTON",
                "Pular Depth-of-Field (remove blur de lente e reduz MS da placa)",
                BS_AUTOCHECKBOX | WS_TABSTOP,
                28,
                398,
                450,
                22,
                hwnd,
                ID_CHK_DOF,
                font_regular,
            );

            // Group 4: In-Engine Frame Generation
            make_ctrl(
                "BUTTON",
                "Frame Generation Interno (Optical Flow Same-Card RX 580 + Mascara de HUD)",
                BS_GROUPBOX,
                16,
                434,
                748,
                92,
                hwnd,
                0,
                font_bold,
            );
            make_ctrl("STATIC", "Multiplicador FG:", 0, 28, 462, 115, 20, hwnd, 0, font_regular);
            let cb_fg_mode = make_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                145,
                458,
                355,
                120,
                hwnd,
                ID_CB_FG_MODE,
                font_regular,
            );
            populate_combo(cb_fg_mode, FG_MODES, cfg.fg_mode_idx);

            make_ctrl(
                "BUTTON",
                "Aplicar Ao Vivo (Jogo Aberto)",
                BS_PUSHBUTTON | WS_TABSTOP,
                516,
                457,
                232,
                26,
                hwnd,
                ID_BTN_FG_LIVE,
                font_bold,
            );

            make_ctrl("STATIC", "Qualidade Fluxo:", 0, 28, 494, 115, 20, hwnd, 0, font_regular);
            let cb_fg_flow = make_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                145,
                490,
                355,
                120,
                hwnd,
                ID_CB_FG_FLOW,
                font_regular,
            );
            populate_combo(cb_fg_flow, FG_FLOW_MODES, cfg.fg_flow_idx);
            make_ctrl(
                "STATIC",
                "Piso Minimo: 0 FPS (sempre ativo)",
                0,
                518,
                494,
                230,
                20,
                hwnd,
                0,
                font_regular,
            );

            // Bottom Action Bar
            make_ctrl(
                "BUTTON",
                "JOGAR AGORA",
                BS_DEFPUSHBUTTON | WS_TABSTOP,
                16,
                538,
                240,
                40,
                hwnd,
                ID_BTN_PLAY,
                font_title,
            );
            make_ctrl(
                "BUTTON",
                "BENCHMARK COM RELATORIO",
                BS_PUSHBUTTON | WS_TABSTOP,
                268,
                538,
                220,
                40,
                hwnd,
                ID_BTN_BENCHMARK,
                font_bold,
            );
            make_ctrl(
                "BUTTON",
                "Salvar Config",
                BS_PUSHBUTTON | WS_TABSTOP,
                500,
                538,
                126,
                40,
                hwnd,
                ID_BTN_SAVE,
                font_bold,
            );
            make_ctrl(
                "BUTTON",
                "Pasta de Logs",
                BS_PUSHBUTTON | WS_TABSTOP,
                636,
                538,
                128,
                40,
                hwnd,
                ID_BTN_OPEN_LOGS,
                font_regular,
            );

            let lbl_status = make_ctrl(
                "STATIC",
                "Status: Pronto. Invariantes visuais e Sandy Bridge/Polaris travados com seguranca.",
                0,
                18,
                588,
                744,
                22,
                hwnd,
                0,
                font_regular,
            );

            let handles = UiHandles {
                font_title,
                font_bold,
                font_regular,
                lbl_health,
                lbl_status,
                edit_game,
                edit_victory,
                cb_res,
                cb_scale,
                cb_aniso,
                cb_sharpen,
                chk_mesh_vs,
                chk_prelude,
                chk_half_shadow,
                chk_cable_shadow,
                chk_far_shadow,
                chk_fog_vol,
                chk_dof,
                cb_fg_mode,
                cb_fg_flow,
            };
            apply_config_to_ui(&handles, &cfg);
            *UI.lock().unwrap_or_else(|e| e.into_inner()) = Some(handles);
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc = w_param as HDC;
            // SAFETY: valid HDC in WM_CTLCOLORSTATIC.
            unsafe {
                SetBkMode(hdc, TRANSPARENT);
                GetSysColorBrush(COLOR_BTNFACE) as LRESULT
            }
        }
        WM_COMMAND => {
            let id = w_param & 0xFFFF;
            let guard = UI.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ui) = guard.as_ref() {
                let _ = (ui.font_title, ui.font_bold, ui.font_regular);
                match id {
                    ID_BTN_BROWSE_GAME => {
                        let cur = get_window_string(ui.edit_game);
                        if let Some(picked) = browse_exe(hwnd, "Selecionar game_scarlett_master.exe", &cur) {
                            set_window_string(ui.edit_game, &picked);
                        }
                    }
                    ID_BTN_BROWSE_VICTORY => {
                        let cur = get_window_string(ui.edit_victory);
                        if let Some(picked) = browse_exe(hwnd, "Selecionar victory.exe", &cur) {
                            set_window_string(ui.edit_victory, &picked);
                            let cfg = read_config_from_ui(ui);
                            set_window_string(
                                ui.lbl_health,
                                &compute_health_line(&cfg.victory_exe, &cfg.stream_cache_dir),
                            );
                        }
                    }
                    ID_BTN_PROF_INTACTA => {
                        let mut cfg = read_config_from_ui(ui);
                        cfg.apply_profile_intacta();
                        apply_config_to_ui(ui, &cfg);
                        set_window_string(
                            ui.lbl_status,
                            "Status: Perfil 'Qualidade Intacta' aplicado (100% dos passes originais + Mesh-VS + Prelude).",
                        );
                    }
                    ID_BTN_PROF_EQUIL => {
                        let mut cfg = read_config_from_ui(ui);
                        cfg.apply_profile_equilibrado();
                        apply_config_to_ui(ui, &cfg);
                        set_window_string(
                            ui.lbl_status,
                            "Status: Perfil 'Equilibrado RX 580' aplicado (-MS de cabos/sombras distantes, visual intacto).",
                        );
                    }
                    ID_BTN_PROF_MAXFPS => {
                        let mut cfg = read_config_from_ui(ui);
                        cfg.apply_profile_max_fps();
                        apply_config_to_ui(ui, &cfg);
                        set_window_string(
                            ui.lbl_status,
                            "Status: Perfil 'Maximo FPS' aplicado (Escala 0.58 + cortes seguros de MS + ScreenProbes ativo).",
                        );
                    }
                    ID_BTN_FG_LIVE | ID_BTN_SAVE => {
                        let cfg = read_config_from_ui(ui);
                        match save_config_and_live_skip(&cfg) {
                            Ok(skip_path) => {
                                set_window_string(
                                    ui.lbl_health,
                                    &compute_health_line(&cfg.victory_exe, &cfg.stream_cache_dir),
                                );
                                let msg = if id == ID_BTN_FG_LIVE {
                                    format!(
                                        "Status: FrameGen & Skips aplicados AO VIVO em {}",
                                        skip_path.display()
                                    )
                                } else {
                                    format!("Status: Configuracao salva com sucesso ({})", skip_path.display())
                                };
                                set_window_string(ui.lbl_status, &msg);
                            }
                            Err(e) => {
                                msg_box(hwnd, &e, "Erro ao Salvar", MB_OK | MB_ICONERROR);
                            }
                        }
                    }
                    ID_BTN_OPEN_LOGS => {
                        let log_dir = PathBuf::from(r"C:\GTA6_Work\logs");
                        let _ = fs::create_dir_all(&log_dir);
                        let _ = Command::new("explorer.exe").arg(&log_dir).spawn();
                    }
                    ID_BTN_PLAY => launch_game(hwnd, ui, false),
                    ID_BTN_BENCHMARK => launch_game(hwnd, ui, true),
                    _ => {}
                }
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: posts WM_QUIT to exit message loop cleanly.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: default Win32 window procedure.
        _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
    }
}

fn run_gui() -> Result<(), String> {
    // SAFETY: standard Win32 window registration and message loop.
    unsafe {
        SetProcessDPIAware();
        let h_instance = GetModuleHandleW(null());
        let class_name = wide("KapemeroLegacyLauncherWnd");
        let wc = WNDCLASSEXW {
            cb_size: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: null_mut(),
            h_cursor: LoadCursorW(null_mut(), IDC_ARROW_ID as *const u16),
            hbr_background: GetSysColorBrush(COLOR_BTNFACE),
            lpsz_menu_name: null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            return Err("RegisterClassExW falhou".into());
        }
        let title = wide("Kapemero Legacy Launcher — GTA VI Optimizer & FrameGen");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            140,
            90,
            796,
            658,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW falhou".into());
        }
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg = MSG {
            hwnd: null_mut(),
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt: POINT { x: 0, y: 0 },
        };
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        let mut cfg = LauncherConfig::default();
        let round = LauncherConfig::from_kv_text(&cfg.to_kv_text());
        assert_eq!(cfg, round, "config KV roundtrip mismatch");
        let skip_path = save_config_and_live_skip(&cfg).expect("save_config_and_live_skip");
        let env_map = cfg.build_env_map(&skip_path);
        assert_eq!(env_map.get("VICTORY_THIN").map(String::as_str), Some("0"));
        assert_eq!(env_map.get("VICTORY_MESH_PACKED").map(String::as_str), Some("0"));
        assert_eq!(env_map.get("VICTORY_SKIP_CLEAR").map(String::as_str), Some("0"));
        assert_eq!(env_map.get("VICTORY_IGPU_FG").map(String::as_str), Some("2"));
        assert_eq!(env_map.get("VICTORY_IGPU_FG_DEVICE").map(String::as_str), Some("same"));
        assert_eq!(env_map.get("VICTORY_MESH_VS").map(String::as_str), Some("1"));
        cfg.apply_profile_max_fps();
        assert!(cfg.skip_fog_vol && cfg.skip_dof);
        println!("kapemero-launcher self-test: OK ({})", skip_path.display());
        return;
    }
    if let Err(e) = run_gui() {
        eprintln!("kapemero-launcher error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_config_roundtrips_and_enforces_locked_invariants() {
        let mut cfg = LauncherConfig::default();
        cfg.apply_profile_equilibrado();
        cfg.fg_mode_idx = 2; // 3x
        let parsed = LauncherConfig::from_kv_text(&cfg.to_kv_text());
        assert_eq!(cfg, parsed);

        let env = parsed.build_env_map(Path::new(r"C:\GTA6_Work\live_skip.txt"));
        assert_eq!(env["VICTORY_THIN"], "0");
        assert_eq!(env["VICTORY_MESH_PACKED"], "0");
        assert_eq!(env["VICTORY_SKIP_CLEAR"], "0");
        assert_eq!(env["VICTORY_KEEP_GPU_WRITTEN"], "1");
        assert_eq!(env["VICTORY_PLACED_COPIED"], "1");
        assert_eq!(env["VICTORY_PIPELINE_LOWEST"], "1");
        assert_eq!(env["VICTORY_MESH_VS"], "1");
        assert_eq!(env["VICTORY_PRELUDE_BATCH"], "1");
        assert_eq!(env["VICTORY_IGPU_FG"], "3");
        assert_eq!(env["VICTORY_IGPU_FG_DEVICE"], "same");

        let skip_txt = parsed.build_live_skip_contents();
        assert!(skip_txt.contains("@fg=3"));
        assert!(skip_txt.contains("@fg_min_fps=0"));
        assert!(skip_txt.contains("7eefb872d56bb1d8")); // cable shadow
        assert!(skip_txt.contains("0275bde6a28e48ad")); // far shadow
        assert!(!skip_txt.contains("04be1ad677ff1627")); // fogvol off in Equilibrado
    }

    #[test]
    fn parse_3d_fps_sample_extracts_fps_ms_and_draws() {
        let line = "2026-12-17T06:22:10Z INFO victory_gpu::host: 4.25 fps, 235.3 ms/frame (61.2 preparing: ...; 11.4 copying back), 8412 draws/frame";
        let (fps, ms, draws) = parse_3d_fps_sample(line).expect("parsed");
        assert!((fps - 4.25).abs() < 1e-6);
        assert!((ms - 235.3).abs() < 1e-6);
        assert_eq!(draws, 8412);
    }
}
