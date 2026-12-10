//! Byte-checked load-time patch for the Series S physical streaming pool
//! budget (`VICTORY_STREAM_BUDGET_MB`, opt-in; unset leaves the stock 3,977 MiB
//! untouched).
//!
//! Disassembly of `game_scarlett_master.exe` 1.0.2.1 at `RVA +0x2479690`:
//! - `+0x2479694`: `call IsSeriesS; test al, al` (Series S runs with `ZF == 0`).
//! - `+0x24796BC`: `mov r11, 0x185C00000` (6,236 MiB Series X pool).
//! - `+0x24796D3`: `mov r9d, 0xF8900000`  (3,977 MiB Series S pool).
//! - `+0x24796E2`: `cmovne r11, r9`       (selects Series S pool into `r11`).
//! - `+0x24796EA`: `xor r9d, r9d`         (`r9` is clobbered immediately).
//! - `+0x2479731`: `mov [+0x9C3E060], r11` (stores main streaming pool global;
//!   all small UI/map sub-pools live separately in `+0x98D26E0..+0x98D2720`).
//!
//! Safe range: 2,048..=3,968 MiB (aligned down to 16 MiB). Below 2,048 MiB
//! cutscenes can stall waiting for cast assets; 3,072 MiB saves ~905 MiB of
//! physical RAM on 16 GiB hosts without freezing cutscenes.

use crate::resolution::Site;

/// Stock Series S streaming pool size (`0xF890_0000` bytes = 3,977 MiB).
pub(crate) const DEFAULT_SERIES_S_MB: u32 = 3977;
/// Lowest safe budget to avoid cutscene cast stalls.
pub(crate) const MIN_BUDGET_MB: u32 = 2048;
/// Byte offset of the `imm32` inside `STREAM_POOL_SERIES_S` (`41 B9 <imm32>`).
const SERIES_S_IMM_OFFSET: usize = 0x19;

/// Exact 49-byte signature at `RVA +0x24796BC..+0x24796ED`.
pub(crate) const STREAM_POOL_SERIES_S: Site = Site {
    at: 0x24796bc,
    what: "Series S streaming pool budget",
    bytes: &[
        0x49, 0xbb, 0x00, 0x00, 0xc0, 0x85, 0x01, 0x00, 0x00, 0x00, // mov r11, 0x185c00000 (6236 MiB)
        0x48, 0x0f, 0x45, 0xc8, // cmovne rcx, rax
        0xb8, 0x00, 0x00, 0x00, 0x06, // mov eax, 0x06000000 (96 MiB)
        0x4d, 0x0f, 0x45, 0xd1, // cmovne r10, r9
        0x41, 0xb9, 0x00, 0x00, 0x90, 0xf8, // mov r9d, 0xf8900000 (3977 MiB)
        0x48, 0x0f, 0x45, 0xd0, // cmovne rdx, rax
        0xb8, 0x00, 0x00, 0x40, 0x06, // mov eax, 0x06400000 (100 MiB)
        0x4d, 0x0f, 0x45, 0xd9, // cmovne r11, r9
        0x4c, 0x0f, 0x45, 0xc0, // cmovne r8, rax
        0x45, 0x31, 0xc9, // xor r9d, r9d
    ],
};

/// Parses `VICTORY_STREAM_BUDGET_MB=<MiB>` (`2048..3977`, aligned to 16 MiB).
/// Returns `None` when unset, disabled (`0`/`off`/`default`), or out of range.
pub(crate) fn asked_budget_mb() -> Option<u32> {
    let raw = std::env::var("VICTORY_STREAM_BUDGET_MB").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "default"
        )
    {
        return None;
    }
    let parsed = parse_budget_mb(trimmed);
    if parsed.is_none() && trimmed != DEFAULT_SERIES_S_MB.to_string() {
        eprintln!(
            "VIctory: VICTORY_STREAM_BUDGET_MB={trimmed}: expected 2048..3977 MiB (or 0/off)"
        );
    }
    parsed
}

pub(crate) fn parse_budget_mb(spec: &str) -> Option<u32> {
    let mb = spec.trim().parse::<u32>().ok()?;
    if !(MIN_BUDGET_MB..DEFAULT_SERIES_S_MB).contains(&mb) {
        return None;
    }
    let aligned = mb & !15;
    (aligned >= MIN_BUDGET_MB).then_some(aligned)
}

/// Builds the 49-byte replacement with only the Series S `imm32` updated.
pub(crate) fn series_s_code(mb: u32) -> Vec<u8> {
    let bytes_val: u32 = mb.checked_shl(20).expect("stream budget fits in u32");
    let mut code = STREAM_POOL_SERIES_S.bytes.to_vec();
    code[SERIES_S_IMM_OFFSET..SERIES_S_IMM_OFFSET + 4].copy_from_slice(&bytes_val.to_le_bytes());
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_signature_has_expected_series_s_immediate() {
        assert_eq!(STREAM_POOL_SERIES_S.bytes.len(), 49);
        assert_eq!(&STREAM_POOL_SERIES_S.bytes[0x17..0x19], &[0x41, 0xb9]);
        let orig = u32::from_le_bytes(
            STREAM_POOL_SERIES_S.bytes[SERIES_S_IMM_OFFSET..SERIES_S_IMM_OFFSET + 4]
                .try_into()
                .unwrap(),
        );
        assert_eq!(orig, DEFAULT_SERIES_S_MB << 20);
    }

    #[test]
    fn patch_replaces_only_series_s_immediate() {
        let patched = series_s_code(3072);
        assert_eq!(patched.len(), STREAM_POOL_SERIES_S.bytes.len());
        assert_eq!(
            &patched[..SERIES_S_IMM_OFFSET],
            &STREAM_POOL_SERIES_S.bytes[..SERIES_S_IMM_OFFSET]
        );
        assert_eq!(
            &patched[SERIES_S_IMM_OFFSET + 4..],
            &STREAM_POOL_SERIES_S.bytes[SERIES_S_IMM_OFFSET + 4..]
        );
        let new_val = u32::from_le_bytes(
            patched[SERIES_S_IMM_OFFSET..SERIES_S_IMM_OFFSET + 4]
                .try_into()
                .unwrap(),
        );
        assert_eq!(new_val, 3072 << 20);
    }

    #[test]
    fn parse_budget_mb_bounds_and_alignment() {
        assert_eq!(parse_budget_mb("0"), None);
        assert_eq!(parse_budget_mb("2047"), None);
        assert_eq!(parse_budget_mb("3977"), None);
        assert_eq!(parse_budget_mb("4096"), None);
        assert_eq!(parse_budget_mb("2048"), Some(2048));
        assert_eq!(parse_budget_mb("3072"), Some(3072));
        assert_eq!(parse_budget_mb("3000"), Some(2992));
    }
}