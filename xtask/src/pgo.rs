//! Profile-Guided Optimization (PGO) build helper for Sandy Bridge targets.
//!
//! Run with `cargo xtask pgo <check|instrument|merge|build>`.
//! Always preserves `-C target-cpu=sandybridge` (never emits AVX2/BMI/FMA) and
//! isolates PGO build artifacts under `target/pgo-*` so the standard release
//! binary and external AMD shader caches remain untouched.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Subcommand;

/// Target CPU pinned for all PGO stages (Intel Core i7-2600 Sandy Bridge).
pub(crate) const TARGET_CPU_FLAG: &str = "target-cpu=sandybridge";

#[derive(Subcommand)]
pub(crate) enum PgoCmd {
    /// Verify llvm-profdata availability, Sandy Bridge flags, and merged profile status.
    Check {
        /// Path to the merged .profdata file to inspect (default: target/pgo/merged.profdata).
        #[arg(long)]
        profdata: Option<PathBuf>,
    },
    /// Build an instrumented victory.exe into target/pgo-gen for Stage 11 profile capture.
    Instrument {
        /// Directory where LLVM .profraw files will be written during profiling.
        #[arg(long)]
        raw_dir: Option<PathBuf>,
        /// Dedicated Cargo target directory for instrumented build artifacts.
        #[arg(long)]
        target_dir: Option<PathBuf>,
    },
    /// Merge collected .profraw files into a single .profdata file via llvm-profdata.
    Merge {
        /// Directory containing .profraw files (default: target/pgo/raw).
        #[arg(long)]
        raw_dir: Option<PathBuf>,
        /// Output .profdata file path (default: target/pgo/merged.profdata).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Build a PGO-optimized victory.exe using a merged .profdata file.
    Build {
        /// Path to the merged .profdata file (default: target/pgo/merged.profdata).
        #[arg(long)]
        profdata: Option<PathBuf>,
        /// Dedicated Cargo target directory for PGO-optimized build artifacts.
        #[arg(long)]
        target_dir: Option<PathBuf>,
    },
}

pub(crate) fn run(root: &Path, cmd: PgoCmd) -> Result<()> {
    match cmd {
        PgoCmd::Check { profdata } => run_check(root, profdata),
        PgoCmd::Instrument { raw_dir, target_dir } => run_instrument(root, raw_dir, target_dir),
        PgoCmd::Merge { raw_dir, out } => run_merge(root, raw_dir, out),
        PgoCmd::Build { profdata, target_dir } => run_build(root, profdata, target_dir),
    }
}

fn default_raw_dir(root: &Path) -> PathBuf {
    root.join("target").join("pgo").join("raw")
}

fn default_profdata_path(root: &Path) -> PathBuf {
    root.join("target").join("pgo").join("merged.profdata")
}

fn default_instrument_target_dir(root: &Path) -> PathBuf {
    root.join("target").join("pgo-gen")
}

fn default_use_target_dir(root: &Path) -> PathBuf {
    root.join("target").join("pgo-use")
}

/// Builds the exact `rustc` flags for the instrumentation pass.
fn instrument_rustflags(raw_dir: &Path) -> Vec<String> {
    vec![
        "-C".to_owned(),
        TARGET_CPU_FLAG.to_owned(),
        format!("-Cprofile-generate={}", raw_dir.display()),
    ]
}

/// Builds the exact `rustc` flags for the profile-use optimization pass.
fn use_rustflags(profdata: &Path) -> Vec<String> {
    vec![
        "-C".to_owned(),
        TARGET_CPU_FLAG.to_owned(),
        format!("-Cprofile-use={}", profdata.display()),
        "-Cllvm-args=-pgo-warn-missing-function".to_owned(),
    ]
}

/// Encodes flags for `CARGO_ENCODED_RUSTFLAGS` (ASCII 0x1f separator, space-safe).
fn encode_rustflags(flags: &[String]) -> String {
    flags.join("\x1f")
}

/// Locates `llvm-profdata` in the workspace's active `rustc` sysroot (honoring
/// `rust-toolchain.toml` via `.current_dir(root)` so LLVM versions always match).
fn find_llvm_profdata(root: &Path) -> Result<PathBuf> {
    let out = Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(root)
        .output()
        .context("running `rustc --print sysroot`")?;
    anyhow::ensure!(out.status.success(), "`rustc --print sysroot` failed");
    let sysroot = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let exe_name = if cfg!(windows) {
        "llvm-profdata.exe"
    } else {
        "llvm-profdata"
    };
    let rustlib = sysroot.join("lib").join("rustlib");
    if rustlib.is_dir() {
        for entry in walkdir::WalkDir::new(&rustlib)
            .max_depth(4)
            .into_iter()
            .filter_map(Result::ok)
        {
            if entry.file_type().is_file()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(exe_name))
            {
                return Ok(entry.into_path());
            }
        }
    }
    bail!(
        "{exe_name} not found under {} (install for the workspace toolchain with `rustup component add llvm-tools`)",
        rustlib.display()
    )
}

/// Collects sorted `*.profraw` files inside `raw_dir`.
fn collect_profraw(raw_dir: &Path) -> Result<Vec<PathBuf>> {
    if !raw_dir.is_dir() {
        bail!("PGO raw profile directory does not exist: {}", raw_dir.display());
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(raw_dir)
        .with_context(|| format!("reading {}", raw_dir.display()))?
    {
        let path = entry?.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("profraw"))
        {
            files.push(path);
        }
    }
    files.sort();
    if files.is_empty() {
        bail!(
            "no .profraw files found in {} (capture profiles in Stage 11 first)",
            raw_dir.display()
        );
    }
    Ok(files)
}

fn run_check(root: &Path, profdata: Option<PathBuf>) -> Result<()> {
    let tool = find_llvm_profdata(root)?;
    let ver = Command::new(&tool)
        .arg("--version")
        .output()
        .with_context(|| format!("running {}", tool.display()))?;
    anyhow::ensure!(
        ver.status.success(),
        "{} --version failed",
        tool.display()
    );
    let ver_line = String::from_utf8_lossy(&ver.stdout)
        .lines()
        .next()
        .unwrap_or("unknown")
        .trim()
        .to_owned();
    let prof_path = profdata.unwrap_or_else(|| default_profdata_path(root));
    let prof_status = if prof_path.is_file() {
        let len = std::fs::metadata(&prof_path)?.len();
        format!("PRESENT ({len} bytes)")
    } else {
        "NOT YET CAPTURED (expected before Stage 11)".to_owned()
    };
    println!("pgo check: OK");
    println!("  target_cpu    : {TARGET_CPU_FLAG}");
    println!("  llvm-profdata : {}", tool.display());
    println!("  tool version  : {ver_line}");
    println!("  profdata path : {} [{prof_status}]", prof_path.display());
    Ok(())
}

fn run_instrument(root: &Path, raw_dir: Option<PathBuf>, target_dir: Option<PathBuf>) -> Result<()> {
    let _tool = find_llvm_profdata(root)?;
    let raw = raw_dir.unwrap_or_else(|| default_raw_dir(root));
    std::fs::create_dir_all(&raw)
        .with_context(|| format!("creating {}", raw.display()))?;
    let target = target_dir.unwrap_or_else(|| default_instrument_target_dir(root));
    let flags = instrument_rustflags(&raw);
    println!("pgo instrument: target_cpu={TARGET_CPU_FLAG}");
    println!("  raw_dir    : {}", raw.display());
    println!("  target_dir : {}", target.display());
    let status = Command::new("cargo")
        .args(["build", "--release", "--bin", "victory", "--target-dir"])
        .arg(&target)
        .current_dir(root)
        .env_remove("RUSTFLAGS")
        .env("CARGO_ENCODED_RUSTFLAGS", encode_rustflags(&flags))
        .status()
        .context("running cargo build for PGO instrumentation")?;
    anyhow::ensure!(status.success(), "cargo build (PGO instrument) failed");
    println!(
        "pgo instrument: OK -> {}",
        target.join("release").join("victory.exe").display()
    );
    Ok(())
}

fn run_merge(root: &Path, raw_dir: Option<PathBuf>, out: Option<PathBuf>) -> Result<()> {
    let tool = find_llvm_profdata(root)?;
    let raw = raw_dir.unwrap_or_else(|| default_raw_dir(root));
    let profraws = collect_profraw(&raw)?;
    let merged = out.unwrap_or_else(|| default_profdata_path(root));
    if let Some(parent) = merged.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let mut cmd = Command::new(&tool);
    cmd.arg("merge").arg("-o").arg(&merged);
    for f in &profraws {
        cmd.arg(f);
    }
    let status = cmd
        .status()
        .with_context(|| format!("running {}", tool.display()))?;
    anyhow::ensure!(status.success(), "llvm-profdata merge failed");
    println!(
        "pgo merge: merged {} .profraw file(s) -> {}",
        profraws.len(),
        merged.display()
    );
    Ok(())
}

fn run_build(root: &Path, profdata: Option<PathBuf>, target_dir: Option<PathBuf>) -> Result<()> {
    let prof = profdata.unwrap_or_else(|| default_profdata_path(root));
    if !prof.is_file() {
        bail!(
            "merged PGO profile not found: {} (run `cargo xtask pgo merge` after Stage 11 capture)",
            prof.display()
        );
    }
    let meta = std::fs::metadata(&prof)
        .with_context(|| format!("reading metadata for {}", prof.display()))?;
    if meta.len() == 0 {
        bail!("merged PGO profile is empty: {}", prof.display());
    }
    let abs_prof = std::fs::canonicalize(&prof).unwrap_or(prof);
    let target = target_dir.unwrap_or_else(|| default_use_target_dir(root));
    let flags = use_rustflags(&abs_prof);
    println!("pgo build: target_cpu={TARGET_CPU_FLAG}");
    println!("  profdata   : {}", abs_prof.display());
    println!("  target_dir : {}", target.display());
    let status = Command::new("cargo")
        .args(["build", "--release", "--bin", "victory", "--target-dir"])
        .arg(&target)
        .current_dir(root)
        .env_remove("RUSTFLAGS")
        .env("CARGO_ENCODED_RUSTFLAGS", encode_rustflags(&flags))
        .status()
        .context("running cargo build with PGO profile-use")?;
    anyhow::ensure!(status.success(), "cargo build (PGO profile-use) failed");
    println!(
        "pgo build: OK -> {}",
        target.join("release").join("victory.exe").display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instrument_flags_pin_sandybridge_and_forbid_avx2() {
        let raw = PathBuf::from(r"C:\GTA6_Work\pgo\raw data");
        let flags = instrument_rustflags(&raw);
        let encoded = encode_rustflags(&flags);
        assert_eq!(flags[0], "-C");
        assert_eq!(flags[1], "target-cpu=sandybridge");
        assert!(flags[2].starts_with("-Cprofile-generate="));
        assert!(encoded.contains('\x1f'));
        let lower = encoded.to_ascii_lowercase();
        for forbidden in ["native", "avx2", "bmi", "fma", "f16c", "haswell"] {
            assert!(!lower.contains(forbidden), "forbidden ISA token {forbidden} in {encoded}");
        }
    }

    #[test]
    fn use_flags_pin_sandybridge_and_set_profile_use() {
        let prof = PathBuf::from(r"C:\GTA6_Work\pgo\merged.profdata");
        let flags = use_rustflags(&prof);
        assert_eq!(flags[0], "-C");
        assert_eq!(flags[1], "target-cpu=sandybridge");
        assert!(flags[2].starts_with("-Cprofile-use="));
        assert!(flags[3].contains("pgo-warn-missing-function"));
    }

    #[test]
    fn llvm_profdata_is_discoverable_and_runnable() {
        let root = crate::workspace_root();
        let tool = find_llvm_profdata(&root).expect("llvm-profdata must be installed in workspace rustc sysroot");
        assert!(tool.is_file(), "expected file at {}", tool.display());
        let out = Command::new(&tool)
            .arg("--version")
            .output()
            .expect("llvm-profdata --version executes");
        assert!(out.status.success(), "llvm-profdata --version must succeed");
    }

    #[test]
    fn merge_rejects_missing_or_empty_raw_directory() {
        let tmp = std::env::temp_dir().join(format!("victory_pgo_empty_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(collect_profraw(&tmp).is_err(), "missing dir must error");
        std::fs::create_dir_all(&tmp).unwrap();
        assert!(collect_profraw(&tmp).is_err(), "empty dir must error");
        std::fs::write(tmp.join("ignore.txt"), b"not a profile").unwrap();
        assert!(collect_profraw(&tmp).is_err(), "non-profraw file must be ignored");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn build_rejects_missing_profdata() {
        let tmp = std::env::temp_dir().join(format!("victory_pgo_missing_{}.profdata", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let root = crate::workspace_root();
        assert!(run_build(&root, Some(tmp), None).is_err());
    }

    #[test]
    fn pgo_source_passes_asset_policy() {
        let root = crate::workspace_root();
        let bytes = std::fs::read(root.join("xtask/src/pgo.rs")).unwrap();
        let problems = crate::policy::check("xtask/src/pgo.rs", &bytes);
        assert!(problems.is_empty(), "policy violations: {problems:?}");
    }
}
