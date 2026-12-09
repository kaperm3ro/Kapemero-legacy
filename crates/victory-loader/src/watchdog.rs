//! Non-invasive RAGE 9 30-second watchdog controller and heartbeat supervisor.
//!
//! The title spawns a high-priority watchdog thread (`+0x2215af6..+0x2215c78`)
//! that terminates the process with a deliberate null-pointer write if the
//! heartbeat counter at `+0x71b6338` stops changing for 30 one-second ticks
//! (`+0x2215c35` during boot, or `+0x23cf683` once the render callback at
//! `+0x71b6348` is registered).
//!
//! Bit 0 of `+0x71b6340` is the watchdog's own clean exit flag (`+0x2215c44`).
//! Setting it before title startup lets the watchdog exit cleanly without
//! patching any `.text` code, while leaving `+0x71b6338` untouched so our
//! non-destructive supervisor can report real progress or long stalls.
//!
//! Controlled by `VICTORY_TITLE_WATCHDOG`:
//! - unset / `0` / `off` (default): quiet watchdog cleanly + monitor heartbeat.
//! - `1` / `strict` / `on`: leave the original 30-second console watchdog active.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

/// Boot/early deliberate null write: `mov dword ptr [0], 0`
pub const RVA_TRAP_BOOT: usize = 0x0221_5C35;
pub const TRAP_BOOT_BYTES: [u8; 11] = [
    0xC7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Watchdog quit-flag read: `mov cl, [rip + 0x04FA06F6]` -> `+0x71B6340`
pub const RVA_QUIT_LOAD: usize = 0x0221_5C44;
pub const QUIT_LOAD_BYTES: [u8; 6] = [0x8A, 0x0D, 0xF6, 0x06, 0xFA, 0x04];

/// Runtime callback deliberate null write: `mov dword ptr [0], 0x4D8BD421`
pub const RVA_TRAP_CALLBACK: usize = 0x023C_F683;
pub const TRAP_CALLBACK_BYTES: [u8; 11] = [
    0xC7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xD4, 0x8B, 0x4D,
];

/// Title heartbeat counter (`u64`), read-only for our supervisor.
pub const RVA_HEARTBEAT: usize = 0x071B_6338;
/// Watchdog clean-exit byte (bit 0 = quit).
pub const RVA_QUIT_FLAG: usize = 0x071B_6340;

const POLL_INTERVAL_MS: u64 = 200;
const REPORT_EVERY_TICKS: u64 = 50; // 50 * 200 ms = 10 s
const STALL_WARN_SECS: u64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchdogMode {
    Quiet,
    Strict,
}

pub fn parse_mode(raw: Option<&str>) -> WatchdogMode {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("1" | "on" | "strict" | "true") => WatchdogMode::Strict,
        _ => WatchdogMode::Quiet,
    }
}

pub fn configured_mode() -> WatchdogMode {
    let val = std::env::var("VICTORY_TITLE_WATCHDOG").ok();
    parse_mode(val.as_deref())
}

/// Verifies all three expected instruction signatures and data-offset bounds
/// inside a mapped image slice starting at `base` of length `size`.
///
/// # Safety
/// `[base, base + size)` must be readable memory belonging to the mapped image.
pub unsafe fn verify_signatures(base: usize, size: usize) -> bool {
    let min_end = (RVA_TRAP_BOOT + TRAP_BOOT_BYTES.len())
        .max(RVA_QUIT_LOAD + QUIT_LOAD_BYTES.len())
        .max(RVA_TRAP_CALLBACK + TRAP_CALLBACK_BYTES.len())
        .max(RVA_HEARTBEAT + 8)
        .max(RVA_QUIT_FLAG + 1);
    if size < min_end {
        return false;
    }
    // SAFETY: every range was bounds-checked against `size` above.
    unsafe {
        let boot = std::slice::from_raw_parts((base + RVA_TRAP_BOOT) as *const u8, TRAP_BOOT_BYTES.len());
        let quit_ld = std::slice::from_raw_parts((base + RVA_QUIT_LOAD) as *const u8, QUIT_LOAD_BYTES.len());
        let cb = std::slice::from_raw_parts((base + RVA_TRAP_CALLBACK) as *const u8, TRAP_CALLBACK_BYTES.len());
        boot == TRAP_BOOT_BYTES && quit_ld == QUIT_LOAD_BYTES && cb == TRAP_CALLBACK_BYTES
    }
}

/// Applies the configured watchdog policy to the mapped main title image.
///
/// # Safety
/// `[base, base + size)` must remain mapped for the lifetime of the process,
/// with `+0x71B6338..+0x71B6341` inside writable image data.
pub unsafe fn apply_asked(base: usize, size: usize) {
    if configured_mode() == WatchdogMode::Strict {
        tracing::info!("kapemero-watchdog: left active per VICTORY_TITLE_WATCHDOG=1");
        return;
    }

    // SAFETY: caller guarantees `[base, base + size)` is mapped and readable.
    if !unsafe { verify_signatures(base, size) } {
        tracing::warn!(
            base = format_args!("{base:#x}"),
            size,
            "kapemero-watchdog: build signatures did not match; leaving title watchdog untouched"
        );
        return;
    }

    let quit_addr = base + RVA_QUIT_FLAG;
    let hb_addr = base + RVA_HEARTBEAT;

    // Arm the quit flag immediately before title threads spawn.
    // SAFETY: verified writable data offset within the mapped image.
    unsafe {
        let flag = &*(quit_addr as *const AtomicU8);
        flag.fetch_or(1, Ordering::SeqCst);
    }

    println!(
        "watchdog       30 s title watchdog quieted via +0x{RVA_QUIT_FLAG:x} (heartbeat supervisor active; VICTORY_TITLE_WATCHDOG=1 restores)"
    );
    tracing::info!(
        quit_flag = format_args!("{quit_addr:#x}"),
        heartbeat = format_args!("{hb_addr:#x}"),
        "kapemero-watchdog: clean quit flag armed + 10s heartbeat supervisor started"
    );

    let spawned = std::thread::Builder::new()
        .name("kapemero-watchdog".to_owned())
        .spawn(move || {
            let mut ticks: u64 = 0;
            let mut last_hb: u64 = 0;
            let mut stalled_s: u64 = 0;
            let mut elapsed_s: u64 = 0;

            loop {
                // Keep bit 0 armed faster than the watchdog's 1000 ms sleep in case
                // static constructors clear the flag during early boot.
                // SAFETY: image stays mapped for process lifetime.
                unsafe {
                    let flag = &*(quit_addr as *const AtomicU8);
                    flag.fetch_or(1, Ordering::SeqCst);
                }

                ticks += 1;
                if ticks % REPORT_EVERY_TICKS == 0 {
                    elapsed_s += 10;
                    // SAFETY: aligned 8-byte global in mapped image data.
                    let hb = unsafe {
                        let counter = &*(hb_addr as *const AtomicU64);
                        counter.load(Ordering::Relaxed)
                    };
                    if hb == 0 {
                        tracing::info!(
                            elapsed_s,
                            heartbeat = 0,
                            "kapemero-watchdog: boot/streaming in progress (waiting for first frame heartbeat)"
                        );
                    } else if hb != last_hb {
                        let delta = hb.wrapping_sub(last_hb);
                        last_hb = hb;
                        stalled_s = 0;
                        tracing::info!(
                            elapsed_s,
                            heartbeat = hb,
                            delta,
                            "kapemero-watchdog: title heartbeat advancing"
                        );
                    } else {
                        stalled_s += 10;
                        if stalled_s >= STALL_WARN_SECS {
                            tracing::warn!(
                                elapsed_s,
                                heartbeat = hb,
                                stalled_s,
                                "kapemero-watchdog: title heartbeat unchanged (long shader build or deadlock)"
                            );
                        } else {
                            tracing::info!(
                                elapsed_s,
                                heartbeat = hb,
                                stalled_s,
                                "kapemero-watchdog: title heartbeat paused"
                            );
                        }
                    }
                }

                std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
            }
        });

    if let Err(error) = spawned {
        tracing::warn!(%error, "kapemero-watchdog: failed to spawn supervisor thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parsing_defaults_to_quiet_and_respects_strict() {
        assert_eq!(parse_mode(None), WatchdogMode::Quiet);
        assert_eq!(parse_mode(Some("0")), WatchdogMode::Quiet);
        assert_eq!(parse_mode(Some("off")), WatchdogMode::Quiet);
        assert_eq!(parse_mode(Some("1")), WatchdogMode::Strict);
        assert_eq!(parse_mode(Some("strict")), WatchdogMode::Strict);
    }

    #[test]
    fn signature_verification_rejects_short_or_mismatched_buffers() {
        let small = vec![0u8; 4096];
        assert!(!unsafe { verify_signatures(small.as_ptr() as usize, small.len()) });
    }
}