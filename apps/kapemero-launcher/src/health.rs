//! Machine and cache probing. Everything here is cheap and runs off the UI thread.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::bench::sanitize_path;
use crate::config::LauncherConfig;

const MAX_SCAN_DEPTH: usize = 16;

#[derive(Clone, Default, Debug)]
pub struct Health {
    pub scanned: bool,
    pub admin: bool,
    pub agility_ok: bool,
    pub game_ok: bool,
    pub victory_ok: bool,
    pub cpu: String,
    pub gpu: String,
    pub vram_mb: u64,
    pub ram_mb: u64,
    pub shader_mb: f64,
    pub shader_files: usize,
    pub dx_mb: f64,
    pub stream_gb: f64,
    pub stream_files: usize,
    pub stream_ok: bool,
}

pub fn is_elevated() -> bool {
    // SAFETY: plain token query on our own process.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elev).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

pub fn cpu_name() -> String {
    use std::arch::x86_64::__cpuid;
    // CPUID leaves 0x8000_0002..4 exist on every x86-64 CPU the project supports.
    let words: Vec<u32> = if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return "CPU desconhecida".into();
    } else {
        (0x8000_0002u32..=0x8000_0004)
            .flat_map(|leaf| {
                let r = __cpuid(leaf);
                [r.eax, r.ebx, r.ecx, r.edx]
            })
            .collect()
    };
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let text = String::from_utf8_lossy(&bytes);
    text.trim_matches(char::from(0)).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn gpu_info() -> (String, u64) {
    // SAFETY: plain DXGI enumeration.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return ("GPU desconhecida".into(), 0);
        };
        let mut best: Option<(u64, String)> = None;
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || desc.VendorId == 0x1414 {
                continue;
            }
            let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_owned();
            let vram = desc.DedicatedVideoMemory as u64;
            if best.as_ref().is_none_or(|(v, _)| vram > *v) {
                best = Some((vram, name));
            }
        }
        best.map_or(("GPU desconhecida".into(), 0), |(v, n)| (n, v >> 20))
    }
}

fn ram_mb() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a correctly sized structure.
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() { m.ullTotalPhys >> 20 } else { 0 }
}

/// Bytes and file count under `path` (bounded recursion; skips symlinks/junctions to avoid NTFS loops).
pub fn dir_stats(path: &Path) -> (u64, usize) {
    dir_stats_inner(path, 0)
}

fn dir_stats_inner(path: &Path, depth: usize) -> (u64, usize) {
    if depth >= MAX_SCAN_DEPTH {
        return (0, 0);
    }
    let Ok(entries) = std::fs::read_dir(path) else { return (0, 0) };
    let (mut bytes, mut files) = (0u64, 0usize);
    for e in entries.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let (b, f) = dir_stats_inner(&e.path(), depth + 1);
            bytes = bytes.saturating_add(b);
            files = files.saturating_add(f);
        } else if ft.is_file()
            && let Ok(m) = e.metadata()
        {
            bytes = bytes.saturating_add(m.len());
            files = files.saturating_add(1);
        }
    }
    (bytes, files)
}

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Zero-I/O instant probe safe for UI startup (<0.2 ms, never touches HDD or DXGI).
pub fn probe_instant() -> Health {
    Health {
        scanned: false,
        admin: is_elevated(),
        cpu: cpu_name(),
        gpu: "Detectando GPU...".into(),
        ram_mb: ram_mb(),
        ..Health::default()
    }
}

/// Hardware + path existence probe (runs off UI thread so spun-down HDDs never freeze the window).
pub fn probe_static(cfg: &LauncherConfig) -> Health {
    let (gpu, vram_mb) = gpu_info();
    let victory = PathBuf::from(sanitize_path(&cfg.victory_exe));
    let game = Path::new(sanitize_path(&cfg.game_exe));
    Health {
        scanned: false,
        admin: is_elevated(),
        agility_ok: victory.parent().is_some_and(|p| p.join("D3D12").join("D3D12Core.dll").is_file()),
        game_ok: game.is_file(),
        victory_ok: victory.is_file(),
        cpu: cpu_name(),
        gpu,
        vram_mb,
        ram_mb: ram_mb(),
        ..Health::default()
    }
}

/// Slow part: cache sizes (walks tens of thousands of files).
pub fn scan_caches(cfg: &LauncherConfig, mut h: Health) -> Health {
    let (b, f) = dir_stats(&local_app_data().join("victory"));
    h.shader_mb = b as f64 / 1_048_576.0;
    h.shader_files = f;
    let (b, _) = dir_stats(&local_app_data().join("AMD").join("DxCache"));
    h.dx_mb = b as f64 / 1_048_576.0;
    let stream = Path::new(sanitize_path(&cfg.stream_cache_dir));
    h.stream_ok = stream.is_dir();
    let (b, f) = dir_stats(stream);
    h.stream_gb = b as f64 / 1_073_741_824.0;
    h.stream_files = f;
    h.scanned = true;
    h
}

/// Full background probe (hardware + paths + cache scan), strictly off UI thread.
pub fn probe_full(cfg: &LauncherConfig) -> Health {
    let base = probe_static(cfg);
    scan_caches(cfg, base)
}
