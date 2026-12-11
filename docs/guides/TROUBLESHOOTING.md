# Troubleshooting Guide

Confirmed issues observed on the reference Sandy Bridge + Polaris + 16 GB DDR3 + HDD bench, separated into **verified fixes** and **open/active investigations**.

## Verified Fixes

| Symptom / Error Code | Verified Root Cause | Confirmed Solution |
| :--- | :--- | :--- |
| Crash `0xC000001D` (Illegal Instruction) on startup | Sandy Bridge lacks AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT | Build with `RUSTFLAGS="-C target-cpu=sandybridge"` and run `--preset kapemero-legacy` (`kapemero-isa` enabled). |
| Crash `0xC0000094` (Integer Divide by Zero) at 720p | Title FSR4 upscaler miscalculates dispatch dimensions at 1280x720 | Keep `VICTORY_UPSCALER=6` (already set in preset). |
| Polygon explosion & heartbeat deadlock on RX 580 | `VICTORY_MESH_PACKED=1` overflows emulated mesh buffers on Polaris | Keep `VICTORY_MESH_PACKED=0` (fixed in Patch v9.1+). |
| 10 s window freeze ("Not Responding") during gameplay | New compute pipelines shared the 10 s `lasting_wait_budget` | Fixed in Patch v11: `Pending::is_critical_bake()` keeps 10 s while ordinary compute uses `VICTORY_LASTING_COMPUTE_WAIT_MS=50`. |
| 16M+ unmapped texture polls & 14-31 ms heap buffer spikes | `VICTORY_TEXTURE_LOOK_MS=50` polled unmapped slots every frame | Removed in Patch v11 (unmapped polls dropped 30x to 522k). |
| 100-150 ms `copying back` stall per frame | Readbacks serialized behind 5,000+ draws on the Direct Queue | Keep `VICTORY_RELAY_COPY=1` + `VICTORY_CARD_BUFFERS_MIN_KB=64`. |
| `victory.exe warm --used <dir>` fails with unexpected argument | `warm --used` reads cached pipelines without a positional path | Run `.\target\release\victory.exe warm --used` with no path argument. |

## Open / Active Issues
- **Dark patches on character faces & bright sky artifacts:** Under investigation for Patch v12 (`VICTORY_PAGE_WRITES` DirectStorage sync + `ambient.rs` Air pass NaN/negative scrub).
- **Open-world VEH hotspots (Boot #20):** Four city/combat instructions (`tzcnt+jmp`, `bzhi[mem]`, `vcvtps2ph[mem]`, `vfmadd213ss[rsp+idx]`) are queued for `kapemero-isa` Wave 7.

## Verified Regressions & Open Issues (Boots #21-#28)
* **AMD `DxCache` resets / 25-min shader recompile:** Never run `victory.exe` or `warm` as Administrator. Elevated Windows sessions isolate AMD's shader cache.
* **Pitch-black interiors & boat (`Boot #26`):** Do **not** skip `ScreenProbes` (`sptrace`, `spfilter`, `spinject`, `probegather`); `ambient.rs` relies on them for indoor bounce lighting.
* **Sky/surface fragments (`Boot #26`):** Keep `VICTORY_SKIP_CLEAR=0`.
* **Severe CPU stall on 4C/8T (`Boot #26` & `Boot #28`):** Keep `VICTORY_THIN=0` on 4-core Sandy Bridge CPUs (`THIN=1` caused `71.7 ms` lock contention on `renderer port 6` and 7x worse `Heap Buffers`).
* **Polygon explosion + heartbeat deadlock on RX 580 (`Boot #21`):** Keep `VICTORY_MESH_PACKED=0`; use `VICTORY_EMU_INDEXED=1` + `VICTORY_EMU_VS_CULL=1` instead.
* **Muted phone-call softlock (Hamlet Penitentiary call, `Boot #28`):** Under investigation; use a post-prologue save or reload checkpoint if dialogue audio stalls during low-FPS interiors.
* **Black diffuse mask on character faces (Open -- Pillar 5):** Persists after `LUT_SAMPLER_FIX=1`; queued for GPU-written skin-bake protection (`VICTORY_KEEP_GPU_WRITTEN`).

## Verified Regressions, False Positives & Open Issues (Through ULTRA V15)
* **AMD `DxCache` resets / 25-min shader recompile:** Always run from a normal (non-Admin) PowerShell session.
* **Pitch-black interiors (`Boot #26`):** Keep `ScreenProbes` enabled; do not skip `sptrace`, `spfilter`, `spinject`, or `probegather`.
* **Sky/surface fragments (`Boot #26`):** Keep `VICTORY_SKIP_CLEAR=0`.
* **Severe CPU stall on 4C/8T (`Boot #26` & `Boot #28`):** Keep `VICTORY_THIN=0` on 4-core Sandy Bridge CPUs.
* **Muted phone-call audio (`apu.rs`):** Fixed in ULTRA V15 via `DECODE_CONVERT_OPUS` + `CONVERT_PCM` resampling and `VICTORY_XMA_REFILL=1`.
* **Known test-suite environment/driver items (not runtime bugs):** `victory-shader` SM 6.6 execution tests require SM 6.6 hardware/WARP beyond Win10 inbox `d3d10warp.dll` (`SM 0x62`) and RX 580 (`SM 0x65`); `pipeline\host.rs` depth-bounds test lacks Agility SDK export in test binary; `descriptor\host.rs` `views_are_made_beside_the_heap_and_copied_in` compares AMD driver heap-header pointers (`VICTORY_VIEW_COPY=0` passes).
