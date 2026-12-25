# Architecture — PLUGIN.DESKTOP_MONITOR

How to use it and how it works inside. The repo [README](../../README.md) has the topic and config tables; this page is the map. Paths are under `SRC/`.

← [Manual and Artifacts](INDEX.md) · [Wiki home](../README.md)

## Using it

1. Declare the `desktop` role on a workstation node and bring the plugins up (DockTor `K8.runner.py up`), or alone: `COMPOSE_PROFILES=desktop docker compose -f 'PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR/Docker/docker-compose.yml' up -d`.
2. Read `APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/<host>/telemetry` (every `interval` s) and `…/<host>/status` (retained).
3. Steer it on `…/<host>/control`: `{"command":"refresh"}`, `"ping"`, or `{"command":"set_interval","value":n}` (never below `min_interval`).

## Entry point

`src/bin/apk-desktop-monitor.rs` — `apk_plugin_runner::main!(token = "desktop_monitor", lib = apkaudio_desktop_monitor, run = [run_agent])`. `run_agent` (`src/lib.rs`) loads `Settings`, opens the probe's own session with its Will, publishes `online`, then samples on a timer, answers control commands, ticks the runner and publishes `graceful_shutdown` on a stop signal.

## Inside

| File | Role |
|---|---|
| `src/lib.rs` | `Settings::from_ini` / `load`, `TARGET`, `ProbeTopics`, `status_payload` (`v`, identity), `parse_command`, signal pipe, `run_agent` (session from the runner's `Session`, Will at the configured QoS). |
| `src/pi.rs` | The PI/{host} tree: `SERVED` (7 module paths), `served` (contract-built topics bound to their vendored manifests, which must name this plugin), `PiSampler` (rows), `table` (BareMetalTelemetry). |
| `pi-tree/` | Crate `apkaudio-desktop-monitor-pi-tree`: DATA.PI's PI.json + IDENTITY/HOST/TIME/NETWORK vendored (`sync.py`), compiled in and read by `apkaudio-ocabin`. |
| `src/identity.rs` | `Identity`: hostname (the address) + `machine_id` + default-route `mac` (the identity). |
| `vectors/probe_documents.json` | The fixed key sets of the telemetry and status documents, version 1. |
| `src/telemetry.rs` | `Sampler::sample`: the document section by section (`os`, `cpu`, `memory`, `swap`, `storage`, `network`, `processes`), rates from successive counter reads, `metrics` filter. |
| `src/host.rs` | Every read: `/proc` files, `/sys` hwmon/thermal/cpufreq, `statvfs`, `getifaddrs`, `uname`, `localtime_r`; host mounts through `APK_HOST_ROOT`. |
| `src/procfs.rs` | Pure parsers and psutil's arithmetic over those files. |
| `src/self_test.rs` | Self-test topics, `config.ini` names the module, every setting is read, a `/proc/stat` line parses. |

## Data flow

```
 /proc, /sys (host PID + net namespaces), /proc/1/mounts + statvfs(/host/…)
   ─▶ host.rs ─▶ procfs.rs ─▶ telemetry.rs sample ─▶ …/<host>/telemetry (QoS from config, not retained)
 connect ─▶ …/<host>/status online (retained) │ Will: offline/connection_lost │ SIGTERM: offline/graceful_shutdown
 …/<host>/control ─▶ parse_command ─▶ refresh now / set_interval
```

## Tests

`cd PODS/POD.THICK/DISCOVERY.Engine/SRC && cargo test -p apkaudio-desktop-monitor` — checked 2026-10-30: 35 passed (+1), incl. `the_telemetry_document_is_the_declared_shape` and `the_status_document_is_the_declared_shape`.

## Sound cards, screens and the timeline

`src/session.rs` is the second half of the agent: it presents each sound card and screen as a device under `…/Protocols/desktop_monitor/Device/{Sound,Screen}/` with its panel (`gui/`), and obeys `Volume`, `Mute`, `Default`, `Higher`, `Lower`, `Keep`, `Back`. `src/timeline.rs` posts the PI tables' changes as one `BareMetalTimeline` every `post_every_s`.
