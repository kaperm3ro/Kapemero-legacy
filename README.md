# Kapemero-legacy

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)

> **Experimental Research Project:** Kapemero-legacy is an active, single-bench engineering fork. All metrics reflect controlled measurements on the reference hardware below and have not yet been independently reproduced across other systems. **No game files, executables, or proprietary assets are included.**

An open-source Rust and x86_64 Assembly compatibility runtime enabling Xbox Series S builds of GTA VI (`game_scarlett_master.exe`) to boot and run on legacy PC hardware (2011 Intel Sandy Bridge CPUs without AVX2, AMD Polaris 8 GB GPUs without hardware RT/Mesh Shaders, 16 GB DDR3, and mechanical HDDs).

## Reference Test Bench (Verified)
* **CPU:** Intel Core i7-2600 (2011 Sandy Bridge, Family 6 Model 42 Stepping 7, 4C/8T @ 3.40 GHz base; L1 256 KB / L2 1 MB / L3 8 MB; AVX1/SSE4.2 only -- no AVX2, FMA3, F16C, BMI1/2, MOVBE, or LZCNT/TZCNT)
* **Motherboard:** BIOSTAR H61MLB (PCIe 2.0 x16, BIOS 4.6.4)
* **GPU:** AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0, Driver `31.0.12027.9001`)
* **RAM:** 16 GB DDR3-1333 Dual Channel (`2x8 GB`, 21.33 GB/s theoretical) + 32 GB fixed SSD pagefile
* **Storage:** Mechanical HDD (`E:`) for game archives + SSD (`C:`) for persistent BLAKE3 streaming/shader cache
* **OS / Toolchain:** Windows 10 Pro x64 (Build 19045) | `rustc 1.100.1` (`-C target-cpu=sandybridge`, ThinLTO)

## Development Status & Key Milestones (Through Boot #28)

| Pillar | Scope | Status | Verified Bench Metrics (Boot #27 / #28) |
| :--- | :--- | :--- | :--- |
| **Pillar 1** | `kapemero-isa` + AVX1 `safecopy.rs` | Bench-validated (Wave 7 queued) | **98.15%** native ISA coverage (`63,141` in-place + `328,976` caves), **30/30** silicon tests, `unhandled=0`. Wave 7 isolated 4 generic open-world patterns (44.9% of live VEH). |
| **Pillar 2** | `kapemero-hdd` + `stream_budget.rs` | Bench-validated | C-LOOK elevator, 512 KiB slab cache, 32 GB BLAKE3 SSD cache (**99.5%** hit rate in Boot #27; **82.77 GB** saved in 78-min Boot #28), `3.91 ms` HDD lock wait, `3072 MiB` streaming pool patch (`0x24796bc`). |
| **Pillar 3** | Polaris 3D Pipeline & Shaders | Bench-validated | `1280x720` (`0.67` scale + CAS `0.45`), `EMU_INDEXED=1` + `EMU_VS_CULL=1`, `EARLY_DEPTH=1`, `RT_MISS=1`, `NAN_SCRUB=1`, clean sky/reflections, **0 crashes / 0 TDRs** in 78-min continuous session. |
| **Pillar 4** | 3D Performance & CPU Bottleneck | **Final Stretch** | **Boot #27 (`v13.2`):** **7.5-8.3 FPS** dense open-world (`3.5k-4.0k` draws), **0.0 ms GPU wait** (`64.6%` GPU busy -> ~11.1 FPS GPU ceiling), Descriptor Sync **5.8-6.4 ms (-78%)**, Heap Buffers **3.91 ms**, `FreeRAM` **2.55-3.01 GB**. Remaining target: cut ~35 ms CPU critical path (Wave 7 + PGO) to cross **10+ FPS**. |
| **Pillar 5** | Visual Polish & Release | Planned | Surgical fix for black skin-bake masks (`VICTORY_KEEP_GPU_WRITTEN`), cutscene polish, phone-call audio softlock investigation, and final release packaging. |

## Build & Run (PowerShell Normal -- Do NOT Run as Administrator)
> Running as Administrator isolates AMD's `DxCache` and forces cold shader recompilation. Always build and launch from a standard user PowerShell session.

```powershell
cargo test --release -p kapemero-isa
cargo build --release --bin victory
.\target\release\victory.exe run --preset kapemero-legacy --console series-s "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

## Documentation & Reports
* **[Boot #27 & #28 Technical CPU/GPU Audit Report](docs/reports/BOOT27_28_CPU_AUDIT.md)** -- Quantitative hardware inventory, frame-time math, GPU-to-CPU bottleneck inversion, `VICTORY_THIN` A/B rejection, and Wave 7 disassembly.
* **[Benchmark Results](docs/benchmarks/BENCHMARKS.md)** -- Progression from Boot #13 (0.6 FPS) through Boot #28, plus [Raw CSV Data](docs/benchmarks/raw-data/benchmarks.csv) and [Methodology](docs/benchmarks/METHODOLOGY.md).
* **[Engineering Log (Boots #1-#28)](docs/ENGINEERING_LOG.md)** -- Complete chronological record of all 28 boots, regressions, and fixes.
* **[Troubleshooting Guide](docs/guides/TROUBLESHOOTING.md)** -- Verified crash codes, dark-room/fragment regressions, audio softlocks, and open issues.
* **[System Architecture](docs/ARCHITECTURE.md)** | **[Project Roadmap](docs/ROADMAP.md)** | **[Changelog](CHANGELOG.md)** | **[Contributing](CONTRIBUTING.md)** | **[Security](SECURITY.md)**