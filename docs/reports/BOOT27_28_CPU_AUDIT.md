# Technical Performance Audit: Boots #27 & #28 (Pillar 4 Bottleneck Inversion)

**Date:** 2026-12-10  
**Target:** >= 10.0 FPS average (<= 100.0 ms/frame) and >= 7.5 FPS 1% low in dense open-world scenes (3,500-4,000 draws/frame, 1280x720 @ 0.67 render scale) on 2011 Sandy Bridge + Polaris hardware.

## 1. Verified Hardware & OS Baseline
* **CPU:** Intel Core i7-2600 (Family 6 Model 42 Stepping 7, 4C/8T, 3.40 GHz base, L1 256 KB / L2 1 MB / L3 8 MB). Observed operating clock under sustained 3D load in Task Manager: **3.11-3.24 GHz** (thermal/power throttling below base clock, costing ~10% CPU throughput).
* **Motherboard / RAM:** BIOSTAR H61MLB (BIOS 4.6.4, PCIe 2.0 x16) | 2x8 GB DDR3-1333 Dual Channel (21.33 GB/s theoretical) + 32 GB fixed SSD pagefile.
* **GPU:** AMD Radeon RX 580 2048SP 8 GB (`VEN_1002&DEV_6FDF`), Driver `31.0.12027.9001` (2023-03-29).
* **Toolchain:** `rustc 1.100.1` / `cargo 1.100.1` with `-C target-cpu=sandybridge` and ThinLTO.

## 2. Boot #27 (`v13.2`) Quantitative Decomposition (n=25 Dense 3D Windows)
Boot #27 marked the inversion from **GPU-bound** (Boot #25: 91% GPU busy, 51-168 ms GPU wait) to **CPU-bound**:
* **FPS / Frametime:** `7.49 FPS` mean (`7.70` median, `7.42` harmonic, up to `8.30 FPS` in 3.5k-4.0k draws) | `134.78 ms` mean frametime (`120.5-165.0 ms`).
* **~1% Low FPS (Present p99, ~368 frames):** `5.73 FPS` (`174.66 ms` mean p99, worst `190.7 ms`), median frame-to-frame delta `8.40 ms`.
* **GPU Wait & Implied Ceiling:** `0.00 ms` GPU wait across all 25 samples. From `the card's clock per frame` (`64.62%` busy, `49.19 ms` idle: `7.45 ms` behind submit + `41.74 ms` waiting on title threads):
  * Implied active GPU time: `T_gpu = 49.19 * (0.6462 / 0.3538) = 89.76 ms` (range `86.7-93.3 ms`).
  * **Hard RX 580 ceiling (Balanced profile, clouds ON):** `1000 / 89.76 = 11.14 FPS` (`10.72-11.53 FPS`).
* **Bandwidth Analysis:** Explicit PCIe transfers (`36.34 + 5.88 + 0.47 = 42.68 MB/frame` @ `7.42 FPS`) = `316.7 MB/s` (**4.8%** of PCIe 2.0 x16 practical `6.4 GB/s`). Copy phase throughput (`36.34 MB / 15.65 ms` = `2.27 GB/s`, 10.6% of DDR3 theoretical) confirms latency/per-op CPU overhead rather than raw memory bandwidth saturation.
* **Subsystems:** Descriptor Heap Sync dropped **-78%** (`27.74 ms -> 5.8-6.4 ms`), Heap Buffers `3.91 ms`, SSD Cache **99.5%** (`3.91 ms` HDD lock), `FreeRAM` `2.55-3.01 GB`.

## 3. Boot #28 (`v14A` A/B Experiment `B_Thin2`) -- 78-Minute Stress Test & Rejection of `VICTORY_THIN=1`
Tested `VICTORY_THIN=1` (`THIN_THREADS=2`) + `VICTORY_RECOMP_SKIP_SAME=1` + `VICTORY_ISA_PROFILE=1` across 78 minutes (`4,686 s`, n=754 dense 3D windows, 0 crashes, 0 TDRs, `82.77 GB` saved by SSD cache at `94.2%` hit rate):

| Metric | Boot #27 (`THIN=0`) | Boot #28 (`B_Thin2`) | Delta | Verdict |
| :--- | :---: | :---: | :---: | :--- |
| **Mean FPS / Harmonic** | `7.49 / 7.42` | `4.67 / 4.26` | `-2.82 / -3.16 FPS` | **Regression** |
| **~1% Low FPS (p99)** | `5.73` | `2.67` (`374.1 ms`) | `-3.06 FPS` | **Regression** |
| **Gap CPU (Title+Rec)** | `87.08 ms` | `179.11 ms` | `+92.03 ms` | **Contention** |
| **Heap Buffers** | `3.91 ms` | `27.55 ms` (max `276.5`) | `+23.64 ms` | **7x Worse** |
| **Descriptor Sync** | `6.01 ms` | `14.02 ms` | `+8.01 ms` | **2.3x Worse** |
| **Renderer Port 6 Lock** | `0.38-1.87 ms` | `71.72 ms` | `+70 ms` | **Root Cause** |
| **RECOMP Elided %** | `0.00%` | `1.47%` (max `22.3%`) | `+1.47 p.p.` | **Safe, modest** |

**Decision:** `VICTORY_THIN=1` is **permanently rejected** on 4C/8T Sandy Bridge (`VICTORY_THIN=0` remains default).

## 4. `kapemero-isa` Wave 7 Quantified (Open-World VEH Audit)
With `VICTORY_ISA_PROFILE=1` active in Boot #28 (`70.11 s` steady-state window):
* **Live VEH Rate:** `97,267 exc/s` (`28,916/s` silent `LZCNT`/`TZCNT` traps = `29.7%`), consuming ~`20-29%` of one physical core (`~30-50 ms/frame` aggregate across threads).
* **Top 8 RVAs = 44.9% of live VEH (`43,699 exc/s`) and 48.5% of total session VEH (`191.3M / 394.3M`), reducing to 4 generic Layer 3 patterns:**
  1. **FMA3 with `RSP` base (`+0x2e6b8e8`, `62.1M` total):** `vfmadd213ss xmm0, xmm2, [rsp+rcx+60h]` (7 B)
  2. **BMI2 `ShiftMem` with `RSP` base (`+0x4f6a0db/0e2/0eb/0f2`, `59.4M` total, `8,923 exc/s`):** 4x `shrx r32, [rsp+disp8], edx` (7 B)
  3. **BMI2 `BzhiMem` (`+0x55ceb14` & `+0x0291fca`, `36.3M` total, `18,982 exc/s`):** `bzhi rax, [rcx+rax*8], rdx` and `bzhi rdx, [r14+40h], rdx` (6 B)
  4. **Peephole `tzcnt/lzcnt` + `jmp rel8` (`+0x022c45d`, `33.5M` total, `14,681 exc/s`):** `tzcnt ecx, ecx` (4 B) + `jmp short` (2 B) = 6 B

## 5. Next Engineering Steps to Close Pillar 4
1. Implement **Wave 7** (the 4 generic Layer 3 code-cave generators above) with silicon unit tests on i7-2600 + keep `VICTORY_THIN=0`.
2. Build **PGO (`-Cprofile-generate` / `-Cprofile-use`)** on `victory.exe` (`rustc 1.100.1`, 0 shader recompile) for ~5-12% L1/L2/L3 CPU efficiency.
3. Validate `@texmax=1024` in long (>1h) sessions to keep shared VRAM below 5.5 GB and cut texture recreation churn (`219,790` recreations in Boot #28).
4. Investigate i7-2600 thermal/VRM throttling (`3.11-3.24 GHz` vs `3.40-3.50 GHz` expected).