# PC Upgrade

**English** · [Español](README.es.md)

A lightweight, transparent desktop app for Windows 10/11 that helps anyone understand and improve their PC: see what is really using CPU, RAM, disk, GPU and network; find what fills your drives; review startup apps, scheduled tasks and services; and apply safe, reversible optimizations.

> **Status:** early development (planning phase). Nothing to download yet.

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

## License
[GPL-3.0](LICENSE)
