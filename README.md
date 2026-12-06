# PC Upgrade

**English** · [Español](README.es.md)

A lightweight, transparent desktop app for Windows 10/11 that helps anyone understand and improve their PC: see what is really using CPU, RAM, disk, GPU and network; find what fills your drives; review startup apps, scheduled tasks and services; and apply safe, reversible optimizations.

> **Status:** early development (app skeleton: read-only summary, navigation, ES/EN, light/dark theme). Nothing to download yet.

## Principles
- **Read-only by default.** Nothing changes until you have seen a preview and confirmed it.
- **Reversible.** Every change is logged and can be undone; a restore point is created before system changes.
- **Honest.** No "RAM cleaners", no scare tactics: every recommendation explains its impact and risk.
- **Asks for admin only when needed**, once per run.
- **Private.** No telemetry, no network access at all.
- **Fast and small.** A single portable `.exe` written in Rust.

## Planned features
- Live resource monitor with per-app grouping and bottleneck detection.
- Disk space analyzer (drives or folders) with cleanup *suggestions* and HDD/SSD/NVMe detection.
- Startup apps, scheduled tasks, services and processes, with plain-language explanations and risk levels.
- Optimization profiles: Conservative, Balanced, Aggressive/Gaming.
- Spanish and English UI.

## Building from source
Requires Windows 10/11 and Rust (the exact version is pinned in `rust-toolchain.toml`; `rustup` installs it automatically).

```powershell
cargo run --release -p pc_upgrade            # read-only build: cannot modify the system
cargo run --release -p pc_upgrade -- --demo  # simulated data instead of this PC
./scripts/verify.ps1                         # fmt + clippy + tests, as in CI
```

## License
[GPL-3.0](LICENSE)
