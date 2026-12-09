//! Kapemero-legacy: x86-64-v3 (Zen 2) compatibility layer for Intel Sandy Bridge
//! and other AVX1/SSE4.2 CPUs without AVX2, FMA3, BMI1/2, F16C, ADX, or MOVBE.

pub mod codecave;
pub mod emu;
pub mod patcher;
#[cfg(windows)]
pub mod veh;

use anyhow::{Result, bail};
use iced_x86::{
    CpuidFeature, Decoder, DecoderOptions, Formatter, Instruction, IntelFormatter, Mnemonic,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;

#[derive(Debug, Clone)]
pub struct PeSection {
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_ptr: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

impl PeSection {
    pub fn is_executable(&self) -> bool {
        (self.characteristics & (IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE)) != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandyBridgeIssue {
    /// Executes without CPU fault on Sandy Bridge with wrong result/flags.
    SilentWrongResult(CpuidFeature),
    /// Raises EXCEPTION_ILLEGAL_INSTRUCTION (0xC000001D) on Sandy Bridge.
    IllegalInstruction(CpuidFeature),
}

#[derive(Debug, Default)]
pub struct IsaCensus {
    pub total_instructions: u64,
    pub invalid_bytes: u64,
    pub silent_lzcnt: u64,
    pub silent_tzcnt: u64,
    pub by_feature: BTreeMap<String, u64>,
    pub by_mnemonic: BTreeMap<String, u64>,
}

/// Returns `true` for AMD/Xbox console-only instructions handled by
/// `victory-loader::console_insn` and `emulate_amd_only`.
#[inline]
pub fn is_console_only(m: Mnemonic) -> bool {
    matches!(
        m,
        Mnemonic::Clzero
            | Mnemonic::Clwb
            | Mnemonic::Monitorx
            | Mnemonic::Mwaitx
            | Mnemonic::Rdpru
            | Mnemonic::Extrq
            | Mnemonic::Insertq
            | Mnemonic::Movntss
            | Mnemonic::Movntsd
    )
}

fn read_u16(data: &[u8], off: usize) -> Result<u16> {
    let bytes: [u8; 2] = data
        .get(off..off + 2)
        .ok_or_else(|| anyhow::anyhow!("truncated PE at {off:#x}"))?
        .try_into()?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32> {
    let bytes: [u8; 4] = data
        .get(off..off + 4)
        .ok_or_else(|| anyhow::anyhow!("truncated PE at {off:#x}"))?
        .try_into()?;
    Ok(u32::from_le_bytes(bytes))
}

pub fn parse_sections(pe: &[u8]) -> Result<Vec<PeSection>> {
    if pe.get(0..2) != Some(b"MZ") {
        bail!("not a valid PE file (missing MZ signature)");
    }
    let e_lfanew = read_u32(pe, 0x3C)? as usize;
    if pe.get(e_lfanew..e_lfanew + 4) != Some(b"PE\0\0") {
        bail!("missing PE signature at {e_lfanew:#x}");
    }
    let coff = e_lfanew + 4;
    let num_sections = read_u16(pe, coff + 2)? as usize;
    let opt_size = read_u16(pe, coff + 16)? as usize;
    let table = coff + 20 + opt_size;

    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let off = table + i * 40;
        let raw_name = pe
            .get(off..off + 8)
            .ok_or_else(|| anyhow::anyhow!("truncated section header {i}"))?;
        let end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&raw_name[..end]).into_owned();
        sections.push(PeSection {
            name,
            virtual_size: read_u32(pe, off + 8)?,
            virtual_address: read_u32(pe, off + 12)?,
            raw_size: read_u32(pe, off + 16)?,
            raw_ptr: read_u32(pe, off + 20)?,
            characteristics: read_u32(pe, off + 36)?,
        });
    }
    Ok(sections)
}

pub fn rva_to_offset(sections: &[PeSection], rva: u32) -> Option<usize> {
    for sec in sections {
        let span = sec.virtual_size.max(sec.raw_size);
        if rva >= sec.virtual_address && rva < sec.virtual_address.saturating_add(span) {
            let delta = (rva - sec.virtual_address) as usize;
            if delta < sec.raw_size as usize {
                return Some(sec.raw_ptr as usize + delta);
            }
        }
    }
    None
}

/// Returns whether `instr` fails or silently produces wrong results on Sandy Bridge.
pub fn classify_instruction(instr: &Instruction) -> Option<SandyBridgeIssue> {
    match instr.mnemonic() {
        Mnemonic::Lzcnt => return Some(SandyBridgeIssue::SilentWrongResult(CpuidFeature::LZCNT)),
        Mnemonic::Tzcnt => return Some(SandyBridgeIssue::SilentWrongResult(CpuidFeature::BMI1)),
        _ => {}
    }
    for &feat in instr.cpuid_features() {
        match feat {
            CpuidFeature::AVX2
            | CpuidFeature::FMA
            | CpuidFeature::F16C
            | CpuidFeature::BMI1
            | CpuidFeature::BMI2
            | CpuidFeature::LZCNT
            | CpuidFeature::MOVBE
            | CpuidFeature::RDRAND
            | CpuidFeature::RDSEED
            | CpuidFeature::ADX
            | CpuidFeature::SHA
            | CpuidFeature::FSGSBASE
            | CpuidFeature::CLZERO
            | CpuidFeature::CLWB
            | CpuidFeature::SSE4A
            | CpuidFeature::RDPRU
            | CpuidFeature::CLFLUSHOPT
            | CpuidFeature::RDPID
            | CpuidFeature::FMA4
            | CpuidFeature::XOP
            | CpuidFeature::TBM
            | CpuidFeature::AVX512F => {
                return Some(SandyBridgeIssue::IllegalInstruction(feat));
            }
            _ => {}
        }
    }
    None
}

pub fn scan_executable_sections(pe: &[u8]) -> Result<IsaCensus> {
    let sections = parse_sections(pe)?;
    let mut census = IsaCensus::default();

    for sec in sections.iter().filter(|s| s.is_executable()) {
        let start = sec.raw_ptr as usize;
        let end = start.saturating_add(sec.raw_size as usize).min(pe.len());
        if start >= end {
            continue;
        }
        let code = &pe[start..end];
        let mut decoder =
            Decoder::with_ip(64, code, u64::from(sec.virtual_address), DecoderOptions::NONE);
        while decoder.can_decode() {
            let instr = decoder.decode();
            if instr.is_invalid() {
                census.invalid_bytes += 1;
                continue;
            }
            census.total_instructions += 1;
            if let Some(issue) = classify_instruction(&instr) {
                let (tag, feat) = match issue {
                    SandyBridgeIssue::SilentWrongResult(f) => {
                        if instr.mnemonic() == Mnemonic::Lzcnt {
                            census.silent_lzcnt += 1;
                        } else if instr.mnemonic() == Mnemonic::Tzcnt {
                            census.silent_tzcnt += 1;
                        }
                        ("SILENT", f)
                    }
                    SandyBridgeIssue::IllegalInstruction(f) => ("ILLEGAL", f),
                };
                let feat_key = format!("{tag}:{feat:?}");
                *census.by_feature.entry(feat_key).or_insert(0) += 1;
                let mnem_key = format!("{:?}", instr.mnemonic());
                *census.by_mnemonic.entry(mnem_key).or_insert(0) += 1;
            }
        }
    }
    Ok(census)
}

pub fn format_instruction(instr: &Instruction) -> String {
    let mut fmt = IntelFormatter::new();
    let mut text = String::new();
    fmt.format(instr, &mut text);
    text
}

pub fn disassemble_window(
    pe: &[u8],
    target_rva: u32,
    back_bytes: usize,
    fwd_bytes: usize,
) -> Result<String> {
    let sections = parse_sections(pe)?;
    let target_off = rva_to_offset(&sections, target_rva)
        .ok_or_else(|| anyhow::anyhow!("RVA {target_rva:#x} is not file-backed"))?;

    let mut start_off = target_off.saturating_sub(back_bytes);
    if target_off > start_off + 2 {
        for pos in (start_off..target_off.saturating_sub(1)).rev() {
            if pe[pos] == 0xCC && pe[pos + 1] == 0xCC {
                let mut next = pos + 2;
                while next < target_off && pe[next] == 0xCC {
                    next += 1;
                }
                start_off = next;
                break;
            }
        }
    }
    let end_off = target_off.saturating_add(fwd_bytes).min(pe.len());
    let start_rva = target_rva.saturating_sub((target_off - start_off) as u32);
    let slice = &pe[start_off..end_off];

    let mut decoder = Decoder::with_ip(64, slice, u64::from(start_rva), DecoderOptions::NONE);
    let mut fmt = IntelFormatter::new();
    let mut out = String::new();
    let mut text = String::new();

    let _ = writeln!(
        out,
        "--- Disassembly around +{target_rva:#x} (from +{start_rva:#x}) ---"
    );
    while decoder.can_decode() {
        let instr = decoder.decode();
        let ip = instr.ip();
        let len = instr.len();
        let rel = (ip - u64::from(start_rva)) as usize;
        let raw = slice.get(rel..rel + len).unwrap_or(&[]);
        let mut hex = String::with_capacity(raw.len() * 3);
        for b in raw {
            let _ = write!(hex, "{b:02x} ");
        }

        text.clear();
        fmt.format(&instr, &mut text);

        let marker = if ip <= u64::from(target_rva) && u64::from(target_rva) < ip + len as u64 {
            ">>>"
        } else {
            "   "
        };

        let flag = match classify_instruction(&instr) {
            Some(SandyBridgeIssue::SilentWrongResult(f)) => {
                format!("  <-- [SILENT BUG: {f:?}]")
            }
            Some(SandyBridgeIssue::IllegalInstruction(f)) => {
                format!("  <-- [ILLEGAL: {f:?}]")
            }
            None => String::new(),
        };

        let _ = writeln!(out, "{marker} +{ip:08x}  {hex:<28} {text}{flag}");
    }
    Ok(out)
}