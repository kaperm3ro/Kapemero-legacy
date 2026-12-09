# Troubleshooting Guide

Confirmed issues observed on the reference Sandy Bridge + Polaris + 16 GB DDR3 + HDD bench, separated into **verified fixes** and **open/active investigations**.

## Verified Fixes

| Symptom / Error Code | Verified Root Cause | Confirmed Solution |
| :--- | :--- | :--- |
| Crash `0xC000001D` (Illegal Instruction) on startup | Sandy Bridge lacks AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT | Build with `RUSTFLAGS="-C target-cpu=sandybridge"` and run `--preset kapemero-legacy` (`kapemero-isa` enabled). |
| Crash `0xC0000094` (Integer Divide by Zero) at 720p | Title FSR4 upscaler miscalculates dispatch dimensions at 1280x720 | Keep `VICTORY_UPSCALER=6` (already set in preset). |
| 100-150 ms `copying back` stall per frame | Readbacks serialized behind 5,000+ draws on the Direct Queue | Enable `VICTORY_RELAY_COPY=1` (Copy Queue) or `=2` (Async Compute) + `VICTORY_CARD_BUFFERS_MIN_KB=64`. |
| 0.4-2.5 FPS freezes when entering new city areas | Uncached shaders compiling live (up to 3.1 s per PSO on Polaris) | Run `victory.exe warm --used` offline after exploring new areas (477 city pipelines pre-warmed in 26 s). |
| Gray/untextured cars and objects + >10 GB SSD swap | `VICTORY_RESIDENCY=1` + `VICTORY_STAGING_RAM_RESERVE_MB=2048` shrinks staging pool to 128 MB on 16 GB systems | Disable hard staging reserve on 16 GB; use `VICTORY_TEX_PACE=1`, `VICTORY_WINDOW_CAP_MB=512`, and `VICTORY_DSTORAGE_FILE_READS=2`. |
| Bright white/blue glowing eyes & washed-out outdoors | `VICTORY_FLOOR_GLOSS_FIX=0` and `VICTORY_AMBIENT=constant:0.18` | Keep `VICTORY_FLOOR_GLOSS_FIX=1` and dynamic Estimate ambient (`VICTORY_AMBIENT=0.65`). |

## Open / Active Issues
- **Black patches on character faces:** Suspected NaN propagation through temporal blur/SSS under Polaris no-RT shaders. Scheduled for targeted shader NaN sanitization in Pillar 5.
- **Open-world VEH hotspots (Boot #20):** Four newly exposed city/combat instructions (`tzcnt+jmp`, `bzhi[mem]`, `vcvtps2ph[mem]`, `vfmadd213ss[rsp+idx]`) currently fall back to VEH and are queued for `kapemero-isa` Wave 7.
