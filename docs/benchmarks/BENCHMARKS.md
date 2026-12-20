# Benchmark Results (Boots #13 to #28 + ULTRA V15 Dry-Bind)

All measurements were recorded on the reference legacy bench (`i7-2600 4C/8T`, `16 GB DDR3-1333`, `RX 580 2048SP 8 GB`, `H61 PCIe 2.0`, `HDD E: + SSD C: cache`) at `1280x720` output. See [METHODOLOGY.md](METHODOLOGY.md) for controls and [raw-data/benchmarks.csv](raw-data/benchmarks.csv) for machine-readable data.

## Progression Summary (3D Gameplay & Pre-Boot Verification)

| Boot / Stage | Patch / Profile | Scene (Draws) | Avg FPS | Frametime | CPU Prep | GPU Wait | Copy-Back | Descriptor Sync | Heap Buf | SSD Hit % | Remaining VEH |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **#13** | `v1` (`diag`) | Prison (5.1k) | `0.60` | `1650 ms` | `1200 ms` | `30.0 ms` | `120 ms` | -- | -- | -- | `48,000` |
| **#16** | `v4` (`release` ThinLTO) | Prison Yard (3.6k) | `4.40` | `227.5 ms` | `110.0 ms` | `13.1 ms` | `103.8 ms` | -- | -- | -- | `17,086` |
| **#18** | `v6` (ISA 98.15%, `RELAY_COPY`) | Prison 3D (3.1k) | `6.40` | `155.2 ms` | `40.7 ms` | `108.3 ms` | `6.3 ms` | -- | -- | -- | `7,400` |
| **#25** | `v12` (`RT_MISS`, `NAN_SCRUB`) | Open World (3.8k, n=150) | `6.17` | `174.4 ms` | `47.2 ms` | `51.2 ms` | `6.0 ms` | `27.7 ms` | `5.9 ms` | `94.4%` | `7,400` |
| **#26** | `v13` (`sandybridge`, `THIN=1/4T`) | Open World (2.6k, n=40) | `7.27` | `253.1 ms` | `95.7 ms` | `44.9 ms` | `7.5 ms` | `11.7-14.3 ms` | `24.2 ms` | `99.2%` | `7,400` |
| **#27** | **`v13.2` (`THIN=0`, `0.67`, RX580)** | **Open World (4.0k, n=25)** | **`7.49`** | **`134.8 ms`** | **`40.5 ms`** | **`0.0 ms`** | **`7.3 ms`** | **`5.8-6.4 ms`** | **`3.9 ms`** | **`99.5%`** | **`7,400`** |
| **#28** | `v14A` A/B (`THIN=1/2T`, 78m) | Open World (4.9k, n=754) | `4.67` | `235.0 ms` | `47.6 ms` | `0.3 ms` | `8.0 ms` | `14.0 ms` | `27.6 ms` | `94.2%` | `7,400` |
| **Dry-Bind** | **`ULTRA V15` (Wave 7 + Fix)** | **Main PE Dry-Bind (0 boots)** | -- | -- | -- | -- | -- | -- | -- | -- | **`7,072` (-328)** |

## v0.2.0 Controlled A/B Matrix (2026-12-20 — `victory.exe` SHA `0568FC52D417`)

Captured live on the reference bench (`1280x720`, `FG=Off` native, `VICTORY_RAM_CENSUS=1`, `VICTORY_MEM_IO_LOG=1`, `0%` shader cache wipe across all 4 runs):

| Case | Duration / Exit | 3D Samples (Draws) | Mean / Median / Max FPS | p95 / p99 Frametime | CPU Prep / GPU Wait | Peak Commit / DDR3 Shared | Key Finding |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| **`A0_Baseline`** *(5-pillar flags OFF)* | `401.1 s` · `Exit 0` | `n=30` *(cold, compiling)* | `3.30` / — / — | — | `170.0 ms` / `0–29 ms` | `21,101 MB` / `6,527 MB` | GPU only `18–20%` busy; `send::SPARE = 512 MB`; `4,361` port_descriptors WARNs |
| **`A1_v020_Native`** *(Equilibrado, 5 pillars ON)* | `465.8 s` · `Exit 0` | **`n=34` warm (`8,329`)** | **`4.06` / `4.00` / `6.10`** | `331.6` / `963.1 ms` | **`75.6 ms`** / `3.1 ms` | `20,219 MB` / `6,764 MB` | **`+23%` FPS & `-55.5%` CPU prep vs A0**, GPU `52%` busy; exposed missing `VICTORY_RESIDENCY=1` (`send::SPARE=621 MB`), `5,142` WARNs, and `121,793` LRU evictions (`7.7%` hit) |
| **`A2_v020_AdaptiveMips`** *(`ADAPTIVE_MIPS=1`)* | `252.3 s` · **`0xC0000005`** | `n=1` (`2,401`) | `0.50` | `1996 ms` | `1394.1 ms` / `34.3 ms` | `19,576 MB` / `6,805 MB` | Crashed at `title+0x4e9b4b2` (`read 0x9`) under `avail_phys=974 MB` & `shared=6,805 MB` with `VICTORY_RESIDENCY=0`; kept opt-in OFF & isolated to creation-time latch |
| **`A3_v020_MaxFPS`** *(`0.58`, `aniso 2x`, `mips 2`)* | `449.5 s` · `Exit 0` | **`n=35` warm (`8,169`)** | `3.96` / `3.90` / `5.20` | **`312.2` / `774.4 ms`** | `79.5 ms` / **`0.3 ms`** | **`19,596 MB` / `6,488 MB`** | **`-19.4 ms` p95**, **`-188.7 ms` p99**, **`-623 MB` commit**, **`-276 MB` DDR3 spill** vs A1 |

### Telemetry-Driven Fixes Landed Immediately After A0–A3 Analysis
1. **Enabled `VICTORY_RESIDENCY=1` across engine preset, launcher, CLI, and A/B harness:** logs proved `residency::on()` was off, keeping `send::SPARE` at `621 MB` (instead of `128 MiB` / `32 MiB` under pressure) and keeping `VICTORY_STAGING_LIMITS=1` (`stage_lim_trim=0MB`) dormant even when `avail_phys` dropped to `478–974 MB`.
2. **Eliminated ~5,500 hot-path `port_descriptors` `WARN` flushes & `String` allocations (`port_descriptors.rs`):** rate-limit now uses cumulative `MISSED_ALL` instead of the per-second `CHECKED[1]` counter, and `WRITERS` tracks raw `u64` RIPs with zero hot-path allocations.
3. **Made `dstorage_cache.rs` scan-resistant (`128 KiB` cap + 256-slot 2-hit ghost admission):** eliminates `121,793` evictions and multi-GB heap copy churn from one-shot streaming chunks (already served at `99.4–99.9%` hit rate by `kapemero-hdd`'s SSD Stream Cache).
4. **Isolated `VICTORY_ADAPTIVE_MIPS` to creation-time latch (`resource.rs`):** keeps `drop_levels()` pure/deterministic across texture lifecycles while keeping `VICTORY_ADAPTIVE_MIPS=0` default OFF.
5. **Fixed A/B harness CSV/slope accuracy (`scripts/run_ab_matrix.ps1`):** `InvariantCulture` decimal formatting (no PT-BR comma corruption), `cold_only` fallback, and post-3D steady-state memory slope.

## Key Takeaways

* **GPU Bottleneck Eliminated in Boot #27:** GPU wait dropped to **`0.0 ms`** across all 25 dense open-world samples (`64.6%` GPU busy -> `~11.14 FPS` hardware ceiling on RX 580 with clouds ON).
* **Wave 7 Static Lowering Verified:** Main PE dry-bind (`victory-image-b99f876b74d4a77f.dll`) increased `cave_lowered` from `328,976` to `329,308` (`+332`) and cut `remaining_veh` from `7,400` to `7,072` (`-328`) while passing `31/31` silicon unit tests.
* See [BOOT27_28_CPU_AUDIT.md](../reports/BOOT27_28_CPU_AUDIT.md) and [ULTRA_V15_AUDIT_AND_FIX_REPORT.md](../reports/ULTRA_V15_AUDIT_AND_FIX_REPORT.md).
