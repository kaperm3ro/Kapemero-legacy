# Benchmark Methodology

## Goals
Ensure every reported optimization and regression in **Kapemero-legacy** is backed by comparable before/after measurements, explicit configurations, and auditable raw CSV records.

## Controlled Variables
- **Hardware:** Intel Core i7-2600 (stock clocks), AMD Radeon RX 580 2048SP 8 GB (stock clocks, Adrenalin 23.3.1, PCIe 2.0 x16), 16 GB DDR3, mechanical HDD + SSD cache.
- **Display & Pipeline:** `1280x720` window, `VICTORY_UPSCALER=6`, `VICTORY_TEXTURE_DROP_MIPS=1`.
- **No Overclocking:** All baseline runs use stock CPU/GPU frequencies to isolate software changes.

## Measurement Procedure
1. Clear inherited `VICTORY_*` environment variables before launch.
2. Run the target build (`diag` or `release` ThinLTO) with `VICTORY_LOG=info`, `VICTORY_RAM_CENSUS=1`, and `VICTORY_ISA_PROFILE=1`.
3. Separate steady-state cached-shader frames from cold-shader streaming events (`being made > 0`).
4. Record frame breakdown (`fps`, `ms/frame`, `preparing`, `on the GPU`, `copying back`, `draws/frame`), `RAM/VRAM census`, HDD I/O stats, and `kapemero-isa` telemetry.
5. Append structured entries to [raw-data/benchmarks.csv](raw-data/benchmarks.csv).

## Current Statistical Limitations
- Metrics from Boots #13-#20 represent single-session samples (`runs=1`) rather than multi-run averages with standard deviation.
- Draw call counts vary widely by scene (641 to 8,493 draws/frame), so FPS comparisons must always be read alongside `draws_per_frame` and shader cache state.
