# Contributing to Kapemero-legacy

Contributions focused on legacy CPU compatibility (Sandy Bridge / AVX1), Polaris GPU optimization, 16 GB RAM streaming stability, and reproducible benchmarking are welcome.

## Development Workflow
1. Fork the repository and branch from `feat/kapemero-sandybridge-hdd`.
2. Build and test with the Sandy Bridge target flag:
   ```powershell
   $env:RUSTFLAGS = "-C target-cpu=sandybridge"
   cargo test --release -p kapemero-isa --lib
   cargo check --workspace
   ```
3. Back performance changes with before/after measurements (frametime, CPU/GPU breakdown, RAM/VRAM census).
4. Never commit game executables, `.rpf`/`.ttpf` assets, `.exe`/`.dll` binaries, or raw dumps.