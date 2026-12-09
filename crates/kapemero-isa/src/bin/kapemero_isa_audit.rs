use anyhow::{Context, Result};
use iced_x86::{Decoder, DecoderOptions};
use kapemero_isa::emu::is_mnemonic_supported;
use kapemero_isa::patcher::simulate_pe_rewrite;
use kapemero_isa::{classify_instruction, disassemble_window, parse_sections, scan_executable_sections};
use std::collections::BTreeMap;
use std::env;
use std::fs;

fn run_coverage(pe: &[u8]) -> Result<()> {
    let sections = parse_sections(pe)?;
    let mut supported = 0u64;
    let mut missing_total = 0u64;
    let mut missing: BTreeMap<String, u64> = BTreeMap::new();

    for sec in sections.iter().filter(|s| s.is_executable()) {
        let start = sec.raw_ptr as usize;
        let end = start.saturating_add(sec.raw_size as usize).min(pe.len());
        if start >= end {
            continue;
        }
        let code = &pe[start..end];
        let mut dec = Decoder::with_ip(64, code, u64::from(sec.virtual_address), DecoderOptions::NONE);
        while dec.can_decode() {
            let instr = dec.decode();
            if instr.is_invalid() || classify_instruction(&instr).is_none() {
                continue;
            }
            if is_mnemonic_supported(instr.mnemonic()) {
                supported += 1;
            } else {
                missing_total += 1;
                let key = format!("{:?}", instr.mnemonic());
                *missing.entry(key).or_insert(0) += 1;
            }
        }
    }

    let total = supported + missing_total;
    let pct = if total == 0 {
        100.0
    } else {
        (supported as f64) * 100.0 / (total as f64)
    };
    println!("=== COVERAGE GATE: {supported}/{total} ({pct:.3}%) supported, {missing_total} uncovered ===");
    if !missing.is_empty() {
        let mut list: Vec<_> = missing.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1));
        for (mnem, cnt) in list {
            println!("  MISSING {mnem:<24} : {cnt}");
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let sim = args.iter().any(|a| a == "--sim");
    let cov = args.iter().any(|a| a == "--coverage");
    args.retain(|a| a != "--sim" && a != "--coverage");

    let pe_path = args
        .first()
        .context("usage: kapemero_isa_audit [--sim] [--coverage] <path-to-pe> [hex-rva ...]")?;
    let bytes = fs::read(pe_path).with_context(|| format!("failed to read {pe_path}"))?;

    println!("=== KAPEMERO-LEGACY AUDIT: {pe_path} ({} bytes) ===", bytes.len());
    if !cov && !sim {
        let census = scan_executable_sections(&bytes)?;
        println!("Total decoded instructions : {}", census.total_instructions);
        println!("SILENT CORRUPTION LZCNT    : {}", census.silent_lzcnt);
        println!("SILENT CORRUPTION TZCNT    : {}", census.silent_tzcnt);
    }
    if sim {
        let stats = simulate_pe_rewrite(&bytes)?;
        println!("Layer 1 in-place (0 ns)    : {}", stats.in_place_rewritten);
        println!("Layer 3 code cave (~2 ns)  : {} ({} KiB)", stats.cave_lowered, stats.cave_bytes / 1024);
        println!("Remaining silent traps UD2 : {}", stats.silent_trapped);
        println!("Remaining for VEH          : {}", stats.remaining_veh);
        let mut rules: Vec<_> = stats.by_rule.iter().collect();
        rules.sort_by(|a, b| b.1.cmp(a.1));
        for (rule, count) in rules {
            println!("  {rule:<38} : {count}");
        }
    }
    if cov {
        run_coverage(&bytes)?;
    }

    for raw_rva in args.iter().skip(1) {
        let clean = raw_rva.trim().trim_start_matches("0x").trim_start_matches('+');
        let rva = u32::from_str_radix(clean, 16)
            .with_context(|| format!("invalid hex RVA: {raw_rva}"))?;
        println!();
        println!("{}", disassemble_window(&bytes, rva, 0x40, 0x60)?);
    }
    Ok(())
}