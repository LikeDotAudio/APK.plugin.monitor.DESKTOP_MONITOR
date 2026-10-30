# Delivery — PLUGIN.DESKTOP_MONITOR

How it is built, tested and shipped, and where it lands.

← [Publishing](INDEX.md) · [Wiki home](../README.md)

## Build

- **No Dockerfile of its own.** `apk-desktop-monitor` is built into the shared plugin image `apk-plugins:local` by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile` (`cargo build --release --locked --bins --keep-going` over the `DISCOVERY.Engine/SRC` workspace, of which `SRC/` is a member). A crate that fails to compile becomes a sleeping stub listed in `/usr/local/bin/FAILED`. `config.ini` is compiled in.

## Test

By hand, before a push — nothing runs it automatically:

```sh
cd PODS/POD.THICK/DISCOVERY.Engine/SRC
cargo test -p apkaudio-desktop-monitor
COMPOSE_PROFILES=desktop docker compose -f 'PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR/Docker/docker-compose.yml' config   # the rendered service: pid, bind, env
```

`python3 .apk.scripts/smoke.py PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR` writes [SMOKE.md](../%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md).

## Ship

- **Where it lands:** container `Plugin-DESKTOP_MONITOR` in the compose project `apk-audio`, `network_mode: host`, `pid: host`, the host's `/` read-only at `/host`, started by DockTor only on a node that declares the `desktop` role; `DISCOVERY.Engine/Docker/docker-compose.yml` `include:`s `Docker/docker-compose.yml`.
- **No port, no volume** beyond the shared log and OUI-cache volumes.
- **Live URL:** none; readers are the bus subscribers (the multiviewer, the NMOS bridge).
- **Source:** pushed with the monorepo's `.apk.scripts/deploy_all.py`.

## Not automated

- The monorepo CI builds and tests nothing here (`.github/workflows/ci.yml` only deploys the website).
- No registry: the image is built on each bench.
- That the telemetry matches the host (`df`, `ps`) is checked by hand.
