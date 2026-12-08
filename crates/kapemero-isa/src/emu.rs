//! Layer 2: Pure-Rust x86-64-v3 instruction emulator core for Sandy Bridge.
//!
//! Operates on `CpuState` + a `MemoryAccess` trait so every instruction,
//! flag bit, 32-bit zero extension, F16C rounding mode, FMA3 scalar lane,
//! and 256-bit YMM operation is unit-testable without needing Windows faults.

use iced_x86::{Instruction, Mnemonic, OpKind, Register};

pub const CF: u32 = 1 << 0;
pub const PF: u32 = 1 << 2;
pub const AF: u32 = 1 << 4;
pub const ZF: u32 = 1 << 6;
pub const SF: u32 = 1 << 7;
pub const OF: u32 = 1 << 11;

/// Architectural state snapshot for emulating one instruction.
#[derive(Debug, Clone)]
pub struct CpuState {
    /// GPRs in x86 encoding order: RAX=0, RCX=1, RDX=2, RBX=3, RSP=4, RBP=5, RSI=6, RDI=7, R8..R15.
    pub gpr: [u64; 16],
    pub rip: u64,
    pub rflags: u32,
    pub mxcsr: u32,
    /// Full 256-bit YMM0..YMM15 registers (bytes 0..16 = XMM, bytes 16..32 = YMM_H).
    pub ymm: [[u8; 32]; 16],
    /// Bitmask of YMM registers written during emulation (bit `i` = YMM`i`).
    pub ymm_dirty: u16,
}

impl Default for CpuState {
    fn default() -> Self {
        Self {
            gpr: [0; 16],
            rip: 0,
            rflags: 0x202,
            mxcsr: 0x1F80,
            ymm: [[0; 32]; 16],
            ymm_dirty: 0,
        }
    }
}

pub trait MemoryAccess {
    fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool;
    fn write_bytes(&mut self, addr: u64, data: &[u8]) -> bool;
}

/// Direct process-memory accessor used inside the Windows VEH handler.
pub struct LiveMemory;

impl MemoryAccess for LiveMemory {
    fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool {
        if addr == 0 {
            return false;
        }
        // SAFETY: the title instruction just requested reading this address.
        unsafe {
            std::ptr::copy_nonoverlapping(addr as *const u8, out.as_mut_ptr(), out.len());
        }
        true
    }

    fn write_bytes(&mut self, addr: u64, data: &[u8]) -> bool {
        if addr == 0 {
            return false;
        }
        // SAFETY: the title instruction requested writing to this address.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), addr as *mut u8, data.len());
        }
        true
    }
}

impl CpuState {
    #[inline]
    pub fn read_gpr(&self, reg: Register) -> u64 {
        match reg {
            Register::None => 0,
            Register::RIP => self.rip,
            Register::AH => (self.gpr[0] >> 8) & 0xFF,
            Register::CH => (self.gpr[1] >> 8) & 0xFF,
            Register::DH => (self.gpr[2] >> 8) & 0xFF,
            Register::BH => (self.gpr[3] >> 8) & 0xFF,
            _ => {
                let idx = reg.number();
                let val = self.gpr[idx];
                match reg.size() {
                    1 => val & 0xFF,
                    2 => val & 0xFFFF,
                    4 => val & 0xFFFF_FFFF,
                    _ => val,
                }
            }
        }
    }

    #[inline]
    pub fn write_gpr(&mut self, reg: Register, val: u64) {
        match reg {
            Register::AH => self.gpr[0] = (self.gpr[0] & !0xFF00) | ((val & 0xFF) << 8),
            Register::CH => self.gpr[1] = (self.gpr[1] & !0xFF00) | ((val & 0xFF) << 8),
            Register::DH => self.gpr[2] = (self.gpr[2] & !0xFF00) | ((val & 0xFF) << 8),
            Register::BH => self.gpr[3] = (self.gpr[3] & !0xFF00) | ((val & 0xFF) << 8),
            _ => {
                let idx = reg.number();
                match reg.size() {
                    1 => self.gpr[idx] = (self.gpr[idx] & !0xFF) | (val & 0xFF),
                    2 => self.gpr[idx] = (self.gpr[idx] & !0xFFFF) | (val & 0xFFFF),
                    4 => self.gpr[idx] = val & 0xFFFF_FFFF, // x86-64: 32-bit write zero-extends
                    _ => self.gpr[idx] = val,
                }
            }
        }
    }

    #[inline]
    pub fn set_flag(&mut self, mask: u32, on: bool) {
        if on {
            self.rflags |= mask;
        } else {
            self.rflags &= !mask;
        }
    }

    #[inline]
    pub fn read_ymm(&self, reg: Register) -> [u8; 32] {
        self.ymm[reg.number()]
    }

    #[inline]
    pub fn read_xmm(&self, reg: Register) -> [u8; 16] {
        let mut out = [0u8; 16];
        out.copy_from_slice(&self.ymm[reg.number()][..16]);
        out
    }

    /// Writes a 128-bit VEX destination and zeroes bits 255:128 per AVX spec.
    #[inline]
    pub fn write_xmm_vex(&mut self, reg: Register, val: [u8; 16]) {
        let idx = reg.number();
        self.ymm[idx][..16].copy_from_slice(&val);
        self.ymm[idx][16..].fill(0);
        self.ymm_dirty |= 1u16 << idx;
    }

    #[inline]
    pub fn write_ymm(&mut self, reg: Register, val: [u8; 32]) {
        let idx = reg.number();
        self.ymm[idx] = val;
        self.ymm_dirty |= 1u16 << idx;
    }

    /// Computes effective address. For RIP-relative operands, `iced-x86`
    /// already resolved `memory_displacement64()` to `next_ip + disp32`.
    #[inline]
    pub fn effective_addr(&self, instr: &Instruction) -> u64 {
        let base = instr.memory_base();
        if base == Register::RIP || base == Register::EIP {
            return instr.memory_displacement64();
        }
        let mut addr = if base != Register::None {
            self.read_gpr(base)
        } else {
            0
        };
        let index = instr.memory_index();
        if index != Register::None && index.size() <= 8 {
            addr = addr.wrapping_add(
                self.read_gpr(index)
                    .wrapping_mul(u64::from(instr.memory_index_scale())),
            );
        }
        addr.wrapping_add(instr.memory_displacement64())
    }

    fn read_gpr_or_mem(
        &self,
        instr: &Instruction,
        op: u32,
        width_bytes: usize,
        mem: &dyn MemoryAccess,
    ) -> Option<u64> {
        match instr.op_kind(op) {
            OpKind::Register => Some(self.read_gpr(instr.op_register(op))),
            OpKind::Memory => {
                let addr = self.effective_addr(instr);
                let mut buf = [0u8; 8];
                if !mem.read_bytes(addr, &mut buf[..width_bytes]) {
                    return None;
                }
                Some(u64::from_le_bytes(buf))
            }
            OpKind::Immediate8 => Some(u64::from(instr.immediate8())),
            OpKind::Immediate16 => Some(u64::from(instr.immediate16())),
            OpKind::Immediate32 => Some(u64::from(instr.immediate32())),
            OpKind::Immediate64 => Some(instr.immediate64()),
            _ => None,
        }
    }

    fn read_vec(
        &self,
        instr: &Instruction,
        op: u32,
        bytes: usize,
        mem: &dyn MemoryAccess,
    ) -> Option<[u8; 32]> {
        let mut out = [0u8; 32];
        match instr.op_kind(op) {
            OpKind::Register => {
                let r = instr.op_register(op);
                let n = bytes.min(r.size()).min(32);
                out[..n].copy_from_slice(&self.ymm[r.number()][..n]);
                Some(out)
            }
            OpKind::Memory => {
                let addr = self.effective_addr(instr);
                if !mem.read_bytes(addr, &mut out[..bytes]) {
                    return None;
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn write_vec(&mut self, reg: Register, val: [u8; 32]) {
        if reg.size() == 16 {
            let mut low = [0u8; 16];
            low.copy_from_slice(&val[..16]);
            self.write_xmm_vex(reg, low);
        } else {
            self.write_ymm(reg, val);
        }
    }
}

/// IEEE-754 binary16 -> binary32 exact conversion (F16C `VCVTPH2PS`).
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = (u32::from(h >> 15)) << 31;
    let exp = u32::from((h >> 10) & 0x1F);
    let frac = u32::from(h & 0x03FF);
    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        let mut m = frac;
        let mut e: i32 = 127 - 14;
        while (m & 0x0400) == 0 {
            m <<= 1;
            e -= 1;
        }
        let f_exp = (e as u32) << 23;
        let f_frac = (m & 0x03FF) << 13;
        f32::from_bits(sign | f_exp | f_frac)
    } else if exp == 31 {
        if frac == 0 {
            f32::from_bits(sign | 0x7F80_0000)
        } else {
            f32::from_bits(sign | 0x7FC0_0000 | (frac << 13))
        }
    } else {
        f32::from_bits(sign | ((exp + 112) << 23) | (frac << 13))
    }
}

/// IEEE-754 binary32 -> binary16 exact conversion (F16C `VCVTPS2PH`).
pub fn f32_to_f16(v: f32, imm8: u8, mxcsr: u32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let frac = bits & 0x007F_FFFF;
    let rc = if (imm8 & 4) != 0 {
        ((mxcsr >> 13) & 3) as u8
    } else {
        imm8 & 3
    };

    if exp == 255 {
        if frac == 0 {
            return sign | 0x7C00;
        }
        return sign | 0x7E00 | ((frac >> 13) as u16);
    }

    let unbiased = exp - 127;
    let neg = sign != 0;

    let should_round_up = |lsb: u32, rem: u32, half: u32| -> bool {
        if rem == 0 {
            return false;
        }
        match rc {
            0 => rem > half || (rem == half && (lsb & 1) != 0),
            1 => neg,
            2 => !neg,
            _ => false,
        }
    };

    if unbiased > 15 {
        let to_inf = match rc {
            0 => true,
            1 => neg,
            2 => !neg,
            _ => false,
        };
        return sign | if to_inf { 0x7C00 } else { 0x7BFF };
    }

    if unbiased < -14 {
        if exp == 0 && frac == 0 {
            return sign;
        }
        let shift = (-14 - unbiased) as u32;
        if shift > 24 {
            let up = should_round_up(0, 1, 2);
            return sign | u16::from(up);
        }
        let sig = 0x0080_0000 | frac;
        let total_shift = shift + 13;
        let mant = if total_shift < 32 { sig >> total_shift } else { 0 };
        let rem_mask = if total_shift < 32 {
            (1u32 << total_shift) - 1
        } else {
            u32::MAX
        };
        let rem = sig & rem_mask;
        let half = if total_shift < 32 {
            1u32 << (total_shift - 1)
        } else {
            0x8000_0000
        };
        let mut res = mant;
        if should_round_up(res, rem, half) {
            res += 1;
        }
        return sign | (res as u16);
    }

    let h_exp = (unbiased + 15) as u32;
    let h_frac = frac >> 13;
    let rem = frac & 0x1FFF;
    let mut combined = (h_exp << 10) | h_frac;
    if should_round_up(combined, rem, 0x1000) {
        combined += 1;
    }
    sign | (combined as u16)
}

#[inline]
fn f32_at(b: &[u8; 32], lane: usize) -> f32 {
    let i = lane * 4;
    f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
#[inline]
fn put_f32(b: &mut [u8; 32], lane: usize, v: f32) {
    let i = lane * 4;
    b[i..i + 4].copy_from_slice(&v.to_le_bytes());
}
#[inline]
fn f64_at(b: &[u8; 32], lane: usize) -> f64 {
    let i = lane * 8;
    f64::from_le_bytes([
        b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4], b[i + 5], b[i + 6], b[i + 7],
    ])
}
#[inline]
fn put_f64(b: &mut [u8; 32], lane: usize, v: f64) {
    let i = lane * 8;
    b[i..i + 8].copy_from_slice(&v.to_le_bytes());
}
#[inline]
fn u16_at(b: &[u8; 32], lane: usize) -> u16 {
    let i = lane * 2;
    u16::from_le_bytes([b[i], b[i + 1]])
}
#[inline]
fn put_u16(b: &mut [u8; 32], lane: usize, v: u16) {
    let i = lane * 2;
    b[i..i + 2].copy_from_slice(&v.to_le_bytes());
}
#[inline]
fn u32_at(b: &[u8; 32], lane: usize) -> u32 {
    let i = lane * 4;
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
#[inline]
fn put_u32(b: &mut [u8; 32], lane: usize, v: u32) {
    let i = lane * 4;
    b[i..i + 4].copy_from_slice(&v.to_le_bytes());
}
#[inline]
fn u64_at(b: &[u8; 32], lane: usize) -> u64 {
    let i = lane * 8;
    u64::from_le_bytes([
        b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4], b[i + 5], b[i + 6], b[i + 7],
    ])
}
#[inline]
fn put_u64(b: &mut [u8; 32], lane: usize, v: u64) {
    let i = lane * 8;
    b[i..i + 8].copy_from_slice(&v.to_le_bytes());
}

fn mask_for_width(bits: u32) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

/// Returns `true` if `m` is handled by `kapemero-isa` (or by `victory-loader`'s
/// existing `console_insn`/`emulate_amd_only` handlers). Used by `--coverage`.
pub fn is_mnemonic_supported(m: Mnemonic) -> bool {
    if is_fma3(m) {
        return true;
    }
    matches!(
        m,
        // Handled by victory-loader's console_insn / emulate_amd_only
        Mnemonic::Clzero
            | Mnemonic::Clwb
            | Mnemonic::Monitorx
            | Mnemonic::Mwaitx
            | Mnemonic::Rdpru
            | Mnemonic::Extrq
            | Mnemonic::Insertq
            | Mnemonic::Movntss
            | Mnemonic::Movntsd
            // Silent traps
            | Mnemonic::Lzcnt
            | Mnemonic::Tzcnt
            // BMI1 / BMI2 / ADX / MOVBE / misc
            | Mnemonic::Andn
            | Mnemonic::Bextr
            | Mnemonic::Blsr
            | Mnemonic::Blsi
            | Mnemonic::Blsmsk
            | Mnemonic::Shlx
            | Mnemonic::Shrx
            | Mnemonic::Sarx
            | Mnemonic::Rorx
            | Mnemonic::Mulx
            | Mnemonic::Bzhi
            | Mnemonic::Pdep
            | Mnemonic::Pext
            | Mnemonic::Adcx
            | Mnemonic::Adox
            | Mnemonic::Movbe
            | Mnemonic::Rdrand
            | Mnemonic::Rdseed
            | Mnemonic::Clflushopt
            | Mnemonic::Rdpid
            // F16C
            | Mnemonic::Vcvtph2ps
            | Mnemonic::Vcvtps2ph
            // AVX2
            | Mnemonic::Vbroadcastss
            | Mnemonic::Vbroadcastsd
            | Mnemonic::Vbroadcasti128
            | Mnemonic::Vpbroadcastb
            | Mnemonic::Vpbroadcastw
            | Mnemonic::Vpbroadcastd
            | Mnemonic::Vpbroadcastq
            | Mnemonic::Vextracti128
            | Mnemonic::Vinserti128
            | Mnemonic::Vperm2i128
            | Mnemonic::Vpermq
            | Mnemonic::Vpermpd
            | Mnemonic::Vpermd
            | Mnemonic::Vpermps
            | Mnemonic::Vpxor
            | Mnemonic::Vpor
            | Mnemonic::Vpand
            | Mnemonic::Vpandn
            | Mnemonic::Vpblendd
            | Mnemonic::Vpblendw
            | Mnemonic::Vpblendvb
            | Mnemonic::Vpshufd
            | Mnemonic::Vpshufb
            | Mnemonic::Vpshuflw
            | Mnemonic::Vpshufhw
            | Mnemonic::Vpalignr
            | Mnemonic::Vpcmpeqb
            | Mnemonic::Vpcmpgtb
            | Mnemonic::Vpcmpeqw
            | Mnemonic::Vpcmpgtw
            | Mnemonic::Vpcmpeqd
            | Mnemonic::Vpcmpgtd
            | Mnemonic::Vpcmpeqq
            | Mnemonic::Vpcmpgtq
            | Mnemonic::Vpackssdw
            | Mnemonic::Vpackusdw
            | Mnemonic::Vpacksswb
            | Mnemonic::Vpackuswb
            | Mnemonic::Vpunpcklbw
            | Mnemonic::Vpunpckhbw
            | Mnemonic::Vpunpcklwd
            | Mnemonic::Vpunpckhwd
            | Mnemonic::Vpunpckldq
            | Mnemonic::Vpunpckhdq
            | Mnemonic::Vpunpcklqdq
            | Mnemonic::Vpunpckhqdq
            | Mnemonic::Vpmovsxbw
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
            | Mnemonic::Vpmovzxdq
            | Mnemonic::Vpmovmskb
            | Mnemonic::Vpaddb
            | Mnemonic::Vpsubb
            | Mnemonic::Vpaddsb
            | Mnemonic::Vpsubsb
            | Mnemonic::Vpaddusb
            | Mnemonic::Vpsubusb
            | Mnemonic::Vpminsb
            | Mnemonic::Vpmaxsb
            | Mnemonic::Vpminub
            | Mnemonic::Vpmaxub
            | Mnemonic::Vpavgb
            | Mnemonic::Vpaddw
            | Mnemonic::Vpsubw
            | Mnemonic::Vpaddsw
            | Mnemonic::Vpsubsw
            | Mnemonic::Vpaddusw
            | Mnemonic::Vpsubusw
            | Mnemonic::Vpmullw
            | Mnemonic::Vpmulhw
            | Mnemonic::Vpmulhuw
            | Mnemonic::Vpminsw
            | Mnemonic::Vpmaxsw
            | Mnemonic::Vpminuw
            | Mnemonic::Vpmaxuw
            | Mnemonic::Vpavgw
            | Mnemonic::Vpaddd
            | Mnemonic::Vpsubd
            | Mnemonic::Vpmulld
            | Mnemonic::Vpminsd
            | Mnemonic::Vpmaxsd
            | Mnemonic::Vpminud
            | Mnemonic::Vpmaxud
            | Mnemonic::Vpaddq
            | Mnemonic::Vpsubq
            | Mnemonic::Vpmuludq
            | Mnemonic::Vpmuldq
            | Mnemonic::Vpmaddwd
            | Mnemonic::Vpabsb
            | Mnemonic::Vpabsw
            | Mnemonic::Vpabsd
            | Mnemonic::Vphaddd
            | Mnemonic::Vphsubd
            | Mnemonic::Vphaddw
            | Mnemonic::Vphsubw
            | Mnemonic::Vphaddsw
            | Mnemonic::Vphsubsw
            | Mnemonic::Vpsllw
            | Mnemonic::Vpsrlw
            | Mnemonic::Vpsraw
            | Mnemonic::Vpslld
            | Mnemonic::Vpsrld
            | Mnemonic::Vpsrad
            | Mnemonic::Vpsllq
            | Mnemonic::Vpsrlq
            | Mnemonic::Vpslldq
            | Mnemonic::Vpsrldq
            | Mnemonic::Vpsllvd
            | Mnemonic::Vpsrlvd
            | Mnemonic::Vpsravd
            | Mnemonic::Vpsllvq
            | Mnemonic::Vpsrlvq
            | Mnemonic::Vpmaskmovd
            | Mnemonic::Vpmaskmovq
            | Mnemonic::Vpgatherdd
            | Mnemonic::Vgatherdps
            | Mnemonic::Vpgatherdq
            | Mnemonic::Vgatherdpd
            | Mnemonic::Vpgatherqd
            | Mnemonic::Vgatherqps
            | Mnemonic::Vpgatherqq
            | Mnemonic::Vgatherqpd
            | Mnemonic::Vmovntdqa
            | Mnemonic::Vpsadbw
            | Mnemonic::Vmpsadbw
            | Mnemonic::Vpmaddubsw
            | Mnemonic::Vpmulhrsw
            | Mnemonic::Vpsignb
            | Mnemonic::Vpsignw
            | Mnemonic::Vpsignd
    )
}

/// Emulates one instruction unsupported on Sandy Bridge.
/// Returns `true` if emulated (and advances `state.rip = instr.next_ip()`).
pub fn emulate(state: &mut CpuState, instr: &Instruction, mem: &mut dyn MemoryAccess) -> bool {
    let ok = match instr.mnemonic() {
        // ====================================================================
        // 1. SILENT CORRUPTION TRAPS: LZCNT / TZCNT
        // ====================================================================
        Mnemonic::Lzcnt | Mnemonic::Tzcnt => {
            let dst = instr.op0_register();
            let width_bytes = dst.size();
            let bits = (width_bytes * 8) as u32;
            let Some(src_raw) = state.read_gpr_or_mem(instr, 1, width_bytes, mem) else {
                return false;
            };
            let mask = mask_for_width(bits);
            let src = src_raw & mask;
            let res = if src == 0 {
                u64::from(bits)
            } else if instr.mnemonic() == Mnemonic::Lzcnt {
                u64::from(src.leading_zeros() - (64 - bits))
            } else {
                u64::from(src.trailing_zeros())
            };
            state.write_gpr(dst, res);
            state.set_flag(CF, src == 0);
            state.set_flag(ZF, res == 0);
            true
        }

        // ====================================================================
        // 2. BMI1: ANDN, BEXTR, BLSR, BLSI, BLSMSK
        // ====================================================================
        Mnemonic::Andn => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let bits = (wb * 8) as u32;
            let mask = mask_for_width(bits);
            let s1 = state.read_gpr(instr.op1_register()) & mask;
            let Some(s2) = state.read_gpr_or_mem(instr, 2, wb, mem) else {
                return false;
            };
            let res = (!s1) & (s2 & mask);
            state.write_gpr(dst, res);
            state.set_flag(SF, (res >> (bits - 1)) & 1 != 0);
            state.set_flag(ZF, res == 0);
            state.set_flag(CF, false);
            state.set_flag(OF, false);
            true
        }
        Mnemonic::Bextr => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let bits = (wb * 8) as u32;
            let mask = mask_for_width(bits);
            let Some(src) = state.read_gpr_or_mem(instr, 1, wb, mem) else {
                return false;
            };
            let Some(ctrl) = state.read_gpr_or_mem(instr, 2, wb, mem) else {
                return false;
            };
            let start = (ctrl & 0xFF) as u32;
            let len = ((ctrl >> 8) & 0xFF) as u32;
            let val = src & mask;
            let res = if start >= bits || len == 0 {
                0
            } else {
                let shifted = val >> start;
                if len >= bits {
                    shifted
                } else {
                    shifted & ((1u64 << len) - 1)
                }
            };
            state.write_gpr(dst, res);
            state.set_flag(ZF, res == 0);
            state.set_flag(CF, false);
            state.set_flag(OF, false);
            true
        }
        Mnemonic::Blsr | Mnemonic::Blsi | Mnemonic::Blsmsk => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let bits = (wb * 8) as u32;
            let mask = mask_for_width(bits);
            let Some(src_raw) = state.read_gpr_or_mem(instr, 1, wb, mem) else {
                return false;
            };
            let src = src_raw & mask;
            let (res, cf, zf) = match instr.mnemonic() {
                Mnemonic::Blsr => {
                    let r = (src & src.wrapping_sub(1)) & mask;
                    (r, src == 0, r == 0)
                }
                Mnemonic::Blsi => {
                    let r = (src & src.wrapping_neg()) & mask;
                    (r, src != 0, r == 0)
                }
                Mnemonic::Blsmsk => {
                    let r = (src ^ src.wrapping_sub(1)) & mask;
                    (r, src == 0, false)
                }
                _ => unreachable!(),
            };
            state.write_gpr(dst, res);
            state.set_flag(SF, (res >> (bits - 1)) & 1 != 0);
            state.set_flag(ZF, zf);
            state.set_flag(CF, cf);
            state.set_flag(OF, false);
            true
        }

        // ====================================================================
        // 3. BMI2: SHLX, SHRX, SARX, RORX, MULX, BZHI, PDEP, PEXT
        // ====================================================================
        Mnemonic::Shlx | Mnemonic::Shrx | Mnemonic::Sarx | Mnemonic::Rorx => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let bits = (wb * 8) as u32;
            let Some(src) = state.read_gpr_or_mem(instr, 1, wb, mem) else {
                return false;
            };
            let Some(cnt_raw) = state.read_gpr_or_mem(instr, 2, wb, mem) else {
                return false;
            };
            let cnt = (cnt_raw as u32) & (bits - 1);
            let res = match (instr.mnemonic(), bits) {
                (Mnemonic::Shlx, 32) => u64::from((src as u32).wrapping_shl(cnt)),
                (Mnemonic::Shlx, _) => src.wrapping_shl(cnt),
                (Mnemonic::Shrx, 32) => u64::from((src as u32).wrapping_shr(cnt)),
                (Mnemonic::Shrx, _) => src.wrapping_shr(cnt),
                (Mnemonic::Sarx, 32) => u64::from(((src as i32).wrapping_shr(cnt)) as u32),
                (Mnemonic::Sarx, _) => ((src as i64).wrapping_shr(cnt)) as u64,
                (Mnemonic::Rorx, 32) => u64::from((src as u32).rotate_right(cnt)),
                (Mnemonic::Rorx, _) => src.rotate_right(cnt),
                _ => return false,
            };
            state.write_gpr(dst, res);
            true
        }
        Mnemonic::Mulx => {
            let hi_reg = instr.op0_register();
            let lo_reg = instr.op1_register();
            let wb = hi_reg.size();
            let Some(src2) = state.read_gpr_or_mem(instr, 2, wb, mem) else {
                return false;
            };
            let (lo, hi) = if wb == 4 {
                let a = (state.gpr[2] & 0xFFFF_FFFF) as u64;
                let b = src2 & 0xFFFF_FFFF;
                let prod = a * b;
                (prod & 0xFFFF_FFFF, prod >> 32)
            } else {
                let a = u128::from(state.gpr[2]);
                let b = u128::from(src2);
                let prod = a * b;
                (prod as u64, (prod >> 64) as u64)
            };
            state.write_gpr(lo_reg, lo);
            state.write_gpr(hi_reg, hi);
            true
        }
        Mnemonic::Bzhi => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let bits = (wb * 8) as u32;
            let mask = mask_for_width(bits);
            let Some(s1) = state.read_gpr_or_mem(instr, 1, wb, mem) else {
                return false;
            };
            let idx = (state.read_gpr(instr.op2_register()) & 0xFF) as u32;
            let val = s1 & mask;
            let (res, cf) = if idx >= bits {
                (val, true)
            } else {
                (val & ((1u64 << idx) - 1), false)
            };
            state.write_gpr(dst, res);
            state.set_flag(SF, (res >> (bits - 1)) & 1 != 0);
            state.set_flag(ZF, res == 0);
            state.set_flag(CF, cf);
            state.set_flag(OF, false);
            true
        }
        Mnemonic::Pdep | Mnemonic::Pext => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let bits = (wb * 8) as u32;
            let mask_w = mask_for_width(bits);
            let src = state.read_gpr(instr.op1_register()) & mask_w;
            let Some(m_raw) = state.read_gpr_or_mem(instr, 2, wb, mem) else {
                return false;
            };
            let m = m_raw & mask_w;
            let mut res = 0u64;
            if instr.mnemonic() == Mnemonic::Pdep {
                let mut k = 0u32;
                for i in 0..bits {
                    if (m >> i) & 1 != 0 {
                        if (src >> k) & 1 != 0 {
                            res |= 1u64 << i;
                        }
                        k += 1;
                    }
                }
            } else {
                let mut k = 0u32;
                for i in 0..bits {
                    if (m >> i) & 1 != 0 {
                        if (src >> i) & 1 != 0 {
                            res |= 1u64 << k;
                        }
                        k += 1;
                    }
                }
            }
            state.write_gpr(dst, res);
            true
        }

        // ====================================================================
        // 4. ADX, MOVBE, RDRAND/RDSEED, CLFLUSHOPT, RDPID
        // ====================================================================
        Mnemonic::Adcx | Mnemonic::Adox => {
            let dst = instr.op0_register();
            let wb = dst.size();
            let flag = if instr.mnemonic() == Mnemonic::Adcx { CF } else { OF };
            let carry_in = u128::from((state.rflags & flag) != 0);
            let a = state.read_gpr(dst);
            let Some(b) = state.read_gpr_or_mem(instr, 1, wb, mem) else {
                return false;
            };
            let (res, carry_out) = if wb == 4 {
                let sum = u128::from(a as u32) + u128::from(b as u32) + carry_in;
                ((sum & 0xFFFF_FFFF) as u64, (sum >> 32) != 0)
            } else {
                let sum = u128::from(a) + u128::from(b) + carry_in;
                (sum as u64, (sum >> 64) != 0)
            };
            state.write_gpr(dst, res);
            state.set_flag(flag, carry_out);
            true
        }
        Mnemonic::Movbe => {
            if instr.op0_kind() == OpKind::Register {
                let dst = instr.op0_register();
                let wb = dst.size();
                let Some(v) = state.read_gpr_or_mem(instr, 1, wb, mem) else {
                    return false;
                };
                let swapped = match wb {
                    2 => u64::from((v as u16).swap_bytes()),
                    4 => u64::from((v as u32).swap_bytes()),
                    8 => v.swap_bytes(),
                    _ => return false,
                };
                state.write_gpr(dst, swapped);
                true
            } else {
                let src = instr.op1_register();
                let wb = src.size();
                let v = state.read_gpr(src);
                let addr = state.effective_addr(instr);
                match wb {
                    2 => mem.write_bytes(addr, &(v as u16).swap_bytes().to_le_bytes()),
                    4 => mem.write_bytes(addr, &(v as u32).swap_bytes().to_le_bytes()),
                    8 => mem.write_bytes(addr, &v.swap_bytes().to_le_bytes()),
                    _ => false,
                }
            }
        }
        Mnemonic::Rdrand | Mnemonic::Rdseed => {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEED: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
            let dst = instr.op0_register();
            let mut z = SEED.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            state.write_gpr(dst, z);
            state.set_flag(CF, true);
            state.set_flag(OF | SF | ZF | AF | PF, false);
            true
        }
        Mnemonic::Clflushopt => true,
        Mnemonic::Rdpid => {
            state.write_gpr(instr.op0_register(), 0);
            true
        }

        // ====================================================================
        // 5. F16C: VCVTPH2PS / VCVTPS2PH
        // ====================================================================
        Mnemonic::Vcvtph2ps => {
            let dst = instr.op0_register();
            let lanes = dst.size() / 4;
            let Some(src) = state.read_vec(instr, 1, lanes * 2, mem) else {
                return false;
            };
            let mut out = [0u8; 32];
            for i in 0..lanes {
                put_f32(&mut out, i, f16_to_f32(u16_at(&src, i)));
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vcvtps2ph => {
            let src_reg = instr.op1_register();
            let lanes = src_reg.size() / 4;
            let src = state.read_ymm(src_reg);
            let imm8 = instr.immediate8();
            let mut out = [0u8; 32];
            for i in 0..lanes {
                put_u16(&mut out, i, f32_to_f16(f32_at(&src, i), imm8, state.mxcsr));
            }
            if instr.op0_kind() == OpKind::Register {
                let mut low = [0u8; 16];
                low.copy_from_slice(&out[..16]);
                state.write_xmm_vex(instr.op0_register(), low);
                true
            } else {
                let addr = state.effective_addr(instr);
                mem.write_bytes(addr, &out[..lanes * 2])
            }
        }

        // ====================================================================
        // 6. FMA3
        // ====================================================================
        m if is_fma3(m) => emulate_fma3(state, instr, mem),

        // ====================================================================
        // 7. AVX2
        // ====================================================================
        _ => emulate_avx2(state, instr, mem),
    };

    if ok {
        state.rip = instr.next_ip();
    }
    ok
}

fn is_fma3(m: Mnemonic) -> bool {
    matches!(
        m,
        Mnemonic::Vfmadd132ps | Mnemonic::Vfmadd213ps | Mnemonic::Vfmadd231ps
            | Mnemonic::Vfmadd132pd | Mnemonic::Vfmadd213pd | Mnemonic::Vfmadd231pd
            | Mnemonic::Vfmadd132ss | Mnemonic::Vfmadd213ss | Mnemonic::Vfmadd231ss
            | Mnemonic::Vfmadd132sd | Mnemonic::Vfmadd213sd | Mnemonic::Vfmadd231sd
            | Mnemonic::Vfmsub132ps | Mnemonic::Vfmsub213ps | Mnemonic::Vfmsub231ps
            | Mnemonic::Vfmsub132pd | Mnemonic::Vfmsub213pd | Mnemonic::Vfmsub231pd
            | Mnemonic::Vfmsub132ss | Mnemonic::Vfmsub213ss | Mnemonic::Vfmsub231ss
            | Mnemonic::Vfmsub132sd | Mnemonic::Vfmsub213sd | Mnemonic::Vfmsub231sd
            | Mnemonic::Vfnmadd132ps | Mnemonic::Vfnmadd213ps | Mnemonic::Vfnmadd231ps
            | Mnemonic::Vfnmadd132pd | Mnemonic::Vfnmadd213pd | Mnemonic::Vfnmadd231pd
            | Mnemonic::Vfnmadd132ss | Mnemonic::Vfnmadd213ss | Mnemonic::Vfnmadd231ss
            | Mnemonic::Vfnmadd132sd | Mnemonic::Vfnmadd213sd | Mnemonic::Vfnmadd231sd
            | Mnemonic::Vfnmsub132ps | Mnemonic::Vfnmsub213ps | Mnemonic::Vfnmsub231ps
            | Mnemonic::Vfnmsub132pd | Mnemonic::Vfnmsub213pd | Mnemonic::Vfnmsub231pd
            | Mnemonic::Vfnmsub132ss | Mnemonic::Vfnmsub213ss | Mnemonic::Vfnmsub231ss
            | Mnemonic::Vfnmsub132sd | Mnemonic::Vfnmsub213sd | Mnemonic::Vfnmsub231sd
            | Mnemonic::Vfmaddsub132ps | Mnemonic::Vfmaddsub213ps | Mnemonic::Vfmaddsub231ps
            | Mnemonic::Vfmaddsub132pd | Mnemonic::Vfmaddsub213pd | Mnemonic::Vfmaddsub231pd
            | Mnemonic::Vfmsubadd132ps | Mnemonic::Vfmsubadd213ps | Mnemonic::Vfmsubadd231ps
            | Mnemonic::Vfmsubadd132pd | Mnemonic::Vfmsubadd213pd | Mnemonic::Vfmsubadd231pd
    )
}

fn emulate_fma3(state: &mut CpuState, instr: &Instruction, mem: &dyn MemoryAccess) -> bool {
    #[derive(Clone, Copy)]
    enum Order { O132, O213, O231 }
    #[derive(Clone, Copy)]
    enum Op { Madd, Msub, Nmadd, Nmsub, Maddsub, Msubadd }
    #[derive(Clone, Copy)]
    enum Kind { Ps, Pd, Ss, Sd }

    use Kind::*;
    use Op::*;
    use Order::*;

    let (op, order, kind) = match instr.mnemonic() {
        Mnemonic::Vfmadd132ps => (Madd, O132, Ps),
        Mnemonic::Vfmadd213ps => (Madd, O213, Ps),
        Mnemonic::Vfmadd231ps => (Madd, O231, Ps),
        Mnemonic::Vfmadd132pd => (Madd, O132, Pd),
        Mnemonic::Vfmadd213pd => (Madd, O213, Pd),
        Mnemonic::Vfmadd231pd => (Madd, O231, Pd),
        Mnemonic::Vfmadd132ss => (Madd, O132, Ss),
        Mnemonic::Vfmadd213ss => (Madd, O213, Ss),
        Mnemonic::Vfmadd231ss => (Madd, O231, Ss),
        Mnemonic::Vfmadd132sd => (Madd, O132, Sd),
        Mnemonic::Vfmadd213sd => (Madd, O213, Sd),
        Mnemonic::Vfmadd231sd => (Madd, O231, Sd),

        Mnemonic::Vfmsub132ps => (Msub, O132, Ps),
        Mnemonic::Vfmsub213ps => (Msub, O213, Ps),
        Mnemonic::Vfmsub231ps => (Msub, O231, Ps),
        Mnemonic::Vfmsub132pd => (Msub, O132, Pd),
        Mnemonic::Vfmsub213pd => (Msub, O213, Pd),
        Mnemonic::Vfmsub231pd => (Msub, O231, Pd),
        Mnemonic::Vfmsub132ss => (Msub, O132, Ss),
        Mnemonic::Vfmsub213ss => (Msub, O213, Ss),
        Mnemonic::Vfmsub231ss => (Msub, O231, Ss),
        Mnemonic::Vfmsub132sd => (Msub, O132, Sd),
        Mnemonic::Vfmsub213sd => (Msub, O213, Sd),
        Mnemonic::Vfmsub231sd => (Msub, O231, Sd),

        Mnemonic::Vfnmadd132ps => (Nmadd, O132, Ps),
        Mnemonic::Vfnmadd213ps => (Nmadd, O213, Ps),
        Mnemonic::Vfnmadd231ps => (Nmadd, O231, Ps),
        Mnemonic::Vfnmadd132pd => (Nmadd, O132, Pd),
        Mnemonic::Vfnmadd213pd => (Nmadd, O213, Pd),
        Mnemonic::Vfnmadd231pd => (Nmadd, O231, Pd),
        Mnemonic::Vfnmadd132ss => (Nmadd, O132, Ss),
        Mnemonic::Vfnmadd213ss => (Nmadd, O213, Ss),
        Mnemonic::Vfnmadd231ss => (Nmadd, O231, Ss),
        Mnemonic::Vfnmadd132sd => (Nmadd, O132, Sd),
        Mnemonic::Vfnmadd213sd => (Nmadd, O213, Sd),
        Mnemonic::Vfnmadd231sd => (Nmadd, O231, Sd),

        Mnemonic::Vfnmsub132ps => (Nmsub, O132, Ps),
        Mnemonic::Vfnmsub213ps => (Nmsub, O213, Ps),
        Mnemonic::Vfnmsub231ps => (Nmsub, O231, Ps),
        Mnemonic::Vfnmsub132pd => (Nmsub, O132, Pd),
        Mnemonic::Vfnmsub213pd => (Nmsub, O213, Pd),
        Mnemonic::Vfnmsub231pd => (Nmsub, O231, Pd),
        Mnemonic::Vfnmsub132ss => (Nmsub, O132, Ss),
        Mnemonic::Vfnmsub213ss => (Nmsub, O213, Ss),
        Mnemonic::Vfnmsub231ss => (Nmsub, O231, Ss),
        Mnemonic::Vfnmsub132sd => (Nmsub, O132, Sd),
        Mnemonic::Vfnmsub213sd => (Nmsub, O213, Sd),
        Mnemonic::Vfnmsub231sd => (Nmsub, O231, Sd),

        Mnemonic::Vfmaddsub132ps => (Maddsub, O132, Ps),
        Mnemonic::Vfmaddsub213ps => (Maddsub, O213, Ps),
        Mnemonic::Vfmaddsub231ps => (Maddsub, O231, Ps),
        Mnemonic::Vfmaddsub132pd => (Maddsub, O132, Pd),
        Mnemonic::Vfmaddsub213pd => (Maddsub, O213, Pd),
        Mnemonic::Vfmaddsub231pd => (Maddsub, O231, Pd),

        Mnemonic::Vfmsubadd132ps => (Msubadd, O132, Ps),
        Mnemonic::Vfmsubadd213ps => (Msubadd, O213, Ps),
        Mnemonic::Vfmsubadd231ps => (Msubadd, O231, Ps),
        Mnemonic::Vfmsubadd132pd => (Msubadd, O132, Pd),
        Mnemonic::Vfmsubadd213pd => (Msubadd, O213, Pd),
        Mnemonic::Vfmsubadd231pd => (Msubadd, O231, Pd),
        _ => return false,
    };

    let dst = instr.op0_register();
    let v1 = state.read_ymm(dst);
    let v2 = state.read_ymm(instr.op1_register());
    let mem_bytes = match kind {
        Ss => 4,
        Sd => 8,
        Ps | Pd => dst.size(),
    };
    let Some(v3) = state.read_vec(instr, 2, mem_bytes, mem) else {
        return false;
    };

    let eval_f32 = |a: f32, b: f32, c: f32, lane: usize| -> f32 {
        match op {
            Madd => a.mul_add(b, c),
            Msub => a.mul_add(b, -c),
            Nmadd => (-a).mul_add(b, c),
            Nmsub => (-a).mul_add(b, -c),
            Maddsub => if lane & 1 == 1 { a.mul_add(b, c) } else { a.mul_add(b, -c) },
            Msubadd => if lane & 1 == 1 { a.mul_add(b, -c) } else { a.mul_add(b, c) },
        }
    };
    let eval_f64 = |a: f64, b: f64, c: f64, lane: usize| -> f64 {
        match op {
            Madd => a.mul_add(b, c),
            Msub => a.mul_add(b, -c),
            Nmadd => (-a).mul_add(b, c),
            Nmsub => (-a).mul_add(b, -c),
            Maddsub => if lane & 1 == 1 { a.mul_add(b, c) } else { a.mul_add(b, -c) },
            Msubadd => if lane & 1 == 1 { a.mul_add(b, -c) } else { a.mul_add(b, c) },
        }
    };

    match kind {
        Ss => {
            let mut out = v1;
            let (o1, o2, o3) = (f32_at(&v1, 0), f32_at(&v2, 0), f32_at(&v3, 0));
            let (a, b, c) = match order {
                O132 => (o1, o3, o2),
                O213 => (o2, o1, o3),
                O231 => (o2, o3, o1),
            };
            put_f32(&mut out, 0, eval_f32(a, b, c, 0));
            let mut low = [0u8; 16];
            low.copy_from_slice(&out[..16]);
            state.write_xmm_vex(dst, low);
        }
        Sd => {
            let mut out = v1;
            let (o1, o2, o3) = (f64_at(&v1, 0), f64_at(&v2, 0), f64_at(&v3, 0));
            let (a, b, c) = match order {
                O132 => (o1, o3, o2),
                O213 => (o2, o1, o3),
                O231 => (o2, o3, o1),
            };
            put_f64(&mut out, 0, eval_f64(a, b, c, 0));
            let mut low = [0u8; 16];
            low.copy_from_slice(&out[..16]);
            state.write_xmm_vex(dst, low);
        }
        Ps => {
            let lanes = dst.size() / 4;
            let mut out = [0u8; 32];
            for i in 0..lanes {
                let (o1, o2, o3) = (f32_at(&v1, i), f32_at(&v2, i), f32_at(&v3, i));
                let (a, b, c) = match order {
                    O132 => (o1, o3, o2),
                    O213 => (o2, o1, o3),
                    O231 => (o2, o3, o1),
                };
                put_f32(&mut out, i, eval_f32(a, b, c, i));
            }
            state.write_vec(dst, out);
        }
        Pd => {
            let lanes = dst.size() / 8;
            let mut out = [0u8; 32];
            for i in 0..lanes {
                let (o1, o2, o3) = (f64_at(&v1, i), f64_at(&v2, i), f64_at(&v3, i));
                let (a, b, c) = match order {
                    O132 => (o1, o3, o2),
                    O213 => (o2, o1, o3),
                    O231 => (o2, o3, o1),
                };
                put_f64(&mut out, i, eval_f64(a, b, c, i));
            }
            state.write_vec(dst, out);
        }
    }
    true
}

fn emulate_avx2(state: &mut CpuState, instr: &Instruction, mem: &mut dyn MemoryAccess) -> bool {
    let m = instr.mnemonic();
    match m {
        // ---- Broadcasts ----
        Mnemonic::Vbroadcastss | Mnemonic::Vpbroadcastd => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, 4, mem) else { return false };
            let v = u32_at(&src, 0);
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 4) {
                put_u32(&mut out, i, v);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vbroadcastsd | Mnemonic::Vpbroadcastq => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, 8, mem) else { return false };
            let v = u64_at(&src, 0);
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 8) {
                put_u64(&mut out, i, v);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpbroadcastb => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, 1, mem) else { return false };
            let mut out = [0u8; 32];
            out[..dst.size()].fill(src[0]);
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpbroadcastw => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, 2, mem) else { return false };
            let v = u16_at(&src, 0);
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 2) {
                put_u16(&mut out, i, v);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vbroadcasti128 => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, 16, mem) else { return false };
            let mut out = [0u8; 32];
            out[0..16].copy_from_slice(&src[0..16]);
            out[16..32].copy_from_slice(&src[0..16]);
            state.write_ymm(dst, out);
            true
        }

        // ---- 128-bit lane extract/insert/perm ----
        Mnemonic::Vextracti128 => {
            let src = state.read_ymm(instr.op1_register());
            let lane = usize::from(instr.immediate8() & 1) * 16;
            let mut part = [0u8; 16];
            part.copy_from_slice(&src[lane..lane + 16]);
            if instr.op0_kind() == OpKind::Register {
                state.write_xmm_vex(instr.op0_register(), part);
                true
            } else {
                mem.write_bytes(state.effective_addr(instr), &part)
            }
        }
        Mnemonic::Vinserti128 => {
            let dst = instr.op0_register();
            let mut out = state.read_ymm(instr.op1_register());
            let Some(src) = state.read_vec(instr, 2, 16, mem) else { return false };
            let lane = usize::from(instr.immediate8() & 1) * 16;
            out[lane..lane + 16].copy_from_slice(&src[..16]);
            state.write_ymm(dst, out);
            true
        }
        Mnemonic::Vperm2i128 => {
            let dst = instr.op0_register();
            let s1 = state.read_ymm(instr.op1_register());
            let Some(s2) = state.read_vec(instr, 2, 32, mem) else { return false };
            let imm = instr.immediate8();
            let mut out = [0u8; 32];
            for (half, ctrl) in [(0usize, imm & 0xF), (16usize, (imm >> 4) & 0xF)] {
                if (ctrl & 8) != 0 {
                    out[half..half + 16].fill(0);
                } else {
                    let src = match ctrl & 3 {
                        0 => &s1[0..16],
                        1 => &s1[16..32],
                        2 => &s2[0..16],
                        _ => &s2[16..32],
                    };
                    out[half..half + 16].copy_from_slice(src);
                }
            }
            state.write_ymm(dst, out);
            true
        }

        // ---- Cross-lane Permutes ----
        Mnemonic::Vpermq | Mnemonic::Vpermpd => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, 32, mem) else { return false };
            let imm = instr.immediate8();
            let mut out = [0u8; 32];
            for i in 0..4 {
                let sel = usize::from((imm >> (i * 2)) & 3);
                put_u64(&mut out, i, u64_at(&src, sel));
            }
            state.write_ymm(dst, out);
            true
        }
        Mnemonic::Vpermd | Mnemonic::Vpermps => {
            let dst = instr.op0_register();
            let idx = state.read_ymm(instr.op1_register());
            let Some(src) = state.read_vec(instr, 2, 32, mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..8 {
                let sel = (u32_at(&idx, i) & 7) as usize;
                put_u32(&mut out, i, u32_at(&src, sel));
            }
            state.write_ymm(dst, out);
            true
        }

        // ---- Bitwise 256-bit ----
        Mnemonic::Vpxor | Mnemonic::Vpor | Mnemonic::Vpand | Mnemonic::Vpandn => {
            let dst = instr.op0_register();
            let n = dst.size();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, n, mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..n {
                out[i] = match m {
                    Mnemonic::Vpxor => a[i] ^ b[i],
                    Mnemonic::Vpor => a[i] | b[i],
                    Mnemonic::Vpand => a[i] & b[i],
                    Mnemonic::Vpandn => (!a[i]) & b[i],
                    _ => unreachable!(),
                };
            }
            state.write_vec(dst, out);
            true
        }

        // ---- Blends & Shuffles ----
        Mnemonic::Vpblendd => {
            let dst = instr.op0_register();
            let n = dst.size();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, n, mem) else { return false };
            let imm = instr.immediate8();
            let mut out = [0u8; 32];
            for i in 0..(n / 4) {
                let v = if ((imm >> i) & 1) != 0 { u32_at(&b, i) } else { u32_at(&a, i) };
                put_u32(&mut out, i, v);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpblendw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let imm = instr.immediate8();
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 2) {
                let v = if ((imm >> (i & 7)) & 1) != 0 { u16_at(&b, i) } else { u16_at(&a, i) };
                put_u16(&mut out, i, v);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpblendvb => {
            let dst = instr.op0_register();
            let n = dst.size();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, n, mem) else { return false };
            let mask = state.read_ymm(instr.op3_register());
            let mut out = [0u8; 32];
            for i in 0..n {
                out[i] = if (mask[i] & 0x80) != 0 { b[i] } else { a[i] };
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpshufd => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, dst.size(), mem) else { return false };
            let imm = instr.immediate8();
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let base = half * 4;
                for i in 0..4 {
                    let sel = usize::from((imm >> (i * 2)) & 3);
                    put_u32(&mut out, base + i, u32_at(&src, base + sel));
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpshufb => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let base = half * 16;
                for i in 0..16 {
                    let ctrl = b[base + i];
                    out[base + i] = if (ctrl & 0x80) != 0 {
                        0
                    } else {
                        a[base + usize::from(ctrl & 0x0F)]
                    };
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpshuflw | Mnemonic::Vpshufhw => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, dst.size(), mem) else { return false };
            let imm = instr.immediate8();
            let mut out = src;
            let off = if m == Mnemonic::Vpshufhw { 4 } else { 0 };
            for half in 0..(dst.size() / 16) {
                let base = half * 8 + off;
                for i in 0..4 {
                    let sel = usize::from((imm >> (i * 2)) & 3);
                    put_u16(&mut out, base + i, u16_at(&src, base + sel));
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpalignr => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let shift = usize::from(instr.immediate8());
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let base = half * 16;
                let mut cat = [0u8; 32];
                cat[0..16].copy_from_slice(&b[base..base + 16]);
                cat[16..32].copy_from_slice(&a[base..base + 16]);
                for i in 0..16 {
                    out[base + i] = if shift + i < 32 { cat[shift + i] } else { 0 };
                }
            }
            state.write_vec(dst, out);
            true
        }

        // ---- Compares ----
        Mnemonic::Vpcmpeqb | Mnemonic::Vpcmpgtb => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..dst.size() {
                let hit = if m == Mnemonic::Vpcmpeqb { a[i] == b[i] } else { (a[i] as i8) > (b[i] as i8) };
                out[i] = if hit { 0xFF } else { 0 };
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpcmpeqw | Mnemonic::Vpcmpgtw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 2) {
                let (x, y) = (u16_at(&a, i), u16_at(&b, i));
                let hit = if m == Mnemonic::Vpcmpeqw { x == y } else { (x as i16) > (y as i16) };
                put_u16(&mut out, i, if hit { 0xFFFF } else { 0 });
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpcmpeqd | Mnemonic::Vpcmpgtd => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 4) {
                let (x, y) = (u32_at(&a, i), u32_at(&b, i));
                let hit = if m == Mnemonic::Vpcmpeqd { x == y } else { (x as i32) > (y as i32) };
                put_u32(&mut out, i, if hit { 0xFFFF_FFFF } else { 0 });
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpcmpeqq | Mnemonic::Vpcmpgtq => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 8) {
                let (x, y) = (u64_at(&a, i), u64_at(&b, i));
                let hit = if m == Mnemonic::Vpcmpeqq { x == y } else { (x as i64) > (y as i64) };
                put_u64(&mut out, i, if hit { u64::MAX } else { 0 });
            }
            state.write_vec(dst, out);
            true
        }

        // ---- Pack / Unpack ----
        Mnemonic::Vpackssdw | Mnemonic::Vpackusdw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let src_base = half * 4;
                let dst_base = half * 8;
                for i in 0..4 {
                    let x = u32_at(&a, src_base + i) as i32;
                    let y = u32_at(&b, src_base + i) as i32;
                    let (px, py) = if m == Mnemonic::Vpackssdw {
                        (
                            x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16 as u16,
                            y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16 as u16,
                        )
                    } else {
                        (
                            x.clamp(0, i32::from(u16::MAX)) as u16,
                            y.clamp(0, i32::from(u16::MAX)) as u16,
                        )
                    };
                    put_u16(&mut out, dst_base + i, px);
                    put_u16(&mut out, dst_base + 4 + i, py);
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpacksswb | Mnemonic::Vpackuswb => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let src_base = half * 8;
                let dst_base = half * 16;
                for i in 0..8 {
                    let x = u16_at(&a, src_base + i) as i16;
                    let y = u16_at(&b, src_base + i) as i16;
                    let (px, py) = if m == Mnemonic::Vpacksswb {
                        (
                            x.clamp(i16::from(i8::MIN), i16::from(i8::MAX)) as i8 as u8,
                            y.clamp(i16::from(i8::MIN), i16::from(i8::MAX)) as i8 as u8,
                        )
                    } else {
                        (
                            x.clamp(0, i16::from(u8::MAX)) as u8,
                            y.clamp(0, i16::from(u8::MAX)) as u8,
                        )
                    };
                    out[dst_base + i] = px;
                    out[dst_base + 8 + i] = py;
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpunpcklbw | Mnemonic::Vpunpckhbw
        | Mnemonic::Vpunpcklwd | Mnemonic::Vpunpckhwd
        | Mnemonic::Vpunpckldq | Mnemonic::Vpunpckhdq
        | Mnemonic::Vpunpcklqdq | Mnemonic::Vpunpckhqdq => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let (elem, high) = match m {
                Mnemonic::Vpunpcklbw => (1, false),
                Mnemonic::Vpunpckhbw => (1, true),
                Mnemonic::Vpunpcklwd => (2, false),
                Mnemonic::Vpunpckhwd => (2, true),
                Mnemonic::Vpunpckldq => (4, false),
                Mnemonic::Vpunpckhdq => (4, true),
                Mnemonic::Vpunpcklqdq => (8, false),
                Mnemonic::Vpunpckhqdq => (8, true),
                _ => unreachable!(),
            };
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let base = half * 16;
                let src_off = if high { 8 } else { 0 };
                let count = 8 / elem;
                for i in 0..count {
                    let s = base + src_off + i * elem;
                    let d = base + i * 2 * elem;
                    out[d..d + elem].copy_from_slice(&a[s..s + elem]);
                    out[d + elem..d + 2 * elem].copy_from_slice(&b[s..s + elem]);
                }
            }
            state.write_vec(dst, out);
            true
        }

        // ---- Sign/Zero Extend ----
        Mnemonic::Vpmovsxbw | Mnemonic::Vpmovsxbd | Mnemonic::Vpmovsxbq
        | Mnemonic::Vpmovsxwd | Mnemonic::Vpmovsxwq | Mnemonic::Vpmovsxdq
        | Mnemonic::Vpmovzxbw | Mnemonic::Vpmovzxbd | Mnemonic::Vpmovzxbq
        | Mnemonic::Vpmovzxwd | Mnemonic::Vpmovzxwq | Mnemonic::Vpmovzxdq => {
            let dst = instr.op0_register();
            let (src_w, dst_w, signed) = match m {
                Mnemonic::Vpmovsxbw => (1usize, 2usize, true),
                Mnemonic::Vpmovsxbd => (1, 4, true),
                Mnemonic::Vpmovsxbq => (1, 8, true),
                Mnemonic::Vpmovsxwd => (2, 4, true),
                Mnemonic::Vpmovsxwq => (2, 8, true),
                Mnemonic::Vpmovsxdq => (4, 8, true),
                Mnemonic::Vpmovzxbw => (1, 2, false),
                Mnemonic::Vpmovzxbd => (1, 4, false),
                Mnemonic::Vpmovzxbq => (1, 8, false),
                Mnemonic::Vpmovzxwd => (2, 4, false),
                Mnemonic::Vpmovzxwq => (2, 8, false),
                Mnemonic::Vpmovzxdq => (4, 8, false),
                _ => unreachable!(),
            };
            let lanes = dst.size() / dst_w;
            let Some(src) = state.read_vec(instr, 1, lanes * src_w, mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..lanes {
                let v: u64 = match (src_w, signed) {
                    (1, true) => (src[i] as i8) as i64 as u64,
                    (1, false) => u64::from(src[i]),
                    (2, true) => (u16_at(&src, i) as i16) as i64 as u64,
                    (2, false) => u64::from(u16_at(&src, i)),
                    (4, true) => (u32_at(&src, i) as i32) as i64 as u64,
                    (4, false) => u64::from(u32_at(&src, i)),
                    _ => unreachable!(),
                };
                match dst_w {
                    2 => put_u16(&mut out, i, v as u16),
                    4 => put_u32(&mut out, i, v as u32),
                    8 => put_u64(&mut out, i, v),
                    _ => unreachable!(),
                }
            }
            state.write_vec(dst, out);
            true
        }

        // ---- VPMOVMSKB ----
        Mnemonic::Vpmovmskb => {
            let dst = instr.op0_register();
            let src_reg = instr.op1_register();
            let src = state.read_ymm(src_reg);
            let mut mask = 0u64;
            for i in 0..src_reg.size() {
                if (src[i] & 0x80) != 0 {
                    mask |= 1u64 << i;
                }
            }
            state.write_gpr(dst, mask);
            true
        }

        // ---- Integer ALU / Min / Max / Abs / Avg / Horz / Sign / SAD ----
        Mnemonic::Vpaddb | Mnemonic::Vpsubb | Mnemonic::Vpaddsb | Mnemonic::Vpsubsb
        | Mnemonic::Vpaddusb | Mnemonic::Vpsubusb
        | Mnemonic::Vpminsb | Mnemonic::Vpmaxsb | Mnemonic::Vpminub | Mnemonic::Vpmaxub
        | Mnemonic::Vpavgb => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..dst.size() {
                out[i] = match m {
                    Mnemonic::Vpaddb => a[i].wrapping_add(b[i]),
                    Mnemonic::Vpsubb => a[i].wrapping_sub(b[i]),
                    Mnemonic::Vpaddsb => (a[i] as i8).saturating_add(b[i] as i8) as u8,
                    Mnemonic::Vpsubsb => (a[i] as i8).saturating_sub(b[i] as i8) as u8,
                    Mnemonic::Vpaddusb => a[i].saturating_add(b[i]),
                    Mnemonic::Vpsubusb => a[i].saturating_sub(b[i]),
                    Mnemonic::Vpminsb => (a[i] as i8).min(b[i] as i8) as u8,
                    Mnemonic::Vpmaxsb => (a[i] as i8).max(b[i] as i8) as u8,
                    Mnemonic::Vpminub => a[i].min(b[i]),
                    Mnemonic::Vpmaxub => a[i].max(b[i]),
                    Mnemonic::Vpavgb => ((u16::from(a[i]) + u16::from(b[i]) + 1) >> 1) as u8,
                    _ => unreachable!(),
                };
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpaddw | Mnemonic::Vpsubw | Mnemonic::Vpaddsw | Mnemonic::Vpsubsw
        | Mnemonic::Vpaddusw | Mnemonic::Vpsubusw
        | Mnemonic::Vpmullw | Mnemonic::Vpmulhw | Mnemonic::Vpmulhuw
        | Mnemonic::Vpminsw | Mnemonic::Vpmaxsw | Mnemonic::Vpminuw | Mnemonic::Vpmaxuw
        | Mnemonic::Vpavgw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 2) {
                let (x, y) = (u16_at(&a, i), u16_at(&b, i));
                let r = match m {
                    Mnemonic::Vpaddw => x.wrapping_add(y),
                    Mnemonic::Vpsubw => x.wrapping_sub(y),
                    Mnemonic::Vpaddsw => (x as i16).saturating_add(y as i16) as u16,
                    Mnemonic::Vpsubsw => (x as i16).saturating_sub(y as i16) as u16,
                    Mnemonic::Vpaddusw => x.saturating_add(y),
                    Mnemonic::Vpsubusw => x.saturating_sub(y),
                    Mnemonic::Vpmullw => x.wrapping_mul(y),
                    Mnemonic::Vpmulhw => ((i32::from(x as i16) * i32::from(y as i16)) >> 16) as u16,
                    Mnemonic::Vpmulhuw => ((u32::from(x) * u32::from(y)) >> 16) as u16,
                    Mnemonic::Vpminsw => (x as i16).min(y as i16) as u16,
                    Mnemonic::Vpmaxsw => (x as i16).max(y as i16) as u16,
                    Mnemonic::Vpminuw => x.min(y),
                    Mnemonic::Vpmaxuw => x.max(y),
                    Mnemonic::Vpavgw => ((u32::from(x) + u32::from(y) + 1) >> 1) as u16,
                    _ => unreachable!(),
                };
                put_u16(&mut out, i, r);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpaddd | Mnemonic::Vpsubd | Mnemonic::Vpmulld
        | Mnemonic::Vpminsd | Mnemonic::Vpmaxsd | Mnemonic::Vpminud | Mnemonic::Vpmaxud => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 4) {
                let (x, y) = (u32_at(&a, i), u32_at(&b, i));
                let r = match m {
                    Mnemonic::Vpaddd => x.wrapping_add(y),
                    Mnemonic::Vpsubd => x.wrapping_sub(y),
                    Mnemonic::Vpmulld => x.wrapping_mul(y),
                    Mnemonic::Vpminsd => (x as i32).min(y as i32) as u32,
                    Mnemonic::Vpmaxsd => (x as i32).max(y as i32) as u32,
                    Mnemonic::Vpminud => x.min(y),
                    Mnemonic::Vpmaxud => x.max(y),
                    _ => unreachable!(),
                };
                put_u32(&mut out, i, r);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpaddq | Mnemonic::Vpsubq | Mnemonic::Vpmuludq | Mnemonic::Vpmuldq => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 8) {
                let r = match m {
                    Mnemonic::Vpaddq => u64_at(&a, i).wrapping_add(u64_at(&b, i)),
                    Mnemonic::Vpsubq => u64_at(&a, i).wrapping_sub(u64_at(&b, i)),
                    Mnemonic::Vpmuludq => u64::from(u32_at(&a, i * 2)) * u64::from(u32_at(&b, i * 2)),
                    Mnemonic::Vpmuldq => (i64::from(u32_at(&a, i * 2) as i32) * i64::from(u32_at(&b, i * 2) as i32)) as u64,
                    _ => unreachable!(),
                };
                put_u64(&mut out, i, r);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpmaddwd => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 4) {
                let p0 = i32::from(u16_at(&a, i * 2) as i16) * i32::from(u16_at(&b, i * 2) as i16);
                let p1 = i32::from(u16_at(&a, i * 2 + 1) as i16) * i32::from(u16_at(&b, i * 2 + 1) as i16);
                put_u32(&mut out, i, p0.wrapping_add(p1) as u32);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpmaddubsw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 2) {
                let p0 = i32::from(a[i * 2]) * i32::from(b[i * 2] as i8);
                let p1 = i32::from(a[i * 2 + 1]) * i32::from(b[i * 2 + 1] as i8);
                let s = (p0 + p1).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16 as u16;
                put_u16(&mut out, i, s);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpmulhrsw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 2) {
                let prod = i32::from(u16_at(&a, i) as i16) * i32::from(u16_at(&b, i) as i16);
                let res = (((prod >> 14) + 1) >> 1) as i16 as u16;
                put_u16(&mut out, i, res);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpabsb | Mnemonic::Vpabsw | Mnemonic::Vpabsd => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            match m {
                Mnemonic::Vpabsb => for i in 0..dst.size() { out[i] = (src[i] as i8).unsigned_abs(); },
                Mnemonic::Vpabsw => for i in 0..(dst.size() / 2) { put_u16(&mut out, i, (u16_at(&src, i) as i16).unsigned_abs()); },
                Mnemonic::Vpabsd => for i in 0..(dst.size() / 4) { put_u32(&mut out, i, (u32_at(&src, i) as i32).unsigned_abs()); },
                _ => unreachable!(),
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpsignb | Mnemonic::Vpsignw | Mnemonic::Vpsignd => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            match m {
                Mnemonic::Vpsignb => for i in 0..dst.size() {
                    let s = b[i] as i8;
                    out[i] = if s < 0 { (a[i] as i8).wrapping_neg() as u8 } else if s == 0 { 0 } else { a[i] };
                },
                Mnemonic::Vpsignw => for i in 0..(dst.size() / 2) {
                    let s = u16_at(&b, i) as i16;
                    let v = u16_at(&a, i) as i16;
                    let r = if s < 0 { v.wrapping_neg() } else if s == 0 { 0 } else { v };
                    put_u16(&mut out, i, r as u16);
                },
                Mnemonic::Vpsignd => for i in 0..(dst.size() / 4) {
                    let s = u32_at(&b, i) as i32;
                    let v = u32_at(&a, i) as i32;
                    let r = if s < 0 { v.wrapping_neg() } else if s == 0 { 0 } else { v };
                    put_u32(&mut out, i, r as u32);
                },
                _ => unreachable!(),
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vphaddd | Mnemonic::Vphsubd => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            let f = |x: u32, y: u32| if m == Mnemonic::Vphaddd { x.wrapping_add(y) } else { x.wrapping_sub(y) };
            for half in 0..(dst.size() / 16) {
                let base = half * 4;
                put_u32(&mut out, base, f(u32_at(&a, base), u32_at(&a, base + 1)));
                put_u32(&mut out, base + 1, f(u32_at(&a, base + 2), u32_at(&a, base + 3)));
                put_u32(&mut out, base + 2, f(u32_at(&b, base), u32_at(&b, base + 1)));
                put_u32(&mut out, base + 3, f(u32_at(&b, base + 2), u32_at(&b, base + 3)));
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vphaddw | Mnemonic::Vphsubw | Mnemonic::Vphaddsw | Mnemonic::Vphsubsw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            let f = |x: u16, y: u16| match m {
                Mnemonic::Vphaddw => x.wrapping_add(y),
                Mnemonic::Vphsubw => x.wrapping_sub(y),
                Mnemonic::Vphaddsw => (x as i16).saturating_add(y as i16) as u16,
                Mnemonic::Vphsubsw => (x as i16).saturating_sub(y as i16) as u16,
                _ => unreachable!(),
            };
            for half in 0..(dst.size() / 16) {
                let base = half * 8;
                for i in 0..4 {
                    put_u16(&mut out, base + i, f(u16_at(&a, base + i * 2), u16_at(&a, base + i * 2 + 1)));
                    put_u16(&mut out, base + 4 + i, f(u16_at(&b, base + i * 2), u16_at(&b, base + i * 2 + 1)));
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vmovntdqa => {
            let dst = instr.op0_register();
            let Some(src) = state.read_vec(instr, 1, dst.size(), mem) else { return false };
            state.write_vec(dst, src);
            true
        }
        Mnemonic::Vpsadbw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for q in 0..(dst.size() / 8) {
                let mut sum = 0u64;
                for i in 0..8 {
                    sum += u64::from(a[q * 8 + i].abs_diff(b[q * 8 + i]));
                }
                put_u64(&mut out, q, sum);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vmpsadbw => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let imm = instr.immediate8();
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let base = half * 16;
                let (src_off, blk_off) = if half == 0 {
                    (usize::from((imm >> 2) & 1) * 4, usize::from(imm & 3) * 4)
                } else {
                    (usize::from((imm >> 5) & 1) * 4, usize::from((imm >> 3) & 3) * 4)
                };
                for j in 0..8 {
                    let mut sum = 0u16;
                    for k in 0..4 {
                        sum += u16::from(a[base + src_off + j + k].abs_diff(b[base + blk_off + k]));
                    }
                    put_u16(&mut out, half * 8 + j, sum);
                }
            }
            state.write_vec(dst, out);
            true
        }

        // ---- Fixed & Variable Shifts ----
        Mnemonic::Vpsllw | Mnemonic::Vpsrlw | Mnemonic::Vpsraw
        | Mnemonic::Vpslld | Mnemonic::Vpsrld | Mnemonic::Vpsrad
        | Mnemonic::Vpsllq | Mnemonic::Vpsrlq => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let cnt: u64 = if instr.op2_kind() == OpKind::Immediate8 {
                u64::from(instr.immediate8())
            } else {
                let Some(c) = state.read_vec(instr, 2, 16, mem) else { return false };
                u64_at(&c, 0)
            };
            let mut out = [0u8; 32];
            match m {
                Mnemonic::Vpsllw => for i in 0..(dst.size() / 2) { put_u16(&mut out, i, if cnt >= 16 { 0 } else { u16_at(&a, i) << cnt }); },
                Mnemonic::Vpsrlw => for i in 0..(dst.size() / 2) { put_u16(&mut out, i, if cnt >= 16 { 0 } else { u16_at(&a, i) >> cnt }); },
                Mnemonic::Vpsraw => for i in 0..(dst.size() / 2) { let s = cnt.min(15); put_u16(&mut out, i, ((u16_at(&a, i) as i16) >> s) as u16); },
                Mnemonic::Vpslld => for i in 0..(dst.size() / 4) { put_u32(&mut out, i, if cnt >= 32 { 0 } else { u32_at(&a, i) << cnt }); },
                Mnemonic::Vpsrld => for i in 0..(dst.size() / 4) { put_u32(&mut out, i, if cnt >= 32 { 0 } else { u32_at(&a, i) >> cnt }); },
                Mnemonic::Vpsrad => for i in 0..(dst.size() / 4) { let s = cnt.min(31); put_u32(&mut out, i, ((u32_at(&a, i) as i32) >> s) as u32); },
                Mnemonic::Vpsllq => for i in 0..(dst.size() / 8) { put_u64(&mut out, i, if cnt >= 64 { 0 } else { u64_at(&a, i) << cnt }); },
                Mnemonic::Vpsrlq => for i in 0..(dst.size() / 8) { put_u64(&mut out, i, if cnt >= 64 { 0 } else { u64_at(&a, i) >> cnt }); },
                _ => unreachable!(),
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpslldq | Mnemonic::Vpsrldq => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let cnt = usize::from(instr.immediate8()).min(16);
            let mut out = [0u8; 32];
            for half in 0..(dst.size() / 16) {
                let base = half * 16;
                if m == Mnemonic::Vpslldq {
                    for i in cnt..16 { out[base + i] = a[base + i - cnt]; }
                } else {
                    for i in 0..(16 - cnt) { out[base + i] = a[base + i + cnt]; }
                }
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpsllvd | Mnemonic::Vpsrlvd | Mnemonic::Vpsravd => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 4) {
                let v = u32_at(&a, i);
                let c = u32_at(&b, i);
                let r = match m {
                    Mnemonic::Vpsllvd => if c >= 32 { 0 } else { v << c },
                    Mnemonic::Vpsrlvd => if c >= 32 { 0 } else { v >> c },
                    Mnemonic::Vpsravd => ((v as i32) >> c.min(31)) as u32,
                    _ => unreachable!(),
                };
                put_u32(&mut out, i, r);
            }
            state.write_vec(dst, out);
            true
        }
        Mnemonic::Vpsllvq | Mnemonic::Vpsrlvq => {
            let dst = instr.op0_register();
            let a = state.read_ymm(instr.op1_register());
            let Some(b) = state.read_vec(instr, 2, dst.size(), mem) else { return false };
            let mut out = [0u8; 32];
            for i in 0..(dst.size() / 8) {
                let v = u64_at(&a, i);
                let c = u64_at(&b, i);
                let r = if c >= 64 { 0 } else if m == Mnemonic::Vpsllvq { v << c } else { v >> c };
                put_u64(&mut out, i, r);
            }
            state.write_vec(dst, out);
            true
        }

        // ---- Masked Load / Store ----
        Mnemonic::Vpmaskmovd | Mnemonic::Vpmaskmovq => {
            let elem = if m == Mnemonic::Vpmaskmovd { 4usize } else { 8usize };
            if instr.op0_kind() == OpKind::Register {
                let dst = instr.op0_register();
                let mask = state.read_ymm(instr.op1_register());
                let base_addr = state.effective_addr(instr);
                let mut out = [0u8; 32];
                for i in 0..(dst.size() / elem) {
                    let active = if elem == 4 { (u32_at(&mask, i) >> 31) != 0 } else { (u64_at(&mask, i) >> 63) != 0 };
                    if active && !mem.read_bytes(base_addr + (i * elem) as u64, &mut out[i * elem..(i + 1) * elem]) {
                        return false;
                    }
                }
                state.write_vec(dst, out);
                true
            } else {
                let mask_reg = instr.op1_register();
                let mask = state.read_ymm(mask_reg);
                let src = state.read_ymm(instr.op2_register());
                let base_addr = state.effective_addr(instr);
                for i in 0..(mask_reg.size() / elem) {
                    let active = if elem == 4 { (u32_at(&mask, i) >> 31) != 0 } else { (u64_at(&mask, i) >> 63) != 0 };
                    if active && !mem.write_bytes(base_addr + (i * elem) as u64, &src[i * elem..(i + 1) * elem]) {
                        return false;
                    }
                }
                true
            }
        }

        // ---- VSIB Gathers ----
        Mnemonic::Vpgatherdd | Mnemonic::Vgatherdps
        | Mnemonic::Vpgatherdq | Mnemonic::Vgatherdpd
        | Mnemonic::Vpgatherqd | Mnemonic::Vgatherqps
        | Mnemonic::Vpgatherqq | Mnemonic::Vgatherqpd => {
            let dst_reg = instr.op0_register();
            let mask_reg = instr.op2_register();
            let idx_reg = instr.memory_index();
            let base = if instr.memory_base() != Register::None { state.read_gpr(instr.memory_base()) } else { 0 };
            let disp = instr.memory_displacement64();
            let scale = i64::from(instr.memory_index_scale());
            let (idx_w, elem_w) = match m {
                Mnemonic::Vpgatherdd | Mnemonic::Vgatherdps => (4usize, 4usize),
                Mnemonic::Vpgatherdq | Mnemonic::Vgatherdpd => (4, 8),
                Mnemonic::Vpgatherqd | Mnemonic::Vgatherqps => (8, 4),
                Mnemonic::Vpgatherqq | Mnemonic::Vgatherqpd => (8, 8),
                _ => unreachable!(),
            };
            let lanes = (dst_reg.size() / elem_w).min(idx_reg.size() / idx_w);
            let idx_vec = state.read_ymm(idx_reg);
            let mask_vec = state.read_ymm(mask_reg);
            let mut out = state.read_ymm(dst_reg);
            if matches!(m, Mnemonic::Vpgatherqd | Mnemonic::Vgatherqps) && lanes == 2 {
                out[8..16].fill(0);
            }
            for i in 0..lanes {
                let active = if elem_w == 4 { (u32_at(&mask_vec, i) >> 31) != 0 } else { (u64_at(&mask_vec, i) >> 63) != 0 };
                if active {
                    let off_i64 = if idx_w == 4 {
                        i64::from(u32_at(&idx_vec, i) as i32)
                    } else {
                        u64_at(&idx_vec, i) as i64
                    };
                    let addr = base.wrapping_add(disp).wrapping_add(off_i64.wrapping_mul(scale) as u64);
                    if !mem.read_bytes(addr, &mut out[i * elem_w..(i + 1) * elem_w]) {
                        return false;
                    }
                }
            }
            state.write_vec(dst_reg, out);
            state.write_vec(mask_reg, [0u8; 32]);
            true
        }

        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::try_inplace_avx2_to_avx1;
    use iced_x86::{Decoder, DecoderOptions};

    struct VecMem {
        base: u64,
        data: Vec<u8>,
    }

    impl MemoryAccess for VecMem {
        fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool {
            let Some(off) = addr.checked_sub(self.base) else { return false };
            let off = off as usize;
            let Some(slice) = self.data.get(off..off + out.len()) else { return false };
            out.copy_from_slice(slice);
            true
        }
        fn write_bytes(&mut self, addr: u64, data: &[u8]) -> bool {
            let Some(off) = addr.checked_sub(self.base) else { return false };
            let off = off as usize;
            let Some(slice) = self.data.get_mut(off..off + data.len()) else { return false };
            slice.copy_from_slice(data);
            true
        }
    }

    fn run_one(code: &[u8], ip: u64, state: &mut CpuState, mem: &mut dyn MemoryAccess) {
        let mut dec = Decoder::with_ip(64, code, ip, DecoderOptions::NONE);
        let instr = dec.decode();
        assert!(!instr.is_invalid(), "test bytes failed to decode");
        state.rip = ip;
        assert!(emulate(state, &instr, mem), "failed to emulate {}", crate::format_instruction(&instr));
        assert_eq!(state.rip, ip + instr.len() as u64);
    }

    #[test]
    fn lzcnt_and_tzcnt_match_zen2_semantics_and_zero_cases() {
        let mut mem = VecMem { base: 0x1000, data: vec![0; 64] };
        let mut st = CpuState::default();

        st.gpr[0] = 0xDEAD_BEEF_1234_5678;
        st.gpr[1] = 0;
        run_one(&[0xF3, 0x0F, 0xBC, 0xC1], 0x4000, &mut st, &mut mem);
        assert_eq!(st.gpr[0], 32);
        assert_ne!(st.rflags & CF, 0);
        assert_eq!(st.rflags & ZF, 0);

        st.gpr[1] = 1;
        run_one(&[0xF3, 0x0F, 0xBC, 0xC1], 0x4000, &mut st, &mut mem);
        assert_eq!(st.gpr[0], 0);
        assert_eq!(st.rflags & CF, 0);
        assert_ne!(st.rflags & ZF, 0);

        st.gpr[1] = 1;
        run_one(&[0xF3, 0x0F, 0xBD, 0xC1], 0x4000, &mut st, &mut mem);
        assert_eq!(st.gpr[0], 31);

        st.gpr[1] = 0;
        run_one(&[0xF3, 0x48, 0x0F, 0xBD, 0xC1], 0x4000, &mut st, &mut mem);
        assert_eq!(st.gpr[0], 64);
        assert_ne!(st.rflags & CF, 0);
    }

    #[test]
    fn bmi1_bextr_and_bmi2_mulx_semantics() {
        let mut mem = VecMem { base: 0x1000, data: vec![0; 64] };
        let mut st = CpuState::default();

        let mut mem_big = VecMem { base: 0x10000, data: vec![0; 0x400] };
        mem_big.write_bytes(0x10368, &0x0000_1000u32.to_le_bytes());
        st.gpr[0] = 0x10000;
        st.gpr[1] = 0x10C;
        st.gpr[8] = 0xFFFF_FFFF_FFFF_FFFF;
        run_one(&[0xC4, 0x62, 0x70, 0xF7, 0x80, 0x68, 0x03, 0x00, 0x00], 0xA7C47D, &mut st, &mut mem_big);
        assert_eq!(st.gpr[8], 1);

        st.gpr[2] = 0x1_0000_0000;
        st.gpr[1] = 0x1_0000_0000;
        run_one(&[0xC4, 0xE2, 0xFB, 0xF6, 0xC1], 0x4000, &mut st, &mut mem);
        assert_eq!(st.gpr[0], 1);
    }

    #[test]
    fn fma3_scalar_preserves_op0_upper_lanes_and_zeroes_ymm_high() {
        let mut mem = VecMem { base: 0x5010, data: vec![0; 64] };
        mem.write_bytes(0x5015, &3.0f32.to_le_bytes());
        let mut st = CpuState::default();
        put_f32(&mut st.ymm[0], 0, 2.0);
        put_f32(&mut st.ymm[0], 1, 99.0);
        st.ymm[0][16..32].fill(0xAA);
        put_f32(&mut st.ymm[1], 0, 5.0);
        put_f32(&mut st.ymm[1], 1, 77.0);
        run_one(&[0xC4, 0xE2, 0x71, 0xA9, 0x05, 0x0C, 0x00, 0x00, 0x00], 0x5000, &mut st, &mut mem);
        assert_eq!(f32_at(&st.ymm[0], 0), 13.0);
        assert_eq!(f32_at(&st.ymm[0], 1), 99.0);
        assert_eq!(st.ymm[0][16..32], [0u8; 16]);
    }

    #[test]
    fn boot2_crash_site_vpsadbw_ymm11_ymm11_ymm0() {
        // Exact bytes from game_scarlett_master.exe+0x217e881: c5 25 f6 d8
        let mut mem = VecMem { base: 0x1000, data: vec![0; 64] };
        let mut st = CpuState::default();
        st.ymm[11][0..8].copy_from_slice(&[10, 20, 30, 40, 50, 60, 70, 80]);
        st.ymm[0][0..8].copy_from_slice(&[5, 10, 15, 20, 25, 30, 35, 40]);
        st.ymm[11][24..32].fill(100);
        st.ymm[0][24..32].fill(90);
        run_one(&[0xC5, 0x25, 0xF6, 0xD8], 0x217E881, &mut st, &mut mem);
        assert_eq!(u64_at(&st.ymm[11], 0), 180);
        assert_eq!(u64_at(&st.ymm[11], 1), 0);
        assert_eq!(u64_at(&st.ymm[11], 2), 0);
        assert_eq!(u64_at(&st.ymm[11], 3), 80);
        assert_ne!(st.ymm_dirty & (1u16 << 11), 0);
    }

    #[test]
    fn f16c_roundtrip_edge_cases() {
        for &val in &[0.0f32, -0.0, 1.0, -2.5, 65504.0, 6.1035156e-5, f32::INFINITY, f32::NEG_INFINITY] {
            let h = f32_to_f16(val, 0, 0x1F80);
            let back = f16_to_f32(h);
            assert_eq!(back.to_bits(), val.to_bits(), "mismatch for {val}");
        }
        assert!(f16_to_f32(f32_to_f16(f32::NAN, 0, 0x1F80)).is_nan());
    }

    #[test]
    fn inplace_avx2_to_avx1_rewrites_verify_cleanly() {
        let cases: &[(&[u8], &str)] = &[
            (&[0xC4, 0xE3, 0x7D, 0x39, 0xC8, 0x01], "vextracti128->vextractf128"),
            (&[0xC4, 0xE3, 0x75, 0x38, 0xC2, 0x01], "vinserti128->vinsertf128"),
            (&[0xC5, 0xF5, 0xEF, 0xC2], "vpxor256->vxorps256"),
            (&[0xC4, 0xE3, 0x75, 0x02, 0xC2, 0x55], "vpblendd->vblendps"),
            (&[0xC4, 0xE2, 0x79, 0x18, 0xC1], "vbroadcastss128[r]->vpshufd"),
            (&[0xC4, 0xE2, 0x79, 0x59, 0xC1], "vpbroadcastq128->vmovddup"),
        ];
        for &(bytes, expected_rule) in cases {
            let mut dec = Decoder::with_ip(64, bytes, 0x1000, DecoderOptions::NONE);
            let instr = dec.decode();
            assert!(crate::classify_instruction(&instr).is_some());
            let (rule, rep, len) = try_inplace_avx2_to_avx1(&instr, bytes).unwrap();
            assert_eq!(rule, expected_rule);
            assert_eq!(len, bytes.len());
            let mut dec2 = Decoder::with_ip(64, &rep[..len], 0x1000, DecoderOptions::NONE);
            let instr2 = dec2.decode();
            assert!(crate::classify_instruction(&instr2).is_none());
        }
    }
}