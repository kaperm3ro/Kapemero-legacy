# Benchmark Results - Kapemero-legacy

See [METHODOLOGY.md](METHODOLOGY.md) for test controls and [raw-data/boot13_to_boot19.csv](raw-data/boot13_to_boot19.csv) for machine-readable data.

## Before / After Optimization Deltas (Measured)

| Optimization | Before | After | Measured Delta | Supporting Runs |
| :--- | :--- | :--- | :--- | :--- |
| **Async Readback Queue (`VICTORY_RELAY_COPY=2/1`)** | 125.4-145.3 ms copy-back | 4.4-6.3 ms copy-back | **-95% copy-back time** | Boot #17A -> Boot #18/#19A |
| **Card Buffers >= 64 KiB (`MIN_KB=64`)** | 15.8 MB/frame CPU shader-write snapshots | 0.0 MB/frame (`snap=0MB`) | **-100% CPU snapshot overhead** | Boot #18 -> Boot #19A |
| **ISA v4-v6 + ThinLTO + `TITLE_HIGHEST=-1`** | 199.6 ms CPU prep (`diag`) | 40.7-55.1 ms CPU prep (`release`) | **-72% to -79% CPU prep** | Boot #15 -> Boot #18/#19 |
| **No-RT Ambient Mode Isolation (`0.8` vs `0`)** | 108.2 ms GPU (`ambient=0.8`) | 68.3 ms GPU (`ambient=0`) | **39.9 ms GPU cost isolated** | Boot #19A vs Boot #19B |

## Full Progression Table (Boot #13 to Boot #19)

| Boot | Profile / Patch | Scene (Draws) | Scale | FPS | Frametime | CPU Prep | GPU | Copy-Back | VRAM / Commit |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Boot #13** | `diag` v1 | Prison (~5.1k) | 0.67 | 0.6 | 1650 ms | ~1200 ms | ~30 ms | ~120 ms | 5.2 / 17.4 GB |
| **Boot #15** | `diag` v3 | Prison (4,405) | 1.00 | 2.6 | 379.7 ms | 199.6 ms | 15.5 ms | 114.6 ms | 5.2 / 17.4 GB |
| **Boot #16** | `release` v4 | Yard (3,595) | 1.00 | 4.4 | 227.5 ms | ~110 ms | 13.1 ms | 103.8 ms | 5.1 / 19.4 GB |
| **Boot #17A** | `release` v5 | Cell (5,010) | 1.00 | 4.4 | 229.9 ms | 119.4 ms | 98.4 ms | 125.4 ms | 5.3 / 17.1 GB |
| **Boot #17B** | `release` v5 | Hall (8,493) | 1.00 | 3.5 | 288.6 ms | 121.1 ms | 31.4 ms | 145.3 ms | 5.3 / 17.5 GB |
| **Boot #18** | `release` v6 | Prison (3,144) | 1.00 | 6.4 | 155.2 ms | 40.7 ms | 108.3 ms | 6.3 ms | 5.5 / 17.5 GB |
| **Boot #19A** | `release` v7 | Cell (4,996) | 0.75 | 5.8 | 172.9 ms | 54.2 ms | 108.2 ms | 5.3 ms | 5.4 / 17.7 GB |
| **Boot #19B** | `release` v7 | Cell (4,255) | 0.75 | **7.0** | **142.4 ms** | 55.1 ms | **68.3 ms** | 5.3 ms | 5.3 / 17.1 GB |
