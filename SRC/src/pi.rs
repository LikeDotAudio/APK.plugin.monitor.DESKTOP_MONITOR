// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The first publisher of DATA.PI's `APK.audio/System/BareMetal/PI/{host}`
//! tree — the IDENTITY, HOST, TIME and NETWORK domains, the four that hold on
//! any Linux host (a Pi or this workstation).
//!
//! WHAT IS PUBLISHED IS WHAT THE READER ACCEPTS. Every topic below is minted
//! by the contract (`topics::baremetal("PI", …)`) and then bound to its
//! manifest by `apkaudio-ocabin` over the vendored DATA.PI slice
//! (`pi-tree/`). A topic whose manifest is not there, or does not name this
//! plugin as its `implemented_by`, is not published — see [`served`].
//!
//! THE PAYLOAD IS THE MANIFESTS' OWN: each declares a `Telemetry` OcaTable
//! with headers `node · key · value · unit · quality · last_seen` on its
//! topic, which is the contract's `BareMetalTelemetry` row table — a bare JSON
//! array, RETAINED, one row per reading. `quality` is left out: the contract
//! keeps it an open string with no vocabulary yet, and this does not invent one.
//! `last_seen` (UTC) is what lets a reader decay a row nobody restates.
use crate::host;
use crate::identity::Identity;
use apkaudio_contracts::topics;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// What the served manifests' `implemented_by` names.
pub const PUBLISHER: &str = "PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR";

/// The module paths under `PI/{host}/` this plugin fills, and nothing else.
pub const SERVED: [&[&str]; 7] = [
    &["identity", "device_manifest"],
    &["host"],
    &["host", "filesystem_layout"],
    &["time"],
    &["network", "interfaces_and_vlans"],
    &["network", "bandwidth_monitor"],
    &["network", "dns_resolver"],
];

/// One reading: a row without its node and stamp.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub value: Value,
    pub unit: Option<&'static str>,
}

fn row(key: impl Into<String>, value: impl Into<Value>, unit: Option<&'static str>) -> Row {
    Row { key: key.into(), value: value.into(), unit }
}

/// The retained table: `[{node, key, value, unit?, last_seen}, …]`.
pub fn table(node: &str, last_seen: &str, rows: &[Row]) -> Value {
    Value::Array(
        rows.iter()
            .map(|r| {
                let mut o = json!({"node": node, "key": r.key, "value": r.value, "last_seen": last_seen});
                if let Some(u) = r.unit {
                    o["unit"] = json!(u);
                }
                o
            })
            .collect(),
    )
}

/// The served topics for `host`, each checked against the vendored tree:
/// `(module path, concrete topic)`. A path the reader does not accept as
/// declared — absent, or not naming [`PUBLISHER`] — is returned in the error
/// list instead, and is not published.
pub fn served(host: &str) -> (Vec<(&'static [&'static str], String)>, Vec<String>) {
    let tree = apkaudio_desktop_monitor_pi_tree::TREE;
    let modules = match tree.read() {
        Ok(m) => m,
        Err(why) => return (vec![], vec![format!("the vendored PI tree does not read: {why}")]),
    };
    let (mut ok, mut refused) = (vec![], vec![]);
    for path in SERVED {
        let mut segments = vec![host];
        segments.extend_from_slice(path);
        let topic = match topics::baremetal("PI", &segments) {
            Ok(t) => t,
            Err(e) => {
                refused.push(format!("PI/{host}/{}: {e:?}", path.join("/")));
                continue;
            }
        };
        let declared = format!("{}/{}", tree.topic_root().unwrap_or_default(), path.join("/"));
        match tree.bind(&modules, &topic) {
            Some(m) if m.topic == declared && m.implemented_by.as_deref().is_some_and(|by| by.contains(PUBLISHER)) => {
                ok.push((path, topic))
            }
            Some(m) if m.topic == declared => refused.push(format!("{topic}: {} does not name {PUBLISHER}", m.path)),
            _ => refused.push(format!("{topic}: no manifest declares it")),
        }
    }
    (ok, refused)
}

/// `nameserver` / `search` lines of a resolv.conf as rows.
pub fn resolver_rows(text: &str) -> Vec<Row> {
    let mut rows = vec![];
    let (mut ns, mut search) = (0, 0);
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#') && !l.starts_with(';')) {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("nameserver") => {
                if let Some(addr) = words.next() {
                    rows.push(row(format!("nameserver.{ns}"), addr, None));
                    ns += 1;
                }
            }
            Some("search") | Some("domain") => {
                for d in words {
                    rows.push(row(format!("search.{search}"), d, None));
                    search += 1;
                }
            }
            _ => {}
        }
    }
    rows
}

/// Per-interface byte rates between two counter reads, rounded to 2 places.
pub fn rate_rows(before: &BTreeMap<String, (u64, u64)>, now: &BTreeMap<String, (u64, u64)>, elapsed_s: f64) -> Vec<Row> {
    let mut rows = vec![];
    for (name, (rx, tx)) in now {
        let (prx, ptx) = before.get(name).copied().unwrap_or((*rx, *tx));
        let per = |a: u64, b: u64| crate::procfs::round_to(a.wrapping_sub(b) as i64 as f64 / elapsed_s.max(0.001), 2);
        rows.push(row(format!("{name}.rx"), per(*rx, prx), Some("B/s")));
        rows.push(row(format!("{name}.tx"), per(*tx, ptx), Some("B/s")));
    }
    rows
}

/// The readings, kept between samples for the rates.
pub struct PiSampler {
    who: Identity,
    probe: String,
    exclude: Vec<String>,
    filesystems: Vec<String>,
    last_net: BTreeMap<String, (u64, u64)>,
    last_time: Instant,
}

impl PiSampler {
    pub fn new(who: Identity, probe: &str, exclude: Vec<String>, filesystems: Vec<String>) -> Self {
        PiSampler { last_net: host::net_by_interface(&exclude), last_time: Instant::now(), who, probe: probe.into(), exclude, filesystems }
    }

    /// The rows of one served module path.
    fn rows(&mut self, path: &[&str]) -> Vec<Row> {
        match path {
            ["identity", "device_manifest"] => {
                let (system, release, machine) = host::uname();
                let mut r = vec![row("hostname", self.who.hostname.clone(), None)];
                r.push(row("machine_id", self.who.machine_id.clone(), None));
                r.push(row("mac", self.who.mac.clone(), None));
                r.push(row("model", host::hardware_model(), None));
                r.push(row("os.system", system, None));
                r.push(row("os.release", release, None));
                r.push(row("os.architecture", machine, None));
                r.push(row("probe", self.probe.clone(), None));
                r.push(row("probe_version", env!("CARGO_PKG_VERSION"), None));
                r
            }
            ["host"] => {
                let (l1, l5, l15) = host::loadavg();
                let info = host::meminfo();
                let mem = crate::procfs::Memory::from_meminfo(&info);
                let swap = crate::procfs::Swap::from_meminfo(&info);
                vec![
                    row("uptime", host::uptime_s().map(|u| crate::procfs::round_to(u, 0)), Some("s")),
                    row("load.1m", l1, None),
                    row("load.5m", l5, None),
                    row("load.15m", l15, None),
                    row("cpu.cores", host::stat().cores.len(), None),
                    row("memory.used", mem.percent, Some("%")),
                    row("swap.used", swap.percent, Some("%")),
                    row("processes", host::process_count(), None),
                ]
            }
            ["host", "filesystem_layout"] => host::partitions(&self.filesystems)
                .into_iter()
                .flat_map(|p| {
                    let m = p.mount.mountpoint.clone();
                    [
                        row(format!("{m}.fstype"), p.mount.fstype.clone(), None),
                        row(format!("{m}.size"), crate::procfs::round_to(p.total as f64 / 1e9, 2), Some("GB")),
                        row(format!("{m}.used"), p.percent, Some("%")),
                    ]
                })
                .collect(),
            ["time"] => {
                let mut r = vec![row("utc", host::utc_iso_now(), None)];
                match host::clock_discipline() {
                    Some((synced, max_us, est_us)) => {
                        r.push(row("synchronised", synced, None));
                        r.push(row("max_error", max_us, Some("us")));
                        r.push(row("est_error", est_us, Some("us")));
                    }
                    None => r.push(row("synchronised", Value::Null, None)),
                }
                r
            }
            ["network", "interfaces_and_vlans"] => {
                let ipv4 = host::ipv4_by_interface(&self.exclude);
                host::interfaces(&self.exclude)
                    .into_iter()
                    .flat_map(|i| {
                        let n = i.name.clone();
                        vec![
                            row(format!("{n}.state"), i.operstate, None),
                            row(format!("{n}.mac"), i.mac, None),
                            row(format!("{n}.mtu"), i.mtu, None),
                            row(format!("{n}.speed"), i.speed_mbps, Some("Mb/s")),
                            row(format!("{n}.ipv4"), ipv4.get(&n).map(|a| a.join(", ")), None),
                        ]
                    })
                    .collect()
            }
            ["network", "bandwidth_monitor"] => {
                let now = host::net_by_interface(&self.exclude);
                let elapsed = self.last_time.elapsed().as_secs_f64();
                let rows = rate_rows(&self.last_net, &now, elapsed);
                self.last_net = now;
                self.last_time = Instant::now();
                rows
            }
            ["network", "dns_resolver"] => host::resolv_conf().map(|t| resolver_rows(&t)).unwrap_or_default(),
            _ => vec![],
        }
    }

    /// One read of every served module: `(table, topic, rows)`, where `table`
    /// is the module path (`network/bandwidth_monitor`) — the timeline's name
    /// for the leaf.
    pub fn sample(&mut self, served: &[(&'static [&'static str], String)]) -> Vec<(String, String, Vec<Row>)> {
        served.iter().map(|(path, topic)| (path.join("/"), topic.clone(), self.rows(path))).collect()
    }

    /// The node every row names.
    pub fn node(&self) -> &str {
        &self.who.hostname
    }

    /// One retained table per served topic: `(topic, payload)`.
    pub fn documents(&mut self, served: &[(&'static [&'static str], String)]) -> Vec<(String, String)> {
        let stamp = host::utc_iso_now();
        let node = self.who.hostname.clone();
        self.sample(served)
            .into_iter()
            .map(|(_, topic, rows)| (topic, table(&node, &stamp, &rows).to_string()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apkaudio_contracts::r#gen::bare_metal_telemetry::BareMetalTelemetry;

    /// Every served topic binds to its own manifest, which names this plugin.
    #[test]
    fn every_served_topic_is_declared_and_names_this_plugin() {
        let (ok, refused) = served("bench");
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(ok.len(), SERVED.len());
        assert_eq!(ok[0].1, "APK.audio/System/BareMetal/PI/bench/identity/device_manifest");
    }

    /// And the other way round: no manifest names this plugin that it does
    /// not serve — the `implemented_by` claim and the code are one list.
    #[test]
    fn the_manifests_naming_this_plugin_are_exactly_the_served_ones() {
        let tree = apkaudio_desktop_monitor_pi_tree::TREE;
        let root = tree.topic_root().unwrap();
        let mut claimed: Vec<String> = tree
            .read()
            .unwrap()
            .into_iter()
            .filter(|m| m.implemented_by.as_deref().is_some_and(|by| by.contains(PUBLISHER)))
            .map(|m| m.topic)
            .collect();
        claimed.sort();
        let mut served: Vec<String> = SERVED.iter().map(|p| format!("{root}/{}", p.join("/"))).collect();
        served.sort();
        assert_eq!(claimed, served);
    }

    /// A host the grammar refuses publishes nothing.
    #[test]
    fn an_unaddressable_host_is_refused() {
        let (ok, refused) = served("a b");
        assert!(ok.is_empty());
        assert_eq!(refused.len(), SERVED.len());
    }

    /// A live sample of this host is the contract's row table on every topic.
    #[test]
    fn every_document_is_a_bare_metal_telemetry_table() {
        let (ok, _) = served("bench");
        let mut s = PiSampler::new(Identity::named("bench"), "Linux Desktop Monitor", vec![], vec![]);
        let docs = s.documents(&ok);
        assert_eq!(docs.len(), SERVED.len());
        for (topic, payload) in &docs {
            let rows: BareMetalTelemetry = serde_json::from_str(payload).unwrap_or_else(|e| panic!("{topic}: {e}: {payload}"));
            assert!(rows.0.iter().all(|r| r.node.as_str() == "bench"), "{topic}");
        }
        let by = |leaf: &str| docs.iter().find(|(t, _)| t.ends_with(leaf)).map(|(_, p)| p.clone()).unwrap();
        assert!(by("/device_manifest").contains("\"key\":\"hostname\""));
        assert!(by("/time").contains("\"key\":\"utc\""));
        assert!(by("/host").contains("\"key\":\"load.1m\""));
    }

    /// Two live samples of this host make a timeline the contract reads,
    /// carrying every served table in its baseline.
    #[test]
    fn a_live_timeline_is_the_contracts_shape() {
        use crate::timeline::{Noise, Sample, Timeline, readings};
        use apkaudio_contracts::r#gen::bare_metal_timeline::BareMetalTimeline;
        use std::time::{Duration, SystemTime};
        let (ok, _) = served("bench");
        let mut s = PiSampler::new(Identity::named("bench"), "Linux Desktop Monitor", vec![], vec![]);
        let mut t = Timeline::new(Duration::from_secs(60));
        for i in 0..2 {
            let tables = s.sample(&ok).into_iter().map(|(table, _, rows)| (table, readings(&rows))).collect();
            t.push(Sample { at: SystemTime::now() + Duration::from_secs(i * 5), tables });
        }
        let noise = Noise { relative: 0.05, absolute: 0.01, clocks: vec!["time/utc".into()], by_unit: vec![] };
        let post = t.post(s.node(), Duration::from_secs(5), Duration::from_secs(30), &noise).unwrap();
        let typed: BareMetalTimeline = serde_json::from_value(post.clone()).unwrap_or_else(|e| panic!("{e}: {post}"));
        assert_eq!(typed.baseline.len(), SERVED.len());
        assert!(post["baseline"]["host"]["load.1m"].is_object());
        assert!(post["deltas"].as_array().unwrap().iter().all(|d| d["key"] != "utc"), "a clock is never a delta");
    }

    #[test]
    fn resolv_conf_lines_become_rows() {
        let rows = resolver_rows("# x\nnameserver 192.168.1.1\nnameserver 1.1.1.1\nsearch lan apk.audio\noptions edns0\n");
        let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["nameserver.0", "nameserver.1", "search.0", "search.1"]);
        assert_eq!(rows[1].value, json!("1.1.1.1"));
    }

    #[test]
    fn rates_are_bytes_a_second_per_interface() {
        let before = BTreeMap::from([("eth0".to_string(), (1000, 0))]);
        let now = BTreeMap::from([("eth0".to_string(), (3000, 500)), ("wlan0".to_string(), (7, 7))]);
        let rows = rate_rows(&before, &now, 2.0);
        assert_eq!(rows[0], row("eth0.rx", 1000.0, Some("B/s")));
        assert_eq!(rows[1], row("eth0.tx", 250.0, Some("B/s")));
        // An interface with no earlier read starts at zero, not at its total.
        assert_eq!(rows[2].value, json!(0.0));
    }
}
