# PLUGIN.DESKTOP_MONITOR contracts

← [Standards and Protocols](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

Every contract that this code keeps. Paths are under `SRC/`.

## MQTT topics: the probe

Root: `APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}`, built by `apkaudio_contracts::topics` (`src/lib.rs:286`).

| Topic | Direction | Retained | Payload | Kept by |
|---|---|---|---|---|
| `…/telemetry` | publish | no | sections `os`, `cpu`, `memory`, `swap`, `storage`, `network`, `processes`; `v` = 1 | `src/telemetry.rs:33`, `src/lib.rs:82` |
| `…/status` | publish, and Will | yes | `online` or `offline`, `machine_id`, `mac`, `connected_at`, reason `connection_lost` or `graceful_shutdown` | `src/lib.rs:311`, `:414` |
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

A device that goes away has each of its leaves emptied (`src/session.rs:507`).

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

## Control values and results

| Item | Contract | Kept by |
|---|---|---|
| Control value | a bare number or word, or `{"value": …}`; `ON`, `TRUE`, `OFF`, `FALSE` and booleans are 1 or 0 | `src/session.rs:298` |
| `Volume` | 0 to 100 | `src/session.rs:332` |
| `Mute` | 0 or 1 | `src/session.rs:549` |
| `Default`, `Higher`, `Lower`, `Keep`, `Back` | act on a value that is not 0 | `src/session.rs:560`, `:606` |
| `Higher`, `Lower` | revert after `screen_keep_s` unless `Keep` comes | `config.ini` |
| `{key}/result` | the text of the last action, read back from the system; `⚠` marks a failure | `src/session.rs:765`, `:787` |
| Probe `…/control` | `command` or `action`; `set_interval` takes `value` in seconds | `src/lib.rs:351` |

## Host tools and container

The agent runs `pactl` (`info`, `list cards`, `list sinks`, `set-sink-volume`, `set-sink-mute`, `set-default-sink`) and `xrandr` (`--current`, `--output … --mode … --rate …`) with no shell and a 5 s limit (`src/session.rs:351`). It uses the sockets `/run/user/<uid>/pulse/native` and `/tmp/.X11-unix` of the host (`src/session.rs:345`, `:392`).

The container `Plugin-DESKTOP_MONITOR` has `pid: host`, host network, profile `desktop`, and binds the host `/` to `/host` read only (`Docker/docker-compose.yml`).

## File formats

| File | Contract |
|---|---|
| `pi-tree/**/<module>.json` | a copy of the DATA.PI manifests; `python3 pi-tree/sync.py [--check] [path]` copies or compares it, exit 1 on a difference |
| `gui/manifest.json` | families `sound` and `screen` with the templates `gui/sound/sound.json` and `gui/screen/screen.json` |

## Log lines and problem records (shared runner)

| Topic | Direction | Retained | Content | Kept by (engine tree) |
|---|---|---|---|---|
| `APK.audio/System/Log/desktop_monitor/{level}` | publish | no | contract `LogLine`: every line the runner or `elog!` prints | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:5`, `:273` |
| `APK.audio/System/Problems/desktop_monitor/{key}` | publish, clear | yes | contract `ProblemRecord`: raised while a fault lasts | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:177`, `:185` |

## Names in the source that are not contracts

The source holds these names. Each one is not a contract, for the reason given.

| Name | File and line | Why |
|---|---|---|
| `APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/APK-Shop` | `SRC/src/lib.rs:713` | test value in unit test code: instance of pattern `APK.audio/System/BareMetal/MonitorProbes/{probe}/{host}` |

## Additions from the line-by-line audit

Paths follow the convention at the top of this page.

### Probe documents

| Contract | Detail | Kept at |
|---|---|---|
| Telemetry fields | `v`, `timestamp`, `hostname`, `machine_id`, `mac`, `os{system, release, architecture, uptime_sec}`, `cpu{overall_percent, cores_percent, core_count, physical_cores, load_avg, frequency, temperatures}`, `memory`, `swap`, `storage{partitions[], io_rate}`, `network{interfaces, io_rate}`, `processes{total_count}` | `src/telemetry.rs:78-179` |
| Status fields | `v`, `status`, `hostname`, `machine_id`, `mac`, `probe`, `connected_at`, `at`, `reason`; Will reason `connection_lost`; goodbye `graceful_shutdown` | `src/lib.rs:311`, `:414-423`, `:671` |
| Control | `set_interval` is not less than `min_interval`; a packet over the maximum is dropped | `src/lib.rs:351`, `:495`, `:639` |
| Settings check | all keys required except `raise`; `qos` 0 to 2; `max_packet_bytes` at least 10240; `post_every_s` not more than `window_s`; `clock_keys` as `table/key`; `noise_by_unit` as `unit: rel abs` | `src/lib.rs:134-250` |

### PI tree rows

| Contract | Detail | Kept at |
|---|---|---|
| Row | `{node, key, value, unit?, last_seen}` | `src/pi.rs:53` |
| Keys | device manifest, host (`uptime`, `load.*`, `cpu.cores`, `memory.used`, `swap.used`, `processes`), `{mount}.fstype/.size/.used`, time (`utc`, `synchronised`, `max_error`, `est_error`), `{if}.state/.mac/.mtu/.speed/.ipv4`, `{if}.rx/.tx`, `nameserver.N`, `search.N` | `src/pi.rs:153-232` |
| Timeline | `{v:1, node, from, to, interval_s, window_s, post_every_s, samples, baseline, deltas[{t, table, key, value, unit?}]}` | `src/timeline.rs:121-189` |

### Sound and screen

| Contract | Detail | Kept at |
|---|---|---|
| Subscription | `Device/+/+/Control/+`, QoS 1, not retained only | `src/session.rs:637-672` |
| Sound leaves | `last_online`, `name`, `model`, `kind`, `state`, `feeds`, `also`, `volume`, `mute`, `default_output`, `result`, `usable` | `src/session.rs:755-766` |
| Screen leaves | `name`, `model`, `resolution`, `rate`, `physical`, `position`, `rotation`, `primary`, `sizes`, `keep`, `result`, `usable` | `src/session.rs:776-788` |
| `usable` | `{ok, label?, why?, at}`; other characters in a key become `_` | `src/session.rs:109` |

### Host, environment and library

| Contract | Detail | Kept at |
|---|---|---|
| Files | `/host/etc/machine-id`, `/etc/machine-id`, `/proc/net/route`, `/sys/class/net/*/address`, `/host/etc/resolv.conf`, device tree and DMI, `/proc/uptime`, `adjtimex` | `src/identity.rs:31-40`, `src/host.rs:437-458` |
| Environment set or read | `HOME`, `PULSE_SERVER`, `PULSE_RUNTIME_PATH`, `DISPLAY`, `XAUTHORITY` | `src/session.rs:355`, `:382-406` |
| Exports | `run_agent`, `run_session_agent`, `TARGET` = `MonitorProbes`, `DOCUMENT_VERSION` 1; crate `pi-tree`: `TREE`, `DOMAINS`; panels `Sound/+`, `Screen/+` | `src/lib.rs:82`, `pi-tree/src/lib.rs`, `gui/manifest.json` |

## Audit coverage

**Read line by line** (20 files): `.gitignore`, `Docker/docker-compose.yml`, `SRC/Cargo.toml`, `SRC/agent.toml`, `SRC/config.ini`, `SRC/gui/manifest.json`, `SRC/pi-tree/Cargo.toml`, `SRC/pi-tree/build.rs`, `SRC/pi-tree/src/lib.rs`, `SRC/pi-tree/sync.py`, `SRC/src/bin/apk-desktop-monitor.rs`, `SRC/src/host.rs`, `SRC/src/identity.rs`, `SRC/src/lib.rs`, `SRC/src/pi.rs`, `SRC/src/procfs.rs`, `SRC/src/self_test.rs`, `SRC/src/session.rs`, `SRC/src/telemetry.rs`, `SRC/src/timeline.rs`.

Limit of that reading: blank lines, comment-only `//` lines, lines that hold only a closing bracket, and inline `#[cfg(test)]` modules were left out. A line was cut at 300 characters.

**Scanned by script only** for widget types and topics: `SRC/gui/screen/screen.json`, `SRC/gui/sound/sound.json`.

**Read in part** (the first lines, as a sample): `SRC/vectors/probe_documents.json`, `SRC/vectors/session/pactl_sinks.json`, `SRC/pi-tree/PI.json`, `SRC/pi-tree/TIME/RTC HAT/RTC HAT.json`.

**Not read:** `.github/workflows/ci.yml`, `SRC/pi-tree/HOST/Boot and Provisioning/Boot and Provisioning.json`, `SRC/pi-tree/HOST/Docker Compose Stack/Docker Compose Stack.json`, `SRC/pi-tree/HOST/Filesystem Layout/Filesystem Layout.json`, `SRC/pi-tree/HOST/HOST.json`, `SRC/pi-tree/HOST/Headless Access/Headless Access.json`, `SRC/pi-tree/HOST/Systemd Services/Systemd Services.json`, `SRC/pi-tree/HOST/Users and Permissions/Users and Permissions.json`, `SRC/pi-tree/HOST/Watchdog and Auto Restart/Watchdog and Auto Restart.json`, `SRC/pi-tree/IDENTITY/Device Manifest/Device Manifest.json`, `SRC/pi-tree/IDENTITY/IDENTITY.json`, `SRC/pi-tree/IDENTITY/Role Profile/Role Profile.json`, `SRC/pi-tree/IDENTITY/Room and Rack Tag/Room and Rack Tag.json`, `SRC/pi-tree/IDENTITY/Site Map/Site Map.json`, `SRC/pi-tree/NETWORK/Bandwidth Monitor/Bandwidth Monitor.json`, `SRC/pi-tree/NETWORK/DHCP Server/DHCP Server.json`, `SRC/pi-tree/NETWORK/DNS Resolver/DNS Resolver.json`, `SRC/pi-tree/NETWORK/Firewall/Firewall.json`, `SRC/pi-tree/NETWORK/Interfaces and VLANs/Interfaces and VLANs.json`, `SRC/pi-tree/NETWORK/Link Redundancy/Link Redundancy.json`, `SRC/pi-tree/NETWORK/Multicast IGMP/Multicast IGMP.json`, `SRC/pi-tree/NETWORK/NETWORK.json`, `SRC/pi-tree/NETWORK/Packet Capture/Packet Capture.json`, `SRC/pi-tree/NETWORK/VPN Tunnel/VPN Tunnel.json`, `SRC/pi-tree/TIME/Chrony NTP Server/Chrony NTP Server.json`, `SRC/pi-tree/TIME/GPS and PPS/GPS and PPS.json`, `SRC/pi-tree/TIME/PTP ptp4l/PTP ptp4l.json`, `SRC/pi-tree/TIME/Scheduler and Cron/Scheduler and Cron.json`, `SRC/pi-tree/TIME/TIME.json`, `SRC/vectors/session/asound_cards.txt`, `SRC/vectors/session/pactl_cards.json`, `SRC/vectors/session/xrandr.txt`.

*Part of APK.audio. MIT Licence.*
