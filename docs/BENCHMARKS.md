# Reproducible Benchmarks - Kapemero-legacy

Structured performance telemetry following reproducible PC hardware benchmarking standards (inspired by **Possos Benchmarks**, **CapFrameX / PresentMon** frametime analysis, and **Digital Foundry** CPU-vs-GPU bottleneck isolation).

## Methodology & Controls
- **Hardware Lock:** Intel Core i7-2600 (stock), AMD Radeon RX 580 2048SP 8 GB (stock clocks, Adrenalin 23.3.1, PCIe 2.0 x16), 16 GB DDR3, mechanical HDD + SSD cache.
- **Output Target:** `1280x720` window, `VICTORY_UPSCALER=6`, `VICTORY_TEXTURE_DROP_MIPS=1`.
- **Isolation Rules:** Every run logs frametime (`ms/frame`), CPU `preparing`, GPU `on the GPU`, `copying back`, draw call count, committed RAM, VRAM usage, and VEH exception rate. No overclocking during baseline runs.

## Performance Progression (Boot #13 to Boot #19)

| Boot / Build | Scene & Draws | Scale | Avg FPS | Frametime | CPU Prep | GPU Time | Copy-Back | VRAM / RAM (Commit) | Primary Bottleneck |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| **Boot #13** (`diag`) | Prison 3D (~4.6k-5.7k) | 0.67 | 0.6 FPS | ~1,650 ms | >1,200 ms | ~30 ms | ~120 ms | 5.2 GB / 17.4 GB | CPU VEH (1.25M/s) |
| **Boot #14** (`diag` v2) | Prison 3D (~4.2k) | 1.00 | 1.5-2.0 FPS | 500-660 ms | ~350 ms | ~25 ms | ~120 ms | 5.2 GB / 17.4 GB | CPU VEH + Copy-Back |
| **Boot #15** (`diag` v3) | Prison 3D (4,405) | 1.00 | 2.6-2.8 FPS | 352-388 ms | 199.6 ms | 15.5 ms | 114.6 ms | 5.2 GB / 17.4 GB | CPU Prep + Copy-Back |
| **Boot #16** (`rel` v4) | Cutscene / Yard (3,595) | 1.00 | 4.0-5.0 FPS | 218-227 ms | ~110 ms | ~13 ms | ~100 ms | 5.1 GB / 19.3 GB | Copy-Back + RAM Swap |
| **Boot #17** (`rel` v5) | Prison Cell (4,864-5,100) | 1.00 | 4.2-5.0 FPS | 199-238 ms | 93-142 ms | 80-109 ms | 96-145 ms | 5.26 GB / 17.1 GB | Copy-Back + GPU Ambient |
| **Boot #17** (`rel` v5) | Common Hall (8,493) | 1.00 | 3.5 FPS | 288.6 ms | 121.1 ms | 31.4 ms | 145.3 ms | 5.26 GB / 17.5 GB | Copy-Back (Direct Queue) |
| **Boot #18** (`rel` v6) | Prison 3D (2,710-3,144) | 1.00 | 6.4-6.5 FPS | 154-155 ms | 40.7-45.5 ms | 98.6-108.3 ms | **6.3-7.3 ms** | 5.52 GB / 17.5 GB | **GPU RX 580 (100% bound)** |
| **Boot #19A** (`rel` v7) | Prison Cell (4,781-5,501) | 0.75 | 5.6-5.9 FPS | 170-178 ms | 49.6-55.0 ms | 103.8-116.8 ms | **4.4-5.3 ms** | 5.34 GB / 17.3 GB | GPU (`AMBIENT=0.8`) |
| **Boot #19B** (`rel` v7) | Prison Cell (3,447-4,255) | 0.75 | **6.7-7.0 FPS** | **142-150 ms** | 51.4-55.1 ms | **68.3-74.8 ms** | **5.0-5.3 ms** | 5.31 GB / 17.1 GB | GPU Base Shaders (~70 ms) |

## Key Takeaways
- **11.6x overall FPS gain** from Boot #13 (0.6 FPS) to Boot #19B (7.0 FPS) on identical 2011 hardware.
- **CPU is no longer the ceiling:** `preparing` dropped from >1,200 ms to **40-55 ms** (~18-24 FPS theoretical CPU ceiling) and `copying back` dropped **-96%** to **4.4-5.3 ms**.
- **Next target (Boot #20 / Pillar 4 finale):** Replace the 35-42 ms Estimate ambient pass with `constant:0.18`, activate `VICTORY_RESIDENCY=1` for 16 GB DDR3, and profile the Top 20 GPU shaders via `victory replay`.
