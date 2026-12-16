# Changelog

All notable changes to **Kapemero-Legacy** are documented here.

## [Unreleased]
- Orderly shutdown hooks (Ctrl+C / WM_CLOSE) to flush logs cleanly and unlock Sandy Bridge PGO profile capture.
- Consolidate all Stage 03-09 release defaults directly into `--preset kapemero-legacy` and retire legacy `rx580/run_rx580.ps1`.
- Fence-tracked upload arena reuse and bounded warm block pooling to smooth driving dips on 16 GB DDR3 + HDD.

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
