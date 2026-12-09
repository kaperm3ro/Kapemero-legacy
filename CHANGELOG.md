# Changelog

All notable changes to **Kapemero-legacy** are documented here.
This project is **experimental (pre-1.0)**.

## [Unreleased]
- Preparing Patch v9 (cooperative HDD + 20 GB SSD cache + paced texture uploads + `VICTORY_MESH_PACKED=1`) for Boot #21 validation.
- Queued `kapemero-isa` Wave 7 for 4 open-world/combat VEH hotspots discovered in Boot #20.

## [v0.4.6-pilar4-boot20-audit] - 2026-12-09
### Added
- Boot #20 open-world transition autopsy, raw CSV entries (`docs/benchmarks/raw-data/benchmarks.csv`), and `docs/guides/TROUBLESHOOTING.md`.
- GitHub Actions CI workflow (`.github/workflows/ci.yml`), `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, and Issue/PR templates.
### Findings
- Confirmed 0 crashes / 0 TDRs through open-world transition with 10-14.4 FPS in lighter scenes.
- Documented negative regression from aggressive 16 GB staging caps (`RESIDENCY=1` + `STAGING_RAM_RESERVE_MB=2048` + `WINDOW_CAP_MB=256`) and 8 concurrent HDD readers.
- Pre-warmed 477 newly discovered city pipelines offline via `victory warm --used` (26 s).

## [v0.4.5-pilar4-7fps-milestone] - 2026-12-09
### Added
- `kapemero-isa` v5-v6 (30/30 silicon tests, 98.15% native coverage, 0 ns in-place `vpmaskmovd/q`).
- Async GPU readback queue (`VICTORY_RELAY_COPY`) and `VICTORY_CARD_BUFFERS_MIN_KB=64` (copy-back reduced from 125-145 ms to 4.4-5.3 ms; CPU snapshots to 0 MB).
- Reached 5.6-7.0 FPS in dense interior scenes.