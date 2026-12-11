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

## Key Takeaways

* **GPU Bottleneck Eliminated in Boot #27:** GPU wait dropped to **`0.0 ms`** across all 25 dense open-world samples (`64.6%` GPU busy -> `~11.14 FPS` hardware ceiling on RX 580 with clouds ON).
* **Wave 7 Static Lowering Verified:** Main PE dry-bind (`victory-image-b99f876b74d4a77f.dll`) increased `cave_lowered` from `328,976` to `329,308` (`+332`) and cut `remaining_veh` from `7,400` to `7,072` (`-328`) while passing `31/31` silicon unit tests.
* See [BOOT27_28_CPU_AUDIT.md](../reports/BOOT27_28_CPU_AUDIT.md) and [ULTRA_V15_AUDIT_AND_FIX_REPORT.md](../reports/ULTRA_V15_AUDIT_AND_FIX_REPORT.md).
