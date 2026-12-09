# Kapemero-legacy

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
![Status](https://img.shields.io/badge/status-experimental-orange)
![Version](https://img.shields.io/badge/version-v0.4.6--pilar4-blue)
![ISA Tests](https://img.shields.io/badge/silicon%20tests-30%2F30%20passing-brightgreen)
![Platform](https://img.shields.io/badge/platform-Windows%20x64%20(Sandy%20Bridge%20%2B%20Polaris)-lightgrey)

> **Experimental Research Project:** Kapemero-legacy is an active, single-bench engineering fork. All metrics reflect controlled measurements on the reference hardware below and have not yet been independently reproduced across other systems.

An open-source Rust and x86_64 Assembly compatibility runtime enabling Xbox Series S builds of GTA VI (`game_scarlett_master.exe`) to boot and run on legacy PC hardware (2011 Intel Sandy Bridge CPUs without AVX2, AMD Polaris 8 GB GPUs without hardware RT/Mesh Shaders, 16 GB DDR3, and mechanical HDDs).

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
| **Motherboard** | Biostar H61 (PCIe 2.0 x16) | ~6 GB/s practical host-to-VRAM bus bandwidth |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | No hardware Ray Tracing, no native Mesh Shaders |
| **RAM** | 16 GB DDR3 + 32 GB fixed SSD pagefile | Heavy commit pressure (17.1-19.9 GB in open-world streaming) |
| **Storage** | Mechanical HDD (assets) + SSD (persistent cache) | High seek latency under parallel DirectStorage reads |

## Development Status & Known Limitations

| Pillar | Scope | Current State | Verified Bench Metrics (Through Boot #20) |
| :--- | :--- | :--- | :--- |
| **Pillar 1** | `kapemero-isa` + `safecopy.rs` | Bench-validated (iterating for city hotspots) | 98.15% native coverage (63,141 in-place + 328,976 caves), 30/30 silicon tests, `unhandled=0` |
| **Pillar 2** | `kapemero-hdd` | Bench-validated (tuning concurrency) | C-LOOK elevator, 512 KiB slab cache, BLAKE3 SSD cache (up to 211 MB/s warm boot) |
| **Pillar 3** | Polaris 3D Pipeline | Bench-validated | 1280x720 output, `UPSCALER=6`, ~4.8 GB VRAM saved via drop-mips, 0 TDRs |
| **Pillar 4** | 3D Performance & Open-World Pacing | **Active** | 5.6-7.0 FPS dense interiors; 10-14.4 FPS lighter scenes; 0.4-3.9 FPS during cold open-world streaming |
| **Pillar 5** | Visual Polish & Release | Planned | Pending Pillar 4 open-world stability and texture streaming fixes |

### Known Limitations (Honest Assessment)
- **Open-world / high-action drops (Boot #20):** Entering dense open-world streaming triggers 0.4-3.9 FPS drops and missing textures when aggressive 16 GB RAM caps starve the texture staging pool, 8 concurrent HDD readers saturate SATA (75%-96%), and uncached city shaders compile live.
- **GPU ceiling on Polaris:** RX 580 GPU time sits at 68-117 ms/frame in dense interiors depending on the no-RT lighting pass.
- **Visual artifacts under no-RT:** Character faces show black NaN/lighting patches; disabling `VICTORY_FLOOR_GLOSS_FIX` reintroduces bright eye reflections, and `VICTORY_AMBIENT=constant` washes out outdoor exposure.
- **16 GB RAM commit pressure:** Open-world commit reaches 18.4-19.9 GB, requiring cooperative HDD/SSD/GPU pacing instead of hard staging caps.

## Documentation

- **[System Architecture](docs/ARCHITECTURE.md)** - Crate dependency graph, execution pipeline, and data flow.
- **[Benchmark Results](docs/benchmarks/BENCHMARKS.md)** - Before/after optimization deltas and Boot #13-#20 progression.
- **[Benchmark Methodology](docs/benchmarks/METHODOLOGY.md)** - Test controls, limitations, and [raw CSV data](docs/benchmarks/raw-data/benchmarks.csv).
- **[Troubleshooting Guide](docs/guides/TROUBLESHOOTING.md)** - Verified crash codes, texture streaming failures, and open issues.
- **[Project Roadmap](docs/ROADMAP.md)** - Plain-English and technical breakdown of all 5 pillars.
- **[Engineering Log](docs/ENGINEERING_LOG.md)** - Chronological log from Boot #1 through Boot #20.
- **[Changelog](CHANGELOG.md)** | **[Contributing](CONTRIBUTING.md)** | **[Security](SECURITY.md)**

## Quick Start

### Prerequisites
- Rust 1.88+ (MSVC x86_64) + Visual Studio 2022 Build Tools (C++ / Windows SDK).
- DirectX 12 Agility SDK (`D3D12Core.dll` 1.620.2+) inside `D3D12/` next to `victory.exe`.
- Windows Registry `TdrDelay=10` and `TdrDdiDelay=10` on Polaris GPUs.

### Build, Test & Run
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo test --release -p kapemero-isa
cargo build --release -p victory
.\target\release\victory.exe warm --used
.\target\release\victory.exe run --preset kapemero-legacy "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

## Credits & Legal Notice
- **Upstream Base:** Built on the **victory-polaris** HLE/D3D12 runtime and community research by **OldWolf** and contributors under the original license.
- **Legal Notice:** Contains exclusively open-source compatibility code, tooling, and documentation. No game binaries or proprietary assets are distributed.
