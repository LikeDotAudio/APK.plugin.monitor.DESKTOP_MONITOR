// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! "STATUS OF TIME IS MORE VALUABLE THAN STATUS NOW NOW NOW" (owner, 2026-11-06).
//!
//! The PI/{host} tables are sampled every `interval`; this module keeps the
//! last `window_s` of those samples and turns them into ONE post — the
//! contract's `BareMetalTimeline` (`contracts/src/baremetal-timeline.ts`):
//! the first sample of the window as the `baseline`, then a `{t, table, key,
//! value}` delta only where a value CHANGED beyond [`Noise`]. Posted every
//! `post_every_s` on `PI/{host}/timeline`, retained, so consecutive posts
//! overlap by `window_s - post_every_s`.
//!
//! The same [`Noise`] decides when a retained "now" table is worth restating
//! ([`Retained`]): a table nobody's values moved in is not sent again until
//! `restate_s`, which is what keeps it inside the readers' five-minute trust
//! window without saying the same thing every 30 s.
//!
//! BOUNDED BY CONSTRUCTION: the window holds `window_s / interval` samples
//! and drops the oldest as each new one lands; nothing here grows with uptime.
use crate::pi::Row;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, SystemTime};

/// When a value counts as changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Noise {
    /// A number must move by more than this fraction of its magnitude…
    pub relative: f64,
    /// …and by more than this much, in its own unit.
    pub absolute: f64,
    /// `table/key`s that advance with the clock (`time/utc`, `host/uptime`):
    /// never a change, never a delta — the baseline and `t` already say them.
    pub clocks: Vec<String>,
    /// `(unit, relative, absolute)` overriding the two above for readings in
    /// that unit — a byte rate (`B/s`) jitters far more than a percentage.
    pub by_unit: Vec<(String, f64, f64)>,
}

impl Noise {
    /// Whether `a` → `b` is a change worth writing down, for a reading with no unit rule.
    pub fn changed(&self, a: &Value, b: &Value) -> bool {
        self.changed_in(a, b, None)
    }

    /// Whether `a` → `b`, read in `unit`, is a change worth writing down.
    pub fn changed_in(&self, a: &Value, b: &Value, unit: Option<&str>) -> bool {
        let (relative, absolute) = unit
            .and_then(|u| self.by_unit.iter().find(|(name, _, _)| name == u))
            .map_or((self.relative, self.absolute), |(_, r, a)| (*r, *a));
        match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) if a.is_number() && b.is_number() => {
                (x - y).abs() > absolute.max(relative * x.abs().max(y.abs()))
            }
            _ => a != b,
        }
    }

    pub fn is_clock(&self, table: &str, key: &str) -> bool {
        self.clocks.iter().any(|c| c.rsplit_once('/').is_some_and(|(t, k)| t == table && k == key))
    }
}

/// One table's readings: key → (value, unit).
pub type Readings = BTreeMap<String, (Value, Option<&'static str>)>;

/// Rows as readings.
pub fn readings(rows: &[Row]) -> Readings {
    rows.iter().map(|r| (r.key.clone(), (r.value.clone(), r.unit))).collect()
}

/// One sample of every served table: table (module path) → readings.
#[derive(Debug, Clone)]
pub struct Sample {
    pub at: SystemTime,
    pub tables: BTreeMap<String, Readings>,
}

/// The last `window` of samples.
pub struct Timeline {
    window: Duration,
    samples: VecDeque<Sample>,
}

impl Timeline {
    pub fn new(window: Duration) -> Self {
        Timeline { window, samples: VecDeque::new() }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Add a sample and drop every one that has fallen out of the window.
    pub fn push(&mut self, sample: Sample) {
        let newest = sample.at;
        self.samples.push_back(sample);
        while let Some(front) = self.samples.front() {
            match newest.duration_since(front.at) {
                Ok(age) if age >= self.window => {
                    self.samples.pop_front();
                }
                // A clock stepped backwards: what is "older" cannot be told, so
                // keep only the sample that just landed.
                Err(_) => {
                    let keep = self.samples.pop_back();
                    self.samples.clear();
                    self.samples.extend(keep);
                    break;
                }
                Ok(_) => break,
            }
        }
    }

    /// The `BareMetalTimeline` post, or `None` with nothing sampled yet.
    pub fn post(&self, node: &str, interval: Duration, post_every: Duration, noise: &Noise) -> Option<Value> {
        let first = self.samples.front()?;
        let last = self.samples.back()?;
        let mut baseline = Map::new();
        // What each key was last written down as — the baseline, then each delta.
        let mut held: BTreeMap<(&str, &str), &Value> = BTreeMap::new();
        for (table, rows) in &first.tables {
            let mut keys = Map::new();
            for (key, (value, unit)) in rows {
                let mut e = json!({"value": value});
                if let Some(u) = unit {
                    e["unit"] = json!(u);
                }
                keys.insert(key.clone(), e);
                held.insert((table, key), value);
            }
            baseline.insert(table.clone(), Value::Object(keys));
        }
        let null = Value::Null;
        let mut deltas = vec![];
        for sample in self.samples.iter().skip(1) {
            let t = crate::host::utc_iso_at(sample.at);
            for (table, rows) in &sample.tables {
                for (key, (value, unit)) in rows {
                    if noise.is_clock(table, key) {
                        continue;
                    }
                    match held.get(&(table.as_str(), key.as_str())) {
                        Some(before) if !noise.changed_in(before, value, *unit) => continue,
                        Some(_) => deltas.push(json!({"t": t, "table": table, "key": key, "value": value})),
                        None => {
                            let mut d = json!({"t": t, "table": table, "key": key, "value": value});
                            if let Some(u) = unit {
                                d["unit"] = json!(u);
                            }
                            deltas.push(d);
                        }
                    }
                    held.insert((table, key), value);
                }
            }
            // A key that was there and is not any more reads null from here on.
            let gone: Vec<(&str, &str)> = held
                .iter()
                .filter(|((table, key), v)| {
                    !v.is_null() && !sample.tables.get(*table).is_some_and(|rows| rows.contains_key(*key))
                })
                .map(|(k, _)| *k)
                .collect();
            for (table, key) in gone {
                if noise.is_clock(table, key) {
                    continue;
                }
                deltas.push(json!({"t": t, "table": table, "key": key, "value": null}));
                held.insert((table, key), &null);
            }
        }
        Some(json!({
            "v": 1,
            "node": node,
            "from": crate::host::utc_iso_at(first.at),
            "to": crate::host::utc_iso_at(last.at),
            "interval_s": interval.as_secs_f64(),
            "window_s": self.window.as_secs_f64(),
            "post_every_s": post_every.as_secs_f64(),
            "samples": self.samples.len(),
            "baseline": baseline,
            "deltas": deltas,
        }))
    }
}

/// Which retained "now" tables are worth restating.
#[derive(Default)]
pub struct Retained {
    /// table → (what was last published, when).
    sent: BTreeMap<String, (Readings, SystemTime)>,
}

impl Retained {
    /// Forget everything sent — a fresh broker session restates every table.
    pub fn forget(&mut self) {
        self.sent.clear();
    }

    /// Whether `table` reading `now` should be published at `at`: never sent,
    /// a key came or went, a value moved beyond noise, or `restate` has passed.
    pub fn due(&self, table: &str, now: &Readings, at: SystemTime, restate: Duration, noise: &Noise) -> bool {
        let Some((before, when)) = self.sent.get(table) else { return true };
        if at.duration_since(*when).map_or(true, |age| age >= restate) {
            return true;
        }
        if before.len() != now.len() || before.keys().zip(now.keys()).any(|(a, b)| a != b) {
            return true;
        }
        now.iter().any(|(key, (value, unit))| {
            !noise.is_clock(table, key) && before.get(key).is_some_and(|(was, _)| noise.changed_in(was, value, *unit))
        })
    }

    pub fn sent(&mut self, table: &str, now: Readings, at: SystemTime) {
        self.sent.insert(table.to_string(), (now, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apkaudio_contracts::r#gen::bare_metal_timeline::BareMetalTimeline;

    fn noise() -> Noise {
        Noise {
            relative: 0.05,
            absolute: 0.01,
            clocks: vec!["time/utc".into(), "host/uptime".into()],
            by_unit: vec![("B/s".into(), 0.5, 1024.0)],
        }
    }

    fn at(s: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_762_468_800 + s)
    }

    fn sample(s: u64, host: &[(&str, Value)]) -> Sample {
        let rows: Readings = host.iter().map(|(k, v)| (k.to_string(), (v.clone(), None))).collect();
        Sample { at: at(s), tables: BTreeMap::from([("host".to_string(), rows)]) }
    }

    #[test]
    fn noise_is_relative_and_absolute_and_clocks_never_change() {
        let n = noise();
        assert!(!n.changed(&json!(100.0), &json!(104.0)), "4 % is noise");
        assert!(n.changed(&json!(100.0), &json!(106.0)));
        assert!(!n.changed(&json!(0.0), &json!(0.005)), "under the absolute floor");
        assert!(n.changed(&json!(0.0), &json!(12.0)));
        assert!(n.changed(&json!("up"), &json!("down")));
        assert!(n.changed(&json!(1), &json!(null)));
        assert!(!n.changed(&json!(true), &json!(true)));
        assert!(n.is_clock("time", "utc") && !n.is_clock("time", "synchronised"));
        // A byte rate has its own rule: 40 % or under 1 KiB/s is jitter.
        assert!(!n.changed_in(&json!(1000.0), &json!(1400.0), Some("B/s")));
        assert!(!n.changed_in(&json!(0.0), &json!(900.0), Some("B/s")));
        assert!(n.changed_in(&json!(1000.0), &json!(5000.0), Some("B/s")));
        assert!(n.changed_in(&json!(1000.0), &json!(1400.0), Some("%")), "another unit keeps the general rule");
    }

    #[test]
    fn the_window_holds_window_over_interval_samples_and_no_more() {
        let mut t = Timeline::new(Duration::from_secs(60));
        for s in (0..600).step_by(5) {
            t.push(sample(s, &[("load.1m", json!(1.0))]));
        }
        assert_eq!(t.len(), 12, "60 s at 5 s, however long it has run");
    }

    #[test]
    fn a_post_is_the_baseline_plus_only_the_changes() {
        let mut t = Timeline::new(Duration::from_secs(60));
        t.push(sample(0, &[("load.1m", json!(1.0)), ("uptime", json!(100.0))]));
        t.push(sample(5, &[("load.1m", json!(1.02)), ("uptime", json!(105.0))]));
        t.push(sample(10, &[("load.1m", json!(2.0)), ("uptime", json!(110.0)), ("new", json!(3))]));
        t.push(sample(15, &[("load.1m", json!(2.0)), ("uptime", json!(115.0))]));
        let post = t.post("bench", Duration::from_secs(5), Duration::from_secs(30), &noise()).unwrap();
        let typed: BareMetalTimeline = serde_json::from_value(post.clone()).expect("the contract's shape");
        assert_eq!(typed.samples.get(), 4);
        assert_eq!(post["baseline"]["host"]["load.1m"]["value"], json!(1.0));
        assert_eq!(post["baseline"]["host"]["uptime"]["value"], json!(100.0), "a clock is in the baseline");
        let d = post["deltas"].as_array().unwrap();
        let keys: Vec<(&str, &Value)> = d.iter().map(|x| (x["key"].as_str().unwrap(), &x["value"])).collect();
        // 1.0 → 1.02 is noise; 2.0 is a change; `new` appears then goes; uptime never.
        assert_eq!(keys, [("load.1m", &json!(2.0)), ("new", &json!(3)), ("new", &Value::Null)]);
        assert_eq!(d[0]["t"], json!(crate::host::utc_iso_at(at(10))));
        assert_eq!(post["from"], json!(crate::host::utc_iso_at(at(0))));
        assert_eq!(post["to"], json!(crate::host::utc_iso_at(at(15))));
    }

    #[test]
    fn drift_is_measured_from_what_was_written_down() {
        // Each step is 3 % — noise — but by the third the value is 9 % off the
        // baseline, and that is written down.
        let mut t = Timeline::new(Duration::from_secs(60));
        for (i, v) in [100.0, 103.0, 106.0, 109.0].iter().enumerate() {
            t.push(sample(i as u64 * 5, &[("x", json!(v))]));
        }
        let post = t.post("bench", Duration::from_secs(5), Duration::from_secs(30), &noise()).unwrap();
        let values: Vec<&Value> = post["deltas"].as_array().unwrap().iter().map(|d| &d["value"]).collect();
        assert_eq!(values, [&json!(106.0)]);
    }

    #[test]
    fn a_table_is_restated_on_change_or_on_the_restate_clock_only() {
        let n = noise();
        let restate = Duration::from_secs(240);
        let mut r = Retained::default();
        let rows = |load: f64, utc: &str| -> Readings {
            BTreeMap::from([("load.1m".into(), (json!(load), None)), ("utc".into(), (json!(utc), None))])
        };
        assert!(r.due("host", &rows(1.0, "a"), at(0), restate, &n), "never sent");
        r.sent("host", rows(1.0, "a"), at(0));
        assert!(!r.due("host", &rows(1.01, "a"), at(30), restate, &n), "noise");
        assert!(r.due("host", &rows(2.0, "a"), at(30), restate, &n), "a change");
        r.sent("time", rows(1.0, "a"), at(0));
        assert!(!r.due("time", &rows(1.0, "b"), at(30), restate, &n), "time/utc is a clock");
        assert!(r.due("host", &rows(1.0, "a"), at(240), restate, &n), "the restate clock");
        let mut more = rows(1.0, "a");
        more.insert("extra".into(), (json!(1), None));
        assert!(r.due("host", &more, at(30), restate, &n), "a key came");
        r.forget();
        assert!(r.due("host", &rows(1.0, "a"), at(31), restate, &n), "a fresh session restates");
    }
}
