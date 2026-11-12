// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apkaudio-desktop-monitor` — the host this node runs on, as a machine:
//! CPU, memory, disks, network, temperatures, uptime.
//!
//! Was `linux_desktop_monitor.py` (psutil + paho-mqtt), the one plugin in the
//! Python image. Ported so it runs on the default plugin image under the
//! runner like every other plugin — one restart domain, a health file, the
//! self test and `incoming/api` for free — and so the arithmetic behind every
//! gauge is in a file `cargo test` can check (see [`procfs`]).
//!
//! # Topics
//!
//! ```text
//! APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}/telemetry  ← one sample, every `interval` s (not retained)
//! APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}/status     ← online / offline document (retained, and the Will)
//! APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}/control    → {"command": "refresh" | "ping" | "set_interval", "value": n}
//! ```
//!
//! With the shipped config that is `APK.audio/System/BareMetal/MonitorProbes/
//! LinuxDesktop/<host>/…`, the address the Python probe used — the
//! multiviewer, the NMOS bridge and the topic grammar all name it.
//!
//! BUILT BY THE CONTRACT, never by `format!` (RP-07, LOOSE-sdk-plugin-desktop-monitor).
//! The BareMetal target is [`TARGET`] (`MonitorProbes`, one of
//! `topics::BAREMETAL_TARGETS`, held there by a test), `probe_kind` the one
//! configured segment, then the host:
//! `topics::baremetal_stream` mints `telemetry` / `control` and
//! `topics::baremetal` the retained `status`, so the target, every segment
//! and the stream leaves are validated by the grammar that declares them.
//! The root (`APK.audio/System/BareMetal`) is the contract's, not config's.
//!
//! # Why this agent keeps its own broker session
//!
//! The runner's session already has a Last Will: `incoming/state =
//! unavailable`, which says the PLUGIN is gone. The status document here says
//! something the runner cannot — which host stopped reporting, since when its
//! connection had been up, and whether it left on purpose — and a Will is one
//! per session. So this is a second session, with this probe's Will on it,
//! exactly as the Python probe had.
//!
//! # Why a stop is drained
//!
//! `graceful_shutdown` is the one offline document that can be stamped with a
//! truthful `at`. The Python probe wrote it only on Ctrl+C: as a container's
//! PID 1 with no SIGTERM handler, `docker stop` waited ten seconds and killed
//! it, and the Will spoke instead. The runner owns SIGTERM and SIGINT
//! (PLAN-3428.01, RP-01): this agent registers its goodbye with
//! `apk_plugin_runner::at_stop`, the runner runs it on a stop and then exits
//! 143 like every plugin — so a stopped container says it was stopped, and
//! `docker ps -a` says the same thing for it as for the rest.

pub mod host;
pub mod identity;
pub mod pi;
pub mod procfs;
pub mod self_test;
pub mod session;
pub use session::run_session_agent;
pub mod telemetry;
pub mod timeline;

use apkaudio_contracts::topics::{self, TopicError};
use apk_plugin_runner::session::Session;
use identity::Identity;
use rumqttc::{Client, Event, LastWill, Outgoing, Packet, QoS};
use serde_json::{json, Value};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

/// This crate's `config.ini`, baked in — the image holds binaries, not source
/// trees. `APK_PLUGIN_CONFIG` overlays a file on it, as the runner does for
/// the copy it publishes, so the two never disagree.
pub const CONFIG_INI: &str = include_str!("../config.ini");

/// The BareMetal target every monitor probe hangs under — a wire constant of
/// the contract (`topics::BAREMETAL_TARGETS`), not a tunable.
pub const TARGET: &str = "MonitorProbes";

/// The version of the telemetry and status documents (`v` in both). The
/// shape it names is `SRC/vectors/probe_documents.json`.
pub const DOCUMENT_VERSION: u32 = 1;

/// Every `[desktop_monitor]` key this agent reads, read HERE and nowhere else.
///
/// NO DEFAULTS IN THIS FILE. The Python probe repeated every ini value as a
/// `fallback=`, and a master config read from the wrong path went unnoticed
/// for three days because the duplicates made a broken read look like a
/// working one (PLAN-704.01). The compiled-in `config.ini` is always there, so
/// a key missing from it is a build defect, and [`Settings::from_ini`] names
/// it instead of papering over it.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `probe` in the status document.
    pub name: String,
    /// Seconds between samples.
    pub interval: Duration,
    /// The shortest interval `set_interval` may ask for.
    pub min_interval: Duration,
    /// The one segment between `…/BareMetal/MonitorProbes` and the host name.
    pub probe_kind: String,
    pub keep_alive: Duration,
    pub qos: QoS,
    /// Longest wait between two `tick()`s — must stay inside the runner's
    /// stall window whatever `interval` is set to.
    pub tick: Duration,
    /// How long a shutdown waits for the goodbye to reach the broker.
    pub shutdown_grace: Duration,
    pub filters: telemetry::Filters,
    /// How often the PI/{host} tables are looked at for a restatement; `None`
    /// = the PI tree (tables and timeline) off (`pi_interval_s = 0`).
    pub pi_interval: Option<Duration>,
    /// How much history one timeline post holds.
    pub window: Duration,
    /// How often a timeline post is made.
    pub post_every: Duration,
    /// Longest an unchanged retained table goes unrestated.
    pub restate: Duration,
    /// What counts as a change, for the timeline and the retained tables.
    pub noise: timeline::Noise,
    /// This session's MQTT packet ceiling, both directions. rumqttc's own is
    /// 10 KiB and an over-size publish does not fail — it kills the session.
    pub max_packet: usize,
    /// How often the sound cards and screens are looked at (session.rs).
    pub session_interval: Duration,
    /// Longest a card or screen goes without restating that it is usable.
    pub session_restate: Duration,
    /// How long a new resolution waits for KEEP before it undoes itself.
    pub screen_keep: Duration,
}

impl Settings {
    /// `[desktop_monitor]` out of `text`, or the names of the keys it lacks.
    pub fn from_ini(text: &str) -> Result<Self, String> {
        let config = apk_plugin_runner::ini_to_json(text);
        let section = config
            .as_object()
            .and_then(|s| s.iter().find(|(name, _)| name.eq_ignore_ascii_case(self_test::MODULE)))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut missing = Vec::new();
        let mut get = |k: &str| match section.get(k).and_then(Value::as_str) {
            Some(v) => v.to_string(),
            None => {
                missing.push(k.to_string());
                String::new()
            }
        };
        let raw = [
            "name", "interval", "min_interval", "probe_kind", "keep_alive", "qos",
            "tick_s", "shutdown_grace_s", "metrics", "filesystems", "exclude_interfaces", "pi_interval_s",
            "window_s", "post_every_s", "restate_s", "noise_relative", "noise_absolute", "clock_keys", "noise_by_unit",
            "max_packet_bytes", "session_interval_s", "session_restate_s", "screen_keep_s",
        ]
        .map(|k| (k, get(k)));
        if !missing.is_empty() {
            return Err(format!("[{}] is missing {}", self_test::MODULE, missing.join(", ")));
        }
        let v = |k: &str| raw.iter().find(|(key, _)| *key == k).map(|(_, v)| v.as_str()).unwrap_or("");
        let secs = |k: &str| -> Result<Duration, String> {
            v(k).parse::<f64>()
                .ok()
                .filter(|s| s.is_finite() && *s > 0.0)
                .map(Duration::from_secs_f64)
                .ok_or_else(|| format!("{k} = {:?} is not a positive number of seconds", v(k)))
        };
        let qos = match v("qos") {
            "0" => QoS::AtMostOnce,
            "1" => QoS::AtLeastOnce,
            "2" => QoS::ExactlyOnce,
            other => return Err(format!("qos = {other:?} is not 0, 1 or 2")),
        };
        let metrics = list(v("metrics"));
        if let Some(unknown) = metrics.iter().find(|m| !telemetry::SECTIONS.contains(&m.as_str())) {
            return Err(format!("metrics names {unknown:?}; the sections are {}", telemetry::SECTIONS.join(", ")));
        }
        // The probe address is validated HERE, by the contract, with a stand-in
        // host: a probe_path the grammar refuses is a config error named at
        // load, not a malformed topic found by a subscriber.
        let fraction = |k: &str| -> Result<f64, String> {
            v(k).trim()
                .parse::<f64>()
                .ok()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .ok_or_else(|| format!("{k} = {:?} is not a number ≥ 0", v(k)))
        };
        let window = secs("window_s")?;
        let post_every = secs("post_every_s")?;
        if post_every > window {
            return Err(format!(
                "post_every_s = {} is longer than window_s = {}: posts would leave gaps",
                v("post_every_s"),
                v("window_s")
            ));
        }
        let clocks = list(v("clock_keys"));
        if let Some(bad) = clocks.iter().find(|c| !c.contains('/')) {
            return Err(format!("clock_keys names {bad:?}; each is table/key (time/utc)"));
        }
        let mut by_unit = vec![];
        for entry in list(v("noise_by_unit")) {
            let parsed = entry.split_once(':').and_then(|(unit, rest)| {
                let mut n = rest.split_whitespace().map(|x| x.parse::<f64>().ok().filter(|f| f.is_finite() && *f >= 0.0));
                match (n.next().flatten(), n.next().flatten(), n.next()) {
                    (Some(r), Some(a), None) if !unit.trim().is_empty() => Some((unit.trim().to_string(), r, a)),
                    _ => None,
                }
            });
            by_unit.push(parsed.ok_or_else(|| format!("noise_by_unit entry {entry:?} is not `unit: relative absolute`"))?);
        }
        let max_packet = v("max_packet_bytes")
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|b| *b >= 10 * 1024)
            .ok_or_else(|| format!("max_packet_bytes = {:?} is not a byte count ≥ 10240", v("max_packet_bytes")))?;
        let probe_kind = v("probe_kind").trim().to_string();
        ProbeTopics::build(&probe_kind, "host")
            .map_err(|e| format!("probe_kind = {probe_kind:?} is not a BareMetal address: {e}"))?;
        Ok(Settings {
            name: v("name").to_string(),
            interval: secs("interval")?,
            min_interval: secs("min_interval")?,
            probe_kind,
            keep_alive: secs("keep_alive")?,
            qos,
            tick: secs("tick_s")?,
            shutdown_grace: secs("shutdown_grace_s")?,
            pi_interval: match v("pi_interval_s").trim() {
                "0" => None,
                _ => Some(secs("pi_interval_s")?),
            },
            window,
            post_every,
            restate: secs("restate_s")?,
            noise: timeline::Noise {
                relative: fraction("noise_relative")?,
                absolute: fraction("noise_absolute")?,
                clocks,
                by_unit,
            },
            max_packet,
            session_interval: secs("session_interval_s")?,
            session_restate: secs("session_restate_s")?,
            screen_keep: secs("screen_keep_s")?,
            filters: telemetry::Filters {
                metrics,
                filesystems: list(v("filesystems")),
                exclude_interfaces: list(v("exclude_interfaces")),
            },
        })
    }

    /// The compiled-in config with `APK_PLUGIN_CONFIG`'s file laid over it —
    /// a key the file sets wins, a key it leaves out keeps the compiled value.
    pub fn load() -> Result<Self, String> {
        let overlay = std::env::var("APK_PLUGIN_CONFIG").ok().and_then(|p| std::fs::read_to_string(p).ok());
        Self::from_ini(&format!("{CONFIG_INI}\n{}", overlay.unwrap_or_default()))
    }

    /// This host's three topics, built by the contract.
    pub fn probe_topics(&self, hostname: &str) -> Result<ProbeTopics, TopicError> {
        ProbeTopics::build(&self.probe_kind, hostname)
    }
}

/// The three addresses this probe owns, under
/// `APK.audio/System/BareMetal/MonitorProbes/{probe_kind}/{hostname}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTopics {
    /// One sample, every `interval` — a stream leaf, not retained.
    pub telemetry: String,
    /// The online / offline document — retained, and the Will.
    pub status: String,
    /// Commands in — a stream leaf.
    pub control: String,
}

impl ProbeTopics {
    /// Under [`TARGET`]: `{probe_kind}/{hostname}`. The contract validates the
    /// kind and the host as address segments and the leaves against
    /// `BAREMETAL_STREAM_LEAVES`.
    pub fn build(probe_kind: &str, hostname: &str) -> Result<Self, TopicError> {
        let target = TARGET;
        let path: Vec<&str> = vec![probe_kind, hostname];
        let status_path: Vec<&str> = path.iter().copied().chain(["status"]).collect();
        Ok(ProbeTopics {
            telemetry: topics::baremetal_stream(target, &path, "telemetry")?,
            status: topics::baremetal(target, &status_path)?,
            control: topics::baremetal_stream(target, &path, "control")?,
        })
    }
}

/// A comma-separated config value as its items, blanks dropped.
fn list(raw: &str) -> Vec<String> {
    raw.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// The one status document, in one shape, for all three of its writers: the
/// live `online` on every connect, the Will, and the graceful goodbye.
///
/// `at` is the only key that cannot be shared. A Will is composed once,
/// before CONNECT, and fired by the broker arbitrarily later, so it carries no
/// `at` at all — omitted, not null, because a present-but-empty key reads as
/// one that failed (PLAN-852.01, PLAN-1012.01). `connected_at` is stamped once
/// before CONNECT and never restamped, so it is truthful on all three.
///
/// `v` is [`DOCUMENT_VERSION`]; `machine_id` and `mac` are the host's identity
/// (house rule: serial/MAC, never a name) — see [`identity`].
pub fn status_payload(
    status: &str,
    who: &Identity,
    probe: &str,
    connected_at: &str,
    at: Option<&str>,
    reason: Option<&str>,
) -> Value {
    let mut doc = json!({
        "v": DOCUMENT_VERSION,
        "status": status,
        "hostname": who.hostname,
        "machine_id": who.machine_id,
        "mac": who.mac,
        "probe": probe,
        "connected_at": connected_at,
    });
    if let Some(reason) = reason {
        doc["reason"] = json!(reason);
    }
    if let Some(at) = at {
        doc["at"] = json!(at);
    }
    doc
}

/// What a control message asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `refresh` or `ping`: publish a sample now, off the schedule.
    Refresh,
    /// `set_interval`: the new interval in whole seconds, before the floor.
    SetInterval(i64),
    /// Parsed, but not a word this probe knows — ignored, as the Python did.
    Unknown,
}

/// A control payload, the Python's vocabulary: `command` or `action`, and for
/// `set_interval` a `value` that is a number or a numeric string (truncated,
/// as Python's `int()` did). No `value` keeps the current interval.
pub fn parse_command(payload: &[u8], current: Duration) -> Result<Command, String> {
    let doc: Value = serde_json::from_slice(payload).map_err(|e| e.to_string())?;
    let word = doc.get("command").or_else(|| doc.get("action")).and_then(Value::as_str);
    Ok(match word {
        Some("refresh") | Some("ping") => Command::Refresh,
        Some("set_interval") => {
            let seconds = match doc.get("value") {
                None => current.as_secs() as i64,
                Some(Value::Number(n)) => n
                    .as_i64()
                    .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
                    .ok_or("value is not a number")?,
                Some(Value::String(s)) => s.trim().parse::<i64>().map_err(|e| format!("value {s:?}: {e}"))?,
                Some(Value::Bool(b)) => i64::from(*b),
                Some(other) => return Err(format!("value {other} is not a number")),
            };
            Command::SetInterval(seconds)
        }
        _ => Command::Unknown,
    })
}

/// What reaches the sampling loop from the other threads.
enum Wake {
    Connected,
    /// The session dropped. Nothing is handed to the client until the next
    /// `Connected`: rumqttc queues every request it cannot send and replays
    /// the queue on reconnect, so publishing into a dead session is how a
    /// reconnect loop became 6.4 GB of queued tables replayed on the bus
    /// (2026-11-06).
    Lost,
    Control(Vec<u8>),
}

/// The probe. Never returns while it is working; returns only when its config
/// will not load, which the runner turns into an exit.
pub fn run_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [desktop_monitor] config: {why}");
            apk_plugin_runner::loopback::fatal(format!("config: {why}"));
            return;
        }
    };
    let hostname = host::hostname();
    let who = Identity::of_this_host(hostname.clone());
    let ProbeTopics { telemetry: telemetry_topic, status: status_topic, control: control_topic } =
        match settings.probe_topics(&hostname) {
            Ok(t) => t,
            Err(why) => {
                // An empty or unaddressable kernel hostname: there is no topic
                // this host could be reported under, so say so and stop.
                apk_plugin_runner::elog!(error, "🛑 [desktop_monitor] hostname {hostname:?} is not a topic address: {why}");
                apk_plugin_runner::loopback::fatal(format!("hostname {hostname:?} is not a topic address: {why}"));
                return;
            }
        };

    // Stamped on the line above the Will because the Will must carry it and
    // is composed first; a Will is read only at CONNECT, so it cannot be
    // re-armed on a live session.
    let connected_at = host::local_iso_now();
    let will = status_payload("offline", &who, &settings.name, &connected_at, None, Some("connection_lost"));

    // The runner's one constructor (unique id, credentials); this probe adds
    // only what is its own: the keep-alive and the Will at its configured QoS.
    let mut options = Session::new(self_test::MODULE, "probe")
        .to(mqtt_host, mqtt_port)
        .keep_alive(settings.keep_alive)
        .max_packet(settings.max_packet)
        .options();
    options.set_last_will(LastWill::new(&status_topic, will.to_string(), settings.qos, true));
    let (client, mut connection) = Client::new(options, 64);
    println!("🚀 [desktop_monitor] {} on {hostname} → {mqtt_host}:{mqtt_port}", settings.name);

    let (wake_tx, wake) = mpsc::channel();
    // The DISCONNECT leaving the wire, which is what the goodbye waits for.
    let (flushed_tx, flushed) = mpsc::channel::<()>();
    {
        let control_topic = control_topic.clone();
        std::thread::spawn(move || {
            let mut backoff = apkaudio_contracts::broker_backoff::Backoff::new();
            let mut up = false;
            for event in connection.iter() {
                if let (Err(why), true) = (&event, up) {
                    up = false;
                    apk_plugin_runner::elog!(warn, "⚠️  [desktop_monitor] broker session lost: {why}");
                    if wake_tx.send(Wake::Lost).is_err() {
                        return;
                    }
                }
                let Some(event) = apkaudio_contracts::broker_backoff::step(
                    "desktop_monitor",
                    &mut backoff,
                    event,
                    |e| matches!(e, rumqttc::ConnectionError::ConnectionRefused(_)),
                ) else {
                    continue;
                };
                let message = match event {
                    Event::Incoming(Packet::ConnAck(_)) => {
                        up = true;
                        Wake::Connected
                    }
                    Event::Incoming(Packet::Publish(p)) if p.topic == control_topic => Wake::Control(p.payload.to_vec()),
                    Event::Outgoing(Outgoing::Disconnect) => {
                        let _ = flushed_tx.send(());
                        return;
                    }
                    _ => continue,
                };
                if wake_tx.send(message).is_err() {
                    return;
                }
            }
        });
    }

    // A STOP IS THE RUNNER'S (RP-01): it calls this between SIGTERM and its
    // exit 143, and bounds it by APK_PLUGIN_DRAIN_SECS; `shutdown_grace_s`
    // bounds it first.
    {
        let goodbye = Goodbye {
            client: client.clone(),
            status_topic: status_topic.clone(),
            qos: settings.qos,
            grace: settings.shutdown_grace,
            who: who.clone(),
            name: settings.name.clone(),
            connected_at: connected_at.clone(),
        };
        apk_plugin_runner::at_stop("desktop_monitor:goodbye", move || goodbye.say(&flushed));
    }

    // EVERY PUBLISH GOES THROUGH HERE: only into a live session, and never a
    // packet over the session's ceiling (which would kill the session, and a
    // killed session replays its queue — the 2026-11-06 storm).
    let max_packet = settings.max_packet;
    let send = |online: bool, topic: &str, retain: bool, payload: String| -> bool {
        if !online {
            return false;
        }
        // Fixed header (5) + topic length (2) + topic + packet id (2).
        let size = payload.len() + topic.len() + 9;
        if size > max_packet {
            apk_plugin_runner::elog!(warn, "⚠️  [desktop_monitor] {topic}: {size} B is over max_packet_bytes = {max_packet}; not sent");
            return apk_plugin_runner::loopback::published(false);
        }
        apk_plugin_runner::loopback::published(client.try_publish(topic, settings.qos, retain, payload).is_ok())
    };

    let mut sampler = telemetry::Sampler::new(who.clone(), settings.filters.clone());
    let mut interval = settings.interval;
    let mut next_due = Instant::now();
    let mut online = false;
    let publish = |sampler: &mut telemetry::Sampler, online: bool| {
        let doc = sampler.sample();
        if send(online, &telemetry_topic, false, doc.to_string()) {
            println!(
                "📊 [{}] Telemetry published to '{telemetry_topic}' (CPU: {}%, RAM: {}%)",
                host::local_clock(),
                doc.pointer("/cpu/overall_percent").unwrap_or(&Value::Null),
                doc.pointer("/memory/percent").unwrap_or(&Value::Null),
            );
        }
    };
    println!("🔄 [desktop_monitor] reporting every {}s", interval.as_secs_f64());

    // THE PI/{host} TREE (src/pi.rs): only the topics the vendored DATA.PI
    // manifests declare AND name this plugin for; the rest are said, once.
    let (pi_served, pi_refused) = match settings.pi_interval {
        Some(_) => pi::served(&hostname),
        None => (vec![], vec![]),
    };
    for why in &pi_refused {
        apk_plugin_runner::elog!(warn, "⚠️  [desktop_monitor] PI tree: not published — {why}");
    }
    let pi_every = settings.pi_interval.filter(|_| !pi_served.is_empty());
    // THE TIMELINE (src/timeline.rs): every sample of those tables, as deltas,
    // one retained post every post_every_s holding the last window_s.
    let timeline_topic = match pi_every {
        Some(_) => match topics::baremetal("PI", &[hostname.as_str(), apkaudio_contracts::baremetal_telemetry::TIMELINE_LEAF]) {
            Ok(t) => Some(t),
            Err(why) => {
                apk_plugin_runner::elog!(warn, "⚠️  [desktop_monitor] PI tree: no timeline — {why}");
                None
            }
        },
        None => None,
    };
    let mut pi_sampler = pi::PiSampler::new(
        who.clone(),
        &settings.name,
        settings.filters.exclude_interfaces.clone(),
        settings.filters.filesystems.clone(),
    );
    let mut history = timeline::Timeline::new(settings.window);
    let mut retained = timeline::Retained::default();
    let mut latest: Vec<(String, String, Vec<pi::Row>)> = vec![];
    let mut latest_at = SystemTime::now();
    let mut next_pi = Instant::now() + pi_every.unwrap_or(settings.tick);
    let mut next_post = Instant::now() + settings.post_every;
    if let Some(t) = &timeline_topic {
        println!(
            "🕰️ [desktop_monitor] timeline → {t}: the last {}s every {}s; a table is restated on change, or every {}s",
            settings.window.as_secs_f64(),
            settings.post_every.as_secs_f64(),
            settings.restate.as_secs_f64(),
        );
    }

    loop {
        apk_plugin_runner::tick();
        let now = Instant::now();
        if now >= next_due {
            publish(&mut sampler, online);
            if pi_every.is_some() {
                latest_at = SystemTime::now();
                latest = pi_sampler.sample(&pi_served);
                history.push(timeline::Sample {
                    at: latest_at,
                    tables: latest.iter().map(|(table, _, rows)| (table.clone(), timeline::readings(rows))).collect(),
                });
            }
            // From when it was due, not from now, so a slow sample does not
            // drift the schedule; a missed slot is skipped, never replayed.
            next_due += interval;
            if next_due <= now {
                next_due = now + interval;
            }
        }
        if let Some(every) = pi_every {
            if now >= next_pi {
                // A table goes out only when it moved beyond noise, or has not
                // been said for restate_s — never the same table every 30 s.
                if online {
                    let stamp = host::utc_iso_at(latest_at);
                    for (table, topic, rows) in &latest {
                        let readings = timeline::readings(rows);
                        if retained.due(table, &readings, latest_at, settings.restate, &settings.noise)
                            && send(online, topic, true, pi::table(pi_sampler.node(), &stamp, rows).to_string())
                        {
                            retained.sent(table, readings, latest_at);
                        }
                    }
                }
                next_pi = now + every;
            }
            if now >= next_post {
                if let (Some(topic), Some(post)) = (
                    &timeline_topic,
                    history.post(pi_sampler.node(), interval, settings.post_every, &settings.noise),
                ) {
                    send(online, topic, true, post.to_string());
                }
                next_post = now + settings.post_every;
            }
        }
        let mut wait = next_due.saturating_duration_since(Instant::now()).min(settings.tick);
        if pi_every.is_some() {
            wait = wait
                .min(next_pi.saturating_duration_since(Instant::now()))
                .min(next_post.saturating_duration_since(Instant::now()));
        }
        match wake.recv_timeout(wait) {
            Ok(Wake::Connected) => {
                online = true;
                let online_doc = status_payload(
                    "online",
                    &who,
                    &settings.name,
                    &connected_at,
                    Some(&host::local_iso_now()),
                    None,
                );
                send(online, &status_topic, true, online_doc.to_string());
                let _ = client.try_subscribe(&control_topic, settings.qos);
                // A fresh session restates every retained PI table, and posts
                // the timeline, at once.
                retained.forget();
                next_pi = Instant::now();
                next_post = Instant::now();
                println!("⚡ [desktop_monitor] connected; status → {status_topic}, control ← {control_topic}");
            }
            Ok(Wake::Lost) => online = false,
            Ok(Wake::Control(payload)) => match parse_command(&payload, interval) {
                Ok(Command::Refresh) => publish(&mut sampler, online),
                Ok(Command::SetInterval(seconds)) => {
                    let floor = settings.min_interval.as_secs_f64();
                    interval = Duration::from_secs_f64((seconds as f64).max(floor));
                    println!("⏱️ [desktop_monitor] interval now {}s", interval.as_secs_f64());
                }
                Ok(Command::Unknown) => {
                    println!("📩 [desktop_monitor] control: {}", String::from_utf8_lossy(&payload));
                }
                Err(why) => apk_plugin_runner::elog!(warn, "⚠️  [desktop_monitor] control payload not understood: {why}"),
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// What the goodbye needs, owned, so the runner's drain thread can say it.
struct Goodbye {
    client: Client,
    status_topic: String,
    qos: QoS,
    grace: Duration,
    who: Identity,
    name: String,
    connected_at: String,
}

impl Goodbye {
    /// The one offline document that can be stamped: it is written at the
    /// actual moment of leaving, so its `at` is a truthful time of death.
    /// Returns once the DISCONNECT is on the wire or `grace` has passed; the
    /// runner exits after it.
    fn say(self, flushed: &mpsc::Receiver<()>) {
        println!("🛑 [desktop_monitor] stopping");
        let goodbye = status_payload(
            "offline",
            &self.who,
            &self.name,
            &self.connected_at,
            Some(&host::local_iso_now()),
            Some("graceful_shutdown"),
        );
        apk_plugin_runner::loopback::published(self.client.try_publish(&self.status_topic, self.qos, true, goodbye.to_string()).is_ok());
        // Requests leave in order, so the goodbye is on the wire before the
        // DISCONNECT that follows it — which is also what stops the broker
        // firing the Will. Waiting for that DISCONNECT is waiting for the goodbye.
        let _ = self.client.try_disconnect();
        match flushed.recv_timeout(self.grace) {
            Ok(()) => println!("👋 [desktop_monitor] shut down cleanly"),
            Err(_) => apk_plugin_runner::elog!(warn, "⚠️  [desktop_monitor] the goodbye did not leave within {:?}", self.grace),
        }
    }
}

#[cfg(test)]
mod tests {
    /// The manifest the binary compiles in parses, declares the loopback port
    /// and lists every key of config.ini's [desktop_monitor] as read (ROAD-3478).
    #[test]
    fn the_compiled_in_manifest_parses_and_reads_every_config_key() {
        let manifest = apkaudio_contracts::embedded_manifest!().expect("agent.toml parses");
        assert_eq!(manifest.name, "desktop_monitor");
        assert_eq!(manifest.telemetry_port, 8198);
        let config = apk_plugin_runner::ini_to_json(include_str!("../config.ini"));
        let keys: Vec<&str> = config["desktop_monitor"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(manifest.unread_config_keys(keys), Some(0), "a [desktop_monitor] key nothing reads");
    }

    use super::*;

    #[test]
    fn the_shipped_config_loads_and_names_the_python_topics() {
        let s = Settings::from_ini(CONFIG_INI).expect("config.ini carries every key");
        let t = s.probe_topics("APK-Shop").unwrap();
        let base = "APK.audio/System/BareMetal/MonitorProbes/LinuxDesktop/APK-Shop";
        assert_eq!(t.telemetry, format!("{base}/telemetry"));
        assert_eq!(t.status, format!("{base}/status"));
        assert_eq!(t.control, format!("{base}/control"));
        // The same addresses the contract's own builders mint.
        assert_eq!(
            t.telemetry,
            topics::baremetal_stream("MonitorProbes", &["LinuxDesktop", "APK-Shop"], "telemetry").unwrap()
        );
        assert_eq!(s.interval, Duration::from_secs(5));
        assert_eq!(s.filters.metrics.len(), telemetry::SECTIONS.len());
        assert!(s.tick < Duration::from_secs(120), "the tick must beat the runner's stall window");
    }

    #[test]
    fn the_shipped_config_posts_a_minute_every_half_minute_and_lifts_the_packet_ceiling() {
        let s = Settings::from_ini(CONFIG_INI).unwrap();
        assert_eq!((s.window, s.post_every), (Duration::from_secs(60), Duration::from_secs(30)));
        assert!(s.restate < Duration::from_secs(300), "inside the readers' five-minute trust window");
        assert!(s.noise.is_clock("time", "utc"));
        assert_eq!(s.noise.by_unit, [("B/s".to_string(), 0.5, 1024.0)]);
        assert!(s.max_packet > 10 * 1024, "rumqttc's 10 KiB is what killed the session");
    }

    #[test]
    fn a_post_less_often_than_its_window_is_refused() {
        let text = CONFIG_INI.replace("post_every_s = 30", "post_every_s = 90");
        assert!(Settings::from_ini(&text).unwrap_err().contains("post_every_s"));
        let text = CONFIG_INI.replace("clock_keys = time/utc", "clock_keys = utc");
        assert!(Settings::from_ini(&text).unwrap_err().contains("clock_keys"));
        let text = CONFIG_INI.replace("noise_by_unit = B/s: 0.5 1024", "noise_by_unit = B/s 0.5");
        assert!(Settings::from_ini(&text).unwrap_err().contains("noise_by_unit"));
        let text = CONFIG_INI.replace("max_packet_bytes = 1048576", "max_packet_bytes = 100");
        assert!(Settings::from_ini(&text).unwrap_err().contains("max_packet_bytes"));
    }

    #[test]
    fn a_missing_key_is_named_not_defaulted() {
        let err = Settings::from_ini("[desktop_monitor]\ninterval = 5\n").unwrap_err();
        assert!(err.contains("probe_kind"), "{err}");
    }

    #[test]
    fn an_overlay_key_wins_and_the_rest_survive() {
        let s = Settings::from_ini(&format!("{CONFIG_INI}\n[desktop_monitor]\ninterval = 12\n")).unwrap();
        assert_eq!(s.interval, Duration::from_secs(12));
        assert_eq!(s.probe_kind, "LinuxDesktop");
    }

    #[test]
    fn the_target_is_the_contract_s() {
        assert!(topics::BAREMETAL_TARGETS.contains(&TARGET));
    }

    #[test]
    fn a_probe_kind_the_grammar_refuses_is_a_config_error() {
        // A kind that is two segments, or carries a space.
        let text = CONFIG_INI.replace("probe_kind = LinuxDesktop", "probe_kind = Linux/Desktop");
        assert!(Settings::from_ini(&text).unwrap_err().contains("probe_kind"));
        let text = CONFIG_INI.replace("probe_kind = LinuxDesktop", "probe_kind = Linux Desktop");
        assert!(Settings::from_ini(&text).is_err());
        // An empty host has no address.
        let s = Settings::from_ini(CONFIG_INI).unwrap();
        assert!(s.probe_topics("").is_err());
    }

    #[test]
    fn a_metric_that_is_not_a_section_is_refused() {
        let text = CONFIG_INI.replace("metrics = ", "metrics = gpu, ");
        assert!(Settings::from_ini(&text).unwrap_err().contains("gpu"));
    }

    /// The status document's fixed shape, from the same vector file as the
    /// telemetry's: required keys always, the optional pair only as declared.
    #[test]
    fn the_status_document_is_the_declared_shape() {
        use crate::telemetry::tests::{keys, strings, VECTORS};
        let declared: serde_json::Value = serde_json::from_str(VECTORS).unwrap();
        let who = Identity { hostname: "h".into(), machine_id: Some("0".repeat(31) + "1"), mac: Some("aa:bb:cc:dd:ee:ff".into()) };
        let online = status_payload("online", &who, "p", "T0", Some("T1"), None);
        let mut want = strings(&declared["status"]["required"]);
        want.push("at".into());
        want.sort();
        assert_eq!(keys(&online), want);
        let will = status_payload("offline", &who, "p", "T0", None, Some("connection_lost"));
        let mut want = strings(&declared["status"]["required"]);
        want.push("reason".into());
        want.sort();
        assert_eq!(keys(&will), want);
        assert_eq!(strings(&declared["status"]["optional"]), ["at", "reason"]);
        assert_eq!(online["v"], json!(DOCUMENT_VERSION));
        assert_eq!(online["mac"], "aa:bb:cc:dd:ee:ff");
    }

    #[test]
    fn the_will_carries_no_at_and_the_goodbye_does() {
        let h = Identity::named("h");
        let will = status_payload("offline", &h, "Linux Desktop Monitor", "T0", None, Some("connection_lost"));
        assert!(will.get("at").is_none());
        assert_eq!(will["reason"], "connection_lost");
        assert_eq!(will["probe"], "Linux Desktop Monitor");
        let online = status_payload("online", &h, "p", "T0", Some("T1"), None);
        assert_eq!(online["at"], "T1");
        assert!(online.get("reason").is_none());
        assert_eq!(online["connected_at"], "T0");
    }

    #[test]
    fn control_speaks_the_pythons_vocabulary() {
        let five = Duration::from_secs(5);
        assert_eq!(parse_command(br#"{"command":"refresh"}"#, five), Ok(Command::Refresh));
        assert_eq!(parse_command(br#"{"action":"ping"}"#, five), Ok(Command::Refresh));
        assert_eq!(parse_command(br#"{"command":"set_interval","value":10}"#, five), Ok(Command::SetInterval(10)));
        assert_eq!(parse_command(br#"{"command":"set_interval","value":"3"}"#, five), Ok(Command::SetInterval(3)));
        assert_eq!(parse_command(br#"{"command":"set_interval","value":2.9}"#, five), Ok(Command::SetInterval(2)));
        assert_eq!(parse_command(br#"{"command":"set_interval"}"#, five), Ok(Command::SetInterval(5)));
        assert_eq!(parse_command(br#"{"command":"dance"}"#, five), Ok(Command::Unknown));
        assert!(parse_command(b"1", five).is_ok(), "a bare number is JSON with no command");
        assert!(parse_command(b"not json", five).is_err());
    }
}
