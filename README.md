<div align="center">

# KAPEMERO-LEGACY // GTA VI

![Vice Sunset](https://img.shields.io/badge/VICE_SUNSET-FF6B9D?style=for-the-badge)
![Leonida Cyan](https://img.shields.io/badge/LEONIDA_CYAN-00E5FF?style=for-the-badge)
![Gold Coast](https://img.shields.io/badge/GOLD_COAST-FFB800?style=for-the-badge)
![Miami Night](https://img.shields.io/badge/MIAMI_NIGHT-9D4EDD?style=for-the-badge)

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-ff6b9d.svg)](LICENSE)
[![Target ISA](https://img.shields.io/badge/CPU-Sandy%20Bridge%20AVX1-00e5ff.svg)](docs/reports/BOOT27_28_CPU_AUDIT.md)
[![Target GPU](https://img.shields.io/badge/GPU-Polaris%208GB%20GCN4-ffb800.svg)](docs/benchmarks/BENCHMARKS.md)

> **Experimental Research Project:** Kapemero-legacy is an active, single-bench engineering fork. All metrics reflect controlled measurements on the reference bench below and have not yet been independently reproduced across other systems. **No game files, executables, or proprietary assets are hosted or included.**

</div>

---

An open-source Rust and x86_64 Assembly compatibility runtime enabling Xbox Series S builds of GTA VI (`game_scarlett_master.exe`) to boot and run on legacy PC hardware: **2011 Intel Sandy Bridge CPUs without AVX2**, **AMD Polaris 8 GB GPUs without hardware RT or Mesh Shaders**, **16 GB DDR3**, and **mechanical HDDs + SSD cache**.

## Reference Test Bench (Verified)

* **CPU:** Intel Core i7-2600 (2011 Sandy Bridge, Family 6 Model 42 Stepping 7, 4C/8T @ 3.40 GHz base; L1 256 KB / L2 1 MB / L3 8 MB; AVX1/SSE4.2 only -- no AVX2, FMA3, F16C, BMI1/2, MOVBE, or LZCNT/TZCNT).
* **Motherboard & RAM:** BIOSTAR H61MLB (PCIe 2.0 x16, BIOS 4.6.4) | 16 GB DDR3-1333 Dual Channel (`2x8 GB`, 21.33 GB/s theoretical) + fixed SSD `pagefile.sys`.
* **GPU:** AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0, `VEN_1002&DEV_6FDF`, Driver `31.0.12027.9001`).
* **Storage:** Mechanical HDD (`E:`) for game archives + SSD (`C:`) for persistent BLAKE3 streaming and shader caches (tuned for a 120 GB SSD target with 24 GB stream-cache cap).
* **OS & Toolchain:** Windows 10 Pro x64 (Build 19045) | `rustc 1.100.1` (`-C target-cpu=sandybridge`, ThinLTO, `llvm-tools-preview` ready for PGO).

## Development Status & Milestones (Through ULTRA V15 / Boot #28)

| Pillar | Scope | Status | Verified Metrics & Engineering Notes |
| :--- | :--- | :--- | :--- |
| **Pillar 1** | `kapemero-isa` + AVX1 `safecopy.rs` + `write_sites.rs` | **ULTRA V15 Wave 7** | **31/31** silicon tests pass; **Wave 7** adds `FMA3 [rsp+idx]`, `ShiftMem [rsp]`, `BzhiMem`, and `4B tzcnt/lzcnt + jmp` fusion (`cave_lowered=329,308`, `remaining_veh=7,072`, `silent_trapped=71` on main PE); 16B AVX1 vector stores re-enabled on Sandy Bridge. |
| **Pillar 2** | `kapemero-hdd` + `stream_budget.rs` + `wc.rs` | **Bench-validated** | C-LOOK elevator, 512 KiB singleflight slab cache, BLAKE3 SSD cache (**99.5%** hit rate in Boot #27; **82.77 GB** saved in 78-min Boot #28), `3072 MiB` Series S pool patch (`0x24796bc`), 24 GB SSD cap, and `copy_start`-aligned 64 KiB WC compare-skip. |
| **Pillar 3** | Polaris 3D Pipeline, Shaders & `apu.rs` | **Bench-validated** | `1280x720` (`0.67` scale + CAS `0.45`), `EMU_INDEXED=1` + `EMU_VS_CULL=1`, `EARLY_DEPTH=1`, `RT_MISS=1`, `NAN_SCRUB=1`, `0` crashes / `0` TDRs in 78-min Boot #28; `apu.rs` now supports `DECODE_CONVERT_OPUS` + `CONVERT_PCM` pitch resampling with `VICTORY_XMA_REFILL=1` for phone-call audio. |
| **Pillar 4** | 3D Performance & CPU Bottleneck | **Active Tuning** | **Boot #27 (`v13.2`):** **7.5-8.3 FPS** dense open-world (`3.5k-4.0k` draws), **`0.0 ms` GPU wait** (`64.6%` GPU busy -> `~11.14 FPS` RX 580 ceiling), Descriptor Sync **5.8-6.4 ms (-78%)**, Heap Buffers **3.91 ms**. `VICTORY_THIN=1` rejected on 4C/8T (`+70 ms` port 6 lock contention in Boot #28); `THIN=0` restored. |
| **Pillar 5** | Visual Polish & Release | **Planned** | Surgical protection for GPU-written skin-bake masks (`VICTORY_KEEP_GPU_WRITTEN`), cutscene/interior balance preservation, and PGO profile capture. |

## Build & Run (Normal PowerShell -- Do NOT Run as Administrator)

> Running as Administrator isolates AMD's `DxCache` and can force cold shader recompilation. Always build and run from a standard non-Admin PowerShell session.

```powershell
cargo test --release -p kapemero-isa --lib
cargo test --release -p victory-loader --lib
cargo build --release --bin victory
.\target\release\victory.exe run --preset kapemero-legacy --console series-s "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

## Reports, Benchmarks & Documentation

* **[ULTRA V15 Audit & Remediation Report](docs/reports/ULTRA_V15_AUDIT_AND_FIX_REPORT.md)** -- Complete breakdown of Wave 7, phone-call audio resampling, preset alignment, code fixes, and hardware/SM 6.6 false-positive triage.
* **[Boot #27 & #28 Technical CPU/GPU Audit Report](docs/reports/BOOT27_28_CPU_AUDIT.md)** -- Hardware baseline, frame-time math, GPU-to-CPU inversion, `VICTORY_THIN` A/B rejection, and Wave 7 hotspot analysis.
* **[Benchmark Results](docs/benchmarks/BENCHMARKS.md)** -- Progression from Boot #13 through Boot #28, plus [Raw CSV Data](docs/benchmarks/raw-data/benchmarks.csv) and [Methodology](docs/benchmarks/METHODOLOGY.md).
* **[Engineering Log (Boots #1-#28)](docs/ENGINEERING_LOG.md)** -- Chronological engineering record across boots, regressions, and fixes.
* **[Troubleshooting Guide](docs/guides/TROUBLESHOOTING.md)** -- Verified regressions, open issues, and hardware/driver notes.
* **[System Architecture](docs/ARCHITECTURE.md)** | **[Project Roadmap](docs/ROADMAP.md)** | **[Changelog](CHANGELOG.md)** | **[Contributing](CONTRIBUTING.md)** | **[Security](SECURITY.md)**
