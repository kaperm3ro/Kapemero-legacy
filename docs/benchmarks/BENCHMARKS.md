# Benchmark Results (Boots #13 to #28)

All measurements were recorded on the reference legacy bench (`i7-2600 4C/8T`, `16 GB DDR3-1333`, `RX 580 2048SP 8 GB`, `H61 PCIe 2.0`, `HDD E: + SSD C: cache`) at `1280x720` output. See [METHODOLOGY.md](METHODOLOGY.md) for controls and [raw-data/benchmarks.csv](raw-data/benchmarks.csv) for machine-readable data.

## Progression Summary (3D Gameplay)

| Boot | Patch / Profile | Scene (Draws) | Avg FPS | Frametime | CPU Prep | GPU Wait | Copy-Back | Descriptor Sync | Heap Buf | SSD Hit % | Free RAM |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **#13** | `v1` (`diag`) | Prison (5.1k) | `0.60` | `1650 ms` | `1200 ms` | `30.0 ms` | `120 ms` | -- | -- | -- | -- |
| **#16** | `v4` (`release` ThinLTO) | Prison Yard (3.6k) | `4.40` | `227.5 ms` | `110.0 ms` | `13.1 ms` | `103.8 ms` | -- | -- | -- | -- |
| **#18** | `v6` (ISA 98.15%, `RELAY_COPY`) | Prison 3D (3.1k) | `6.40` | `155.2 ms` | `40.7 ms` | `108.3 ms` | `6.3 ms` | -- | -- | -- | -- |
| **#19B** | `v7` (`0.75`, `CARD_MIN_KB=64`) | Prison Cell (4.3k) | `7.00` | `142.4 ms` | `55.1 ms` | `68.3 ms` | `5.3 ms` | -- | -- | -- | -- |
| **#25** | `v12` (`RT_MISS`, `NAN_SCRUB`) | Open World (3.8k, n=150) | `6.17` | `174.4 ms` | `47.2 ms` | `51.2 ms` | `6.0 ms` | `27.7 ms` | `5.9 ms` | `94.4%` | `0.7-1.2 GB` |
| **#26** | `v13` (`sandybridge`, `THIN=1/4T`) | Open World (2.6k, n=40) | `7.27` | `253.1 ms` | `95.7 ms` | `44.9 ms` | `7.5 ms` | `11.7-14.3 ms` | `24.2 ms` | `99.2%` | `2.2-3.3 GB` |
| **#27** | **`v13.2` (`THIN=0`, `0.67`, RX580)** | **Open World (4.0k, n=25)** | **`7.49`** *(up to `8.3`)* | **`134.8 ms`** | **`40.5 ms`** | **`0.0 ms`** | **`7.3 ms`** | **`5.8-6.4 ms`** | **`3.9 ms`** | **`99.5%`** | **`2.6-3.0 GB`** |
| **#28** | `v14A` A/B (`THIN=1/2T`, 78m) | Open World (4.9k, n=754) | `4.67` | `235.0 ms` | `47.6 ms` | `0.3 ms` | `8.0 ms` | `14.0 ms` | `27.6 ms` | `94.2%` | `1.1-1.6 GB` |

## Key Takeaways
1. **GPU Bottleneck Eliminated in Boot #27:** `on the GPU` wait dropped to **`0.0 ms`** across all 25 dense open-world samples (`64.6%` GPU busy -> `~11.14 FPS` hardware ceiling on RX 580 with clouds ON).
2. **Descriptor Sync Cut by 78%:** `VICTORY_PORT_DESCRIPTORS=1` + `recomp [tables]` reduced heap sync from `27.7 ms` (`846k` slots) in Boot #25 to `5.8-6.4 ms` (`88k` slots) in Boot #27.
3. **Worst-Case Stutter Cut by 98%:** Max frame spike fell from `10,182 ms` (Boot #23) and `493.8 ms` (Boot #25) down to **`146.3-190.7 ms`** in Boot #27 (`~1% low = 5.73 FPS`, median frame-to-frame delta `8.4 ms`).
4. **A/B Proof Against `VICTORY_THIN=1` on 4C/8T:** Even with `THIN_THREADS=2`, Boot #28 regressed by `-2.82 FPS` (`+70 ms` lock contention on `renderer port 6`). See full analysis in [BOOT27_28_CPU_AUDIT.md](../reports/BOOT27_28_CPU_AUDIT.md).