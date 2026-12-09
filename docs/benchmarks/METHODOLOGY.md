# Benchmark Methodology

## Goals
Ensure every reported optimization in **Kapemero-legacy** is backed by comparable before/after measurements, explicit configurations, and auditable raw data.

## Controlled Variables
- **Hardware:** Intel Core i7-2600 (stock clocks), AMD Radeon RX 580 2048SP 8 GB (stock clocks, Adrenalin 23.3.1, PCIe 2.0 x16), 16 GB DDR3, mechanical HDD + SSD cache.
- **Display & Pipeline:** `1280x720` window, `VICTORY_UPSCALER=6`, `VICTORY_TEXTURE_DROP_MIPS=1`, pre-warmed DxcCache.
- **No Overclocking:** All baseline runs use stock CPU/GPU frequencies to isolate software changes.

## Measurement Procedure
1. Clear inherited `VICTORY_*` environment variables before launch.
2. Run the target build (`diag` or `release` ThinLTO) with `VICTORY_LOG=info`, `VICTORY_RAM_CENSUS=1`, and `VICTORY_ISA_PROFILE=1`.
3. Allow initial shader loading to settle (`dropped 0 without a host pipeline`) before recording steady-state 3D metrics.
4. Extract frame breakdown (`fps`, `ms/frame`, `preparing`, `on the GPU`, `copying back`, `draws/frame`), `RAM/VRAM census`, and `kapemero-isa` telemetry.
5. Store structured records in [raw-data/boot13_to_boot19.csv](raw-data/boot13_to_boot19.csv).

## Current Statistical Limitations
- Metrics from Boots #13-#19 represent single-session steady-state samples rather than multi-run averages with standard deviation.
- Scene draw counts vary dynamically as the camera moves inside the prison prologue (2,710 to 8,493 draws/frame), so comparisons must always be read alongside `draws/frame`.
- Starting in Pillar 4 finale (Boot #20+), deterministic single-frame GPU replay (`victory replay --loops 5 --timing detailed`) will be used to eliminate camera variance.
