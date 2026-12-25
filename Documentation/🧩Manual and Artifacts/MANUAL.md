# PLUGIN.DESKTOP_MONITOR operator manual

← [Manual and Artifacts](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

This manual is in ASD-STE100 Simplified Technical English.

## Purpose

This plugin reports the computer that the node runs on. It reports CPU, memory, disks, network, temperatures and uptime. It also shows each sound card and each screen as a device that you can control.

## Before you start

- The broker must run on the node.
- The computer must run Linux.
- The node must have the `desktop` role, or you must use the `desktop` profile.
- For sound and screen control, a desktop session must be open on the computer.

## Start the plugin

1. Open a terminal in the APK.audio monorepo.
2. Start the container:

```sh
COMPOSE_PROFILES=desktop docker compose -f 'PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR/Docker/docker-compose.yml' up -d
```

3. Read `APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/<hostname>/status` on the bus.

The container reads the root file system of the host, read only.

## Screen description

The plugin ships a panel template for a screen and one for a sound card.

![Shipped screen panel template](../%F0%9F%93%B8Shots/panel-screen.png)

![Shipped sound panel template](../%F0%9F%93%B8Shots/panel-sound.png)

The pictures show the shipped templates with no device. The Touch Panel Builder draws them. The header says that the panel sends nothing.

## Operate

### Read the computer

1. Watch `…/LinuxDesktop/<hostname>/telemetry`. A new sample comes every 5 seconds.
2. Watch `APK.audio/System/BareMetal/PI/<hostname>/timeline` for a minute of changes.

### Steer the samples

1. Publish one of these objects to `…/<hostname>/control`:

```json
{"command":"refresh"}
{"command":"set_interval","value":10}
```

2. The plugin does not go below `min_interval` (1 second).

### Set the volume of a sound card

1. Open the panel of the card.
2. Move the volume fader. The range is 0 to 100 percent.
3. Read the result on the panel.

### Change the screen resolution

CAUTION: A monitor that cannot show the new mode stays black until the change undoes itself.

1. Open the panel of the screen.
2. Push HIGHER or LOWER.
3. Push KEEP within 20 seconds. If you do not push KEEP, the plugin sets the old mode again.

## Troubleshooting

| Problem | Cause | Action |
|---|---|---|
| The log says the agent will not start and names a key | A key is missing from the config | Add the key to `config.ini` |
| A sound card or screen says it is not usable | No desktop session is open | Log in on the computer |
| The panel is grey or empty | The agent was silent for 300 seconds | Restart the container |
| Network counters show only a few interfaces | The container has no host network or host PID namespace | Use the shipped compose file |
| A large table is missing | The document is larger than `max_packet_bytes` | Read the log, then raise the limit |

## Limits

- The plugin starts no program in the desktop session. It reads the sockets of the session.
- Volume stops at 100 percent.
- The topic uses the hostname. The identity is `machine_id` and the MAC of the default route.

*Part of APK.audio. MIT Licence.*
