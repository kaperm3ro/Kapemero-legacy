# Project Roadmap - Kapemero-legacy (The 5 Pillars)

This document explains how **Kapemero-legacy** is engineered from the ground up, written so both **non-technical readers** and **systems engineers** can follow every stage.

---

## How It Works (Plain English Overview)

Running a 2026 console game on a 2011 PC is like trying to play a 4K Blu-ray disc on an old DVD player. Four different parts of the computer speak newer languages or move data much faster than legacy hardware can handle. Instead of hacking randomly, we split the project into **5 sequential pillars**, proving each one with real measurements before moving to the next.

---

## Pillar 1: Teaching a 2011 CPU to Speak Modern Instructions (`kapemero-isa`)
- **Status:** Completed (100% - 30/30 silicon unit tests passing)
- **In plain English:** Modern games use CPU shortcuts (like AVX2, FMA3, F16C, and MOVBE) that did not exist in 2011. Whenever the i7-2600 sees one of these instructions, Windows immediately crashes the game. We built an automatic translator that rewrites **98.15%** of those instructions into native 2011 instructions *before* the game even starts running, plus a fast safety net (VEH) for the remaining 1.85%.
- **Technical deliverables:**
  - Layer 1 same-length in-place AVX2 -> AVX1 rewriter (0 ns overhead, including `vpmaskmovd/q`).
  - Layer 3 W^X near code caves (~2 ns) covering BMI1/2, FMA3 (reg/mem/rsp/rip), F16C, AVX2 256-bit math, broadcasts, permutes, variable shifts, MOVBE, and branch-safe 4-byte `lzcnt/tzcnt` fusion.
  - Lock-free VEH fallback (`unhandled=0`) and 100% AVX1 `safecopy.rs`.

## Pillar 2: Making a Mechanical Hard Drive Act Like an SSD (`kapemero-hdd`)
- **Status:** Completed (100%)
- **In plain English:** Modern games request dozens of files at the exact same time, which makes a spinning hard drive needle jump back and forth until the game freezes. We built a smart traffic controller that sorts disk reads in physical order (like an elevator stopping floor by floor) and saves frequently used chunks into a fast SSD cache.
- **Technical deliverables:**
  - Automatic rotational HDD detection and C-LOOK elevator scheduling.
  - 512 KiB singleflight slab cache (128 MB RAM) and persistent 12 GB BLAKE3 SSD cache (up to 211 MB/s warm boot).

## Pillar 3: Stabilizing 3D Graphics on AMD Polaris (RX 580 8 GB)
- **Status:** Completed (100%)
- **In plain English:** The RX 580 has no Ray Tracing hardware and no Mesh Shaders. Early boots crashed on upscaler math, froze for 10+ seconds compiling shaders, or ran out of video memory. We configured a stable 720p pipeline, pre-warmed the shader cache, and cut VRAM usage by ~4.8 GB so the GPU runs for hours without crashing.
- **Technical deliverables:**
  - Native `1280x720` output, `VICTORY_UPSCALER=6` (eliminating `0xC0000094`), and `VICTORY_TEXTURE_DROP_MIPS=1`.
  - Offline shader warming (`victory warm --used`), zero TDRs, and unified `--preset kapemero-legacy` CLI flag.

## Pillar 4: Pushing Real 3D Performance Toward 10+ Stable FPS
- **Status:** Active (Final Stretch - currently 5.6-7.0 FPS in dense 3D scenes)
- **In plain English:** Once the game was stable, we systematically hunted down every millisecond wasted per frame. First we cut CPU overhead by 60% and slashed GPU-to-CPU copy-back time from ~150 ms down to 5 ms. Now the CPU is fast enough for ~18-20 FPS, and our final push in Pillar 4 is trimming the remaining GPU workload on the RX 580 (lighting passes, render scale, and heavy shaders) without ruining visual clarity.
- **Technical deliverables:**
  - Release ThinLTO build, `VICTORY_RELAY_COPY` async readbacks, `VICTORY_CARD_BUFFERS_MIN_KB=64` (eliminating PCIe 2.0 buffer thrashing).
  - Ongoing: low-cost no-RT lighting (`constant` vs `estimate`), `VICTORY_RESIDENCY=1` for 16 GB DDR3, and single-frame GPU shader profiling via `victory replay`.

## Pillar 5: Visual Polish, Packaging & Community Release
- **Status:** Planned (Starts after Pillar 4 FPS target is locked)
- **In plain English:** Once performance is finalized, we will polish remaining visual glitches (such as black NaN patches on character faces under no-RT lighting), package clean binaries and presets, and publish a complete user guide so anyone with legacy hardware can reproduce our results.
