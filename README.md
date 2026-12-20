# Kapemero-Legacy

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
![Release](https://img.shields.io/badge/release-v0.1.0--alpha-blue)
![Tests](https://img.shields.io/badge/offline%20tests-430%20passing%20(31%2F31%20ISA)-brightgreen)
![License](https://img.shields.io/badge/license-GPL--3.0--or--later-lightgrey)
![Platform](https://img.shields.io/badge/target-Sandy%20Bridge%20%2B%20Polaris%20%2B%2016GB%20%2B%20HDD-orange)

> **Important - Read Before Downloading:**
> **Kapemero-Legacy is NOT a plug-and-play launcher meant for playing and finishing the game.**
> It is an open-source **legacy hardware preservation and stability project** built to push the limits of 2011-2017 PC hardware, prove clean booting and streaming without crashes, and maintain a reproducible baseline. Small incremental updates will be released over time.

An open-source Rust and x86_64 Assembly compatibility fork of `VIctory` enabling user-supplied Xbox Series S builds (`game_scarlett_master.exe`) to boot, stream, and render cleanly on legacy Windows 10 x64 PCs without AVX2, hardware Mesh Shaders, or NVMe storage.

Maintained by **Kaper (`kaperm3ro`)**.

## Table of Contents
- [Reference Hardware](#reference-hardware)
- [Architecture Overview](#architecture-overview)
- [Validated Baseline (v0.1.0-alpha)](#validated-baseline-v010-alpha)
- [Locked Stability Invariants & Known Limitations](#locked-stability-invariants--known-limitations)
- [Quick Start](#quick-start)
- [Building From Source](#building-from-source)
- [Documentation & Archive](#documentation--archive)
- [Credits & Legal Notice](#credits--legal-notice)

## Reference Hardware

| Component | Validated Bench Specification | Legacy Constraint Addressed |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011, 4C/8T) | AVX1/SSE4.2 only; no AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT |
| **Motherboard** | Biostar H61 (PCIe 2.0 x16) | Limited host-to-VRAM bandwidth (~6 GB/s practical) |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | Wave64 only; no hardware Mesh Shaders, no DXR / Ray Tracing |
| **Memory** | 16 GB DDR3 + 32 GB fixed SSD pagefile | Severe RAM/VRAM commit pressure under open-world streaming |
| **Storage** | Rotational mechanical HDD (assets) + SSD (OS & cache) | High seek latency under parallel DirectStorage reads |
| **OS** | Windows 10 x64 | Native D3D12 with Agility SDK (`D3D12Core.dll`) |

## Architecture Overview

1. **Sandy Bridge ISA Compatibility (`crates/kapemero-isa`):** Lowers unsupported console x86-64 instructions (AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT) via static in-place patches and +/-2 GiB W^X code caves, backed by a lock-free XSTATE VEH fallback. Host crates compile strictly with `-C target-cpu=sandybridge` (31/31 silicon tests passing, Wave 7).
2. **Legacy HDD & 16 GB RAM Streaming (`crates/kapemero-hdd`, DirectStorage & XMem):** Auto-detects rotational HDDs to activate serialized platter reads, 512 KiB singleflight slabs, a C-LOOK elevator scheduler, and persistent SSD caching. Pairs this with `libdeflate 1.26.1` decompression, all 4 console DirectStorage priority classes (including realtime), write-watched large allocations (`VICTORY_ALLOC_WATCHED_KB`), allocator capping (`VICTORY_LISTS_PER_ALLOCATOR=16`), and shared GPU aperture back-off (`VICTORY_SEGMENT_TIGHT=85`).
3. **Polaris / RX 580 D3D12 Translation (`victory-gpu` & `victory-shader`):** Emulates mesh shading on GCN 4.0 with **Mesh-as-Vertex-Shader (`VICTORY_MESH_VS`)**, protects GPU-written mipmaps (`VICTORY_KEEP_GPU_WRITTEN=1`) and placed GPU-to-GPU copies (`VICTORY_PLACED_COPIED=1`) to eliminate black character faces, fixes `UNKNOWN` RTV/DSV formats on typeless host copies (#3436), validates typed buffer SRV/UAV formats against real D3D12 `CheckFeatureSupport` (#4179), reduces CPU comparison/recording overhead (`VICTORY_CARD_COMPARE_EVERY=30`, `VICTORY_OPT_VIEW_MIRROR=1`, `VICTORY_OPT_LIST_REUSE=1`, `VICTORY_OPT_RELEASE_HELD=1`, `VICTORY_PRELUDE_BATCH=1`), tightens 8 GB VRAM residency to cut PCIe/DDR3 spill (`-1.06 GB` shared RAM), deduplicates D3D12 root signatures (`VICTORY_ROOT_SIGNATURE_CACHE=1`), and supports **Same-Card Optical Flow Frame Generation (`VICTORY_IGPU_FG=2|3`)** (~2.0 ms GPU cost in 3D on RX 580).
4. **Native Direct2D GUI Launcher (`apps/kapemero-launcher/`):** Standalone Vice City Bento Grid launcher (`kapemero-launcher.exe`, ~640 KB, 0 external runtimes) with 1-click graphics profiles, procedural sunset banner (optional local `banner.png|jpg` override), live `@fg=1|2|3` / `@sharpen` / `@ambient` controls, safe GPU ms pass tuning, locked RX 580/Sandy Bridge invariants, non-Admin & `D3D12Core.dll` health checks, game-mode freeze to system tray, and built-in benchmark reporting.
5. **Audio Subsystem (`victory-hle`):** Enables Windows MMCSS thread scheduling (`VICTORY_AUDIO_MMCSS=1`), async Opus/DSP worker threads, and full `XApuState` phone audio conversion.

## Validated Baseline (v0.1.0-alpha)

Measured on the reference hardware above (source revision `28e8cf8`, `--console series-s --preset kapemero-legacy`, 1280x720 / 0.67 render scale):

| Metric | Verified Result (`v0.1.0-alpha`) |
| :--- | :--- |
| **Continuous Live Run** | ~9 minutes (`546.9s`), `Exit Code: 0` |
| **Error / Crash Rate** | **0 fatal errors**, **0 OOM**, **0 TDR / DEVICE_REMOVED (`0x887A`)**, **0 illegal instructions (`0xC000001D`)** |
| **Frame Rate (On Foot)** | **3-5 FPS** stable (~235-305 ms/frame, 7,500-9,000 draws/frame) |
| **Frame Rate (Driving / Heavy HDD)** | **2-3 FPS** under continuous open-world asset streaming |
| **Visuals & Audio** | Intact character faces (black-face bug resolved), intact world textures, working audio |
| **Shader Cache Preservation** | **0% invalidation** (38,231 cached entries / ~2.12 GB preserved intact) |
| **Offline Test Suite** | **430 automated unit/regression tests passing** across `kapemero-isa` (31/31), `kapemero-hdd`, `victory-hle`, `victory-gpu`, and `xtask` |

## Locked Stability Invariants & Known Limitations

Kapemero-Legacy prioritizes **visual integrity and stability** over inflated frame rates obtained by stripping lighting or breaking geometry. The release launcher enforces these locked invariants:
- `VICTORY_THIN=0` (enabling `THIN=1` causes severe lock contention and VRAM/heap pressure on 4C/8T Sandy Bridge).
- `VICTORY_MESH_PACKED=0` (enabling `MESH_PACKED=1` causes polygon explosions and deadlocks on RX 580 2048SP).
- `VICTORY_SKIP_CLEAR=0` and **ScreenProbes active** (skipping them causes sky corruption and pitch-black interiors).
- **Do NOT use the legacy upstream script `rx580/run_rx580.ps1`** - it enables `THIN=1` and `SKIP_CLEAR=1`, disables audio, and skips ScreenProbes. Always use `play-kapemero-legacy.ps1` from the release package.

### Honest Limitations
- **CPU/Hardware Ceiling:** Translating ~329k unsupported instruction sites and preparing 7,500-9,000 draws/frame (~60-68 ms/frame CPU prep) on a 2011 i7-2600 + RX 580 + HDD puts the realistic, visually intact baseline at **3-5 FPS** (2-3 FPS driving).
- **Single-Bench Validation:** Metrics reflect controlled testing on the reference hardware listed above and have not yet been broadly reproduced across all legacy CPU/GPU combinations.
- **PGO Ready for Capture:** Sandy Bridge PGO infrastructure (`cargo xtask pgo`) and orderly `.profraw` flush hooks (`VICTORY_PGO_FLUSH` / `LLVM_PROFILE_FILE` with 5s failsafe watchdog) are in place and ready for profile capture builds.

## Quick Start

### Using the Prebuilt Release Package (Recommended)
1. Download `Kapemero-Legacy-v0.1.0-alpha-win64-sandybridge-polaris.zip` and `SHA256SUMS.txt` from the [GitHub Releases](https://github.com/kaperm3ro/Kapemero-legacy/releases) page.
2. Extract the archive to a dedicated folder **outside** your game directory and verify the SHA-256 hash.
3. Place the Microsoft Direct3D 12 Agility SDK (`D3D12Core.dll` 1.620.2+) into `.\D3D12\D3D12Core.dll` next to `victory.exe`.
4. Open a **NORMAL (non-Administrator) Windows PowerShell** window *(running as Administrator isolates the AMD driver DxCache)* and run:
```powershell
Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force
.\play-kapemero-legacy.ps1 -GameDir "E:\Path\To\Game"
```
*(Add `-DryRun` to verify paths and environment setup without launching the game.)*

## Building From Source

### Prerequisites
- Rust 1.88+ (MSVC x86_64) + Visual Studio 2022 Build Tools (C++ / Windows SDK; `.cargo/config.toml` configures `-C target-cpu=sandybridge` and MSVC C11 atomics for `libdeflate-sys`).
- DirectX 12 Agility SDK (`D3D12Core.dll`) in `D3D12/` beside the built executable.
- Windows Registry `TdrDelay=10` and `TdrDdiDelay=10` recommended on Polaris GPUs.

### Build & Verify
```powershell
cargo test --release -p kapemero-isa --lib
cargo test --release -p kapemero-hdd
cargo build --release -p victory
cargo build --release -p kapemero-launcher
```

## Documentation & Archive

- **[Changelog](CHANGELOG.md)** - Release history through `v0.1.0-alpha`.
- **[Contributing](CONTRIBUTING.md)** | **[Security](SECURITY.md)** | **[Code of Conduct](CODE_OF_CONDUCT.md)**
- **Historical Pre-Alpha Engineering Records (Boots #1-#20):** [System Architecture](docs/ARCHITECTURE.md), [Benchmark Results](docs/benchmarks/BENCHMARKS.md), [Benchmark Methodology](docs/benchmarks/METHODOLOGY.md), [Raw CSV Data](docs/benchmarks/raw-data/benchmarks.csv), [Engineering Log](docs/ENGINEERING_LOG.md), [Troubleshooting](docs/guides/TROUBLESHOOTING.md), and [Roadmap](docs/ROADMAP.md). *(Note: these files document earlier Pillar 1-4 milestones prior to the Phase 2 / v0.1.0-alpha stabilization baseline.)*

## Credits & Legal Notice

- **License:** GNU General Public License v3.0 or later (`GPL-3.0-or-later`) - see [LICENSE](LICENSE).
- **Upstream & Adapted Open-Source Credits:** Built upon the **VIctory / larp** ecosystem and early research by **OldWolf**, with GPL-3.0-or-later adaptations credited to **bymsec/victory-rx580**, **kalinizer/victory-polaris**, **ReTerryDavis/ReVIctory**, **lobomfz/VIctory-xmem**, **bgrenat/larp-gta**, **caiocpl/victory-low-end**, **DanShag/deVIant** / **CNF Larp**, and **libdeflate** (MIT License).
- **Legal Notice:** This repository and its releases contain **NO game files, NO game assets, NO saves, NO shader caches, and NO proprietary Microsoft binaries**. Users must supply their own copy of the Xbox Series title and the Direct3D 12 Agility SDK.
