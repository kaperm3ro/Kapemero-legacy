# Changelog

All notable changes to **Kapemero-legacy** are documented here. This project is **experimental (pre-1.0)**.

## [v0.4.9-ultra-v15-wave7] - 2026-12-10
### Added & Fixed
* **`kapemero-isa` Wave 7:** Implemented generic Layer 3 lowerings for `FMA3 [rsp+idx+disp]`, `ShiftMem [rsp]`, `BzhiMem`, and branch-safe `4B tzcnt/lzcnt + jmp` fusion (`31/31` silicon tests; `cave_lowered=329,308`, `remaining_veh=7,072`, `silent_trapped=71` on main PE dry-bind).
* **Phone-Call Audio & Resampling (`apu.rs` + `main.rs`):** Implemented `DECODE_CONVERT_OPUS` and `CONVERT_PCM` pitch-ramping resampling (`2/2` APU tests) and enabled `VICTORY_XMA_REFILL=1` in the `kapemero-legacy` preset.
* **ULTRA V15 Fix Patch:** Re-enabled 16-byte AVX1 vector stores on Sandy Bridge (`write_sites.rs`, `95/95` tests pass), fixed `copy_start`-relative 64 KiB WC piece alignment (`wc.rs`, `1/1` test passes), removed two dead assignments (`indirect.rs`), and capped default SSD cache in preset to `24576 MB` (24 GB).
* **Documentation & Reports:** Added [ULTRA_V15_AUDIT_AND_FIX_REPORT.md](docs/reports/ULTRA_V15_AUDIT_AND_FIX_REPORT.md) and updated [README.md](README.md), [BOOT27_28_CPU_AUDIT.md](docs/reports/BOOT27_28_CPU_AUDIT.md), [BENCHMARKS.md](docs/benchmarks/BENCHMARKS.md), [benchmarks.csv](docs/benchmarks/raw-data/benchmarks.csv), [ENGINEERING_LOG.md](docs/ENGINEERING_LOG.md), and [TROUBLESHOOTING.md](docs/guides/TROUBLESHOOTING.md).

## [Unreleased]
* Queued `kapemero-isa` **Wave 7** (4 generic Layer 3 patterns: `FMA3 [rsp]`, `ShiftMem [rsp]`, `BzhiMem`, `tzcnt/lzcnt + jmp rel8` = 44.9% of live open-world VEH).
* Queued **PGO build** (`rustc 1.100.1`) for `victory.exe` and Pillar 5 surgical fix for black skin-bake masks (`VICTORY_KEEP_GPU_WRITTEN`).

## [v0.4.8-pilar4-boot28-audit] - 2026-12-10
### Added
* Native Sandy Bridge compilation flag (`-C target-cpu=sandybridge`) in `.cargo/config.toml`.
* Series S streaming pool patch (`stream_budget.rs` at `0x24796bc`, `3977 -> 3072 MiB`).
* Polaris zero-visual-loss pipeline updates (`RT_MISS=1`, `NAN_SCRUB=1`, `EMU_INDEXED=1`, `EMU_VS_CULL=1`, `EARLY_DEPTH=1`, `LUT_SAMPLER_FIX=1`, `PORT_DESCRIPTORS=1`, `RECOMP_SKIP_SAME=1`, `killfx` anti-TDR filter, `clear_air` sanitization).
* Full technical audit report (`docs/reports/BOOT27_28_CPU_AUDIT.md`) and updated benchmarks/logs covering Boots #21-#28.

### Measured Results
* **Boot #27 (`v13.2`):** Eliminated GPU wait (`0.0 ms` across 25/25 samples, `64.6%` GPU busy), reached `7.5-8.3 FPS` in dense open-world (`3.5k-4.0k` draws), cut Descriptor Sync by `-78%` (`5.8-6.4 ms`), SSD cache hit rate `99.5%`, `FreeRAM` `2.55-3.01 GB`, 0 crashes / 0 TDRs.
* **Boot #28 (`v14A`):** 78-minute continuous open-world stress test (`82.77 GB` saved by SSD cache), disproved `VICTORY_THIN=1` on 4C/8T (`+70 ms` port 6 lock contention), and isolated `kapemero-isa` Wave 7 (`97,267 exc/s` live).

## [v0.4.6-pilar4-boot20-audit] - 2026-12-09
* Boot #20 open-world transition autopsy, CI workflow, contributor/security docs, and troubleshooting guide.

## [v0.4.5-pilar4-7fps-milestone] - 2026-12-09
* `kapemero-isa` v5-v6 (30/30 silicon tests, 98.15% native coverage), async GPU readback (`VICTORY_RELAY_COPY`), and `CARD_BUFFERS_MIN_KB=64` (copy-back `125-145 ms -> 4.4-5.3 ms`).
