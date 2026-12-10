# Benchmark Results - Kapemero-legacy

See [METHODOLOGY.md](METHODOLOGY.md) for test controls and [raw-data/benchmarks.csv](raw-data/benchmarks.csv) for machine-readable data.

## Measured Optimization Deltas & Regressions

| Change Tested | Before | After | Measured Impact | Supporting Runs |
| :--- | :--- | :--- | :--- | :--- |
| **Async Readback Queue (`VICTORY_RELAY_COPY=1/2`)** | 125.4-145.3 ms copy-back | 2.8-6.3 ms copy-back | **-95% copy-back time** | Boot #17A -> Boot #18-#24 |
| **Card Buffers >= 64 KiB (`MIN_KB=64`)** | 15.8 MB/frame CPU snapshots | 0.0 MB/frame (`snap=0MB`) | **-100% CPU snapshot overhead** | Boot #18 -> Boot #19-#24 |
| **Unified 32 GB SSD Cache (`BCPACK_CACHE_DIR`)** | 54.0% hit rate (53,383 HDD reads) | **98.0%-98.2% hit rate** (13,759 HDD reads, 17.97 GB saved) | **-74% HDD reads** | Boot #22 -> Boot #24 |
| **Series S Stream Pool Patch (`0x24796BC`, 3,072 MiB)** | 3,977 MiB pool, 0.59 GB FreeRAM | 3,072 MiB pool, **1.61-2.83 GB FreeRAM** | **~905 MiB pool saved, 0 cutscene stalls** | Boot #22 -> Boot #24 |
| **Split Bake (10 s) vs Compute (50 ms) Wait (`make.rs`)** | 10,182.7 ms freeze on new compute PSO | **330.9 ms** max spike, `dropped 0` | **-96.7% worst-case hitch** | Boot #23 -> Boot #24 |
| **Remove `TEXTURE_LOOK_MS=50` + `CARD_ROOM_FOR_TARGETS_MB=1536`** | 16.06M unmapped polls, 1,087 ms texture mean | **522k polls (-30x)**, **447 ms mean** (<100 ms median) | **-59% texture latency, -50% evictions** | Boot #23 -> Boot #24 |

## Full Progression Table (Boot #13 to Boot #24)

| Boot | Profile / Patch | Scene (Draws) | Scale | FPS | Frametime | CPU Prep | GPU | Copy-Back | Commit / WS |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Boot #13** | `diag` v1 | Interior (~5.1k) | 0.67 | 0.6 | 1650 ms | ~1200 ms | ~30 ms | ~120 ms | 17.4 / 11.0 GB |
| **Boot #15** | `diag` v3 | Interior (4,405) | 1.00 | 2.6 | 379.7 ms | 199.6 ms | 15.5 ms | 114.6 ms | 17.4 / 11.0 GB |
| **Boot #16** | `release` v4 | Exterior (3,595) | 1.00 | 4.4 | 227.5 ms | ~110 ms | 13.1 ms | 103.8 ms | 19.4 / 11.5 GB |
| **Boot #18** | `release` v6 | Interior (3,144) | 1.00 | 6.4 | 155.2 ms | 40.7 ms | 108.3 ms | 6.3 ms | 17.5 / 13.2 GB |
| **Boot #19B** | `release` v7 | Dense Int (4,255) | 0.75 | **7.0** | **142.4 ms** | 55.1 ms | **68.3 ms** | 5.3 ms | 17.1 / 12.1 GB |
| **Boot #20A** | `release` v8 | Open World Cold (7,386) | 0.75 | 2.3 | 436.5 ms | 86.1 ms | 10.8 ms | 5.8 ms | 19.9 / 7.5 GB |
| **Boot #22** | `release` v9.1 | Boat / Beach (3,605) | 0.75 | 6.4 | 156.4 ms | 43.2 ms | 101.6 ms | 6.0 ms | 15.3 / 10.5 GB |
| **Boot #23** | `release` v10 | Boat / Beach (3,635) | 0.75 | 6.3 | 158.3 ms | 42.3 ms | 71.4 ms | 7.1 ms | 17.5 / 9.7 GB |
| **Boot #24A** | `release` v11 | Boat / Beach (3,725) | 0.75 | **6.4** | **156.0 ms** | **42.6 ms** | **71.0 ms** | **5.3 ms** | **16.9 / 10.5 GB** |
| **Boot #24B** | `release` v11 | Menu / Light (144) | 0.75 | **30.0** | **33.3 ms** | **11.2 ms** | **0.0 ms** | **0.1 ms** | **16.4 / 10.0 GB** |
