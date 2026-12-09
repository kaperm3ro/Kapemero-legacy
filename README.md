# Kapemero-legacy

![Status](https://img.shields.io/badge/status-experimental-orange)
![Version](https://img.shields.io/badge/version-v0.4.5--pilar4-blue)
![ISA Tests](https://img.shields.io/badge/silicon%20tests-30%2F30%20passing-brightgreen)
![Platform](https://img.shields.io/badge/platform-Windows%20x64%20(Sandy%20Bridge%20%2B%20Polaris)-lightgrey)

> **Experimental Research Project:** Kapemero-legacy is an active, single-bench engineering fork. Performance numbers and stability results reflect controlled measurements on the reference hardware below and have not yet been independently reproduced across diverse configurations.

An open-source Rust and x86_64 Assembly compatibility runtime enabling Xbox Series S builds of GTA VI (`game_scarlett_master.exe`) to boot and render on legacy PC hardware (2011 Intel Sandy Bridge CPUs without AVX2, AMD Polaris 8 GB GPUs without hardware RT/Mesh Shaders, 16 GB DDR3, and mechanical HDDs).

Maintained by **Kaper (`kaperm3ro`)**.

## Table of Contents
- [Reference Hardware](#reference-hardware)
- [Development Status & Known Limitations](#development-status--known-limitations)
- [Documentation](#documentation)
- [Quick Start](#quick-start)
- [Credits & Legal Notice](#credits--legal-notice)

## Reference Hardware

| Component | Specification | Legacy Constraint |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011, 4C/8T) | AVX1/SSE4.2 only; no AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT |
| **Motherboard** | Biostar H61 (PCIe 2.0 x16) | ~6 GB/s practical host-to-VRAM bandwidth |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | No hardware Ray Tracing, no native Mesh Shaders |
| **RAM** | 16 GB DDR3 + 32 GB fixed SSD pagefile | Heavy commit pressure (~17.1-17.6 GB) |
| **Storage** | Mechanical HDD (assets) + SSD (cache) | High seek latency under parallel DirectStorage reads |

## Development Status & Known Limitations

| Pillar | Scope | Current State | Verified Metrics (Boot #19) |
| :--- | :--- | :--- | :--- |
| **Pillar 1** | `kapemero-isa` + `safecopy.rs` | Feature-complete (bench validated) | 98.15% native coverage (63,141 in-place + 328,976 code caves), 30/30 silicon tests, `unhandled=0` |
| **Pillar 2** | `kapemero-hdd` | Feature-complete (bench validated) | C-LOOK elevator, 512 KiB slab cache, 12 GB BLAKE3 SSD cache (up to 211 MB/s warm boot) |
| **Pillar 3** | Polaris 3D Pipeline | Feature-complete (bench validated) | 1280x720 output, `UPSCALER=6`, ~4.8 GB VRAM saved via drop-mips, 0 TDRs |
| **Pillar 4** | 3D Performance & No-RT Lighting | **In Progress** | 5.6-7.0 FPS in dense interiors (4.2k-5.5k draws), 4.4-5.3 ms copy-back, 49-55 ms CPU prep |
| **Pillar 5** | Visual Polish & Release | Planned | Pending Pillar 4 GPU optimization and visual bugfixes |

### Known Limitations
- **GPU-bound on Polaris:** At Boot #19, RX 580 GPU time is 68-117 ms/frame depending on no-RT lighting mode, making it the primary FPS ceiling.
- **Visual artifacts under no-RT:** Character faces exhibit black NaN/SSS patches under certain lighting conditions; indoor lighting relies on approximations without RTGI.
- **RAM pressure on 16 GB:** Committed memory sits at 17.1-17.6 GB, requiring a fixed SSD pagefile.

## Documentation

- **[System Architecture](docs/ARCHITECTURE.md)** - Crate dependency graph, execution pipeline, and data flow.
- **[Benchmark Results](docs/benchmarks/BENCHMARKS.md)** - Before/after optimization deltas and per-scene frametimes.
- **[Benchmark Methodology](docs/benchmarks/METHODOLOGY.md)** - Test procedure, controls, and [raw CSV data](docs/benchmarks/raw-data/boot13_to_boot19.csv).
- **[Project Roadmap](docs/ROADMAP.md)** - Plain-English and technical overview of all 5 pillars.
- **[Engineering Log](docs/ENGINEERING_LOG.md)** - Historical boot-by-boot log (Boot #1 to Boot #19).

## Quick Start

### Prerequisites
- Rust 1.88+ (MSVC x86_64) + Visual Studio 2022 Build Tools (C++ / Windows SDK).
- DirectX 12 Agility SDK (`D3D12Core.dll` 1.620.2+) in `D3D12/` alongside `victory.exe`.
- Registry `TdrDelay=10` and `TdrDdiDelay=10` on Polaris GPUs.

### Build, Test & Run
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo test --release -p kapemero-isa
cargo build --release -p victory
.\target\release\victory.exe run --preset kapemero-legacy "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

## Credits & Legal Notice
- **Upstream Base:** Built on the **victory-polaris** HLE/D3D12 runtime and early research by **OldWolf** and community contributors under the original license.
- **Legal Notice:** Contains only open-source compatibility code and documentation. No game binaries or proprietary assets are distributed.
