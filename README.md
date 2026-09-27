# APK:plugin:DESKTOP_MONITOR

Host telemetry — CPU, RAM, disks, network, temperatures, uptime — one container.

| | |
|---|---|
| **Recipe** | `Docker/docker-compose.yml` — no Dockerfile: it runs `apk-desktop-monitor` from the shared `apk-plugins:local` image built by `APK:discovery` |
| **Source** | `SRC/` (this repository — https://github.com/LikeDotAudio/APK.plugin.monitor.DESKTOP_MONITOR.git) — Rust crate `apkaudio-desktop-monitor`, a member of the `discovery/SRC` workspace |
| **Profile** | none — every node |
| **Talks to** | the broker; the host's `/proc`, `/sys` and network namespace |

## Topics

| Topic | What | Retained |
|---|---|---|
| `APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/<host>/telemetry` | one sample, every `interval` s | no |
| `…/<host>/status` | `online` on connect; `offline` + `graceful_shutdown` on SIGTERM/SIGINT; `offline` + `connection_lost` as the Will | yes |
| `…/<host>/control` | `{"command":"refresh"}` / `"ping"` publish now; `{"command":"set_interval","value":n}` | — |

Plus what every runner plugin has under `APK.audio/System/Protocols/desktop_monitor/…` and `…/desktop_monitor/incoming/{state,telemetry,api}`.

The telemetry document keeps the Python probe's keys (`cpu.load_avg.15m`, `memory.percent`, `storage.partitions`, …) because the multiviewer and the NMOS bridge key into them. `os.python_version` is gone — there is no Python.

## Config

Everything is in `SRC/config.ini` under `[desktop_monitor]` — interval, topic base and path, which sections to publish (`metrics`), which filesystem types to size (`filesystems`), which interfaces to leave out (`exclude_interfaces`). The code has no defaults: a missing key stops the agent with the key named. `APK_PLUGIN_CONFIG=<file>` lays a file over it.

## History

Was the `desktop-monitor` roster entry in `APK:BareMetal/SRC/agents.json`, and a second writer beside the orchestrator's `sys_monitor.rs` on the same topics; that module is deleted. Moved into its own container by PLAN-3316.01 (steps 7 and 8) as `linux_desktop_monitor.py` on `apk-plugins-python:local`; ported to Rust on the runner, reading `/proc` and `/sys` directly in place of psutil.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*
