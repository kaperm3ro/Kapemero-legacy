# Benchmark Results - Kapemero-legacy

See [METHODOLOGY.md](METHODOLOGY.md) for test controls and [raw-data/benchmarks.csv](raw-data/benchmarks.csv) for machine-readable data.

## Measured Optimization Deltas & Regressions

| Change Tested | Before | After | Measured Impact | Supporting Runs |
| :--- | :--- | :--- | :--- | :--- |
| **Async Readback Queue (`VICTORY_RELAY_COPY=1/2`)** | 125.4-145.3 ms copy-back | 2.8-6.3 ms copy-back | **-95% copy-back time** | Boot #17A -> Boot #18/#19/#20 |
| **Card Buffers >= 64 KiB (`MIN_KB=64`)** | 15.8 MB/frame CPU snapshots | 0.0 MB/frame (`snap=0MB`) | **-100% CPU snapshot overhead** | Boot #18 -> Boot #19/#20 |
| **ISA v4-v6 + ThinLTO + `TITLE_HIGHEST=-1`** | 199.6 ms CPU prep (`diag`) | 40.7-55.1 ms CPU prep (`release`) | **-72% to -79% CPU prep** | Boot #15 -> Boot #18/#19 |
| **No-RT Ambient Isolation (`0.8` vs `0`)** | 108.2 ms GPU (`ambient=0.8`) | 68.3 ms GPU (`ambient=0`) | **39.9 ms GPU cost isolated** | Boot #19A vs Boot #19B |
| **Aggressive 16 GB Caps (`RESIDENCY=1` + `RESERVE=2048` + `WIN_CAP=256`)** | 12.2 GB working set, ~5k textures waiting | 6.8-7.5 GB working set, 9.5k-11.9k waiting, 12.5 GB SSD swap | **Regression (reverted for v9)** | Boot #19A -> Boot #20A |

## Full Progression Table (Boot #13 to Boot #20)

| Boot | Profile / Patch | Scene (Draws) | Scale | FPS | Frametime | CPU Prep | GPU | Copy-Back | Commit / WS |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Boot #13** | `diag` v1 | Interior (~5.1k) | 0.67 | 0.6 | 1650 ms | ~1200 ms | ~30 ms | ~120 ms | 17.4 / 11.0 GB |
| **Boot #15** | `diag` v3 | Interior (4,405) | 1.00 | 2.6 | 379.7 ms | 199.6 ms | 15.5 ms | 114.6 ms | 17.4 / 11.0 GB |
| **Boot #16** | `release` v4 | Exterior (3,595) | 1.00 | 4.4 | 227.5 ms | ~110 ms | 13.1 ms | 103.8 ms | 19.4 / 11.5 GB |
| **Boot #17A** | `release` v5 | Dense Int (5,010) | 1.00 | 4.4 | 229.9 ms | 119.4 ms | 98.4 ms | 125.4 ms | 17.1 / 10.9 GB |
| **Boot #17B** | `release` v5 | Hall (8,493) | 1.00 | 3.5 | 288.6 ms | 121.1 ms | 31.4 ms | 145.3 ms | 17.5 / 11.2 GB |
| **Boot #18** | `release` v6 | Interior (3,144) | 1.00 | 6.4 | 155.2 ms | 40.7 ms | 108.3 ms | 6.3 ms | 17.5 / 13.2 GB |
| **Boot #19A** | `release` v7 | Dense Int (4,996) | 0.75 | 5.8 | 172.9 ms | 54.2 ms | 108.2 ms | 5.3 ms | 17.7 / 12.2 GB |
| **Boot #19B** | `release` v7 | Dense Int (4,255) | 0.75 | **7.0** | **142.4 ms** | 55.1 ms | **68.3 ms** | 5.3 ms | 17.1 / 12.1 GB |
| **Boot #20A** | `release` v8 | Open World Cold (7,386) | 0.75 | 2.3 | 436.5 ms | 86.1 ms | 10.8 ms | 5.8 ms | 19.9 / 7.5 GB |
| **Boot #20B** | `release` v8 | Light Scene (1,251) | 0.75 | **14.4** | **69.4 ms** | 27.4 ms | 1.3 ms | **2.8 ms** | 16.6 / 7.2 GB |
