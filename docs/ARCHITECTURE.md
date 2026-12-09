# System Architecture - Kapemero-legacy

This document describes the module boundaries, crate dependencies, and runtime data flow of **Kapemero-legacy**.

## High-Level Component Graph

```mermaid
graph TD
    CLI[apps/victory - CLI & --preset kapemero-legacy] --> LOADER[crates/victory-loader]
    CLI --> HLE[crates/victory-hle]
    CLI --> GPU[crates/victory-gpu]
    LOADER --> ISA[crates/kapemero-isa]
    HLE --> HDD[crates/kapemero-hdd]
    HLE --> GPU
    GPU --> SHADER[crates/victory-shader]
    ISA -->|Layer 1 In-Place + Layer 3 W^X Caves + VEH| GUEST[Guest PE Image in Memory]
    HDD -->|C-LOOK + Slab Cache + BLAKE3 SSD Cache| DISK[Mechanical HDD / SSD]
    GPU -->|D3D12 Command Lists + Async Relay| RX580[AMD RX 580 Polaris]
```

## Crate Responsibilities

| Crate | Responsibility | Key Files |
| :--- | :--- | :--- |
| `apps/victory` | Entry point, CLI argument parsing, `--preset kapemero-legacy` environment configuration, and `replay`/`warm` subcommands. | `main.rs`, `replay.rs` |
| `crates/kapemero-isa` | Static binary rewriter (Layer 1 in-place AVX2->AVX1, Layer 3 near code caves) and lock-free VEH fallback for unsupported Zen 2 instructions on Sandy Bridge. | `patcher.rs`, `codecave.rs`, `veh.rs`, `emu.rs` |
| `crates/kapemero-hdd` | DirectStorage I/O optimization for rotational disks: HDD detection, C-LOOK request sorting, 512 KiB slab cache, and persistent BLAKE3 SSD cache. | `slab_cache.rs`, `elevator.rs` |
| `crates/victory-loader` | Maps guest PE images, binds HLE/host imports, invokes `kapemero-isa` before entry, and patches resolution/upscaler sites. | `windows.rs`, `resolution.rs` |
| `crates/victory-hle` | High-level emulation of Xbox OS APIs (DirectStorage, GameInput, threading, memory). | `modules/dstorage` |
| `crates/victory-gpu` | D3D12 translation layer: command recording, descriptor mirroring, card-buffer shadowing, async relay readbacks, no-RT ambient stand-in, and memory residency. | `host.rs`, `shadow.rs`, `ambient.rs`, `safecopy.rs`, `residency.rs` |
| `crates/victory-shader` | Translates console shader bytecode to host DXIL for D3D12 PSO compilation. | `emit/lower.rs` |

## Runtime Execution Flow

1. **Preset Initialization:** `apps/victory/src/main.rs` applies `--preset kapemero-legacy` defaults without overwriting explicit user environment variables.
2. **Image Mapping & ISA Translation:** `victory-loader` maps the guest executable and DLLs, then invokes `kapemero-isa::patcher`. Unsupported instructions are rewritten in-place (Layer 1, 0 ns) or redirected to W^X code caves within +-2 GiB (Layer 3, ~2 ns). Remaining sites (~1.85%) fall back to the lock-free VEH handler.
3. **Asset Streaming:** Guest DirectStorage reads are intercepted by `victory-hle` and routed through `kapemero-hdd` (RAM slab cache -> SSD BLAKE3 cache -> C-LOOK sorted HDD read).
4. **Frame Submission & Async Readback:** `victory-gpu` records D3D12 command lists using AVX1 `safecopy`, mirrors modified descriptor pages, submits to the RX 580 Direct queue, and lands GPU-to-CPU readbacks asynchronously via the Copy/Compute relay queue (`VICTORY_RELAY_COPY`).
