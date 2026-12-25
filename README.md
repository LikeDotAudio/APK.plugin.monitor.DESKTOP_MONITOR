# APK:plugin:DESKTOP_MONITOR

**Documentation:** [Manual](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/MANUAL.md) · [Contracts](Documentation/%F0%9F%A4%9DStandards%20and%20Protocols/CONTRACTS.md) · [Character](Documentation/%F0%9F%8F%9BPhilosophy/CHARACTER.md) · [Development ideas](Documentation/%F0%9F%92%A1Notes%20and%20Ideas/DEVELOPMENT-IDEAS.md)

Host telemetry — CPU, RAM, disks, network, temperatures, uptime — one container.

| | |
|---|---|
| **Recipe** | `Docker/docker-compose.yml` — no Dockerfile: it `extends:` the `plugin-host` service in `PODS/POD.THICK/DISCOVERY.Engine/Docker/plugin-base.yml` and runs `apk-desktop-monitor` from the shared `apk-plugins:local` image (target `plugins` of `DISCOVERY.Engine/Docker/Dockerfile`) |
| **Container** | `Plugin-DESKTOP_MONITOR`, compose project `apk-audio`, `network_mode: host`, `pid: host`, no capabilities, read-only root |
| **Source** | `SRC/` (this repository — https://github.com/LikeDotAudio/APK.plugin.monitor.DESKTOP_MONITOR.git) — Rust crate `apkaudio-desktop-monitor`, a member of the `DISCOVERY.Engine/SRC` workspace |
| **Profile** | `desktop` — only a node that declares the desktop role (a workstation with a screen), since PLAN-3410.01 |
| **Talks to** | the broker (two sessions: the runner's and the probe's own); `/proc` and `/sys` (host PID namespace), the host's `/` read-only at `/host` |
| **Module token** | `desktop_monitor` |

**Wiki:** [Documentation/README.md](Documentation/README.md) — principles (with the code that keeps each), architecture, delivery.

## This machine's sound cards and screens

`src/session.rs` presents each sound card and screen as a device on the bus, with its own panel in
Device Consoles: `…/Protocols/desktop_monitor/Device/{Sound|Screen}/{key}/{field}`, retained, and
`…/Control/{Verb}` to change it (`Volume`, `Mute`, `Default`; `Higher`, `Lower`, `Keep`, `Back`).

It launches nothing. It reads the desktop session through this container's read-only `/host`
(`pulse/native`, `.X11-unix`, the session's Xauthority) using `pactl` and `xrandr --current` from the
plugin image. With no session the devices say so. Every change is read back and `result` says old →
new. A new resolution undoes itself after `screen_keep_s` unless someone presses KEEP. Volume never
goes above 100%. A device's `usable` leaf, `{ok, label, why, at}`, is what the panel's haze reads.

## What runs

`src/bin/apk-desktop-monitor.rs` is one line:
`apk_plugin_runner::main!(token = "desktop_monitor", …, run = [run_agent])`.
`run_agent` (`src/lib.rs`) opens its **own** broker session, because its Will
(the status document, reason `connection_lost`) says something the runner's
Will (`incoming/state = unavailable`) cannot: which host stopped reporting, and
whether it left on purpose. It samples every `interval` seconds and calls the
runner's `tick()` at least every `tick_s`, so a hung loop is caught by the
runner's stall watchdog. SIGTERM / SIGINT publish a `graceful_shutdown` status
before exit.

| File | Owns |
|---|---|
| `src/lib.rs` | `Settings::from_ini`, the session, status and control |
| `src/telemetry.rs` | the sample document, section by section |
| `src/host.rs` | the reads: `/proc/stat`, `meminfo`, `loadavg`, `net/dev`, `diskstats`, `filesystems`, `1/mounts` (with `APK_HOST_ROOT`) or `self/mounts`, `cpuinfo`, `/sys/class/hwmon`, `/sys/class/thermal`, cpufreq; `statvfs`, `getifaddrs`, `uname` |
| `src/procfs.rs` | pure parsers for those files, unit-tested |
| `src/self_test.rs` | the self test |

**What the container can see.** Everything it publishes is a host fact. CPU,
memory, load, network, disk I/O and temperatures are host-wide (the kernel does
not namespace them, and `network_mode: host` shares the host's interfaces and
hostname). The two that are namespaced are opened to the host by the compose
file: `pid: host`, so `processes.total_count` counts the host's PIDs, and the
host's `/` bound read-only at `/host` with `APK_HOST_ROOT=/host`, so
`storage.partitions` lists the host's mount table (`/proc/1/mounts`, the host's
init) and sizes each one by `statvfs` through `/host`. Run outside that compose
file (no `APK_HOST_ROOT`), partitions fall back to `/proc/self/mounts`.

## Topics

| Topic | What | Retained |
|---|---|---|
| `APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/<host>/telemetry` | one sample, every `interval` s | no |
| `…/<host>/status` | `online` on connect; `offline` + `graceful_shutdown` on SIGTERM/SIGINT; `offline` + `connection_lost` as the Will | yes |
| `…/<host>/control` (subscribed) | `{"command":"refresh"}` / `"ping"` (or `"action"`) publish now; `{"command":"set_interval","value":n}`, never below `min_interval` | — |

`<host>` is `/proc/sys/kernel/hostname`; the address is
`APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}`, built by
`apkaudio_contracts::topics::baremetal_stream` (`telemetry`, `control`) and
`topics::baremetal` (`status`) — the target `MonitorProbes` is the contract's
(`TARGET`), only `probe_kind` (`LinuxDesktop`) is config, validated when it loads.
The hostname is the ADDRESS; the IDENTITY is in both documents: `machine_id`
(`/etc/machine-id`, through `/host`) and `mac` (the default-route interface) —
`src/identity.rs`. Plus what every runner
plugin has under `APK.audio/System/Protocols/desktop_monitor/…` — `config`,
`status`, `host`, `incoming/{state,telemetry,api}`, `outgoing/selftest`.

The telemetry document keeps the Python probe's keys (`cpu.load_avg.15m`, `memory.percent`, `storage.partitions`, …) because the multiviewer and the NMOS bridge key into them, plus `v` (document version, 1), `machine_id` and `mac`. The exact key set of both documents is `SRC/vectors/probe_documents.json`, held by tests — consumers can test against the same file. `os.python_version` is gone — there is no Python.

### The PI/{host} tree (DATA.PI)

The first publisher of DATA.PI's `APK.audio/System/BareMetal/PI/{host}` tree, in
the four domains that hold on any Linux host. Seven modules, sampled every
`interval`, each a RETAINED `BareMetalTelemetry` row table (`[{node, key, value,
unit?, last_seen}]`), `{host}` = the hostname. A table is looked at every
`pi_interval_s` (30; 0 = the whole tree off) and published ONLY when one of its
values moved beyond the noise rule (`noise_relative`, `noise_absolute`; the
`clock_keys` never count) — or when it has not been said for `restate_s` (240,
inside the readers' five-minute trust window):

| Topic under `PI/{host}/` | Rows |
|---|---|
| `identity/device_manifest` | hostname, machine_id, mac, model, os.*, probe, probe_version |
| `host` | uptime, load.1m/5m/15m, cpu.cores, memory.used, swap.used, processes |
| `host/filesystem_layout` | `<mount>.fstype`, `.size` (GB), `.used` (%) |
| `time` | utc, synchronised, max_error / est_error (µs, `adjtimex`) |
| `network/interfaces_and_vlans` | `<if>.state`, `.mac`, `.mtu`, `.speed`, `.ipv4` |
| `network/bandwidth_monitor` | `<if>.rx` / `.tx` (B/s) |
| `network/dns_resolver` | `nameserver.N`, `search.N` |

**`PI/{host}/timeline`** — "status of time is more valuable than status now"
(owner, 2026-11-06). RETAINED, the contract's `BareMetalTimeline`
(`contracts/src/baremetal-timeline.ts`): ONE post every `post_every_s` (30)
holding the last `window_s` (60) of all seven tables — the first sample of the
window as `baseline[table][key] = {value, unit?}`, then `deltas: [{t, table, key,
value}]` only where a value changed beyond the noise rule. Consecutive posts
overlap by 30 s, so a reader that misses one loses nothing. `src/timeline.rs`.

THE SESSION never takes a packet over `max_packet_bytes` (1 MiB) and nothing is
handed to it while it is down. rumqttc's default ceiling is 10 KiB, and an
over-size publish kills the session instead of failing; with 78 interfaces the
interfaces table was ~37 KB, and every reconnect replayed rumqttc's queue —
the 2026-11-06 storm: 224 000 reconnects, ~10 stale tables/s on `PI/APK-Shop/#`
and 6.4 GB RSS of queued requests.

Only topics the reader accepts are published: each is minted by the contract and
bound by `apkaudio-ocabin` (DATA.ESP32, tag `esp32-v0.2.0`) to its manifest in
`SRC/pi-tree/` — DATA.PI's PI.json + IDENTITY/HOST/TIME/NETWORK, vendored by
`SRC/pi-tree/sync.py` because the plugin image copies no DATA.PI tree — and that
manifest must name this plugin in `implemented_by` (`src/pi.rs`, `served`).

## Config

Everything is in `SRC/config.ini` under `[desktop_monitor]` — `name`,
`interval`, `min_interval`, `probe_kind`,
`keep_alive`, `qos`, `tick_s`, `shutdown_grace_s`, `pi_interval_s`, `restate_s`,
`window_s`, `post_every_s`, `noise_relative`, `noise_absolute`, `noise_by_unit`, `clock_keys`,
`max_packet_bytes`, which sections to publish
(`metrics`: `os, cpu, memory, swap, storage, network, processes`), which
filesystem types to size (`filesystems`), which interfaces to leave out
(`exclude_interfaces`, exact names or `prefix*`). The code has no defaults: a
missing key stops the agent with the key named. The file is compiled in;
`APK_PLUGIN_CONFIG=<file>` lays a file over it, key by key.

Environment (from `plugin-base.yml`): `MQTT_HOST` (`APK_BAREMETAL_MQTT_HOST`,
default `127.0.0.1`), `MQTT_PORT` (default `1883`), `APK_MQTT_USERNAME`,
`APK_MQTT_PASSWORD`; `APK_PLUGIN_STALL_SECS` (runner, default 120) bounds `tick_s`.

## Build, run, test

```sh
cd PODS/POD.THICK/DISCOVERY.Engine/SRC && cargo test -p apkaudio-desktop-monitor
COMPOSE_PROFILES=desktop docker compose -f 'PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR/Docker/docker-compose.yml' up -d --build
```

The self test (`src/self_test.rs`, module `desktop_monitor`) checks the
self-test topics build, `config.ini` names the module, every setting comes from
`config.ini`, and a `/proc/stat` line still parses. Last checked 2026-10-30:
`cargo test -p apkaudio-desktop-monitor` — 35 + 1 passed.

## Philosophy

What this code actually does, and where it does it.

* **Configuration is a file, not a fallback.** Every key is read from
  `config.ini` and a missing one stops the agent with its name — no copy in
  code — `Settings::from_ini`, `src/lib.rs` (test `a_missing_key_is_named_not_defaulted`).
* **A section left out is absent, never empty.** `metrics` removes whole
  sections from the document — `src/telemetry.rs`.
* **The arithmetic is testable.** Every gauge is parsed by a pure function over
  file text, so `cargo test` checks it without a host — `src/procfs.rs`.
* **Keep the wire the readers already speak.** Topic address, control
  vocabulary and document keys are the Python probe's — `src/lib.rs`,
  `src/telemetry.rs` (test `a_sample_has_every_key_the_python_published`).
* **Say how you left.** A second session carries this probe's own Will, and a
  caught SIGTERM stamps a truthful `graceful_shutdown` — `run_agent`,
  `catch_stop_signals`, `src/lib.rs`.
* **Prove liveness, not just existence.** The loop ticks the runner's watchdog
  inside its sleep — `run_agent`, `src/lib.rs`; `tick_s` in `config.ini`.
* **Only where there is a desktop.** The service carries `profiles: [desktop]`,
  so a headless node that does not declare the `desktop` role runs no
  monitor — `Docker/docker-compose.yml` (PLAN-3410.01).
* **Every published fact is the host's.** `pid: host` and the host's `/` bound
  read-only at `/host` are there because `processes.total_count` and
  `storage.partitions` are published as host facts — `Docker/docker-compose.yml`,
  `partitions` in `src/host.rs` (LOOSE-desktop-monitor-compose).
* **Nothing more than that.** No capabilities, one read-only bind, no Python —
  `src/bin/apk-desktop-monitor.rs`, `Docker/docker-compose.yml`.

## History

Was the `desktop-monitor` roster entry in the old BareMetal `agents.json`, and a second writer beside the orchestrator's `sys_monitor.rs` on the same topics; that module is deleted. Moved into its own container by PLAN-3316.01 (steps 7 and 8) as `linux_desktop_monitor.py` on `apk-plugins-python:local`; ported to Rust on the runner, reading `/proc` and `/sys` directly in place of psutil.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*

<!-- wiki:smoke -->
**Smoke test** — ✅ PASS 2/2 since 2026-10-30 12:51 EDT — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->
