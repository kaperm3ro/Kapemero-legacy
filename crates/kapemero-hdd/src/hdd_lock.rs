//! Serializes physical rotational HDD platter accesses while allowing SSD cache
//! hits, RAM slab hits, and CPU ZLIB/BCPack decompression to run fully in parallel.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

static HDD_READ_LOCK: Mutex<()> = Mutex::new(());

pub static HDD_SERIAL_READS: AtomicU64 = AtomicU64::new(0);
pub static HDD_LOCK_WAIT_US: AtomicU64 = AtomicU64::new(0);
pub static SLAB_HITS: AtomicU64 = AtomicU64::new(0);
pub static SLAB_MISSES: AtomicU64 = AtomicU64::new(0);
pub static SLAB_SINGLEFLIGHT_WAITS: AtomicU64 = AtomicU64::new(0);
pub static SLAB_BYTES_SERVED: AtomicU64 = AtomicU64::new(0);
pub static ELEVATOR_REORDERS: AtomicU64 = AtomicU64::new(0);
pub static SSD_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
pub static SSD_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);
pub static SSD_CACHE_BYTES_SAVED: AtomicU64 = AtomicU64::new(0);

static TELEMETRY_SINCE: LazyLock<Mutex<Instant>> = LazyLock::new(|| Mutex::new(Instant::now()));
const TELEMETRY_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerializeMode {
    Off,
    Auto,
    Always,
}

/// Controls physical HDD read serialization (`VICTORY_DSTORAGE_HDD_SERIALIZE`).
/// Default: `auto` (serializes only handles detected on rotational disks).
pub fn serialize_mode() -> SerializeMode {
    static MODE: OnceLock<SerializeMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        match std::env::var("VICTORY_DSTORAGE_HDD_SERIALIZE")
            .as_deref()
            .map(str::trim)
        {
            Ok("0" | "off" | "false" | "no") => SerializeMode::Off,
            Ok("1" | "on" | "force" | "always" | "true") => SerializeMode::Always,
            _ => SerializeMode::Auto,
        }
    })
}

/// Resolves whether a given open file should be treated as rotational HDD.
pub fn is_file_hdd(file: &std::fs::File) -> bool {
    match serialize_mode() {
        SerializeMode::Off => false,
        SerializeMode::Always => true,
        SerializeMode::Auto => crate::probe::file_is_hdd(file) == Some(true),
    }
}

pub struct HddReadGuard(#[allow(dead_code)] MutexGuard<'static, ()>);

/// Acquires exclusive access to the physical HDD arm and records contention time.
pub fn acquire() -> HddReadGuard {
    let t0 = Instant::now();
    let guard = HDD_READ_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let wait_us = t0.elapsed().as_micros() as u64;
    HDD_SERIAL_READS.fetch_add(1, Relaxed);
    HDD_LOCK_WAIT_US.fetch_add(wait_us, Relaxed);
    maybe_log_telemetry();
    HddReadGuard(guard)
}

pub fn maybe_log_telemetry() {
    let Ok(mut since) = TELEMETRY_SINCE.try_lock() else {
        return;
    };
    if since.elapsed() < TELEMETRY_EVERY {
        return;
    }
    *since = Instant::now();
    drop(since);

    let reads = HDD_SERIAL_READS.load(Relaxed);
    let slab_h = SLAB_HITS.load(Relaxed);
    let slab_m = SLAB_MISSES.load(Relaxed);
    let ssd_h = SSD_CACHE_HITS.load(Relaxed);
    let ssd_m = SSD_CACHE_MISSES.load(Relaxed);
    if reads + slab_h + ssd_h == 0 {
        return;
    }
    let avg_wait_ms = if reads > 0 {
        (HDD_LOCK_WAIT_US.load(Relaxed) as f64) / (reads as f64) / 1000.0
    } else {
        0.0
    };
    let slab_pct = if slab_h + slab_m > 0 {
        (slab_h as f64) * 100.0 / ((slab_h + slab_m) as f64)
    } else {
        0.0
    };
    let ssd_pct = if ssd_h + ssd_m > 0 {
        (ssd_h as f64) * 100.0 / ((ssd_h + ssd_m) as f64)
    } else {
        0.0
    };
    tracing::info!(
        hdd_reads = reads,
        avg_lock_wait_ms = format_args!("{avg_wait_ms:.2}"),
        elevator_reorders = ELEVATOR_REORDERS.load(Relaxed),
        slab_hits = slab_h,
        slab_misses = slab_m,
        slab_hit_pct = format_args!("{slab_pct:.1}%"),
        slab_singleflight = SLAB_SINGLEFLIGHT_WAITS.load(Relaxed),
        slab_saved_mb = SLAB_BYTES_SERVED.load(Relaxed) / (1 << 20),
        ssd_hits = ssd_h,
        ssd_misses = ssd_m,
        ssd_hit_pct = format_args!("{ssd_pct:.1}%"),
        ssd_saved_mb = SSD_CACHE_BYTES_SAVED.load(Relaxed) / (1 << 20),
        "kapemero-hdd: 10s streaming telemetry"
    );
}