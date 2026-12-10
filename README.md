# Kapemero-legacy

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
![Status](https://img.shields.io/badge/status-experimental-orange)
![Version](https://img.shields.io/badge/version-v0.4.7--pilar4-blue)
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
| **RAM** | 16 GB DDR3 + 32 GB fixed SSD pagefile | Heavy commit pressure (~16.4-17.8 GB with 3,072 MiB pool patch) |
| **Storage** | Mechanical HDD (assets) + SSD (persistent cache) | High seek latency under parallel DirectStorage reads |

## Development Status & Known Limitations

| Pillar | Scope | Current State | Verified Bench Metrics (Through Boot #24 / Patch v11) |
| :--- | :--- | :--- | :--- |
| **Pillar 1** | `kapemero-isa` + `safecopy.rs` | Bench-validated (Wave 7 queued) | 98.15% native coverage (63,141 in-place + 328,976 caves), 30/30 silicon tests, `unhandled=0` |
| **Pillar 2** | `kapemero-hdd` | Bench-validated | C-LOOK elevator, `reads=2`, 32 GB SSD cache hitting **98.0%-98.2% hit rate** (17.97 GB saved) |
| **Pillar 3** | Polaris 3D Pipeline | Bench-validated | 1280x720 output, `UPSCALER=6`, `MESH_PACKED=0`, 0 TDRs, 0 crashes |
| **Pillar 4** | 3D Performance & Streaming | **Active** | **5.0-6.6 FPS** dense open-world/boat (3.3k-5.7k draws), **23-30 FPS** menus/light scenes, max frame spike **330.9 ms** (down from 10.18 s), 3,072 MiB Series S pool patch |
| **Pillar 5** | Visual Polish & Release | Planned | Addressing no-RT face patches, sky/horizon artifacts, and Mesh-as-VS GPU optimization |

### Known Limitations (Honest Assessment)
- **GPU ceiling on Polaris:** RX 580 GPU time sits at 65-121 ms/frame in dense open-world scenes (3,300-5,700 draws/frame), while CPU prep is steady at 35-48 ms and copy-back at 4.8-7.5 ms.
- **Visual artifacts under no-RT:** Character faces still exhibit dark patches in some cutscenes, and bright sky/horizon areas can show blue/black HDR artifacts.
- **Open-world VEH hotspots:** Four city/combat instructions (`tzcnt+jmp`, `bzhi[mem]`, `vcvtps2ph[mem]`, `vfmadd213ss[rsp+idx]`) are queued for `kapemero-isa` Wave 7.

## Documentation

- **[System Architecture](docs/ARCHITECTURE.md)** - Crate dependency graph, execution pipeline, and data flow.
- **[Benchmark Results](docs/benchmarks/BENCHMARKS.md)** - Before/after optimization deltas and Boot #13-#24 progression.
- **[Benchmark Methodology](docs/benchmarks/METHODOLOGY.md)** - Test controls, limitations, and [raw CSV data](docs/benchmarks/raw-data/benchmarks.csv).
- **[Troubleshooting Guide](docs/guides/TROUBLESHOOTING.md)** - Verified crash codes, freeze fixes, and open issues.
- **[Project Roadmap](docs/ROADMAP.md)** - Plain-English and technical breakdown of all 5 pillars.
- **[Engineering Log](docs/ENGINEERING_LOG.md)** - Chronological log from Boot #1 through Boot #24.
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
cargo test --release -p victory-loader --lib stream_budget
cargo build --release --bin victory
.\target\release\victory.exe warm --used
.\target\release\victory.exe run --preset kapemero-legacy --console series-s "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

## Credits & Legal Notice
- **Upstream Base:** Built on the **victory-polaris** HLE/D3D12 runtime and community research by **OldWolf** and contributors under the original license.
- **Legal Notice:** Contains exclusively open-source compatibility code, tooling, and documentation. No game binaries or proprietary assets are distributed.
