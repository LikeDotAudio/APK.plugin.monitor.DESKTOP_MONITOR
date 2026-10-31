# 🔍 Architecture audit — PLUGIN.DESKTOP_MONITOR (2026-10-30)

Audited against the APK.audio multi-repo architecture standard: coupling, boundaries, duplication, contracts.
← [Audits](INDEX.md) · Improvements: [🛣Roadmap/IMPROVEMENTS.md](../%F0%9F%9B%A3Roadmap/IMPROVEMENTS.md)

## Bounded context
It publishes host telemetry for a workstation (CPU, memory, swap, disks, network, temperatures, uptime, processes), read straight from `/proc` and `/sys`, on the bus, with a control topic. Rust crate `apkaudio-desktop-monitor`, about 1.8k lines, 23 tracked files.
**What I sampled:** every file in `SRC/` (`lib.rs`, `host.rs`, `procfs.rs`, `telemetry.rs`, `self_test.rs`, the bin, `config.ini`, `Cargo.toml`), plus `Docker/docker-compose.yml` and `.github/workflows/ci.yml`.

## Context map
| Talks to | How (topic / endpoint / file / import) | Relationship |
|---|---|---|
| APK.plugin.SDK (`apk-plugin-runner`, `apkaudio-contracts`) | git tag `sdk-v0.5`; `broker_auth::credentials()` | Conformist to Published Language |
| DISCOVERY.Engine | compose `extends:` `plugin-base.yml` (`plugin-host`), shared image, `include:`d under profile `desktop` | Customer |
| Host kernel | `/proc`, `/sys`, `/host` bind read-only, `pid: host`; libc `statvfs`/`getifaddrs`/`uname` | Anti-Corruption Layer (`procfs.rs`, `host.rs`) |
| Bus consumers (multiviewer, NMOS bridge, `contracts/topics.rs` `MonitorProbes`) | `APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/{hostname}/{telemetry,status,control}` | Published Language |

## Scorecard
| Category | Score (0–3) | Finding |
|---|---|---|
| Coupling & Cohesion | 3 | Clean SDK-tag dependencies; the `plugin-base.yml` extend and included volumes are the house pattern. |
| Boundary Integrity | 3 | Kernel access isolated in `procfs.rs`, `host.rs`, `identity.rs`; `telemetry.rs` assembles the document; identity by machine-id/MAC in every document. |
| Duplication Control | 3 | Address from the contract's `MonitorProbes` target; session from the runner's `Session`. |
| Testing & Contracts | 3 | 35 tests incl. both documents' fixed key sets from `vectors/probe_documents.json`, the file consumers can test against. |
| Change management | 3 | Both documents carry `v`; the Python probe's address and keys kept for its consumers. |
Score key: 3 meets the standard · 2 minor gaps · 1 significant gaps · 0 absent / violated.

## Findings
1. **Good: config is the only source of tunables.** Every key in `SRC/config.ini` is read by `Settings::from_ini` with no code default, and a missing key refuses to start and names the key. `APK_PLUGIN_CONFIG` overlays the file.
2. **Good: liveness is honest.** The probe's own Will is the retained `status` document with reason `connection_lost`. SIGTERM publishes `graceful_shutdown`, and the loop calls the runner's `tick()` at least every `tick_s`.
3. **Good: least privilege for what it measures.** No capabilities, read-only root, `/` bound read-only at `/host` with `create_host_path: false`.

Delivered items are recorded in [🌍Publishing/DELIVERY.md](../%F0%9F%8C%8DPublishing/DELIVERY.md).
