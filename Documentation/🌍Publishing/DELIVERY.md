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

- The monorepo CI builds and tests nothing here; this repository's CI runs the SDK's `plugin-ci.yml@sdk-v0.9` (the tag `SRC/Cargo.toml` pins); it is red on GitHub until the repository secret `APK_DEPS_TOKEN` is set (the crate links the private DATA.ESP32 ocabin (`esp32-v0.2.0`); the 2026-10-31 run fails `cargo test` at `could not read Username`) — needs owner.
- No registry: the image is built on each bench.
- That the telemetry matches the host (`df`, `ps`) is checked by hand.

## Delivered 2026-10-31: portable file names (no `:` `|` or case twins)

- The monorepo now checks out on Windows and macOS: no tracked name holds `<>:"|?*`, a trailing dot or space, a device name or a case-only twin. Colon folders became dot folders (the POD.x convention).
- References to the renamed folders updated (`K8.runner.py`). Docs/comments only, no behaviour change.

## Delivered from the 2026-10-30 audit

Part of the plugin image (`apk-plugins:local`) as `Plugin-DESKTOP_MONITOR`; live after the next `up-stack.sh` of the plugins (needs owner).

- **Fixed-document test + declared shape** — `SRC/vectors/probe_documents.json` (version 1) declares the exact key sets of `telemetry` (top level, each section, nested rates) and `status` (required + optional); `the_telemetry_document_is_the_declared_shape` (live sample of this host) and `the_status_document_is_the_declared_shape` hold them. Mirroring it into root `contracts/` as a schema is a handoff to the contracts owner.
- **Identity** — `src/identity.rs`: `machine_id` (`/host/etc/machine-id`, else `/etc/machine-id`) and the default-route interface's `mac` in both documents (tested parsers). The client id is the runner's `Session` id, no longer `prefix + hostname` (`client_id_prefix` removed from config.ini). Kept by design: the topic key stays the hostname for its consumers (PRINCIPLES.md).
- **Probe root from the contract** — `TARGET = "MonitorProbes"` (test: in `topics::BAREMETAL_TARGETS`); config.ini keeps only `probe_kind = LinuxDesktop`.
- **`v` in both documents** — `DOCUMENT_VERSION` = 1 in telemetry and status (Will and goodbye included).
- **CI pinned** — `plugin-ci.yml@sdk-v0.5` at the time; standalone needed the next SDK tag for `Session` (since re-pinned to `sdk-v0.7`, which carries it — see the last bullet).
- **Shared volumes included** — compose includes `plugin-volumes.yml`; `docker compose config` byte-identical.

Tested: `cd PODS/POD.THICK/DISCOVERY.Engine/SRC && cargo test -p apkaudio-desktop-monitor` — 35 + 1 passed, no warnings.

## The PI/{host} tree, first cut (2026-10-31)

- **DATA.PI's tree has a publisher** — `src/pi.rs` publishes 7 modules of the IDENTITY, HOST, TIME and NETWORK domains (`identity/device_manifest`, `host`, `host/filesystem_layout`, `time`, `network/interfaces_and_vlans`, `network/bandwidth_monitor`, `network/dns_resolver`) retained as BareMetalTelemetry row tables every `pi_interval_s` (30) on the probe's own `Session`; restated on every connect.
- **Only declared topics** — each topic from `topics::baremetal("PI", …)`, bound by `apkaudio-ocabin` (DATA.ESP32 tag `esp32-v0.2.0`, patched to the checkout in the engine) to its manifest in the vendored `SRC/pi-tree/` slice; one not declared, or whose manifest does not name `PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR` in `implemented_by`, is logged and not published. Self-test check `the_pi_tree_binds_every_served_topic`.
- **The vendored slice** — the plugin image copies no DATA.PI tree, so PI.json + the four domains are a build input (`SRC/pi-tree/sync.py`, `--check` to compare). The 7 served manifests carry the new `implemented_by` here already; the same edits to DATA.PI are a handoff (P06), after which `sync.py --check` is in step.
- **Tests** — `every_served_topic_is_declared_and_names_this_plugin`, `the_manifests_naming_this_plugin_are_exactly_the_served_ones`, `an_unaddressable_host_is_refused`, `every_document_is_a_bare_metal_telemetry_table` (a live sample deserialised into the contract's generated `BareMetalTelemetry`), resolver and rate parsers; `cargo test -p apkaudio-desktop-monitor -p apkaudio-desktop-monitor-pi-tree` — 41 + 1 passed. `docker build --target plugins` — built, `apk-desktop-monitor` present, nothing in FAILED. Live on the next `up-stack.sh` of the plugins (needs owner).
- **SDK pins at `sdk-v0.7`** (43e7d26) — runner, contracts and `plugin-ci.yml`. Verified 2026-10-31: `git archive HEAD` alone, `cargo test --all-targets` against GitHub — 41 + 1 pass (41 lib + `pi-tree` 1); plugin-ci's compose step reproduced (`plugin-base.yml` + `plugin-volumes.yml` from `sdk-v0.7`, `docker compose config -q`) passes. On GitHub the CI is red on GitHub until the repository secret `APK_DEPS_TOKEN` is set (the crate links the private DATA.ESP32 ocabin (`esp32-v0.2.0`); the 2026-10-31 run fails `cargo test` at `could not read Username`) — needs owner.
- **SDK `sdk-v0.9`** (PLAN-3432.01) — `SRC/Cargo.toml`, `SRC/pi-tree/Cargo.toml` take the SDK at `tag = "sdk-v0.9"`; `.github/workflows/ci.yml` calls `plugin-ci.yml@sdk-v0.9`; `apkaudio-ocabin` at `esp32-v0.4.0` (each released on `sdk-v0.9`). Verified 2026-10-31: the tree alone (`git archive`, no `.cargo` patch) against GitHub, `cargo test --workspace --locked` in `SRC` — 41 pass; `cargo test --workspace --locked` in `SRC/pi-tree` — 1 pass; one `apkaudio-contracts` in the lock.

## Delivered 2026-11-11 – 2026-11-12

From this repository's own commits (the commit message is the record):

- pin sdk-v2.4 and the providers re-released on it (ROAD-3731: contracts 2.4.0 published) (`6e27b37`)
- ROAD-3731: error/warn prints go through apk_plugin_runner::elog! (10 lines) so they reach System/Log/<token>/<level> (`84bb9c3`)

## Releases
- **Released `2.0.0`, tag `v2.0.0`** (2026-11-01, ROAD-3452, the owner's V2) — on `sdk-v2.0` (contracts 2.0.0); every manifest says 2.0.0; GitHub release `v2.0.0`.
