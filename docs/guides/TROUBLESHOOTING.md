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
