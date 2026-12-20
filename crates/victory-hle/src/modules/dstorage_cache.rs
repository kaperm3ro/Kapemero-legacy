//! Sharded bounded in-memory LRU cache for file-backed DirectStorage `zlib`
//! inflation requests (adapted from OceanDrive `e97430d1`, GPL-3.0).
//!
//! Operates *above* `kapemero-hdd` (`HddSlabCache` and `SsdStreamCache`) without
//! altering either: hot repeated `zlib` chunks hit RAM in nanoseconds without
//! filesystem syscalls, HDD platter seeks, or `libdeflate` CPU work on 4C/8T.
//!
//! Configured via `VICTORY_DSTORAGE_INFLATE_CACHE_MB` (default `32` MiB on
//! 16 GB DDR3 legacy targets, `0` disables, capped at `128` MiB).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const SHARDS: usize = 16;
const DEFAULT_MB: u64 = 32;
const MAX_MB: u64 = 128;
const MIB: usize = 1 << 20;

/// Unique identity of a file-backed pure-zlib DirectStorage read request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct InflateKey {
    pub file_id: u64,
    pub offset: u64,
    pub source_size: u32,
    pub dest_size: u32,
}

impl InflateKey {
    fn shard_index(&self) -> usize {
        let mut h = self
            .file_id
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ self.offset.wrapping_mul(0xbf58_476d_1ce4_e5b9)
            ^ ((u64::from(self.source_size) << 32) | u64::from(self.dest_size));
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        (h as usize) & (SHARDS - 1)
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
}

impl Shard {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
            bytes: 0,
            tick: 0,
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

/// Sharded bounded LRU cache instance.
pub(crate) struct InflateCache {
    shards: [Mutex<Shard>; SHARDS],
    shard_limit: usize,
    hits: AtomicU64,
    misses: AtomicU64,
    inserts: AtomicU64,
    evictions: AtomicU64,
    live_bytes: AtomicU64,
}

impl InflateCache {
    pub(crate) fn new(total_bytes: usize) -> Self {
        let shard_limit = (total_bytes / SHARDS).max(1);
        Self {
            shards: std::array::from_fn(|_| Mutex::new(Shard::new())),
            shard_limit,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            inserts: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
            live_bytes: AtomicU64::new(0),
        }
    }

    pub(crate) fn get(&self, key: &InflateKey) -> Option<Arc<[u8]>> {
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
                    "dstorage: sharded zlib LRU cache stats"
                );
            }
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
        }
        hit
    }

    pub(crate) fn put(&self, key: InflateKey, bytes: &[u8]) {
        if bytes.is_empty() || bytes.len() > self.shard_limit {
            return;
        }
        let data: Arc<[u8]> = Arc::from(bytes);
        let shard = &self.shards[key.shard_index()];
        let (ev, added, removed) = shard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .put(key, data, self.shard_limit);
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
    pub(crate) fn stats(&self) -> [u64; 5] {
        [
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
            self.inserts.load(Ordering::Relaxed),
            self.evictions.load(Ordering::Relaxed),
            self.live_bytes.load(Ordering::Relaxed),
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
                "dstorage: sharded in-memory zlib LRU cache active (VICTORY_DSTORAGE_INFLATE_CACHE_MB)"
            );
            Some(InflateCache::new(bytes))
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: u64, off: u64) -> InflateKey {
        InflateKey {
            file_id: id,
            offset: off,
            source_size: 128,
            dest_size: 256,
        }
    }

    #[test]
    fn hit_miss_and_strict_byte_cap() {
        // 16 shards * 1024 bytes = 16 KiB total -> 1024 B per shard.
        let cache = InflateCache::new(16 * 1024);
        let k1 = key(1, 0);
        assert!(cache.get(&k1).is_none());
        cache.put(k1, &[0xAB; 512]);
        let got = cache.get(&k1).expect("cache hit");
        assert_eq!(got.len(), 512);
        assert!(got.iter().all(|&b| b == 0xAB));

        // Oversized entry (> shard limit 1024 B) is cleanly ignored.
        let k_big = key(1, 999);
        cache.put(k_big, &[0xCD; 2048]);
        assert!(cache.get(&k_big).is_none());

        // Flood with 200 distinct entries of 600 B: total live bytes must never exceed budget.
        for i in 0..200u64 {
            cache.put(key(2, i * 4096), &[i as u8; 600]);
        }
        let st = cache.stats();
        assert!(st[4] <= 16 * 1024, "live_bytes {} exceeded 16 KiB cap", st[4]);
        assert!(st[3] > 0, "expected LRU evictions under flood");
    }

    #[test]
    fn lru_evicts_oldest_not_recently_read() {
        // Force two keys into the exact same shard by scanning offsets.
        let cache = InflateCache::new(16 * 1024); // 1024 B per shard
        let k1 = key(42, 0);
        let target_shard = k1.shard_index();
        let k2 = (1..1000u64).map(|o| key(42, o)).find(|k| k.shard_index() == target_shard).unwrap();
        let k3 = (1001..2000u64).map(|o| key(42, o)).find(|k| k.shard_index() == target_shard).unwrap();

        cache.put(k1, &[1u8; 400]);
        cache.put(k2, &[2u8; 400]);
        // Touch k1 so k2 becomes the least-recently-used entry.
        assert!(cache.get(&k1).is_some());
        // Inserting k3 (400 B) must evict k2 (keeping k1 + k3 = 800 <= 1024).
        cache.put(k3, &[3u8; 400]);
        assert!(cache.get(&k1).is_some(), "recently read k1 should survive");
        assert!(cache.get(&k2).is_none(), "stale k2 should be evicted");
        assert!(cache.get(&k3).is_some(), "newly inserted k3 should be present");
    }
}
