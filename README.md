# APK:plugin:DESKTOP_MONITOR

Host telemetry — CPU, RAM, disks, network, temperatures, uptime — one container.

| | |
|---|---|
| **Recipe** | `Docker/docker-compose.yml` — no Dockerfile: it runs a script from the shared `plugins-python` image built by `APK:plugins:Build` |
| **Source** | `SRC/` (this repository — https://github.com/LikeDotAudio/APK.plugin.monitor.DESKTOP_MONITOR.git) — script `SRC/linux_desktop_monitor.py`; the plugin image copies `SRC/` in |
| **Profile** | none — every node |
| **Talks to** | the broker; the host's `/proc` and network namespace |

Was the `desktop-monitor` roster entry in `APK:BareMetal/SRC/agents.json`, and a second writer beside the orchestrator's `sys_monitor.rs` on the same topics; that module is deleted. Runs on `apk-plugins-python:local`. Moved into its own container by PLAN-3316.01 (steps 7 and 8).

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*
