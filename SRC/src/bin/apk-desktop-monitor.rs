// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-desktop-monitor` — this host's CPU, memory, disks, network and
//! temperatures as its own container. Host networking, no capabilities: it
//! only reads /proc and /sys.
//!
//! `manifest = "agent.toml"` (ROAD-3478): the manifest is compiled in, and the
//! runner serves `GET /status` / `GET /telemetry` on 127.0.0.1:8198 — `running`
//! until the first sample of a readable /proc/stat, `serving` after.

apk_plugin_runner::main!(token = "desktop_monitor", lib = apkaudio_desktop_monitor, run = [run_agent, run_session_agent], panels = [sound, screen], manifest = "agent.toml");
