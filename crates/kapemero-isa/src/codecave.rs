//! Layer 3: Static Â±2 GiB near code-cave compiler for BMI1, BMI2, and 5B+
//! LZCNT/TZCNT instructions on Intel Sandy Bridge.
//!
//! Lowering happens once at image load time before any title thread executes:
//! - Strictly W^X: cave is allocated `PAGE_READWRITE`, filled, then sealed to
//!   `PAGE_EXECUTE_READ` + `FlushInstructionCache`.
//! - Only instructions with `len >= 5` are patched (`E9 rel32` + `90` NOPs),
//!   guaranteeing zero overlap with adjacent instructions or jump targets.
//! - Every lowered stub preserves exact Intel SDM GPRs, 32-bit zero extension,
//!   and RFLAGS semantics across all register-aliasing combinations.

use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use std::sync::OnceLock;

const REG_RCX: u8 = 1;
const REG_RSP: u8 = 4;

/// Controlled by `VICTORY_SANDYBRIDGE_CAVE` (default ON unless set to `0`/`off`).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("VICTORY_SANDYBRIDGE_CAVE")
            .as_deref()
            .map(str::trim)
            .is_ok_and(|v| !matches!(v, "0" | "off" | "false" | "no"))
            || std::env::var_os("VICTORY_SANDYBRIDGE_CAVE").is_none()
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowerKind {
    Rorx { dst: u8, src: u8, imm: u8, w64: bool },
    Andn { dst: u8, src1: u8, src2: u8, w64: bool },
    Shift { ext: u8, dst: u8, src: u8, cnt: u8, w64: bool },
    Bzhi { dst: u8, src: u8, idx: u8, w64: bool },
    Blsi { dst: u8, src: u8, w64: bool },
    Blsr { dst: u8, src: u8, w64: bool },
    Blsmsk { dst: u8, src: u8, w64: bool },
    Lzcnt { dst: u8, src: u8, w64: bool },
    Tzcnt { dst: u8, src: u8, w64: bool },
}

impl LowerKind {
    pub fn rule_name(self) -> &'static str {
        match self {
            LowerKind::Rorx { .. } => "cave:rorx",
            LowerKind::Andn { .. } => "cave:andn",
            LowerKind::Shift { ext: 4, .. } => "cave:shlx",
            LowerKind::Shift { ext: 5, .. } => "cave:shrx",
            LowerKind::Shift { .. } => "cave:sarx",
            LowerKind::Bzhi { .. } => "cave:bzhi",
            LowerKind::Blsi { .. } => "cave:blsi",
            LowerKind::Blsr { .. } => "cave:blsr",
            LowerKind::Blsmsk { .. } => "cave:blsmsk",
            LowerKind::Lzcnt { .. } => "cave:lzcnt",
            LowerKind::Tzcnt { .. } => "cave:tzcnt",
        }
    }
}

fn gpr_info(reg: Register) -> Option<(u8, bool)> {
    let w64 = match reg.size() {
        4 => false,
        8 => true,
        _ => return None,
    };
    let num = reg.number() as u8;
    if num >= 16 || num == REG_RSP {
        return None;
    }
    Some((num, w64))
}

/// Classifies whether `instr` can be safely lowered to a Layer 3 code-cave stub.
pub fn classify_lower(instr: &Instruction) -> Option<LowerKind> {
    if instr.len() < 5 {
        return None;
    }
    match instr.mnemonic() {
        Mnemonic::Rorx => {
            if instr.op0_kind() != OpKind::Register
                || instr.op1_kind() != OpKind::Register
                || instr.op2_kind() != OpKind::Immediate8
            {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (src, w64_s) = gpr_info(instr.op1_register())?;
            if w64 != w64_s {
                return None;
            }
            let mask = if w64 { 63 } else { 31 };
            Some(LowerKind::Rorx {
                dst,
                src,
                imm: instr.immediate8() & mask,
                w64,
            })
        }
        Mnemonic::Andn => {
            if instr.op0_kind() != OpKind::Register
                || instr.op1_kind() != OpKind::Register
                || instr.op2_kind() != OpKind::Register
            {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (src1, w1) = gpr_info(instr.op1_register())?;
            let (src2, w2) = gpr_info(instr.op2_register())?;
            if w64 != w1 || w64 != w2 {
                return None;
            }
            Some(LowerKind::Andn { dst, src1, src2, w64 })
        }
        Mnemonic::Shlx | Mnemonic::Shrx | Mnemonic::Sarx => {
            if instr.op0_kind() != OpKind::Register
                || instr.op1_kind() != OpKind::Register
                || instr.op2_kind() != OpKind::Register
            {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (src, w1) = gpr_info(instr.op1_register())?;
            let (cnt, w2) = gpr_info(instr.op2_register())?;
            if w64 != w1 || w64 != w2 {
                return None;
            }
            let ext = match instr.mnemonic() {
                Mnemonic::Shlx => 4,
                Mnemonic::Shrx => 5,
                Mnemonic::Sarx => 7,
                _ => unreachable!(),
            };
            Some(LowerKind::Shift { ext, dst, src, cnt, w64 })
        }
        Mnemonic::Bzhi => {
            if instr.op0_kind() != OpKind::Register
                || instr.op1_kind() != OpKind::Register
                || instr.op2_kind() != OpKind::Register
            {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (src, w1) = gpr_info(instr.op1_register())?;
            let (idx, w2) = gpr_info(instr.op2_register())?;
            if w64 != w1 || w64 != w2 {
                return None;
            }
            Some(LowerKind::Bzhi { dst, src, idx, w64 })
        }
        Mnemonic::Blsi | Mnemonic::Blsr | Mnemonic::Blsmsk | Mnemonic::Lzcnt | Mnemonic::Tzcnt => {
            if instr.op0_kind() != OpKind::Register || instr.op1_kind() != OpKind::Register {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (src, w1) = gpr_info(instr.op1_register())?;
            if w64 != w1 {
                return None;
            }
            Some(match instr.mnemonic() {
                Mnemonic::Blsi => LowerKind::Blsi { dst, src, w64 },
                Mnemonic::Blsr => LowerKind::Blsr { dst, src, w64 },
                Mnemonic::Blsmsk => LowerKind::Blsmsk { dst, src, w64 },
                Mnemonic::Lzcnt => LowerKind::Lzcnt { dst, src, w64 },
                Mnemonic::Tzcnt => LowerKind::Tzcnt { dst, src, w64 },
                _ => unreachable!(),
            })
        }
        _ => None,
    }
}

// -----------------------------------------------------------------------------
// Verified baseline x86-64 machine-code emitters (Sandy Bridge safe)
// -----------------------------------------------------------------------------

#[inline]
fn emit_rex(buf: &mut Vec<u8>, w64: bool, r: u8, x: u8, b: u8) {
    let rex = 0x40 | (u8::from(w64) << 3) | ((r & 1) << 2) | ((x & 1) << 1) | (b & 1);
    if rex != 0x40 {
        buf.push(rex);
    }
}

#[inline]
fn emit_push(buf: &mut Vec<u8>, reg: u8) {
    if reg >= 8 {
        buf.push(0x41);
    }
    buf.push(0x50 + (reg & 7));
}

#[inline]
fn emit_pop(buf: &mut Vec<u8>, reg: u8) {
    if reg >= 8 {
        buf.push(0x41);
    }
    buf.push(0x58 + (reg & 7));
}

/// `mov dst, src` (32-bit always emitted to ensure zero-extension to 64-bit).
#[inline]
fn emit_mov(buf: &mut Vec<u8>, dst: u8, src: u8, w64: bool) {
    if w64 && dst == src {
        return;
    }
    emit_rex(buf, w64, src >> 3, 0, dst >> 3);
    buf.push(0x89);
    buf.push(0xC0 | ((src & 7) << 3) | (dst & 7));
}

/// `mov r32, imm32` (zero-extends to 64 bits).
#[inline]
fn emit_mov_imm32(buf: &mut Vec<u8>, dst: u8, imm: u32) {
    if dst >= 8 {
        buf.push(0x41);
    }
    buf.push(0xB8 + (dst & 7));
    buf.extend_from_slice(&imm.to_le_bytes());
}

/// Sets `dst` to all-ones (`0xFFFF_FFFF` for 32-bit, `u64::MAX` for 64-bit).
#[inline]
fn emit_mov_all_ones(buf: &mut Vec<u8>, dst: u8, w64: bool) {
    if w64 {
        emit_rex(buf, true, 0, 0, dst >> 3);
        buf.push(0xC7);
        buf.push(0xC0 | (dst & 7));
        buf.extend_from_slice(&(-1i32).to_le_bytes());
    } else {
        emit_mov_imm32(buf, dst, 0xFFFF_FFFF);
    }
}

/// Unary R/M opcode (`F7 /2` NOT, `F7 /3` NEG, `FF /1` DEC).
#[inline]
fn emit_unary(buf: &mut Vec<u8>, op: u8, ext: u8, dst: u8, w64: bool) {
    emit_rex(buf, w64, 0, 0, dst >> 3);
    buf.push(op);
    buf.push(0xC0 | ((ext & 7) << 3) | (dst & 7));
}

/// Binary R/M, R opcode (`21` AND, `31` XOR, `85` TEST).
#[inline]
fn emit_alu_rr(buf: &mut Vec<u8>, op: u8, dst: u8, src: u8, w64: bool) {
    emit_rex(buf, w64, src >> 3, 0, dst >> 3);
    buf.push(op);
    buf.push(0xC0 | ((src & 7) << 3) | (dst & 7));
}

/// `83 /ext ib` (`6` XOR, `7` CMP).
#[inline]
fn emit_alu_imm8(buf: &mut Vec<u8>, ext: u8, dst: u8, imm8: u8, w64: bool) {
    emit_rex(buf, w64, 0, 0, dst >> 3);
    buf.push(0x83);
    buf.push(0xC0 | ((ext & 7) << 3) | (dst & 7));
    buf.push(imm8);
}

#[inline]
fn emit_ror_imm8(buf: &mut Vec<u8>, dst: u8, imm8: u8, w64: bool) {
    emit_rex(buf, w64, 0, 0, dst >> 3);
    buf.push(0xC1);
    buf.push(0xC8 | (dst & 7));
    buf.push(imm8);
}

#[inline]
fn emit_shift_cl(buf: &mut Vec<u8>, ext: u8, dst: u8, w64: bool) {
    emit_rex(buf, w64, 0, 0, dst >> 3);
    buf.push(0xD3);
    buf.push(0xC0 | ((ext & 7) << 3) | (dst & 7));
}

#[inline]
fn emit_bitscan(buf: &mut Vec<u8>, op2: u8, dst: u8, src: u8, w64: bool) {
    emit_rex(buf, w64, dst >> 3, 0, src >> 3);
    buf.push(0x0F);
    buf.push(op2); // 0xBC = BSF, 0xBD = BSR
    buf.push(0xC0 | ((dst & 7) << 3) | (src & 7));
}

/// Picks a scratch GPR from `{RAX, RDX, RBX, RBP, RSI, RDI}` not in `avoid`
/// (never returns `RCX` or `RSP`).
fn pick_scratch(avoid: &[u8]) -> u8 {
    for &cand in &[0u8, 2, 3, 5, 6, 7] {
        if !avoid.contains(&cand) {
            return cand;
        }
    }
    unreachable!("6 scratch candidates always exceed avoid list")
}

/// Encodes `jmp rel32` (`E9 xx xx xx xx`) from `from_va` to `to_va`.
pub fn encode_jmp_rel32(from_va: u64, to_va: u64) -> Option<[u8; 5]> {
    let rel = i32::try_from(to_va as i64 - (from_va as i64 + 5)).ok()?;
    let [a, b, c, d] = rel.to_le_bytes();
    Some([0xE9, a, b, c, d])
}

/// Emits the complete baseline x86-64 stub for `kind` into `out` (excluding the
/// trailing `jmp rel32`, or including it when `return_va` is `Some`).
pub fn emit_stub_body(kind: LowerKind, buf: &mut Vec<u8>) {
    match kind {
        LowerKind::Rorx { dst, src, imm, w64 } => {
            buf.push(0x9C); // pushfq
            emit_mov(buf, dst, src, w64);
            if imm != 0 {
                emit_ror_imm8(buf, dst, imm, w64);
            }
            buf.push(0x9D); // popfq
        }

        LowerKind::Andn { dst, src1, src2, w64 } => {
            if dst == src1 && dst == src2 {
                // (!x) & x == 0; sets SF=0, ZF=1, CF=0, OF=0
                emit_alu_rr(buf, 0x31, dst, dst, false);
            } else if dst != src2 {
                emit_mov(buf, dst, src1, w64);
                emit_unary(buf, 0xF7, 2, dst, w64); // not dst
                emit_alu_rr(buf, 0x21, dst, src2, w64); // and dst, src2
            } else {
                // dst == src2 && dst != src1
                let tmp = pick_scratch(&[dst, src1]);
                emit_push(buf, tmp);
                emit_mov(buf, tmp, src1, w64);
                emit_unary(buf, 0xF7, 2, tmp, w64); // not tmp
                emit_alu_rr(buf, 0x21, dst, tmp, w64); // and dst, tmp (sets SF,ZF,CF=0,OF=0)
                emit_pop(buf, tmp); // pop preserves RFLAGS
            }
        }

        LowerKind::Shift { ext, dst, src, cnt, w64 } => {
            buf.push(0x9C); // pushfq
            if dst != REG_RCX {
                let tmp = pick_scratch(&[dst, cnt]);
                emit_push(buf, REG_RCX);
                emit_push(buf, tmp);
                emit_mov(buf, tmp, src, w64);
                if cnt != REG_RCX {
                    emit_mov(buf, REG_RCX, cnt, false);
                }
                emit_shift_cl(buf, ext, tmp, w64);
                emit_mov(buf, dst, tmp, true); // 64-bit mov keeps 32-bit zero extension
                emit_pop(buf, tmp);
                emit_pop(buf, REG_RCX);
            } else {
                // dst == RCX
                let tmp = pick_scratch(&[cnt]);
                emit_push(buf, tmp);
                emit_mov(buf, tmp, src, w64);
                if cnt != REG_RCX {
                    emit_mov(buf, REG_RCX, cnt, false);
                }
                emit_shift_cl(buf, ext, tmp, w64);
                emit_mov(buf, REG_RCX, tmp, true);
                emit_pop(buf, tmp);
            }
            buf.push(0x9D); // popfq
        }

        LowerKind::Bzhi { dst, src, idx, w64 } => {
            let tmp = pick_scratch(&[dst, idx]);
            let val = pick_scratch(&[dst, idx, tmp]);
            let save_rcx = dst != REG_RCX;
            if save_rcx {
                emit_push(buf, REG_RCX);
            }
            emit_push(buf, tmp);
            emit_push(buf, val);

            emit_mov(buf, val, src, w64); // capture src safely before touching rcx/tmp
            if idx != REG_RCX {
                emit_mov(buf, REG_RCX, idx, false);
            }
            buf.extend_from_slice(&[0x0F, 0xB6, 0xC9]); // movzx ecx, cl (low 8 bits only)
            let width: u8 = if w64 { 64 } else { 32 };
            emit_alu_imm8(buf, 7, REG_RCX, width, false); // cmp ecx, width

            let jae_pos = buf.len();
            buf.extend_from_slice(&[0x73, 0x00]); // jae short L_ge

            // Path n < width: mask = (1 << n) - 1; result = val & mask; CF = 0, OF = 0, SF/ZF exact
            emit_mov_imm32(buf, tmp, 1);
            emit_shift_cl(buf, 4, tmp, w64); // shl tmp, cl
            emit_unary(buf, 0xFF, 1, tmp, w64); // dec tmp
            emit_alu_rr(buf, 0x21, tmp, val, w64); // and tmp, val

            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]); // jmp short L_done

            // Path n >= width: result = val; CF = 1, OF = 0, SF/ZF exact
            let ge_target = buf.len();
            buf[jae_pos + 1] = (ge_target - (jae_pos + 2)) as u8;
            emit_mov(buf, tmp, val, true);
            emit_alu_rr(buf, 0x85, tmp, tmp, w64); // test tmp, tmp (SF, ZF, OF=0, CF=0)
            buf.push(0xF9); // stc (CF=1, preserves SF, ZF, OF)

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, val);
            emit_pop(buf, tmp);
            if save_rcx {
                emit_pop(buf, REG_RCX);
            }
        }

        LowerKind::Blsi { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            let val = pick_scratch(&[dst, tmp]);
            emit_push(buf, tmp);
            emit_push(buf, val);

            emit_mov(buf, tmp, src, w64);
            emit_mov(buf, val, tmp, true);
            emit_unary(buf, 0xF7, 3, val, w64); // neg val
            emit_alu_rr(buf, 0x21, tmp, val, w64); // and tmp, val (SF, ZF, OF=0, CF=0)
            // CF = (src != 0) == (tmp != 0)
            buf.extend_from_slice(&[0x74, 0x01, 0xF9]); // jz +1; stc

            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, val);
            emit_pop(buf, tmp);
        }

        LowerKind::Blsr { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            let val = pick_scratch(&[dst, tmp]);
            emit_push(buf, tmp);
            emit_push(buf, val);

            emit_mov(buf, val, src, w64);
            emit_alu_rr(buf, 0x85, val, val, w64); // test val, val
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]); // jz short L_zero

            emit_mov(buf, tmp, val, true);
            emit_unary(buf, 0xFF, 1, tmp, w64); // dec tmp
            emit_alu_rr(buf, 0x21, tmp, val, w64); // and tmp, val (SF, ZF, OF=0, CF=0)
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]); // jmp short L_done

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_alu_rr(buf, 0x31, tmp, tmp, false); // xor tmp32, tmp32 (SF=0, ZF=1, OF=0)
            buf.push(0xF9); // stc (CF=1)

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, val);
            emit_pop(buf, tmp);
        }

        LowerKind::Blsmsk { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            let val = pick_scratch(&[dst, tmp]);
            emit_push(buf, tmp);
            emit_push(buf, val);

            emit_mov(buf, val, src, w64);
            emit_alu_rr(buf, 0x85, val, val, w64); // test val, val
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]); // jz short L_zero

            emit_mov(buf, tmp, val, true);
            emit_unary(buf, 0xFF, 1, tmp, w64); // dec tmp
            emit_alu_rr(buf, 0x31, tmp, val, w64); // xor tmp, val (SF, ZF=0, OF=0, CF=0)
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]); // jmp short L_done

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_mov_all_ones(buf, tmp, w64);
            emit_alu_rr(buf, 0x85, tmp, tmp, w64); // SF=1, ZF=0, OF=0
            buf.push(0xF9); // stc (CF=1)

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, val);
            emit_pop(buf, tmp);
        }

        LowerKind::Tzcnt { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            emit_push(buf, tmp);

            emit_bitscan(buf, 0xBC, tmp, src, w64); // bsf tmp, src
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]); // jz short L_zero

            emit_alu_rr(buf, 0x85, tmp, tmp, false); // test tmp32, tmp32 (ZF=(tmp==0), CF=0)
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]); // jmp short L_done

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_mov_imm32(buf, tmp, if w64 { 64 } else { 32 });
            emit_alu_rr(buf, 0x85, tmp, tmp, false); // ZF=0
            buf.push(0xF9); // stc (CF=1)

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, tmp);
        }

        LowerKind::Lzcnt { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            emit_push(buf, tmp);

            emit_bitscan(buf, 0xBD, tmp, src, w64); // bsr tmp, src
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]); // jz short L_zero

            // (width - 1) - bsr == bsr ^ (width - 1); sets ZF=(res==0), CF=0, zero-extends to 64b
            emit_alu_imm8(buf, 6, tmp, if w64 { 63 } else { 31 }, false);
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]); // jmp short L_done

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_mov_imm32(buf, tmp, if w64 { 64 } else { 32 });
            emit_alu_rr(buf, 0x85, tmp, tmp, false); // ZF=0
            buf.push(0xF9); // stc (CF=1)

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, tmp);
        }
    }
}

/// Allocates a `PAGE_READWRITE` code cave of at least `size` bytes within Â±2 GiB
/// of `[img_start, img_end)` so every `jmp rel32` in both directions succeeds.
#[cfg(windows)]
pub unsafe fn alloc_near_cave(img_start: u64, img_end: u64, size: usize) -> Option<(usize, usize)> {
    use core::ffi::c_void;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualAlloc,
        VirtualQuery,
    };
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};

    if size == 0 {
        return None;
    }

    let mut sys: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: valid out pointer.
    unsafe { GetSystemInfo(&mut sys) };
    let gran = (sys.dwAllocationGranularity as usize).max(0x10000);
    let alloc_size = (size + gran - 1) & !(gran - 1);

    const MAX_DISP: u64 = 0x7FF0_0000; // ~1 MiB safety margin inside 2 GiB
    let min_va = img_end.saturating_sub(MAX_DISP).max(0x0001_0000);
    let max_va = img_start
        .saturating_add(MAX_DISP)
        .saturating_sub(alloc_size as u64);
    if min_va > max_va {
        return None;
    }

    let try_range = |mut cursor: u64, end_limit: u64| -> Option<(usize, usize)> {
        while cursor <= end_limit {
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let ok = unsafe {
                VirtualQuery(
                    cursor as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if ok == 0 || mbi.RegionSize == 0 {
                break;
            }
            let region_start = mbi.BaseAddress as u64;
            let region_end = region_start.saturating_add(mbi.RegionSize as u64);
            if mbi.State == MEM_FREE {
                let g = gran as u64;
                let aligned = (cursor.max(region_start) + (g - 1)) & !(g - 1);
                if aligned <= end_limit && aligned.saturating_add(alloc_size as u64) <= region_end {
                    let ptr = unsafe {
                        VirtualAlloc(
                            aligned as *const c_void,
                            alloc_size,
                            MEM_RESERVE | MEM_COMMIT,
                            PAGE_READWRITE,
                        )
                    };
                    if !ptr.is_null() {
                        return Some((ptr as usize, alloc_size));
                    }
                }
            }
            if region_end <= cursor {
                break;
            }
            cursor = region_end;
        }
        None
    };

    // Prefer right after the image, then below the image.
    try_range(img_end.max(min_va), max_va).or_else(|| try_range(min_va, img_start.min(max_va)))
}

/// Seals a populated code cave from `PAGE_READWRITE` to `PAGE_EXECUTE_READ` (W^X)
/// and flushes the CPU instruction cache.
#[cfg(windows)]
pub unsafe fn seal_cave_rx(base: usize, size: usize) -> bool {
    use core::ffi::c_void;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut old: PAGE_PROTECTION_FLAGS = 0;
    let ok = unsafe {
        VirtualProtect(
            base as *const c_void,
            size,
            PAGE_EXECUTE_READ,
            &mut old,
        )
    };
    let _ = unsafe { FlushInstructionCache(GetCurrentProcess(), base as *const c_void, size) };
    ok != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::{CF, CpuState, MemoryAccess, OF, SF, ZF, emulate};
    use iced_x86::{Decoder, DecoderOptions};

    struct NoMem;
    impl MemoryAccess for NoMem {
        fn read_bytes(&self, _: u64, _: &mut [u8]) -> bool { false }
        fn write_bytes(&mut self, _: u64, _: &[u8]) -> bool { false }
    }

    #[repr(C)]
    #[derive(Clone, Debug)]
    struct LiveRegs {
        gpr: [u64; 16],
        flags: u64,
    }

    #[cfg(windows)]
    fn run_stub_on_real_cpu(stub_body: &[u8], init: &LiveRegs) -> LiveRegs {
        use core::ffi::c_void;
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let page = unsafe {
            VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE)
        } as *mut u8;
        assert!(!page.is_null(), "VirtualAlloc failed in test");
        let base_va = page as u64;

        // Build harness: [0..stub_off] = prologue, [stub_off..epi_off] = stub + jmp epilogue, [epi_off..] = epilogue
        let mut code = Vec::with_capacity(512);
        // Save callee-saved regs + frame ptr (rcx) -> 9 pushes = 72B (+8B ret = 80B, 16B aligned)
        for &r in &[3u8, 5, 6, 7, 12, 13, 14, 15, 1] {
            emit_push(&mut code, r);
        }
        // Load RFLAGS from [rcx + 0x80]
        code.extend_from_slice(&[0xFF, 0xB1, 0x80, 0x00, 0x00, 0x00]); // push qword ptr [rcx + 0x80]
        code.push(0x9D); // popfq
        // Load all GPRs except RSP(4) and RCX(1)
        for r in 0u8..16 {
            if r == 4 || r == 1 {
                continue;
            }
            emit_rex(&mut code, true, r >> 3, 0, 0);
            code.push(0x8B);
            code.push(0x40 | ((r & 7) << 3) | 1); // mov reg, [rcx + disp8]
            code.push(r * 8);
        }
        // Load RCX last: mov rcx, [rcx + 8]
        code.extend_from_slice(&[0x48, 0x8B, 0x49, 0x08]);

        // Emit stub body + jmp rel32 to epilogue (right after the jmp!)
        code.extend_from_slice(stub_body);
        let jmp_from = base_va + code.len() as u64;
        let epi_va = jmp_from + 5;
        code.extend_from_slice(&encode_jmp_rel32(jmp_from, epi_va).unwrap());

        // Epilogue:
        code.push(0x9C); // pushfq  -> [rsp]=flags, [rsp+8]=frame_ptr
        code.push(0x51); // push rcx -> [rsp]=out_rcx, [rsp+8]=flags, [rsp+16]=frame_ptr
        code.extend_from_slice(&[0x48, 0x8B, 0x4C, 0x24, 0x10]); // mov rcx, [rsp+16]
        for r in 0u8..16 {
            if r == 4 || r == 1 {
                continue;
            }
            emit_rex(&mut code, true, r >> 3, 0, 0);
            code.push(0x89);
            code.push(0x40 | ((r & 7) << 3) | 1); // mov [rcx + disp8], reg
            code.push(r * 8);
        }
        code.push(0x58); // pop rax (out_rcx)
        code.extend_from_slice(&[0x48, 0x89, 0x41, 0x08]); // mov [rcx + 8], rax
        code.push(0x58); // pop rax (out_flags)
        code.extend_from_slice(&[0x48, 0x89, 0x81, 0x80, 0x00, 0x00, 0x00]); // mov [rcx + 0x80], rax
        code.push(0x59); // pop rcx (discard frame_ptr)
        for &r in &[15u8, 14, 13, 12, 7, 6, 5, 3] {
            emit_pop(&mut code, r);
        }
        code.push(0xC3); // ret

        let mut regs = init.clone();
        regs.flags = (regs.flags & 0x0DD5) | 0x202; // preserve user status bits safely
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
            let _ = FlushInstructionCache(GetCurrentProcess(), page as *const c_void, code.len());
            let f: unsafe extern "system" fn(*mut LiveRegs) = std::mem::transmute(page);
            f(&mut regs);
            let _ = VirtualFree(page as *mut c_void, 0, MEM_RELEASE);
        }
        regs
    }

    #[cfg(windows)]
    fn verify_against_emulator(raw: &[u8], init_gpr: [u64; 16], init_flags: u32, check_flags_mask: u32) {
        let mut dec = Decoder::with_ip(64, raw, 0x10000, DecoderOptions::NONE);
        let instr = dec.decode();
        assert!(!instr.is_invalid(), "test bytes failed to decode");
        assert_eq!(instr.len(), raw.len());

        let kind = classify_lower(&instr)
            .unwrap_or_else(|| panic!("expected lowerable: {}", crate::format_instruction(&instr)));
        let mut body = Vec::new();
        emit_stub_body(kind, &mut body);

        // Verify EVERY instruction inside the generated stub is 100% legal on Sandy Bridge!
        let mut sdec = Decoder::with_ip(64, &body, 0x20000, DecoderOptions::NONE);
        while sdec.can_decode() {
            let si = sdec.decode();
            assert!(!si.is_invalid(), "generated stub contains invalid instruction for {kind:?}");
            assert!(
                crate::classify_instruction(&si).is_none(),
                "generated stub contains non-SandyBridge instruction: {} (for {kind:?})",
                crate::format_instruction(&si)
            );
        }

        // Reference emulation
        let mut emu_st = CpuState {
            gpr: init_gpr,
            rip: 0x10000,
            rflags: (init_flags & 0x0DD5) | 0x202,
            ..CpuState::default()
        };
        let mut nomem = NoMem;
        assert!(emulate(&mut emu_st, &instr, &mut nomem));

        // Real hardware execution on this CPU!
        let live_out = run_stub_on_real_cpu(
            &body,
            &LiveRegs {
                gpr: init_gpr,
                flags: u64::from((init_flags & 0x0DD5) | 0x202),
            },
        );

        for r in 0..16 {
            if r == 4 {
                continue; // RSP
            }
            assert_eq!(
                live_out.gpr[r], emu_st.gpr[r],
                "GPR[{r}] mismatch for {} (kind={kind:?}): hw={:#x} vs emu={:#x}",
                crate::format_instruction(&instr),
                live_out.gpr[r],
                emu_st.gpr[r]
            );
        }
        assert_eq!(
            (live_out.flags as u32) & check_flags_mask,
            emu_st.rflags & check_flags_mask,
            "RFLAGS mismatch for {} (kind={kind:?}): hw={:#x} vs emu={:#x} (mask={:#x})",
            crate::format_instruction(&instr),
            (live_out.flags as u32) & check_flags_mask,
            emu_st.rflags & check_flags_mask,
            check_flags_mask
        );
    }

    #[cfg(windows)]
    #[test]
    fn hardware_proves_all_11_layer3_stubs_match_emulator_bit_for_bit() {
        let base_gpr: [u64; 16] = [
            0xDEAD_BEEF_1234_5678, // 0 RAX
            0xCAFE_BABE_0000_000D, // 1 RCX
            0xF00D_FACE_8000_0015, // 2 RDX
            0x1122_3344_5566_7788, // 3 RBX
            0,                     // 4 RSP
            0xAAAA_BBBB_CCCC_DDDD, // 5 RBP
            0x0000_0001_FEDC_BA98, // 6 RSI
            0x8000_0000_0000_0001, // 7 RDI
            0x0123_4567_89AB_CDEF, // 8 R8
            0xFFFF_FFFF_0000_0000, // 9 R9
            0x0000_0000_0000_0000, // 10 R10
            0x8000_0000_8000_0000, // 11 R11
            0x7FFF_FFFF_FFFF_FFFF, // 12 R12
            0xFFFF_FFFF_FFFF_FFFF, // 13 R13
            0x0000_0000_0000_0001, // 14 R14
            0x0000_0000_0000_0040, // 15 R15
        ];
        let all_flags = CF | ZF | SF | OF;

        // 1. RORX (real SHA-256 site +0x216e6e9: rorx r13d, esi, 16h) -> preserves ALL flags!
        for &fl in &[0x202u32, 0x202 | CF | ZF | SF | OF] {
            verify_against_emulator(&[0xC4, 0x63, 0x7B, 0xF0, 0xEE, 0x16], base_gpr, fl, all_flags);
            // 64-bit rorx rcx, rcx, 7
            verify_against_emulator(&[0xC4, 0xE3, 0xFB, 0xF0, 0xC9, 0x07], base_gpr, fl, all_flags);
        }

        // 2. ANDN (real SHA-256 site +0x216e6b1: andn r13d, edx, ebx + aliasing dst==src2 & dst==src1==src2)
        verify_against_emulator(&[0xC4, 0x62, 0x68, 0xF2, 0xEB], base_gpr, 0x202 | CF | OF, all_flags);
        verify_against_emulator(&[0xC4, 0xE2, 0x70, 0xF2, 0xD2], base_gpr, 0x202 | CF | OF, all_flags); // andn edx, ecx, edx (dst==src2)
        verify_against_emulator(&[0xC4, 0xE2, 0x68, 0xF2, 0xD2], base_gpr, 0x202 | CF | OF, all_flags); // andn edx, edx, edx (all equal -> 0)

        // 3. SHLX / SHRX / SARX (real sites: +0x5640f1b shlx ecx,edx,ecx; +0x4dac6a1 shlx rdi,rax,rdx; +0x564070a shlx rdx,rdx,rax)
        for &fl in &[0x202u32, 0x202 | CF | ZF | SF | OF] {
            verify_against_emulator(&[0xC4, 0xE2, 0x71, 0xF7, 0xCA], base_gpr, fl, all_flags); // shlx ecx, edx, ecx
            verify_against_emulator(&[0xC4, 0xE2, 0xE9, 0xF7, 0xF8], base_gpr, fl, all_flags); // shlx rdi, rax, rdx
            verify_against_emulator(&[0xC4, 0xE2, 0xF9, 0xF7, 0xD2], base_gpr, fl, all_flags); // shlx rdx, rdx, rax
            verify_against_emulator(&[0xC4, 0xE2, 0x7B, 0xF7, 0xC1], base_gpr, fl, all_flags); // shrx eax, ecx, eax (src==rcx, dst==cnt!)
            verify_against_emulator(&[0xC4, 0xE2, 0xFA, 0xF7, 0xFA], base_gpr, fl, all_flags); // sarx rdi, rdx, rax
        }

        // 4. BZHI (real site +0x5640e84: bzhi edi, edi, edx) across n=0, 1, 31, 32, 63, 64, 255, 256!
        for &idx_val in &[0u64, 1, 15, 31, 32, 63, 64, 255, 0x100, 0x105] {
            let mut g = base_gpr;
            g[2] = idx_val;
            verify_against_emulator(&[0xC4, 0xE2, 0x68, 0xF5, 0xFF], g, 0x202 | CF | OF, all_flags); // bzhi edi, edi, edx
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF5, 0xFF], g, 0x202 | CF | OF, all_flags); // bzhi rdi, rdi, rdx
        }

        // 5. BLSI (real site +0x7b8f: blsi rdx, rcx) + BLSR + BLSMSK on zero, 1, MSB, mixed
        for &v in &[0u64, 1, 0x18, 0x8000_0000, 0x8000_0000_0000_0000, u64::MAX] {
            let mut g = base_gpr;
            g[1] = v;
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF3, 0xD9], g, 0x202 | CF | OF, all_flags); // blsi rdx, rcx
            verify_against_emulator(&[0xC4, 0xE2, 0x68, 0xF3, 0xD9], g, 0x202 | CF | OF, all_flags); // blsi edx, ecx
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF3, 0xC9], g, 0x202 | CF | OF, all_flags); // blsr rdx, rcx
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF3, 0xD1], g, 0x202 | CF | OF, all_flags); // blsmsk rdx, rcx
        }

        // 6. LZCNT & TZCNT 5-byte (real site +0x7bd6: lzcnt rcx, rdx) on 0, 1, MSB, mixed
        for &v in &[0u64, 1, 0x80, 0x8000_0000, 0x8000_0000_0000_0000, u64::MAX] {
            let mut g = base_gpr;
            g[2] = v;
            verify_against_emulator(&[0xF3, 0x48, 0x0F, 0xBD, 0xCA], g, 0x202, CF | ZF); // lzcnt rcx, rdx
            verify_against_emulator(&[0xF3, 0x48, 0x0F, 0xBC, 0xCA], g, 0x202, CF | ZF); // tzcnt rcx, rdx
            verify_against_emulator(&[0xF3, 0x45, 0x0F, 0xBD, 0xC1], g, 0x202, CF | ZF); // lzcnt r8d, r9d
            verify_against_emulator(&[0xF3, 0x45, 0x0F, 0xBC, 0xC1], g, 0x202, CF | ZF); // tzcnt r8d, r9d
        }
    }
}