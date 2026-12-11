# ULTRA V15 Complete Technical Audit & Remediation Report

**Date:** 2026-12-10
**Baseline Commit:** `7e26c72` (`v0.4.8-pilar4-boot28-audit`)

## 1. Root Causes & Code Fixes Integrated

* **`crates\kapemero-isa\src\codecave.rs` & `patcher.rs` (Wave 7):**
  * `extract_fma_mem` previously rejected `RSP` memory operands when `index != Register::None`, blocking `vfmadd213ss [rsp+rcx+60h]` (`+0x2e6b8e8`). Added `extract_safe_or_rsp_mem` with stack-adjustment bounds checks so `Fma3`, `ShiftMem`, and `BzhiMem` adjust `[rsp+...]` offsets accurately across `push` slots.
  * Added `LowerKind::BzhiMem` classifier and aliasing-safe emitter (`dst == idx`, `dst == mem.index`, `dst == rcx`) to cover `bzhi` from memory operands.
  * Added branch-safe fusion in `patcher.rs` (`simulate_pe` and `patch_mapped_image`) for 4-byte `tzcnt`/`lzcnt` followed by unconditional `jmp` (`rel8`/`rel32`), targeting the `near_branch_target()` while recording branch targets.
  * Result: `31/31` silicon tests pass on i7-2600; on the main PE dry-bind (`victory-image-b99f876b74d4a77f.dll`), `cave_lowered` increased from `328,976 -> 329,308` (`+332`), `remaining_veh` dropped from `7,400 -> 7,072` (`-328`), and `silent_trapped` dropped from `75 -> 71` (`-4`).
* **`crates\victory-hle\src\modules\apu.rs` & `apps\victory\src\main.rs` (Phone-Call Audio & Preset Alignment):**
  * `apu.rs` previously returned `E_NOTIMPL` for any `input.process != DECODE_OPUS` (1), muting phone-call/resampler connections. Added `DECODE_CONVERT_OPUS` (2) and `CONVERT_PCM` (3) with pitch ramping (`start_pitch`, `target_pitch`, `pitch_ramp`), linear sample interpolation, and interleaved/deinterleaved output (`2/2` APU tests pass).
  * Updated `apply_preset(Preset::KapemeroLegacy)` in `main.rs` to keep `VICTORY_THIN="0"`, set `VICTORY_BCPACK_CACHE_MB="24576"` (24 GB cap for a 120 GB SSD target), set `VICTORY_AMBIENT="0.75"` and `VICTORY_AMBIENT_FLOOR="0.12"`, and enable `VICTORY_XMA_REFILL="1"` without altering shader cache keys.
* **`crates\victory-loader\src\write_sites.rs` (Genuine Defect Fixed):**
  * Removed a redundant `is_x86_feature_detected!("avx2")` guard at `L116` that blocked 16-byte AVX1 vector stores on Sandy Bridge (while keeping the 32-byte AVX2 check at `L125` and updating the test expectation accordingly). `victory-loader` now passes `95/95` tests (up from `94/95`).
* **`crates\victory-gpu\src\wc.rs` (Genuine Defect Fixed):**
  * `skip_compare_span` aligned 64 KiB pieces against global addresses instead of `copy_start`-relative offsets, causing `Some(65280)` instead of `Some(65536)` on unaligned WC copies. Fixed relative alignment; `wc::tests` now passes `1/1`.
* **`crates\victory-gpu\src\indirect.rs` (Dead Assignments Removed):**
  * Removed two unread assignments (`seen_raw[seen_n] = raw; seen_n += 1;`) in the final `budget_res` deduplication block, reducing `victory-gpu` compiler warnings from `11` to `9` (`lib`) while keeping deduplication intact.

## 2. Triage of Remaining Test Failures & Warnings (Not Artificially Suppressed)

* **`victory-shader` (37 SM 6.6 execution failures; 291 passed):** Environment/hardware limit. RX 580 hardware supports up to SM `0x65` (6.5) and Windows 10 inbox `d3d10warp.dll` (`10.0.19041.3636`) supports up to SM `0x62` (6.2), whereas those 37 tests require SM 6.6 device execution.
* **`crates\victory-gpu\src\pipeline\host.rs:2172` (`HRESULT 0x80070057`):** Test-harness environment limit. Standalone test binaries do not export `D3D12SDKVersion=620` to load `target\release\D3D12\D3D12Core.dll` (`1.620.2`), falling back to Win10 inbox `D3D12Core.dll` (`10.0.19041.3758`). Production `victory.exe` exports Agility SDK symbols (`apps/victory/src/agility.rs`).
* **`crates\victory-gpu\src\descriptor\host.rs:7983` (`views_are_made_beside_the_heap_and_copied_in`):** Known AMD Radeon descriptor-header pointer difference in raw 32-byte view comparison; payload bytes `16..32` match and `VICTORY_VIEW_COPY=0` passes.
* **9 `dead_code` warnings in `crates\victory-gpu\src`:** Feature-gated or opt-in helpers (`--features diagnostics`, `VICTORY_MESH_PACKED`, etc.); preserved untouched to avoid breaking other build profiles.

## 3. Translation & Storage Audit Summary

* **Translation (`rx580\modmenu\Strings.cs`):** Audited across 1,155 lines with `0` encoding/mojibake hits and `0` runtime overhead on `victory.exe`.
* **120 GB SSD Storage Plan:** Cap `VICTORY_BCPACK_CACHE_MB=24576` (24 GB) on `C:` alongside fixed `pagefile.sys` and shader caches, keeping cold `.rpf` archives on mechanical HDD `E:`.
