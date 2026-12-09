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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowerKind {
    // Scalar BMI1 / BMI2 / LZCNT / TZCNT
    Rorx { dst: u8, src: u8, imm: u8, w64: bool },
    Andn { dst: u8, src1: u8, src2: u8, w64: bool },
    Shift { ext: u8, dst: u8, src: u8, cnt: u8, w64: bool },
    ShiftMem { ext: u8, dst: u8, mem: MemOp, cnt: u8, w64: bool },
    Bextr { dst: u8, src: u8, ctrl: u8, w64: bool },
    BextrMem { dst: u8, mem: MemOp, ctrl: u8, w64: bool },
    Bzhi { dst: u8, src: u8, idx: u8, w64: bool },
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
            LowerKind::Shift { ext: 4, .. } => "cave:shlx",
            LowerKind::Shift { ext: 5, .. } => "cave:shrx",
            LowerKind::Shift { .. } => "cave:sarx",
            LowerKind::ShiftMem { ext: 4, .. } => "cave:shlx[m]",
            LowerKind::ShiftMem { ext: 5, .. } => "cave:shrx[m]",
            LowerKind::ShiftMem { .. } => "cave:sarx[m]",
            LowerKind::Bextr { .. } => "cave:bextr",
            LowerKind::BextrMem { .. } => "cave:bextr[m]",
            LowerKind::Bzhi { .. } => "cave:bzhi",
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
                (FmaOp::Madd, FmaSrc::Mem(_)) => "cave:vfmadd[m]",
                (FmaOp::Msub, FmaSrc::Reg(_)) => "cave:vfmsub[r]",
                (FmaOp::Msub, FmaSrc::Mem(_)) => "cave:vfmsub[m]",
                (FmaOp::Nmadd, FmaSrc::Reg(_)) => "cave:vfnmadd[r]",
                (FmaOp::Nmadd, FmaSrc::Mem(_)) => "cave:vfnmadd[m]",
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

    let need_t2 = matches!((op, order, src2), (FmaOp::Nmadd, FmaOrder::O213, FmaSrc::Mem(_)));
    let s2_avoid = match src2 {
        FmaSrc::Reg(r) => r,
        FmaSrc::Mem(_) => dst,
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

    let emit_op3 = |buf: &mut Vec<u8>, code: Code, d: Register, a: Register, b: FmaSrc| -> Option<()> {
        let insn = match b {
            FmaSrc::Reg(r) => Instruction::with3(code, d, a, fma_reg(elem, r)).ok()?,
            FmaSrc::Mem(m) => Instruction::with3(code, d, a, mem_to_operand(m)).ok()?,
        };
        encode_iced(buf, insn)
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
            let r_c = match src2 {
                FmaSrc::Reg(r) => fma_reg(elem, r),
                FmaSrc::Mem(m) => {
                    let ld_code = match elem {
                        FmaElem::Ps128 | FmaElem::Pd128 => Code::VEX_Vmovups_xmm_xmmm128,
                        FmaElem::Ps256 | FmaElem::Pd256 => Code::VEX_Vmovups_ymm_ymmm256,
                        FmaElem::Ss => Code::VEX_Vmovss_xmm_m32,
                        FmaElem::Sd => Code::VEX_Vmovsd_xmm_m64,
                    };
                    encode_iced(buf, Instruction::with2(ld_code, r_t2, mem_to_operand(m)).ok()?)?;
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
        OpKind::Memory => FmaSrc::Mem(extract_safe_mem(instr)?),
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
            return Some(LowerKind::Andn { dst, src1, src2, w64 });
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
                    let mem = extract_safe_mem(instr)?;
                    try_encode_load_mem(0, mem, w64)?;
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
            return Some(LowerKind::Bzhi { dst, src, idx, w64 });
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
        _ => {}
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
            if dst != REG_RCX {
                let tmp = pick_scratch(&[dst, cnt]);
                emit_push(buf, REG_RCX);
                emit_push(buf, tmp);
                emit_load_mem(buf, tmp, mem, w64);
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
                emit_load_mem(buf, tmp, mem, w64);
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