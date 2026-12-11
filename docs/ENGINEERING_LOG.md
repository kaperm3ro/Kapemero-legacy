# Engineering Log - Kapemero-legacy (Boot #1 to Boot #24)

Chronological record of every session, diagnostic, root cause, and measured outcome on the reference bench (**Intel Core i7-2600 + AMD RX 580 2048SP 8 GB + 16 GB DDR3 + mechanical HDD + SSD cache**).

| Boot | Bottleneck / Failure Observed | Action & Patch Applied | Measured Outcome |
| :--- | :--- | :--- | :--- |
| **Boot #1-#6** | Immediate `0xC000001D` illegal instruction crash on i7-2600. | Built `kapemero-isa` (Layer 1 in-place + Layer 3 W^X caves + lock-free VEH). | `unhandled=0`, 10/10 silicon tests passing, reached launcher. |
| **Boot #7-#9** | Severe HDD seek stalls; ~230M VEH traps in FMA3 & libdeflate. | Built `kapemero-hdd` (C-LOOK + 512 KiB slab + BLAKE3 SSD cache) + FMA3/`lzcnt+xor 0x1F` caves. | 211 MB/s warm boot, 45.1% slab hit rate, launcher at 11-30 FPS. |
| **Boot #10-#11** | `safecopy.rs` AVX2 stalls (87-980 ms); FSR4 `0xC0000094` crash at 720p. | Rewrote `safecopy.rs` in pure AVX1 + set `VICTORY_UPSCALER=6` at 1280x720. | Loading 4x faster (5m30s); entered 3D world (0.1 FPS). |
| **Boot #12** | 10s freezes compiling cold pipelines; 16 GB RAM pressure. | Added `LASTING_WAIT_MS=250`, `WINDOW_CAP_MB=512`, `STAGING_LIMITS=1`, `PIPELINE_BOOK=1`. | 9 min stable 3D (0.3-0.7 FPS, 0 TDRs). |
| **Boot #13** | 568-846 draws dropped/frame; blurry 480p internal scale. | Offline pre-warming (`victory warm --used`, 2,579 pipelines cached in DxcCache). | 6h39m stable 3D soak test (0 crashes, `dropped 0`, 0.6 FPS). |
| **Boot #14** | 1.25M VEH/s on 11 hot 3D RIPs; blurry 480p output. | ISA Mega-Patch v2 (15/15 silicon tests) + `--preset kapemero-legacy` with `RENDER_SCALE=1.0`. | **2x-3x jump:** 1.0-2.0 FPS at native 720p; 290,284 caves. |
| **Boot #15** | Wave 2 VEH (4B AVX2 loops, `vpermd`, `vshift ymm,xmm`) + VEH lock contention. | ISA Patch v3 (18/18 tests): 4B AVX2+AVX2 fusion, 1/64 VEH sampling, `CARD_WINDOWS_MB=1024`. | **2.6-2.8 FPS** (352-388 ms) at 4,200 draws; 295,958 caves. |
| **Boot #16** | F16C (`vcvtph2ps/ps2ph`), FMA3 `[rsp]/[rip]`, AVX2 `[mem]`; `diag` build overhead. | ISA Patch v4 (22/22 tests), `VICTORY_DENORMALS=1`, 4 pipeline workers, `--release` ThinLTO. | **4-5 FPS** in cutscenes/exterior (218-227 ms); 2.3-2.9 FPS indoors; **95.6% native**. |
| **Boot #17** | Dark interior lighting; 20 min shader recompile; Wave 4 VEH. | ISA Patch v5 (26/26 tests), `AMBIENT=1.0`, `TITLE_HIGHEST=-1`. | **4.2-5.0 FPS** indoors (199-238 ms), 3.5 FPS in 8,493-draw hall; **97.2% native**. |
| **Boot #18** | `copying back` taking 96-145 ms/frame; Wave 5 VEH. | ISA Patch v6 (30/30 tests, 0 ns in-place `vpmaskmov`), `RELAY_COPY=2`, `HALF_SHADOW=1`, `AMBIENT_FAST=1`. | **6.4-6.5 FPS** (154-155 ms); **copy-back -94.5% (6.3 ms)**; **98.15% native**. |
| **Boot #19** | RX 580 GPU-bound at 98-108 ms; <1 MiB buffers crossing PCIe 2.0. | Preset v7: `RENDER_SCALE=0.75`, `CARD_BUFFERS_MIN_KB=64`, `RELAY_COPY=1`, `TEX_HASH_ONCE=1`. | **5.6-7.0 FPS** dense interiors; CPU snapshots hit **0 MB**. |
| **Boot #20** | Open-world city drops (0.4-3.9 FPS) + missing textures under aggressive 16 GB caps. | Autopsy of Preset v8 (`RESIDENCY=1`, `RESERVE=2048`, 8 HDD readers) + offline `warm --used` (477 city pipelines). | **0 crashes / 0 TDRs**; 10-14.4 FPS light scenes; isolated staging starvation & HDD saturation. |
| **Boot #21** | Tested Patch v9 (`reads=2`, 20 GB SSD cache, `VICTORY_MESH_PACKED=1`). | Reduced HDD contention (`cap_ev=0 MB`), but `MESH_PACKED=1` caused polygon explosion & heartbeat deadlock on RX 580. | Reverted `MESH_PACKED=0`, `TEX_PACE=0`, `RESIDENCY_PRIORITY=0` for Patch v9.1. |
| **Boot #22** | Validate Patch v9.1 stability in open-world boat/beach gameplay. | `MESH_PACKED=0`, `PIPELINE_WORKERS=4`, `BCPACK_CACHE_MB=32768`, `FLOOR_GLOSS_FIX=1`, `AMBIENT=0.65`. | **0 crashes / 0 TDRs**; playable boat/beach (**5.3-9.0 FPS**, 23-24 FPS menus); identified split SSD cache (54% hit), 3,977 MiB pool pressure, and 250 ms bake timeout. |
| **Boot #23** | High RAM (14.9/16 GB), slow texture queue (28.8 s), black face bakes, HDR NaN sky. | **Patch v10:** byte-checked `stream_budget.rs` at `0x24796BC` (**3,072 MiB** Series S pool), `PS_DecorationBlend_*` in `BAKE_PIXEL_SHADERS`, `clamp_hdr` NaN->0, unified SSD cache dir, `CARD_ROOM_FOR_TARGETS_MB=1536`. | SSD cache jumped **54% -> 89.4%** (15 GB saved); texture wait cut **-38%**; exposed 10.18 s freeze on new compute PSO + 16M unmapped polling from `TEXTURE_LOOK_MS=50`. |
| **Boot #24** | Eliminate 10.18 s compute freezes and 16M unmapped texture polling. | **Patch v11:** split `Pending::is_critical_bake()` (10 s) vs screen (500 ms) vs compute (50 ms) in `make.rs`; removed `TEXTURE_LOOK_MS=50`; enabled `JOIN_COPIES=1` & `TABLE_SLOT_WORDS=1`; tightened card buffers/windows. | **0 freezes** (max frame spike **10,182 ms -> 330.9 ms**); unmapped polling cut **30x** (16.06M -> 522k); SSD cache **98.0%-98.2%** (17.97 GB saved); texture mean latency **447 ms** (median <100 ms); **FreeRAM 1.61-2.83 GB**; **30.0 FPS** menus, **5.0-6.6 FPS** dense 3D. |

---

## Boots #21 to #28 (Open-World Stability, GPU Inversion & CPU Audit)

### Boot #21 (Patch v9) -- Cooperative HDD Validation & `MESH_PACKED` Regression
* **Changes:** Limited HDD concurrent reads to `2`, raised SSD cache to `20 GB`, tested `VICTORY_MESH_PACKED=1`, `VICTORY_TEX_PACE=1`, `PIPELINE_WORKERS=2`.
* **Result:** SSD cache reached `89.4%` (`3.37 GB` saved, HDD load `20-43%`), but `VICTORY_MESH_PACKED=1` caused polygon explosions on Polaris and a heartbeat deadlock (`stalled_s=10 -> 50`) when 6 emulated mesh pipelines compiled back-to-back.

### Boot #22 (Patch v9.1 "Safe Margin") -- First Smooth Open-World Boat Gameplay
* **Changes:** Reverted `MESH_PACKED=0`, `TEX_PACE=0`, `RESIDENCY_PRIORITY=0`, restored 4 pipeline workers, expanded SSD cache to `32 GB`, `FLOOR_GLOSS_FIX=1`, `AMBIENT=0.65`.
* **Result:** **6-10 FPS** on the boat (`15 FPS` lighter scenes), **0 crashes, 0 TDRs**, HDD `E:` at **0% utilization** during boat gameplay. Exposed high RAM pressure from the default `3977 MiB` Series S streaming pool (`0.59 GB` free RAM).

### Boot #23 (Patch v10) -- `stream_budget.rs` (`0x24796bc`)
* **Changes:** Implemented `stream_budget.rs` patching the Series S streaming pool from `3977 MiB -> 3072 MiB`, enabled `HDR_CLAMP=1`, tested `TEXTURE_LOOK_MS=50`.
* **Result:** 20 minutes continuous open-world without crashes; SSD cache `89.4%` (`15 GB` saved), texture latency `-38%`. Exposed a `10.18 s` freeze under the bridge (global `LASTING_WAIT_MS=10000`) and 24x `unmapped` polling from `TEXTURE_LOOK_MS=50`.

### Boot #24 (Patch v11) -- Elimination of 10-Second Freezes
* **Changes:** Restricted 10 s pipeline wait exclusively to one-time bake shaders (`COMPUTE_WAIT=50 ms`, `SCREEN_WAIT=500 ms`); removed `TEXTURE_LOOK_MS=50`.
* **Result:** Worst frame spike dropped from **`10,182.7 ms -> 330.9 ms`**, `unmapped` fell **30x** (`16.06M -> 522k`), `Heap Buffers` `0.2-5.0 ms`, SSD hit rate **`98.0-98.2%`** (`17.97 GB` saved), `FreeRAM` `1.6-2.8 GB`. RX 580 saturated at `65-121 ms`.

### Boot #25 (Patch v12) -- Clean Sky & Reflections (`RT_MISS` + `NAN_SCRUB`)
* **Changes:** Enabled `VICTORY_RT_MISS=1`, `VICTORY_NAN_SCRUB=1`, sanitized `clear_air`, extended bake protection, `MESH_SLOT_MB=32`, pre-warmed `3,195` shaders (0 failures).
* **Result:** **Sky and reflections 100% clean** (electric-blue/purple NaN artifacts eliminated) and sharp opening cutscenes; `6.17 avg FPS` (max `12.9`), 18.4 minutes continuous (0 crashes/TDRs).

### Boot #26 (Patch v13) -- Sandy Bridge Native Build + `PORT_DESCRIPTORS` + `EMU_INDEXED`
* **Changes:** Added `-C target-cpu=sandybridge` to `.cargo/config.toml`; enabled `PORT_DESCRIPTORS=1`, `EMU_INDEXED=1`, `EMU_VS_CULL=1`, `EARLY_DEPTH=1`, `LUT_SAMPLER_FIX=1`, `HELPER_PRIORITY=1`, `TITLE_PRIORITY_MAX=0`, `FILL_AHEAD=1`, `BURY_ASYNC=1`, `THIN=1` (4T), `SKIP_CLEAR=1`, and 42 Polaris RT skip hashes.
* **Result:** `Descriptor Sync` halved (`27.7 -> 11.7-14.3 ms`), `EMU_INDEXED` clean (`3,832 indexed / 0 corner`), `FreeRAM` `2.23-3.34 GB`, SSD `99.2%`, `7.27 avg FPS`. Regressions: ~25-min cold pipeline compile (now cached on disk), pitch-black interiors (caused by skipping `ScreenProbes`), `SKIP_CLEAR=1` artifacts, and `THIN=1` CPU contention (`preparing` `95.7 ms`).

### Boot #27 (Patch v13.2) -- Major Pillar 4 Turning Point (`0.0 ms` GPU Wait)
* **Changes:** Kept warm Boot #26 shader keys (**0-minute recompile**), restored `ScreenProbes`, reverted `SKIP_CLEAR=0` and `THIN=0`, set `RENDER_SCALE=0.67` + `SHARPEN=0.45`, enabled RX 580 submission pack (`CARD_STEPS=2`, `FILL_TITLE=1`, `INDIRECT_BATCH=2`, `ANISO=4`) + live `VICTORY_SKIP_FILE`.
* **Result:** **7.49 avg FPS** (`7.5-8.3 FPS` in 3.5k-4.0k draws), **`0.0 ms` GPU wait across 25/25 samples** (`64.6%` GPU busy -> `~11.14 FPS` GPU ceiling), Descriptor Sync **`5.8-6.4 ms` (-78%)**, Heap Buffers **`3.91 ms`**, max spike `146-190 ms`, SSD cache **`99.5%`** (`3.91 ms` HDD lock), `FreeRAM` `2.55-3.01 GB`, 0 crashes/TDRs.

### Boot #28 (Patch v14A) -- 78-Minute Stress Test, `THIN` A/B Rejection & Wave 7 Disassembly
* **Changes:** A/B tested `THIN=1` (`THIN_THREADS=2`) + `VICTORY_RECOMP_SKIP_SAME=1` + `VICTORY_ISA_PROFILE=1` + `VICTORY_AMBIENT=0.85`.
* **Result:** **78 minutes continuous (`4,686 s`)** with 0 crashes/TDRs and **`82.77 GB`** saved by SSD cache (`94.2%`). Confirmed `THIN=1` causes `+70 ms` lock contention on `renderer port 6` on 4C/8T (reverted to `THIN=0`), validated `RECOMP_SKIP_SAME=1` (`1.47%` elided), and disassembled **8 open-world VEH hotspots** (`97,267 exc/s` live; 44.9% in 4 generic Wave 7 patterns). See [BOOT27_28_CPU_AUDIT.md](reports/BOOT27_28_CPU_AUDIT.md).

---

## Boots #21 to #28 & ULTRA V15 Pre-Boot Integration

### Boot #21 (Patch v9) -- Cooperative HDD Validation & `MESH_PACKED` Regression
* Limited HDD concurrent reads to `2`, raised SSD cache to `20 GB`, and tested `VICTORY_MESH_PACKED=1` / `VICTORY_TEX_PACE=1`.
* SSD cache reached `89.4%`, but `VICTORY_MESH_PACKED=1` triggered polygon explosions on Polaris and pipeline compilation stalls; reverted to `MESH_PACKED=0`.

### Boot #22 (Patch v9.1) -- Open-World Boat Gameplay
* Reverted `MESH_PACKED=0` and `TEX_PACE=0`, expanded SSD cache to `32 GB`, and set `FLOOR_GLOSS_FIX=1` + `AMBIENT=0.65`.
* Reached `6-10 FPS` on boat (`15 FPS` lighter scenes) with `0` crashes and `0` TDRs.

### Boot #23 (Patch v10) -- `stream_budget.rs` (`0x24796bc`)
* Patched Series S streaming pool from `3977 MiB -> 3072 MiB` and enabled `HDR_CLAMP=1`.

### Boot #24 (Patch v11) -- Elimination of 10-Second Freezes
* Scoped 10 s pipeline wait strictly to one-time bake shaders (`COMPUTE_WAIT=50 ms`, `SCREEN_WAIT=500 ms`), cutting max frame spikes from `10,182.7 ms -> 330.9 ms`.

### Boot #25 (Patch v12) -- Clean Sky & Reflections
* Enabled `VICTORY_RT_MISS=1` and `VICTORY_NAN_SCRUB=1`, eliminating NaN sky/reflection artifacts (`6.17 avg FPS` across 18.4 minutes).

### Boot #26 (Patch v13) -- Sandy Bridge Native Build (`-C target-cpu=sandybridge`)
* Added native Sandy Bridge target flags, `PORT_DESCRIPTORS=1`, `EMU_INDEXED=1`, `EMU_VS_CULL=1`, `EARLY_DEPTH=1`, and `LUT_SAMPLER_FIX=1`.

### Boot #27 (Patch v13.2) -- `0.0 ms` GPU Wait & 7.5-8.3 FPS Open World
* Kept warm shader keys (0-minute recompile), restored `ScreenProbes` for interiors, set `THIN=0`, `RENDER_SCALE=0.67`, and `SHARPEN=0.45`. Achieved `7.49 avg FPS` (`0.0 ms` GPU wait, `99.5%` SSD cache).

### Boot #28 (Patch v14A) -- 78-Minute Stress Test & Wave 7 Disassembly
* Ran 78 minutes (`4,686 s`, 0 crashes/TDRs, `82.77 GB` saved by SSD cache). Rejected `VICTORY_THIN=1` on 4C/8T (`+70 ms` port 6 lock contention) and mapped 8 open-world VEH hotspots into 4 Wave 7 patterns.

### ULTRA V15 Integration & Fix Patch (Pre-Boot Verification)
* Integrated Wave 7 (`FMA3 [rsp+idx]`, `ShiftMem [rsp]`, `BzhiMem`, `4B tzcnt/lzcnt + jmp`), added `DECODE_CONVERT_OPUS` + `CONVERT_PCM` + `VICTORY_XMA_REFILL=1` for phone-call audio, aligned `main.rs` (`THIN=0`, `24576 MB` SSD cap, `AMBIENT=0.75`, `FLOOR=0.12`), and fixed `write_sites.rs` (16B AVX1 stores) + `wc.rs` (64 KiB WC alignment) + `indirect.rs` (2 dead assignments).
* Verified offline (`0` boots): `31/31` `kapemero-isa` tests, `95/95` `victory-loader` tests, `221/221` `victory-hle` tests, `1/1` `wc::tests`, and `0` missing PE imports on dry-bind.
