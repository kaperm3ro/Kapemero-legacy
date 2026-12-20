# Changelog

All notable changes to **Kapemero-Legacy** are documented here.

## [Unreleased] — Post-v0.2.0 Log-Driven Fixes (A0–A3 Telemetry Audit)
- **Enabled `VICTORY_RESIDENCY=1` by default (`apps/victory/src/main.rs`, `apps/kapemero-launcher/src/env.rs`, `play-kapemero-legacy.ps1`, `scripts/run_ab_matrix.ps1`):** A0–A3 `RAM/VRAM census` logs proved `residency::on()` was inactive, leaving `send::SPARE` at `512–621 MB` and `VICTORY_STAGING_LIMITS=1` dormant (`stage_lim_trim=0MB`) even when free physical RAM fell below `1 GB`. Enabling `VICTORY_RESIDENCY=1` activates the `<= 32 GB` caps (`send::kept = 128 MiB`, spare chunks `16`, prefetch `128 MiB`, fill-ahead `32 MiB`), `VICTORY_STAGING_LIMITS`, and dynamic WDDM SHARED pressure trims.
- **Eliminated ~5,500/run hot-path `WARN` spam & `String` allocations (`crates/victory-gpu/src/port_descriptors.rs`):** Fixed fallback miss warning rate-limiting to check cumulative `MISSED_ALL` instead of the per-second reset counter `CHECKED[1]` (which generated `4,361–5,489` synchronous stderr flushes per 7-minute run, ~16% of log volume) and keyed `WRITERS` by raw `u64` RIP instead of allocating `String` per miss.
- **Scan-resistant DirectStorage `zlib` LRU cache (`crates/victory-hle/src/modules/dstorage_cache.rs`):** A1/A3 logs showed `122,984` misses / `121,793` evictions (`7.7%` hit rate) due to large one-shot streaming chunks (already served at `99.8%` hit rate by `kapemero-hdd`'s SSD Stream Cache). Added a `128 KiB` max-entry cap plus a 256-slot per-shard 2-hit ghost filter so one-shot scans never allocate `Arc<[u8]>` or evict repeated chunks.
- **Hardened opt-in `VICTORY_ADAPTIVE_MIPS` (`crates/victory-gpu/src/resource.rs`):** Separated pure `drop_levels()` from creation-time `creation_drop_levels()` latched once into `HostTexture::base` to eliminate any mid-lifecycle mismatch window, keeping `VICTORY_ADAPTIVE_MIPS=0` default OFF after `A2` crashed (`0xC0000005` under `avail_phys=974 MB` / `shared=6,805 MB`).
- **Fixed A/B harness reporting (`scripts/run_ab_matrix.ps1`):** Forced `InvariantCulture` decimal formatting for CSV export, added `cold_only` reporting fallback, and measured `mem_slope_mb_min` strictly after 3D entry.

## [v0.2.0] - 2026-12-20 — Vice City Big Update

Major stability, performance, and UX milestone bringing the native Vice City Direct2D Bento Grid launcher, RX 580 Same-Card Frame Generation, Mesh-as-Vertex-Shader, `mimalloc`, Polaris Wave64 indirect clamp specialization, WDDM residency governance, and sharded DirectStorage `zlib` LRU caching.

### Added & Optimized (5-Pillar Architecture + Vice City Launcher)
- **Pillar 1 — Hardened Minimalist Direct2D Launcher (`apps/kapemero-launcher/`):**
  - Clean, restrained native Direct2D desktop UI (`KapemeroLauncher.exe`, ~611 KB, 0 external runtimes) with docked sidebar (**Jogar, Gráficos, Sistema, Logs, Ajuda**), dedicated step-by-step Help tab, atmospheric dark Vice City dusk cover (optional local `banner.png|jpg`), 4 quick profiles (Intact Quality, Balanced RX 580, Light Clouds/Shadows, Max FPS), live `@fg=1|2|3` / `@sharpen` / `@ambient` controls, immutable RX 580/Sandy Bridge safety locks, and built-in benchmark KPI viewer.
  - Stability & zero-freeze hardening: moved `probe_full` (DXGI + HDD existence checks + cache walks) and report loading off the UI thread (`probe_instant` < 0.2 ms boot); streaming `BufReader` log summarization (`summarize_file`) + capped 400-line / 64 KiB UI preview (`read_preview_capped`); atomic `.tmp`→`rename` writes for `kapemero_launcher.cfg` and `kapemero_live_skip.txt`; cached `ID2D1BitmapBrush`, `IDWriteTextFormat` (incl. `Consolas`), and `IDWriteInlineObject` ellipsis trimming signs + balanced RAII `ComGuard`; timer paused when minimized/unfocused/hidden (`0%` CPU idle); fixed tray reopen while `game_running` (no blank screen); explicit `WM_CLOSE` confirmation when game is running (no accidental orphans); `SetCapture`/`WM_CAPTURECHANGED` slider tracking; quote-sanitized path handling; and process-local DLL proxy isolation (`/DEPENDENTLOADFLAG:0x800` + `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`, adapted from `skuza-oss/vodka@1b586687`/`b6eba2c4`).
- **Pillar 2 — `mimalloc` Global Allocator & 4C/8T CPU Overhead Reduction:**
  - Enabled **`mimalloc 0.1.52`** (MIT, no AVX2 requirement, no C `malloc` override) as `#[global_allocator]` in `apps/victory/src/main.rs`, cutting multi-thread heap contention on 4C/8T Sandy Bridge and DDR3 fragmentation.
  - Replaced SipHash with non-cryptographic FxHash (`FastMap`/`FastSet`) in `shadow.rs` (`Flights` and hot scans) + panic/re-entrancy-safe `thread_local` `ScratchWrites` reuse (`KEEP_BYTES = 256 KiB`) via `watch::writes_into` (adapted from `skuza-oss/vodka@b8671759` `#4270`).
  - Eliminated per-range `Box<D3D12_DESCRIPTOR_RANGE1>` heap allocations during root signature construction in `pipeline/host.rs` (`bind_root_ranges` over a flat `Vec`; adapted from `larpcity/larp@83dfbbdb` `#483`).
  - Added a 32-shard, 4-way bounded `texture_layout` cache in `resource.rs` with lock-free layout construction (adapted from `skuza-oss/vodka@a389ba2b` / `PengVIn`).
- **Pillar 3 — Polaris Wave64 Indirect Clamp Fast Path (`indirect.rs`):**
  - Added specialized `[numthreads(1, 1, 1)]` single-record clamp shader (`SOURCE_SINGLE`, `VICTORY_INDIRECT_SINGLE_FAST=1` default ON; adapted from `larpcity/larp@65640501` `#514`), eliminating `groupshared costs[64]/fits[64]`, `GroupMemoryBarrierWithGroupSync()`, and group LDS atomics on single-record indirect draws/dispatches/emulated-mesh clamps with 0% game shader cache impact. Verified bit-for-bit against the 64-lane clamp on D3D12 WARP.
- **Pillar 4 — 8 GB VRAM WDDM Residency Governance & 16 GB DDR3 Protection:**
  - Extended `SetResidencyPriority` to D3D12 heaps (`ID3D12Heap` VRAM texture pool = `NORMAL`, L0 exact-view pool = `LOW`, Render Targets = `HIGH`) and auto-enabled it on `<= 8 GiB` VRAM GPUs (`VICTORY_RESIDENCY_PRIORITY=1`; adapted from `SpaYco/OceanDrive@dd074dcf`).
  - Added dynamic `send::trim_spare_under_pressure` (`host/send.rs`, `host.rs`) capping `SPARE` upload arenas to `32 MiB` under WDDM SHARED pressure (`0` under critical pressure).
  - Added opt-in `VICTORY_ADAPTIVE_MIPS=1` (default OFF; adapted from `skuza-oss/vodka@cac12de8` `#1296`) to bump `drop_levels` by `+1` (max `2`) only on large `>= 512 px` world textures under critical VRAM pressure.
- **Pillar 5 — Sharded DirectStorage `zlib` LRU Cache & 60 s Memory/I/O Telemetry:**
  - Added a 16-shard bounded in-memory LRU cache (`crates/victory-hle/src/modules/dstorage_cache.rs`, `VICTORY_DSTORAGE_INFLATE_CACHE_MB=32` default, capped at `128 MiB`, `0` disables; adapted from `SpaYco/OceanDrive@e97430d1`) operating above `kapemero-hdd` and `SsdStreamCache` without modifying either.
  - Added optional 60-second memory/pagefile/disk-I/O delta telemetry (`VICTORY_MEM_IO_LOG=1` in `ram_census.rs`, adapted from `larpcity/larp@281b0733` `#409`) plus `io_r`/`io_w`/`pf` counters in `VICTORY_RAM_CENSUS=1`.
- **Previously Landed in This Cycle (Post-v0.1.0 Fast Paths, Mesh-VS, 8 GB Relief & Same-Card FG):**
  - `VICTORY_OPT_VIEW_MIRROR`, `VICTORY_OPT_LIST_REUSE`, `VICTORY_OPT_RELEASE_HELD`, `VICTORY_ROOT_SIGNATURE_CACHE` (`1,500` reuses from `152–174` unique blobs), `VICTORY_PGO_FLUSH`, `VICTORY_MESH_VS` + 4-thread `RwLock` pipeline library, 8 GB VRAM relief (`-1.06 GB` DDR3 shared spill, `-45.8%` host `preparing` time with `VICTORY_PRELUDE_BATCH=1`), and Same-Card RX 580 Optical Flow FrameGen (`2.0 ms` GPU per interpolated frame in 3D, `0.7%` fallback, `0` repeated frames).

### Measured FPS & Validation Summary (`v0.2.0`)
- **3D Open World (On Foot, Warm Cache, 720p / 0.67):** **3.8–5.0 FPS native** (median `4.00 FPS`, max `5.50 FPS`) · **~8–10 FPS displayed at FrameGen 2x** / **~12–15 FPS displayed at FrameGen 3x**.
- **Driving / Heavy HDD Streaming:** **2.0–3.0 FPS native** · **Menus/Loading:** **30.0 FPS native** (`~60 FPS` at FG 2x, `16.7 ms` pacing).
- **Offline & WARP Verification:** `kapemero-launcher` (16/16), `victory-gpu` (`shadow` 43/43, `residency` 5/5, `ram_census` 1/1, D3D12 WARP `warp_single_record_clamp` 1/1), `victory-hle` (`dstorage` + `dstorage_cache` 23/23), `kapemero-hdd` (6/6), `kapemero-isa` (31/31), plus `--self-test`, `--snapshot`, and proxy DLL isolation regression tests passing (`exit 0`).

### Planned
- Capture and ship a Sandy Bridge PGO-optimized release build (`cargo xtask pgo`) and run live A/B validation of `v0.2.0` (`mimalloc` + `INDIRECT_SINGLE_FAST` + `RESIDENCY_PRIORITY` + `DSTORAGE_INFLATE_CACHE_MB=32`).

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
