//! Sharded bounded, scan-resistant in-memory LRU cache for file-backed DirectStorage
//! `zlib` inflation requests (adapted from OceanDrive `e97430d1`, GPL-3.0).
//!
//! Operates *above* `kapemero-hdd` (`HddSlabCache` and `SsdStreamCache`) without
//! altering either: hot repeated `zlib` chunks hit RAM in nanoseconds without
//! filesystem syscalls, HDD platter seeks, or `libdeflate` CPU work on 4C/8T.
//!
//! **Scan-resistance (informed by v0.2.0 A1/A3 telemetry):**
//! GTA VI streams >120k unique sequential chunks (256 KiB–2 MiB) that are already
//! served at 99.8% hit rate by `kapemero-hdd`'s 23 GB SSD Stream Cache. Without
//! admission filtering, inserting every miss caused 121,793 evictions and 7.7% hit
//! rate. Each shard now enforces:
//!   1. `MAX_ENTRY_BYTES = 128 KiB` cap (large streaming chunks bypass RAM cache).
//!   2. A 256-slot ghost fingerprint ring (2 KiB/shard, 32 KiB total): a chunk is
//!      only copied (`Arc::from`) and admitted on its **2nd sighting**, eliminating
//!      one-shot scan pollution and heap copy churn.
//!
//! Configured via `VICTORY_DSTORAGE_INFLATE_CACHE_MB` (default `32` MiB on
//! 16 GB DDR3 legacy targets, `0` disables, capped at `128` MiB).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const SHARDS: usize = 16;
const DEFAULT_MB: u64 = 32;
const MAX_MB: u64 = 128;
const MIB: usize = 1 << 20;
const MAX_ENTRY_BYTES: usize = 128 * 1024;
const GHOST_SLOTS: usize = 256;

/// Unique identity of a file-backed pure-zlib DirectStorage read request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct InflateKey {
    pub file_id: u64,
    pub offset: u64,
    pub source_size: u32,
    pub dest_size: u32,
}

impl InflateKey {
    fn fingerprint(&self) -> u64 {
        let mut h = self
            .file_id
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ self.offset.wrapping_mul(0xbf58_476d_1ce4_e5b9)
            ^ ((u64::from(self.source_size) << 32) | u64::from(self.dest_size));
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        // Reserve 0 for empty ghost slots.
        if h == 0 { 1 } else { h }
    }

    fn shard_index(&self) -> usize {
        (self.fingerprint() as usize) & (SHARDS - 1)
    }
}

struct Entry {
    key: InflateKey,
    data: Arc<[u8]>,
    tick: u64,
}

struct Shard {
    entries: Vec<Entry>,
    bytes: usize,
    tick: u64,
    ghost: [u64; GHOST_SLOTS],
    ghost_cursor: usize,
}

impl Shard {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
            bytes: 0,
            tick: 0,
            ghost: [0; GHOST_SLOTS],
            ghost_cursor: 0,
        }
    }

    fn get(&mut self, key: &InflateKey) -> Option<Arc<[u8]>> {
        for e in &mut self.entries {
            if e.key == *key {
                self.tick = self.tick.wrapping_add(1);
                e.tick = self.tick;
                return Some(Arc::clone(&e.data));
            }
        }
        None
    }

    /// Returns `true` if `fp` was already seen in the ghost ring (2nd sighting -> admit),
    /// otherwise records `fp` in the ring and returns `false` (skip 1st-seen one-shot scan).
    fn note_seen_before(&mut self, fp: u64) -> bool {
        if self.ghost.contains(&fp) {
            return true;
        }
        self.ghost[self.ghost_cursor] = fp;
        self.ghost_cursor = (self.ghost_cursor + 1) & (GHOST_SLOTS - 1);
        false
    }

    /// Inserts `data` into this shard, evicting least-recently-used entries
    /// until `self.bytes <= limit`. Returns `(evicted_count, byte_delta_added, byte_delta_removed)`.
    fn put(&mut self, key: InflateKey, data: Arc<[u8]>, limit: usize) -> (u64, usize, usize) {
        let len = data.len();
        if len == 0 || len > limit {
            return (0, 0, 0);
        }
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;
        for e in &mut self.entries {
            if e.key == key {
                let old_len = e.data.len();
                e.data = data;
                e.tick = now;
                self.bytes = self.bytes.saturating_sub(old_len).saturating_add(len);
                let (ev, rem) = self.evict_to(limit);
                return (ev, len, old_len.saturating_add(rem));
            }
        }
        let target = limit.saturating_sub(len);
        let (ev, rem) = self.evict_to(target);
        self.entries.push(Entry { key, data, tick: now });
        self.bytes = self.bytes.saturating_add(len);
        (ev, len, rem)
    }

    fn evict_to(&mut self, target_bytes: usize) -> (u64, usize) {
        let mut evicted = 0u64;
        let mut removed_bytes = 0usize;
        while self.bytes > target_bytes && !self.entries.is_empty() {
            let mut lru_idx = 0usize;
            let mut lru_tick = self.entries[0].tick;
            for (i, e) in self.entries.iter().enumerate().skip(1) {
                if e.tick < lru_tick {
                    lru_tick = e.tick;
                    lru_idx = i;
                }
            }
            let gone = self.entries.swap_remove(lru_idx);
            let glen = gone.data.len();
            self.bytes = self.bytes.saturating_sub(glen);
            removed_bytes = removed_bytes.saturating_add(glen);
            evicted += 1;
        }
        (evicted, removed_bytes)
    }
}

/// Sharded bounded scan-resistant LRU cache instance.
pub(crate) struct InflateCache {
    shards: [Mutex<Shard>; SHARDS],
    shard_limit: usize,
    entry_limit: usize,
    hits: AtomicU64,
    misses: AtomicU64,
    inserts: AtomicU64,
    evictions: AtomicU64,
    skipped_scan: AtomicU64,
    skipped_oversize: AtomicU64,
    live_bytes: AtomicU64,
}

impl InflateCache {
    pub(crate) fn new(total_bytes: usize) -> Self {
        let shard_limit = (total_bytes / SHARDS).max(1);
        let entry_limit = shard_limit.min(MAX_ENTRY_BYTES);
        Self {
            shards: std::array::from_fn(|_| Mutex::new(Shard::new())),
            shard_limit,
            entry_limit,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            inserts: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
            skipped_scan: AtomicU64::new(0),
            skipped_oversize: AtomicU64::new(0),
            live_bytes: AtomicU64::new(0),
        }
    }

    pub(crate) fn get(&self, key: &InflateKey) -> Option<Arc<[u8]>> {
        if key.dest_size as usize > self.entry_limit {
            return None;
        }
        let shard = &self.shards[key.shard_index()];
        let hit = shard.lock().unwrap_or_else(|e| e.into_inner()).get(key);
        if hit.is_some() {
            let h = self.hits.fetch_add(1, Ordering::Relaxed) + 1;
            if matches!(h, 64 | 512) || h.is_multiple_of(2048) {
                let m = self.misses.load(Ordering::Relaxed);
                let live_mb = self.live_bytes.load(Ordering::Relaxed) as f64 / MIB as f64;
                tracing::info!(
                    hits = h,
                    misses = m,
                    hit_pct = format_args!("{:.1}%", h as f64 * 100.0 / (h + m).max(1) as f64),
                    live_mib = format_args!("{live_mb:.1}"),
                    evictions = self.evictions.load(Ordering::Relaxed),
                    skipped_scan = self.skipped_scan.load(Ordering::Relaxed),
                    skipped_oversize = self.skipped_oversize.load(Ordering::Relaxed),
                    "dstorage: sharded zlib LRU cache stats"
                );
            }
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
        }
        hit
    }

    pub(crate) fn put(&self, key: InflateKey, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if bytes.len() > self.entry_limit {
            self.skipped_oversize.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let fp = key.fingerprint();
        let shard = &self.shards[key.shard_index()];
        let mut guard = shard.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.note_seen_before(fp) {
            drop(guard);
            self.skipped_scan.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let data: Arc<[u8]> = Arc::from(bytes);
        let (ev, added, removed) = guard.put(key, data, self.shard_limit);
        drop(guard);
        if added > 0 {
            self.inserts.fetch_add(1, Ordering::Relaxed);
            self.live_bytes.fetch_add(added as u64, Ordering::Relaxed);
        }
        if removed > 0 {
            let _ = self.live_bytes.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                Some(cur.saturating_sub(removed as u64))
            });
        }
        if ev > 0 {
            self.evictions.fetch_add(ev, Ordering::Relaxed);
        }
    }

    #[allow(dead_code)]
    pub(crate) fn stats(&self) -> [u64; 7] {
        [
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
            self.inserts.load(Ordering::Relaxed),
            self.evictions.load(Ordering::Relaxed),
            self.live_bytes.load(Ordering::Relaxed),
            self.skipped_scan.load(Ordering::Relaxed),
            self.skipped_oversize.load(Ordering::Relaxed),
        ]
    }
}

fn budget_bytes() -> usize {
    let mb = std::env::var("VICTORY_DSTORAGE_INFLATE_CACHE_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_MB)
        .min(MAX_MB);
    (mb as usize).saturating_mul(MIB)
}

/// Global sharded LRU cache (`None` when `VICTORY_DSTORAGE_INFLATE_CACHE_MB=0`).
pub(crate) fn global() -> Option<&'static InflateCache> {
    static CACHE: OnceLock<Option<InflateCache>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let bytes = budget_bytes();
            if bytes == 0 {
                tracing::info!("dstorage: in-memory zlib LRU cache disabled (VICTORY_DSTORAGE_INFLATE_CACHE_MB=0)");
                return None;
            }
            tracing::info!(
                mb = bytes / MIB,
                shards = SHARDS,
                max_entry_kib = MAX_ENTRY_BYTES / 1024,
                "dstorage: scan-resistant sharded zlib LRU cache active (VICTORY_DSTORAGE_INFLATE_CACHE_MB)"
            );
            Some(InflateCache::new(bytes))
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: u64, off: u64, dest: u32) -> InflateKey {
        InflateKey {
            file_id: id,
            offset: off,
            source_size: 128,
            dest_size: dest,
        }
    }

    #[test]
    fn two_hit_admission_resists_one_shot_scan_pollution() {
        // 16 shards * 1024 bytes = 16 KiB total -> 1024 B per shard.
        let cache = InflateCache::new(16 * 1024);
        let hot = key(1, 0, 512);
        // 1st put records ghost fingerprint only (does not allocate/admit).
        cache.put(hot, &[0xAA; 512]);
        assert!(cache.get(&hot).is_none());
        // 2nd put admits into LRU.
        cache.put(hot, &[0xAA; 512]);
        assert_eq!(cache.get(&hot).as_deref(), Some(&[0xAA; 512][..]));

        // Stream 100 unique one-shot chunks: none should evict `hot`!
        for i in 1..=100u64 {
            cache.put(key(99, i * 4096, 512), &[0x11; 512]);
        }
        assert_eq!(
            cache.get(&hot).as_deref(),
            Some(&[0xAA; 512][..]),
            "one-shot sequential scan must not evict hot repeated chunk"
        );
        let [hits, _, inserts, evictions, live, skipped_scan, _] = cache.stats();
        assert_eq!(hits, 2);
        assert_eq!(inserts, 1);
        assert_eq!(evictions, 0);
        assert_eq!(live, 512);
        assert_eq!(skipped_scan, 101);
    }

    #[test]
    fn oversize_streaming_chunks_bypass_cache() {
        let cache = InflateCache::new(32 * MIB);
        let big = key(7, 0, (MAX_ENTRY_BYTES + 4096) as u32);
        let buf = vec![0xCDu8; MAX_ENTRY_BYTES + 4096];
        cache.put(big, &buf);
        cache.put(big, &buf);
        assert!(cache.get(&big).is_none());
        let [_, _, inserts, _, live, _, skipped_oversize] = cache.stats();
        assert_eq!(inserts, 0);
        assert_eq!(live, 0);
        assert_eq!(skipped_oversize, 2);
    }

    #[test]
    fn shard_eviction_respects_strict_byte_cap() {
        let cache = InflateCache::new(16 * 1024);
        // Force multiple admitted keys into the exact same shard as `k0`.
        let k0 = key(1, 0, 600);
        let shard = k0.shard_index();
        let mut same = vec![k0];
        for off in 1..400u64 {
            let k = key(1, off * 1024, 600);
            if k.shard_index() == shard {
                same.push(k);
                if same.len() == 4 {
                    break;
                }
            }
        }
        assert_eq!(same.len(), 4);
        for &k in &same {
            cache.put(k, &[0x22; 600]);
            cache.put(k, &[0x22; 600]);
        }
        let [_, _, inserts, evictions, live, _, _] = cache.stats();
        assert_eq!(inserts, 4);
        assert!(evictions >= 3);
        assert!(live <= 1024);
    }
}
