# Changelog

All notable changes to **Kapemero-legacy** are documented here. This project is **experimental (pre-1.0)**.

## [Unreleased]
- Patch v12 investigation: DirectStorage `VICTORY_PAGE_WRITES` sync for face/skin bakes, `ambient.rs` Air pass NaN scrub, and Polaris Mesh-as-Vertex-Shader evaluation.
- Queued `kapemero-isa` Wave 7 for 4 open-world/combat VEH hotspots discovered in Boot #20.

## [v0.4.7-pilar4-boot24-v11] - 2026-12-10
### Added
- `crates/victory-loader/src/stream_budget.rs`: byte-checked 49-byte load-time patch at `RVA 0x24796BC` reducing the Series S physical streaming pool from 3,977 MiB to `3,072 MiB` (`VICTORY_STREAM_BUDGET_MB`), with 3 unit tests.
- `Pending::is_critical_bake()` and `VICTORY_LASTING_COMPUTE_WAIT_MS=50` in `crates/victory-gpu/src/pipeline/make.rs`, eliminating 10 s gameplay freezes on new compute pipelines while keeping 10 s protection for one-time skin/LUT bakes.
- Added `PS_DecorationBlend_*` (`fcee612943c008e0`, `d126bcae5d5d8d26`) to `BAKE_PIXEL_SHADERS` in `crates/victory-gpu/src/draw.rs`.
### Changed
- `crates/victory-shader/src/emit/lower.rs`: `clamp_hdr()` now maps `NaN` to `0.0` instead of `+65024.0`.
- `apps/victory/src/main.rs` (`--preset kapemero-legacy` v11): enabled `VICTORY_HDR_CLAMP=1`, `VICTORY_TABLE_SLOT_WORDS=1`, `VICTORY_JOIN_COPIES=1`, `VICTORY_CARD_ROOM_FOR_TARGETS_MB=1536`, `VICTORY_POOL_BLOCK_MB=16`, unified `C:\GTA6_SSD_Cache\stream_cache`, and tightened card buffers/windows.
### Verified (Boot #24)
- Max frame spike cut from **10,182.7 ms -> 330.9 ms** (`dropped 0`), 0 crashes, 0 TDRs.
- SSD stream cache hit rate reached **98.0%-98.2%** (17.97 GB saved from HDD).
- Texture mean latency dropped to **447 ms** (median `<100 ms`), FreeRAM improved to **1.61-2.83 GB**.

## [v0.4.6-pilar4-boot20-audit] - 2026-12-09
### Added
- Boot #20 open-world transition autopsy, raw CSV entries (`docs/benchmarks/raw-data/benchmarks.csv`), `docs/guides/TROUBLESHOOTING.md`, CI workflow, and governance docs.

## [v0.4.5-pilar4-7fps-milestone] - 2026-12-09
### Added
- `kapemero-isa` v5-v6 (30/30 silicon tests, 98.15% native coverage, 0 ns in-place `vpmaskmovd/q`).
- Async GPU readback queue (`VICTORY_RELAY_COPY`) and `VICTORY_CARD_BUFFERS_MIN_KB=64` (5.6-7.0 FPS dense interiors).