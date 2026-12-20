<div align="center">

![Kapemero-Legacy — Big Update v0.2.0 Vice City Edition](docs/assets/vice_city_banner.svg)

<br/>

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
![Big Update](https://img.shields.io/badge/BIG%20UPDATE-v0.2.0%20Vice%20City-C9349B?style=flat-square&labelColor=3B146B)
![3D FPS](https://img.shields.io/badge/3D%20Open%20World-3.8--5.5%20FPS%20Native%20%7C%20~8--15%20FG-F36A78?style=flat-square&labelColor=3B146B)
![FrameGen](https://img.shields.io/badge/RX%20580%20FrameGen-2x%20%2F%203x%20(2.0%20ms%20GPU)-FF9B55?style=flat-square&labelColor=3B146B)
![Tests](https://img.shields.io/badge/Tests-500%2B%20Passing%20(31%2F31%20ISA)-FFB456?style=flat-square&labelColor=3B146B)
![License](https://img.shields.io/badge/License-GPL--3.0--or--later-7B208F?style=flat-square&labelColor=3B146B)

**Target Hardware:** Intel Core i7-2600 (Sandy Bridge 2011 · AVX1) · H61 PCIe 2.0 · AMD Radeon RX 580 2048SP 8 GB (Polaris Wave64) · 16 GB DDR3 · Mechanical HDD + SSD Cache

</div>

---

> [!IMPORTANT]
> **Read Before Downloading:** **Kapemero-Legacy** is an open-source **legacy hardware preservation, compatibility, and stability project (2011–2017 PCs)** built on the `VIctory` Rust + x86-64 Assembly ecosystem. It contains **NO game files, NO assets, NO saves, and NO proprietary binaries** — you must supply your own Xbox Series S build (`game_scarlett_master.exe`) and the Microsoft Direct3D 12 Agility SDK (`D3D12Core.dll`).

Maintained by **Kaper (`kaperm3ro`)**.

---

## Table of Contents
- [BIG UPDATE `v0.2.0` — Vice City Edition](#big-update-v020--vice-city-edition)
- [Measured FPS Averages, Frametime & Verified Gains](#measured-fps-averages-frametime--verified-gains)
- [Official Vice City Palette (Launcher UI)](#official-vice-city-palette-launcher-ui)
- [Reference Hardware](#reference-hardware)
- [Architecture Overview](#architecture-overview)
- [Locked Safety Invariants & Honest Limitations](#locked-safety-invariants--honest-limitations)
- [Quick Start (Launcher & CLI)](#quick-start-launcher--cli)
- [Building From Source](#building-from-source)
- [Documentation & Archive](#documentation--archive)
- [Credits & Legal Notice](#credits--legal-notice)

---

## BIG UPDATE `v0.2.0` — Vice City Edition

This major release brings the **new native Direct2D Vice City Bento Grid desktop launcher**, **Same-Card RX 580 Frame Generation**, **Mesh-as-Vertex-Shader**, and **5 new engineering pillars** specifically engineered for 4C/8T Sandy Bridge CPUs, Polaris Wave64 GPUs, 16 GB DDR3, and mechanical HDD streaming:

| Pillar | Technical Deliverables | Direct Impact on Legacy Hardware |
| :--- | :--- | :--- |
| **1 · Hardened Minimalist Launcher** | Standalone `KapemeroLauncher.exe` (native Direct2D/DirectWrite, **611 KB**, 0 external runtimes, clean restrained dark Vice City UI with docked sidebar and dedicated **Help (`Ajuda`)** tab) with off-UI-thread async probing (`probe_full`), streaming `BufReader` log summarization + capped preview (400 lines / 64 KiB), atomic `.tmp`→`rename` writes for `skip.txt`/`.cfg`, cached D2D/DWrite resources + balanced `ComGuard`, process-local DLL proxy isolation (`/DEPENDENTLOADFLAG:0x800` + `SetDefaultDllDirectories`), and full game-mode tray freeze (`IDLE` + `EmptyWorkingSet`). | **0.0% CPU when idle or in-game**, zero UI freezes on spun-down HDDs, live `@fg=1\|2\|3` / `@sharpen` / `@ambient` controls from the tray without restarting. |
| **2 · 4C/8T CPU & `mimalloc`** | **`mimalloc 0.1.52`** global allocator (MIT, compiled without AVX2 or C `malloc` override) in `victory.exe`, SipHash replaced with FxHash (`FastMap`/`FastSet`) + unwind-safe `thread_local` `ScratchWrites` reuse (`256 KiB` cap) in `shadow.rs`/`watch.rs`, flat zero-`Box` Root Signatures in `pipeline/host.rs`, and a 32-shard 4-way bounded `texture_layout` cache in `resource.rs`. | Lower multi-thread heap contention on 4C/8T i7-2600, reduced DDR3 fragmentation on 16 GB hosts, and steadier CPU frame prep (**0% shader cache impact**). |
| **3 · Polaris Wave64 Fast Paths** | **`VICTORY_MESH_VS=1`** (Mesh-as-Vertex-Shader with 4-thread `RwLock` pipeline library) + specialized **`[numthreads(1,1,1)]`** single-record indirect clamp shader (`VICTORY_INDIRECT_SINGLE_FAST=1`) in `indirect.rs` with zero `groupshared` arrays and zero `GroupMemoryBarrierWithGroupSync()` (verified bit-for-bit on D3D12 WARP). | Up to **+20% FPS** once Mesh-VS pipelines are warm + reduced Wave64 LDS/barrier stalls on RX 580 (**0% game shader cache invalidation**). |
| **4 · 8 GB VRAM & 16 GB DDR3 Governance** | 8 GB small-VRAM pressure relief (`1,536 MiB` render-target reserve) + tiered **WDDM Residency Priorities** (`SetResidencyPriority` auto-ON on `<= 8 GB`: `HIGH` targets, `NORMAL` VRAM texture heaps, `LOW` L0/upload/staging) + dynamic `send::SPARE` pressure trim (`32 MiB` cap under WDDM SHARED pressure) + opt-in `VICTORY_ADAPTIVE_MIPS=1`. | **`-1.06 GB` less slow DDR3 shared-RAM spill** (`5,208 → 4,144 MB`), fewer PCIe 2.0 paging stutters, and protection against `0x8007000E` OOM crashes. |
| **5 · DirectStorage LRU + Telemetry** | 16-shard bounded in-memory LRU cache (**`32 MiB`** default via `VICTORY_DSTORAGE_INFLATE_CACHE_MB=32`, max `128 MiB`) for repeated file-backed `zlib` requests operating **above** `kapemero-hdd` (preserving slab cache, C-LOOK elevator, and 23 GB SSD Stream Cache untouched) + optional 60 s memory/pagefile/disk-I/O telemetry (`VICTORY_MEM_IO_LOG=1`). | Sub-microsecond RAM hits avoiding redundant HDD seeks and `libdeflate` CPU spikes on 4C/8T without adding RAM pressure. |

---

## Measured FPS Averages, Frametime & Verified Gains

All measurements below were **captured live on the reference bench** (`Intel Core i7-2600` + `H61 PCIe 2.0` + `AMD RX 580 2048SP 8 GB` + `16 GB DDR3` + `mechanical HDD` + `23 GB SSD Stream Cache`, `1280×720`, `0.67` render scale, `--console series-s --preset kapemero-legacy`, with **ScreenProbes, global lighting, audio, and character faces 100% intact**):

### In-Game Frame Rates (Native vs. Same-Card RX 580 FrameGen)

| Scenario | Native FPS (Real) | FrameGen 2x (Displayed) | FrameGen 3x (Displayed) | Verified Notes |
| :--- | :---: | :---: | :---: | :--- |
| **On Foot — 3D Open World (Warm Cache)** | **3.8 – 5.0 FPS** *(median 4.00 · peak 5.50)* | **~7.6 – 10.0 FPS** | **~11.4 – 15.0 FPS** | `7,500–9,700 draws/frame` · `0` fatal errors / `0` TDR |
| **Driving / Heavy HDD Asset Streaming** | **2.0 – 3.0 FPS** | **~4.0 – 6.0 FPS** | **~6.0 – 9.0 FPS** | Continuous open-world HDD streaming via `kapemero-hdd` |
| **Menus / Loading Screens** | **30.0 FPS** (`33.3 ms`) | **~60.0 FPS** (`16.7 ms` pacing) | **~90.0 FPS** | `0.0%` pixel fallback · `0` repeated frames |
| **1st Cold Boot with `VICTORY_MESH_VS=1`** | *~1.4 – 1.6 FPS temporary* | *~2.8 – 3.2 FPS* | — | One-time compilation of **~1,211 `vs_mesh=true` pipelines** (cached to disk; returns to full steady-state + Mesh-VS boost once warm) |

### Verified CPU, GPU & Memory A/B Gains

| Metric | Baseline (`v0.1.0-alpha`) | Big Update (`v0.2.0`) | Verified Improvement |
| :--- | :---: | :---: | :--- |
| **Host CPU `preparing` Time** | `72.1 ms` (`copies 33.5 ms`) | **`39.1 ms`** (`copies 12.5 ms`) | **`-45.8%` CPU prep time** (`VICTORY_PRELUDE_BATCH=1`) |
| **WDDM Shared DDR3 Spill** | `5,208 MB` | **`4,144 MB`** | **`-1.06 GB` less DDR3 / PCIe 2.0 traffic** |
| **Same-Card RX 580 FrameGen Cost (3D)** | *Unavailable / hit WARP `0x1414`* | **`2.0 ms / interpolated frame`** | `flow 1.6 ms + interp 0.4 ms` · **`0.7%` fallback** |
| **D3D12 Root Signature Reuse** | Repeated creation | **`1,500 reuses` / `152–174` unique** | Eliminates redundant creation (`VICTORY_ROOT_SIGNATURE_CACHE=1`) |
| **Continuous Live Stability** | `546.9 s` (~9 min), `0` crashes | **`490.2 s` / `500.1 s` / `372.7 s`**, **`0` fatal** | **`0` OOM · `0` TDR (`0x887A`) · `0` illegal opcodes (`0xC000001D`)** |
| **Warm Shader Cache Preservation** | `~2.12 GB` (43 files) | **`~2.14 GB` intact (0% wipe)** | Safe drop-in upgrade without full cache rebuild |
| **Idle / Minimized Launcher CPU** | Continuous timer wakeups | **`0.0%` CPU** (timers paused + tray freeze) | Zero background load while playing |

---

## Official Vice City Palette (Launcher UI)

The standalone **`KapemeroLauncher.exe`** applies a strict dark Bento Grid color hierarchy for crisp readability and low GPU overhead on legacy hardware:

| Swatch | Hex | UI Role |
| :--- | :---: | :--- |
| ![#090512](https://img.shields.io/badge/%20-%23090512-090512?style=flat-square) **Dark Void** | `#090512` → `#11071F` | Base canvas with restrained radial ambient glow |
| ![#3B146B](https://img.shields.io/badge/%20-%233B146B-3B146B?style=flat-square) **Deep Violet** | `#3B146B` | Translucent glass card fill and nighttime depth |
| ![#7B208F](https://img.shields.io/badge/%20-%237B208F-7B208F?style=flat-square) **Purple** | `#7B208F` | Subtle container borders and inactive states |
| ![#C9349B](https://img.shields.io/badge/%20-%23C9349B-C9349B?style=flat-square) **Magenta** | `#C9349B` | Active tab indicator, illuminated hover rims, and focus states |
| ![#F36A78](https://img.shields.io/badge/%20-%23F36A78-F36A78?style=flat-square) **Coral Pink / Coral** | `#F36A78` · `#F87572` | Live control badges, sliders, and progress bars |
| ![#FFB456](https://img.shields.io/badge/%20-%23FFB456-FFB456?style=flat-square) **Orange / Warm Yellow** | `#FF9B55` · `#FFB456` | Primary **PLAY** CTA and warm sunset accents |

> **Built-in Launcher Presets:** **Intact Quality** (`base`), **Balanced RX 580** (`-2 ms GPU`), **Light Clouds/Shadows** (`-3 ms GPU`), and **Max FPS** (`-6 ms GPU / -300 MB VRAM`, `0.58` render scale, `2x` aniso, `DROP_MIPS=2`). All presets keep ScreenProbes and Clear passes active.

---

## Reference Hardware

| Component | Validated Bench Specification | Legacy Constraint Addressed |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011, 4C/8T) | AVX1/SSE4.2 only — no AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT |
| **Motherboard** | Biostar H61 (PCIe 2.0 x16) | Limited host-to-VRAM bandwidth (~6 GB/s practical) |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | Wave64 only — no hardware Mesh Shaders, no DXR / Ray Tracing |
| **Memory** | 16 GB DDR3 + 32 GB fixed SSD pagefile | Severe RAM/VRAM commit pressure under open-world streaming |
| **Storage** | Rotational mechanical HDD (game assets) + SSD (OS & cache) | High seek latency under parallel DirectStorage reads |
| **OS** | Windows 10 x64 | Native D3D12 via Microsoft Agility SDK (`D3D12Core.dll` 1.620.2+) |

---

## Architecture Overview

1. **Sandy Bridge ISA Compatibility ([`crates/kapemero-isa`](crates/kapemero-isa)):** Rewrites and lowers ~329k unsupported console x86-64 instruction sites (AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT) via static in-place patches, `±2 GiB` W^X code caves, and a lock-free XSTATE VEH fallback. Host crates compile strictly with `-C target-cpu=sandybridge` (`31/31` silicon tests passing, Wave 7).
2. **Legacy HDD & 16 GB RAM Streaming ([`crates/kapemero-hdd`](crates/kapemero-hdd), [`victory-hle`](crates/victory-hle)):** Auto-detects rotational HDDs to enable serialized platter reads, 512 KiB singleflight slabs, a C-LOOK elevator scheduler, and persistent SSD stream caching — paired with the new **16-shard 32 MiB DirectStorage `zlib` LRU cache** (`dstorage_cache.rs`), `libdeflate 1.26.1` (runtime SSE4.2/AVX1 dispatch), `mimalloc 0.1.52`, all 4 console DirectStorage priority classes (including realtime), write-watched large allocations (`VICTORY_ALLOC_WATCHED_KB`), allocator capping (`VICTORY_LISTS_PER_ALLOCATOR=16`), and shared GPU aperture back-off (`VICTORY_SEGMENT_TIGHT=85`).
3. **Polaris / RX 580 D3D12 Translation ([`victory-gpu`](crates/victory-gpu), [`victory-shader`](crates/victory-shader)):** Mesh-as-Vertex-Shader (`VICTORY_MESH_VS`), specialized `[numthreads(1,1,1)]` single-record indirect clamp (`VICTORY_INDIRECT_SINGLE_FAST=1`), GPU-written mip protection (`VICTORY_KEEP_GPU_WRITTEN=1`) and GPU-to-GPU placed copies (`VICTORY_PLACED_COPIED=1`) to eliminate black faces, WDDM residency priorities on targets/heaps/staging (`VICTORY_RESIDENCY_PRIORITY=1`), CPU recording/shadow fast paths (`OPT_VIEW_MIRROR`, `OPT_LIST_REUSE`, `OPT_RELEASE_HELD`, `PRELUDE_BATCH`, non-SipHash `shadow.rs` + `ScratchWrites`, flat Root Signatures, sharded `texture_layout` cache), and **Same-Card Optical Flow Frame Generation** (`VICTORY_IGPU_FG=2|3`).
4. **Native Direct2D Desktop Launcher ([`apps/kapemero-launcher`](apps/kapemero-launcher)):** Zero-runtime Rust/Win32/Direct2D GUI (~611 KB) with 5 focused tabs (Play, Graphics, System, Logs, and a built-in Help / How-to-Use guide), restrained atmospheric Vice City dusk cover (optional local `banner.png|jpg` in `%LOCALAPPDATA%\victory-rx580\`), built-in benchmark reporting, proxy DLL isolation, and `0.0%` CPU idle & game-mode tray freeze.
5. **Audio Subsystem ([`victory-hle`](crates/victory-hle)):** Windows MMCSS audio thread scheduling (`VICTORY_AUDIO_MMCSS=1`), async Opus/DSP worker threads, and full `XApuState` phone audio conversion.

---

## Locked Safety Invariants & Honest Limitations

Both `KapemeroLauncher.exe` and the official presets **immutably enforce** safety locks against known regressions on RX 580 / 16 GB DDR3 / Sandy Bridge:
- `VICTORY_THIN=0` (`THIN=1` causes severe lock contention and VRAM/heap pressure on 4C/8T Sandy Bridge).
- `VICTORY_MESH_PACKED=0` (`MESH_PACKED=1` causes polygon explosions and deadlocks on RX 580 2048SP).
- `VICTORY_SKIP_CLEAR=0` and **ScreenProbes always active** (skipping them causes sky corruption and pitch-black interiors).
- `VICTORY_KEEP_GPU_WRITTEN=1` and `VICTORY_PLACED_COPIED=1` (prevent black character faces on placed/GPU-written textures).

### Honest Limitations
- **2011 Hardware Ceiling:** Translating ~329k console instruction sites and preparing `7,500–9,700 draws/frame` on a 2011 i7-2600 + RX 580 + HDD places the realistic, visually intact native ceiling at **3.8–5.5 FPS** (**~8–15 FPS displayed** with 2x/3x Same-Card FrameGen at `2.0 ms` GPU cost).
- **Single-Bench Validation:** Numbers reflect controlled benchmarks on the reference machine above; other legacy CPU/GPU/driver combinations may need minor `render_scale` or `drop_mips` adjustments inside the launcher.
- **PGO Ready for Capture:** Sandy Bridge PGO tooling (`cargo xtask pgo`) and orderly `.profraw` flush hooks (`VICTORY_PGO_FLUSH=1` with 5s watchdog) are built in and ready for profile-guided release builds.

---

## Quick Start (Launcher & CLI)

### Using `KapemeroLauncher.exe` (Recommended)
1. Place Microsoft Direct3D 12 Agility SDK (`D3D12Core.dll` 1.620.2+) at `.\D3D12\D3D12Core.dll` next to `victory.exe`.
2. Run **`KapemeroLauncher.exe`** in a **NORMAL (non-Administrator) Windows session** *(running as Administrator isolates the AMD driver DxCache)*.
3. Open the **Hardware** tab to verify or browse to `game_scarlett_master.exe` and `victory.exe`.
4. Open **Play**, pick a quick profile (e.g., Balanced RX 580 or Max FPS), set **FrameGen (2x/3x)** as desired, and click **▶ PLAY** (or **Benchmark** to capture a report in the **Logs** tab).

### Using PowerShell CLI (Non-Administrator)
```powershell
Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force
.\play-kapemero-legacy.ps1 -GameDir "E:\Path\To\Game"
```
*(Pass `-DryRun` to verify paths and environment variables without launching the game.)*

---

## Building From Source

### Prerequisites
- Rust 1.88+ (MSVC `x86_64`) + Visual Studio 2022 Build Tools (C++ / Windows SDK; `.cargo/config.toml` sets `-C target-cpu=sandybridge` and MSVC C11 atomics for `libdeflate-sys`).
- DirectX 12 Agility SDK (`D3D12Core.dll`) in `target\release\D3D12\`.
- Recommended on Polaris GPUs: `TdrDelay=10` and `TdrDdiDelay=10` in the Windows Registry.

### Build & Test
```powershell
cargo test -p kapemero-launcher
cargo test -p kapemero-isa -p kapemero-hdd
cargo test -p victory-hle --lib dstorage
cargo build --release -p victory -p kapemero-launcher
```

---

## Documentation & Archive
- **[Full Changelog (v0.2.0 Big Update)](CHANGELOG.md)**
- **[Contributing](CONTRIBUTING.md)** | **[Security](SECURITY.md)** | **[Code of Conduct](CODE_OF_CONDUCT.md)**
- **Historical Pre-Alpha Engineering Records (Boots #1–#20):** [System Architecture](docs/ARCHITECTURE.md), [Benchmark Results](docs/benchmarks/BENCHMARKS.md), [Benchmark Methodology](docs/benchmarks/METHODOLOGY.md), [Raw CSV Data](docs/benchmarks/raw-data/benchmarks.csv), [Engineering Log](docs/ENGINEERING_LOG.md), [Troubleshooting](docs/guides/TROUBLESHOOTING.md), and [Roadmap](docs/ROADMAP.md).

---

## Credits & Legal Notice

- **License:** GNU General Public License v3.0 or later (`GPL-3.0-or-later`) — see [LICENSE](LICENSE).
- **Upstream & Open-Source Credits:** Built upon the **VIctory / larp** ecosystem and early research by **OldWolf**, with GPL-3.0-or-later / MIT adaptations credited to **bymsec/victory-rx580**, **kalinizer/victory-polaris**, **ReTerryDavis/ReVIctory**, **lobomfz/VIctory-xmem**, **bgrenat/larp-gta**, **caiocpl/victory-low-end**, **DanShag/deVIant**, **larpcity/larp**, **skuza-oss/vodka**, **SpaYco/OceanDrive**, **Microsoft mimalloc** (MIT), and **libdeflate** (MIT).
- **Legal Notice:** This repository and its releases contain **NO game files, NO game assets, NO saves, NO shader caches, and NO proprietary Microsoft binaries**. Users must supply their own Xbox Series title copy and the Microsoft Direct3D 12 Agility SDK.
