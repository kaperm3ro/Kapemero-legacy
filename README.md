# Kapemero-legacy

**An independent Rust and x86_64 Assembly compatibility runtime designed to run and stabilize Xbox Series S builds of GTA VI on legacy PC hardware (2011 Intel Sandy Bridge CPUs without AVX2, AMD Polaris 8 GB GPUs, 16 GB DDR3, and mechanical HDDs).**

Created and maintained by **Kaper (`kaperm3ro`)**.

---

## Why This Project Exists

Modern console titles compiled for AMD Zen 2 + RDNA 2 + NVMe fail immediately on older PCs:
- **CPU:** 2011 Sandy Bridge processors lack AVX2, FMA3, F16C, BMI1/2, MOVBE, and LZCNT/TZCNT.
- **GPU:** AMD Polaris (RX 580) lacks hardware Ray Tracing and native Mesh Shaders.
- **Memory:** 16 GB DDR3 systems face heavy commit pressure and pagefile thrashing.
- **Storage:** Mechanical HDDs stall under parallel DirectStorage read queues.

**Kapemero-legacy** solves each bottleneck with dedicated Rust/Assembly modules, achieving **5.6-7.0 FPS** in dense 3D prison interiors (4,200-5,500 draws/frame), **98.15% native ISA coverage**, and **0 crashes / 0 TDRs** on the reference test bench.

## Reference Test Bench (Validated)

| Component | Specification | Legacy Barrier Overcome |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011 - 4C/8T, AVX1/SSE4.2) | No AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT |
| **Motherboard** | Biostar H61 (PCIe 2.0 x16) | Limited host-to-VRAM bus bandwidth |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | No hardware RT, no native Mesh Shaders |
| **RAM** | 16 GB DDR3 + 32 GB fixed SSD pagefile | Commit pressure (~17.1-17.6 GB) |
| **Storage** | Mechanical HDD (game files) + SSD (persistent cache) | Rotational seek latency under DirectStorage |

## Documentation

- **[Project Roadmap (All 5 Pillars)](docs/ROADMAP.md)** - Non-technical and technical explanation of how the project is built.
- **[Engineering Log (Boot #1 to Boot #19)](docs/ENGINEERING_LOG.md)** - Complete chronological record of every test, command, diagnostic, and fix.
- **[Reproducible Benchmarks](docs/BENCHMARKS.md)** - Per-scene FPS, frametime, CPU/GPU breakdown, and methodology.

## Quick Start (Windows x64 - Sandy Bridge Target)

### Prerequisites
- Rust Toolchain (`rustc` 1.88+ MSVC x86_64) + Visual Studio 2022 Build Tools (C++ / Windows SDK).
- DirectX 12 Agility SDK (`D3D12Core.dll` 1.620.2+) inside `D3D12/` next to the binary.
- Windows Registry `TdrDelay=10` and `TdrDdiDelay=10` for Polaris GPUs.

### Build (Release ThinLTO)
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo build --release -p victory
```

### Run with Unified Preset
```powershell
.\target\release\victory.exe run --preset kapemero-legacy "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

### Run Silicon Unit Tests (30/30 on Sandy Bridge)
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo test --release -p kapemero-isa
```

---

## Credits & Legal Notice

- **Upstream Base:** Built on top of the **victory-polaris** HLE/D3D12 runtime and early research by **OldWolf** and community contributors, preserving the original repository license.
- **Legal Notice:** This repository contains exclusively open-source ISA translation, storage, memory management, and documentation code. No game executables, assets, or proprietary files are distributed here.
