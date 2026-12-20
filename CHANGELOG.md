# Changelog

All notable changes to **Kapemero-Legacy** are documented here.

## [Unreleased]
### Added & Optimized (Post-v0.1.0 CPU Fast Paths & PGO Readiness)
- **Write-Combined Stride Mirror (`VICTORY_OPT_VIEW_MIRROR`):** Elides redundant dynamic-slot `SLOT_STRIDES` writes in `victory-gpu/src/descriptor/host.rs` using relaxed non-RMW loads/stores (avoiding `LOCK XCHG` overhead on Sandy Bridge; adapted from `DanShag/deVIant@45b3d55` / CNF Larp).
- **Command-List State Pooling (`VICTORY_OPT_LIST_REUSE`):** Adds `State::recycle_clear` (`draw.rs`) and `SPARE_STATES` pooling + batched `IDLE` locking inside `list::recycle()` (`list.rs`), retaining `Vec`/`HashMap`/arena capacities across command-list submissions.
- **Non-Blocking Speculative Queue Release (`VICTORY_OPT_RELEASE_HELD`):** Ports `Releaser`-aware contention back-off with `RECHECK` loop (`queue.rs`, `fence.rs`, `host.rs`), keeping `Fence` and `Present` synchronous while avoiding lock stalls on speculative `Queue`/`Helper` calls (adapted from `DanShag/deVIant@43b7e9c` / CNF Larp).
- **Per-Device Root Signature Cache (`VICTORY_ROOT_SIGNATURE_CACHE`):** Deduplicates identical serialized D3D12 root signatures (`pipeline/host.rs`, `pipeline/library.rs`, adapted from `DanShag/deVIant@ee980e4`); verified 1,500 reuses from 166 unique blobs in live gameplay.
- **Clean PGO Profile Flush Hook (`VICTORY_PGO_FLUSH`):** Adds orderly `std::process::exit(0)` shutdown (with a 5s `TerminateProcess` failsafe watchdog) in `victory-hle/src/modules/lifecycle.rs` when `LLVM_PROFILE_FILE` or `VICTORY_PGO_FLUSH=1` is set, unlocking clean `.profraw` capture for Sandy Bridge PGO.
- **Mesh-as-Vertex-Shader (`VICTORY_MESH_VS`) + Pipeline Library `RwLock`:** Ports `bymsec/victory-rx580@84b3f22` mesh-as-VS lowering (`victory-shader`, `shader_cache.rs`, `pipeline/host.rs`, `translate.rs`), upgrades `pipeline/library.rs` to hold a shared read lock on `LoadPipeline` (4-thread parallel loads) and an exclusive write lock on `StorePipeline`/`Serialize` (eliminating AMD Polaris `0x887A0020` driver internal errors under cold mesh-VS PSO bursts), and scopes `dedup_static_sampler_max_lod` (`DanShag/deVIant@ee980e4`) to NVIDIA adapters to preserve 100% of existing AMD pipeline caches.
- **8 GB Small-VRAM Pressure Relief (`residency.rs`, `pool.rs`, `resource.rs`, `host.rs`, `draw.rs`):** Adapts `DanShag/deVIant@ee980e4` small-VRAM thresholds (`1,536 MiB` render-target reserve on `<= 8 GiB` GPUs instead of `3,072 MiB`, `85%` room cap, 500 ms critical sweep cadence, `vram_pressured()` prefetch gating, tighter spare/ripe caps). Live 3D open-world benchmark confirmed **`-1.06 GB` less slow DDR3 shared-RAM spill** (`5,208 MB -> 4,144 MB`) and **`-45.8%` host `preparing` time** (`72.1 ms -> 39.1 ms`, `copies 33.5 ms -> 12.5 ms`) with `VICTORY_PRELUDE_BATCH=1`.
- **Same-Card RX 580 Frame Generation Hardening (`igpu_fg.rs`):** Rejects Microsoft Basic Render Driver / WARP (`VendorId == 0x1414`) during secondary adapter enumeration and automatically falls back to Same-Card Optical Flow on the primary GPU (`bymsec/victory-rx580@84b3f22`). Verified live on RX 580 2048SP at **`2.0 ms` GPU cost per interpolated frame** in 3D open world (`0.7%` fallback, `0` repeated frames).
- **Native Direct2D Bento Grid Launcher (`apps/kapemero-launcher/`):** Replaces the initial Win32-control launcher with a Vice City-themed Direct2D/DirectWrite GUI (`kapemero-launcher.exe`, ~640 KB, 0 external runtimes): floating pill sidebar, procedural sunset banner (optional local runtime `banner.png|jpg`), live search + quick/advanced filters, sliders for `VICTORY_RENDER_SCALE`, `VICTORY_SHARPEN` (`@sharpen`), `VICTORY_AMBIENT` (`@ambient`), `VICTORY_AMBIENT_FLOOR`, `VICTORY_ANISO`, `VICTORY_TEXTURE_DROP_MIPS` (UI-capped 0–2), `VICTORY_HALF_SHADOW`, `VICTORY_FLOOR_GLOSS_FIX`, `VICTORY_MESH_VS`, `VICTORY_PRELUDE_BATCH`, live `@fg=1|2|3` FrameGen, immutable safety locks (`THIN=0`, `MESH_PACKED=0`, `SKIP_CLEAR=0`, `KEEP_GPU_WRITTEN=1`, `PLACED_COPIED=1`), risk/cache-invalidation warnings, benchmark KPI viewer, and full game-mode freeze (releases D2D/DWrite, kills timers, `IDLE_PRIORITY_CLASS`, `EmptyWorkingSet`, hides to system tray with live controls, blocks on `WaitForSingleObject`).
- **Live Validation:** 490.2s (~8m17s) continuous open-world run (`CpuOnly`, `n=46` steady 3D windows: 4.00 FPS mean/median, `Exit Code: 0`, 0 fatal errors) plus 372.7s live 3D open-world run (`FullPrelude + VICTORY_MESH_VS=1 + VRAM 8GB + FrameGen 2x`, `1,211` `vs_mesh=true` pipelines, 0 fatal errors / 0 TDRs).

### Planned
- Capture and ship a Sandy Bridge PGO-optimized release build (`cargo xtask pgo`) and consolidate Stage 03-09 defaults into `--preset kapemero-legacy`.

## [v0.1.0-alpha] - 2026-12-16
First public preservation and legacy-hardware stability release (11 validated commits `e960bd1..28e8cf8`, 430 offline tests passing, 0% shader cache invalidation).

### Added & Fixed
- **Audio (Stage 03):** Ported `VICTORY_AUDIO_MMCSS=1`, async Opus/DSP worker threads, and full `XApuState` phone audio converter.
- **Texture & Face Integrity (Stage 04):** Ported `VICTORY_KEEP_GPU_WRITTEN=1` per-subresource GPU-written mip guard and `VICTORY_PLACED_COPIED=1` GPU-to-GPU placed copies, resolving black character faces.
- **16 GB RAM & HDD Resilience (Stage 07):** Ported `VICTORY_ALLOC_WATCHED_KB`, integrated `libdeflate 1.26.1` (MSVC C11 atomics, Sandy Bridge runtime dispatch), preserved all 4 console DirectStorage priority classes (including realtime), and added `VICTORY_LISTS_PER_ALLOCATOR=16`, `VICTORY_SEGMENT_TIGHT=85`, and idle command-list trimming.
- **Sandy Bridge CPU (Stage 08):** Ported `VICTORY_CARD_COMPARE_EVERY=30` lean range comparison with `VICTORY_CARD_COMPARE_EVERY_AHEAD=1` and added `cargo xtask pgo` scaffolding.
- **Polaris / RX 580 Visuals (Stage 09):** Filled `UNKNOWN` RTV/DSV formats from the title format on typeless host copies (#3436) and validated typed buffer SRV/UAV formats against host D3D12 `CheckFeatureSupport` (#4179).
- **Release Packaging:** Added clean non-Admin launcher `play-kapemero-legacy.ps1` locking `VICTORY_THIN=0`, `VICTORY_MESH_PACKED=0`, `VICTORY_SKIP_CLEAR=0`, and active ScreenProbes.

### Hardware Validation (Stage 11)
- ~9-minute continuous live run (`546.9s`) on Intel Core i7-2600 + AMD RX 580 2048SP 8 GB + 16 GB DDR3 + HDD: `Exit Code: 0`, 0 fatal errors, 0 OOM, 0 TDR, 0 illegal instructions.
- Stable 3-5 FPS on foot and 2-3 FPS driving under heavy HDD streaming with intact faces, textures, and audio.

### Permanently Rejected Regressions
- Locked `VICTORY_MESH_PACKED=0` (Boot #21 polygon explosion & deadlock on RX 580).
- Locked `VICTORY_THIN=0` (Boot #28 lock contention & heap/VRAM regression on 4C/8T Sandy Bridge).
- Locked `VICTORY_SKIP_CLEAR=0` and kept ScreenProbes active (Boot #26 sky/interior corruption).

## [v0.4.6-pilar4-boot20-audit] - 2026-12-09 (Pre-Alpha Historical Milestone)
- Boot #20 open-world transition autopsy, raw CSV benchmarks, troubleshooting guide, CI workflow, and governance docs.

## [v0.4.5-pilar4-7fps-milestone] - 2026-12-09 (Pre-Alpha Historical Milestone)
- `kapemero-isa` v5-v6 (98.15% native coverage), async GPU readback (`VICTORY_RELAY_COPY`), and `VICTORY_CARD_BUFFERS_MIN_KB=64`.
