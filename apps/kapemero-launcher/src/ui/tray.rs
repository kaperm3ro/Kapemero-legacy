//! Game-mode system tray icon, right-click live-control menu, and CPU/RAM freeze.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::{
    GetCurrentProcess, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, HICON,
    ICONINFO, LoadIconW, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, IDI_APPLICATION,
};
use windows::core::PCWSTR;

use crate::config::LauncherConfig;
use crate::ui::theme;

pub const WM_TRAY: u32 = 0x8001;
pub const WM_GAME_DONE: u32 = 0x8002;

pub const CMD_OPEN: usize = 9001;
pub const CMD_FG_OFF: usize = 9010;
pub const CMD_FG_2X: usize = 9011;
pub const CMD_FG_3X: usize = 9012;
pub const CMD_AMB_075: usize = 9020;
pub const CMD_AMB_100: usize = 9021;
pub const CMD_SHARP_045: usize = 9030;
pub const CMD_SHARP_075: usize = 9031;
pub const CMD_EXIT: usize = 9099;

/// Creates a crisp procedural 32x32 Vice City gradient icon (no external `.ico` file needed).
pub fn create_vice_icon() -> HICON {
    const N: usize = 32;
    let mut pixels = vec![0u32; N * N];
    let c = (N as f32 - 1.0) * 0.5;
    for y in 0..N {
        for x in 0..N {
            let dx = (x as f32 - c) / c;
            let dy = (y as f32 - c) / c;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 0.94 {
                let t = ((x + y) as f32 / ((N - 1) * 2) as f32).clamp(0.0, 1.0);
                let rgb = if t < 0.45 {
                    theme::mix(theme::VIOLET, theme::MAGENTA, t / 0.45)
                } else if t < 0.78 {
                    theme::mix(theme::MAGENTA, theme::CORAL_PINK, (t - 0.45) / 0.33)
                } else {
                    theme::mix(theme::CORAL_PINK, theme::YELLOW, (t - 0.78) / 0.22)
                };
                // Subtle dark sunset horizon cutout inside lower half.
                let col = if dist < 0.58 && (19..=20).contains(&y) {
                    theme::BG0
                } else if dist < 0.62 && y > 13 && y < 23 {
                    theme::mix(theme::YELLOW, theme::ORANGE, (y - 13) as f32 / 10.0)
                } else {
                    rgb
                };
                let alpha = if dist > 0.88 {
                    ((0.94 - dist) / 0.06 * 255.0).clamp(0.0, 255.0) as u32
                } else {
                    255
                };
                pixels[y * N + x] = (alpha << 24) | col;
            }
        }
    }
    let mask = vec![0u8; N * N / 8];
    // SAFETY: valid 32x32 BGRA bitmap buffers passed to GDI icon creation.
    unsafe {
        let color: HBITMAP = CreateBitmap(N as i32, N as i32, 1, 32, Some(pixels.as_ptr().cast()));
        let mono: HBITMAP = CreateBitmap(N as i32, N as i32, 1, 1, Some(mask.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mono,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info).unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
        if !color.is_invalid() {
            let _ = DeleteObject(color.into());
        }
        if !mono.is_invalid() {
            let _ = DeleteObject(mono.into());
        }
        icon
    }
}

fn fill_tip(dst: &mut [u16; 128], text: &str) {
    dst.fill(0);
    for (d, s) in dst.iter_mut().zip(text.encode_utf16().take(127)) {
        *d = s;
    }
}

fn make_nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    fill_tip(&mut nid.szTip, tip);
    nid
}

pub fn add_tray(hwnd: HWND, icon: HICON, tip: &str) {
    let nid = make_nid(hwnd, icon, tip);
    // SAFETY: properly sized NOTIFYICONDATAW.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn update_tray(hwnd: HWND, icon: HICON, tip: &str) {
    let nid = make_nid(hwnd, icon, tip);
    // SAFETY: properly sized NOTIFYICONDATAW.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn remove_tray(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    // SAFETY: properly sized NOTIFYICONDATAW.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn free_icon(icon: HICON) {
    if !icon.is_invalid() {
        // SAFETY: destroys icon we own.
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
}

/// Drops launcher priority to IDLE and trims working set while GTA VI runs.
pub fn freeze_for_game() {
    // SAFETY: operates on current process handle only.
    unsafe {
        let me = GetCurrentProcess();
        let _ = SetPriorityClass(me, IDLE_PRIORITY_CLASS);
        let _ = EmptyWorkingSet(me);
    }
}

pub fn restore_after_game() {
    // SAFETY: operates on current process handle only.
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
    }
}

pub fn show_menu(hwnd: HWND, cfg: &LauncherConfig, running: bool) {
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    // SAFETY: standard Win32 popup menu lifecycle.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let header = wide(if running { "GTA VI em execução (modo baixo uso)" } else { "Kapemero Launcher" });
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(header.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let open = wide("Abrir Launcher");
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, PCWSTR(open.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let fg_items = [
            (CMD_FG_OFF, "FrameGen Ao Vivo: Desligado (1x)", cfg.fg_mode_idx == 0),
            (CMD_FG_2X, "FrameGen Ao Vivo: 2x", cfg.fg_mode_idx == 1),
            (CMD_FG_3X, "FrameGen Ao Vivo: 3x", cfg.fg_mode_idx == 2),
        ];
        for (id, label, chk) in fg_items {
            let w = wide(label);
            let _ = AppendMenuW(menu, MF_STRING | if chk { MF_CHECKED } else { MF_UNCHECKED }, id, PCWSTR(w.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        for (id, label, chk) in [
            (CMD_AMB_075, "Luz Ambiente Ao Vivo: 0,75", (cfg.ambient - 0.75).abs() < 0.05),
            (CMD_AMB_100, "Luz Ambiente Ao Vivo: 1,00", (cfg.ambient - 1.00).abs() < 0.05),
            (CMD_SHARP_045, "Nitidez Ao Vivo: 0,45", (cfg.sharpen - 0.45).abs() < 0.05),
            (CMD_SHARP_075, "Nitidez Ao Vivo: 0,75", (cfg.sharpen - 0.75).abs() < 0.05),
        ] {
            let w = wide(label);
            let _ = AppendMenuW(menu, MF_STRING | if chk { MF_CHECKED } else { MF_UNCHECKED }, id, PCWSTR(w.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let exit = wide("Sair do Launcher");
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(exit.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
    }
}
