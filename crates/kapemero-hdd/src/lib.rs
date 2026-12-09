//! Kapemero-legacy Pilar 2: HDD + 16 GB DDR3 + SSD hybrid streaming acceleration.

pub mod elevator;
pub mod hdd_lock;
pub mod probe;
pub mod slab_cache;
pub mod ssd_cache;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn seek_penalty_parser_and_drive_letter_extraction() {
        let mut hdd_desc = [0u8; 12];
        hdd_desc[8] = 1;
        assert_eq!(probe::parse_seek_penalty(&hdd_desc, 12), Some(true));
        hdd_desc[8] = 0;
        assert_eq!(probe::parse_seek_penalty(&hdd_desc, 12), Some(false));
        assert_eq!(probe::parse_seek_penalty(&hdd_desc, 4), None);

        assert_eq!(probe::extract_drive_letter(r"\\?\E:\Grand Theft Auto VI\game\levels.rpf"), Some('E'));
        assert_eq!(probe::extract_drive_letter(r"c:\GTA6_SSD_Cache"), Some('C'));
        assert_eq!(probe::extract_drive_letter(r"\\?\UNC\server\share"), None);
    }

    #[test]
    fn elevator_clook_sweeps_forward_wraps_respects_barrier_and_prevents_starvation() {
        use elevator::{Candidate, MAX_FRONT_SKIPS, pick_next_index};
        let queue = [
            Candidate { seq: 10, file_id: 1, offset: 900, is_hdd: true },
            Candidate { seq: 11, file_id: 1, offset: 200, is_hdd: true },
            Candidate { seq: 12, file_id: 1, offset: 500, is_hdd: true },
            Candidate { seq: 13, file_id: 1, offset: 600, is_hdd: true },
            Candidate { seq: 14, file_id: 1, offset: 450, is_hdd: true },
        ];
        // Head at 400 -> nearest forward is offset 450 (idx 4)
        assert_eq!(pick_next_index(&queue, u64::MAX, Some((1, 400)), 0), 4);
        // Barrier at seq 14 -> cannot pick idx 4 (seq 14); nearest forward is 500 (idx 2)
        assert_eq!(pick_next_index(&queue, 14, Some((1, 400)), 0), 2);
        // Head at 950 -> nothing ahead, wrap around to smallest offset 200 (idx 1)
        assert_eq!(pick_next_index(&queue, u64::MAX, Some((1, 950)), 0), 1);
        // Anti-starvation: after MAX_FRONT_SKIPS, must dispatch idx 0!
        assert_eq!(pick_next_index(&queue, u64::MAX, Some((1, 400)), MAX_FRONT_SKIPS), 0);
    }

    #[test]
    fn slab_cache_handles_cross_boundary_and_eof_accurately() {
        let total_len = slab_cache::SLAB_SIZE + 10_000;
        let disk: Vec<u8> = (0..total_len).map(|i| ((i * 31 + 7) & 0xFF) as u8).collect();
        let cache = slab_cache::HddSlabCache::new(16);
        let loads = AtomicUsize::new(0);

        let mut loader = |off: u64, dst: &mut [u8]| -> std::io::Result<usize> {
            loads.fetch_add(1, Ordering::SeqCst);
            let start = off as usize;
            if start >= disk.len() {
                return Ok(0);
            }
            let n = dst.len().min(disk.len() - start);
            dst[..n].copy_from_slice(&disk[start..start + n]);
            Ok(n)
        };

        // Read straddling 512 KiB boundary
        let cross_off = (slab_cache::SLAB_SIZE - 4096) as u64;
        let mut out = vec![0u8; 8192];
        let n = cache.read_through(42, cross_off, &mut out, &mut loader).unwrap();
        assert_eq!(n, 8192);
        assert_eq!(&out[..], &disk[cross_off as usize..cross_off as usize + 8192]);
        assert_eq!(loads.load(Ordering::SeqCst), 2);

        // Second read in same region hits RAM with 0 additional disk loads!
        let mut out2 = vec![0u8; 4096];
        let n2 = cache.read_through(42, cross_off + 1024, &mut out2, &mut loader).unwrap();
        assert_eq!(n2, 4096);
        assert_eq!(&out2[..], &disk[cross_off as usize + 1024..cross_off as usize + 5120]);
        assert_eq!(loads.load(Ordering::SeqCst), 2);

        // Read past EOF returns short count
        let eof_off = (total_len - 100) as u64;
        let mut out3 = vec![0u8; 512];
        let n3 = cache.read_through(42, eof_off, &mut out3, &mut loader).unwrap();
        assert_eq!(n3, 100);
        assert_eq!(&out3[..100], &disk[total_len - 100..]);
    }

    #[test]
    fn slab_cache_singleflight_deduplicates_8_concurrent_threads() {
        let cache = Arc::new(slab_cache::HddSlabCache::new(16));
        let disk_reads = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(std::sync::Barrier::new(8));

        let mut handles = Vec::new();
        for tid in 0..8usize {
            let c = Arc::clone(&cache);
            let r = Arc::clone(&disk_reads);
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                let mut out = vec![0u8; 4096];
                let off = (tid * 4096) as u64; // All 8 offsets inside slab 0!
                let n = c
                    .read_through(99, off, &mut out, |_slab_off, buf| {
                        r.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        for (i, byte) in buf.iter_mut().enumerate() {
                            *byte = (i & 0xFF) as u8;
                        }
                        Ok(buf.len())
                    })
                    .unwrap();
                assert_eq!(n, 4096);
                assert_eq!(out[0], 0);
                assert_eq!(out[255], 255);
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(disk_reads.load(Ordering::SeqCst), 1, "8 concurrent threads in same slab must trigger exactly 1 HDD read");
    }

    #[cfg(windows)]
    #[test]
    fn ssd_stream_cache_persists_across_reopen_and_rejects_corruption() {
        let tmp = tempfile::tempdir().unwrap();
        let key = ssd_cache::StreamKey {
            file_id: 0x1234_5678,
            offset: 0x20000,
            source_size: 4096,
            dest_size: 16384,
            transform: 2,
            intermediate_size: 0,
        };
        let payload: Vec<u8> = (0..16384).map(|i| ((i * 17 + 3) & 0xFF) as u8).collect();

        {
            let cache = ssd_cache::SsdStreamCache::open(tmp.path(), 64 << 20, false).unwrap();
            cache.put(key, &payload);
            drop(cache); // Flushes background writer and saves index cleanly!
        }

        // Wait briefly for detached background writer to finish flushing on channel close.
        let mut hit = None;
        for _ in 0..20 {
            let cache2 = ssd_cache::SsdStreamCache::open(tmp.path(), 64 << 20, false).unwrap();
            if let Some(v) = cache2.get_vec(&key) {
                hit = Some(v);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(hit.as_deref(), Some(payload.as_slice()));

        // Corrupt 1 byte inside payload and verify BLAKE3 rejects it cleanly.
        let dat = tmp.path().join("kapemero-stream-v1.dat");
        let mut raw = std::fs::read(&dat).unwrap();
        raw[70] ^= 0xFF;
        std::fs::write(&dat, raw).unwrap();
        let cache3 = ssd_cache::SsdStreamCache::open(tmp.path(), 64 << 20, false).unwrap();
        assert!(cache3.get_vec(&key).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn real_host_volume_probe_reports_without_admin() {
        let c_hdd = probe::drive_letter_is_hdd('C');
        let e_hdd = probe::drive_letter_is_hdd('E');
        let ram = probe::available_physical_ram_bytes();
        println!("Host probe: C: is_hdd={c_hdd:?}, E: is_hdd={e_hdd:?}, avail_ram_mb={:?}", ram.map(|b| b >> 20));
        assert!(ram.unwrap_or(0) > 0);
    }
}