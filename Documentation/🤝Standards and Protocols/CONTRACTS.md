# PLUGIN.DESKTOP_MONITOR contracts

← [Standards and Protocols](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

Every contract that this code keeps. Paths are under `SRC/`.

## MQTT topics: the probe

Root: `APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}`, built by `apkaudio_contracts::topics` (`src/lib.rs:286`).

| Topic | Direction | Retained | Payload | Kept by |
|---|---|---|---|---|
| `…/telemetry` | publish | no | sections `os`, `cpu`, `memory`, `swap`, `storage`, `network`, `processes`; `v` = 1 | `src/telemetry.rs:33`, `src/lib.rs:82` |
| `…/status` | publish, and Will | yes | `online` or `offline`, `machine_id`, `mac`, `connected_at`, reason `connection_lost` or `graceful_shutdown` | `src/lib.rs:309`, `:414` |
| `…/control` | subscribe | | `{"command":"refresh"|"ping"|"set_interval","value":n}` | `src/lib.rs:355` |

The fixed key sets are in `vectors/probe_documents.json`.

## MQTT topics: the PI tree

| Topic | Retained | Payload | Kept by |
|---|---|---|---|
| `APK.audio/System/BareMetal/PI/{host}/<module>` for 7 modules: identity/device_manifest, host, host/filesystem_layout, time, network/interfaces_and_vlans, network/bandwidth_monitor, network/dns_resolver | yes, when a value moves | `BareMetalTelemetry` row table | `src/pi.rs:30` |
| `…/PI/{host}/timeline` | yes | `BareMetalTimeline`: baseline and `{t, table, key, value}` deltas | `src/timeline.rs`, `contracts/src/baremetal-timeline.ts` |

A module must have a manifest in `pi-tree/` that names this plugin as `implemented_by` (`src/pi.rs:81`).

## MQTT topics: sound cards and screens

Root: `APK.audio/System/Protocols/desktop_monitor/Device` (`src/session.rs:35`, `:463`).

| Topic | Retained | Payload |
|---|---|---|
| `Sound/{card}/{field}`, `Screen/{output}/{field}` | yes | one text value, with `last_online` = `-1` while present |
| `…/{key}/usable` | yes | JSON with `at` (unix time) |
| `Sound/{card}/Control/{Verb}` | a retained value is ignored | `Volume`, `Mute`, `Default` |
| `Screen/{output}/Control/{Verb}` | a retained value is ignored | `Higher`, `Lower`, `Keep`, `Back` |

A device that goes away has each of its leaves emptied (`src/session.rs:505`).

## Environment variables

| Name | Meaning | Kept by |
|---|---|---|
| `APK_HOST_ROOT` | where the host root is mounted (`/host`) | `src/host.rs:168` |
| `APK_PLUGIN_CONFIG` | a config file laid over the built-in one | `src/lib.rs:257` |

The session reader also sets `PULSE_SERVER`, `DISPLAY` and `XAUTHORITY` for its own read commands (`src/session.rs:384`).

## Configuration keys (`config.ini`, `[desktop_monitor]`)

`raise` = `compose`, `name`, `interval`, `min_interval`, `probe_kind`, `keep_alive`, `qos`, `tick_s`, `shutdown_grace_s`, `metrics`, `filesystems`, `exclude_interfaces`, `pi_interval_s`, `restate_s`, `window_s`, `post_every_s`, `noise_relative`, `noise_absolute`, `noise_by_unit`, `clock_keys`, `max_packet_bytes`, `session_interval_s`, `session_restate_s`, `screen_keep_s`, `panels_expire_after_s`. The code has no default: a missing key stops the agent and names it.

## Files that it reads

`/proc/stat`, `meminfo`, `net/dev`, `diskstats`, `loadavg`, `filesystems`, `self/mounts`, `cpuinfo`, `asound/`, and `/sys` hwmon, thermal and cpufreq (`src/procfs.rs`, `src/host.rs`).

## Shared runner contracts

The binary is built on `apk-plugin-runner` (the `APK.plugin.SDK` repository). The runner keeps these contracts for this module. File paths are those of the monorepo engine tree.

| Contract | Value | Kept by |
|---|---|---|
| Broker | `MQTT_HOST`, `MQTT_PORT`, `APK_MQTT_USERNAME`, `APK_MQTT_PASSWORD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:363` (usage text), `Docker/plugin-base.yml` |
| Config, retained | `APK.audio/System/Protocols/desktop_monitor/config` (the compiled-in `config.ini` as JSON), `/status` = `online`, `/host` on a broker the bench owns | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:181` |
| Last will, retained | `APK.audio/System/Protocols/desktop_monitor/incoming/state` = `unavailable` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:36` |
| Tick | `APK.audio/System/Protocols/desktop_monitor/incoming/telemetry`: `uptime_s`, `pid`, `last_tick_age_s`, `image_rev`, `counters` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:409` |
| API description | `APK.audio/System/Protocols/desktop_monitor/incoming/api` (retained); asked again on `APK.audio/System/Protocols/desktop_monitor/outgoing/api_get` | `DISCOVERY.Engine/SRC/RUNNER/src/api.rs:262`, `wire.rs:152` |
| Self test | `APK.audio/System/Protocols/desktop_monitor/outgoing/selftest` and `/outgoing/selftest_run`; the result comes back in the `incoming/` family | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:159`, `wire.rs:337` |
| Override | `APK_PLUGIN_CONFIG` = a `config.ini` file that replaces the compiled-in one | `DISCOVERY.Engine/SRC/RUNNER/src/group.rs:34` |
| Watchdog | `APK_PLUGIN_STALL_SECS` (default 120), `APK_PLUGIN_DRAIN_SECS` (default 8), `APK_POD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:369` |
| Command line | no arguments runs; `--help`, `--version` print and exit; anything else exits 2 | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:355` |
| Disable | `enabled = false` in the module section: the process idles and reports `stub`, "disabled in config" | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:446` |
| Health check | `apk-plugin-health` reads the file the tick writes | `DISCOVERY.Engine/Docker/plugin-base.yml` |
| Loopback telemetry | `GET /status` and `GET /telemetry` on `127.0.0.1:8198`; `APK_TELEMETRY_PORT` moves it, `0` turns it off | `SRC` `agent.toml` `[telemetry]`, `DISCOVERY.Engine/SRC/RUNNER/src/loopback.rs:53` |
| Device panels, retained | `APK.audio/System/Gui/Panels/<key>`, built from `gui/manifest.json` and its template | `DISCOVERY.Engine/SRC/RUNNER/src/panels.rs:92` |

*Part of APK.audio. MIT Licence.*
