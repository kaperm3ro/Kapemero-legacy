#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Kapemero Legacy Launcher — Native Direct2D Bento Grid UI (GTA VI Vice City theme).
//!
//! Zero external runtimes, on-demand rendering (0% CPU idle), and strict game-mode freeze:
//! when GTA VI launches, animations stop, D2D/DWrite/bitmaps are released, priority drops to
//! IDLE, working set is trimmed, the launcher sits in the system tray, and a worker thread
//! blocks on `WaitForSingleObject` until the game exits.

mod bench;
mod config;
mod env;
mod health;
mod skips;
mod ui {
    pub mod anim;
    pub mod banner;
    pub mod gfx;
    pub mod pages;
    pub mod theme;
    pub mod tray;
    pub mod widgets;
}

use std::cell::RefCell;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, DeleteObject, EndPaint, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow, PAINTSTRUCT, SetWindowRgn, ValidateRect,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, HICON,
    HTCAPTION, IDCANCEL, IDYES, IsIconic, IsWindow, KillTimer, MB_ICONERROR, MB_ICONWARNING,
    MB_OK, MB_YESNO, MB_YESNOCANCEL, MESSAGEBOX_STYLE, MSG, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SIZE_MINIMIZED, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SendMessageW, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WM_ACTIVATE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

use config::LauncherConfig;
use health::Health;
use ui::anim::Anim;
use ui::banner::{self, WIN_H, WIN_W};
use ui::gfx::{ComGuard, Gfx, Res};
use ui::pages::{self, Action, GraphicsMode, Tab, UiState};
use ui::tray;
use ui::widgets::Input;

const TIMER_ANIM: usize = 1;
const WM_HEALTH_READY: u32 = 0x8003;
const WM_REPORT_READY: u32 = 0x8004;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_MOUSELEAVE: u32 = 0x02A3;
const VK_BACK: usize = 0x08;
const VK_ESCAPE: usize = 0x1B;

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
static HEALTH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static HEALTH_RETRY: AtomicBool = AtomicBool::new(false);
static HEALTH_GEN: AtomicU64 = AtomicU64::new(0);
static PENDING_HEALTH_CFG: Mutex<Option<LauncherConfig>> = Mutex::new(None);
static REPORT_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static REPORT_RETRY: AtomicBool = AtomicBool::new(false);
static REPORT_GEN: AtomicU64 = AtomicU64::new(0);
static PENDING_REPORT_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

static PENDING_HEALTH: Mutex<Option<(u64, Health)>> = Mutex::new(None);
static PENDING_GAME_RESULT: Mutex<Option<(i32, Option<String>)>> = Mutex::new(None);
static PENDING_REPORT: Mutex<Option<(u64, String, PathBuf, String, bench::Summary)>> = Mutex::new(None);

struct App {
    hwnd: HWND,
    dpi: f32,
    icon: HICON,
    tray_added: bool,
    tracking_mouse: bool,
    minimized: bool,
    hidden_to_tray: bool,
    active: bool,
    game_pid: Option<u32>,
    last_mx: f32,
    last_my: f32,
    timer_ms: u32,
    gfx: Option<Gfx>,
    res: Option<Res>,
    anim: Anim,
    inp: Input,
    ui: UiState,
    cfg: LauncherConfig,
    health: Health,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn msg_box(hwnd: HWND, text: &str, title: &str, flags: u32) -> i32 {
    let t = wide_z(text);
    let c = wide_z(title);
    // SAFETY: valid NUL-terminated UTF-16 strings.
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), MESSAGEBOX_STYLE(flags)).0 }
}

/// Process-local DLL search restriction (ported from VODKA `1b586687`/`b6eba2c4`):
/// blocks proxy DLLs beside `KapemeroLauncher.exe` without affecting child `victory.exe`.
fn restrict_dll_search() {
    // SAFETY: process-local Win32 call; returns cleanly on all supported Windows 10/11 builds.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}

fn post_if_live(hwnd_raw: usize, msg: u32) {
    if SHUTTING_DOWN.load(Ordering::Acquire) {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut _);
    // SAFETY: validates window existence before posting from worker thread.
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0));
        }
    }
}

fn terminate_pid(pid: u32) {
    // SAFETY: best-effort termination only after explicit user confirmation.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
        }
    }
}

fn open_shell(target: &Path) -> Result<(), String> {
    let p = HSTRING::from(target.as_os_str());
    // SAFETY: delegates folder/file open to Windows shell.
    let res = unsafe { ShellExecuteW(None, w!("open"), &p, PCWSTR::null(), PCWSTR::null(), SW_SHOW) };
    if (res.0 as usize) <= 32 {
        Err(format!("Não foi possível abrir: {}", target.display()))
    } else {
        Ok(())
    }
}

fn browse_exe(owner: HWND, title: &str, current: &str) -> Option<String> {
    let clean = bench::sanitize_path(current);
    let cur_path = Path::new(clean);
    let init_dir = cur_path
        .parent()
        .filter(|p| p.is_dir())
        .map(|p| wide_z(&p.to_string_lossy()));

    // Keep lpstrFile clean (file name only when file exists) so GetOpenFileNameW never
    // fails silently with FNERR_INVALIDFILENAME on stale/nonexistent paths.
    let mut buf = vec![0u16; 1024];
    let max_chars = buf.len() - 1;
    if cur_path.is_file()
        && let Some(fname) = cur_path.file_name().and_then(|n| n.to_str())
    {
        for (d, s) in buf.iter_mut().zip(fname.encode_utf16().take(max_chars)) {
            *d = s;
        }
    }
    let filter: Vec<u16> = "Executável (*.exe)\0*.exe\0Todos (*.*)\0*.*\0\0".encode_utf16().collect();
    let title_w = wide_z(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: init_dir.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: properly sized OPENFILENAMEW with live buffers.
    if unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    } else {
        None
    }
}

fn px_from_dip(dip: f32, dpi: f32) -> i32 {
    (dip * dpi / 96.0).round() as i32
}

fn apply_rounded_corners(hwnd: HWND, dpi: f32) {
    // SAFETY: asks DWM for rounded corners on Win11 and sets HRGN fallback for Win10.
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const pref).cast(),
            size_of_val(&pref) as u32,
        );
        let w = px_from_dip(WIN_W, dpi);
        let h = px_from_dip(WIN_H, dpi);
        let r = px_from_dip(18.0, dpi) * 2;
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r);
        if !rgn.is_invalid() && SetWindowRgn(hwnd, Some(rgn), true) == 0 {
            let _ = DeleteObject(rgn.into());
        }
    }
}

impl App {
    fn ensure_graphics(&mut self) {
        if self.gfx.is_none() {
            self.gfx = Gfx::new().ok();
        }
        if self.res.is_none()
            && let Some(ref gfx) = self.gfx
        {
            let mut rc = RECT::default();
            // SAFETY: queries client rectangle of our live HWND.
            let _ = unsafe { GetClientRect(self.hwnd, &mut rc) };
            let pw = (rc.right - rc.left).max(1) as u32;
            let ph = (rc.bottom - rc.top).max(1) as u32;
            if let Ok(hrt) = gfx.hwnd_target(self.hwnd, pw, ph, self.dpi) {
                let rt = windows::core::Interface::cast(&hrt).ok();
                if let Some(rt) = rt
                    && let Ok(res) = Res::new(gfx, rt, Some(hrt))
                {
                    banner::ensure_baked(gfx, &res);
                    self.res = Some(res);
                }
            }
        }
    }

    fn release_graphics(&mut self) {
        self.res = None;
        self.gfx = None;
    }

    fn stop_timer(&mut self) {
        if self.timer_ms != 0 {
            // SAFETY: kills our own window timer.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
            self.timer_ms = 0;
        }
    }

    fn update_timer(&mut self, moving: bool) {
        // SAFETY: queries minimized state of our own HWND.
        let iconic = unsafe { IsIconic(self.hwnd).as_bool() };
        let want = if self.ui.game_running || self.hidden_to_tray || self.minimized || iconic {
            0 // Strictly 0% CPU timer wakeups while game runs, hidden, or minimized
        } else if moving {
            16
        } else if self.ui.tab == Tab::Play && self.active {
            33 // ~30 fps glow pulse on hero CTA only while window is foreground/active
        } else {
            0 // 0% CPU when unfocused or idle on Gráficos / Hardware / Logs
        };
        if want != self.timer_ms {
            // SAFETY: manages timer on our own HWND.
            unsafe {
                if self.timer_ms != 0 {
                    let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
                }
                if want != 0 {
                    SetTimer(Some(self.hwnd), TIMER_ANIM, want, None);
                }
            }
            self.timer_ms = want;
        }
    }

    fn hide_to_tray_low_mem(&mut self) {
        self.hidden_to_tray = true;
        self.stop_timer();
        self.release_graphics();
        // SAFETY: hides window to tray cleanly.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        tray::freeze_for_game();
    }

    fn restore_from_tray(&mut self) {
        self.hidden_to_tray = false;
        self.minimized = false;
        // SAFETY: restores window cleanly.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = ShowWindow(self.hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        if self.hidden_to_tray {
            return;
        }
        // SAFETY: invalidates our own HWND for WM_PAINT.
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn spawn_health_scan(&self) {
        let _ = HEALTH_GEN.fetch_add(1, Ordering::AcqRel);
        *PENDING_HEALTH_CFG.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.cfg.clone());
        if HEALTH_IN_FLIGHT.swap(true, Ordering::AcqRel) {
            HEALTH_RETRY.store(true, Ordering::Release);
            return;
        }
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            loop {
                HEALTH_RETRY.store(false, Ordering::Release);
                let seq = HEALTH_GEN.load(Ordering::Acquire);
                let Some(cfg) = PENDING_HEALTH_CFG.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                    break;
                };
                if SHUTTING_DOWN.load(Ordering::Acquire) {
                    break;
                }
                let updated = health::probe_full(&cfg);
                if SHUTTING_DOWN.load(Ordering::Acquire) {
                    break;
                }
                let mut slot = PENDING_HEALTH.lock().unwrap_or_else(|e| e.into_inner());
                if slot.as_ref().is_none_or(|(prev_seq, _)| seq >= *prev_seq) {
                    *slot = Some((seq, updated));
                }
                drop(slot);
                post_if_live(hwnd_raw, WM_HEALTH_READY);
                if !HEALTH_RETRY.load(Ordering::Acquire) {
                    break;
                }
            }
            HEALTH_IN_FLIGHT.store(false, Ordering::Release);
        });
    }

    fn spawn_report_load(&self) {
        let _ = REPORT_GEN.fetch_add(1, Ordering::AcqRel);
        *PENDING_REPORT_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(PathBuf::from(bench::sanitize_path(&self.cfg.log_dir)));
        if REPORT_IN_FLIGHT.swap(true, Ordering::AcqRel) {
            REPORT_RETRY.store(true, Ordering::Release);
            return;
        }
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            loop {
                REPORT_RETRY.store(false, Ordering::Release);
                let seq = REPORT_GEN.load(Ordering::Acquire);
                let Some(log_dir) = PENDING_REPORT_DIR.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                    break;
                };
                if SHUTTING_DOWN.load(Ordering::Acquire) {
                    break;
                }
                let found = bench::latest_report(&log_dir).and_then(|p| {
                    let text = bench::read_preview_capped(&p).ok()?;
                    let mut sum = bench::summarize(&text);
                    if sum.samples == 0
                        && let Some(stderr_line) = text.lines().find(|l| l.starts_with("Log:") || l.starts_with("Log completo:"))
                    {
                        let sp = bench::sanitize_path(stderr_line.split_once(':').map(|(_, r)| r).unwrap_or(""));
                        if !sp.is_empty() {
                            sum = bench::summarize_file(Path::new(sp));
                        }
                    }
                    let name = p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    Some((name, p, text, sum))
                });
                if SHUTTING_DOWN.load(Ordering::Acquire) {
                    break;
                }
                if let Some((name, full_path, text, sum)) = found {
                    let mut slot = PENDING_REPORT.lock().unwrap_or_else(|e| e.into_inner());
                    if slot.as_ref().is_none_or(|(prev_seq, ..)| seq >= *prev_seq) {
                        *slot = Some((seq, name, full_path, text, sum));
                    }
                    drop(slot);
                    post_if_live(hwnd_raw, WM_REPORT_READY);
                }
                if !REPORT_RETRY.load(Ordering::Acquire) {
                    break;
                }
            }
            REPORT_IN_FLIGHT.store(false, Ordering::Release);
        });
    }

    fn paint(&mut self) {
        if self.hidden_to_tray {
            // SAFETY: validates area with zero GPU work while hidden in tray.
            unsafe {
                let _ = ValidateRect(Some(self.hwnd), None);
            }
            return;
        }
        self.ensure_graphics();
        let mut actions = Vec::new();
        let mut lost = false;
        self.anim.step();
        if let Some(ref res) = self.res {
            res.begin(ui::theme::BG0);
            pages::render_app(res, &mut self.anim, &mut self.inp, &mut self.ui, &mut self.cfg, &self.health, &mut actions);
            if res.end().is_err() {
                lost = true;
            }
        }
        self.inp.end_frame();
        if lost {
            self.release_graphics();
        }
        let moving = self.anim.take_moving();
        self.update_timer(moving);
        for a in actions {
            self.handle_action(a);
        }
    }

    fn handle_action(&mut self, action: Action) {
        match action {
            Action::Minimize => {
                if self.ui.game_running {
                    // Return to zero-RAM tray mode while game runs.
                    self.hide_to_tray_low_mem();
                } else {
                    self.minimized = true;
                    self.stop_timer();
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                    }
                }
            }
            Action::Close => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Action::Save => match bench::save_config(&self.cfg) {
                Ok(p) => {
                    self.ui.set_status(format!("Configuração salva ({})", p.file_name().unwrap_or_default().to_string_lossy()), false);
                    self.health.scanned = false;
                    self.spawn_health_scan();
                }
                Err(e) => {
                    self.ui.set_status(e, true);
                }
            },
            Action::ApplyLive => match bench::write_live_skip(&self.cfg) {
                Ok(_) => {
                    self.ui.set_status(
                        format!(
                            "Aplicado ao vivo: FrameGen {} · Nitidez {:.2} · Ambiente {:.2}",
                            self.cfg.fg_label(),
                            self.cfg.sharpen,
                            self.cfg.ambient
                        ),
                        false,
                    );
                    if self.tray_added {
                        tray::update_tray(self.hwnd, self.icon, &format!("Kapemero · FG {} · Ambient {:.2}", self.cfg.fg_label(), self.cfg.ambient));
                    }
                }
                Err(e) => self.ui.set_status(e, true),
            },
            Action::OpenLogs => {
                let d = PathBuf::from(bench::sanitize_path(&self.cfg.log_dir));
                let _ = std::fs::create_dir_all(&d);
                if let Err(e) = open_shell(&d) {
                    self.ui.set_status(e, true);
                }
            }
            Action::OpenSkip => match bench::write_live_skip(&self.cfg) {
                Ok(p) => {
                    if let Err(e) = open_shell(&p) {
                        self.ui.set_status(e, true);
                    }
                }
                Err(e) => self.ui.set_status(e, true),
            },
            Action::OpenShaders => {
                if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                    let p = PathBuf::from(local).join("victory");
                    if let Err(e) = open_shell(&p) {
                        self.ui.set_status(e, true);
                    }
                }
            }
            Action::OpenStreamCache => {
                let p = PathBuf::from(bench::sanitize_path(&self.cfg.stream_cache_dir));
                if let Err(e) = open_shell(&p) {
                    self.ui.set_status(e, true);
                }
            }
            Action::RescanCaches => {
                self.health.scanned = false;
                self.ui.set_status("Verificando hardware, caches SSD e shaders...", false);
                self.spawn_health_scan();
            }
            Action::RefreshReport => {
                self.spawn_report_load();
                self.ui.set_status("Atualizando relatório mais recente...", false);
            }
            Action::OpenLatestReport => {
                if let Some(ref p) = self.ui.report_full_path {
                    if let Err(e) = open_shell(p) {
                        self.ui.set_status(e, true);
                    }
                } else {
                    self.ui.set_status("Nenhum relatório encontrado ainda.", true);
                    self.spawn_report_load();
                }
            }
            Action::BrowseGame => {
                if let Some(p) = browse_exe(self.hwnd, "Selecionar game_scarlett_master.exe", &self.cfg.game_exe) {
                    self.cfg.game_exe = p;
                    self.health.scanned = false;
                    self.spawn_health_scan();
                }
            }
            Action::BrowseVictory => {
                if let Some(p) = browse_exe(self.hwnd, "Selecionar victory.exe", &self.cfg.victory_exe) {
                    self.cfg.victory_exe = p;
                    self.health.scanned = false;
                    self.spawn_health_scan();
                }
            }
            Action::Play => self.start_game(false),
            Action::Benchmark => self.start_game(true),
        }
        self.invalidate();
    }

    fn start_game(&mut self, benchmark: bool) {
        if self.ui.game_running {
            self.ui.set_status("GTA VI já está em execução.", true);
            return;
        }
        if self.health.admin {
            let ans = msg_box(
                self.hwnd,
                "O Launcher está em modo Administrador!\nIsso isola o AMD DxCache e prejudica o carregamento.\n\nDeseja iniciar mesmo assim?",
                "Aviso — Permissão Elevada",
                MB_YESNO.0 | MB_ICONWARNING.0,
            );
            if ans != IDYES.0 {
                return;
            }
        }
        let launched = match bench::launch(&self.cfg, benchmark) {
            Ok(l) => l,
            Err(e) => {
                msg_box(self.hwnd, &e, "Kapemero Launcher", MB_OK.0 | MB_ICONERROR.0);
                return;
            }
        };

        // Mandatory game-mode freeze: pause 100% of animations, release D2D/DWrite/bitmaps,
        // drop process priority to IDLE, trim working set, and hide to system tray.
        self.ui.game_running = true;
        self.game_pid = Some(launched.child.id());

        let tip = if benchmark {
            format!("GTA VI em Benchmark · FG {}", self.cfg.fg_label())
        } else {
            format!("GTA VI em execução · FG {}", self.cfg.fg_label())
        };
        if !self.tray_added {
            tray::add_tray(self.hwnd, self.icon, &tip);
            self.tray_added = true;
        } else {
            tray::update_tray(self.hwnd, self.icon, &tip);
        }
        self.hide_to_tray_low_mem();

        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut child = launched.child;
            let raw = HANDLE(child.as_raw_handle());
            // Block on kernel handle with 0% CPU polling.
            // SAFETY: valid owned child process handle while `child` is alive.
            unsafe {
                let _ = WaitForSingleObject(raw, INFINITE);
            }
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            let report = launched.bench.map(|b| bench::write_report(&b, started.elapsed().as_secs_f64(), code));
            if !SHUTTING_DOWN.load(Ordering::Acquire) {
                *PENDING_GAME_RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some((code, report));
                post_if_live(hwnd_raw, tray::WM_GAME_DONE);
            }
        });
    }

    fn on_game_done(&mut self) {
        self.ui.game_running = false;
        self.game_pid = None;
        self.hidden_to_tray = false;
        tray::restore_after_game();
        if self.tray_added {
            tray::remove_tray(self.hwnd);
            self.tray_added = false;
        }
        if let Some((code, report)) = PENDING_GAME_RESULT.lock().unwrap_or_else(|e| e.into_inner()).take() {
            if let Some(txt) = report {
                self.ui.report_summary = bench::summarize(&txt);
                self.ui.report_text = txt;
                self.ui.set_status(format!("Benchmark concluído (ExitCode {code})."), code != 0);
                self.ui.switch_tab(Tab::Logs, &mut self.anim);
                self.spawn_report_load();
            } else {
                self.ui.set_status(format!("GTA VI encerrado (ExitCode {code})."), code != 0);
            }
        }
        self.spawn_health_scan();
        self.restore_from_tray();
    }
}

fn mouse_xy(lp: LPARAM, dpi: f32) -> (f32, f32) {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    let s = 96.0 / dpi.max(96.0);
    (x * s, y * s)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: balanced BeginPaint/EndPaint for WM_PAINT.
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
            }
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.paint();
                }
            });
            // SAFETY: balanced with BeginPaint.
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    let (mx, my) = mouse_xy(lp, app.dpi);
                    let moved = (mx - app.last_mx).abs() >= 1.5 || (my - app.last_my).abs() >= 1.5;
                    app.inp.mx = mx;
                    app.inp.my = my;
                    if !app.tracking_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        // SAFETY: valid TRACKMOUSEEVENT struct for our HWND.
                        if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                            app.tracking_mouse = true;
                        }
                    }
                    if app.inp.active_slider.is_some() || moved {
                        app.last_mx = mx;
                        app.last_my = my;
                        app.invalidate();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.tracking_mouse = false;
                    if app.inp.active_slider.is_none() {
                        app.inp.mx = -100.0;
                        app.inp.my = -100.0;
                        app.inp.tooltip = None;
                        app.last_mx = -100.0;
                        app.last_my = -100.0;
                        app.invalidate();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mut drag = false;
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    let (mx, my) = mouse_xy(lp, app.dpi);
                    app.inp.mx = mx;
                    app.inp.my = my;
                    app.last_mx = mx;
                    app.last_my = my;
                    app.inp.down = true;
                    app.inp.pressed = true;
                    // Drag borderless window only on empty top-bar space.
                    if pages::TITLE_DRAG_ZONE.contains(mx, my)
                        && !pages::SEARCH_RECT.contains(mx, my)
                        && !(636.0..910.0).contains(&mx)
                        && mx < 1168.0
                    {
                        drag = true;
                        app.inp.pressed = false;
                        app.inp.down = false;
                    }
                    app.invalidate();
                }
            });
            if drag {
                // SAFETY: initiates standard window drag on our borderless HWND.
                unsafe {
                    let _ = ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                }
            } else {
                // SAFETY: captures pointer so slider releases outside the window are always observed.
                unsafe {
                    SetCapture(hwnd);
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            // SAFETY: balanced with SetCapture on WM_LBUTTONDOWN.
            unsafe {
                let _ = ReleaseCapture();
            }
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    let (mx, my) = mouse_xy(lp, app.dpi);
                    app.inp.mx = mx;
                    app.inp.my = my;
                    app.inp.down = false;
                    app.inp.released = true;
                    app.inp.active_slider = None;
                    app.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.inp.down = false;
                    app.inp.active_slider = None;
                }
            });
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            let active = (wp.0 & 0xFFFF) != 0;
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.active = active;
                    app.update_timer(false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.inp.wheel += delta;
                    app.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut()
                    && app.ui.search_focused
                {
                    if wp.0 == VK_BACK {
                        app.ui.search.pop();
                        app.invalidate();
                    } else if wp.0 == VK_ESCAPE {
                        app.ui.search.clear();
                        app.ui.search_focused = false;
                        app.invalidate();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp.0 as u32)
                && !ch.is_control()
            {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut()
                        && app.ui.search_focused
                        && app.ui.search.len() < 48
                    {
                        app.ui.search.push(ch);
                        if app.ui.tab != Tab::Graphics {
                            app.ui.switch_tab(Tab::Graphics, &mut app.anim);
                        }
                        app.invalidate();
                    }
                });
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let new_dpi = (wp.0 & 0xFFFF) as f32;
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.dpi = new_dpi.max(96.0);
                    app.release_graphics();
                    apply_rounded_corners(hwnd, app.dpi);
                    app.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_SIZE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.minimized = wp.0 as u32 == SIZE_MINIMIZED;
                    app.update_timer(false);
                    if !app.minimized
                        && let Some(ref res) = app.res
                        && let Some(ref hrt) = res.hwnd_rt
                    {
                        let pw = (lp.0 & 0xFFFF) as u32;
                        let ph = ((lp.0 >> 16) & 0xFFFF) as u32;
                        if pw > 0 && ph > 0 {
                            // SAFETY: valid resize of hwnd render target.
                            let _ = unsafe { hrt.Resize(&windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: pw, height: ph }) };
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_HEALTH_READY => {
            if let Some((_, h)) = PENDING_HEALTH.lock().unwrap_or_else(|e| e.into_inner()).take() {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.health = h;
                        app.invalidate();
                    }
                });
            }
            return LRESULT(0);
        }
        WM_REPORT_READY => {
            if let Some((_, name, full_path, text, sum)) = PENDING_REPORT.lock().unwrap_or_else(|e| e.into_inner()).take() {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.ui.report_path = name;
                        app.ui.report_full_path = Some(full_path);
                        app.ui.report_text = text;
                        app.ui.report_summary = sum;
                        app.invalidate();
                    }
                });
            }
            return LRESULT(0);
        }
        tray::WM_GAME_DONE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.on_game_done();
                }
            });
            return LRESULT(0);
        }
        tray::WM_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow().as_ref() {
                        tray::show_menu(hwnd, &app.cfg, app.ui.game_running);
                    }
                });
            } else if ev == WM_LBUTTONDBLCLK {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.restore_from_tray();
                    }
                });
            }
            return LRESULT(0);
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    match id {
                        tray::CMD_OPEN => {
                            app.restore_from_tray();
                        }
                        tray::CMD_FG_OFF => {
                            app.cfg.fg_mode_idx = 0;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_FG_2X => {
                            app.cfg.fg_mode_idx = 1;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_FG_3X => {
                            app.cfg.fg_mode_idx = 2;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_AMB_075 => {
                            app.cfg.ambient = 0.75;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_AMB_100 => {
                            app.cfg.ambient = 1.00;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_SHARP_045 => {
                            app.cfg.sharpen = 0.45;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_SHARP_075 => {
                            app.cfg.sharpen = 0.75;
                            app.handle_action(Action::ApplyLive);
                        }
                        tray::CMD_EXIT => unsafe {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        },
                        _ => {}
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            let running_pid = APP.with(|cell| cell.borrow().as_ref().and_then(|a| if a.ui.game_running { a.game_pid } else { None }));
            if let Some(pid) = running_pid {
                let ans = msg_box(
                    hwnd,
                    "O GTA VI ainda está em execução.\n\nSim: encerrar GTA VI e fechar o launcher.\nNão: manter GTA VI rodando e fechar apenas o launcher.\nCancelar: continuar na bandeja.",
                    "Kapemero Launcher — Jogo em execução",
                    MB_YESNOCANCEL.0 | MB_ICONWARNING.0,
                );
                if ans == IDCANCEL.0 {
                    APP.with(|cell| {
                        if let Some(app) = cell.borrow_mut().as_mut() {
                            app.hide_to_tray_low_mem();
                        }
                    });
                    return LRESULT(0);
                }
                if ans == IDYES.0 {
                    terminate_pid(pid);
                }
            }
            SHUTTING_DOWN.store(true, Ordering::Release);
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.stop_timer();
                    let _ = bench::save_config(&app.cfg);
                    if app.tray_added {
                        tray::remove_tray(hwnd);
                        app.tray_added = false;
                    }
                    tray::free_icon(app.icon);
                    app.release_graphics();
                }
            });
            // SAFETY: destroys window and posts WM_QUIT.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            // SAFETY: exits message loop.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: standard default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn render_snapshots(out_dir: &Path) -> Result<(), String> {
    let _com = ComGuard::new();
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let gfx = Gfx::new().map_err(|e| format!("D2D factory: {e}"))?;
    let (wic, bmp) = ui::gfx::create_wic_bitmap(WIN_W as u32, WIN_H as u32).map_err(|e| format!("WIC bitmap: {e}"))?;
    let rt = gfx.wic_target(&bmp, 96.0).map_err(|e| format!("WIC RT: {e}"))?;
    let res = Res::new(&gfx, rt, None).map_err(|e| format!("Res: {e}"))?;
    banner::ensure_baked(&gfx, &res);

    let mut cfg = LauncherConfig::default();
    cfg.apply_profile(config::Profile::Equilibrado);
    let health = health::probe_full(&cfg);

    let mut ui_state = UiState::default();
    if let Some(p) = bench::latest_report(Path::new(&cfg.log_dir))
        && let Ok(text) = bench::read_preview_capped(&p)
    {
        let mut sum = bench::summarize(&text);
        if sum.samples == 0
            && let Some(stderr_line) = text.lines().find(|l| l.starts_with("Log:") || l.starts_with("Log completo:"))
        {
            let sp = bench::sanitize_path(stderr_line.split_once(':').map(|(_, r)| r).unwrap_or(""));
            if !sp.is_empty() {
                sum = bench::summarize_file(Path::new(sp));
            }
        }
        ui_state.report_path = p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        ui_state.report_full_path = Some(p);
        ui_state.report_summary = sum;
        ui_state.report_text = text;
    }

    let views: [(&str, Tab, GraphicsMode); 5] = [
        ("0_jogar.png", Tab::Play, GraphicsMode::Quick),
        ("1_graficos_rapido.png", Tab::Graphics, GraphicsMode::Quick),
        ("2_graficos_avancado.png", Tab::Graphics, GraphicsMode::Advanced),
        ("3_hardware.png", Tab::Hardware, GraphicsMode::Quick),
        ("4_logs.png", Tab::Logs, GraphicsMode::Quick),
    ];

    for (name, tab, mode) in views {
        let mut anim = Anim::default();
        anim.set(ui::anim::id("page_enter"), 1.0);
        anim.set(ui::anim::id("nav_active"), tab.idx() as f32);
        let mut inp = Input::default();
        let mut actions = Vec::new();
        ui_state.tab = tab;
        ui_state.gfx_mode = mode;

        res.begin(ui::theme::BG0);
        pages::render_app(&res, &mut anim, &mut inp, &mut ui_state, &mut cfg, &health, &mut actions);
        res.end().map_err(|e| format!("EndDraw {name}: {e}"))?;
        ui::gfx::save_wic_png(&wic, &bmp, &out_dir.join(name)).map_err(|e| format!("PNG {name}: {e}"))?;
    }
    Ok(())
}

fn run_gui() -> Result<(), String> {
    let _com = ComGuard::new();
    // SAFETY: standard Win32 window registration and message loop.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        let icon = tray::create_vice_icon();
        let class_name = w!("KapemeroViceLauncher");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hIcon: icon,
            hIconSm: icon,
            hCursor: windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err("RegisterClassExW falhou".into());
        }

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("Kapemero Legacy Launcher"),
            WS_POPUP | WS_VISIBLE | WS_MINIMIZEBOX | WS_SYSMENU,
            100,
            60,
            WIN_W as i32,
            WIN_H as i32,
            None,
            None,
            Some(hinst),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        let dpi = (GetDpiForWindow(hwnd) as f32).max(96.0);
        let ww = px_from_dip(WIN_W, dpi);
        let wh = px_from_dip(WIN_H, dpi);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (x, y) = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let wa = mi.rcWork;
            (wa.left + (wa.right - wa.left - ww) / 2, wa.top + (wa.bottom - wa.top - wh) / 2)
        } else {
            (100, 60)
        };
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
            hwnd,
            None,
            x,
            y,
            ww,
            wh,
            windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );
        apply_rounded_corners(hwnd, dpi);

        let cfg = LauncherConfig::load();
        let health = health::probe_instant();
        let mut app = App {
            hwnd,
            dpi,
            icon,
            tray_added: false,
            tracking_mouse: false,
            minimized: false,
            hidden_to_tray: false,
            active: true,
            game_pid: None,
            last_mx: -100.0,
            last_my: -100.0,
            timer_ms: 0,
            gfx: None,
            res: None,
            anim: Anim::default(),
            inp: Input::default(),
            ui: UiState::default(),
            cfg,
            health,
        };
        app.spawn_health_scan();
        app.spawn_report_load();
        app.update_timer(false);
        app.invalidate();

        APP.with(|cell| *cell.borrow_mut() = Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn self_test() {
    let mut cfg = LauncherConfig::default();
    cfg.apply_profile(config::Profile::Equilibrado);
    let parsed = LauncherConfig::from_kv_text(&cfg.to_kv_text());
    assert_eq!(cfg, parsed);
    let skip = bench::write_live_skip(&cfg).expect("write_live_skip");
    let map = env::build_env_map(&cfg, &skip);
    for (k, v, _) in config::LOCKED_FLAGS {
        assert_eq!(map.get(k).map(String::as_str), Some(v), "locked flag {k}");
    }
    assert_eq!(map.get("VICTORY_IGPU_FG_DEVICE").map(String::as_str), Some("same"));
    assert_eq!(map.get("VICTORY_IGPU_FG").map(String::as_str), Some("2"));
}

fn main() {
    restrict_dll_search();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        self_test();
        return;
    }
    if let Some(idx) = args.iter().position(|a| a == "--snapshot") {
        let dir = args.get(idx + 1).map_or_else(|| PathBuf::from("snapshots"), PathBuf::from);
        if let Err(e) = render_snapshots(&dir) {
            std::process::exit(if e.is_empty() { 1 } else { 2 });
        }
        return;
    }
    if let Err(e) = run_gui() {
        let _ = e;
        std::process::exit(1);
    }
}
