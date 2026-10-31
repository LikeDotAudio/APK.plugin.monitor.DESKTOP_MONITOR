# Principles — PLUGIN.DESKTOP_MONITOR

The rules this probe keeps, each pointed at the code that keeps it. Ecosystem rules (a node declares its role, unreachable is dead, tunables in config.ini) live in the monorepo's root `Documentation/🏛Philosophy/` and are cited, not copied. The repo [README](../../README.md#philosophy) has the short list. Paths are under `SRC/`.

← [Philosophy](INDEX.md) · [Wiki home](../README.md)

## Kept

| Principle | Where the code keeps it |
|---|---|
| **Configuration is a file, not a fallback.** Every key comes from `config.ini`; a missing one stops the agent with its name. | `src/lib.rs:90` (`Settings::from_ini`); test `a_missing_key_is_named_not_defaulted` |
| **Every published fact is the host's.** Host networking for interfaces and hostname; `pid: host` for the process count; the host's `/` at `/host` with `APK_HOST_ROOT` so partitions are the host's mount table, sized through the bind. | `Docker/docker-compose.yml`; `src/host.rs` (`partitions`, `host_root`, `sized_at`, `process_count`) |
| **The arithmetic is testable.** Every gauge is a pure function over file text, checked without a host. | `src/procfs.rs` |
| **Nothing here is a list of names.** Interfaces, disks, sensors and CPUs are enumerated from the kernel at read time; what to leave out is config (`exclude_interfaces`, `filesystems`). | `src/host.rs` header, `name_matches` |
| **One unreadable file costs one value, never the sample.** Every read is an `Option`. | `src/host.rs` header and every reader |
| **Keep the wire the readers already speak.** Topic address, control vocabulary and document keys are the Python probe's. | `src/lib.rs:158` (`probe_topic`), `:213` (`parse_command`); `src/telemetry.rs:78` (`sample`); test `a_sample_has_every_key_the_python_published` |
| **Say how you left.** A second session carries this probe's own Will (`connection_lost`); a caught SIGTERM/SIGINT publishes `graceful_shutdown`. | `src/lib.rs:283` (`run_agent`), `:309` (`set_last_will`), `:176` (`status_payload`) |
| **Prove liveness, not just existence.** The loop ticks the runner's watchdog inside its sleep, at least every `tick_s`. | `src/lib.rs:361` |
| **Only where there is a desktop.** `profiles: [desktop]` — a headless node runs no monitor. | `Docker/docker-compose.yml` (PLAN-3410.01) |
| **Least privilege.** No capabilities, read-only root, one read-only bind. | `Docker/docker-compose.yml` |

## Where the code falls short

- **The probe sees as far as its namespaces.** Outside the shipped compose file (no `pid: host`, no `APK_HOST_ROOT`), `processes.total_count` and `storage.partitions` describe the container while still being published as the host's.
- **A partition the bind cannot reach is skipped silently.** A host mount that `statvfs` refuses through `/host` (permissions, a stale NFS handle) drops out of `storage.partitions` with no note.
- **Two broker sessions per process** (the runner's and the probe's) is a deliberate cost of the Will, not an accident — but it is two client ids per host.

## Kept by design (audit 2026-10-30)

* **The topic is keyed by hostname, the identity is in the document.** The multiviewer and the NMOS
  bridge address `MonitorProbes/LinuxDesktop/<hostname>/…` (the Python probe's address). Every
  document now carries `machine_id` and the default-route `mac` (house rule: identity = serial/MAC),
  so a reader tells two hosts apart by those; moving the topic key is a consumer change too and is
  not made unilaterally here.
* **Its own broker session.** Its Will (the status document, `connection_lost`) is not the runner's;
  the session is opened with the runner's `Session` (id, credentials), the Will at the configured QoS.
* **Compose `extends` plugin-base.yml; the image builds the engine `[patch]`.** The house pattern.
