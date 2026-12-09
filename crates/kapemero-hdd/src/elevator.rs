//! C-LOOK Elevator disk scheduler for DirectStorage pending read queues.
//!
//! Safety invariant: `lane.reads` is strictly ascending by `seq`. Removing any
//! element at index `k` preserves ascending order on the remaining elements, so
//! `lane.reads.front().0` remains the exact minimum pending `seq` for `Status`
//! fence flushing. Additionally, we never reorder across `status_barrier` and
//! cap consecutive front skips at `MAX_FRONT_SKIPS` to prevent starvation.

use std::sync::OnceLock;

/// Maximum pending entries scanned per dispatch (`O(1)` bounded work).
pub const MAX_SCAN_WINDOW: usize = 32;
/// Maximum times `reads[0]` may be skipped before mandatory FIFO dispatch.
pub const MAX_FRONT_SKIPS: u32 = 8;

#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub seq: u64,
    pub file_id: usize,
    pub offset: u64,
    pub is_hdd: bool,
}

/// Whether the C-LOOK elevator scheduler is active (`VICTORY_HDD_ELEVATOR`, default ON).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("VICTORY_HDD_ELEVATOR")
            .as_deref()
            .map(str::trim)
            .is_ok_and(|v| !matches!(v, "0" | "off" | "false" | "no"))
            || std::env::var_os("VICTORY_HDD_ELEVATOR").is_none()
    })
}

/// Selects the next index in `candidates` (ordered by ascending `seq`) using
/// C-LOOK sweep order for rotational HDD requests.
pub fn pick_next_index(
    candidates: &[Candidate],
    status_barrier: u64,
    head: Option<(usize, u64)>,
    front_skips: u32,
) -> usize {
    if candidates.len() <= 1 || front_skips >= MAX_FRONT_SKIPS {
        return 0;
    }
    // Never delay an SSD or memory-backed front request behind HDD work.
    if !candidates[0].is_hdd || candidates[0].seq >= status_barrier {
        return 0;
    }

    let limit = candidates.len().min(MAX_SCAN_WINDOW);
    let (target_file, head_off) = head.unwrap_or((candidates[0].file_id, 0));

    // Pass 1 (C-LOOK forward sweep): same file, offset >= head_off, minimal distance.
    let mut best_fwd: Option<(u64, usize)> = None;
    // Pass 2 (C-LOOK wrap-around): same file, smallest offset < head_off.
    let mut best_wrap: Option<(u64, usize)> = None;
    // Pass 3 (file switch fallback): same file as front, smallest offset.
    let mut best_front_file: Option<(u64, usize)> = None;

    for (idx, c) in candidates.iter().take(limit).enumerate() {
        if c.seq >= status_barrier {
            break; // Strictly ascending seq: everything after also crosses barrier.
        }
        if !c.is_hdd {
            continue;
        }
        if c.file_id == target_file {
            if c.offset >= head_off {
                let dist = c.offset - head_off;
                if best_fwd.is_none_or(|(d, _)| dist < d) {
                    best_fwd = Some((dist, idx));
                }
            } else if best_wrap.is_none_or(|(off, _)| c.offset < off) {
                best_wrap = Some((c.offset, idx));
            }
        }
        if c.file_id == candidates[0].file_id
            && best_front_file.is_none_or(|(off, _)| c.offset < off)
        {
            best_front_file = Some((c.offset, idx));
        }
    }

    if let Some((_, idx)) = best_fwd {
        idx
    } else if let Some((_, idx)) = best_wrap {
        idx
    } else if let Some((_, idx)) = best_front_file {
        idx
    } else {
        0
    }
}