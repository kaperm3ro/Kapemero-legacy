//! Persistent on-disk SSD ring cache for decoded DirectStorage ZLIB / BCPack
//! chunks (`kapemero-stream-v1.dat` + `kapemero-stream-v1.idx`).
//!
//! Features:
//! - 64-byte aligned records with 64-bit BLAKE3 payload integrity verification.
//! - Non-blocking low-priority background writer capped at 48 MiB in flight.
//! - Automatic HDD target rejection + 6 GiB minimum free-space safety guard on C:.

use crate::hdd_lock::{SSD_CACHE_BYTES_SAVED, SSD_CACHE_HITS, SSD_CACHE_MISSES};
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::fs::FileExt;

const DAT_NAME: &str = "kapemero-stream-v1.dat";
const IDX_NAME: &str = "kapemero-stream-v1.idx";
const IDX_TMP_NAME: &str = "kapemero-stream-v1.idx.tmp";

const REC_MAGIC: u32 = 0x4B50_5331; // "KPS1"
const IDX_MAGIC: u32 = 0x4B50_4931; // "KPI1"
const FORMAT_VER: u32 = 1;
const REC_HEADER_LEN: usize = 64;
const IDX_HEADER_LEN: usize = 24;
const IDX_ENTRY_LEN: usize = 64;
const ALIGN: u64 = 64;

/// Default SSD ring cap: 12 GiB (`VICTORY_BCPACK_CACHE_MB=12288`).
const DEFAULT_CAP_MB: u64 = 12288;
const MIN_CAP_BYTES: u64 = 64 << 20;
const MAX_CAP_BYTES: u64 = 64 << 30;
/// Always preserve at least 6 GiB free on the SSD volume.
const MIN_DRIVE_FREE_BYTES: u64 = 6 << 30;
const MAX_ENTRY_BYTES: usize = 16 << 20;
const MAX_PENDING_WRITE_BYTES: usize = 48 << 20;
const WRITE_QUEUE_DEPTH: usize = 256;
const IDX_SAVE_EVERY: u64 = 128;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StreamKey {
    pub file_id: u64,
    pub offset: u64,
    pub source_size: u32,
    pub dest_size: u32,
    pub transform: u32,
    pub intermediate_size: u32,
}

#[derive(Clone, Copy, Debug)]
struct IndexEntry {
    pos: u64,
    payload_len: u32,
    generation: u64,
    checksum: u64,
}

struct SharedIndex {
    cap_bytes: u64,
    write_pos: u64,
    generation: u64,
    by_key: HashMap<StreamKey, IndexEntry>,
    by_pos: BTreeMap<u64, (u64, StreamKey)>,
}

struct WriteJob {
    key: StreamKey,
    payload: Vec<u8>,
}

pub struct SsdStreamCache {
    reader: File,
    index: Arc<RwLock<SharedIndex>>,
    tx: SyncSender<WriteJob>,
    pending_bytes: Arc<AtomicUsize>,
    evictions: Arc<AtomicU64>,
}

fn align_up(v: u64) -> u64 {
    (v + (ALIGN - 1)) & !(ALIGN - 1)
}

fn payload_checksum(data: &[u8]) -> u64 {
    let h = blake3::hash(data);
    u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap())
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
        let n = file.seek_read(buf, offset)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short read"));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(windows)]
fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
        let n = file.seek_write(buf, offset)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "short write"));
        }
        offset += n as u64;
        buf = &buf[n..];
    }
    Ok(())
}

fn encode_rec_header(key: &StreamKey, payload_len: u32, checksum: u64, generation: u64) -> [u8; REC_HEADER_LEN] {
    let mut b = [0u8; REC_HEADER_LEN];
    b[0..4].copy_from_slice(&REC_MAGIC.to_le_bytes());
    b[4..8].copy_from_slice(&FORMAT_VER.to_le_bytes());
    b[8..16].copy_from_slice(&key.file_id.to_le_bytes());
    b[16..24].copy_from_slice(&key.offset.to_le_bytes());
    b[24..28].copy_from_slice(&key.source_size.to_le_bytes());
    b[28..32].copy_from_slice(&key.dest_size.to_le_bytes());
    b[32..36].copy_from_slice(&key.transform.to_le_bytes());
    b[36..40].copy_from_slice(&key.intermediate_size.to_le_bytes());
    b[40..44].copy_from_slice(&payload_len.to_le_bytes());
    b[44..52].copy_from_slice(&checksum.to_le_bytes());
    b[52..60].copy_from_slice(&generation.to_le_bytes());
    b
}

fn verify_rec_header(b: &[u8; REC_HEADER_LEN], key: &StreamKey, entry: &IndexEntry) -> bool {
    let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let u64_at = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    u32_at(0) == REC_MAGIC
        && u32_at(4) == FORMAT_VER
        && u64_at(8) == key.file_id
        && u64_at(16) == key.offset
        && u32_at(24) == key.source_size
        && u32_at(28) == key.dest_size
        && u32_at(32) == key.transform
        && u32_at(36) == key.intermediate_size
        && u32_at(40) == entry.payload_len
        && u64_at(44) == entry.checksum
        && u64_at(52) == entry.generation
}

fn load_index(path: &Path, cap_bytes: u64) -> SharedIndex {
    let empty = || SharedIndex {
        cap_bytes,
        write_pos: 0,
        generation: 1,
        by_key: HashMap::new(),
        by_pos: BTreeMap::new(),
    };
    let Ok(bytes) = std::fs::read(path) else {
        return empty();
    };
    if bytes.len() < IDX_HEADER_LEN {
        return empty();
    }
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let u64_at = |o: usize| u64::from_le_bytes(bytes[o..o + 8].try_into().unwrap());
    if u32_at(0) != IDX_MAGIC || u32_at(4) != FORMAT_VER {
        return empty();
    }
    let write_pos = u64_at(8).min(cap_bytes);
    let generation = u64_at(16).max(1);
    let count = (bytes.len() - IDX_HEADER_LEN) / IDX_ENTRY_LEN;

    let mut idx = SharedIndex {
        cap_bytes,
        write_pos,
        generation,
        by_key: HashMap::with_capacity(count),
        by_pos: BTreeMap::new(),
    };
    for i in 0..count {
        let o = IDX_HEADER_LEN + i * IDX_ENTRY_LEN;
        let key = StreamKey {
            file_id: u64_at(o),
            offset: u64_at(o + 8),
            source_size: u32_at(o + 16),
            dest_size: u32_at(o + 20),
            transform: u32_at(o + 24),
            intermediate_size: u32_at(o + 28),
        };
        let pos = u64_at(o + 32);
        let payload_len = u32_at(o + 40);
        let generation = u64_at(o + 48);
        let checksum = u64_at(o + 56);
        let total_len = align_up(REC_HEADER_LEN as u64 + u64::from(payload_len));
        if pos + total_len <= cap_bytes {
            idx.by_key.insert(
                key,
                IndexEntry {
                    pos,
                    payload_len,
                    generation,
                    checksum,
                },
            );
            idx.by_pos.insert(pos, (pos + total_len, key));
        }
    }
    idx
}

fn save_index(index: &RwLock<SharedIndex>, dir: &Path) {
    let buf = {
        let guard = index.read().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(IDX_HEADER_LEN + guard.by_key.len() * IDX_ENTRY_LEN);
        out.extend_from_slice(&IDX_MAGIC.to_le_bytes());
        out.extend_from_slice(&FORMAT_VER.to_le_bytes());
        out.extend_from_slice(&guard.write_pos.to_le_bytes());
        out.extend_from_slice(&guard.generation.to_le_bytes());
        for (k, e) in &guard.by_key {
            out.extend_from_slice(&k.file_id.to_le_bytes());
            out.extend_from_slice(&k.offset.to_le_bytes());
            out.extend_from_slice(&k.source_size.to_le_bytes());
            out.extend_from_slice(&k.dest_size.to_le_bytes());
            out.extend_from_slice(&k.transform.to_le_bytes());
            out.extend_from_slice(&k.intermediate_size.to_le_bytes());
            out.extend_from_slice(&e.pos.to_le_bytes());
            out.extend_from_slice(&e.payload_len.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&e.generation.to_le_bytes());
            out.extend_from_slice(&e.checksum.to_le_bytes());
        }
        out
    };
    let tmp = dir.join(IDX_TMP_NAME);
    let dst = dir.join(IDX_NAME);
    if std::fs::write(&tmp, &buf).is_ok() {
        let _ = crate::probe::replace_file_atomic(&tmp, &dst);
    }
}

fn writer_loop(
    index: Arc<RwLock<SharedIndex>>,
    writer: File,
    dir: PathBuf,
    rx: mpsc::Receiver<WriteJob>,
    pending_bytes: Arc<AtomicUsize>,
    evictions: Arc<AtomicU64>,
    check_free_space: bool,
) {
    crate::probe::lower_current_thread_priority();
    let mut dirty_writes = 0u64;
    let mut writes_since_space_check = 0u64;
    let mut disk_ok = true;

    loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(job) => {
                let sz = job.payload.len();
                if check_free_space && writes_since_space_check % 32 == 0 {
                    disk_ok = crate::probe::drive_free_bytes(&dir)
                        .is_none_or(|free| free >= MIN_DRIVE_FREE_BYTES);
                }
                writes_since_space_check += 1;

                if disk_ok {
                    if write_one(&index, &writer, job, &evictions).is_ok() {
                        dirty_writes += 1;
                        if dirty_writes >= IDX_SAVE_EVERY {
                            save_index(&index, &dir);
                            dirty_writes = 0;
                        }
                    }
                }
                pending_bytes.fetch_sub(sz, Relaxed);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if dirty_writes > 0 {
                    save_index(&index, &dir);
                    dirty_writes = 0;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if dirty_writes > 0 {
                    save_index(&index, &dir);
                }
                break;
            }
        }
    }
}

#[cfg(windows)]
fn write_one(
    index: &RwLock<SharedIndex>,
    writer: &File,
    job: WriteJob,
    evictions: &AtomicU64,
) -> io::Result<()> {
    let payload_len = job.payload.len() as u32;
    let total_len = align_up(REC_HEADER_LEN as u64 + u64::from(payload_len));
    let checksum = payload_checksum(&job.payload);

    let (pos, gen_num) = {
        let mut guard = index.write().unwrap_or_else(|e| e.into_inner());
        if guard.by_key.contains_key(&job.key) {
            return Ok(());
        }
        if total_len > guard.cap_bytes {
            return Ok(());
        }
        if guard.write_pos + total_len > guard.cap_bytes {
            guard.write_pos = 0;
            guard.generation += 1;
        }
        let pos = guard.write_pos;
        let end = pos + total_len;
        let gen_num = guard.generation;

        // Evict any prior entries whose byte range overlaps [pos, end).
        let mut victim_starts = Vec::new();
        for (&s, &(e, _)) in guard.by_pos.range(..end) {
            if e > pos {
                victim_starts.push(s);
            }
        }
        for s in victim_starts {
            if let Some((_, old_key)) = guard.by_pos.remove(&s) {
                guard.by_key.remove(&old_key);
                evictions.fetch_add(1, Relaxed);
            }
        }
        guard.write_pos = end;
        (pos, gen_num)
    };

    let hdr = encode_rec_header(&job.key, payload_len, checksum, gen_num);
    write_all_at(writer, &hdr, pos)?;
    write_all_at(writer, &job.payload, pos + REC_HEADER_LEN as u64)?;

    let mut guard = index.write().unwrap_or_else(|e| e.into_inner());
    guard.by_key.insert(
        job.key,
        IndexEntry {
            pos,
            payload_len,
            generation: gen_num,
            checksum,
        },
    );
    guard.by_pos.insert(pos, (pos + total_len, job.key));
    Ok(())
}

impl SsdStreamCache {
    #[cfg(windows)]
    pub fn open(dir: &Path, cap_bytes: u64, check_free_space: bool) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let cap = cap_bytes.clamp(MIN_CAP_BYTES, MAX_CAP_BYTES);
        let dat_path = dir.join(DAT_NAME);
        let idx_path = dir.join(IDX_NAME);

        let writer = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&dat_path)?;
        let reader = OpenOptions::new().read(true).open(&dat_path)?;

        let loaded = load_index(&idx_path, cap);
        let existing = loaded.by_key.len();
        let index = Arc::new(RwLock::new(loaded));
        let pending_bytes = Arc::new(AtomicUsize::new(0));
        let evictions = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::sync_channel::<WriteJob>(WRITE_QUEUE_DEPTH);

        let w_index = Arc::clone(&index);
        let w_dir = dir.to_path_buf();
        let w_pending = Arc::clone(&pending_bytes);
        let w_evict = Arc::clone(&evictions);
        std::thread::Builder::new()
            .name("kapemero-ssd-cache".to_owned())
            .spawn(move || {
                writer_loop(w_index, writer, w_dir, rx, w_pending, w_evict, check_free_space);
            })?;

        tracing::info!(
            dir = %dir.display(),
            cap_mb = cap >> 20,
            warm_entries = existing,
            "kapemero-hdd: persistent SSD stream cache ready"
        );
        Ok(Self {
            reader,
            index,
            tx,
            pending_bytes,
            evictions,
        })
    }

    /// Global process-wide SSD stream cache configured by `VICTORY_BCPACK_CACHE`,
    /// `VICTORY_BCPACK_CACHE_MB` (default 12288), and `VICTORY_BCPACK_CACHE_DIR`.
    #[cfg(windows)]
    pub fn global() -> Option<&'static Self> {
        static CACHE: OnceLock<Option<SsdStreamCache>> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                let mode = std::env::var("VICTORY_BCPACK_CACHE").ok();
                let force_hdd = mode
                    .as_deref()
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("force"));
                if let Some(ref v) = mode {
                    if matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no") {
                        return None;
                    }
                }
                let cap_mb = std::env::var("VICTORY_BCPACK_CACHE_MB")
                    .ok()
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(DEFAULT_CAP_MB);
                if cap_mb == 0 {
                    return None;
                }
                let dir = if let Some(explicit) = std::env::var_os("VICTORY_BCPACK_CACHE_DIR") {
                    if explicit.is_empty() {
                        return None;
                    }
                    PathBuf::from(explicit)
                } else if let Some(base) = std::env::var_os("VICTORY_CACHE_DIR") {
                    if base.is_empty() {
                        return None;
                    }
                    PathBuf::from(base).join("kapemero-stream-cache")
                } else if mode.is_some() {
                    let local = std::env::var_os("LOCALAPPDATA")?;
                    PathBuf::from(local).join("victory").join("cache").join("kapemero-stream-cache")
                } else {
                    return None;
                };

                if !force_hdd && crate::probe::dir_is_hdd(&dir) == Some(true) {
                    tracing::info!(
                        dir = %dir.display(),
                        "kapemero-hdd: SSD stream cache skipped because cache dir is on an HDD"
                    );
                    return None;
                }
                match Self::open(&dir, cap_mb.saturating_mul(1 << 20), true) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        tracing::warn!(dir = %dir.display(), %e, "kapemero-hdd: SSD stream cache open failed");
                        None
                    }
                }
            })
            .as_ref()
    }

    #[cfg(windows)]
    pub fn get_vec(&self, key: &StreamKey) -> Option<Vec<u8>> {
        let entry = {
            let guard = self.index.read().unwrap_or_else(|e| e.into_inner());
            *guard.by_key.get(key)?
        };
        let mut hdr = [0u8; REC_HEADER_LEN];
        if read_exact_at(&self.reader, &mut hdr, entry.pos).is_err() {
            SSD_CACHE_MISSES.fetch_add(1, Relaxed);
            return None;
        }
        if !verify_rec_header(&hdr, key, &entry) {
            SSD_CACHE_MISSES.fetch_add(1, Relaxed);
            return None;
        }
        let mut payload = vec![0u8; entry.payload_len as usize];
        if read_exact_at(&self.reader, &mut payload, entry.pos + REC_HEADER_LEN as u64).is_err() {
            SSD_CACHE_MISSES.fetch_add(1, Relaxed);
            return None;
        }
        if payload_checksum(&payload) != entry.checksum {
            SSD_CACHE_MISSES.fetch_add(1, Relaxed);
            return None;
        }
        SSD_CACHE_HITS.fetch_add(1, Relaxed);
        SSD_CACHE_BYTES_SAVED.fetch_add(payload.len() as u64, Relaxed);
        Some(payload)
    }

    /// Non-blocking enqueue for background persistence on SSD.
    pub fn put(&self, key: StreamKey, data: &[u8]) {
        if data.is_empty() || data.len() > MAX_ENTRY_BYTES {
            return;
        }
        SSD_CACHE_MISSES.fetch_add(1, Relaxed);
        let prev = self.pending_bytes.fetch_add(data.len(), Relaxed);
        if prev + data.len() > MAX_PENDING_WRITE_BYTES {
            self.pending_bytes.fetch_sub(data.len(), Relaxed);
            return;
        }
        let job = WriteJob {
            key,
            payload: data.to_vec(),
        };
        if let Err(TrySendError::Full(j) | TrySendError::Disconnected(j)) = self.tx.try_send(job) {
            self.pending_bytes.fetch_sub(j.payload.len(), Relaxed);
        }
    }

    pub fn eviction_count(&self) -> u64 {
        self.evictions.load(Relaxed)
    }
}