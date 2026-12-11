//! Layer 1 + Layer 3 static binary rewriter:
//! - Layer 1: round-trip verified same-length in-place AVX2 -> AVX1 rewrites (0 ns).
//! - Layer 3: static +-2 GiB near code-cave stubs for BMI1/BMI2 (reg & mem),
//!   AVX2 256-bit -> AVX1 128-bit, 5B+ LZCNT/TZCNT, and branch-safe fused
//!   4-byte `lzcnt r32, r32` + `xor r8/r32, 0x1F` (~2 ns).
//! - Silent traps: 2-byte `UD2` traps for remaining 4-byte / memory LZCNT/TZCNT.

use crate::codecave::{self, LowerKind};
use crate::{SandyBridgeIssue, classify_instruction, is_console_only, parse_sections};
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind};
use std::collections::{BTreeMap, HashSet};
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy)]
pub struct TrapSite {
    pub va: u64,
    pub len: u8,
    pub orig: [u8; 15],
}

#[derive(Debug, Default, Clone)]
pub struct RewriteStats {
    pub in_place_rewritten: u64,
    pub cave_lowered: u64,
    pub cave_bytes: usize,
    pub silent_trapped: u64,
    pub remaining_veh: u64,
    pub by_rule: BTreeMap<&'static str, u64>,
}

static TRAP_TABLE: OnceLock<RwLock<Vec<TrapSite>>> = OnceLock::new();

fn trap_table() -> &'static RwLock<Vec<TrapSite>> {
    TRAP_TABLE.get_or_init(|| RwLock::new(Vec::new()))
}

pub fn register_traps(mut sites: Vec<TrapSite>) {
    if sites.is_empty() {
        return;
    }
    let mut guard = trap_table().write().unwrap_or_else(|e| e.into_inner());
    guard.append(&mut sites);
    guard.sort_unstable_by_key(|s| s.va);
    guard.dedup_by_key(|s| s.va);
}

pub fn lookup_trap(va: u64) -> Option<TrapSite> {
    let guard = trap_table().read().unwrap_or_else(|e| e.into_inner());
    let idx = guard.binary_search_by_key(&va, |s| s.va).ok()?;
    Some(guard[idx])
}

pub fn trap_count() -> usize {
    trap_table().read().unwrap_or_else(|e| e.into_inner()).len()
}

/// Attempts a 100% semantically identical, same-length in-place AVX2 -> AVX1
/// rewrite of `raw`. Round-trip verified via `iced-x86::Decoder`.
pub fn try_inplace_avx2_to_avx1(
    instr: &Instruction,
    raw: &[u8],
) -> Option<(&'static str, [u8; 15], usize)> {
    let len = instr.len();
    if len < 4 || len > 15 || raw.len() < len {
        return None;
    }
    let mut buf = [0u8; 15];
    buf[..len].copy_from_slice(&raw[..len]);

    let (rule, expected_mnem, check_imm_zero) = match instr.mnemonic() {
        Mnemonic::Vextracti128 if buf[0] == 0xC4 && buf[3] == 0x39 => {
            buf[3] = 0x19;
            ("vextracti128->vextractf128", Mnemonic::Vextractf128, false)
        }
        Mnemonic::Vinserti128 if buf[0] == 0xC4 && buf[3] == 0x38 => {
            buf[3] = 0x18;
            ("vinserti128->vinsertf128", Mnemonic::Vinsertf128, false)
        }
        Mnemonic::Vbroadcasti128 if buf[0] == 0xC4 && buf[3] == 0x5A => {
            buf[3] = 0x1A;
            ("vbroadcasti128->vbroadcastf128", Mnemonic::Vbroadcastf128, false)
        }
        Mnemonic::Vpblendd if buf[0] == 0xC4 && buf[3] == 0x02 => {
            buf[3] = 0x0C;
            ("vpblendd->vblendps", Mnemonic::Vblendps, false)
        }
        Mnemonic::Vpmaskmovd
            if buf[0] == 0xC4
                && (buf[1] & 0x1F) == 0x02
                && (buf[2] & 0x83) == 0x01
                && matches!(buf[3], 0x8C | 0x8E) =>
        {
            buf[3] = if buf[3] == 0x8C { 0x2C } else { 0x2E };
            ("vpmaskmovd->vmaskmovps", Mnemonic::Vmaskmovps, false)
        }
        Mnemonic::Vpmaskmovq
            if buf[0] == 0xC4
                && (buf[1] & 0x1F) == 0x02
                && (buf[2] & 0x83) == 0x81
                && matches!(buf[3], 0x8C | 0x8E) =>
        {
            buf[2] &= 0x7F;
            buf[3] = if buf[3] == 0x8C { 0x2D } else { 0x2F };
            ("vpmaskmovq->vmaskmovpd", Mnemonic::Vmaskmovpd, false)
        }
        Mnemonic::Vpbroadcastd
            if instr.op1_kind() == OpKind::Memory && buf[0] == 0xC4 && buf[3] == 0x58 =>
        {
            buf[3] = 0x18;
            ("vpbroadcastd[m]->vbroadcastss[m]", Mnemonic::Vbroadcastss, false)
        }
        Mnemonic::Vpbroadcastq
            if instr.op0_register().size() == 32
                && instr.op1_kind() == OpKind::Memory
                && buf[0] == 0xC4
                && buf[3] == 0x59 =>
        {
            buf[3] = 0x19;
            ("vpbroadcastq256[m]->vbroadcastsd[m]", Mnemonic::Vbroadcastsd, false)
        }
        Mnemonic::Vpbroadcastq
            if instr.op0_register().size() == 16 && buf[0] == 0xC4 && buf[3] == 0x59 =>
        {
            buf[1] = (buf[1] & 0xE0) | 0x01;
            buf[2] = (buf[2] & 0xFC) | 0x03;
            buf[3] = 0x12;
            ("vpbroadcastq128->vmovddup", Mnemonic::Vmovddup, false)
        }
        Mnemonic::Vpxor | Mnemonic::Vpor | Mnemonic::Vpand | Mnemonic::Vpandn
            if instr.op0_register().size() == 32 =>
        {
            let (new_op, exp_m, name) = match instr.mnemonic() {
                Mnemonic::Vpxor => (0x57u8, Mnemonic::Vxorps, "vpxor256->vxorps256"),
                Mnemonic::Vpor => (0x56u8, Mnemonic::Vorps, "vpor256->vorps256"),
                Mnemonic::Vpand => (0x54u8, Mnemonic::Vandps, "vpand256->vandps256"),
                Mnemonic::Vpandn => (0x55u8, Mnemonic::Vandnps, "vpandn256->vandnps256"),
                _ => return None,
            };
            if buf[0] == 0xC5 {
                buf[1] &= 0xFC;
                buf[2] = new_op;
            } else if buf[0] == 0xC4 {
                buf[2] &= 0xFC;
                buf[3] = new_op;
            } else {
                return None;
            }
            (name, exp_m, false)
        }
        Mnemonic::Vbroadcastss | Mnemonic::Vpbroadcastd
            if len == 5
                && instr.op0_register().size() == 16
                && instr.op1_kind() == OpKind::Register
                && buf[0] == 0xC4
                && (buf[1] & 0x60) == 0x60
                && matches!(buf[3], 0x18 | 0x58) =>
        {
            let r_bit = buf[1] & 0x80;
            let modrm = buf[4];
            buf[0] = 0xC5;
            buf[1] = r_bit | 0x79;
            buf[2] = 0x70;
            buf[3] = modrm;
            buf[4] = 0x00;
            let name = if instr.mnemonic() == Mnemonic::Vbroadcastss {
                "vbroadcastss128[r]->vpshufd"
            } else {
                "vpbroadcastd128[r]->vpshufd"
            };
            (name, Mnemonic::Vpshufd, true)
        }
        _ => return None,
    };

    let mut dec = Decoder::with_ip(64, &buf[..len], instr.ip(), DecoderOptions::NONE);
    let check = dec.decode();
    if check.is_invalid()
        || check.len() != len
        || check.mnemonic() != expected_mnem
        || classify_instruction(&check).is_some()
    {
        return None;
    }

    if check_imm_zero {
        if check.op_count() != 3
            || check.op0_register() != instr.op0_register()
            || check.op1_register() != instr.op1_register()
            || check.immediate8() != 0
        {
            return None;
        }
    } else {
        if check.op_count() != instr.op_count() {
            return None;
        }
        for i in 0..instr.op_count() {
            if check.op_kind(i) != instr.op_kind(i) {
                return None;
            }
            match instr.op_kind(i) {
                OpKind::Register => {
                    if check.op_register(i) != instr.op_register(i) {
                        return None;
                    }
                }
                OpKind::Memory => {
                    if check.memory_base() != instr.memory_base()
                        || check.memory_index() != instr.memory_index()
                        || check.memory_index_scale() != instr.memory_index_scale()
                        || check.memory_displacement64() != instr.memory_displacement64()
                    {
                        return None;
                    }
                }
                OpKind::Immediate8 => {
                    if check.immediate8() != instr.immediate8() {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }

    Some((rule, buf, len))
}

#[inline]
fn record_branch_target(instr: &Instruction, targets: &mut HashSet<u64>) {
    if matches!(
        instr.flow_control(),
        FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch | FlowControl::Call
    ) {
        let t = instr.near_branch_target();
        if t != 0 {
            targets.insert(t);
        }
    }
}

/// Dry-run simulation on an on-disk PE file: reports exact savings from Layer 1 + Layer 3.
pub fn simulate_pe_rewrite(pe: &[u8]) -> anyhow::Result<RewriteStats> {
    let sections = parse_sections(pe)?;
    let mut stats = RewriteStats::default();
    let mut scratch = Vec::with_capacity(64);

    for sec in sections.iter().filter(|s| s.is_executable()) {
        let start = sec.raw_ptr as usize;
        let end = start.saturating_add(sec.raw_size as usize).min(pe.len());
        if start >= end {
            continue;
        }
        let code = &pe[start..end];
        let mut branch_targets = HashSet::new();
        let mut pending_fused: Vec<(u64, LowerKind)> = Vec::new();
        let mut dec =
            Decoder::with_ip(64, code, u64::from(sec.virtual_address), DecoderOptions::NONE);
        while dec.can_decode() {
            let instr = dec.decode();
            if instr.is_invalid() {
                continue;
            }
            record_branch_target(&instr, &mut branch_targets);
            let Some(issue) = classify_instruction(&instr) else {
                continue;
            };
            if is_console_only(instr.mnemonic()) {
                continue;
            }
            let len = instr.len();
            let rel = (instr.ip() - u64::from(sec.virtual_address)) as usize;
            let raw = &code[rel..rel + len];

            if let Some((rule, _, _)) = try_inplace_avx2_to_avx1(&instr, raw) {
                stats.in_place_rewritten += 1;
                *stats.by_rule.entry(rule).or_insert(0) += 1;
            } else if let Some(kind) = codecave::classify_lower(&instr) {
                scratch.clear();
                codecave::emit_stub_body(kind, &mut scratch);
                stats.cave_lowered += 1;
                stats.cave_bytes += scratch.len() + 5;
                *stats.by_rule.entry(kind.rule_name()).or_insert(0) += 1;
            } else if matches!(instr.mnemonic(), Mnemonic::Lzcnt | Mnemonic::Tzcnt) && len == 4 && rel + 4 < code.len() {
                let mut peek = Decoder::with_ip(
                    64,
                    &code[rel + 4..code.len().min(rel + 19)],
                    instr.next_ip(),
                    DecoderOptions::NONE,
                );
                let next_i = peek.decode();
                let nlen = next_i.len();
                if !next_i.is_invalid()
                    && let Some(kind) = codecave::classify_lzcnt_xor1f(&instr, &next_i)
                {
                    let _ = dec.decode(); // consume fused xor
                    pending_fused.push((instr.next_ip(), kind));
                    continue;
                }
                if !next_i.is_invalid()
                    && 4 + nlen >= 5
                    && 4 + nlen <= 15
                    && rel + 4 + nlen <= code.len()
                    && next_i.flow_control() == iced_x86::FlowControl::Next
                    && !next_i.is_ip_rel_memory_operand()
                    && classify_instruction(&next_i).is_none()
                    && let Some(kind) = codecave::classify_lzcnt_tzcnt_4b(&instr)
                {
                    let _ = dec.decode();
                    pending_fused.push((instr.next_ip(), kind));
                    continue;
                }
                if !next_i.is_invalid()
                    && 4 + nlen >= 5
                    && 4 + nlen <= 15
                    && rel + 4 + nlen <= code.len()
                    && next_i.flow_control() == FlowControl::UnconditionalBranch
                    && next_i.mnemonic() == Mnemonic::Jmp
                    && matches!(next_i.op0_kind(), OpKind::NearBranch64 | OpKind::NearBranch32 | OpKind::NearBranch16)
                    && let Some(kind) = codecave::classify_lzcnt_tzcnt_4b(&instr)
                {
                    let _ = dec.decode();
                    record_branch_target(&next_i, &mut branch_targets);
                    pending_fused.push((instr.next_ip(), kind));
                    continue;
                }
                stats.silent_trapped += 1;
            } else if len == 4 && rel + 4 < code.len() && let Some(kind) = codecave::classify_lower_4b(&instr) {
                let mut peek = Decoder::with_ip(
                    64,
                    &code[rel + 4..code.len().min(rel + 19)],
                    instr.next_ip(),
                    DecoderOptions::NONE,
                );
                let next_i = peek.decode();
                let nlen = next_i.len();
                if !next_i.is_invalid()
                    && 4 + nlen >= 5
                    && 4 + nlen <= 15
                    && rel + 4 + nlen <= code.len()
                    && next_i.flow_control() == iced_x86::FlowControl::Next
                    && !next_i.is_ip_rel_memory_operand()
                {
                    let next_raw = &code[rel + 4..rel + 4 + nlen];
                    let next_issue = classify_instruction(&next_i);
                    let ok = next_issue.is_none()
                        || try_inplace_avx2_to_avx1(&next_i, next_raw).is_some()
                        || (!matches!(next_issue, Some(SandyBridgeIssue::SilentWrongResult(_)))
                            && (codecave::classify_lower(&next_i).is_some()
                                || codecave::classify_lower_4b(&next_i).is_some()));
                    if ok {
                        let _ = dec.decode();
                        pending_fused.push((instr.next_ip(), kind));
                        continue;
                    }
                }
                stats.remaining_veh += 1;
            } else if matches!(issue, SandyBridgeIssue::SilentWrongResult(_)) {
                stats.silent_trapped += 1;
            } else {
                stats.remaining_veh += 1;
            }
        }
        for (mid_va, kind) in pending_fused {
            if !branch_targets.contains(&mid_va) {
                scratch.clear();
                codecave::emit_stub_body(kind, &mut scratch);
                stats.cave_lowered += 1;
                stats.cave_bytes += scratch.len() + 5;
                *stats.by_rule.entry(kind.rule_name()).or_insert(0) += 1;
            } else {
                stats.silent_trapped += 1;
            }
        }
    }
    Ok(stats)
}

/// Live in-memory static pass for a mapped PE image (called after `LoadLibraryExW`,
/// before any title thread executes).
///
/// # Safety
/// `base` must point to a validly mapped PE image whose executable sections are
/// not currently executing on any thread.
#[cfg(windows)]
pub unsafe fn patch_mapped_image(base: usize) -> anyhow::Result<RewriteStats> {
    use core::ffi::c_void;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let first_page = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
    let hdr_len = if first_page.get(0..2) == Some(b"MZ") {
        let e_lfanew = u32::from_le_bytes(first_page[0x3C..0x40].try_into().unwrap()) as usize;
        let opt = e_lfanew.saturating_add(24);
        if opt + 64 <= first_page.len() {
            let soh = u32::from_le_bytes(first_page[opt + 60..opt + 64].try_into().unwrap()) as usize;
            soh.clamp(0x400, 0x10000)
        } else {
            0x1000
        }
    } else {
        0x1000
    };
    let header_slice = unsafe { std::slice::from_raw_parts(base as *const u8, hdr_len) };
    let sections = parse_sections(header_slice)?;

    struct CaveSite {
        sec_idx: usize,
        rel: usize,
        va: u64,
        next_va: u64,
        len: usize,
        kind: LowerKind,
        silent_orig: Option<(u8, [u8; 15])>,
        extra_bytes: [u8; 15],
        extra_len: usize,
        extra_kind: Option<LowerKind>,
    }

    struct PendingFused {
        rel: usize,
        va: u64,
        mid_va: u64,
        next_va: u64,
        total_len: usize,
        kind: LowerKind,
        orig_lzcnt: [u8; 15],
        is_silent: bool,
        extra_bytes: [u8; 15],
        extra_len: usize,
        extra_kind: Option<LowerKind>,
    }

    struct SecPlan {
        sec_va: usize,
        sec_size: usize,
        in_place: Vec<(usize, [u8; 15], usize)>,
        traps: Vec<(usize, TrapSite)>,
    }

    let use_cave = codecave::enabled();
    let mut plans: Vec<SecPlan> = Vec::new();
    let mut cave_sites: Vec<CaveSite> = Vec::new();
    let mut stats = RewriteStats::default();
    let mut img_end: u64 = (base + hdr_len) as u64;
    let mut stub_buf = Vec::with_capacity(64);
    let mut est_cave_bytes: usize = 0;

    // Pass 1: Read-only scan across executable sections + branch-target validation.
    for sec in sections.iter().filter(|s| s.is_executable()) {
        let sec_size = if sec.virtual_size > 0 {
            sec.virtual_size as usize
        } else {
            sec.raw_size as usize
        };
        if sec_size == 0 {
            continue;
        }
        let sec_va = base + sec.virtual_address as usize;
        let sec_end = (sec_va + sec_size) as u64;
        img_end = img_end.max(sec_end);
        crate::veh::register_code_region(sec_va as u64, sec_end);

        let sec_idx = plans.len();
        let mut plan = SecPlan {
            sec_va,
            sec_size,
            in_place: Vec::new(),
            traps: Vec::new(),
        };
        let mut branch_targets = HashSet::new();
        let mut pending_fused: Vec<PendingFused> = Vec::new();

        let code = unsafe { std::slice::from_raw_parts(sec_va as *const u8, sec_size) };
        let mut dec = Decoder::with_ip(64, code, sec_va as u64, DecoderOptions::NONE);
        while dec.can_decode() {
            let instr = dec.decode();
            if instr.is_invalid() {
                continue;
            }
            record_branch_target(&instr, &mut branch_targets);
            let Some(issue) = classify_instruction(&instr) else {
                continue;
            };
            if is_console_only(instr.mnemonic()) {
                continue;
            }
            let len = instr.len();
            let rel = (instr.ip() - sec_va as u64) as usize;
            let raw = &code[rel..rel + len];

            if let Some((rule, rep, rep_len)) = try_inplace_avx2_to_avx1(&instr, raw) {
                plan.in_place.push((rel, rep, rep_len));
                stats.in_place_rewritten += 1;
                *stats.by_rule.entry(rule).or_insert(0) += 1;
            } else if use_cave && let Some(kind) = codecave::classify_lower(&instr) {
                stub_buf.clear();
                codecave::emit_stub_body(kind, &mut stub_buf);
                est_cave_bytes += stub_buf.len() + 5;
                let silent_orig = if matches!(issue, SandyBridgeIssue::SilentWrongResult(_)) && len <= 15 {
                    let mut orig = [0u8; 15];
                    orig[..len].copy_from_slice(raw);
                    Some((len as u8, orig))
                } else {
                    None
                };
                cave_sites.push(CaveSite {
                    sec_idx,
                    rel,
                    va: instr.ip(),
                    next_va: instr.next_ip(),
                    len,
                    kind,
                    silent_orig,
                    extra_bytes: [0u8; 15],
                    extra_len: 0,
                    extra_kind: None,
                });
            } else if use_cave && matches!(instr.mnemonic(), Mnemonic::Lzcnt | Mnemonic::Tzcnt) && len == 4 && rel + 4 < code.len() {
                let mut peek = Decoder::with_ip(
                    64,
                    &code[rel + 4..code.len().min(rel + 19)],
                    instr.next_ip(),
                    DecoderOptions::NONE,
                );
                let next_i = peek.decode();
                let nlen = next_i.len();
                if !next_i.is_invalid()
                    && let Some(kind) = codecave::classify_lzcnt_xor1f(&instr, &next_i)
                {
                    let _ = dec.decode();
                    let mut orig_lzcnt = [0u8; 15];
                    orig_lzcnt[..4].copy_from_slice(raw);
                    pending_fused.push(PendingFused {
                        rel,
                        va: instr.ip(),
                        mid_va: instr.next_ip(),
                        next_va: next_i.next_ip(),
                        total_len: 4 + nlen,
                        kind,
                        orig_lzcnt,
                        is_silent: true,
                        extra_bytes: [0u8; 15],
                        extra_len: 0,
                        extra_kind: None,
                    });
                    continue;
                }
                if !next_i.is_invalid()
                    && 4 + nlen >= 5
                    && 4 + nlen <= 15
                    && rel + 4 + nlen <= code.len()
                    && next_i.flow_control() == iced_x86::FlowControl::Next
                    && !next_i.is_ip_rel_memory_operand()
                    && classify_instruction(&next_i).is_none()
                    && let Some(kind) = codecave::classify_lzcnt_tzcnt_4b(&instr)
                {
                    let _ = dec.decode();
                    let mut orig_lzcnt = [0u8; 15];
                    orig_lzcnt[..4].copy_from_slice(raw);
                    let mut extra_bytes = [0u8; 15];
                    extra_bytes[..nlen].copy_from_slice(&code[rel + 4..rel + 4 + nlen]);
                    pending_fused.push(PendingFused {
                        rel,
                        va: instr.ip(),
                        mid_va: instr.next_ip(),
                        next_va: next_i.next_ip(),
                        total_len: 4 + nlen,
                        kind,
                        orig_lzcnt,
                        is_silent: true,
                        extra_bytes,
                        extra_len: nlen,
                        extra_kind: None,
                    });
                    continue;
                }
                if !next_i.is_invalid()
                    && 4 + nlen >= 5
                    && 4 + nlen <= 15
                    && rel + 4 + nlen <= code.len()
                    && next_i.flow_control() == FlowControl::UnconditionalBranch
                    && next_i.mnemonic() == Mnemonic::Jmp
                    && matches!(next_i.op0_kind(), OpKind::NearBranch64 | OpKind::NearBranch32 | OpKind::NearBranch16)
                    && let Some(kind) = codecave::classify_lzcnt_tzcnt_4b(&instr)
                {
                    let _ = dec.decode();
                    record_branch_target(&next_i, &mut branch_targets);
                    let mut orig_lzcnt = [0u8; 15];
                    orig_lzcnt[..4].copy_from_slice(raw);
                    pending_fused.push(PendingFused {
                        rel,
                        va: instr.ip(),
                        mid_va: instr.next_ip(),
                        next_va: next_i.near_branch_target(),
                        total_len: 4 + nlen,
                        kind,
                        orig_lzcnt,
                        is_silent: true,
                        extra_bytes: [0u8; 15],
                        extra_len: 0,
                        extra_kind: None,
                    });
                    continue;
                }
                let mut orig = [0u8; 15];
                orig[..4].copy_from_slice(raw);
                plan.traps.push((
                    rel,
                    TrapSite { va: instr.ip(), len: 4, orig },
                ));
                stats.silent_trapped += 1;
            } else if use_cave && len == 4 && rel + 4 < code.len() && let Some(kind) = codecave::classify_lower_4b(&instr) {
                let mut peek = Decoder::with_ip(
                    64,
                    &code[rel + 4..code.len().min(rel + 19)],
                    instr.next_ip(),
                    DecoderOptions::NONE,
                );
                let next_i = peek.decode();
                let nlen = next_i.len();
                if !next_i.is_invalid()
                    && 4 + nlen >= 5
                    && 4 + nlen <= 15
                    && rel + 4 + nlen <= code.len()
                    && next_i.flow_control() == iced_x86::FlowControl::Next
                    && !next_i.is_ip_rel_memory_operand()
                {
                    let next_raw = &code[rel + 4..rel + 4 + nlen];
                    let next_issue = classify_instruction(&next_i);
                    let fused_second = if next_issue.is_none() {
                        let mut eb = [0u8; 15];
                        eb[..nlen].copy_from_slice(next_raw);
                        Some((eb, nlen, None))
                    } else if let Some((_, rep, rep_len)) = try_inplace_avx2_to_avx1(&next_i, next_raw) {
                        if rep_len <= 15 {
                            let mut eb = [0u8; 15];
                            eb[..rep_len].copy_from_slice(&rep[..rep_len]);
                            Some((eb, rep_len, None))
                        } else {
                            None
                        }
                    } else if !matches!(next_issue, Some(SandyBridgeIssue::SilentWrongResult(_))) {
                        codecave::classify_lower(&next_i)
                            .or_else(|| codecave::classify_lower_4b(&next_i))
                            .map(|k2| ([0u8; 15], 0usize, Some(k2)))
                    } else {
                        None
                    };
                    if let Some((extra_bytes, extra_len, extra_kind)) = fused_second {
                        let _ = dec.decode();
                        pending_fused.push(PendingFused {
                            rel,
                            va: instr.ip(),
                            mid_va: instr.next_ip(),
                            next_va: next_i.next_ip(),
                            total_len: 4 + nlen,
                            kind,
                            orig_lzcnt: [0u8; 15],
                            is_silent: false,
                            extra_bytes,
                            extra_len,
                            extra_kind,
                        });
                        continue;
                    }
                }
                stats.remaining_veh += 1;
            } else if matches!(issue, SandyBridgeIssue::SilentWrongResult(_)) && len >= 2 && len <= 15 {
                let mut orig = [0u8; 15];
                orig[..len].copy_from_slice(raw);
                plan.traps.push((
                    rel,
                    TrapSite {
                        va: instr.ip(),
                        len: len as u8,
                        orig,
                    },
                ));
                stats.silent_trapped += 1;
            } else {
                stats.remaining_veh += 1;
            }
        }

        // Resolve fused candidates against collected branch targets (zero false fusions).
        for pf in pending_fused {
            if !branch_targets.contains(&pf.mid_va) {
                stub_buf.clear();
                codecave::emit_stub_body(pf.kind, &mut stub_buf);
                if let Some(k2) = pf.extra_kind {
                    codecave::emit_stub_body(k2, &mut stub_buf);
                }
                est_cave_bytes += stub_buf.len() + pf.extra_len + 5;
                let silent_orig = if pf.is_silent { Some((4, pf.orig_lzcnt)) } else { None };
                cave_sites.push(CaveSite {
                    sec_idx,
                    rel: pf.rel,
                    va: pf.va,
                    next_va: pf.next_va,
                    len: pf.total_len,
                    kind: pf.kind,
                    silent_orig,
                    extra_bytes: pf.extra_bytes,
                    extra_len: pf.extra_len,
                    extra_kind: pf.extra_kind,
                });
            } else if pf.is_silent {
                plan.traps.push((
                    pf.rel,
                    TrapSite { va: pf.va, len: 4, orig: pf.orig_lzcnt },
                ));
                stats.silent_trapped += 1;
            } else {
                stats.remaining_veh += 1;
            }
        }
        plans.push(plan);
    }

    // Pass 2: Allocate +-2 GiB W^X code cave, emit all Layer 3 stubs, seal RX.
    if !cave_sites.is_empty() {
        let near = unsafe { codecave::alloc_near_cave(base as u64, img_end, est_cave_bytes + 4096) };
        if let Some((cave_base, cave_cap)) = near {
            let cave_slice = unsafe { std::slice::from_raw_parts_mut(cave_base as *mut u8, cave_cap) };
            let mut cursor = 0usize;

            for site in cave_sites {
                stub_buf.clear();
                codecave::emit_stub_body(site.kind, &mut stub_buf);
                if let Some(k2) = site.extra_kind {
                    codecave::emit_stub_body(k2, &mut stub_buf);
                }
                if site.extra_len > 0 {
                    stub_buf.extend_from_slice(&site.extra_bytes[..site.extra_len]);
                }
                let stub_len = stub_buf.len() + 5;
                let stub_va = (cave_base + cursor) as u64;
                let jmp_back_va = stub_va + stub_buf.len() as u64;

                let emitted = if cursor + stub_len <= cave_cap
                    && let Some(jmp_to) = codecave::encode_jmp_rel32(site.va, stub_va)
                    && let Some(jmp_back) = codecave::encode_jmp_rel32(jmp_back_va, site.next_va)
                {
                    cave_slice[cursor..cursor + stub_buf.len()].copy_from_slice(&stub_buf);
                    cave_slice[cursor + stub_buf.len()..cursor + stub_len].copy_from_slice(&jmp_back);
                    cursor += stub_len;

                    let mut patch = [0x90u8; 15];
                    patch[..5].copy_from_slice(&jmp_to);
                    plans[site.sec_idx].in_place.push((site.rel, patch, site.len));
                    stats.cave_lowered += 1;
                    *stats.by_rule.entry(site.kind.rule_name()).or_insert(0) += 1;
                    true
                } else {
                    false
                };

                if !emitted {
                    if let Some((trap_len, orig)) = site.silent_orig {
                        plans[site.sec_idx].traps.push((
                            site.rel,
                            TrapSite { va: site.va, len: trap_len, orig },
                        ));
                        stats.silent_trapped += 1;
                    } else {
                        stats.remaining_veh += 1;
                    }
                }
            }

            stats.cave_bytes = cursor;
            let _ = unsafe { codecave::seal_cave_rx(cave_base, cave_cap) };
            crate::veh::register_code_region(cave_base as u64, (cave_base + cave_cap) as u64);
        } else {
            tracing::warn!(
                base = format_args!("{base:#x}"),
                wanted = est_cave_bytes,
                "kapemero-isa: could not allocate near +-2 GiB code cave; falling back to VEH/UD2"
            );
            for site in cave_sites {
                if let Some((trap_len, orig)) = site.silent_orig {
                    plans[site.sec_idx].traps.push((
                        site.rel,
                        TrapSite { va: site.va, len: trap_len, orig },
                    ));
                    stats.silent_trapped += 1;
                } else {
                    stats.remaining_veh += 1;
                }
            }
        }
    }

    // Pass 3: Apply all patches per executable section and flush I-cache.
    let mut all_traps = Vec::new();
    for plan in plans {
        if plan.in_place.is_empty() && plan.traps.is_empty() {
            continue;
        }
        let mut old_prot: PAGE_PROTECTION_FLAGS = 0;
        let ok = unsafe {
            VirtualProtect(
                plan.sec_va as *const c_void,
                plan.sec_size,
                PAGE_EXECUTE_READWRITE,
                &mut old_prot,
            )
        };
        if ok == 0 {
            anyhow::bail!("VirtualProtect(RWX) failed at {:#x}", plan.sec_va);
        }
        let code_mut = unsafe { std::slice::from_raw_parts_mut(plan.sec_va as *mut u8, plan.sec_size) };
        for (rel, bytes, len) in plan.in_place {
            code_mut[rel..rel + len].copy_from_slice(&bytes[..len]);
        }
        for (rel, trap) in plan.traps {
            let len = usize::from(trap.len);
            code_mut[rel] = 0x0F;
            code_mut[rel + 1] = 0x0B; // UD2
            if len > 2 {
                code_mut[rel + 2..rel + len].fill(0x90);
            }
            all_traps.push(trap);
        }
        let mut dummy: PAGE_PROTECTION_FLAGS = 0;
        let _ = unsafe { VirtualProtect(plan.sec_va as *const c_void, plan.sec_size, old_prot, &mut dummy) };
        let _ = unsafe { FlushInstructionCache(GetCurrentProcess(), plan.sec_va as *const c_void, plan.sec_size) };
    }

    register_traps(all_traps);
    tracing::info!(
        base = format_args!("{base:#x}"),
        in_place = stats.in_place_rewritten,
        cave_lowered = stats.cave_lowered,
        cave_kb = stats.cave_bytes / 1024,
        silent_trapped = stats.silent_trapped,
        remaining_veh = stats.remaining_veh,
        "kapemero-isa: Sandy Bridge Layer 1+3 pass applied"
    );
    Ok(stats)
}