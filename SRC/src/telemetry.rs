// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The telemetry document — one sample of the host, in the shape the bus
//! already reads.
//!
//! Owns: the counters carried between samples (CPU ticks, network and disk
//! bytes) and the JSON document built from a sample. Must not: publish it.
//!
//! WHY THE SHAPE IS FROZEN
//!
//! `…/MonitorProbes/LinuxDesktop/<host>/telemetry` was written by the Python
//! probe for months, and readers key into it by path — the multiviewer's
//! feeds (`cpu.load_avg.15m`), the NMOS bridge's element catalogue. Every key
//! and every nesting level here is the Python one. The one key that could not
//! come across is `os.python_version`: there is no Python, and a version
//! string of a runtime that is not running would be a lie. It is left out
//! rather than faked.
//!
//! WHY `metrics` DROPS WHOLE SECTIONS
//!
//! A reader that finds `cpu` finds all of `cpu`. Leaving out a section
//! entirely is something every consumer already survives (a gap, not a
//! zero); leaving out a key inside one would be a shape nobody has seen.

use crate::host;
use crate::procfs::{self, round_to, CpuTimes, Memory, Swap};
use serde_json::{json, Map, Value};
use std::time::Instant;

/// The top-level sections a sample can carry, by the key they are published
/// under. `timestamp` and `hostname` are identity, not metrics, and are
/// always present.
pub const SECTIONS: [&str; 7] = ["os", "cpu", "memory", "swap", "storage", "network", "processes"];

/// What a sample leaves out or narrows — the `config.ini` half of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    /// Sections to include; see [`SECTIONS`].
    pub metrics: Vec<String>,
    /// Filesystem types reported under `storage.partitions`; empty is every
    /// device-backed type.
    pub filesystems: Vec<String>,
    /// Interfaces left out of `network.interfaces` and `network.io_rate`.
    pub exclude_interfaces: Vec<String>,
}

impl Filters {
    fn wants(&self, section: &str) -> bool {
        self.metrics.iter().any(|m| m == section)
    }
}

/// The counters a rate or a percentage is measured against.
pub struct Sampler {
    who: crate::identity::Identity,
    filters: Filters,
    last_time: Instant,
    last_stat: procfs::Stat,
    last_net: Option<(u64, u64)>,
    last_disk: Option<(u64, u64)>,
}

impl Sampler {
    /// Primed now, so the first sample is a rate over the time since start —
    /// psutil did the same by remembering the counters at import.
    pub fn new(who: crate::identity::Identity, filters: Filters) -> Self {
        Sampler {
            who,
            last_time: Instant::now(),
            last_stat: host::stat(),
            last_net: host::net_totals(&filters.exclude_interfaces),
            last_disk: host::disk_totals(),
            filters,
        }
    }

    /// One sample, and the counters moved on to it.
    pub fn sample(&mut self) -> Value {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_time).as_secs_f64().max(0.001);
        self.last_time = now;

        let stat = host::stat();
        // WHAT IS WATCHED, counted for the loopback telemetry (ROAD-3478): the
        // host itself. One sample whose /proc/stat read answered (any CPU line
        // parsed) is one packet; a sample of an unreadable /proc is not.
        if !stat.cores.is_empty() {
            apk_plugin_runner::loopback::packet_received();
        }
        let net = host::net_totals(&self.filters.exclude_interfaces);
        let disk = host::disk_totals();

        let mut doc = Map::new();
        doc.insert("v".into(), json!(crate::DOCUMENT_VERSION));
        doc.insert("timestamp".into(), json!(host::local_iso_now()));
        doc.insert("hostname".into(), json!(self.who.hostname));
        // IDENTITY, not address (house rule): see `identity`.
        doc.insert("machine_id".into(), json!(self.who.machine_id));
        doc.insert("mac".into(), json!(self.who.mac));

        if self.filters.wants("os") {
            let (system, release, machine) = host::uname();
            let uptime = stat
                .boot_time
                .map(|boot| round_to(unix_now_f64() - boot as f64, 2))
                .unwrap_or(0.0);
            doc.insert(
                "os".into(),
                json!({ "system": system, "release": release, "architecture": machine, "uptime_sec": uptime }),
            );
        }
        if self.filters.wants("cpu") {
            let (l1, l5, l15) = host::loadavg();
            let frequency = host::cpu_frequency()
                .map(|(cur, min, max)| {
                    json!({ "current_mhz": round_to(cur, 2), "min_mhz": round_to(min, 2), "max_mhz": round_to(max, 2) })
                })
                .unwrap_or_else(|| json!({}));
            doc.insert(
                "cpu".into(),
                json!({
                    "overall_percent": procfs::cpu_percent(self.last_stat.overall, stat.overall),
                    "cores_percent": per_core(&self.last_stat.cores, &stat.cores),
                    "core_count": stat.cores.len(),
                    "physical_cores": host::physical_cores(),
                    "load_avg": { "1m": l1, "5m": l5, "15m": l15 },
                    "frequency": frequency,
                    "temperatures": host::temperatures(),
                }),
            );
        }
        if self.filters.wants("memory") || self.filters.wants("swap") {
            let info = host::meminfo();
            if self.filters.wants("memory") {
                doc.insert("memory".into(), memory_json(&Memory::from_meminfo(&info)));
            }
            if self.filters.wants("swap") {
                doc.insert("swap".into(), swap_json(&Swap::from_meminfo(&info)));
            }
        }
        if self.filters.wants("storage") {
            let partitions: Vec<Value> = host::partitions(&self.filters.filesystems)
                .into_iter()
                .map(|p| {
                    json!({
                        "device": p.mount.device,
                        "mountpoint": p.mount.mountpoint,
                        "fstype": p.mount.fstype,
                        "total_gb": gb(p.total),
                        "used_gb": gb(p.used),
                        "free_gb": gb(p.free),
                        "percent": p.percent,
                    })
                })
                .collect();
            let (read, write) = rate(self.last_disk, disk, elapsed);
            doc.insert(
                "storage".into(),
                json!({ "partitions": partitions, "io_rate": { "read_bytes_sec": read, "write_bytes_sec": write } }),
            );
        }
        if self.filters.wants("network") {
            let (rx, tx) = rate(self.last_net, net, elapsed);
            doc.insert(
                "network".into(),
                json!({
                    "interfaces": host::ipv4_by_interface(&self.filters.exclude_interfaces),
                    "io_rate": { "rx_bytes_sec": rx, "tx_bytes_sec": tx },
                }),
            );
        }
        if self.filters.wants("processes") {
            doc.insert("processes".into(), json!({ "total_count": host::process_count() }));
        }

        self.last_stat = stat;
        self.last_net = net;
        self.last_disk = disk;
        Value::Object(doc)
    }
}

/// Each core's busy share against the same core last time. A core that came
/// online since (no previous reading) is measured from zero, which reads as
/// its lifetime average — psutil did the same.
fn per_core(before: &[CpuTimes], after: &[CpuTimes]) -> Vec<f64> {
    after
        .iter()
        .enumerate()
        .map(|(i, now)| procfs::cpu_percent(before.get(i).copied().unwrap_or_default(), *now))
        .collect()
}

/// Bytes a second between two counter pairs, two decimals. Either side
/// missing is the Python's integer `0` — a reader already sees that on the
/// first sample of a host with no counters.
fn rate(before: Option<(u64, u64)>, after: Option<(u64, u64)>, elapsed: f64) -> (Value, Value) {
    match (before, after) {
        (Some(b), Some(a)) => (
            json!(round_to(a.0.wrapping_sub(b.0) as i64 as f64 / elapsed, 2)),
            json!(round_to(a.1.wrapping_sub(b.1) as i64 as f64 / elapsed, 2)),
        ),
        _ => (json!(0), json!(0)),
    }
}

const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

fn mb(bytes: u64) -> f64 {
    round_to(bytes as f64 / MIB, 2)
}

fn gb(bytes: u64) -> f64 {
    round_to(bytes as f64 / GIB, 2)
}

pub fn memory_json(m: &Memory) -> Value {
    json!({ "total_mb": mb(m.total), "available_mb": mb(m.available), "used_mb": mb(m.used), "percent": m.percent })
}

pub fn swap_json(s: &Swap) -> Value {
    json!({ "total_mb": mb(s.total), "used_mb": mb(s.used), "percent": s.percent })
}

fn unix_now_f64() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn all() -> Filters {
        Filters { metrics: SECTIONS.iter().map(|s| s.to_string()).collect(), ..Filters::default() }
    }

    /// The paths the bus's readers key into are all there — the multiviewer's
    /// `cpu.load_avg.15m` above all.
    #[test]
    fn a_sample_has_every_key_the_python_published() {
        let doc = Sampler::new(crate::identity::Identity::named("bench"), all()).sample();
        for path in [
            "/timestamp", "/hostname", "/os/system", "/os/release", "/os/architecture", "/os/uptime_sec",
            "/cpu/overall_percent", "/cpu/cores_percent", "/cpu/core_count", "/cpu/physical_cores",
            "/cpu/load_avg/1m", "/cpu/load_avg/5m", "/cpu/load_avg/15m", "/cpu/frequency", "/cpu/temperatures",
            "/memory/total_mb", "/memory/available_mb", "/memory/used_mb", "/memory/percent",
            "/swap/total_mb", "/swap/used_mb", "/swap/percent",
            "/storage/partitions", "/storage/io_rate/read_bytes_sec", "/storage/io_rate/write_bytes_sec",
            "/network/interfaces", "/network/io_rate/rx_bytes_sec", "/network/io_rate/tx_bytes_sec",
            "/processes/total_count",
        ] {
            assert!(doc.pointer(path).is_some(), "missing {path}");
        }
        assert_eq!(doc["hostname"], "bench");
    }

    /// THE FIXED DOCUMENT (audit 2026-10-30): the exact key set of every
    /// section, read from `vectors/probe_documents.json` — the file the
    /// multiviewer and the NMOS bridge can test against. A renamed or added
    /// key fails here, not in a consumer.
    #[test]
    fn the_telemetry_document_is_the_declared_shape() {
        let declared: Value = serde_json::from_str(VECTORS).unwrap();
        assert_eq!(declared["version"], json!(crate::DOCUMENT_VERSION));
        let doc = Sampler::new(crate::identity::Identity::named("bench"), all()).sample();
        assert_eq!(keys(&doc), strings(&declared["telemetry"]["top"]));
        for (section, want) in declared["telemetry"]["sections"].as_object().unwrap() {
            assert_eq!(keys(&doc[section]), strings(want), "section {section}");
        }
        for (path, want) in declared["telemetry"]["nested"].as_object().unwrap() {
            assert_eq!(keys(doc.pointer(path).unwrap()), strings(want), "{path}");
        }
        assert_eq!(doc["v"], json!(1));
    }

    pub(crate) const VECTORS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/vectors/probe_documents.json"));

    pub(crate) fn keys(v: &Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        k.sort();
        k
    }

    pub(crate) fn strings(v: &Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect();
        k.sort();
        k
    }

    #[test]
    fn a_section_left_out_of_metrics_is_absent_not_empty() {
        let filters = Filters { metrics: vec!["memory".into()], ..Filters::default() };
        let doc = Sampler::new(crate::identity::Identity::named("bench"), filters).sample();
        assert!(doc.get("memory").is_some());
        assert!(doc.get("cpu").is_none());
        assert!(doc.get("timestamp").is_some(), "identity is not a metric");
    }

    #[test]
    fn a_rate_is_bytes_a_second_and_a_missing_side_is_integer_zero() {
        let (rx, tx) = rate(Some((1000, 0)), Some((3000, 500)), 2.0);
        assert_eq!((rx, tx), (json!(1000.0), json!(250.0)));
        assert_eq!(rate(None, Some((1, 1)), 1.0), (json!(0), json!(0)));
    }
}
