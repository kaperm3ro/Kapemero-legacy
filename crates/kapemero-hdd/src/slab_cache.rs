//! 512 KiB aligned read-ahead slab cache with singleflight deduplication and
//! automatic low-RAM trimming for 16 GB DDR3 systems.

use crate::hdd_lock::{SLAB_BYTES_SERVED, SLAB_HITS, SLAB_MISSES, SLAB_SINGLEFLIGHT_WAITS};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

pub const SLAB_SIZE: usize = 512 * 1024;
pub const SLAB_MASK: u64 = (SLAB_SIZE as u64) - 1;
/// Only small/medium random bursts (<= 128 KiB) go through the slab cache;
/// large sequential reads stream directly without polluting RAM.
pub const MAX_ELIGIBLE_READ: usize = 128 * 1024;
/// Default cap calibrated for 16 GB DDR3: 128 MiB (256 slabs of 512 KiB).
const DEFAULT_CAP_MB: usize = 128;
/// Auto-trim floor when free physical RAM drops below 2.5 GiB.
const LOW_RAM_THRESHOLD_BYTES: u64 = 2560 << 20;
const LOW_RAM_TRIM_SLABS: usize = 64; // 32 MiB

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct SlabKey {
    file_id: u64,
    slab_idx: u64,
}

struct SlabData {
    bytes: Vec<u8>,
    valid_len: usize,
}

struct CacheEntry {
    data: Arc<SlabData>,
    last_used: u64,
}

type Waiter = Arc<(Mutex<Option<Option<Arc<SlabData>>>>, Condvar)>;

struct SlabState {
    entries: HashMap<SlabKey, CacheEntry>,
    in_flight: HashMap<SlabKey, Waiter>,
    tick: u64,
    max_slabs: usize,
    miss_counter: u64,
}

pub struct HddSlabCache {
    state: Mutex<SlabState>,
}

/// Ensures waiting singleflight threads are always woken even if a loader fails or panics.
struct FlightGuard<'a> {
    cache: &'a HddSlabCache,
    key: SlabKey,
    waiter: Waiter,
    completed: bool,
}

impl Drop for FlightGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            let mut st = self.cache.state.lock().unwrap_or_else(|e| e.into_inner());
            st.in_flight.remove(&self.key);
            drop(st);
            let mut slot = self.waiter.0.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(None);
            self.waiter.1.notify_all();
        }
    }
}

impl HddSlabCache {
    pub fn new(max_slabs: usize) -> Self {
        Self {
            state: Mutex::new(SlabState {
                entries: HashMap::with_capacity(max_slabs.min(512)),
                in_flight: HashMap::new(),
                tick: 0,
                max_slabs,
                miss_counter: 0,
            }),
        }
    }

    pub fn global() -> Option<&'static Self> {
        static CACHE: OnceLock<Option<HddSlabCache>> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                let mb = std::env::var("VICTORY_HDD_SLAB_MB")
                    .ok()
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(DEFAULT_CAP_MB);
                if mb == 0 {
                    return None;
                }
                let slabs = (mb.clamp(16, 512) * (1 << 20)) / SLAB_SIZE;
                tracing::info!(
                    cap_mb = slabs / 2,
                    slabs,
                    slab_kb = SLAB_SIZE / 1024,
                    "kapemero-hdd: 512 KiB singleflight slab cache active (VICTORY_HDD_SLAB_MB)"
                );
                Some(HddSlabCache::new(slabs))
            })
            .as_ref()
    }

    fn get_or_load_slab<F>(&self, key: SlabKey, loader: &mut F) -> io::Result<Arc<SlabData>>
    where
        F: FnMut(u64, &mut [u8]) -> io::Result<usize>,
    {
        loop {
            let waiter_opt = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let next_tick = st.tick + 1;
                if let Some(entry) = st.entries.get_mut(&key) {
                    entry.last_used = next_tick;
                    let data = Arc::clone(&entry.data);
                    st.tick = next_tick;
                    SLAB_HITS.fetch_add(1, Relaxed);
                    return Ok(data);
                }
                if let Some(waiter) = st.in_flight.get(&key) {
                    SLAB_SINGLEFLIGHT_WAITS.fetch_add(1, Relaxed);
                    Some(Arc::clone(waiter))
                } else {
                    let waiter: Waiter = Arc::new((Mutex::new(None), Condvar::new()));
                    st.in_flight.insert(key, Arc::clone(&waiter));
                    None
                }
            };

            if let Some(waiter) = waiter_opt {
                let mut guard = waiter.0.lock().unwrap_or_else(|e| e.into_inner());
                while guard.is_none() {
                    guard = waiter.1.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
                if let Some(Some(data)) = guard.as_ref() {
                    SLAB_HITS.fetch_add(1, Relaxed);
                    return Ok(Arc::clone(data));
                }
                // Leader failed: retry loop (another thread may retry or fall back).
                continue;
            }

            // We are the singleflight leader for this 512 KiB slab.
            SLAB_MISSES.fetch_add(1, Relaxed);
            let waiter = {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                Arc::clone(st.in_flight.get(&key).unwrap())
            };
            let mut flight = FlightGuard {
                cache: self,
                key,
                waiter: Arc::clone(&waiter),
                completed: false,
            };

            let slab_off = key.slab_idx * (SLAB_SIZE as u64);
            let mut buf = vec![0u8; SLAB_SIZE];
            let valid_len = loader(slab_off, &mut buf)?;
            let data = Arc::new(SlabData {
                bytes: buf,
                valid_len,
            });

            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.in_flight.remove(&key);
                st.tick += 1;
                let now = st.tick;
                st.miss_counter += 1;

                let mut effective_cap = st.max_slabs;
                if st.miss_counter % 64 == 0 {
                    if let Some(avail) = crate::probe::available_physical_ram_bytes() {
                        if avail < LOW_RAM_THRESHOLD_BYTES {
                            effective_cap = effective_cap.min(LOW_RAM_TRIM_SLABS);
                        }
                    }
                }
                while st.entries.len() >= effective_cap && !st.entries.is_empty() {
                    if let Some((&oldest_k, _)) = st.entries.iter().min_by_key(|(_, e)| e.last_used)
                    {
                        st.entries.remove(&oldest_k);
                    } else {
                        break;
                    }
                }
                st.entries.insert(
                    key,
                    CacheEntry {
                        data: Arc::clone(&data),
                        last_used: now,
                    },
                );
            }

            flight.completed = true;
            {
                let mut slot = waiter.0.lock().unwrap_or_else(|e| e.into_inner());
                *slot = Some(Some(Arc::clone(&data)));
                waiter.1.notify_all();
            }
            return Ok(data);
        }
    }

    /// Reads `out` starting at `offset` through aligned 512 KiB slabs, transparently
    /// handling reads that straddle a 512 KiB boundary or hit EOF.
    pub fn read_through<F>(
        &self,
        file_id: u64,
        offset: u64,
        out: &mut [u8],
        mut loader: F,
    ) -> io::Result<usize>
    where
        F: FnMut(u64, &mut [u8]) -> io::Result<usize>,
    {
        if out.is_empty() {
            return Ok(0);
        }
        let mut total = 0usize;
        while total < out.len() {
            let cur_off = offset + total as u64;
            let slab_idx = cur_off / (SLAB_SIZE as u64);
            let in_slab = (cur_off & SLAB_MASK) as usize;
            let want = (out.len() - total).min(SLAB_SIZE - in_slab);

            let slab = self.get_or_load_slab(SlabKey { file_id, slab_idx }, &mut loader)?;
            if in_slab >= slab.valid_len {
                break; // EOF reached inside this slab
            }
            let avail = (slab.valid_len - in_slab).min(want);
            out[total..total + avail].copy_from_slice(&slab.bytes[in_slab..in_slab + avail]);
            total += avail;
            if avail < want {
                break; // Hit EOF
            }
        }
        SLAB_BYTES_SERVED.fetch_add(total as u64, Relaxed);
        Ok(total)
    }
}

/// Returns whether a read of `len` bytes should go through the 512 KiB slab cache.
#[inline]
pub fn is_eligible(len: usize) -> bool {
    len > 0 && len <= MAX_ELIGIBLE_READ && HddSlabCache::global().is_some()
}