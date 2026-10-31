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

- The monorepo CI builds and tests nothing here; this repository's CI runs the SDK's `plugin-ci.yml@sdk-v0.5`.
- No registry: the image is built on each bench.
- That the telemetry matches the host (`df`, `ps`) is checked by hand.

## Delivered from the 2026-10-30 audit

Part of the plugin image (`apk-plugins:local`) as `Plugin-DESKTOP_MONITOR`; live after the next `up-stack.sh` of the plugins (needs owner).

- **Fixed-document test + declared shape** — `SRC/vectors/probe_documents.json` (version 1) declares the exact key sets of `telemetry` (top level, each section, nested rates) and `status` (required + optional); `the_telemetry_document_is_the_declared_shape` (live sample of this host) and `the_status_document_is_the_declared_shape` hold them. Mirroring it into root `contracts/` as a schema is a handoff to the contracts owner.
- **Identity** — `src/identity.rs`: `machine_id` (`/host/etc/machine-id`, else `/etc/machine-id`) and the default-route interface's `mac` in both documents (tested parsers). The client id is the runner's `Session` id, no longer `prefix + hostname` (`client_id_prefix` removed from config.ini). Kept by design: the topic key stays the hostname for its consumers (PRINCIPLES.md).
- **Probe root from the contract** — `TARGET = "MonitorProbes"` (test: in `topics::BAREMETAL_TARGETS`); config.ini keeps only `probe_kind = LinuxDesktop`.
- **`v` in both documents** — `DOCUMENT_VERSION` = 1 in telemetry and status (Will and goodbye included).
- **CI pinned** — `plugin-ci.yml@sdk-v0.5`. Standalone needs the next SDK tag for `Session` (needs owner).
- **Shared volumes included** — compose includes `plugin-volumes.yml`; `docker compose config` byte-identical.

Tested: `cd PODS/POD.THICK/DISCOVERY.Engine/SRC && cargo test -p apkaudio-desktop-monitor` — 35 + 1 passed, no warnings.
