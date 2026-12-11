//! Layer 3: Static +-2 GiB near code-cave compiler for Intel Sandy Bridge.
//!
//! Covers at image load time (zero runtime race, strict W^X):
//! 1. Scalar BMI1/BMI2 & 5B+ LZCNT/TZCNT (`rorx`, `andn`, `shlx`, `shrx`, `sarx`,
//!    `bextr`, `bzhi`, `blsi`, `blsr`, `blsmsk`, `lzcnt`, `tzcnt`), including
//!    memory-source `shlx/shrx/sarx` and `bextr`, plus branch-safe peephole fusion
//!    of 4-byte `lzcnt r32, r32` + `xor r8/r32, 0x1F`.
//! 2. 256-bit AVX2 reg-reg instructions (`len >= 5`) lowered to exact native
//!    128-bit AVX1 pairs using `lea rsp` (zero RFLAGS clobber) and full 256-bit
//!    YMM scratch save/restore.
//! 3. FMA3 (`vfmadd`, `vfmsub`, `vfnmadd` 132/213/231, ps/pd/ss/sd, 128/256-bit,
//!    register and memory sources) lowered to native AVX1 `vmul` + `vadd`/`vsub`.

use iced_x86::{Code, Encoder, Instruction, MemoryOperand, Mnemonic, OpKind, Register};
use std::sync::OnceLock;

const REG_RCX: u8 = 1;
const REG_RSP: u8 = 4;

const GPR8_LO: [Register; 16] = [
    Register::AL, Register::CL, Register::DL, Register::BL,
    Register::SPL, Register::BPL, Register::SIL, Register::DIL,
    Register::R8L, Register::R9L, Register::R10L, Register::R11L,
    Register::R12L, Register::R13L, Register::R14L, Register::R15L,
];

const GPR32: [Register; 16] = [
    Register::EAX, Register::ECX, Register::EDX, Register::EBX,
    Register::ESP, Register::EBP, Register::ESI, Register::EDI,
    Register::R8D, Register::R9D, Register::R10D, Register::R11D,
    Register::R12D, Register::R13D, Register::R14D, Register::R15D,
];

const GPR64: [Register; 16] = [
    Register::RAX, Register::RCX, Register::RDX, Register::RBX,
    Register::RSP, Register::RBP, Register::RSI, Register::RDI,
    Register::R8, Register::R9, Register::R10, Register::R11,
    Register::R12, Register::R13, Register::R14, Register::R15,
];

const XMM: [Register; 16] = [
    Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
    Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
    Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
    Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
];

const YMM: [Register; 16] = [
    Register::YMM0, Register::YMM1, Register::YMM2, Register::YMM3,
    Register::YMM4, Register::YMM5, Register::YMM6, Register::YMM7,
    Register::YMM8, Register::YMM9, Register::YMM10, Register::YMM11,
    Register::YMM12, Register::YMM13, Register::YMM14, Register::YMM15,
];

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
pub struct MemOp {
    pub base: Register,
    pub index: Register,
    pub scale: u32,
    pub disp: i64,
    pub displ_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FmaOp {
    Madd,
    Msub,
    Nmadd,
    Nmsub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FmaOrder {
    O132,
    O213,
    O231,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FmaElem {
    Ps128,
    Ps256,
    Pd128,
    Pd256,
    Ss,
    Sd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FmaSrc {
    Reg(u8),
    Mem(MemOp),
    RipRel(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowerKind {
    // Scalar BMI1 / BMI2 / LZCNT / TZCNT
    Rorx { dst: u8, src: u8, imm: u8, w64: bool },
    Andn { dst: u8, src1: u8, src2: u8, w64: bool },
    AndnMem { dst: u8, src1: u8, mem: FmaSrc, w64: bool },
    Avx2BroadcastReg { kind: u8, dst: u8, src: u8, dst_w256: bool },
    Avx2PermPs { dst: u8, idx: u8, src: u8 },
    Avx2ShiftXmm { op: u8, dst: u8, src: u8, cnt: u8 },
    Avx2BinMem {
        rule: &'static str,
        mmmmm: u8,
        opcode: u8,
        dst: u8,
        src1: u8,
        src2: FmaSrc,
    },
    F16cPh2Ps {
        dst: u8,
        src: FmaSrc,
        w256: bool,
    },
    F16cPs2Ph {
        dst: u8,
        src: u8,
        w256: bool,
        imm8: u8,
    },
    Avx2PmovExt {
        op: u8,
        dst: u8,
        src: FmaSrc,
    },
    Avx2VarShift {
        op: u8,
        dst: u8,
        src: u8,
        cnt: u8,
        w256: bool,
    },
    MovbeLoad {
        dst: u8,
        mem: FmaSrc,
        w64: bool,
    },
    MovbeStore {
        mem: FmaSrc,
        src: u8,
        w64: bool,
    },
    Avx2BroadcastMem {
        kind: u8,
        dst: u8,
        mem: FmaSrc,
        dst_w256: bool,
    },
    Shift { ext: u8, dst: u8, src: u8, cnt: u8, w64: bool },
    ShiftMem { ext: u8, dst: u8, mem: MemOp, cnt: u8, w64: bool },
    Bextr { dst: u8, src: u8, ctrl: u8, w64: bool },
    BextrMem { dst: u8, mem: MemOp, ctrl: u8, w64: bool },
    Bzhi { dst: u8, src: u8, idx: u8, w64: bool },
    BzhiMem { dst: u8, mem: MemOp, idx: u8, w64: bool },
    Blsi { dst: u8, src: u8, w64: bool },
    Blsr { dst: u8, src: u8, w64: bool },
    Blsmsk { dst: u8, src: u8, w64: bool },
    Lzcnt { dst: u8, src: u8, w64: bool },
    Tzcnt { dst: u8, src: u8, w64: bool },
    LzcntXor1f { dst: u8, src: u8 },
    // 256-bit AVX2 -> exact native 128-bit AVX1
    Avx2Bin {
        rule: &'static str,
        mmmmm: u8,
        opcode: u8,
        dst: u8,
        src1: u8,
        src2: u8,
    },
    Avx2PermQ {
        dst: u8,
        src: u8,
        imm: u8,
    },
    Avx2UnaryImm {
        rule: &'static str,
        pp: u8,
        opcode: u8,
        dst: u8,
        src: u8,
        imm: u8,
    },
    Avx2ShiftImm {
        rule: &'static str,
        opcode: u8,
        ext: u8,
        dst: u8,
        src: u8,
        imm: u8,
    },
    // FMA3 -> native AVX1 (vmul + vadd/vsub)
    Fma3 {
        op: FmaOp,
        order: FmaOrder,
        elem: FmaElem,
        dst: u8,
        src1: u8,
        src2: FmaSrc,
    },
}

impl LowerKind {
    pub fn rule_name(self) -> &'static str {
        match self {
            LowerKind::Rorx { .. } => "cave:rorx",
            LowerKind::Andn { .. } => "cave:andn",
            LowerKind::AndnMem { .. } => "cave:andn[m]",
            LowerKind::Avx2BroadcastReg { .. } => "cave:vbroadcast[r]",
            LowerKind::Avx2PermPs { .. } => "cave:vpermps/d",
            LowerKind::Avx2ShiftXmm { .. } => "cave:vshift[xmm]",
            LowerKind::Avx2BinMem { rule, .. } => rule,
            LowerKind::F16cPh2Ps { .. } => "cave:vcvtph2ps",
            LowerKind::F16cPs2Ph { .. } => "cave:vcvtps2ph",
            LowerKind::Avx2PmovExt { .. } => "cave:vpmovsx/zx",
            LowerKind::Avx2VarShift { .. } => "cave:vshiftv",
            LowerKind::MovbeLoad { .. } => "cave:movbe[ld]",
            LowerKind::MovbeStore { .. } => "cave:movbe[st]",
            LowerKind::Avx2BroadcastMem { .. } => "cave:vbroadcast[m]",
            LowerKind::Shift { ext: 4, .. } => "cave:shlx",
            LowerKind::Shift { ext: 5, .. } => "cave:shrx",
            LowerKind::Shift { .. } => "cave:sarx",
            LowerKind::ShiftMem { ext: 4, .. } => "cave:shlx[m]",
            LowerKind::ShiftMem { ext: 5, .. } => "cave:shrx[m]",
            LowerKind::ShiftMem { .. } => "cave:sarx[m]",
            LowerKind::Bextr { .. } => "cave:bextr",
            LowerKind::BextrMem { .. } => "cave:bextr[m]",
            LowerKind::Bzhi { .. } => "cave:bzhi",
            LowerKind::BzhiMem { .. } => "cave:bzhi[m]",
            LowerKind::Blsi { .. } => "cave:blsi",
            LowerKind::Blsr { .. } => "cave:blsr",
            LowerKind::Blsmsk { .. } => "cave:blsmsk",
            LowerKind::Lzcnt { .. } => "cave:lzcnt",
            LowerKind::Tzcnt { .. } => "cave:tzcnt",
            LowerKind::LzcntXor1f { .. } => "cave:lzcnt+xor1f",
            LowerKind::Avx2Bin { rule, .. } => rule,
            LowerKind::Avx2PermQ { .. } => "cave:vpermq/pd",
            LowerKind::Avx2UnaryImm { rule, .. } => rule,
            LowerKind::Avx2ShiftImm { rule, .. } => rule,
            LowerKind::Fma3 { op, src2, .. } => match (op, src2) {
                (FmaOp::Madd, FmaSrc::Reg(_)) => "cave:vfmadd[r]",
                (FmaOp::Madd, FmaSrc::Mem(_) | FmaSrc::RipRel(_)) => "cave:vfmadd[m]",
                (FmaOp::Msub, FmaSrc::Reg(_)) => "cave:vfmsub[r]",
                (FmaOp::Msub, FmaSrc::Mem(_) | FmaSrc::RipRel(_)) => "cave:vfmsub[m]",
                (FmaOp::Nmadd, FmaSrc::Reg(_)) => "cave:vfnmadd[r]",
                (FmaOp::Nmadd, FmaSrc::Mem(_) | FmaSrc::RipRel(_)) => "cave:vfnmadd[m]",
                (FmaOp::Nmsub, FmaSrc::Reg(_)) => "cave:vfnmsub[r]",
                (FmaOp::Nmsub, FmaSrc::Mem(_) | FmaSrc::RipRel(_)) => "cave:vfnmsub[m]",
            },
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

fn vec_num_size(reg: Register) -> Option<(u8, usize)> {
    let sz = reg.size();
    if sz != 16 && sz != 32 {
        return None;
    }
    let num = reg.number() as u8;
    if num < 16 { Some((num, sz)) } else { None }
}

fn ymm_num(reg: Register) -> Option<u8> {
    let (num, sz) = vec_num_size(reg)?;
    (sz == 32).then_some(num)
}

fn extract_safe_mem(instr: &Instruction) -> Option<MemOp> {
    if instr.segment_prefix() != Register::None {
        return None;
    }
    let base = instr.memory_base();
    let index = instr.memory_index();
    if base == Register::None
        || base == Register::RSP
        || base == Register::RIP
        || index == Register::RSP
    {
        return None;
    }
    let disp = instr.memory_displacement64() as i64;
    if i32::try_from(disp).is_err() {
        return None;
    }
    Some(MemOp {
        base,
        index,
        scale: instr.memory_index_scale(),
        disp,
        displ_size: instr.memory_displ_size(),
    })
}

fn extract_safe_or_rsp_mem(instr: &Instruction, max_stack_adj: i64) -> Option<MemOp> {
    if instr.segment_prefix() != Register::None {
        return None;
    }
    let base = instr.memory_base();
    let index = instr.memory_index();
    if base == Register::RSP {
        if index != Register::None && (index == Register::RSP || index.size() != 8) {
            return None;
        }
        let disp = instr.memory_displacement64() as i64;
        let adj = disp.checked_add(max_stack_adj)?;
        if i32::try_from(disp).is_ok() && i32::try_from(adj).is_ok() {
            return Some(MemOp {
                base: Register::RSP,
                index,
                scale: instr.memory_index_scale(),
                disp,
                displ_size: if (-128..=127).contains(&disp) { 1 } else { 8 },
            });
        }
        return None;
    }
    extract_safe_mem(instr)
}

fn extract_fma_mem(instr: &Instruction, max_stack_adj: i64) -> Option<FmaSrc> {
    if instr.segment_prefix() != Register::None {
        return None;
    }
    if instr.is_ip_rel_memory_operand() {
        return Some(FmaSrc::RipRel(instr.ip_rel_memory_address()));
    }
    extract_safe_or_rsp_mem(instr, max_stack_adj).map(FmaSrc::Mem)
}

fn mem_to_operand(mem: MemOp) -> MemoryOperand {
    MemoryOperand::new(
        mem.base,
        mem.index,
        mem.scale,
        mem.disp,
        mem.displ_size,
        false,
        Register::None,
    )
}

fn try_encode_load_mem(dst: u8, mem: MemOp, w64: bool) -> Option<Vec<u8>> {
    let dst_reg = if w64 { GPR64[dst as usize] } else { GPR32[dst as usize] };
    let code = if w64 { Code::Mov_r64_rm64 } else { Code::Mov_r32_rm32 };
    let insn = Instruction::with2(code, dst_reg, mem_to_operand(mem)).ok()?;
    let mut enc = Encoder::new(64);
    enc.encode(&insn, 0).ok()?;
    Some(enc.take_buffer())
}

fn encode_iced(buf: &mut Vec<u8>, insn: Instruction) -> Option<()> {
    let mut enc = Encoder::new(64);
    enc.encode(&insn, 0).ok()?;
    buf.extend_from_slice(&enc.take_buffer());
    Some(())
}

fn fma_reg(elem: FmaElem, idx: u8) -> Register {
    match elem {
        FmaElem::Ps256 | FmaElem::Pd256 => YMM[idx as usize],
        _ => XMM[idx as usize],
    }
}

fn fma_is_scalar(elem: FmaElem) -> bool {
    matches!(elem, FmaElem::Ss | FmaElem::Sd)
}

fn fma_codes(elem: FmaElem) -> (Code, Code, Code) {
    match elem {
        FmaElem::Ps128 => (
            Code::VEX_Vmulps_xmm_xmm_xmmm128,
            Code::VEX_Vaddps_xmm_xmm_xmmm128,
            Code::VEX_Vsubps_xmm_xmm_xmmm128,
        ),
        FmaElem::Ps256 => (
            Code::VEX_Vmulps_ymm_ymm_ymmm256,
            Code::VEX_Vaddps_ymm_ymm_ymmm256,
            Code::VEX_Vsubps_ymm_ymm_ymmm256,
        ),
        FmaElem::Pd128 => (
            Code::VEX_Vmulpd_xmm_xmm_xmmm128,
            Code::VEX_Vaddpd_xmm_xmm_xmmm128,
            Code::VEX_Vsubpd_xmm_xmm_xmmm128,
        ),
        FmaElem::Pd256 => (
            Code::VEX_Vmulpd_ymm_ymm_ymmm256,
            Code::VEX_Vaddpd_ymm_ymm_ymmm256,
            Code::VEX_Vsubpd_ymm_ymm_ymmm256,
        ),
        FmaElem::Ss => (
            Code::VEX_Vmulss_xmm_xmm_xmmm32,
            Code::VEX_Vaddss_xmm_xmm_xmmm32,
            Code::VEX_Vsubss_xmm_xmm_xmmm32,
        ),
        FmaElem::Sd => (
            Code::VEX_Vmulsd_xmm_xmm_xmmm64,
            Code::VEX_Vaddsd_xmm_xmm_xmmm64,
            Code::VEX_Vsubsd_xmm_xmm_xmmm64,
        ),
    }
}

fn try_emit_fma3_body(
    op: FmaOp,
    order: FmaOrder,
    elem: FmaElem,
    dst: u8,
    src1: u8,
    src2: FmaSrc,
    buf: &mut Vec<u8>,
) -> Option<()> {
    let (mul_c, add_c, sub_c) = fma_codes(elem);
    let r_dst = fma_reg(elem, dst);
    let r_s1 = fma_reg(elem, src1);
    let scalar = fma_is_scalar(elem);
    let mov_s = if elem == FmaElem::Sd {
        Code::VEX_Vmovsd_xmm_xmm_xmm
    } else {
        Code::VEX_Vmovss_xmm_xmm_xmm
    };

    let need_t2 = matches!(
        (op, order, src2),
        (FmaOp::Nmadd, FmaOrder::O213, FmaSrc::Mem(_) | FmaSrc::RipRel(_))
    ) || matches!(op, FmaOp::Nmsub);
    let stack_adj: i64 = if need_t2 { 64 } else { 32 };
    let s2_avoid = match src2 {
        FmaSrc::Reg(r) => r,
        FmaSrc::Mem(_) | FmaSrc::RipRel(_) => dst,
    };
    let t1 = pick_ymm_scratch(&[dst, src1, s2_avoid]);
    let r_t1 = fma_reg(elem, t1);

    let t2 = if need_t2 {
        pick_ymm_scratch(&[dst, src1, s2_avoid, t1])
    } else {
        0
    };
    let r_t2 = fma_reg(elem, t2);

    if need_t2 {
        emit_lea_rsp(buf, -64);
        emit_vmovdqu_ymm_rsp(buf, t1, 0, false);
        emit_vmovdqu_ymm_rsp(buf, t2, 32, false);
    } else {
        emit_lea_rsp(buf, -32);
        emit_vmovdqu_ymm_rsp(buf, t1, 0, false);
    }

    let rax_mem = mem_to_operand(MemOp {
        base: Register::RAX,
        index: Register::None,
        scale: 1,
        disp: 0,
        displ_size: 0,
    });
    let emit_op3 = |buf: &mut Vec<u8>, code: Code, d: Register, a: Register, b: FmaSrc| -> Option<()> {
        match b {
            FmaSrc::Reg(r) => encode_iced(buf, Instruction::with3(code, d, a, fma_reg(elem, r)).ok()?),
            FmaSrc::Mem(mut m) => {
                if m.base == Register::RSP {
                    m.disp += stack_adj;
                    m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                }
                encode_iced(buf, Instruction::with3(code, d, a, mem_to_operand(m)).ok()?)
            }
            FmaSrc::RipRel(addr) => {
                emit_push(buf, 0);
                buf.extend_from_slice(&[0x48, 0xB8]);
                buf.extend_from_slice(&addr.to_le_bytes());
                let res = encode_iced(buf, Instruction::with3(code, d, a, rax_mem).ok()?);
                emit_pop(buf, 0);
                res
            }
        }
    };

    match (op, order) {
        (FmaOp::Madd, FmaOrder::O132) => {
            emit_op3(buf, mul_c, r_t1, r_dst, src2)?;
            encode_iced(buf, Instruction::with3(add_c, r_dst, r_t1, r_s1).ok()?)?;
        }
        (FmaOp::Madd, FmaOrder::O213) => {
            encode_iced(buf, Instruction::with3(mul_c, r_t1, r_dst, r_s1).ok()?)?;
            emit_op3(buf, add_c, r_dst, r_t1, src2)?;
        }
        (FmaOp::Madd, FmaOrder::O231) => {
            emit_op3(buf, mul_c, r_t1, r_s1, src2)?;
            encode_iced(buf, Instruction::with3(add_c, r_dst, r_dst, r_t1).ok()?)?;
        }
        (FmaOp::Msub, FmaOrder::O132) => {
            emit_op3(buf, mul_c, r_t1, r_dst, src2)?;
            encode_iced(buf, Instruction::with3(sub_c, r_dst, r_t1, r_s1).ok()?)?;
        }
        (FmaOp::Msub, FmaOrder::O213) => {
            encode_iced(buf, Instruction::with3(mul_c, r_t1, r_dst, r_s1).ok()?)?;
            emit_op3(buf, sub_c, r_dst, r_t1, src2)?;
        }
        (FmaOp::Msub, FmaOrder::O231) => {
            emit_op3(buf, mul_c, r_t1, r_s1, src2)?;
            if scalar {
                encode_iced(buf, Instruction::with3(mov_s, r_t1, r_dst, r_t1).ok()?)?;
            }
            encode_iced(buf, Instruction::with3(sub_c, r_dst, r_t1, r_dst).ok()?)?;
        }
        (FmaOp::Nmadd, FmaOrder::O132) => {
            emit_op3(buf, mul_c, r_t1, r_dst, src2)?;
            if scalar {
                encode_iced(buf, Instruction::with3(sub_c, r_t1, r_s1, r_t1).ok()?)?;
                encode_iced(buf, Instruction::with3(mov_s, r_dst, r_dst, r_t1).ok()?)?;
            } else {
                encode_iced(buf, Instruction::with3(sub_c, r_dst, r_s1, r_t1).ok()?)?;
            }
        }
        (FmaOp::Nmadd, FmaOrder::O231) => {
            emit_op3(buf, mul_c, r_t1, r_s1, src2)?;
            encode_iced(buf, Instruction::with3(sub_c, r_dst, r_dst, r_t1).ok()?)?;
        }
        (FmaOp::Nmadd, FmaOrder::O213) => {
            let ld_code = match elem {
                FmaElem::Ps128 | FmaElem::Pd128 => Code::VEX_Vmovups_xmm_xmmm128,
                FmaElem::Ps256 | FmaElem::Pd256 => Code::VEX_Vmovups_ymm_ymmm256,
                FmaElem::Ss => Code::VEX_Vmovss_xmm_m32,
                FmaElem::Sd => Code::VEX_Vmovsd_xmm_m64,
            };
            let r_c = match src2 {
                FmaSrc::Reg(r) => fma_reg(elem, r),
                FmaSrc::Mem(mut m) => {
                    if m.base == Register::RSP {
                        m.disp += stack_adj;
                        m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                    }
                    encode_iced(buf, Instruction::with2(ld_code, r_t2, mem_to_operand(m)).ok()?)?;
                    r_t2
                }
                FmaSrc::RipRel(addr) => {
                    emit_push(buf, 0);
                    buf.extend_from_slice(&[0x48, 0xB8]);
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let res = encode_iced(buf, Instruction::with2(ld_code, r_t2, rax_mem).ok()?);
                    emit_pop(buf, 0);
                    res?;
                    r_t2
                }
            };
            encode_iced(buf, Instruction::with3(mul_c, r_t1, r_dst, r_s1).ok()?)?;
            if scalar {
                encode_iced(buf, Instruction::with3(sub_c, r_t1, r_c, r_t1).ok()?)?;
                encode_iced(buf, Instruction::with3(mov_s, r_dst, r_dst, r_t1).ok()?)?;
            } else {
                encode_iced(buf, Instruction::with3(sub_c, r_dst, r_c, r_t1).ok()?)?;
            }
        }
        (FmaOp::Nmsub, FmaOrder::O132) => {
            emit_op3(buf, mul_c, r_t1, r_dst, src2)?;
            encode_iced(buf, Instruction::with3(add_c, r_t1, r_t1, r_s1).ok()?)?;
            encode_iced(buf, Instruction::with3(Code::VEX_Vxorps_ymm_ymm_ymmm256, YMM[t2 as usize], YMM[t2 as usize], YMM[t2 as usize]).ok()?)?;
            if scalar {
                encode_iced(buf, Instruction::with3(sub_c, r_t1, r_t2, r_t1).ok()?)?;
                encode_iced(buf, Instruction::with3(mov_s, r_dst, r_dst, r_t1).ok()?)?;
            } else {
                encode_iced(buf, Instruction::with3(sub_c, r_dst, r_t2, r_t1).ok()?)?;
            }
        }
        (FmaOp::Nmsub, FmaOrder::O213) => {
            encode_iced(buf, Instruction::with3(mul_c, r_t1, r_dst, r_s1).ok()?)?;
            emit_op3(buf, add_c, r_t1, r_t1, src2)?;
            encode_iced(buf, Instruction::with3(Code::VEX_Vxorps_ymm_ymm_ymmm256, YMM[t2 as usize], YMM[t2 as usize], YMM[t2 as usize]).ok()?)?;
            if scalar {
                encode_iced(buf, Instruction::with3(sub_c, r_t1, r_t2, r_t1).ok()?)?;
                encode_iced(buf, Instruction::with3(mov_s, r_dst, r_dst, r_t1).ok()?)?;
            } else {
                encode_iced(buf, Instruction::with3(sub_c, r_dst, r_t2, r_t1).ok()?)?;
            }
        }
        (FmaOp::Nmsub, FmaOrder::O231) => {
            emit_op3(buf, mul_c, r_t1, r_s1, src2)?;
            encode_iced(buf, Instruction::with3(add_c, r_t1, r_t1, r_dst).ok()?)?;
            encode_iced(buf, Instruction::with3(Code::VEX_Vxorps_ymm_ymm_ymmm256, YMM[t2 as usize], YMM[t2 as usize], YMM[t2 as usize]).ok()?)?;
            if scalar {
                encode_iced(buf, Instruction::with3(sub_c, r_t1, r_t2, r_t1).ok()?)?;
                encode_iced(buf, Instruction::with3(mov_s, r_dst, r_dst, r_t1).ok()?)?;
            } else {
                encode_iced(buf, Instruction::with3(sub_c, r_dst, r_t2, r_t1).ok()?)?;
            }
        }
    }

    if need_t2 {
        emit_vmovdqu_ymm_rsp(buf, t1, 0, true);
        emit_vmovdqu_ymm_rsp(buf, t2, 32, true);
        emit_lea_rsp(buf, 64);
    } else {
        emit_vmovdqu_ymm_rsp(buf, t1, 0, true);
        emit_lea_rsp(buf, 32);
    }
    Some(())
}

fn classify_fma3(instr: &Instruction) -> Option<LowerKind> {
    let (op, order, is_double, is_scalar) = match instr.mnemonic() {
        Mnemonic::Vfmadd132ps => (FmaOp::Madd, FmaOrder::O132, false, false),
        Mnemonic::Vfmadd213ps => (FmaOp::Madd, FmaOrder::O213, false, false),
        Mnemonic::Vfmadd231ps => (FmaOp::Madd, FmaOrder::O231, false, false),
        Mnemonic::Vfmadd132pd => (FmaOp::Madd, FmaOrder::O132, true, false),
        Mnemonic::Vfmadd213pd => (FmaOp::Madd, FmaOrder::O213, true, false),
        Mnemonic::Vfmadd231pd => (FmaOp::Madd, FmaOrder::O231, true, false),
        Mnemonic::Vfmadd132ss => (FmaOp::Madd, FmaOrder::O132, false, true),
        Mnemonic::Vfmadd213ss => (FmaOp::Madd, FmaOrder::O213, false, true),
        Mnemonic::Vfmadd231ss => (FmaOp::Madd, FmaOrder::O231, false, true),
        Mnemonic::Vfmadd132sd => (FmaOp::Madd, FmaOrder::O132, true, true),
        Mnemonic::Vfmadd213sd => (FmaOp::Madd, FmaOrder::O213, true, true),
        Mnemonic::Vfmadd231sd => (FmaOp::Madd, FmaOrder::O231, true, true),
        Mnemonic::Vfmsub132ps => (FmaOp::Msub, FmaOrder::O132, false, false),
        Mnemonic::Vfmsub213ps => (FmaOp::Msub, FmaOrder::O213, false, false),
        Mnemonic::Vfmsub231ps => (FmaOp::Msub, FmaOrder::O231, false, false),
        Mnemonic::Vfmsub132pd => (FmaOp::Msub, FmaOrder::O132, true, false),
        Mnemonic::Vfmsub213pd => (FmaOp::Msub, FmaOrder::O213, true, false),
        Mnemonic::Vfmsub231pd => (FmaOp::Msub, FmaOrder::O231, true, false),
        Mnemonic::Vfmsub132ss => (FmaOp::Msub, FmaOrder::O132, false, true),
        Mnemonic::Vfmsub213ss => (FmaOp::Msub, FmaOrder::O213, false, true),
        Mnemonic::Vfmsub231ss => (FmaOp::Msub, FmaOrder::O231, false, true),
        Mnemonic::Vfmsub132sd => (FmaOp::Msub, FmaOrder::O132, true, true),
        Mnemonic::Vfmsub213sd => (FmaOp::Msub, FmaOrder::O213, true, true),
        Mnemonic::Vfmsub231sd => (FmaOp::Msub, FmaOrder::O231, true, true),
        Mnemonic::Vfnmadd132ps => (FmaOp::Nmadd, FmaOrder::O132, false, false),
        Mnemonic::Vfnmadd213ps => (FmaOp::Nmadd, FmaOrder::O213, false, false),
        Mnemonic::Vfnmadd231ps => (FmaOp::Nmadd, FmaOrder::O231, false, false),
        Mnemonic::Vfnmadd132pd => (FmaOp::Nmadd, FmaOrder::O132, true, false),
        Mnemonic::Vfnmadd213pd => (FmaOp::Nmadd, FmaOrder::O213, true, false),
        Mnemonic::Vfnmadd231pd => (FmaOp::Nmadd, FmaOrder::O231, true, false),
        Mnemonic::Vfnmadd132ss => (FmaOp::Nmadd, FmaOrder::O132, false, true),
        Mnemonic::Vfnmadd213ss => (FmaOp::Nmadd, FmaOrder::O213, false, true),
        Mnemonic::Vfnmadd231ss => (FmaOp::Nmadd, FmaOrder::O231, false, true),
        Mnemonic::Vfnmadd132sd => (FmaOp::Nmadd, FmaOrder::O132, true, true),
        Mnemonic::Vfnmadd213sd => (FmaOp::Nmadd, FmaOrder::O213, true, true),
        Mnemonic::Vfnmadd231sd => (FmaOp::Nmadd, FmaOrder::O231, true, true),
        Mnemonic::Vfnmsub132ps => (FmaOp::Nmsub, FmaOrder::O132, false, false),
        Mnemonic::Vfnmsub213ps => (FmaOp::Nmsub, FmaOrder::O213, false, false),
        Mnemonic::Vfnmsub231ps => (FmaOp::Nmsub, FmaOrder::O231, false, false),
        Mnemonic::Vfnmsub132pd => (FmaOp::Nmsub, FmaOrder::O132, true, false),
        Mnemonic::Vfnmsub213pd => (FmaOp::Nmsub, FmaOrder::O213, true, false),
        Mnemonic::Vfnmsub231pd => (FmaOp::Nmsub, FmaOrder::O231, true, false),
        Mnemonic::Vfnmsub132ss => (FmaOp::Nmsub, FmaOrder::O132, false, true),
        Mnemonic::Vfnmsub213ss => (FmaOp::Nmsub, FmaOrder::O213, false, true),
        Mnemonic::Vfnmsub231ss => (FmaOp::Nmsub, FmaOrder::O231, false, true),
        Mnemonic::Vfnmsub132sd => (FmaOp::Nmsub, FmaOrder::O132, true, true),
        Mnemonic::Vfnmsub213sd => (FmaOp::Nmsub, FmaOrder::O213, true, true),
        Mnemonic::Vfnmsub231sd => (FmaOp::Nmsub, FmaOrder::O231, true, true),
        _ => return None,
    };

    if instr.op0_kind() != OpKind::Register || instr.op1_kind() != OpKind::Register {
        return None;
    }
    let (dst, sz0) = vec_num_size(instr.op0_register())?;
    let (src1, sz1) = vec_num_size(instr.op1_register())?;
    if sz0 != sz1 || (is_scalar && sz0 != 16) {
        return None;
    }
    let elem = match (is_scalar, is_double, sz0) {
        (true, false, 16) => FmaElem::Ss,
        (true, true, 16) => FmaElem::Sd,
        (false, false, 16) => FmaElem::Ps128,
        (false, false, 32) => FmaElem::Ps256,
        (false, true, 16) => FmaElem::Pd128,
        (false, true, 32) => FmaElem::Pd256,
        _ => return None,
    };

    let src2 = match instr.op2_kind() {
        OpKind::Register => {
            let (r2, sz2) = vec_num_size(instr.op2_register())?;
            if sz2 != sz0 {
                return None;
            }
            FmaSrc::Reg(r2)
        }
        OpKind::Memory => extract_fma_mem(instr, 64)?,
        _ => return None,
    };

    let mut check = Vec::with_capacity(48);
    try_emit_fma3_body(op, order, elem, dst, src1, src2, &mut check)?;
    Some(LowerKind::Fma3 {
        op,
        order,
        elem,
        dst,
        src1,
        src2,
    })
}

/// Checks if a 4-byte `lzcnt r32, r32` immediately followed by `xor r8/r32, 0x1F`
/// can be fused into a 6-7 byte code-cave jump (`bsr` + zero-guard + exact flags).
pub fn classify_lzcnt_xor1f(lzcnt_instr: &Instruction, next_instr: &Instruction) -> Option<LowerKind> {
    if lzcnt_instr.mnemonic() != Mnemonic::Lzcnt || lzcnt_instr.len() != 4 {
        return None;
    }
    if lzcnt_instr.op0_kind() != OpKind::Register || lzcnt_instr.op1_kind() != OpKind::Register {
        return None;
    }
    let (dst, w64) = gpr_info(lzcnt_instr.op0_register())?;
    let (src, w1) = gpr_info(lzcnt_instr.op1_register())?;
    if w64 || w1 {
        return None;
    }
    if next_instr.mnemonic() != Mnemonic::Xor || next_instr.op0_kind() != OpKind::Register {
        return None;
    }
    if !matches!(next_instr.op1_kind(), OpKind::Immediate8 | OpKind::Immediate8to32) {
        return None;
    }
    if next_instr.immediate(1) != 0x1F {
        return None;
    }
    let r0 = next_instr.op0_register();
    if r0 != GPR8_LO[dst as usize] && r0 != GPR32[dst as usize] {
        return None;
    }
    if lzcnt_instr.len() + next_instr.len() < 5 {
        return None;
    }
    Some(LowerKind::LzcntXor1f { dst, src })
}

fn avx2_lane_binary_spec(m: Mnemonic) -> Option<(&'static str, u8, u8)> {
    Some(match m {
        Mnemonic::Vpcmpeqb => ("cave:vpcmpeqb", 1, 0x74),
        Mnemonic::Vpcmpeqw => ("cave:vpcmpeqw", 1, 0x75),
        Mnemonic::Vpcmpeqd => ("cave:vpcmpeqd", 1, 0x76),
        Mnemonic::Vpcmpgtb => ("cave:vpcmpgtb", 1, 0x64),
        Mnemonic::Vpcmpgtw => ("cave:vpcmpgtw", 1, 0x65),
        Mnemonic::Vpcmpgtd => ("cave:vpcmpgtd", 1, 0x66),
        Mnemonic::Vpaddb => ("cave:vpaddb", 1, 0xFC),
        Mnemonic::Vpaddw => ("cave:vpaddw", 1, 0xFD),
        Mnemonic::Vpaddd => ("cave:vpaddd", 1, 0xFE),
        Mnemonic::Vpaddq => ("cave:vpaddq", 1, 0xD4),
        Mnemonic::Vpaddsb => ("cave:vpaddsb", 1, 0xEC),
        Mnemonic::Vpaddsw => ("cave:vpaddsw", 1, 0xED),
        Mnemonic::Vpaddusb => ("cave:vpaddusb", 1, 0xDC),
        Mnemonic::Vpaddusw => ("cave:vpaddusw", 1, 0xDD),
        Mnemonic::Vpsubb => ("cave:vpsubb", 1, 0xF8),
        Mnemonic::Vpsubw => ("cave:vpsubw", 1, 0xF9),
        Mnemonic::Vpsubd => ("cave:vpsubd", 1, 0xFA),
        Mnemonic::Vpsubq => ("cave:vpsubq", 1, 0xFB),
        Mnemonic::Vpsubsb => ("cave:vpsubsb", 1, 0xE8),
        Mnemonic::Vpsubsw => ("cave:vpsubsw", 1, 0xE9),
        Mnemonic::Vpsubusb => ("cave:vpsubusb", 1, 0xD8),
        Mnemonic::Vpsubusw => ("cave:vpsubusw", 1, 0xD9),
        Mnemonic::Vpacksswb => ("cave:vpacksswb", 1, 0x63),
        Mnemonic::Vpackuswb => ("cave:vpackuswb", 1, 0x67),
        Mnemonic::Vpackssdw => ("cave:vpackssdw", 1, 0x6B),
        Mnemonic::Vpunpcklbw => ("cave:vpunpcklbw", 1, 0x60),
        Mnemonic::Vpunpcklwd => ("cave:vpunpcklwd", 1, 0x61),
        Mnemonic::Vpunpckldq => ("cave:vpunpckldq", 1, 0x62),
        Mnemonic::Vpunpcklqdq => ("cave:vpunpcklqdq", 1, 0x6C),
        Mnemonic::Vpunpckhbw => ("cave:vpunpckhbw", 1, 0x68),
        Mnemonic::Vpunpckhwd => ("cave:vpunpckhwd", 1, 0x69),
        Mnemonic::Vpunpckhdq => ("cave:vpunpckhdq", 1, 0x6A),
        Mnemonic::Vpunpckhqdq => ("cave:vpunpckhqdq", 1, 0x6D),
        Mnemonic::Vpminub => ("cave:vpminub", 1, 0xDA),
        Mnemonic::Vpminsw => ("cave:vpminsw", 1, 0xEA),
        Mnemonic::Vpmaxub => ("cave:vpmaxub", 1, 0xDE),
        Mnemonic::Vpmaxsw => ("cave:vpmaxsw", 1, 0xEE),
        Mnemonic::Vpmullw => ("cave:vpmullw", 1, 0xD5),
        Mnemonic::Vpmulhw => ("cave:vpmulhw", 1, 0xE5),
        Mnemonic::Vpmulhuw => ("cave:vpmulhuw", 1, 0xE4),
        Mnemonic::Vpmuludq => ("cave:vpmuludq", 1, 0xF4),
        Mnemonic::Vpavgb => ("cave:vpavgb", 1, 0xE0),
        Mnemonic::Vpavgw => ("cave:vpavgw", 1, 0xE3),
        Mnemonic::Vpsadbw => ("cave:vpsadbw", 1, 0xF6),
        Mnemonic::Vpmaddwd => ("cave:vpmaddwd", 1, 0xF5),
        Mnemonic::Vpshufb => ("cave:vpshufb", 2, 0x00),
        Mnemonic::Vpmaddubsw => ("cave:vpmaddubsw", 2, 0x04),
        Mnemonic::Vpmulhrsw => ("cave:vpmulhrsw", 2, 0x0B),
        Mnemonic::Vpmuldq => ("cave:vpmuldq", 2, 0x28),
        Mnemonic::Vpcmpeqq => ("cave:vpcmpeqq", 2, 0x29),
        Mnemonic::Vpackusdw => ("cave:vpackusdw", 2, 0x2B),
        Mnemonic::Vpcmpgtq => ("cave:vpcmpgtq", 2, 0x37),
        Mnemonic::Vpminsb => ("cave:vpminsb", 2, 0x38),
        Mnemonic::Vpminsd => ("cave:vpminsd", 2, 0x39),
        Mnemonic::Vpminuw => ("cave:vpminuw", 2, 0x3A),
        Mnemonic::Vpminud => ("cave:vpminud", 2, 0x3B),
        Mnemonic::Vpmaxsb => ("cave:vpmaxsb", 2, 0x3C),
        Mnemonic::Vpmaxsd => ("cave:vpmaxsd", 2, 0x3D),
        Mnemonic::Vpmaxuw => ("cave:vpmaxuw", 2, 0x3E),
        Mnemonic::Vpmaxud => ("cave:vpmaxud", 2, 0x3F),
        Mnemonic::Vpmulld => ("cave:vpmulld", 2, 0x40),
        _ => return None,
    })
}

fn avx2_lane_binary_spec_ext(m: Mnemonic) -> Option<(&'static str, u8, u8)> {
    if let Some(s) = avx2_lane_binary_spec(m) {
        return Some(s);
    }
    Some(match m {
        Mnemonic::Vpunpcklbw => ("cave:vpunpcklbw", 1, 0x60),
        Mnemonic::Vpunpcklwd => ("cave:vpunpcklwd", 1, 0x61),
        Mnemonic::Vpunpckldq => ("cave:vpunpckldq", 1, 0x62),
        Mnemonic::Vpacksswb => ("cave:vpacksswb", 1, 0x63),
        Mnemonic::Vpackuswb => ("cave:vpackuswb", 1, 0x67),
        Mnemonic::Vpunpckhbw => ("cave:vpunpckhbw", 1, 0x68),
        Mnemonic::Vpunpckhwd => ("cave:vpunpckhwd", 1, 0x69),
        Mnemonic::Vpunpckhdq => ("cave:vpunpckhdq", 1, 0x6A),
        Mnemonic::Vpackssdw => ("cave:vpackssdw", 1, 0x6B),
        Mnemonic::Vpunpcklqdq => ("cave:vpunpcklqdq", 1, 0x6C),
        Mnemonic::Vpunpckhqdq => ("cave:vpunpckhqdq", 1, 0x6D),
        Mnemonic::Vpmullw => ("cave:vpmullw", 1, 0xD5),
        Mnemonic::Vpminub => ("cave:vpminub", 1, 0xDA),
        Mnemonic::Vpmaxub => ("cave:vpmaxub", 1, 0xDE),
        Mnemonic::Vpavgb => ("cave:vpavgb", 1, 0xE0),
        Mnemonic::Vpavgw => ("cave:vpavgw", 1, 0xE3),
        Mnemonic::Vpmulhuw => ("cave:vpmulhuw", 1, 0xE4),
        Mnemonic::Vpmulhw => ("cave:vpmulhw", 1, 0xE5),
        Mnemonic::Vpminsw => ("cave:vpminsw", 1, 0xEA),
        Mnemonic::Vpmaxsw => ("cave:vpmaxsw", 1, 0xEE),
        Mnemonic::Vpmuludq => ("cave:vpmuludq", 1, 0xF4),
        Mnemonic::Vpmaddwd => ("cave:vpmaddwd", 1, 0xF5),
        Mnemonic::Vpsadbw => ("cave:vpsadbw", 1, 0xF6),
        Mnemonic::Vpshufb => ("cave:vpshufb", 2, 0x00),
        Mnemonic::Vphaddw => ("cave:vphaddw", 2, 0x01),
        Mnemonic::Vphaddd => ("cave:vphaddd", 2, 0x02),
        Mnemonic::Vphaddsw => ("cave:vphaddsw", 2, 0x03),
        Mnemonic::Vpmaddubsw => ("cave:vpmaddubsw", 2, 0x04),
        Mnemonic::Vphsubw => ("cave:vphsubw", 2, 0x05),
        Mnemonic::Vphsubd => ("cave:vphsubd", 2, 0x06),
        Mnemonic::Vphsubsw => ("cave:vphsubsw", 2, 0x07),
        Mnemonic::Vpsignb => ("cave:vpsignb", 2, 0x08),
        Mnemonic::Vpsignw => ("cave:vpsignw", 2, 0x09),
        Mnemonic::Vpsignd => ("cave:vpsignd", 2, 0x0A),
        Mnemonic::Vpmulhrsw => ("cave:vpmulhrsw", 2, 0x0B),
        Mnemonic::Vpmuldq => ("cave:vpmuldq", 2, 0x28),
        Mnemonic::Vpcmpeqq => ("cave:vpcmpeqq", 2, 0x29),
        Mnemonic::Vpackusdw => ("cave:vpackusdw", 2, 0x2B),
        Mnemonic::Vpcmpgtq => ("cave:vpcmpgtq", 2, 0x37),
        Mnemonic::Vpminsb => ("cave:vpminsb", 2, 0x38),
        Mnemonic::Vpminsd => ("cave:vpminsd", 2, 0x39),
        Mnemonic::Vpminuw => ("cave:vpminuw", 2, 0x3A),
        Mnemonic::Vpminud => ("cave:vpminud", 2, 0x3B),
        Mnemonic::Vpmaxsb => ("cave:vpmaxsb", 2, 0x3C),
        Mnemonic::Vpmaxsd => ("cave:vpmaxsd", 2, 0x3D),
        Mnemonic::Vpmaxuw => ("cave:vpmaxuw", 2, 0x3E),
        Mnemonic::Vpmaxud => ("cave:vpmaxud", 2, 0x3F),
        Mnemonic::Vpmulld => ("cave:vpmulld", 2, 0x40),
        _ => return None,
    })
}

/// Classifies 4-byte `lzcnt`/`tzcnt r32, r32` eligible for branch-safe 2-insn fusion.
pub fn classify_lzcnt_tzcnt_4b(instr: &Instruction) -> Option<LowerKind> {
    if instr.len() != 4
        || instr.op0_kind() != OpKind::Register
        || instr.op1_kind() != OpKind::Register
    {
        return None;
    }
    let (dst, w64) = gpr_info(instr.op0_register())?;
    let (src, w1) = gpr_info(instr.op1_register())?;
    if w64 != w1 {
        return None;
    }
    match instr.mnemonic() {
        Mnemonic::Lzcnt => Some(LowerKind::Lzcnt { dst, src, w64 }),
        Mnemonic::Tzcnt => Some(LowerKind::Tzcnt { dst, src, w64 }),
        _ => None,
    }
}

/// Classifies 4-byte 256-bit AVX2 instructions eligible for branch-safe 2-insn fusion.
pub fn classify_lower_4b(instr: &Instruction) -> Option<LowerKind> {
    if instr.len() != 4
        || instr.op0_kind() != OpKind::Register
        || instr.op1_kind() != OpKind::Register
        || instr.op2_kind() != OpKind::Register
    {
        return None;
    }
    let dst = ymm_num(instr.op0_register())?;
    let src1 = ymm_num(instr.op1_register())?;
    let src2 = ymm_num(instr.op2_register())?;
    let (rule, mmmmm, opcode) = avx2_lane_binary_spec_ext(instr.mnemonic())?;
    Some(LowerKind::Avx2Bin {
        rule,
        mmmmm,
        opcode,
        dst,
        src1,
        src2,
    })
}

/// Classifies whether `instr` can be safely lowered to a Layer 3 code-cave stub.
pub fn classify_lower(instr: &Instruction) -> Option<LowerKind> {
    if instr.len() < 5 {
        return None;
    }
    if let Some(fma) = classify_fma3(instr) {
        return Some(fma);
    }

    let m = instr.mnemonic();
    match m {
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
            return Some(LowerKind::Rorx {
                dst,
                src,
                imm: instr.immediate8() & mask,
                w64,
            });
        }
        Mnemonic::Andn => {
            if instr.op0_kind() != OpKind::Register || instr.op1_kind() != OpKind::Register {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (src1, w1) = gpr_info(instr.op1_register())?;
            if w64 != w1 {
                return None;
            }
            match instr.op2_kind() {
                OpKind::Register => {
                    let (src2, w2) = gpr_info(instr.op2_register())?;
                    if w64 != w2 {
                        return None;
                    }
                    return Some(LowerKind::Andn { dst, src1, src2, w64 });
                }
                OpKind::Memory => {
                    let mem = extract_fma_mem(instr, 8)?;
                    if let FmaSrc::Mem(mut m) = mem {
                        if m.base == Register::RSP {
                            m.disp += 8;
                            m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                        }
                        try_encode_load_mem(0, m, w64)?;
                    }
                    return Some(LowerKind::AndnMem { dst, src1, mem, w64 });
                }
                _ => return None,
            }
        }
        Mnemonic::Vbroadcastss
        | Mnemonic::Vbroadcastsd
        | Mnemonic::Vpbroadcastb
        | Mnemonic::Vpbroadcastw
        | Mnemonic::Vpbroadcastd
        | Mnemonic::Vpbroadcastq => {
            if instr.op0_kind() == OpKind::Register && instr.op1_kind() == OpKind::Register {
                let (dst, dst_sz) = vec_num_size(instr.op0_register())?;
                let (src, src_sz) = vec_num_size(instr.op1_register())?;
                if src_sz != 16 || (dst_sz != 16 && dst_sz != 32) {
                    return None;
                }
                let kind = match m {
                    Mnemonic::Vpbroadcastb => 1,
                    Mnemonic::Vpbroadcastw => 2,
                    Mnemonic::Vbroadcastss | Mnemonic::Vpbroadcastd => 4,
                    Mnemonic::Vbroadcastsd | Mnemonic::Vpbroadcastq => 8,
                    _ => return None,
                };
                return Some(LowerKind::Avx2BroadcastReg {
                    kind,
                    dst,
                    src,
                    dst_w256: dst_sz == 32,
                });
            } else if instr.op0_kind() == OpKind::Register && instr.op1_kind() == OpKind::Memory {
                let (dst, dst_sz) = vec_num_size(instr.op0_register())?;
                if dst_sz != 16 && dst_sz != 32 {
                    return None;
                }
                let kind = match m {
                    Mnemonic::Vpbroadcastb => 1u8,
                    Mnemonic::Vpbroadcastw => 2u8,
                    _ => return None,
                };
                let mem = extract_fma_mem(instr, 8)?;
                if let FmaSrc::Mem(mut mm) = mem {
                    if mm.base == Register::RSP {
                        mm.disp += 8;
                        mm.displ_size = if (-128..=127).contains(&mm.disp) { 1 } else { 8 };
                    }
                    let movzx_c = if kind == 1 { Code::Movzx_r32_rm8 } else { Code::Movzx_r32_rm16 };
                    let mut chk = Vec::with_capacity(16);
                    encode_iced(&mut chk, Instruction::with2(movzx_c, Register::EAX, mem_to_operand(mm)).ok()?)?;
                }
                return Some(LowerKind::Avx2BroadcastMem {
                    kind,
                    dst,
                    mem,
                    dst_w256: dst_sz == 32,
                });
            }
        }
        Mnemonic::Movbe => {
            if instr.op0_kind() == OpKind::Register && instr.op1_kind() == OpKind::Memory {
                let (dst, w64) = gpr_info(instr.op0_register())?;
                let mem = extract_fma_mem(instr, 0)?;
                if let FmaSrc::Mem(mm) = mem {
                    try_encode_load_mem(dst, mm, w64)?;
                }
                return Some(LowerKind::MovbeLoad { dst, mem, w64 });
            } else if instr.op0_kind() == OpKind::Memory && instr.op1_kind() == OpKind::Register {
                let (src, w64) = gpr_info(instr.op1_register())?;
                let mem = extract_fma_mem(instr, 16)?;
                if let FmaSrc::Mem(mut mm) = mem {
                    if mm.base == Register::RSP {
                        mm.disp += 8;
                        mm.displ_size = if (-128..=127).contains(&mm.disp) { 1 } else { 8 };
                    }
                    let st_c = if w64 { Code::Mov_rm64_r64 } else { Code::Mov_rm32_r32 };
                    let reg = if w64 { Register::RAX } else { Register::EAX };
                    let mut chk = Vec::with_capacity(16);
                    encode_iced(&mut chk, Instruction::with2(st_c, mem_to_operand(mm), reg).ok()?)?;
                }
                return Some(LowerKind::MovbeStore { mem, src, w64 });
            }
        }
        Mnemonic::Vcvtph2ps => {
            if instr.op0_kind() == OpKind::Register {
                let (dst, dst_sz) = vec_num_size(instr.op0_register())?;
                if dst_sz == 16 || dst_sz == 32 {
                    let src = match instr.op1_kind() {
                        OpKind::Register => {
                            let (r, sz) = vec_num_size(instr.op1_register())?;
                            if sz != 16 {
                                return None;
                            }
                            FmaSrc::Reg(r)
                        }
                        OpKind::Memory => {
                            if instr.segment_prefix() != Register::None {
                                return None;
                            }
                            if instr.is_ip_rel_memory_operand() {
                                FmaSrc::RipRel(instr.ip_rel_memory_address())
                            } else {
                                let m = extract_safe_mem(instr)?;
                                if m.base == Register::RBP || m.index == Register::RBP {
                                    return None;
                                }
                                FmaSrc::Mem(m)
                            }
                        }
                        _ => return None,
                    };
                    return Some(LowerKind::F16cPh2Ps {
                        dst,
                        src,
                        w256: dst_sz == 32,
                    });
                }
            }
        }
        Mnemonic::Vcvtps2ph => {
            if instr.op0_kind() == OpKind::Register
                && instr.op1_kind() == OpKind::Register
                && instr.op2_kind() == OpKind::Immediate8
            {
                let (dst, dst_sz) = vec_num_size(instr.op0_register())?;
                let (src, src_sz) = vec_num_size(instr.op1_register())?;
                if dst_sz == 16 && (src_sz == 16 || src_sz == 32) {
                    return Some(LowerKind::F16cPs2Ph {
                        dst,
                        src,
                        w256: src_sz == 32,
                        imm8: instr.immediate8(),
                    });
                }
            }
        }
        Mnemonic::Vpmovsxbw
        | Mnemonic::Vpmovsxbd
        | Mnemonic::Vpmovsxbq
        | Mnemonic::Vpmovsxwd
        | Mnemonic::Vpmovsxwq
        | Mnemonic::Vpmovsxdq
        | Mnemonic::Vpmovzxbw
        | Mnemonic::Vpmovzxbd
        | Mnemonic::Vpmovzxbq
        | Mnemonic::Vpmovzxwd
        | Mnemonic::Vpmovzxwq
        | Mnemonic::Vpmovzxdq => {
            if instr.op0_kind() == OpKind::Register {
                let dst = ymm_num(instr.op0_register())?;
                let op = match m {
                    Mnemonic::Vpmovsxbw => 0,
                    Mnemonic::Vpmovsxbd => 1,
                    Mnemonic::Vpmovsxbq => 2,
                    Mnemonic::Vpmovsxwd => 3,
                    Mnemonic::Vpmovsxwq => 4,
                    Mnemonic::Vpmovsxdq => 5,
                    Mnemonic::Vpmovzxbw => 6,
                    Mnemonic::Vpmovzxbd => 7,
                    Mnemonic::Vpmovzxbq => 8,
                    Mnemonic::Vpmovzxwd => 9,
                    Mnemonic::Vpmovzxwq => 10,
                    _ => 11,
                };
                let src = match instr.op1_kind() {
                    OpKind::Register => {
                        let (r, sz) = vec_num_size(instr.op1_register())?;
                        if sz != 16 {
                            return None;
                        }
                        FmaSrc::Reg(r)
                    }
                    OpKind::Memory => extract_fma_mem(instr, 64)?,
                    _ => return None,
                };
                return Some(LowerKind::Avx2PmovExt { op, dst, src });
            }
        }
        Mnemonic::Vpsllvq
        | Mnemonic::Vpsrlvq
        | Mnemonic::Vpsllvd
        | Mnemonic::Vpsrlvd
        | Mnemonic::Vpsravd => {
            if instr.op0_kind() == OpKind::Register
                && instr.op1_kind() == OpKind::Register
                && instr.op2_kind() == OpKind::Register
            {
                let (dst, sz0) = vec_num_size(instr.op0_register())?;
                let (src, sz1) = vec_num_size(instr.op1_register())?;
                let (cnt, sz2) = vec_num_size(instr.op2_register())?;
                if sz0 == sz1 && sz0 == sz2 && (sz0 == 16 || sz0 == 32) {
                    let op = match m {
                        Mnemonic::Vpsllvq => 0,
                        Mnemonic::Vpsrlvq => 1,
                        Mnemonic::Vpsllvd => 2,
                        Mnemonic::Vpsrlvd => 3,
                        _ => 4,
                    };
                    return Some(LowerKind::Avx2VarShift {
                        op,
                        dst,
                        src,
                        cnt,
                        w256: sz0 == 32,
                    });
                }
            }
        }
        Mnemonic::Vpermps | Mnemonic::Vpermd => {
            if instr.op0_kind() == OpKind::Register
                && instr.op1_kind() == OpKind::Register
                && instr.op2_kind() == OpKind::Register
            {
                let dst = ymm_num(instr.op0_register())?;
                let idx = ymm_num(instr.op1_register())?;
                let src = ymm_num(instr.op2_register())?;
                return Some(LowerKind::Avx2PermPs { dst, idx, src });
            }
        }
        Mnemonic::Vpsrlw
        | Mnemonic::Vpsrld
        | Mnemonic::Vpsrlq
        | Mnemonic::Vpsraw
        | Mnemonic::Vpsrad
        | Mnemonic::Vpsllw
        | Mnemonic::Vpslld
        | Mnemonic::Vpsllq => {
            if instr.op0_kind() == OpKind::Register
                && instr.op1_kind() == OpKind::Register
                && instr.op2_kind() == OpKind::Register
            {
                if let (Some(dst), Some(src), Some((cnt, 16))) = (
                    ymm_num(instr.op0_register()),
                    ymm_num(instr.op1_register()),
                    vec_num_size(instr.op2_register()),
                ) {
                    let op = match m {
                        Mnemonic::Vpsrlw => 0,
                        Mnemonic::Vpsrld => 1,
                        Mnemonic::Vpsrlq => 2,
                        Mnemonic::Vpsraw => 3,
                        Mnemonic::Vpsrad => 4,
                        Mnemonic::Vpsllw => 5,
                        Mnemonic::Vpslld => 6,
                        _ => 7,
                    };
                    return Some(LowerKind::Avx2ShiftXmm { op, dst, src, cnt });
                }
            }
        }
        Mnemonic::Shlx | Mnemonic::Shrx | Mnemonic::Sarx => {
            if instr.op0_kind() != OpKind::Register || instr.op2_kind() != OpKind::Register {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (cnt, w2) = gpr_info(instr.op2_register())?;
            if w64 != w2 {
                return None;
            }
            let ext = match m {
                Mnemonic::Shlx => 4,
                Mnemonic::Shrx => 5,
                Mnemonic::Sarx => 7,
                _ => unreachable!(),
            };
            match instr.op1_kind() {
                OpKind::Register => {
                    let (src, w1) = gpr_info(instr.op1_register())?;
                    if w64 != w1 {
                        return None;
                    }
                    return Some(LowerKind::Shift { ext, dst, src, cnt, w64 });
                }
                OpKind::Memory => {
                    let stack_adj: i64 = if dst != REG_RCX { 24 } else { 16 };
                    let mem = extract_safe_or_rsp_mem(instr, stack_adj)?;
                    let mut test_m = mem;
                    if test_m.base == Register::RSP {
                        test_m.disp += stack_adj;
                        test_m.displ_size = if (-128..=127).contains(&test_m.disp) { 1 } else { 8 };
                    }
                    try_encode_load_mem(0, test_m, w64)?;
                    return Some(LowerKind::ShiftMem { ext, dst, mem, cnt, w64 });
                }
                _ => return None,
            }
        }
        Mnemonic::Bextr => {
            if instr.op0_kind() != OpKind::Register || instr.op2_kind() != OpKind::Register {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (ctrl, w2) = gpr_info(instr.op2_register())?;
            if w64 != w2 {
                return None;
            }
            match instr.op1_kind() {
                OpKind::Register => {
                    let (src, w1) = gpr_info(instr.op1_register())?;
                    if w64 != w1 {
                        return None;
                    }
                    return Some(LowerKind::Bextr { dst, src, ctrl, w64 });
                }
                OpKind::Memory => {
                    let mem = extract_safe_mem(instr)?;
                    try_encode_load_mem(0, mem, w64)?;
                    return Some(LowerKind::BextrMem { dst, mem, ctrl, w64 });
                }
                _ => return None,
            }
        }
        Mnemonic::Bzhi => {
            if instr.op0_kind() != OpKind::Register || instr.op2_kind() != OpKind::Register {
                return None;
            }
            let (dst, w64) = gpr_info(instr.op0_register())?;
            let (idx, w2) = gpr_info(instr.op2_register())?;
            if w64 != w2 {
                return None;
            }
            match instr.op1_kind() {
                OpKind::Register => {
                    let (src, w1) = gpr_info(instr.op1_register())?;
                    if w64 != w1 {
                        return None;
                    }
                    return Some(LowerKind::Bzhi { dst, src, idx, w64 });
                }
                OpKind::Memory => {
                    let stack_adj: i64 = if dst != REG_RCX { 24 } else { 16 };
                    let mem = extract_safe_or_rsp_mem(instr, stack_adj)?;
                    let mut test_m = mem;
                    if test_m.base == Register::RSP {
                        test_m.disp += stack_adj;
                        test_m.displ_size = if (-128..=127).contains(&test_m.disp) { 1 } else { 8 };
                    }
                    try_encode_load_mem(0, test_m, w64)?;
                    return Some(LowerKind::BzhiMem { dst, mem, idx, w64 });
                }
                _ => return None,
            }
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
            return Some(match m {
                Mnemonic::Blsi => LowerKind::Blsi { dst, src, w64 },
                Mnemonic::Blsr => LowerKind::Blsr { dst, src, w64 },
                Mnemonic::Blsmsk => LowerKind::Blsmsk { dst, src, w64 },
                Mnemonic::Lzcnt => LowerKind::Lzcnt { dst, src, w64 },
                Mnemonic::Tzcnt => LowerKind::Tzcnt { dst, src, w64 },
                _ => unreachable!(),
            });
        }
        _ => {
            if instr.op0_kind() == OpKind::Register
                && instr.op1_kind() == OpKind::Register
                && instr.op2_kind() == OpKind::Register
            {
                if let (Some((rule, mmmmm, opcode)), Some(dst), Some(src1), Some(src2)) = (
                    avx2_lane_binary_spec_ext(m),
                    ymm_num(instr.op0_register()),
                    ymm_num(instr.op1_register()),
                    ymm_num(instr.op2_register()),
                ) {
                    return Some(LowerKind::Avx2Bin {
                        rule,
                        mmmmm,
                        opcode,
                        dst,
                        src1,
                        src2,
                    });
                }
            } else if instr.op0_kind() == OpKind::Register
                && instr.op1_kind() == OpKind::Register
                && instr.op2_kind() == OpKind::Memory
            {
                if let (Some((rule, mmmmm, opcode)), Some(dst), Some(src1), Some(src2)) = (
                    avx2_lane_binary_spec_ext(m),
                    ymm_num(instr.op0_register()),
                    ymm_num(instr.op1_register()),
                    extract_fma_mem(instr, 32),
                ) {
                    return Some(LowerKind::Avx2BinMem {
                        rule,
                        mmmmm,
                        opcode,
                        dst,
                        src1,
                        src2,
                    });
                }
            }
        }
    }

    if matches!(m, Mnemonic::Vpermq | Mnemonic::Vpermpd)
        && instr.op0_kind() == OpKind::Register
        && instr.op1_kind() == OpKind::Register
        && instr.op2_kind() == OpKind::Immediate8
    {
        let dst = ymm_num(instr.op0_register())?;
        let src = ymm_num(instr.op1_register())?;
        return Some(LowerKind::Avx2PermQ {
            dst,
            src,
            imm: instr.immediate8(),
        });
    }

    if matches!(m, Mnemonic::Vpshufd | Mnemonic::Vpshuflw | Mnemonic::Vpshufhw)
        && instr.op0_kind() == OpKind::Register
        && instr.op1_kind() == OpKind::Register
        && instr.op2_kind() == OpKind::Immediate8
    {
        let dst = ymm_num(instr.op0_register())?;
        let src = ymm_num(instr.op1_register())?;
        let (rule, pp) = match m {
            Mnemonic::Vpshufd => ("cave:vpshufd", 1),
            Mnemonic::Vpshuflw => ("cave:vpshuflw", 3),
            Mnemonic::Vpshufhw => ("cave:vpshufhw", 2),
            _ => unreachable!(),
        };
        return Some(LowerKind::Avx2UnaryImm {
            rule,
            pp,
            opcode: 0x70,
            dst,
            src,
            imm: instr.immediate8(),
        });
    }

    if instr.op0_kind() == OpKind::Register
        && instr.op1_kind() == OpKind::Register
        && instr.op2_kind() == OpKind::Immediate8
    {
        let shift_spec = match m {
            Mnemonic::Vpsrlw => Some(("cave:vpsrlw", 0x71u8, 2u8)),
            Mnemonic::Vpsraw => Some(("cave:vpsraw", 0x71, 4)),
            Mnemonic::Vpsllw => Some(("cave:vpsllw", 0x71, 6)),
            Mnemonic::Vpsrld => Some(("cave:vpsrld", 0x72, 2)),
            Mnemonic::Vpsrad => Some(("cave:vpsrad", 0x72, 4)),
            Mnemonic::Vpslld => Some(("cave:vpslld", 0x72, 6)),
            Mnemonic::Vpsrlq => Some(("cave:vpsrlq", 0x73, 2)),
            Mnemonic::Vpsrldq => Some(("cave:vpsrldq", 0x73, 3)),
            Mnemonic::Vpsllq => Some(("cave:vpsllq", 0x73, 6)),
            Mnemonic::Vpslldq => Some(("cave:vpslldq", 0x73, 7)),
            _ => None,
        };
        if let Some((rule, opcode, ext)) = shift_spec {
            let dst = ymm_num(instr.op0_register())?;
            let src = ymm_num(instr.op1_register())?;
            return Some(LowerKind::Avx2ShiftImm {
                rule,
                opcode,
                ext,
                dst,
                src,
                imm: instr.immediate8(),
            });
        }
    }

    if instr.op0_kind() == OpKind::Register
        && instr.op1_kind() == OpKind::Register
        && instr.op2_kind() == OpKind::Register
    {
        if let Some((rule, mmmmm, opcode)) = avx2_lane_binary_spec(m) {
            let dst = ymm_num(instr.op0_register())?;
            let src1 = ymm_num(instr.op1_register())?;
            let src2 = ymm_num(instr.op2_register())?;
            return Some(LowerKind::Avx2Bin {
                rule,
                mmmmm,
                opcode,
                dst,
                src1,
                src2,
            });
        }
    }

    None
}

// -----------------------------------------------------------------------------
// Verified baseline x86-64 & AVX1 machine-code emitters (Sandy Bridge safe)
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

#[inline]
fn emit_mov(buf: &mut Vec<u8>, dst: u8, src: u8, w64: bool) {
    if w64 && dst == src {
        return;
    }
    emit_rex(buf, w64, src >> 3, 0, dst >> 3);
    buf.push(0x89);
    buf.push(0xC0 | ((src & 7) << 3) | (dst & 7));
}

#[inline]
fn emit_load_mem(buf: &mut Vec<u8>, dst: u8, mem: MemOp, w64: bool) {
    let bytes = try_encode_load_mem(dst, mem, w64).expect("pre-validated MemOp encoding");
    buf.extend_from_slice(&bytes);
}

#[inline]
fn emit_mov_imm32(buf: &mut Vec<u8>, dst: u8, imm: u32) {
    if dst >= 8 {
        buf.push(0x41);
    }
    buf.push(0xB8 + (dst & 7));
    buf.extend_from_slice(&imm.to_le_bytes());
}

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

#[inline]
fn emit_unary(buf: &mut Vec<u8>, op: u8, ext: u8, dst: u8, w64: bool) {
    emit_rex(buf, w64, 0, 0, dst >> 3);
    buf.push(op);
    buf.push(0xC0 | ((ext & 7) << 3) | (dst & 7));
}

#[inline]
fn emit_alu_rr(buf: &mut Vec<u8>, op: u8, dst: u8, src: u8, w64: bool) {
    emit_rex(buf, w64, src >> 3, 0, dst >> 3);
    buf.push(op);
    buf.push(0xC0 | ((src & 7) << 3) | (dst & 7));
}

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
    buf.push(op2);
    buf.push(0xC0 | ((dst & 7) << 3) | (src & 7));
}

#[inline]
fn emit_lea_rsp(buf: &mut Vec<u8>, delta: i8) {
    buf.extend_from_slice(&[0x48, 0x8D, 0x64, 0x24, delta as u8]);
}

#[inline]
fn emit_vex3(
    buf: &mut Vec<u8>,
    mmmmm: u8,
    vvvv: u8,
    l256: bool,
    pp: u8,
    reg: u8,
    rm: u8,
    op: u8,
) {
    let r_inv = (!((reg >> 3) & 1) & 1) << 7;
    let b_inv = (!((rm >> 3) & 1) & 1) << 5;
    buf.push(0xC4);
    buf.push(r_inv | 0x40 | b_inv | (mmmmm & 0x1F));
    buf.push(((!vvvv & 0x0F) << 3) | (u8::from(l256) << 2) | (pp & 0x03));
    buf.push(op);
    buf.push(0xC0 | ((reg & 7) << 3) | (rm & 7));
}

#[inline]
fn emit_vmovdqu_ymm_rsp(buf: &mut Vec<u8>, reg: u8, disp8: u8, is_load: bool) {
    let r_inv = (!((reg >> 3) & 1) & 1) << 7;
    buf.push(0xC4);
    buf.push(r_inv | 0x61);
    buf.push(0x7E);
    buf.push(if is_load { 0x6F } else { 0x7F });
    buf.push(0x40 | ((reg & 7) << 3) | 4);
    buf.push(0x24);
    buf.push(disp8);
}

#[inline]
fn emit_vextractf128_hi(buf: &mut Vec<u8>, dst_xmm: u8, src_ymm: u8) {
    emit_vex3(buf, 3, 0, true, 1, src_ymm, dst_xmm, 0x19);
    buf.push(1);
}

#[inline]
fn emit_vinsertf128_hi(buf: &mut Vec<u8>, dst_ymm: u8, src1_ymm: u8, src2_xmm: u8) {
    emit_vex3(buf, 3, src1_ymm, true, 1, dst_ymm, src2_xmm, 0x18);
    buf.push(1);
}

#[inline]
fn emit_vshufpd_128(buf: &mut Vec<u8>, dst: u8, src1: u8, src2: u8, imm8: u8) {
    emit_vex3(buf, 1, src1, false, 1, dst, src2, 0xC6);
    buf.push(imm8);
}

fn pick_scratch(avoid: &[u8]) -> u8 {
    for &cand in &[0u8, 2, 3, 5, 6, 7] {
        if !avoid.contains(&cand) {
            return cand;
        }
    }
    unreachable!("6 scratch candidates always exceed avoid list")
}

fn pick_ymm_scratch(avoid: &[u8]) -> u8 {
    for cand in 0u8..16 {
        if !avoid.contains(&cand) {
            return cand;
        }
    }
    unreachable!("16 YMM registers always exceed avoid list")
}

fn emit_bextr_core(buf: &mut Vec<u8>, dst: u8, t_val: u8, t_ctrl: u8, t_mask: u8, w64: bool) {
    emit_mov(buf, REG_RCX, t_ctrl, false);
    buf.extend_from_slice(&[0x0F, 0xB6, 0xC9]);
    let width: u8 = if w64 { 64 } else { 32 };
    emit_alu_imm8(buf, 7, REG_RCX, width, false);
    let jae_zero_1 = buf.len();
    buf.extend_from_slice(&[0x73, 0x00]);

    emit_shift_cl(buf, 5, t_val, w64);

    emit_mov(buf, REG_RCX, t_ctrl, false);
    buf.extend_from_slice(&[0xC1, 0xE9, 0x08]);
    buf.extend_from_slice(&[0x0F, 0xB6, 0xC9]);
    emit_alu_rr(buf, 0x85, REG_RCX, REG_RCX, false);
    let jz_zero_2 = buf.len();
    buf.extend_from_slice(&[0x74, 0x00]);

    emit_alu_imm8(buf, 7, REG_RCX, width, false);
    let jae_full = buf.len();
    buf.extend_from_slice(&[0x73, 0x00]);

    emit_mov_imm32(buf, t_mask, 1);
    emit_shift_cl(buf, 4, t_mask, w64);
    emit_unary(buf, 0xFF, 1, t_mask, w64);
    emit_alu_rr(buf, 0x21, t_val, t_mask, w64);
    let jmp_done_1 = buf.len();
    buf.extend_from_slice(&[0xEB, 0x00]);

    let full_target = buf.len();
    buf[jae_full + 1] = (full_target - (jae_full + 2)) as u8;
    emit_alu_rr(buf, 0x85, t_val, t_val, w64);
    let jmp_done_2 = buf.len();
    buf.extend_from_slice(&[0xEB, 0x00]);

    let zero_target = buf.len();
    buf[jae_zero_1 + 1] = (zero_target - (jae_zero_1 + 2)) as u8;
    buf[jz_zero_2 + 1] = (zero_target - (jz_zero_2 + 2)) as u8;
    emit_alu_rr(buf, 0x31, t_val, t_val, false);

    let done_target = buf.len();
    buf[jmp_done_1 + 1] = (done_target - (jmp_done_1 + 2)) as u8;
    buf[jmp_done_2 + 1] = (done_target - (jmp_done_2 + 2)) as u8;
    emit_mov(buf, dst, t_val, true);
}

pub fn encode_jmp_rel32(from_va: u64, to_va: u64) -> Option<[u8; 5]> {
    let rel = i32::try_from(to_va as i64 - (from_va as i64 + 5)).ok()?;
    let [a, b, c, d] = rel.to_le_bytes();
    Some([0xE9, a, b, c, d])
}

#[inline(always)]
fn f16_to_f32_bits(h: u16) -> u32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exp = ((h >> 10) & 0x1F) as u32;
    let mant = (h & 0x03FF) as u32;
    if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let shift = mant.leading_zeros() - 21;
            let norm_mant = (mant << shift) & 0x03FF;
            let f_exp = (113 - shift) << 23;
            sign | f_exp | (norm_mant << 13)
        }
    } else if exp == 31 {
        if mant == 0 {
            sign | 0x7F80_0000
        } else {
            sign | 0x7FC0_0000 | (mant << 13)
        }
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    }
}

#[inline(always)]
fn f32_to_f16_bits(bits: u32, rm: u8) -> u16 {
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;
    if exp == 255 {
        return if mant == 0 {
            sign | 0x7C00
        } else {
            sign | 0x7E00 | ((mant >> 13) as u16)
        };
    }
    let unbiased = exp - 127;
    if unbiased > 15 {
        return match rm {
            0 => sign | 0x7C00,
            1 => if sign != 0 { 0xFC00 } else { 0x7BFF },
            2 => if sign == 0 { 0x7C00 } else { 0xFBFF },
            _ => sign | 0x7BFF,
        };
    }
    if unbiased >= -14 {
        let h_exp = ((unbiased + 15) as u16) << 10;
        let h_mant = (mant >> 13) as u16;
        let rem = mant & 0x1FFF;
        let inc = match rm {
            0 => rem > 0x1000 || (rem == 0x1000 && (h_mant & 1) != 0),
            1 => sign != 0 && rem != 0,
            2 => sign == 0 && rem != 0,
            _ => false,
        };
        return (sign | h_exp | h_mant).wrapping_add(inc as u16);
    }
    if exp == 0 && mant == 0 {
        return sign;
    }
    let full_mant = 0x0080_0000u32 | mant;
    let shift = (-1 - unbiased) as u32;
    let (h_mant, rem_nz, halfway, above) = if shift >= 25 {
        (0u16, full_mant != 0, false, false)
    } else {
        let hm = (full_mant >> shift) as u16;
        let rem = full_mant & ((1u32 << shift) - 1);
        let half = 1u32 << (shift - 1);
        (hm, rem != 0, rem == half, rem > half)
    };
    let inc = match rm {
        0 => above || (halfway && (h_mant & 1) != 0),
        1 => sign != 0 && rem_nz,
        2 => sign == 0 && rem_nz,
        _ => false,
    };
    sign | h_mant.wrapping_add(inc as u16)
}

unsafe extern "win64" fn kapemero_f16c_ph2ps(src: *const u16, dst: *mut u32, count: usize, _imm: u32) {
    for i in 0..count {
        let h = unsafe { *src.add(i) };
        unsafe { *dst.add(i) = f16_to_f32_bits(h); }
    }
}

unsafe extern "win64" fn kapemero_f16c_ps2ph(src: *const u32, dst: *mut u16, count: usize, imm8: u32) {
    let rm = if (imm8 & 4) != 0 {
        {
            let mut mxcsr: u32 = 0;
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &mut mxcsr, options(nostack, preserves_flags));
            }
            ((mxcsr >> 13) & 3) as u8
        }
    } else {
        (imm8 & 3) as u8
    };
    for i in 0..count {
        let f = unsafe { *src.add(i) };
        unsafe { *dst.add(i) = f32_to_f16_bits(f, rm); }
    }
}

pub fn emit_stub_body(kind: LowerKind, buf: &mut Vec<u8>) {
    match kind {
        LowerKind::Rorx { dst, src, imm, w64 } => {
            buf.push(0x9C);
            emit_mov(buf, dst, src, w64);
            if imm != 0 {
                emit_ror_imm8(buf, dst, imm, w64);
            }
            buf.push(0x9D);
        }

        LowerKind::Andn { dst, src1, src2, w64 } => {
            if dst == src1 && dst == src2 {
                emit_alu_rr(buf, 0x31, dst, dst, false);
            } else if dst != src2 {
                emit_mov(buf, dst, src1, w64);
                emit_unary(buf, 0xF7, 2, dst, w64);
                emit_alu_rr(buf, 0x21, dst, src2, w64);
            } else {
                let tmp = pick_scratch(&[dst, src1]);
                emit_push(buf, tmp);
                emit_mov(buf, tmp, src1, w64);
                emit_unary(buf, 0xF7, 2, tmp, w64);
                emit_alu_rr(buf, 0x21, dst, tmp, w64);
                emit_pop(buf, tmp);
            }
        }

        LowerKind::AndnMem { dst, src1, mem, w64 } => {
            let mut avoid = vec![dst, src1];
            if let FmaSrc::Mem(m) = mem {
                if let Some((b, _)) = gpr_info(m.base) {
                    avoid.push(b);
                }
                if let Some((ix, _)) = gpr_info(m.index) {
                    avoid.push(ix);
                }
            }
            let tmp = pick_scratch(&avoid);
            emit_push(buf, tmp);
            match mem {
                FmaSrc::Mem(mut m) => {
                    if m.base == Register::RSP {
                        m.disp += 8;
                        m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                    }
                    emit_load_mem(buf, tmp, m, w64);
                }
                FmaSrc::RipRel(addr) => {
                    let rex = if tmp >= 8 { 0x49u8 } else { 0x48u8 };
                    buf.push(rex);
                    buf.push(0xB8 + (tmp & 7));
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let ptr_mem = MemOp {
                        base: GPR64[tmp as usize],
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    };
                    emit_load_mem(buf, tmp, ptr_mem, w64);
                }
                FmaSrc::Reg(_) => {}
            }
            if dst != src1 {
                emit_mov(buf, dst, src1, w64);
            }
            emit_unary(buf, 0xF7, 2, dst, w64);
            emit_alu_rr(buf, 0x21, dst, tmp, w64);
            emit_pop(buf, tmp);
        }

        LowerKind::Avx2BroadcastReg { kind, dst, src, dst_w256 } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let xd = XMM_R[dst as usize];
            let xs = XMM_R[src as usize];
            let yd = YMM[dst as usize];
            match kind {
                1 => {
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpunpcklbw_xmm_xmm_xmmm128, xd, xs, xs).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpunpcklwd_xmm_xmm_xmmm128, xd, xd, xd).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpshufd_xmm_xmmm128_imm8, xd, xd, 0u32).unwrap());
                }
                2 => {
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpunpcklwd_xmm_xmm_xmmm128, xd, xs, xs).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpshufd_xmm_xmmm128_imm8, xd, xd, 0u32).unwrap());
                }
                4 => {
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpshufd_xmm_xmmm128_imm8, xd, xs, 0u32).unwrap());
                }
                8 => {
                    let _ = encode_iced(buf, Instruction::with2(Code::VEX_Vmovddup_xmm_xmmm64, xd, xs).unwrap());
                }
                _ => {}
            }
            if dst_w256 {
                let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vinsertf128_ymm_ymm_xmmm128_imm8, yd, yd, xd, 1u32).unwrap());
            }
        }

        LowerKind::Avx2PermPs { dst, idx, src } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let t_lo = pick_ymm_scratch(&[dst, idx, src]);
            let t_hi = pick_ymm_scratch(&[dst, idx, src, t_lo]);
            let t_mk = pick_ymm_scratch(&[dst, idx, src, t_lo, t_hi]);

            emit_lea_rsp(buf, -96);
            emit_vmovdqu_ymm_rsp(buf, t_lo, 0, false);
            emit_vmovdqu_ymm_rsp(buf, t_hi, 32, false);
            emit_vmovdqu_ymm_rsp(buf, t_mk, 64, false);

            let y_dst = YMM[dst as usize];
            let y_idx = YMM[idx as usize];
            let y_src = YMM[src as usize];
            let y_lo  = YMM[t_lo as usize];
            let y_hi  = YMM[t_hi as usize];
            let y_mk  = YMM[t_mk as usize];
            let x_idx = XMM_R[idx as usize];
            let x_hi  = XMM_R[t_hi as usize];
            let x_mk  = XMM_R[t_mk as usize];

            // 1. Build sign-bit blend mask (bit 2 of each dword in idx -> bit 31) in y_mk
            //    Compute high lane in x_hi first, then low lane in x_mk, then insert high lane into y_mk.
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vextractf128_xmmm128_ymm_imm8, x_hi, y_idx, 1u32).unwrap());
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpslld_xmm_xmm_imm8, x_hi, x_hi, 29u32).unwrap());
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpslld_xmm_xmm_imm8, x_mk, x_idx, 29u32).unwrap());
            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vinsertf128_ymm_ymm_xmmm128_imm8, y_mk, y_mk, x_hi, 1u32).unwrap());

            // 2. Broadcast low and high 128-bit lanes of src into t_lo and t_hi
            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vperm2f128_ymm_ymm_ymmm256_imm8, y_lo, y_src, y_src, 0x00u32).unwrap());
            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vperm2f128_ymm_ymm_ymmm256_imm8, y_hi, y_src, y_src, 0x11u32).unwrap());

            // 3. Intra-lane variable shuffle (AVX1 native vpermilps)
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpermilps_ymm_ymm_ymmm256, y_lo, y_lo, y_idx).unwrap());
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpermilps_ymm_ymm_ymmm256, y_hi, y_hi, y_idx).unwrap());

            // 4. Blend t_lo (bit 2 == 0) and t_hi (bit 2 == 1)
            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vblendvps_ymm_ymm_ymmm256_ymm, y_dst, y_lo, y_hi, y_mk).unwrap());

            emit_vmovdqu_ymm_rsp(buf, t_lo, 0, true);
            emit_vmovdqu_ymm_rsp(buf, t_hi, 32, true);
            emit_vmovdqu_ymm_rsp(buf, t_mk, 64, true);
            emit_lea_rsp(buf, 96);
        }

        LowerKind::Avx2ShiftXmm { op, dst, src, cnt } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let code = match op {
                0 => Code::VEX_Vpsrlw_xmm_xmm_xmmm128,
                1 => Code::VEX_Vpsrld_xmm_xmm_xmmm128,
                2 => Code::VEX_Vpsrlq_xmm_xmm_xmmm128,
                3 => Code::VEX_Vpsraw_xmm_xmm_xmmm128,
                4 => Code::VEX_Vpsrad_xmm_xmm_xmmm128,
                5 => Code::VEX_Vpsllw_xmm_xmm_xmmm128,
                6 => Code::VEX_Vpslld_xmm_xmm_xmmm128,
                _ => Code::VEX_Vpsllq_xmm_xmm_xmmm128,
            };
            let t_hi = pick_ymm_scratch(&[dst, src, cnt]);
            let t_lo = pick_ymm_scratch(&[dst, src, cnt, t_hi]);
            emit_lea_rsp(buf, -64);
            emit_vmovdqu_ymm_rsp(buf, t_hi, 0, false);
            emit_vmovdqu_ymm_rsp(buf, t_lo, 32, false);

            let y_dst = YMM[dst as usize];
            let y_src = YMM[src as usize];
            let x_src = XMM_R[src as usize];
            let x_cnt = XMM_R[cnt as usize];
            let x_hi  = XMM_R[t_hi as usize];
            let x_lo  = XMM_R[t_lo as usize];
            let y_lo  = YMM[t_lo as usize];

            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vextractf128_xmmm128_ymm_imm8, x_hi, y_src, 1u32).unwrap());
            let _ = encode_iced(buf, Instruction::with3(code, x_hi, x_hi, x_cnt).unwrap());
            let _ = encode_iced(buf, Instruction::with3(code, x_lo, x_src, x_cnt).unwrap());
            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vinsertf128_ymm_ymm_xmmm128_imm8, y_dst, y_lo, x_hi, 1u32).unwrap());

            emit_vmovdqu_ymm_rsp(buf, t_hi, 0, true);
            emit_vmovdqu_ymm_rsp(buf, t_lo, 32, true);
            emit_lea_rsp(buf, 64);
        }

        LowerKind::Avx2BinMem {
            rule,
            mmmmm,
            opcode,
            dst,
            src1,
            src2,
        } => {
            let t_mem = pick_ymm_scratch(&[dst, src1]);
            emit_lea_rsp(buf, -32);
            emit_vmovdqu_ymm_rsp(buf, t_mem, 0, false);

            let y_mem = YMM[t_mem as usize];
            match src2 {
                FmaSrc::Mem(mut m) => {
                    if m.base == Register::RSP {
                        m.disp += 32;
                        m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                    }
                    let _ = encode_iced(
                        buf,
                        Instruction::with2(Code::VEX_Vmovups_ymm_ymmm256, y_mem, mem_to_operand(m)).unwrap(),
                    );
                }
                FmaSrc::RipRel(addr) => {
                    let rax_mem = mem_to_operand(MemOp {
                        base: Register::RAX,
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    });
                    emit_push(buf, 0);
                    buf.extend_from_slice(&[0x48, 0xB8]);
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let _ = encode_iced(
                        buf,
                        Instruction::with2(Code::VEX_Vmovups_ymm_ymmm256, y_mem, rax_mem).unwrap(),
                    );
                    emit_pop(buf, 0);
                }
                FmaSrc::Reg(_) => {}
            }

            emit_stub_body(
                LowerKind::Avx2Bin {
                    rule,
                    mmmmm,
                    opcode,
                    dst,
                    src1,
                    src2: t_mem,
                },
                buf,
            );

            emit_vmovdqu_ymm_rsp(buf, t_mem, 0, true);
            emit_lea_rsp(buf, 32);
        }

        LowerKind::F16cPh2Ps { dst, src, w256 } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let rsp_slot = |off: i64| {
                mem_to_operand(MemOp {
                    base: Register::RSP,
                    index: Register::None,
                    scale: 1,
                    disp: off,
                    displ_size: if (-128..=127).contains(&off) { 1 } else { 8 },
                })
            };
            buf.push(0x9C); // pushfq
            for r in [0u8, 1, 2, 8, 9, 10, 11, 5] {
                emit_push(buf, r);
            }
            buf.extend_from_slice(&[0x48, 0x89, 0xE5]); // mov rbp, rsp
            buf.extend_from_slice(&[0x48, 0x83, 0xE4, 0xE0]); // and rsp, -32
            buf.extend_from_slice(&[0x48, 0x81, 0xEC, 0x60, 0x02, 0x00, 0x00]); // sub rsp, 608

            for i in 0..16usize {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymmm256_ymm, rsp_slot(96 + (i as i64) * 32), YMM[i]).unwrap(),
                );
            }

            match src {
                FmaSrc::Reg(s) => {
                    let _ = encode_iced(
                        buf,
                        Instruction::with2(Code::VEX_Vmovups_xmmm128_xmm, rsp_slot(32), XMM_R[s as usize]).unwrap(),
                    );
                }
                FmaSrc::Mem(m) => {
                    let ld = if w256 { Code::VEX_Vmovups_xmm_xmmm128 } else { Code::VEX_Vmovsd_xmm_m64 };
                    let _ = encode_iced(buf, Instruction::with2(ld, Register::XMM0, mem_to_operand(m)).unwrap());
                    let _ = encode_iced(buf, Instruction::with2(Code::VEX_Vmovups_xmmm128_xmm, rsp_slot(32), Register::XMM0).unwrap());
                }
                FmaSrc::RipRel(addr) => {
                    let rax_mem = mem_to_operand(MemOp {
                        base: Register::RAX,
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    });
                    buf.extend_from_slice(&[0x48, 0xB8]);
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let ld = if w256 { Code::VEX_Vmovups_xmm_xmmm128 } else { Code::VEX_Vmovsd_xmm_m64 };
                    let _ = encode_iced(buf, Instruction::with2(ld, Register::XMM0, rax_mem).unwrap());
                    let _ = encode_iced(buf, Instruction::with2(Code::VEX_Vmovups_xmmm128_xmm, rsp_slot(32), Register::XMM0).unwrap());
                }
            }

            let count: u32 = if w256 { 8 } else { 4 };
            buf.extend_from_slice(&[0x48, 0x8D, 0x4C, 0x24, 0x20]); // lea rcx, [rsp+32]
            buf.extend_from_slice(&[0x48, 0x8D, 0x54, 0x24, 0x40]); // lea rdx, [rsp+64]
            buf.extend_from_slice(&[0x41, 0xB8]);
            buf.extend_from_slice(&count.to_le_bytes());
            buf.extend_from_slice(&[0x41, 0xB9, 0x00, 0x00, 0x00, 0x00]); // mov r9d, 0
            let fn_addr = kapemero_f16c_ph2ps as *const () as usize as u64;
            buf.extend_from_slice(&[0x48, 0xB8]);
            buf.extend_from_slice(&fn_addr.to_le_bytes());
            buf.extend_from_slice(&[0xFF, 0xD0]); // call rax

            for i in 0..16usize {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymm_ymmm256, YMM[i], rsp_slot(96 + (i as i64) * 32)).unwrap(),
                );
            }
            if w256 {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymm_ymmm256, YMM[dst as usize], rsp_slot(64)).unwrap(),
                );
            } else {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_xmm_xmmm128, XMM_R[dst as usize], rsp_slot(64)).unwrap(),
                );
            }

            buf.extend_from_slice(&[0x48, 0x89, 0xEC]); // mov rsp, rbp
            for r in [5u8, 11, 10, 9, 8, 2, 1, 0] {
                emit_pop(buf, r);
            }
            buf.push(0x9D); // popfq
        }

        LowerKind::F16cPs2Ph { dst, src, w256, imm8 } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let rsp_slot = |off: i64| {
                mem_to_operand(MemOp {
                    base: Register::RSP,
                    index: Register::None,
                    scale: 1,
                    disp: off,
                    displ_size: if (-128..=127).contains(&off) { 1 } else { 8 },
                })
            };
            buf.push(0x9C); // pushfq
            for r in [0u8, 1, 2, 8, 9, 10, 11, 5] {
                emit_push(buf, r);
            }
            buf.extend_from_slice(&[0x48, 0x89, 0xE5]); // mov rbp, rsp
            buf.extend_from_slice(&[0x48, 0x83, 0xE4, 0xE0]); // and rsp, -32
            buf.extend_from_slice(&[0x48, 0x81, 0xEC, 0x60, 0x02, 0x00, 0x00]); // sub rsp, 608

            for i in 0..16usize {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymmm256_ymm, rsp_slot(96 + (i as i64) * 32), YMM[i]).unwrap(),
                );
            }
            let _ = encode_iced(
                buf,
                Instruction::with2(Code::VEX_Vmovups_ymmm256_ymm, rsp_slot(32), YMM[src as usize]).unwrap(),
            );

            let count: u32 = if w256 { 8 } else { 4 };
            let imm_u32: u32 = imm8 as u32;
            buf.extend_from_slice(&[0x48, 0x8D, 0x4C, 0x24, 0x20]); // lea rcx, [rsp+32]
            buf.extend_from_slice(&[0x48, 0x8D, 0x54, 0x24, 0x40]); // lea rdx, [rsp+64]
            buf.extend_from_slice(&[0x41, 0xB8]);
            buf.extend_from_slice(&count.to_le_bytes());
            buf.extend_from_slice(&[0x41, 0xB9]);
            buf.extend_from_slice(&imm_u32.to_le_bytes());
            let fn_addr = kapemero_f16c_ps2ph as *const () as usize as u64;
            buf.extend_from_slice(&[0x48, 0xB8]);
            buf.extend_from_slice(&fn_addr.to_le_bytes());
            buf.extend_from_slice(&[0xFF, 0xD0]); // call rax

            for i in 0..16usize {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymm_ymmm256, YMM[i], rsp_slot(96 + (i as i64) * 32)).unwrap(),
                );
            }
            if w256 {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_xmm_xmmm128, XMM_R[dst as usize], rsp_slot(64)).unwrap(),
                );
            } else {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovsd_xmm_m64, XMM_R[dst as usize], rsp_slot(64)).unwrap(),
                );
            }

            buf.extend_from_slice(&[0x48, 0x89, 0xEC]); // mov rsp, rbp
            for r in [5u8, 11, 10, 9, 8, 2, 1, 0] {
                emit_pop(buf, r);
            }
            buf.push(0x9D); // popfq
        }

        LowerKind::Avx2PmovExt { op, dst, src } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let (code128, shift_bytes, ld_code) = match op {
                0 => (Code::VEX_Vpmovsxbw_xmm_xmmm64, 8u32, Code::VEX_Vmovups_xmm_xmmm128),
                1 => (Code::VEX_Vpmovsxbd_xmm_xmmm32, 4u32, Code::VEX_Vmovsd_xmm_m64),
                2 => (Code::VEX_Vpmovsxbq_xmm_xmmm16, 2u32, Code::VEX_Vmovss_xmm_m32),
                3 => (Code::VEX_Vpmovsxwd_xmm_xmmm64, 8u32, Code::VEX_Vmovups_xmm_xmmm128),
                4 => (Code::VEX_Vpmovsxwq_xmm_xmmm32, 4u32, Code::VEX_Vmovsd_xmm_m64),
                5 => (Code::VEX_Vpmovsxdq_xmm_xmmm64, 8u32, Code::VEX_Vmovups_xmm_xmmm128),
                6 => (Code::VEX_Vpmovzxbw_xmm_xmmm64, 8u32, Code::VEX_Vmovups_xmm_xmmm128),
                7 => (Code::VEX_Vpmovzxbd_xmm_xmmm32, 4u32, Code::VEX_Vmovsd_xmm_m64),
                8 => (Code::VEX_Vpmovzxbq_xmm_xmmm16, 2u32, Code::VEX_Vmovss_xmm_m32),
                9 => (Code::VEX_Vpmovzxwd_xmm_xmmm64, 8u32, Code::VEX_Vmovups_xmm_xmmm128),
                10 => (Code::VEX_Vpmovzxwq_xmm_xmmm32, 4u32, Code::VEX_Vmovsd_xmm_m64),
                _ => (Code::VEX_Vpmovzxdq_xmm_xmmm64, 8u32, Code::VEX_Vmovups_xmm_xmmm128),
            };
            let s_avoid = match src {
                FmaSrc::Reg(r) => r,
                _ => dst,
            };
            let t_hi = pick_ymm_scratch(&[dst, s_avoid]);
            let t_ld = pick_ymm_scratch(&[dst, s_avoid, t_hi]);
            let need_ld = !matches!(src, FmaSrc::Reg(_));
            let stack_adj: i64 = if need_ld { 64 } else { 32 };

            emit_lea_rsp(buf, -(stack_adj as i8));
            emit_vmovdqu_ymm_rsp(buf, t_hi, 0, false);
            if need_ld {
                emit_vmovdqu_ymm_rsp(buf, t_ld, 32, false);
            }

            let x_src = match src {
                FmaSrc::Reg(r) => XMM_R[r as usize],
                FmaSrc::Mem(mut m) => {
                    if m.base == Register::RSP {
                        m.disp += stack_adj;
                        m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                    }
                    let _ = encode_iced(buf, Instruction::with2(ld_code, XMM_R[t_ld as usize], mem_to_operand(m)).unwrap());
                    XMM_R[t_ld as usize]
                }
                FmaSrc::RipRel(addr) => {
                    let rax_mem = mem_to_operand(MemOp {
                        base: Register::RAX,
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    });
                    emit_push(buf, 0);
                    buf.extend_from_slice(&[0x48, 0xB8]);
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let _ = encode_iced(buf, Instruction::with2(ld_code, XMM_R[t_ld as usize], rax_mem).unwrap());
                    emit_pop(buf, 0);
                    XMM_R[t_ld as usize]
                }
            };

            let x_hi = XMM_R[t_hi as usize];
            let x_dst = XMM_R[dst as usize];
            let y_dst = YMM[dst as usize];

            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpsrldq_xmm_xmm_imm8, x_hi, x_src, shift_bytes).unwrap());
            let _ = encode_iced(buf, Instruction::with2(code128, x_hi, x_hi).unwrap());
            let _ = encode_iced(buf, Instruction::with2(code128, x_dst, x_src).unwrap());
            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vinsertf128_ymm_ymm_xmmm128_imm8, y_dst, y_dst, x_hi, 1u32).unwrap());

            emit_vmovdqu_ymm_rsp(buf, t_hi, 0, true);
            if need_ld {
                emit_vmovdqu_ymm_rsp(buf, t_ld, 32, true);
            }
            emit_lea_rsp(buf, stack_adj as i8);
        }

        LowerKind::Avx2VarShift { op, dst, src, cnt, w256 } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let t_lo = pick_ymm_scratch(&[dst, src, cnt]);
            let t_hi = pick_ymm_scratch(&[dst, src, cnt, t_lo]);
            let t_a  = pick_ymm_scratch(&[dst, src, cnt, t_lo, t_hi]);
            let t_b  = pick_ymm_scratch(&[dst, src, cnt, t_lo, t_hi, t_a]);
            let t_c  = pick_ymm_scratch(&[dst, src, cnt, t_lo, t_hi, t_a, t_b]);
            let t_d  = pick_ymm_scratch(&[dst, src, cnt, t_lo, t_hi, t_a, t_b, t_c]);

            let scratches = [t_lo, t_hi, t_a, t_b, t_c, t_d];
            let rsp_slot = |off: i64| {
                mem_to_operand(MemOp {
                    base: Register::RSP,
                    index: Register::None,
                    scale: 1,
                    disp: off,
                    displ_size: if off == 0 { 0 } else if (-128..=127).contains(&off) { 1 } else { 8 },
                })
            };
            buf.extend_from_slice(&[0x48, 0x8D, 0xA4, 0x24, 0x40, 0xFF, 0xFF, 0xFF]); // lea rsp, [rsp - 192]
            for (i, &r) in scratches.iter().enumerate() {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymmm256_ymm, rsp_slot((i as i64) * 32), YMM[r as usize]).unwrap(),
                );
            }

            let emit_lane128 = |buf: &mut Vec<u8>, x_out: Register, x_s: Register, x_ct: Register, x_t1: Register, x_t2: Register, x_tc: Register| {
                if op <= 1 {
                    let sh = if op == 0 { Code::VEX_Vpsllq_xmm_xmm_xmmm128 } else { Code::VEX_Vpsrlq_xmm_xmm_xmmm128 };
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpslldq_xmm_xmm_imm8, x_tc, x_ct, 8u32).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpsrldq_xmm_xmm_imm8, x_tc, x_tc, 8u32).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(sh, x_t1, x_s, x_tc).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpsrldq_xmm_xmm_imm8, x_tc, x_ct, 8u32).unwrap());
                    let _ = encode_iced(buf, Instruction::with3(sh, x_t2, x_s, x_tc).unwrap());
                    let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vshufpd_xmm_xmm_xmmm128_imm8, x_out, x_t1, x_t2, 2u32).unwrap());
                } else {
                    let sh = match op {
                        2 => Code::VEX_Vpslld_xmm_xmm_xmmm128,
                        3 => Code::VEX_Vpsrld_xmm_xmm_xmmm128,
                        _ => Code::VEX_Vpsrad_xmm_xmm_xmmm128,
                    };
                    for k in 0u32..4u32 {
                        let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpsrldq_xmm_xmm_imm8, x_tc, x_ct, k * 4).unwrap());
                        let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpslldq_xmm_xmm_imm8, x_tc, x_tc, 12u32).unwrap());
                        let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpsrldq_xmm_xmm_imm8, x_tc, x_tc, 12u32).unwrap());
                        if k == 0 {
                            let _ = encode_iced(buf, Instruction::with3(sh, x_out, x_s, x_tc).unwrap());
                        } else {
                            let _ = encode_iced(buf, Instruction::with3(sh, x_t1, x_s, x_tc).unwrap());
                            let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vpblendw_xmm_xmm_xmmm128_imm8, x_out, x_out, x_t1, 0x03u32 << (2 * k)).unwrap());
                        }
                    }
                }
            };

            // Low 128-bit lane -> t_lo
            emit_lane128(
                buf,
                XMM_R[t_lo as usize],
                XMM_R[src as usize],
                XMM_R[cnt as usize],
                XMM_R[t_a as usize],
                XMM_R[t_b as usize],
                XMM_R[t_c as usize],
            );

            if w256 {
                // Extract high 128-bit lanes of src (into t_hi) and cnt (into t_d), compute into t_a, insert into y_dst
                let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vextractf128_xmmm128_ymm_imm8, XMM_R[t_hi as usize], YMM[src as usize], 1u32).unwrap());
                let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vextractf128_xmmm128_ymm_imm8, XMM_R[t_d as usize], YMM[cnt as usize], 1u32).unwrap());
                // Use t_a as output for high lane? No, emit_lane128 needs 3 temps; for 32-bit it only uses t1+tc, for 64-bit t1+t2+tc!
                // Safe: save low lane in t_lo, extract src_hi -> t_hi, cnt_hi -> t_d; we have t_a, t_b, t_c (3 regs).
                // For 64-bit: x_out can safely equal x_t1 (x_t1 is only read at final vshufpd)!
                // For 32-bit: x_out must be distinct from x_t1 and x_tc -> use t_a as x_out, t_b as x_t1, t_c as x_tc!
                let x_t1 = if op <= 1 { XMM_R[t_a as usize] } else { XMM_R[t_b as usize] };
                emit_lane128(
                    buf,
                    XMM_R[t_a as usize],
                    XMM_R[t_hi as usize],
                    XMM_R[t_d as usize],
                    x_t1,
                    XMM_R[t_b as usize],
                    XMM_R[t_c as usize],
                );
                let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vinsertf128_ymm_ymm_xmmm128_imm8, YMM[dst as usize], YMM[t_lo as usize], XMM_R[t_a as usize], 1u32).unwrap());
            } else {
                let _ = encode_iced(buf, Instruction::with2(Code::VEX_Vmovdqa_xmm_xmmm128, XMM_R[dst as usize], XMM_R[t_lo as usize]).unwrap());
            }

            for (i, &r) in scratches.iter().enumerate() {
                let _ = encode_iced(
                    buf,
                    Instruction::with2(Code::VEX_Vmovups_ymm_ymmm256, YMM[r as usize], rsp_slot((i as i64) * 32)).unwrap(),
                );
            }
            buf.extend_from_slice(&[0x48, 0x8D, 0xA4, 0x24, 0xC0, 0x00, 0x00, 0x00]); // lea rsp, [rsp + 192]
        }

        LowerKind::MovbeLoad { dst, mem, w64 } => {
            match mem {
                FmaSrc::Mem(m) => {
                    emit_load_mem(buf, dst, m, w64);
                }
                FmaSrc::RipRel(addr) => {
                    let rex = if dst >= 8 { 0x49u8 } else { 0x48u8 };
                    buf.push(rex);
                    buf.push(0xB8 + (dst & 7));
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let ptr_mem = MemOp {
                        base: GPR64[dst as usize],
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    };
                    emit_load_mem(buf, dst, ptr_mem, w64);
                }
                FmaSrc::Reg(_) => {}
            }
            match (w64, dst >= 8) {
                (false, false) => buf.extend_from_slice(&[0x0F, 0xC8 + (dst & 7)]),
                (false, true) => buf.extend_from_slice(&[0x41, 0x0F, 0xC8 + (dst & 7)]),
                (true, false) => buf.extend_from_slice(&[0x48, 0x0F, 0xC8 + (dst & 7)]),
                (true, true) => buf.extend_from_slice(&[0x49, 0x0F, 0xC8 + (dst & 7)]),
            }
        }

        LowerKind::MovbeStore { mem, src, w64 } => {
            let mut avoid = vec![src];
            if let FmaSrc::Mem(m) = mem {
                if let Some((b, _)) = gpr_info(m.base) { avoid.push(b); }
                if let Some((ix, _)) = gpr_info(m.index) { avoid.push(ix); }
            }
            let tmp = pick_scratch(&avoid);
            let st_code = if w64 { Code::Mov_rm64_r64 } else { Code::Mov_rm32_r32 };
            let tmp_reg = if w64 { GPR64[tmp as usize] } else { GPR32[tmp as usize] };

            match mem {
                FmaSrc::Mem(mut m) => {
                    emit_push(buf, tmp);
                    if m.base == Register::RSP {
                        m.disp += 8;
                        m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                    }
                    emit_mov(buf, tmp, src, w64);
                    match (w64, tmp >= 8) {
                        (false, false) => buf.extend_from_slice(&[0x0F, 0xC8 + (tmp & 7)]),
                        (false, true) => buf.extend_from_slice(&[0x41, 0x0F, 0xC8 + (tmp & 7)]),
                        (true, false) => buf.extend_from_slice(&[0x48, 0x0F, 0xC8 + (tmp & 7)]),
                        (true, true) => buf.extend_from_slice(&[0x49, 0x0F, 0xC8 + (tmp & 7)]),
                    }
                    let _ = encode_iced(buf, Instruction::with2(st_code, mem_to_operand(m), tmp_reg).unwrap());
                    emit_pop(buf, tmp);
                }
                FmaSrc::RipRel(addr) => {
                    let tmp2 = pick_scratch(&[src, tmp]);
                    emit_push(buf, tmp);
                    emit_push(buf, tmp2);
                    emit_mov(buf, tmp, src, w64);
                    match (w64, tmp >= 8) {
                        (false, false) => buf.extend_from_slice(&[0x0F, 0xC8 + (tmp & 7)]),
                        (false, true) => buf.extend_from_slice(&[0x41, 0x0F, 0xC8 + (tmp & 7)]),
                        (true, false) => buf.extend_from_slice(&[0x48, 0x0F, 0xC8 + (tmp & 7)]),
                        (true, true) => buf.extend_from_slice(&[0x49, 0x0F, 0xC8 + (tmp & 7)]),
                    }
                    let rex = if tmp2 >= 8 { 0x49u8 } else { 0x48u8 };
                    buf.push(rex);
                    buf.push(0xB8 + (tmp2 & 7));
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let ptr_mem = MemOp {
                        base: GPR64[tmp2 as usize],
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    };
                    let _ = encode_iced(buf, Instruction::with2(st_code, mem_to_operand(ptr_mem), tmp_reg).unwrap());
                    emit_pop(buf, tmp2);
                    emit_pop(buf, tmp);
                }
                FmaSrc::Reg(_) => {}
            }
        }

        LowerKind::Avx2BroadcastMem { kind, dst, mem, dst_w256 } => {
            const XMM_R: [Register; 16] = [
                Register::XMM0, Register::XMM1, Register::XMM2, Register::XMM3,
                Register::XMM4, Register::XMM5, Register::XMM6, Register::XMM7,
                Register::XMM8, Register::XMM9, Register::XMM10, Register::XMM11,
                Register::XMM12, Register::XMM13, Register::XMM14, Register::XMM15,
            ];
            let mut avoid = Vec::with_capacity(2);
            if let FmaSrc::Mem(m) = mem {
                if let Some((b, _)) = gpr_info(m.base) { avoid.push(b); }
                if let Some((ix, _)) = gpr_info(m.index) { avoid.push(ix); }
            }
            let tmp = pick_scratch(&avoid);
            let movzx_code = if kind == 1 { Code::Movzx_r32_rm8 } else { Code::Movzx_r32_rm16 };
            emit_push(buf, tmp);
            match mem {
                FmaSrc::Mem(mut m) => {
                    if m.base == Register::RSP {
                        m.disp += 8;
                        m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                    }
                    let _ = encode_iced(buf, Instruction::with2(movzx_code, GPR32[tmp as usize], mem_to_operand(m)).unwrap());
                }
                FmaSrc::RipRel(addr) => {
                    let rex = if tmp >= 8 { 0x49u8 } else { 0x48u8 };
                    buf.push(rex);
                    buf.push(0xB8 + (tmp & 7));
                    buf.extend_from_slice(&addr.to_le_bytes());
                    let ptr_mem = MemOp {
                        base: GPR64[tmp as usize],
                        index: Register::None,
                        scale: 1,
                        disp: 0,
                        displ_size: 0,
                    };
                    let _ = encode_iced(buf, Instruction::with2(movzx_code, GPR32[tmp as usize], mem_to_operand(ptr_mem)).unwrap());
                }
                FmaSrc::Reg(_) => {}
            }
            let xd = XMM_R[dst as usize];
            let yd = YMM[dst as usize];
            let _ = encode_iced(buf, Instruction::with2(Code::VEX_Vmovd_xmm_rm32, xd, GPR32[tmp as usize]).unwrap());
            emit_pop(buf, tmp);
            if kind == 1 {
                let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpunpcklbw_xmm_xmm_xmmm128, xd, xd, xd).unwrap());
            }
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpunpcklwd_xmm_xmm_xmmm128, xd, xd, xd).unwrap());
            let _ = encode_iced(buf, Instruction::with3(Code::VEX_Vpshufd_xmm_xmmm128_imm8, xd, xd, 0u32).unwrap());
            if dst_w256 {
                let _ = encode_iced(buf, Instruction::with4(Code::VEX_Vinsertf128_ymm_ymm_xmmm128_imm8, yd, yd, xd, 1u32).unwrap());
            }
        }

        LowerKind::Shift { ext, dst, src, cnt, w64 } => {
            buf.push(0x9C);
            if dst != REG_RCX {
                let tmp = pick_scratch(&[dst, cnt]);
                emit_push(buf, REG_RCX);
                emit_push(buf, tmp);
                emit_mov(buf, tmp, src, w64);
                if cnt != REG_RCX {
                    emit_mov(buf, REG_RCX, cnt, false);
                }
                emit_shift_cl(buf, ext, tmp, w64);
                emit_mov(buf, dst, tmp, true);
                emit_pop(buf, tmp);
                emit_pop(buf, REG_RCX);
            } else {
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
            buf.push(0x9D);
        }

        LowerKind::ShiftMem { ext, dst, mem, cnt, w64 } => {
            buf.push(0x9C);
            let mut m = mem;
            if dst != REG_RCX {
                if m.base == Register::RSP {
                    m.disp += 24;
                    m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                }
                let tmp = pick_scratch(&[dst, cnt, REG_RCX]);
                emit_push(buf, REG_RCX);
                emit_push(buf, tmp);
                emit_load_mem(buf, tmp, m, w64);
                if cnt != REG_RCX {
                    emit_mov(buf, REG_RCX, cnt, false);
                }
                emit_shift_cl(buf, ext, tmp, w64);
                emit_mov(buf, dst, tmp, true);
                emit_pop(buf, tmp);
                emit_pop(buf, REG_RCX);
            } else {
                if m.base == Register::RSP {
                    m.disp += 16;
                    m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
                }
                let tmp = pick_scratch(&[dst, cnt, REG_RCX]);
                emit_push(buf, tmp);
                emit_load_mem(buf, tmp, m, w64);
                if cnt != REG_RCX {
                    emit_mov(buf, REG_RCX, cnt, false);
                }
                emit_shift_cl(buf, ext, tmp, w64);
                emit_mov(buf, REG_RCX, tmp, true);
                emit_pop(buf, tmp);
            }
            buf.push(0x9D);
        }

        LowerKind::Bextr { dst, src, ctrl, w64 } => {
            let save_rcx = dst != REG_RCX;
            let t_val = pick_scratch(&[dst, ctrl]);
            let t_ctrl = pick_scratch(&[dst, src, t_val]);
            let t_mask = pick_scratch(&[dst, t_val, t_ctrl]);
            if save_rcx {
                emit_push(buf, REG_RCX);
            }
            emit_push(buf, t_val);
            emit_push(buf, t_ctrl);
            emit_push(buf, t_mask);

            emit_mov(buf, t_ctrl, ctrl, false);
            emit_mov(buf, t_val, src, w64);
            emit_bextr_core(buf, dst, t_val, t_ctrl, t_mask, w64);

            emit_pop(buf, t_mask);
            emit_pop(buf, t_ctrl);
            emit_pop(buf, t_val);
            if save_rcx {
                emit_pop(buf, REG_RCX);
            }
        }

        LowerKind::BextrMem { dst, mem, ctrl, w64 } => {
            let save_rcx = dst != REG_RCX;
            let t_val = pick_scratch(&[dst, ctrl]);
            let t_ctrl = pick_scratch(&[dst, t_val]);
            let t_mask = pick_scratch(&[dst, t_val, t_ctrl]);
            if save_rcx {
                emit_push(buf, REG_RCX);
            }
            emit_push(buf, t_val);
            emit_push(buf, t_ctrl);
            emit_push(buf, t_mask);

            emit_load_mem(buf, t_val, mem, w64);
            emit_mov(buf, t_ctrl, ctrl, false);
            emit_bextr_core(buf, dst, t_val, t_ctrl, t_mask, w64);

            emit_pop(buf, t_mask);
            emit_pop(buf, t_ctrl);
            emit_pop(buf, t_val);
            if save_rcx {
                emit_pop(buf, REG_RCX);
            }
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

            emit_mov(buf, val, src, w64);
            if idx != REG_RCX {
                emit_mov(buf, REG_RCX, idx, false);
            }
            buf.extend_from_slice(&[0x0F, 0xB6, 0xC9]);
            let width: u8 = if w64 { 64 } else { 32 };
            emit_alu_imm8(buf, 7, REG_RCX, width, false);

            let jae_pos = buf.len();
            buf.extend_from_slice(&[0x73, 0x00]);

            emit_mov_imm32(buf, tmp, 1);
            emit_shift_cl(buf, 4, tmp, w64);
            emit_unary(buf, 0xFF, 1, tmp, w64);
            emit_alu_rr(buf, 0x21, tmp, val, w64);

            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]);

            let ge_target = buf.len();
            buf[jae_pos + 1] = (ge_target - (jae_pos + 2)) as u8;
            emit_mov(buf, tmp, val, true);
            emit_alu_rr(buf, 0x85, tmp, tmp, w64);
            buf.push(0xF9);

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, val);
            emit_pop(buf, tmp);
            if save_rcx {
                emit_pop(buf, REG_RCX);
            }
        }

        LowerKind::BzhiMem { dst, mem, idx, w64 } => {
            let tmp = pick_scratch(&[dst, idx, REG_RCX]);
            let val = pick_scratch(&[dst, idx, REG_RCX, tmp]);
            let save_rcx = dst != REG_RCX;
            let stack_adj: i64 = if save_rcx { 24 } else { 16 };
            if save_rcx {
                emit_push(buf, REG_RCX);
            }
            emit_push(buf, tmp);
            emit_push(buf, val);

            let mut m = mem;
            if m.base == Register::RSP {
                m.disp += stack_adj;
                m.displ_size = if (-128..=127).contains(&m.disp) { 1 } else { 8 };
            }
            emit_load_mem(buf, val, m, w64);
            if idx != REG_RCX {
                emit_mov(buf, REG_RCX, idx, false);
            }
            buf.extend_from_slice(&[0x0F, 0xB6, 0xC9]);
            let width: u8 = if w64 { 64 } else { 32 };
            emit_alu_imm8(buf, 7, REG_RCX, width, false);

            let jae_pos = buf.len();
            buf.extend_from_slice(&[0x73, 0x00]);

            emit_mov_imm32(buf, tmp, 1);
            emit_shift_cl(buf, 4, tmp, w64);
            emit_unary(buf, 0xFF, 1, tmp, w64);
            emit_alu_rr(buf, 0x21, tmp, val, w64);

            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]);

            let ge_target = buf.len();
            buf[jae_pos + 1] = (ge_target - (jae_pos + 2)) as u8;
            emit_mov(buf, tmp, val, true);
            emit_alu_rr(buf, 0x85, tmp, tmp, w64);
            buf.push(0xF9);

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
            emit_unary(buf, 0xF7, 3, val, w64);
            emit_alu_rr(buf, 0x21, tmp, val, w64);
            buf.extend_from_slice(&[0x74, 0x01, 0xF9]);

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
            emit_alu_rr(buf, 0x85, val, val, w64);
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]);

            emit_mov(buf, tmp, val, true);
            emit_unary(buf, 0xFF, 1, tmp, w64);
            emit_alu_rr(buf, 0x21, tmp, val, w64);
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]);

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_alu_rr(buf, 0x31, tmp, tmp, false);
            buf.push(0xF9);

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
            emit_alu_rr(buf, 0x85, val, val, w64);
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]);

            emit_mov(buf, tmp, val, true);
            emit_unary(buf, 0xFF, 1, tmp, w64);
            emit_alu_rr(buf, 0x31, tmp, val, w64);
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]);

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_mov_all_ones(buf, tmp, w64);
            emit_alu_rr(buf, 0x85, tmp, tmp, w64);
            buf.push(0xF9);

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, val);
            emit_pop(buf, tmp);
        }

        LowerKind::Tzcnt { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            emit_push(buf, tmp);

            emit_bitscan(buf, 0xBC, tmp, src, w64);
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]);

            emit_alu_rr(buf, 0x85, tmp, tmp, false);
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]);

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_mov_imm32(buf, tmp, if w64 { 64 } else { 32 });
            emit_alu_rr(buf, 0x85, tmp, tmp, false);
            buf.push(0xF9);

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, tmp);
        }

        LowerKind::Lzcnt { dst, src, w64 } => {
            let tmp = pick_scratch(&[dst]);
            emit_push(buf, tmp);

            emit_bitscan(buf, 0xBD, tmp, src, w64);
            let jz_pos = buf.len();
            buf.extend_from_slice(&[0x74, 0x00]);

            emit_alu_imm8(buf, 6, tmp, if w64 { 63 } else { 31 }, false);
            let jmp_done = buf.len();
            buf.extend_from_slice(&[0xEB, 0x00]);

            let zero_target = buf.len();
            buf[jz_pos + 1] = (zero_target - (jz_pos + 2)) as u8;
            emit_mov_imm32(buf, tmp, if w64 { 64 } else { 32 });
            emit_alu_rr(buf, 0x85, tmp, tmp, false);
            buf.push(0xF9);

            let done_target = buf.len();
            buf[jmp_done + 1] = (done_target - (jmp_done + 2)) as u8;
            emit_mov(buf, dst, tmp, true);
            emit_pop(buf, tmp);
        }

        LowerKind::LzcntXor1f { dst, src } => {
            emit_bitscan(buf, 0xBD, dst, src, false);
            let jnz_pos = buf.len();
            buf.extend_from_slice(&[0x75, 0x00]);
            emit_mov_imm32(buf, dst, 63);
            let flags_target = buf.len();
            buf[jnz_pos + 1] = (flags_target - (jnz_pos + 2)) as u8;
            emit_alu_rr(buf, 0x85, dst, dst, false);
        }

        LowerKind::Avx2Bin {
            mmmmm,
            opcode,
            dst,
            src1,
            src2,
            ..
        } => {
            let t1 = pick_ymm_scratch(&[dst, src1, src2]);
            let t2 = pick_ymm_scratch(&[dst, src1, src2, t1]);
            emit_lea_rsp(buf, -64);
            emit_vmovdqu_ymm_rsp(buf, t1, 0, false);
            emit_vmovdqu_ymm_rsp(buf, t2, 32, false);

            emit_vextractf128_hi(buf, t1, src1);
            emit_vextractf128_hi(buf, t2, src2);
            emit_vex3(buf, mmmmm, t1, false, 1, t1, t2, opcode);
            emit_vex3(buf, mmmmm, src1, false, 1, dst, src2, opcode);
            emit_vinsertf128_hi(buf, dst, dst, t1);

            emit_vmovdqu_ymm_rsp(buf, t1, 0, true);
            emit_vmovdqu_ymm_rsp(buf, t2, 32, true);
            emit_lea_rsp(buf, 64);
        }

        LowerKind::Avx2PermQ { dst, src, imm } => {
            let t1 = pick_ymm_scratch(&[dst, src]);
            let t2 = pick_ymm_scratch(&[dst, src, t1]);
            let i0 = imm & 3;
            let i1 = (imm >> 2) & 3;
            let i2 = (imm >> 4) & 3;
            let i3 = (imm >> 6) & 3;

            let pick_lane = |idx: u8| if idx < 2 { src } else { t1 };
            let r0 = pick_lane(i0);
            let r1 = pick_lane(i1);
            let r2 = pick_lane(i2);
            let r3 = pick_lane(i3);
            let imm_lo = (i0 & 1) | ((i1 & 1) << 1);
            let imm_hi = (i2 & 1) | ((i3 & 1) << 1);

            emit_lea_rsp(buf, -64);
            emit_vmovdqu_ymm_rsp(buf, t1, 0, false);
            emit_vmovdqu_ymm_rsp(buf, t2, 32, false);

            emit_vextractf128_hi(buf, t1, src);
            emit_vshufpd_128(buf, t2, r0, r1, imm_lo);
            emit_vshufpd_128(buf, t1, r2, r3, imm_hi);
            emit_vinsertf128_hi(buf, dst, t2, t1);

            emit_vmovdqu_ymm_rsp(buf, t1, 0, true);
            emit_vmovdqu_ymm_rsp(buf, t2, 32, true);
            emit_lea_rsp(buf, 64);
        }

        LowerKind::Avx2UnaryImm {
            pp,
            opcode,
            dst,
            src,
            imm,
            ..
        } => {
            let t1 = pick_ymm_scratch(&[dst, src]);
            emit_lea_rsp(buf, -32);
            emit_vmovdqu_ymm_rsp(buf, t1, 0, false);

            emit_vextractf128_hi(buf, t1, src);
            emit_vex3(buf, 1, 0, false, pp, t1, t1, opcode);
            buf.push(imm);
            emit_vex3(buf, 1, 0, false, pp, dst, src, opcode);
            buf.push(imm);
            emit_vinsertf128_hi(buf, dst, dst, t1);

            emit_vmovdqu_ymm_rsp(buf, t1, 0, true);
            emit_lea_rsp(buf, 32);
        }

        LowerKind::Avx2ShiftImm {
            opcode,
            ext,
            dst,
            src,
            imm,
            ..
        } => {
            let t1 = pick_ymm_scratch(&[dst, src]);
            emit_lea_rsp(buf, -32);
            emit_vmovdqu_ymm_rsp(buf, t1, 0, false);

            emit_vextractf128_hi(buf, t1, src);
            emit_vex3(buf, 1, t1, false, 1, ext, t1, opcode);
            buf.push(imm);
            emit_vex3(buf, 1, dst, false, 1, ext, src, opcode);
            buf.push(imm);
            emit_vinsertf128_hi(buf, dst, dst, t1);

            emit_vmovdqu_ymm_rsp(buf, t1, 0, true);
            emit_lea_rsp(buf, 32);
        }

        LowerKind::Fma3 {
            op,
            order,
            elem,
            dst,
            src1,
            src2,
        } => {
            try_emit_fma3_body(op, order, elem, dst, src1, src2, buf)
                .expect("pre-validated FMA3 encoding");
        }
    }
}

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
    unsafe { GetSystemInfo(&mut sys) };
    let gran = (sys.dwAllocationGranularity as usize).max(0x10000);
    let alloc_size = (size + gran - 1) & !(gran - 1);

    const MAX_DISP: u64 = 0x7FF0_0000;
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

    try_range(img_end.max(min_va), max_va).or_else(|| try_range(min_va, img_start.min(max_va)))
}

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
        VirtualProtect(base as *const c_void, size, PAGE_EXECUTE_READ, &mut old)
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

    struct SliceMem<'a> {
        base: u64,
        data: &'a [u8],
    }
    impl MemoryAccess for SliceMem<'_> {
        fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool {
            if addr < self.base {
                return false;
            }
            let off = (addr - self.base) as usize;
            if off.saturating_add(out.len()) > self.data.len() {
                return false;
            }
            out.copy_from_slice(&self.data[off..off + out.len()]);
            true
        }
        fn write_bytes(&mut self, _: u64, _: &[u8]) -> bool { false }
    }

    #[repr(C)]
    #[derive(Clone, Debug)]
    struct LiveRegs {
        gpr: [u64; 16],
        flags: u64,
    }

    #[repr(C, align(32))]
    #[derive(Clone, Debug)]
    struct LiveAvxState {
        ymm: [[u8; 32]; 16],
        flags: u64,
        rcx_ptr: u64,
    }

    #[cfg(windows)]
    fn assert_stub_is_sandybridge_legal(body: &[u8], kind: LowerKind) {
        let mut sdec = Decoder::with_ip(64, body, 0x20000, DecoderOptions::NONE);
        while sdec.can_decode() {
            let si = sdec.decode();
            assert!(!si.is_invalid(), "generated stub contains invalid instruction for {kind:?}");
            assert!(
                crate::classify_instruction(&si).is_none(),
                "generated stub contains non-SandyBridge instruction: {} (for {kind:?})",
                crate::format_instruction(&si)
            );
        }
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

        let mut code = Vec::with_capacity(512);
        for &r in &[3u8, 5, 6, 7, 12, 13, 14, 15, 1] {
            emit_push(&mut code, r);
        }
        code.extend_from_slice(&[0xFF, 0xB1, 0x80, 0x00, 0x00, 0x00]);
        code.push(0x9D);
        for r in 0u8..16 {
            if r == 4 || r == 1 {
                continue;
            }
            emit_rex(&mut code, true, r >> 3, 0, 0);
            code.push(0x8B);
            code.push(0x40 | ((r & 7) << 3) | 1);
            code.push(r * 8);
        }
        code.extend_from_slice(&[0x48, 0x8B, 0x49, 0x08]);

        code.extend_from_slice(stub_body);
        let jmp_from = base_va + code.len() as u64;
        code.extend_from_slice(&encode_jmp_rel32(jmp_from, jmp_from + 5).unwrap());

        code.push(0x9C);
        code.push(0x51);
        code.extend_from_slice(&[0x48, 0x8B, 0x4C, 0x24, 0x10]);
        for r in 0u8..16 {
            if r == 4 || r == 1 {
                continue;
            }
            emit_rex(&mut code, true, r >> 3, 0, 0);
            code.push(0x89);
            code.push(0x40 | ((r & 7) << 3) | 1);
            code.push(r * 8);
        }
        code.push(0x58);
        code.extend_from_slice(&[0x48, 0x89, 0x41, 0x08]);
        code.push(0x58);
        code.extend_from_slice(&[0x48, 0x89, 0x81, 0x80, 0x00, 0x00, 0x00]);
        code.push(0x59);
        for &r in &[15u8, 14, 13, 12, 7, 6, 5, 3] {
            emit_pop(&mut code, r);
        }
        code.push(0xC3);

        let mut regs = init.clone();
        regs.flags = (regs.flags & 0x0DD5) | 0x202;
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
    fn run_avx_stub_on_real_cpu(stub_body: &[u8], init: &LiveAvxState) -> LiveAvxState {
        use core::ffi::c_void;
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let page = unsafe {
            VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE)
        } as *mut u8;
        assert!(!page.is_null(), "VirtualAlloc failed in AVX test");
        let base_va = page as u64;

        let emit_xmm_rsp = |code: &mut Vec<u8>, reg: u8, disp32: u32, is_load: bool| {
            let r_inv = (!((reg >> 3) & 1) & 1) << 7;
            code.push(0xC4);
            code.push(r_inv | 0x61);
            code.push(0x7A);
            code.push(if is_load { 0x6F } else { 0x7F });
            code.push(0x80 | ((reg & 7) << 3) | 4);
            code.push(0x24);
            code.extend_from_slice(&disp32.to_le_bytes());
        };
        let emit_ymm_rbx = |code: &mut Vec<u8>, reg: u8, disp32: u32, is_load: bool| {
            let r_inv = (!((reg >> 3) & 1) & 1) << 7;
            code.push(0xC4);
            code.push(r_inv | 0x61);
            code.push(0x7E);
            code.push(if is_load { 0x6F } else { 0x7F });
            code.push(0x80 | ((reg & 7) << 3) | 3);
            code.extend_from_slice(&disp32.to_le_bytes());
        };

        let mut code = Vec::with_capacity(1024);
        emit_push(&mut code, 3);
        code.extend_from_slice(&[0x48, 0x81, 0xEC, 0xA0, 0x00, 0x00, 0x00]);
        for (idx, r) in (6u8..=15).enumerate() {
            emit_xmm_rsp(&mut code, r, (idx as u32) * 16, false);
        }
        code.extend_from_slice(&[0x48, 0x89, 0xCB]); // mov rbx, rcx
        for r in 0u8..16 {
            emit_ymm_rbx(&mut code, r, (r as u32) * 32, true);
        }
        code.extend_from_slice(&[0x48, 0x8B, 0x8B, 0x08, 0x02, 0x00, 0x00]); // mov rcx, [rbx + 0x208]
        code.extend_from_slice(&[0xFF, 0xB3, 0x00, 0x02, 0x00, 0x00]); // push [rbx + 0x200]
        code.push(0x9D); // popfq

        code.extend_from_slice(stub_body);
        let jmp_from = base_va + code.len() as u64;
        code.extend_from_slice(&encode_jmp_rel32(jmp_from, jmp_from + 5).unwrap());

        code.push(0x9C);
        code.extend_from_slice(&[0x8F, 0x83, 0x00, 0x02, 0x00, 0x00]);
        for r in 0u8..16 {
            emit_ymm_rbx(&mut code, r, (r as u32) * 32, false);
        }
        for (idx, r) in (6u8..=15).enumerate() {
            emit_xmm_rsp(&mut code, r, (idx as u32) * 16, true);
        }
        code.extend_from_slice(&[0xC5, 0xF8, 0x77]);
        code.extend_from_slice(&[0x48, 0x81, 0xC4, 0xA0, 0x00, 0x00, 0x00]);
        emit_pop(&mut code, 3);
        code.push(0xC3);

        let mut st = init.clone();
        st.flags = (st.flags & 0x0DD5) | 0x202;
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
            let _ = FlushInstructionCache(GetCurrentProcess(), page as *const c_void, code.len());
            let f: unsafe extern "system" fn(*mut LiveAvxState) = std::mem::transmute(page);
            f(&mut st);
            let _ = VirtualFree(page as *mut c_void, 0, MEM_RELEASE);
        }
        st
    }

    #[cfg(windows)]
    fn verify_with_mem<M: MemoryAccess>(
        raw: &[u8],
        init_gpr: [u64; 16],
        init_flags: u32,
        check_flags_mask: u32,
        mem: &mut M,
    ) {
        let mut dec = Decoder::with_ip(64, raw, 0x10000, DecoderOptions::NONE);
        let instr = dec.decode();
        assert!(!instr.is_invalid());
        assert_eq!(instr.len(), raw.len());

        let kind = classify_lower(&instr)
            .unwrap_or_else(|| panic!("expected lowerable: {}", crate::format_instruction(&instr)));
        let mut body = Vec::new();
        emit_stub_body(kind, &mut body);
        assert_stub_is_sandybridge_legal(&body, kind);

        let mut emu_st = CpuState {
            gpr: init_gpr,
            rip: 0x10000,
            rflags: (init_flags & 0x0DD5) | 0x202,
            ..CpuState::default()
        };
        assert!(emulate(&mut emu_st, &instr, mem));

        let live_out = run_stub_on_real_cpu(
            &body,
            &LiveRegs {
                gpr: init_gpr,
                flags: u64::from((init_flags & 0x0DD5) | 0x202),
            },
        );

        for r in 0..16 {
            if r == 4 {
                continue;
            }
            assert_eq!(
                live_out.gpr[r], emu_st.gpr[r],
                "GPR[{r}] mismatch for {}: hw={:#x} vs emu={:#x}",
                crate::format_instruction(&instr),
                live_out.gpr[r],
                emu_st.gpr[r]
            );
        }
        assert_eq!(
            (live_out.flags as u32) & check_flags_mask,
            emu_st.rflags & check_flags_mask,
            "RFLAGS mismatch for {}: hw={:#x} vs emu={:#x}",
            crate::format_instruction(&instr),
            (live_out.flags as u32) & check_flags_mask,
            emu_st.rflags & check_flags_mask
        );
    }

    #[cfg(windows)]
    fn verify_against_emulator(raw: &[u8], init_gpr: [u64; 16], init_flags: u32, check_flags_mask: u32) {
        let mut nomem = NoMem;
        verify_with_mem(raw, init_gpr, init_flags, check_flags_mask, &mut nomem);
    }

    #[cfg(windows)]
    fn verify_avx_mem_against_emulator<M: MemoryAccess>(
        raw: &[u8],
        init_ymm: [[u8; 32]; 16],
        init_flags: u32,
        rcx_ptr: u64,
        mem: &mut M,
    ) {
        let mut dec = Decoder::with_ip(64, raw, 0x10000, DecoderOptions::NONE);
        let instr = dec.decode();
        assert!(!instr.is_invalid());
        assert_eq!(instr.len(), raw.len());

        let kind = classify_lower(&instr)
            .unwrap_or_else(|| panic!("expected AVX/FMA lowerable: {}", crate::format_instruction(&instr)));
        let mut body = Vec::new();
        emit_stub_body(kind, &mut body);
        assert_stub_is_sandybridge_legal(&body, kind);

        let mut gpr = [0u64; 16];
        gpr[1] = rcx_ptr;
        let mut emu_st = CpuState {
            gpr,
            rip: 0x10000,
            rflags: (init_flags & 0x0DD5) | 0x202,
            ymm: init_ymm,
            ..CpuState::default()
        };
        assert!(emulate(&mut emu_st, &instr, mem));

        let live_out = run_avx_stub_on_real_cpu(
            &body,
            &LiveAvxState {
                ymm: init_ymm,
                flags: u64::from((init_flags & 0x0DD5) | 0x202),
                rcx_ptr,
            },
        );

        for r in 0..16 {
            assert_eq!(
                live_out.ymm[r], emu_st.ymm[r],
                "YMM[{r}] mismatch for {} (kind={kind:?})",
                crate::format_instruction(&instr)
            );
        }
        let fl_mask = CF | ZF | SF | OF;
        assert_eq!(
            (live_out.flags as u32) & fl_mask,
            emu_st.rflags & fl_mask,
            "RFLAGS clobbered by stub for {}",
            crate::format_instruction(&instr)
        );
    }

    #[cfg(windows)]
    fn verify_avx2_against_emulator(raw: &[u8], init_ymm: [[u8; 32]; 16], init_flags: u32) {
        let mut nomem = NoMem;
        verify_avx_mem_against_emulator(raw, init_ymm, init_flags, 0, &mut nomem);
    }

    #[cfg(windows)]
    #[test]
    fn hardware_proves_all_11_layer3_stubs_match_emulator_bit_for_bit() {
        let base_gpr: [u64; 16] = [
            0xDEAD_BEEF_1234_5678, 0xCAFE_BABE_0000_000D, 0xF00D_FACE_8000_0015, 0x1122_3344_5566_7788,
            0,                     0xAAAA_BBBB_CCCC_DDDD, 0x0000_0001_FEDC_BA98, 0x8000_0000_0000_0001,
            0x0123_4567_89AB_CDEF, 0xFFFF_FFFF_0000_0000, 0x0000_0000_0000_0000, 0x8000_0000_8000_0000,
            0x7FFF_FFFF_FFFF_FFFF, 0xFFFF_FFFF_FFFF_FFFF, 0x0000_0000_0000_0001, 0x0000_0000_0000_0040,
        ];
        let all_flags = CF | ZF | SF | OF;

        for &fl in &[0x202u32, 0x202 | CF | ZF | SF | OF] {
            verify_against_emulator(&[0xC4, 0x63, 0x7B, 0xF0, 0xEE, 0x16], base_gpr, fl, all_flags);
            verify_against_emulator(&[0xC4, 0xE3, 0xFB, 0xF0, 0xC9, 0x07], base_gpr, fl, all_flags);
        }
        verify_against_emulator(&[0xC4, 0x62, 0x68, 0xF2, 0xEB], base_gpr, 0x202 | CF | OF, all_flags);
        verify_against_emulator(&[0xC4, 0xE2, 0x70, 0xF2, 0xD2], base_gpr, 0x202 | CF | OF, all_flags);
        verify_against_emulator(&[0xC4, 0xE2, 0x68, 0xF2, 0xD2], base_gpr, 0x202 | CF | OF, all_flags);
        for &fl in &[0x202u32, 0x202 | CF | ZF | SF | OF] {
            verify_against_emulator(&[0xC4, 0xE2, 0x71, 0xF7, 0xCA], base_gpr, fl, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0xE9, 0xF7, 0xF8], base_gpr, fl, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0xF9, 0xF7, 0xD2], base_gpr, fl, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0x7B, 0xF7, 0xC1], base_gpr, fl, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0xFA, 0xF7, 0xFA], base_gpr, fl, all_flags);
        }
        for &idx_val in &[0u64, 1, 15, 31, 32, 63, 64, 255, 0x100, 0x105] {
            let mut g = base_gpr;
            g[2] = idx_val;
            verify_against_emulator(&[0xC4, 0xE2, 0x68, 0xF5, 0xFF], g, 0x202 | CF | OF, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF5, 0xFF], g, 0x202 | CF | OF, all_flags);
        }
        for &v in &[0u64, 1, 0x18, 0x8000_0000, 0x8000_0000_0000_0000, u64::MAX] {
            let mut g = base_gpr;
            g[1] = v;
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF3, 0xD9], g, 0x202 | CF | OF, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0x68, 0xF3, 0xD9], g, 0x202 | CF | OF, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF3, 0xC9], g, 0x202 | CF | OF, all_flags);
            verify_against_emulator(&[0xC4, 0xE2, 0xE8, 0xF3, 0xD1], g, 0x202 | CF | OF, all_flags);
        }
        for &v in &[0u64, 1, 0x80, 0x8000_0000, 0x8000_0000_0000_0000, u64::MAX] {
            let mut g = base_gpr;
            g[2] = v;
            verify_against_emulator(&[0xF3, 0x48, 0x0F, 0xBD, 0xCA], g, 0x202, CF | ZF);
            verify_against_emulator(&[0xF3, 0x48, 0x0F, 0xBC, 0xCA], g, 0x202, CF | ZF);
            verify_against_emulator(&[0xF3, 0x45, 0x0F, 0xBD, 0xC1], g, 0x202, CF | ZF);
            verify_against_emulator(&[0xF3, 0x45, 0x0F, 0xBC, 0xC1], g, 0x202, CF | ZF);
        }
    }

    #[cfg(windows)]
    #[test]
    fn hardware_proves_libdeflate_bextr_shiftmem_and_lzcnt_xor1f_match_bit_for_bit() {
        let mem_backing: [u64; 4] = [
            0xFEDC_BA98_7654_3210,
            0x8000_0000_0000_0001,
            0x0123_4567_89AB_CDEF,
            0xCAFE_BABE_DEAD_BEEF,
        ];
        let mem_bytes = unsafe {
            std::slice::from_raw_parts(mem_backing.as_ptr() as *const u8, std::mem::size_of_val(&mem_backing))
        };
        let mut smem = SliceMem {
            base: mem_backing.as_ptr() as u64,
            data: mem_bytes,
        };

        let mut base_gpr: [u64; 16] = [
            0xDEAD_BEEF_1234_5678, 0xCAFE_BABE_0000_000D, 0x0000_0000_0000_0303, 0x1122_3344_5566_7788,
            0,                     0xAAAA_BBBB_CCCC_DDDD, 0x0000_0001_FEDC_BA98, 0x8000_0000_0000_0001,
            0x0123_4567_89AB_CDEF, 0x0000_0000_0000_0303, 0x0000_0000_0000_0000, 0x0000_0000_0000_0303,
            mem_backing.as_ptr() as u64,
            0x0000_0000_0000_001B,
            0x0000_0000_0000_0001,
            0x0000_0000_0000_0040,
        ];
        let all_flags = CF | ZF | SF | OF;

        for &cnt in &[0u64, 1, 7, 27, 63, 64, 71] {
            base_gpr[13] = cnt;
            base_gpr[9] = cnt;
            for &fl in &[0x202u32, 0x202 | all_flags] {
                verify_with_mem(&[0xC4, 0x42, 0x91, 0xF7, 0x14, 0x24], base_gpr, fl, all_flags, &mut smem);
                verify_with_mem(&[0xC4, 0xC2, 0x91, 0xF7, 0x0C, 0x24], base_gpr, fl, all_flags, &mut smem);
                verify_with_mem(&[0xC4, 0xC2, 0x91, 0xF7, 0x3C, 0x24], base_gpr, fl, all_flags, &mut smem);
                verify_with_mem(&[0xC4, 0x42, 0xB1, 0xF7, 0x0C, 0x24], base_gpr, fl, all_flags, &mut smem);
                verify_with_mem(&[0xC4, 0xC2, 0x13, 0xF7, 0x54, 0x24, 0x08], base_gpr, fl, all_flags, &mut smem);
            }
        }

        let bextr_flags = CF | ZF | OF;
        for &ctrl in &[0x0000u64, 0x0303, 0x0003, 0x0100, 0x2000, 0x4000, 0x081F, 0x0820, 0xFF04, 0x0440] {
            for &src in &[0u64, 0x0000_0038, 0xDEAD_BEEF_A5A5_5A5A, u64::MAX] {
                let mut g = base_gpr;
                g[13] = src;
                g[9] = ctrl;
                g[2] = ctrl;
                g[11] = ctrl;
                verify_against_emulator(&[0xC4, 0xC2, 0x30, 0xF7, 0xD5], g, 0x202 | CF | OF, bextr_flags);
                verify_against_emulator(&[0xC4, 0xC2, 0x68, 0xF7, 0xCD], g, 0x202 | CF | OF, bextr_flags);
                verify_against_emulator(&[0xC4, 0x42, 0x20, 0xF7, 0xDD], g, 0x202 | CF | OF, bextr_flags);
                verify_with_mem(&[0xC4, 0x42, 0xB0, 0xF7, 0x14, 0x24], g, 0x202 | CF | OF, bextr_flags, &mut smem);
            }
        }

        let pair_raw = [0xF3u8, 0x0F, 0xBD, 0xC0, 0x34, 0x1F];
        let mut dec = Decoder::with_ip(64, &pair_raw, 0x2158672, DecoderOptions::NONE);
        let i1 = dec.decode();
        let i2 = dec.decode();
        let kind = classify_lzcnt_xor1f(&i1, &i2).expect("must classify lzcnt+xor1f");
        let mut body = Vec::new();
        emit_stub_body(kind, &mut body);
        assert_stub_is_sandybridge_legal(&body, kind);

        for &val in &[0u64, 1, 2, 0x80, 0x1234_5678, 0x7FFF_FFFF, 0x8000_0000, 0xDEAD_BEEF_FFFF_FFFF] {
            let mut g = base_gpr;
            g[0] = val;
            let live = run_stub_on_real_cpu(&body, &LiveRegs { gpr: g, flags: u64::from(0x202 | CF | OF | SF | ZF) });
            let v32 = val as u32;
            let exp: u64 = if v32 == 0 { 63 } else { u64::from(31 - v32.leading_zeros()) };
            let exp_zf = if exp == 0 { ZF } else { 0 };
            assert_eq!(live.gpr[0], exp);
            assert_eq!((live.flags as u32) & all_flags, exp_zf);
        }
    }

    #[cfg(windows)]
    #[test]
    fn hardware_proves_avx2_256bit_code_cave_stubs_match_emulator_bit_for_bit() {
        let mut init_ymm = [[0u8; 32]; 16];
        for r in 0..16 {
            for b in 0..32 {
                init_ymm[r][b] = ((r * 37 + b * 13 + 5) & 0xFF) as u8;
            }
        }
        let ymm0 = init_ymm[0];
        init_ymm[11][0..8].copy_from_slice(&ymm0[0..8]);
        init_ymm[11][16..24].copy_from_slice(&ymm0[16..24]);
        init_ymm[9][0..8].copy_from_slice(&0i64.to_le_bytes());
        init_ymm[9][8..16].copy_from_slice(&(-1i64).to_le_bytes());
        init_ymm[9][16..24].copy_from_slice(&i64::MIN.to_le_bytes());
        init_ymm[9][24..32].copy_from_slice(&i64::MAX.to_le_bytes());

        for &fl in &[0x202u32, 0x202 | CF | ZF | SF | OF] {
            verify_avx2_against_emulator(&[0xC4, 0xC2, 0x7D, 0x29, 0xC3], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0xC2, 0x1D, 0x29, 0xDB], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0xC2, 0x45, 0x37, 0xF9], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0xC2, 0x5D, 0x37, 0xE1], init_ymm, fl);

            for &imm in &[0xD8u8, 0x00, 0x1B, 0x4E, 0xFF, 0xB1] {
                verify_avx2_against_emulator(&[0xC4, 0xE3, 0xFD, 0x00, 0xC0, imm], init_ymm, fl);
                verify_avx2_against_emulator(&[0xC4, 0x63, 0xFD, 0x00, 0xE0, imm], init_ymm, fl);
                verify_avx2_against_emulator(&[0xC4, 0x43, 0xFD, 0x01, 0xFA, imm], init_ymm, fl);
            }
            verify_avx2_against_emulator(&[0xC4, 0xE2, 0x7D, 0x00, 0xC2], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0x42, 0x25, 0x40, 0xDC], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0xC1, 0x65, 0xFE, 0xD2], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0xC1, 0x4D, 0x6B, 0xEE], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0x41, 0x7D, 0x70, 0xC1, 0x4E], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC5, 0xE5, 0x72, 0xF3, 0x05], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC4, 0xC1, 0x2D, 0x72, 0xD4, 0x07], init_ymm, fl);
            verify_avx2_against_emulator(&[0xC5, 0xF5, 0x73, 0xFA, 0x03], init_ymm, fl);
        }
    }

    #[cfg(windows)]
    #[test]
    fn hardware_proves_fma3_code_cave_stubs_match_emulator_bit_for_bit() {
        // Exact dyadic floats (0 rounding diff between FMA and mul+add -> proves bit-exact lowering + lane/flag preservation)
        let mut init_ymm = [[0u8; 32]; 16];
        let vals_f32: [f32; 8] = [1.5, -2.25, 0.5, 4.0, -0.75, 3.25, 2.0, -1.5];
        for r in 0..16 {
            let scale = if r % 2 == 0 { 1.0f32 } else { -0.5f32 };
            for lane in 0..8 {
                let v = vals_f32[(lane + r) % 8] * scale + (r as f32) * 0.25;
                init_ymm[r][lane * 4..lane * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        // Double registers for pd/sd tests in ymm8..ymm11
        let vals_f64: [f64; 4] = [1.5, -2.25, 0.5, 4.0];
        for r in 8..12 {
            for lane in 0..4 {
                let v = vals_f64[(lane + r) % 4] + (r as f64) * 0.25;
                init_ymm[r][lane * 8..lane * 8 + 8].copy_from_slice(&v.to_le_bytes());
            }
        }

        // Memory backing for [rcx + 0x20..0xA0] (exact Boot #10 sites +0x4e5f65c..+0x4e5f6ae!)
        let mut mem_f32 = [0.0f32; 64];
        for (i, slot) in mem_f32.iter_mut().enumerate() {
            *slot = vals_f32[i % 8] * if i % 3 == 0 { -1.0 } else { 1.0 };
        }
        let mem_bytes = unsafe {
            std::slice::from_raw_parts(mem_f32.as_ptr() as *const u8, std::mem::size_of_val(&mem_f32))
        };
        let rcx_ptr = mem_f32.as_ptr() as u64;
        let mut smem = SliceMem {
            base: rcx_ptr,
            data: mem_bytes,
        };

        for &fl in &[0x202u32, 0x202 | CF | ZF | SF | OF] {
            // Exact Boot #10 sites from +0x4e5f65c .. +0x4e5f6ae
            verify_avx_mem_against_emulator(&[0xC4, 0xE2, 0x69, 0xB8, 0x59, 0x60], init_ymm, fl, rcx_ptr, &mut smem); // vfmadd231ps xmm3, xmm2, [rcx+60h]
            verify_avx_mem_against_emulator(&[0xC4, 0xE2, 0x71, 0xB8, 0x59, 0x70], init_ymm, fl, rcx_ptr, &mut smem); // vfmadd231ps xmm3, xmm1, [rcx+70h]
            verify_avx_mem_against_emulator(&[0xC4, 0xE2, 0x79, 0xB8, 0x99, 0x80, 0x00, 0x00, 0x00], init_ymm, fl, rcx_ptr, &mut smem); // vfmadd231ps xmm3, xmm0, [rcx+80h]
            verify_avx_mem_against_emulator(&[0xC4, 0xE2, 0x61, 0xB8, 0x41, 0x20], init_ymm, fl, rcx_ptr, &mut smem); // vfmadd231ps xmm0, xmm3, [rcx+20h]

            // 132 / 213 / 231, fmadd / fmsub / fnmadd, 128-bit & 256-bit, reg & mem, scalar ss & sd
            let cases: &[&[u8]] = &[
                &[0xC4, 0xE2, 0x75, 0x98, 0xC2],       // vfmadd132ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xA8, 0xC2],       // vfmadd213ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xB8, 0xC2],       // vfmadd231ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0x9A, 0xC2],       // vfmsub132ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xAA, 0xC2],       // vfmsub213ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xBA, 0xC2],       // vfmsub231ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0x9C, 0xC2],       // vfnmadd132ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xAC, 0xC2],       // vfnmadd213ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xBC, 0xC2],       // vfnmadd231ps ymm0, ymm1, ymm2
                &[0xC4, 0xE2, 0x75, 0xAC, 0x41, 0x20], // vfnmadd213ps ymm0, ymm1, [rcx+20h]
                // Scalar SS (proves upper lanes [127:32] preserved & [255:128] zeroed!)
                &[0xC4, 0xE2, 0x71, 0x99, 0xC2],       // vfmadd132ss xmm0, xmm1, xmm2
                &[0xC4, 0xE2, 0x71, 0xA9, 0xC2],       // vfmadd213ss xmm0, xmm1, xmm2
                &[0xC4, 0xE2, 0x71, 0xB9, 0xC2],       // vfmadd231ss xmm0, xmm1, xmm2
                &[0xC4, 0xE2, 0x71, 0xBB, 0xC2],       // vfmsub231ss xmm0, xmm1, xmm2
                &[0xC4, 0xE2, 0x71, 0x9D, 0xC2],       // vfnmadd132ss xmm0, xmm1, xmm2
                &[0xC4, 0xE2, 0x71, 0xAD, 0x41, 0x20], // vfnmadd213ss xmm0, xmm1, [rcx+20h]
                &[0xC4, 0xE2, 0x71, 0xBD, 0x41, 0x20], // vfnmadd231ss xmm0, xmm1, [rcx+20h]
                // Double-precision PD & SD with high regs (xmm8..xmm11)
                &[0xC4, 0x42, 0xB5, 0xB8, 0xC2],       // vfmadd231pd ymm8, ymm9, ymm10
                &[0xC4, 0x42, 0xB1, 0xB9, 0xC2],       // vfmadd231sd xmm8, xmm9, xmm10
                &[0xC4, 0x42, 0xB1, 0xBB, 0xC2],       // vfmsub231sd xmm8, xmm9, xmm10
                &[0xC4, 0x42, 0xB1, 0x9D, 0xC2],       // vfnmadd132sd xmm8, xmm9, xmm10
            ];
            for raw in cases {
                verify_avx_mem_against_emulator(raw, init_ymm, fl, rcx_ptr, &mut smem);
            }
        }
    }
}
#[cfg(test)]
mod pilar4_cave_tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
    };

    fn make_stub(bytes: &[u8]) -> Vec<u8> {
        let mut dec = iced_x86::Decoder::with_ip(64, bytes, 0x140001000, iced_x86::DecoderOptions::NONE);
        let insn = dec.decode();
        let kind = classify_lower(&insn).expect("must classify instruction");
        let mut out = Vec::new();
        emit_stub_body(kind, &mut out);
        out
    }

    unsafe fn alloc_rwx(code: &[u8]) -> *mut std::ffi::c_void {
        unsafe {
            let ptr = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
            assert!(!ptr.is_null(), "VirtualAlloc failed");
            std::ptr::copy_nonoverlapping(code.as_ptr(), ptr as *mut u8, code.len());
            ptr
        }
    }

    #[test]
    fn test_pilar4_andn_mem() {
        // andn rax, rcx, [rdx] => C4 E2 F0 F2 02
        let mut code = make_stub(&[0xC4, 0xE2, 0xF0, 0xF2, 0x02]);
        code.push(0xC3); // ret
        let val: u64 = 0xF0F0_AA55_1234_5678;
        let mask: u64 = 0x0F0F_FFFF_0000_FFFF;
        let res = unsafe {
            let ptr = alloc_rwx(&code);
            let f: extern "win64" fn(u64, *const u64) -> u64 = std::mem::transmute(ptr);
            let r = f(mask, &val as *const u64);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(res, (!mask) & val);
    }

    #[test]
    fn test_pilar4_vbroadcastss_ymm() {
        // vbroadcastss ymm0, xmm1 => C4 E2 7D 18 C1
        let stub = make_stub(&[0xC4, 0xE2, 0x7D, 0x18, 0xC1]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFA, 0x7E, 0x0A]); // vmovq xmm1, [rdx]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]); // vmovups [rcx], ymm0; vzeroupper; ret
        let src = [3.5f32, 1.0, 2.0, 4.0];
        let mut out = [0.0f32; 8];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut f32, *const f32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), src.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [3.5f32; 8]);
    }

    #[test]
    fn test_pilar4_vpbroadcastb_xmm() {
        // vpbroadcastb xmm0, xmm1 => C4 E2 79 78 C1
        let stub = make_stub(&[0xC4, 0xE2, 0x79, 0x78, 0xC1]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFA, 0x7E, 0x0A]); // vmovq xmm1, [rdx]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFA, 0x7F, 0x01, 0xC3]); // vmovdqu [rcx], xmm0; ret
        let src: [u8; 8] = [0xAB, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77];
        let mut out = [0u8; 16];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u8, *const u8) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), src.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [0xABu8; 16]);
    }

    #[test]
    fn test_pilar4_vpermps_ymm() {
        // vpermps ymm0, ymm1, ymm2 => C4 E2 75 16 C2
        let stub = make_stub(&[0xC4, 0xE2, 0x75, 0x16, 0xC2]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx] (idx)
        full.extend_from_slice(&[0xC4, 0xC1, 0x7C, 0x10, 0x10]); // vmovups ymm2, [r8] (src)
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]); // vmovups [rcx], ymm0; vzeroupper; ret
        let idx: [u32; 8] = [7, 0, 5, 2, 6, 1, 4, 3];
        let src: [f32; 8] = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0];
        let mut out = [0.0f32; 8];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut f32, *const u32, *const f32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), idx.as_ptr(), src.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [80.0, 10.0, 60.0, 30.0, 70.0, 20.0, 50.0, 40.0]);
    }

    #[test]
    fn test_pilar4_vfnmsub132ps() {
        // vfnmsub132ps xmm0, xmm1, xmm2 => C4 E2 71 9E C2  (xmm0 = -(xmm0 * xmm2) - xmm1)
        let stub = make_stub(&[0xC4, 0xE2, 0x71, 0x9E, 0xC2]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xF8, 0x10, 0x02]); // vmovups xmm0, [rdx]
        full.extend_from_slice(&[0xC4, 0xC1, 0x78, 0x10, 0x08]); // vmovups xmm1, [r8]
        full.extend_from_slice(&[0xC4, 0xC1, 0x78, 0x10, 0x11]); // vmovups xmm2, [r9]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xF8, 0x11, 0x01, 0xC3]); // vmovups [rcx], xmm0; ret
        let a = [2.0f32, 3.0, 4.0, 5.0];
        let b = [1.0f32, 2.0, 3.0, 4.0];
        let c = [3.0f32, 4.0, 5.0, 6.0];
        let mut out = [0.0f32; 4];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut f32, *const f32, *const f32, *const f32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), a.as_ptr(), b.as_ptr(), c.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [-7.0, -14.0, -23.0, -34.0]);
    }

    #[test]
    fn test_pilar4_vpermd_ymm() {
        // vpermd ymm0, ymm1, ymm2 => C4 E2 75 36 C2
        let stub = make_stub(&[0xC4, 0xE2, 0x75, 0x36, 0xC2]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx] (idx)
        full.extend_from_slice(&[0xC4, 0xC1, 0x7C, 0x10, 0x10]); // vmovups ymm2, [r8] (src)
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let idx: [u32; 8] = [5, 2, 7, 0, 3, 6, 1, 4];
        let src: [u32; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let mut out = [0u32; 8];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u32, *const u32, *const u32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), idx.as_ptr(), src.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [0x66, 0x33, 0x88, 0x11, 0x44, 0x77, 0x22, 0x55]);
    }

    #[test]
    fn test_pilar4_vpsrld_ymm_xmm_alias() {
        // vpsrld ymm0, ymm1, xmm0 => C4 E1 75 D2 C0 (tests dst == cnt aliasing like 0x4F3CABC)
        let stub = make_stub(&[0xC4, 0xE1, 0x75, 0xD2, 0xC0]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx] (src)
        full.extend_from_slice(&[0xC4, 0xC1, 0xFA, 0x7E, 0x00]); // vmovq xmm0, [r8] (cnt)
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let src: [u32; 8] = [0x100, 0x200, 0x400, 0x800, 0x1000, 0x2000, 0x4000, 0x8000];
        let cnt: [u64; 2] = [4, 0];
        let mut out = [0u32; 8];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u32, *const u32, *const u64) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), src.as_ptr(), cnt.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [0x10, 0x20, 0x40, 0x80, 0x100, 0x200, 0x400, 0x800]);
    }

    #[test]
    fn test_pilar4_4b_loop_a_vpaddb_vpunpckhwd() {
        // Exact 4-byte instructions from Loop A (0x4FC7B85 / 0x4FC7B9B / 0x4FC7B9F)
        for raw in [
            [0xC5u8, 0x45, 0xFC, 0xD4], // vpaddb ymm10, ymm7, ymm4
            [0xC5u8, 0x45, 0x69, 0xC7], // vpunpckhwd ymm8, ymm7, ymm7
            [0xC5u8, 0xC5, 0x61, 0xFF], // vpunpcklwd ymm7, ymm7, ymm7
        ] {
            let mut dec = iced_x86::Decoder::with_ip(64, &raw, 0x140001000, iced_x86::DecoderOptions::NONE);
            let insn = dec.decode();
            assert!(classify_lower_4b(&insn).is_some(), "must classify 4B AVX2");
        }
        // Execute vpunpckhwd ymm0, ymm1, ymm2 (C5 F5 69 C2) on Sandy Bridge
        let mut dec = iced_x86::Decoder::with_ip(64, &[0xC5, 0xF5, 0x69, 0xC2], 0x140001000, iced_x86::DecoderOptions::NONE);
        let kind = classify_lower_4b(&dec.decode()).unwrap();
        let mut stub = Vec::new();
        emit_stub_body(kind, &mut stub);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx]
        full.extend_from_slice(&[0xC4, 0xC1, 0x7C, 0x10, 0x10]); // vmovups ymm2, [r8]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let a: [u16; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 16, 17, 18];
        let b: [u16; 16] = [21, 22, 23, 24, 25, 26, 27, 28, 31, 32, 33, 34, 35, 36, 37, 38];
        let mut out = [0u16; 16];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u16, *const u16, *const u16) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), a.as_ptr(), b.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [5, 25, 6, 26, 7, 27, 8, 28, 15, 35, 16, 36, 17, 37, 18, 38]);
    }

    #[test]
    fn test_pilar4_v4_fma3_rsp_mem() {
        // vfmadd231ps xmm0, xmm1, [rsp+0x20] => C4 E2 71 B8 44 24 20
        let stub = make_stub(&[0xC4, 0xE2, 0x71, 0xB8, 0x44, 0x24, 0x20]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0x48, 0x83, 0xEC, 0x38]); // sub rsp, 0x38
        full.extend_from_slice(&[0xC5, 0xF8, 0x10, 0x02]); // vmovups xmm0, [rdx] (acc)
        full.extend_from_slice(&[0xC4, 0xC1, 0x78, 0x10, 0x08]); // vmovups xmm1, [r8] (mulA)
        full.extend_from_slice(&[0xC4, 0xC1, 0x78, 0x10, 0x11]); // vmovups xmm2, [r9] (mulB)
        full.extend_from_slice(&[0xC5, 0xF8, 0x11, 0x54, 0x24, 0x20]); // vmovups [rsp+0x20], xmm2
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xF8, 0x11, 0x01]); // vmovups [rcx], xmm0
        full.extend_from_slice(&[0x48, 0x83, 0xC4, 0x38, 0xC3]); // add rsp, 0x38; ret
        let a = [1.0f32, 2.0, 3.0, 4.0];
        let b = [10.0f32, 20.0, 30.0, 40.0];
        let c = [2.0f32, 3.0, 4.0, 5.0];
        let mut out = [0.0f32; 4];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut f32, *const f32, *const f32, *const f32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), a.as_ptr(), b.as_ptr(), c.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [21.0, 62.0, 123.0, 204.0]);
    }

    #[test]
    fn test_pilar4_v4_fma3_rip_rel() {
        let const_val: f32 = 5.0;
        let const_va = &const_val as *const f32 as u64;
        // Build vfmadd213ss xmm0, xmm1, [rip+0] decoded at ip = const_va - 9 so target == const_va
        let raw = [0xC4u8, 0xE2, 0x71, 0xA9, 0x05, 0x00, 0x00, 0x00, 0x00];
        let mut dec = iced_x86::Decoder::with_ip(64, &raw, const_va - 9, iced_x86::DecoderOptions::NONE);
        let insn = dec.decode();
        let kind = classify_lower(&insn).expect("must classify RIP-rel FMA3");
        let mut stub = Vec::new();
        emit_stub_body(kind, &mut stub);

        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xF8, 0x10, 0x02]); // vmovups xmm0, [rdx]
        full.extend_from_slice(&[0xC4, 0xC1, 0x78, 0x10, 0x08]); // vmovups xmm1, [r8]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xF8, 0x11, 0x01, 0xC3]); // vmovups [rcx], xmm0; ret
        let a = [3.0f32, 9.0, 8.0, 7.0];
        let b = [4.0f32, 0.0, 0.0, 0.0];
        let mut out = [0.0f32; 4];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut f32, *const f32, *const f32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), a.as_ptr(), b.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [17.0, 9.0, 8.0, 7.0]);
    }

    #[test]
    fn test_pilar4_v4_vpaddq_ymm_mem() {
        // vpaddq ymm0, ymm0, [r8] => C4 C1 7D D4 00 (same class as 0x5442139)
        let stub = make_stub(&[0xC4, 0xC1, 0x7D, 0xD4, 0x00]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x02]); // vmovups ymm0, [rdx]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let a: [u64; 4] = [10, 200, 3000, 0xFFFF_FFFF];
        let b: [u64; 4] = [5, 7, 9, 2];
        let mut out = [0u64; 4];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u64, *const u64, *const u64) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), a.as_ptr(), b.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [15, 207, 3009, 0x1_0000_0001]);
    }

    #[test]
    fn test_pilar4_v4_f16c_ps2ph_and_ph2ps() {
        // vcvtps2ph xmm0, xmm1, 3 (trunc) => C4 E3 79 1D C8 03
        // vcvtph2ps xmm0, xmm0            => C4 E2 79 13 C0
        let stub_to_h = make_stub(&[0xC4, 0xE3, 0x79, 0x1D, 0xC8, 0x03]);
        let stub_to_f = make_stub(&[0xC4, 0xE2, 0x79, 0x13, 0xC0]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xF8, 0x10, 0x0A]); // vmovups xmm1, [rdx]
        full.extend_from_slice(&stub_to_h);
        full.extend_from_slice(&stub_to_f);
        full.extend_from_slice(&[0xC5, 0xF8, 0x11, 0x01, 0xC3]); // vmovups [rcx], xmm0; ret
        let inp = [1.5f32, -2.25, 0.0, 65504.0];
        let mut out = [0.0f32; 4];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut f32, *const f32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), inp.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [1.5f32, -2.25, 0.0, 65504.0]);
    }

    #[test]
    fn test_pilar4_v5_andn_rsp_mem() {
        // Exact Boot #16 #1 top_rip (0x43B608): andn ecx, ecx, [rsp+0x38] => C4 E2 70 F2 4C 24 38
        let stub = make_stub(&[0xC4, 0xE2, 0x70, 0xF2, 0x4C, 0x24, 0x38]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0x48, 0x83, 0xEC, 0x48]); // sub rsp, 0x48
        full.extend_from_slice(&[0x89, 0x54, 0x24, 0x38]); // mov [rsp+0x38], edx
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0x89, 0xC8]); // mov eax, ecx
        full.extend_from_slice(&[0x48, 0x83, 0xC4, 0x48, 0xC3]); // add rsp, 0x48; ret
        let mask: u32 = 0x0F0F_AA00;
        let val: u32 = 0xFFFF_55FF;
        let res = unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(u32, u32) -> u32 = std::mem::transmute(ptr);
            let r = f(mask, val);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(res, (!mask) & val);
    }

    #[test]
    fn test_pilar4_v5_vpmovzxwd_and_sxwd_ymm() {
        // vpmovzxwd ymm0, xmm0 => C4 E2 7D 33 C0 ; vpmovsxwd ymm0, xmm0 => C4 E2 7D 23 C0
        let inp: [i16; 8] = [-1, 2, -300, 400, 0, -32768, 32767, -5];
        for (raw, expected) in [
            ([0xC4u8, 0xE2, 0x7D, 0x33, 0xC0], [0xFFFFi32, 2, 0xFED4, 400, 0, 0x8000, 32767, 0xFFFB]),
            ([0xC4u8, 0xE2, 0x7D, 0x23, 0xC0], [-1i32, 2, -300, 400, 0, -32768, 32767, -5]),
        ] {
            let stub = make_stub(&raw);
            let mut full = Vec::new();
            full.extend_from_slice(&[0xC5, 0xF8, 0x10, 0x02]); // vmovups xmm0, [rdx]
            full.extend_from_slice(&stub);
            full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
            let mut out = [0i32; 8];
            unsafe {
                let ptr = alloc_rwx(&full);
                let f: extern "win64" fn(*mut i32, *const i16) = std::mem::transmute(ptr);
                f(out.as_mut_ptr(), inp.as_ptr());
                VirtualFree(ptr, 0, MEM_RELEASE);
            }
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn test_pilar4_v5_vpsllvq_ymm_alias() {
        // vpsllvq ymm0, ymm1, ymm0 => C4 E2 F5 47 C0 (dst == cnt aliasing + count >= 64)
        let stub = make_stub(&[0xC4, 0xE2, 0xF5, 0x47, 0xC0]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx]
        full.extend_from_slice(&[0xC4, 0xC1, 0x7C, 0x10, 0x00]); // vmovups ymm0, [r8]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let src: [u64; 4] = [1, 3, 5, 7];
        let cnt: [u64; 4] = [4, 63, 64, 100];
        let mut out = [0u64; 4];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u64, *const u64, *const u64) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), src.as_ptr(), cnt.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [16, 1u64 << 63, 0, 0]);
    }

    #[test]
    fn test_pilar4_v5_vpsravd_ymm() {
        // vpsravd ymm0, ymm1, ymm2 => C4 E2 75 46 C2
        let stub = make_stub(&[0xC4, 0xE2, 0x75, 0x46, 0xC2]);
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx]
        full.extend_from_slice(&[0xC4, 0xC1, 0x7C, 0x10, 0x10]); // vmovups ymm2, [r8]
        full.extend_from_slice(&stub);
        full.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let src: [i32; 8] = [-16, 64, -100, 128, -1, 0x7FFF_FFFF, -8, 1024];
        let cnt: [u32; 8] = [2, 3, 32, 35, 1, 30, 1, 10];
        let mut out = [0i32; 8];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut i32, *const i32, *const u32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), src.as_ptr(), cnt.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [-4, 8, -1, 0, -1, 1, -4, 1]);
    }

    #[test]
    fn test_pilar4_v6_movbe_load_32_and_64() {
        // Exact Boot #17 hot1/hot2 class: movbe r8d, [rcx] => 44 0F 38 F0 01 ; mov eax, r8d => 44 89 C0
        let mut c32 = make_stub(&[0x44, 0x0F, 0x38, 0xF0, 0x01]);
        c32.extend_from_slice(&[0x44, 0x89, 0xC0, 0xC3]);
        let v32: u32 = 0x1234_5678;
        let r32 = unsafe {
            let ptr = alloc_rwx(&c32);
            let f: extern "win64" fn(*const u32) -> u32 = std::mem::transmute(ptr);
            let r = f(&v32 as *const u32);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(r32, 0x7856_3412);

        // movbe rax, [rcx] => 48 0F 38 F0 01
        let mut c64 = make_stub(&[0x48, 0x0F, 0x38, 0xF0, 0x01]);
        c64.push(0xC3);
        let v64: u64 = 0x0123_4567_89AB_CDEF;
        let r64 = unsafe {
            let ptr = alloc_rwx(&c64);
            let f: extern "win64" fn(*const u64) -> u64 = std::mem::transmute(ptr);
            let r = f(&v64 as *const u64);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(r64, 0xEFCD_AB89_6745_2301);
    }

    #[test]
    fn test_pilar4_v6_movbe_store_64() {
        // movbe [rcx], rdx => 48 0F 38 F1 11
        let mut code = make_stub(&[0x48, 0x0F, 0x38, 0xF1, 0x11]);
        code.push(0xC3);
        let mut dst_val: u64 = 0;
        unsafe {
            let ptr = alloc_rwx(&code);
            let f: extern "win64" fn(*mut u64, u64) = std::mem::transmute(ptr);
            f(&mut dst_val as *mut u64, 0x1122_3344_5566_7788);
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(dst_val, 0x8877_6655_4433_2211);
    }

    #[test]
    fn test_pilar4_v6_vpbroadcastb_rip_and_w_ymm() {
        // Exact Boot #17 hot3/hot4 class: vpbroadcastb xmm0, [rip+0] => C4 E2 79 78 05 00 00 00 00
        let byte_val: u8 = 0x5A;
        let byte_va = &byte_val as *const u8 as u64;
        let raw = [0xC4u8, 0xE2, 0x79, 0x78, 0x05, 0x00, 0x00, 0x00, 0x00];
        let mut dec = iced_x86::Decoder::with_ip(64, &raw, byte_va - 9, iced_x86::DecoderOptions::NONE);
        let kind = classify_lower(&dec.decode()).expect("must classify RIP-rel vpbroadcastb");
        let mut full = Vec::new();
        emit_stub_body(kind, &mut full);
        full.extend_from_slice(&[0xC5, 0xFA, 0x7F, 0x01, 0xC3]); // vmovdqu [rcx], xmm0; ret
        let mut out_b = [0u8; 16];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u8) = std::mem::transmute(ptr);
            f(out_b.as_mut_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out_b, [0x5Au8; 16]);

        // vpbroadcastw ymm0, word ptr [rdx] => C4 E2 7D 79 02
        let stub_w = make_stub(&[0xC4, 0xE2, 0x7D, 0x79, 0x02]);
        let mut full_w = Vec::new();
        full_w.extend_from_slice(&stub_w);
        full_w.extend_from_slice(&[0xC5, 0xFC, 0x11, 0x01, 0xC5, 0xF8, 0x77, 0xC3]);
        let word_val: u16 = 0xBEEF;
        let mut out_w = [0u16; 16];
        unsafe {
            let ptr = alloc_rwx(&full_w);
            let f: extern "win64" fn(*mut u16, *const u16) = std::mem::transmute(ptr);
            f(out_w.as_mut_ptr(), &word_val as *const u16);
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out_w, [0xBEEFu16; 16]);
    }

    #[test]
    fn test_pilar4_v6_vpmaskmovd_inplace_0ns() {
        // Exact Boot #17 hot5 (0x109A00F): vpmaskmovd [rsp+rcx+0xF0], ymm4, ymm3
        let raw = [0xC4u8, 0xE2, 0x5D, 0x8E, 0x9C, 0x0C, 0xF0, 0x00, 0x00, 0x00];
        let mut dec = iced_x86::Decoder::with_ip(64, &raw, 0x14109A00F, iced_x86::DecoderOptions::NONE);
        let insn = dec.decode();
        let (rule, rep, rep_len) = crate::patcher::try_inplace_avx2_to_avx1(&insn, &raw)
            .expect("vpmaskmovd must rewrite in-place to vmaskmovps");
        assert_eq!(rule, "vpmaskmovd->vmaskmovps");
        assert_eq!(rep_len, 10);
        assert_eq!(rep[3], 0x2E);

        // Execute rewritten vmaskmovps [rcx], ymm1, ymm2 on Sandy Bridge silicon
        let raw_st = [0xC4u8, 0xE2, 0x75, 0x8E, 0x11]; // vpmaskmovd [rcx], ymm1, ymm2
        let mut d2 = iced_x86::Decoder::with_ip(64, &raw_st, 0x140001000, iced_x86::DecoderOptions::NONE);
        let (_, rep2, rlen2) = crate::patcher::try_inplace_avx2_to_avx1(&d2.decode(), &raw_st).unwrap();
        let mut full = Vec::new();
        full.extend_from_slice(&[0xC5, 0xFC, 0x10, 0x0A]); // vmovups ymm1, [rdx] (mask)
        full.extend_from_slice(&[0xC4, 0xC1, 0x7C, 0x10, 0x10]); // vmovups ymm2, [r8] (vals)
        full.extend_from_slice(&rep2[..rlen2]);
        full.extend_from_slice(&[0xC5, 0xF8, 0x77, 0xC3]); // vzeroupper; ret
        let mask: [u32; 8] = [0x8000_0000, 0, 0x8000_0000, 0, 0, 0x8000_0000, 0x8000_0000, 0];
        let vals: [u32; 8] = [11, 22, 33, 44, 55, 66, 77, 88];
        let mut out: [u32; 8] = [9, 9, 9, 9, 9, 9, 9, 9];
        unsafe {
            let ptr = alloc_rwx(&full);
            let f: extern "win64" fn(*mut u32, *const u32, *const u32) = std::mem::transmute(ptr);
            f(out.as_mut_ptr(), mask.as_ptr(), vals.as_ptr());
            VirtualFree(ptr, 0, MEM_RELEASE);
        }
        assert_eq!(out, [11, 9, 33, 9, 9, 66, 77, 9]);
    }

    #[test]
    fn test_ultra_v15_wave7_boot28_hot_sites_on_silicon() {
        // 1. +0x2e6b8e8: vfmadd213ss xmm0, xmm2, [rsp+rcx+60h]
        let raw_fma = [0xC4u8, 0xE2, 0x69, 0xA9, 0x44, 0x0C, 0x60];
        let mut df = iced_x86::Decoder::with_ip(64, &raw_fma, 0x142E6B8E8, iced_x86::DecoderOptions::NONE);
        let kf = classify_lower(&df.decode()).expect("FMA3 [rsp+rcx+60h] must lower");
        let mut fn_fma = Vec::new();
        fn_fma.extend_from_slice(&[0x48, 0x83, 0xEC, 0x78]); // sub rsp, 0x78
        fn_fma.extend_from_slice(&[0xC7, 0x44, 0x24, 0x68, 0x00, 0x00, 0xA0, 0x40]); // mov dword [rsp+0x68], 5.0f
        fn_fma.extend_from_slice(&[0xB9, 0x08, 0x00, 0x00, 0x00]); // mov ecx, 8
        emit_stub_body(kf, &mut fn_fma);
        fn_fma.extend_from_slice(&[0x48, 0x83, 0xC4, 0x78, 0xC3]); // add rsp, 0x78; ret
        let fma_res = unsafe {
            let ptr = alloc_rwx(&fn_fma);
            let f: extern "win64" fn(f32, f32, f32) -> f32 = std::mem::transmute(ptr);
            let r = f(2.0f32, 0.0f32, 3.0f32);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert!((fma_res - 11.0f32).abs() < 1e-6, "vfmadd213ss [rsp+rcx+60h] got {fma_res}");

        // 2a. +0x4f6a0db: shrx ecx, [rsp+38h], edx (dst == RCX)
        let raw_sh1 = [0xC4u8, 0xE2, 0x6B, 0xF7, 0x4C, 0x24, 0x38];
        let mut ds1 = iced_x86::Decoder::with_ip(64, &raw_sh1, 0x144F6A0DB, iced_x86::DecoderOptions::NONE);
        let ks1 = classify_lower(&ds1.decode()).expect("shrx ecx, [rsp+38h], edx must lower");
        let mut fn_sh1 = Vec::new();
        fn_sh1.extend_from_slice(&[0x48, 0x83, 0xEC, 0x58]); // sub rsp, 0x58
        fn_sh1.extend_from_slice(&[0x89, 0x4C, 0x24, 0x38]); // mov [rsp+0x38], ecx
        fn_sh1.extend_from_slice(&[0x31, 0xC9]);             // xor ecx, ecx
        emit_stub_body(ks1, &mut fn_sh1);
        fn_sh1.extend_from_slice(&[0x89, 0xC8, 0x48, 0x83, 0xC4, 0x58, 0xC3]); // mov eax, ecx; add rsp, 0x58; ret
        let sh1_res = unsafe {
            let ptr = alloc_rwx(&fn_sh1);
            let f: extern "win64" fn(u32, u32) -> u32 = std::mem::transmute(ptr);
            let r = f(0xF0F0_1234, 4);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(sh1_res, 0x0F0F_0123);

        // 2b. +0x4f6a0e2: shrx eax, [rsp+40h], edx (dst != RCX)
        let raw_sh2 = [0xC4u8, 0xE2, 0x6B, 0xF7, 0x44, 0x24, 0x40];
        let mut ds2 = iced_x86::Decoder::with_ip(64, &raw_sh2, 0x144F6A0E2, iced_x86::DecoderOptions::NONE);
        let ks2 = classify_lower(&ds2.decode()).expect("shrx eax, [rsp+40h], edx must lower");
        let mut fn_sh2 = Vec::new();
        fn_sh2.extend_from_slice(&[0x48, 0x83, 0xEC, 0x58]);
        fn_sh2.extend_from_slice(&[0x89, 0x4C, 0x24, 0x40]);
        emit_stub_body(ks2, &mut fn_sh2);
        fn_sh2.extend_from_slice(&[0x48, 0x83, 0xC4, 0x58, 0xC3]);
        let sh2_res = unsafe {
            let ptr = alloc_rwx(&fn_sh2);
            let f: extern "win64" fn(u32, u32) -> u32 = std::mem::transmute(ptr);
            let r = f(0xABCD_0000, 8);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(sh2_res, 0x00AB_CD00);

        // 3a. +0x55ceb14: bzhi rax, [rcx+rax*8], rdx (dst == index)
        let raw_bz1 = [0xC4u8, 0xE2, 0xE8, 0xF5, 0x04, 0xC1];
        let mut db1 = iced_x86::Decoder::with_ip(64, &raw_bz1, 0x1455CEB14, iced_x86::DecoderOptions::NONE);
        let kb1 = classify_lower(&db1.decode()).expect("bzhi rax, [rcx+rax*8], rdx must lower");
        let mut fn_bz1 = Vec::new();
        fn_bz1.extend_from_slice(&[0x4C, 0x89, 0xC0]); // mov rax, r8
        emit_stub_body(kb1, &mut fn_bz1);
        fn_bz1.push(0xC3);
        let tbl = [0x1111u64, 0xFFFF_FFFF_FFFF_FFFFu64];
        let (bz1_lo, bz1_ge) = unsafe {
            let ptr = alloc_rwx(&fn_bz1);
            let f: extern "win64" fn(*const u64, u64, u64) -> u64 = std::mem::transmute(ptr);
            let a = f(tbl.as_ptr(), 0x26, 1);
            let b = f(tbl.as_ptr(), 64, 1);
            VirtualFree(ptr, 0, MEM_RELEASE);
            (a, b)
        };
        assert_eq!(bz1_lo, 0x0000_003F_FFFF_FFFF);
        assert_eq!(bz1_ge, 0xFFFF_FFFF_FFFF_FFFF);

        // 3b. +0x0291fca: bzhi rdx, [r14+40h], rdx (dst == idx)
        let raw_bz2 = [0xC4u8, 0xC2, 0xE8, 0xF5, 0x56, 0x40];
        let mut db2 = iced_x86::Decoder::with_ip(64, &raw_bz2, 0x140291FCA, iced_x86::DecoderOptions::NONE);
        let kb2 = classify_lower(&db2.decode()).expect("bzhi rdx, [r14+40h], rdx must lower");
        let mut fn_bz2 = Vec::new();
        fn_bz2.extend_from_slice(&[0x41, 0x56, 0x49, 0x89, 0xCE]); // push r14; mov r14, rcx
        emit_stub_body(kb2, &mut fn_bz2);
        fn_bz2.extend_from_slice(&[0x48, 0x89, 0xD0, 0x41, 0x5E, 0xC3]); // mov rax, rdx; pop r14; ret
        let mut mem_blk = [0u64; 16];
        mem_blk[8] = 0xDEAD_BEEF_CAFE_BABEu64;
        let bz2_res = unsafe {
            let ptr = alloc_rwx(&fn_bz2);
            let f: extern "win64" fn(*const u8, u64) -> u64 = std::mem::transmute(ptr);
            let r = f(mem_blk.as_ptr() as *const u8, 0x30);
            VirtualFree(ptr, 0, MEM_RELEASE);
            r
        };
        assert_eq!(bz2_res, 0x0000_BEEF_CAFE_BABE);
    }
}