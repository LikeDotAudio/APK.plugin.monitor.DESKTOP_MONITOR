// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! This machine's sound cards and screens, each presented as a device on the bus.
//!
//! ```text
//! APK.audio/System/Protocols/desktop_monitor/Device/Sound/{card}/{field}          retained
//! APK.audio/System/Protocols/desktop_monitor/Device/Sound/{card}/Control/{Verb}   Volume, Mute, Default
//! APK.audio/System/Protocols/desktop_monitor/Device/Screen/{output}/{field}       retained
//! APK.audio/System/Protocols/desktop_monitor/Device/Screen/{output}/Control/{Verb} Higher, Lower, Keep, Back
//! ```
//!
//! NOTHING IS LAUNCHED. The container that reports this host reads the desktop session's own
//! sockets through its read-only `/host`: `pulse/native`, `.X11-unix` and the session's
//! Xauthority. No session means the devices say so; nothing starts one. `xrandr --current`
//! because a bare `xrandr` re-probes the outputs, and a timer doing that makes monitors blink.
//!
//! A CHANGE IS PROVEN BY READING IT BACK, and `result` says old → new as the system now reports
//! it. A resolution undoes itself unless someone presses Keep within `screen_keep_s`, because
//! the person who picked a mode their monitor cannot show cannot see the button to undo it.
//!
//! MACHINE DETAIL STAYS IN LEAVES. `Gui/Panels/#` is bridged to a public broker and leaves are
//! not, so a panel's `name` and `model` say what a thing is and never whose it is.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use apk_plugin_runner::session::Session;
use apkaudio_contracts::topics;
use rumqttc::{Client, Event, Packet, QoS};
use serde_json::{Value, json};

use crate::Settings;

const PROTO: &str = "desktop_monitor";
/// The contract's "online now" word for `last_online`.
const ONLINE: &str = "-1";

// ── what the system says, read with no I/O ─────────────────────────────────

/// One line pair of `/proc/asound/cards`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlsaCard {
    pub number: u32,
    pub id: String,
    pub long_name: String,
}

pub fn parse_asound_cards(text: &str) -> Vec<AlsaCard> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(head) = lines.next() {
        let Some((left, right)) = head.split_once("]:") else { continue };
        let Some((number, id)) = left.trim().split_once('[') else { continue };
        let Ok(number) = number.trim().parse() else { continue };
        let _ = lines.next();
        let long_name = right.split_once(" - ").map(|(_, n)| n).unwrap_or(right).trim().to_string();
        out.push(AlsaCard { number, id: id.trim().to_string(), long_name });
    }
    out
}

/// `monitor_name` of an `eld#…` file, when a monitor is present on it.
pub fn eld_monitor(text: &str) -> Option<String> {
    let field = |key: &str| {
        text.lines().find_map(|l| l.strip_prefix(key).map(|v| v.trim().to_string()))
    };
    (field("monitor_present").as_deref() == Some("1")).then(|| field("monitor_name")).flatten()
}

/// What the kernel knows of a card, gathered from `/proc/asound/card{n}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardFacts {
    pub plays: bool,
    pub monitors: Vec<String>,
}

/// One output, as a person would want it described.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    pub key: String,
    pub name: String,
    pub kind: &'static str,
    pub state: String,
    pub feeds: String,
    pub also: String,
    pub sink: Option<String>,
    pub volume: Option<u32>,
    pub muted: bool,
    pub default: bool,
    /// `None` is usable; otherwise the short word and the sentence.
    pub unusable: Option<(&'static str, String)>,
}

fn percent(volume: &Value) -> Option<u32> {
    let channels = volume.as_object()?;
    let levels: Vec<u32> = channels
        .values()
        .filter_map(|c| c.get("value_percent")?.as_str()?.trim_end_matches('%').parse().ok())
        .collect();
    levels.iter().max().copied()
}

fn alsa_number(props: &Value) -> Option<u32> {
    props.get("alsa.card")?.as_str()?.parse().ok()
}

/// A key the topic grammar takes: letters, digits and underscores only.
pub fn key_of(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Everything known about the cards, joined up. ALSA lists a card even when the audio system
/// will not use it, so it decides what exists and PipeWire decides what can play.
pub fn sounds(
    alsa: &[AlsaCard],
    facts: &BTreeMap<u32, CardFacts>,
    pa_cards: &[Value],
    pa_sinks: &[Value],
    default_sink: &str,
) -> Vec<Sound> {
    alsa.iter()
        .map(|card| {
            let fact = facts.get(&card.number).cloned().unwrap_or_default();
            let pa = pa_cards.iter().find(|c| c.get("properties").and_then(alsa_number) == Some(card.number));
            let name = pa
                .and_then(|c| c["properties"]["device.description"].as_str())
                .unwrap_or(&card.long_name)
                .to_string();
            let mine: Vec<&Value> =
                pa_sinks.iter().filter(|s| s.get("properties").and_then(alsa_number) == Some(card.number)).collect();
            let sink = mine
                .iter()
                .find(|s| s["name"].as_str() == Some(default_sink))
                .or_else(|| mine.first())
                .copied();
            let ports = pa.and_then(|c| c["ports"].as_object());
            let offered: Vec<String> = ports
                .map(|p| p.values().filter_map(|x| x["properties"]["device.product.name"].as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let also: Vec<String> = fact.monitors.iter().filter(|m| !offered.contains(m)).cloned().collect();
            let hdmi = ports.is_some_and(|p| p.keys().any(|k| k.starts_with("hdmi")));
            let virtual_card = card.long_name.to_lowercase().contains("loopback");
            let kind = if !fact.plays {
                "Not an audio output"
            } else if virtual_card {
                "Virtual card"
            } else if hdmi {
                "HDMI / DisplayPort"
            } else {
                "Analog jacks"
            };
            let unusable = if sink.is_some() {
                None
            } else if !fact.plays {
                Some(("no audio", "This device has no audio streams, so there is nothing to play through it. Keyboards and other MIDI devices appear as sound cards this way.".to_string()))
            } else if pa.is_none() {
                Some(("not in use", "The audio system on this machine does not offer this card.".to_string()))
            } else if hdmi {
                Some(("no monitor", "No monitor with speakers is connected and awake on it, so the audio system has it switched off. A monitor that goes to sleep takes its audio output with it.".to_string()))
            } else if ports.is_some_and(|p| p.values().all(|x| x["availability"] == "not available")) {
                Some(("unplugged", "Every jack on it reads unplugged, so the audio system has it switched off.".to_string()))
            } else {
                Some(("off", "The audio system has this card switched off.".to_string()))
            };
            let default = sink.is_some_and(|s| s["name"].as_str() == Some(default_sink));
            let muted = sink.is_some_and(|s| s["mute"] == true);
            let volume = sink.and_then(|s| percent(&s["volume"]));
            let feeds = sink
                .and_then(|s| {
                    let port = s["active_port"].as_str()?;
                    ports?.get(port)?["properties"]["device.product.name"].as_str().map(str::to_string)
                })
                .unwrap_or_else(|| if virtual_card { "Other software on this machine".into() } else { "—".into() });
            let state = match (&unusable, volume) {
                (Some((_, why)), _) => why.clone(),
                (None, Some(v)) => format!(
                    "{}{v}%{}",
                    if default { "This machine's sound goes here, at " } else { "Ready, at " },
                    if muted { ", muted" } else { "" }
                ),
                (None, None) => "Ready".to_string(),
            };
            Sound {
                key: key_of(&card.id),
                name,
                kind,
                state,
                feeds,
                also: if also.is_empty() {
                    "—".into()
                } else {
                    format!("{} is connected, but the audio system offers no way to play through it", also.join(", "))
                },
                sink: sink.and_then(|s| s["name"].as_str().map(str::to_string)),
                volume,
                muted,
                default,
                unusable,
            }
        })
        .collect()
}

/// One way a screen can be driven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    pub size: String,
    pub rate: String,
    pub current: bool,
}

/// One connected output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub output: String,
    pub primary: bool,
    pub at: String,
    pub turned: String,
    pub physical: String,
    pub modes: Vec<Mode>,
}

impl Screen {
    pub fn current(&self) -> Option<&Mode> {
        self.modes.iter().find(|m| m.current)
    }
    /// Each size once, in the order `xrandr` lists them: most pixels first.
    pub fn sizes(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in &self.modes {
            if !out.contains(&m.size) {
                out.push(m.size.clone());
            }
        }
        out.sort_by_key(|s| std::cmp::Reverse(pixels(s)));
        out
    }
}

fn pixels(size: &str) -> u64 {
    let digits = size.trim_end_matches(|c: char| !c.is_ascii_digit());
    digits.split_once('x').map(|(w, h)| w.parse::<u64>().unwrap_or(0) * h.parse::<u64>().unwrap_or(0)).unwrap_or(0)
}

/// `xrandr --current`, connected outputs only.
pub fn parse_xrandr(text: &str) -> Vec<Screen> {
    let mut out: Vec<Screen> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if !line.starts_with(' ') {
            inside = false;
            let words: Vec<&str> = line.split_whitespace().collect();
            if words.get(1) != Some(&"connected") {
                continue;
            }
            inside = true;
            let primary = words.get(2) == Some(&"primary");
            let rest = &words[if primary { 3 } else { 2 }..];
            let geometry = rest.first().filter(|w| w.contains('+')).copied().unwrap_or("");
            let after = if geometry.is_empty() { rest } else { &rest[1..] };
            let turned = after.first().filter(|w| !w.starts_with('(')).copied().unwrap_or("normal").to_string();
            let mut mm: Vec<&str> = words.iter().filter(|w| w.ends_with("mm")).copied().collect();
            mm.truncate(2);
            out.push(Screen {
                output: words[0].to_string(),
                primary,
                at: geometry.split_once('+').map(|(_, at)| at.replace('+', ", ")).unwrap_or_else(|| "off".into()),
                turned,
                physical: if mm.len() == 2 { format!("{} × {}", mm[0], mm[1]) } else { "—".into() },
                modes: Vec::new(),
            });
        } else if inside {
            let mut words = line.split_whitespace();
            let Some(size) = words.next() else { continue };
            if !size.contains('x') {
                continue;
            }
            let screen = out.last_mut().expect("inside an output");
            for rate in words {
                let bare = rate.trim_end_matches(['*', '+']);
                if bare.is_empty() {
                    if let (true, Some(last)) = (rate.contains('*'), screen.modes.last_mut()) {
                        last.current = true;
                    }
                    continue;
                }
                screen.modes.push(Mode { size: size.to_string(), rate: bare.to_string(), current: rate.contains('*') });
            }
        }
    }
    out
}

// ── what a person asks ─────────────────────────────────────────────────────

/// A control payload as a number: `48`, `"48"`, `{"value": 48}`, true, `"ON"`.
pub fn number_of(payload: &[u8]) -> Option<f64> {
    let text = String::from_utf8_lossy(payload);
    let value: Value = serde_json::from_str(text.trim()).unwrap_or_else(|_| Value::String(text.trim().to_string()));
    let inner = value.get("value").cloned().unwrap_or(value);
    match inner {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if b { 1.0 } else { 0.0 }),
        Value::String(s) => match s.trim().to_ascii_uppercase().as_str() {
            "ON" | "TRUE" => Some(1.0),
            "OFF" | "FALSE" => Some(0.0),
            other => other.parse().ok(),
        },
        _ => None,
    }
}

/// `…/Device/{Sound|Screen}/{key}/Control/{Verb}` → `(family, key, verb)`.
pub fn control_parts(topic: &str) -> Option<(String, String, String)> {
    let parts: Vec<&str> = topic.rsplit('/').take(5).collect();
    (parts.len() == 5 && parts[1] == topics::DEVICE_CONTROL_LEAF && parts[4] == "Device")
        .then(|| (parts[3].to_string(), parts[2].to_string(), parts[0].to_string()))
}

/// The next size in a direction from the one showing, or why there is none.
pub fn step(screen: &Screen, higher: bool) -> Result<String, String> {
    let sizes = screen.sizes();
    let now = screen.current().ok_or("this screen is not showing anything")?.size.clone();
    let at = sizes.iter().position(|s| *s == now).ok_or("the current size is not in its own list")?;
    let next = if higher { at.checked_sub(1) } else { (at + 1 < sizes.len()).then_some(at + 1) };
    next.map(|i| sizes[i].clone())
        .ok_or_else(|| format!("{now} is already the {} this screen offers", if higher { "highest" } else { "lowest" }))
}

/// A volume a person may ask for. Above 100% is distortion, and never by accident.
pub fn volume_arg(value: f64) -> Result<String, String> {
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return Err(format!("{value} is not a volume between 0 and 100"));
    }
    Ok(format!("{}%", value.round() as u32))
}

// ── reaching the session ───────────────────────────────────────────────────

fn host_root() -> String {
    std::env::var("APK_HOST_ROOT").unwrap_or_default()
}

fn runtime_dir() -> String {
    // SAFETY: geteuid has no failure mode and touches no memory.
    format!("{}/run/user/{}", host_root(), unsafe { libc::geteuid() })
}

/// A tool, no shell, bounded: a session that has hung must not hang this agent.
fn tool(program: &str, args: &[&str], env: &[(&str, String)]) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .env("HOME", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} did not answer in 5 s"));
            }
            Err(e) => return Err(format!("{program}: {e}")),
        }
    }
    let out = child.wait_with_output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn pactl(args: &[&str]) -> Result<String, String> {
    let env = [
        ("PULSE_SERVER", format!("unix:{}/pulse/native", runtime_dir())),
        ("PULSE_RUNTIME_PATH", "/tmp/pulse".to_string()),
    ];
    tool("pactl", args, &env)
}

/// xlib finds a display only under `/tmp/.X11-unix`, so the host's socket is linked there
/// (`/tmp` is the container's own tmpfs). The display is whichever socket the session has.
fn x_env() -> Result<[(&'static str, String); 2], String> {
    let dir = format!("{}/tmp/.X11-unix", host_root());
    let display = std::fs::read_dir(&dir)
        .map_err(|_| "no desktop session is running".to_string())?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_string_lossy().strip_prefix('X').map(str::to_string))
        .min()
        .ok_or("no desktop session is running")?;
    if !host_root().is_empty() {
        let _ = std::fs::create_dir_all("/tmp/.X11-unix");
        let link = format!("/tmp/.X11-unix/X{display}");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(format!("{dir}/X{display}"), &link).map_err(|e| e.to_string())?;
    }
    Ok([("DISPLAY", format!(":{display}")), ("XAUTHORITY", format!("{}/gdm/Xauthority", runtime_dir()))])
}

fn xrandr(args: &[&str]) -> Result<String, String> {
    tool("xrandr", args, &x_env()?)
}

fn read_screens() -> Result<Vec<Screen>, String> {
    Ok(parse_xrandr(&xrandr(&["--current"])?))
}

fn read_facts(alsa: &[AlsaCard]) -> BTreeMap<u32, CardFacts> {
    let root = format!("{}/proc/asound", host_root());
    alsa.iter()
        .map(|card| {
            let mut fact = CardFacts::default();
            if let Ok(entries) = std::fs::read_dir(format!("{root}/card{}", card.number)) {
                for entry in entries.filter_map(Result::ok) {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("pcm") && name.ends_with('p') {
                        fact.plays = true;
                    }
                    if name.starts_with("eld#")
                        && let Some(m) = std::fs::read_to_string(entry.path()).ok().as_deref().and_then(eld_monitor)
                    {
                        fact.monitors.push(m);
                    }
                }
            }
            fact.monitors.sort();
            (card.number, fact)
        })
        .collect()
}

/// Everything about the sound side; `Err` when the audio system cannot be reached at all, with
/// the cards the kernel still sees so that they can still be listed.
fn read_sounds() -> (Vec<Sound>, Option<String>) {
    let alsa = parse_asound_cards(&std::fs::read_to_string(format!("{}/proc/asound/cards", host_root())).unwrap_or_default());
    let facts = read_facts(&alsa);
    let list = |what: &str| -> Result<Vec<Value>, String> {
        let text = pactl(&["-f", "json", "list", what])?;
        serde_json::from_str(&text).map_err(|e| format!("pactl {what}: {e}"))
    };
    let answer = (|| -> Result<(Vec<Value>, Vec<Value>, String), String> {
        let info: Value = serde_json::from_str(&pactl(&["-f", "json", "info"])?).map_err(|e| e.to_string())?;
        Ok((list("cards")?, list("sinks")?, info["default_sink_name"].as_str().unwrap_or("").to_string()))
    })();
    match answer {
        Ok((cards, sinks, default)) => (sounds(&alsa, &facts, &cards, &sinks, &default), None),
        Err(why) => (sounds(&alsa, &facts, &[], &[], ""), Some(why)),
    }
}

// ── on the bus ─────────────────────────────────────────────────────────────

fn device_root(family: &str, key: &str) -> Result<String, String> {
    topics::protocols(PROTO, &["Device", family, key]).map_err(|e| format!("{e:?}"))
}

/// Publishes a leaf only when it changed; the `usable` leaf is also restated, because its age
/// is the proof that this agent is still alive.
struct Leaves {
    client: Client,
    qos: QoS,
    said: BTreeMap<String, String>,
    /// Each device's `usable`, without its time, as last said.
    usable: BTreeMap<String, String>,
    /// Set for one look when the restate is due.
    restate: bool,
}

impl Leaves {
    fn say(&mut self, topic: String, value: String) {
        if self.said.get(&topic) != Some(&value) {
            let sent = self.client.try_publish(topic.clone(), self.qos, true, value.clone()).is_ok();
            apk_plugin_runner::loopback::published(sent);
            if sent {
                self.said.insert(topic, value);
            }
        }
    }

    fn device(&mut self, family: &str, key: &str, fields: Vec<(&str, String)>, usable: Value) {
        let Ok(root) = device_root(family, key) else { return };
        self.say(format!("{root}/last_online"), ONLINE.to_string());
        for (field, value) in fields {
            self.say(format!("{root}/{field}"), value);
        }
        let plain = usable.to_string();
        if self.restate || self.usable.get(&root) != Some(&plain) {
            let mut doc = usable;
            doc["at"] = json!(unix_now());
            let topic = format!("{root}/usable");
            self.said.remove(&topic);
            self.say(topic, doc.to_string());
            self.usable.insert(root, plain);
        }
    }

    /// Everything under a device this agent no longer sees, emptied.
    fn gone(&mut self, family: &str, key: &str) {
        let Ok(root) = device_root(family, key) else { return };
        let prefix = format!("{root}/");
        let leaves: Vec<String> = self.said.keys().filter(|t| t.starts_with(&prefix)).cloned().collect();
        for topic in leaves {
            let _ = self.client.try_publish(topic.clone(), self.qos, true, "");
            self.said.remove(&topic);
        }
        self.usable.remove(&root);
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A resolution waiting for someone to say they can see it.
struct Pending {
    output: String,
    size: String,
    rate: String,
    deadline: Instant,
}

/// One change, carried out and read back. The answer is what `result` says.
fn set_sound(sound: &Sound, verb: &str, payload: &[u8]) -> Result<String, String> {
    let sink = sound.sink.as_deref().ok_or_else(|| {
        sound.unusable.as_ref().map(|(_, why)| why.clone()).unwrap_or_else(|| "this card has no output".into())
    })?;
    let value = number_of(payload);
    let after = |card: &str| -> Option<Sound> { read_sounds().0.into_iter().find(|s| s.key == card) };
    match verb {
        "Volume" => {
            let level = value.ok_or("that is not a volume")?;
            pactl(&["set-sink-volume", sink, &volume_arg(level)?])?;
            let now = after(&sound.key).and_then(|s| s.volume);
            Ok(format!(
                "Volume {} → {}",
                sound.volume.map(|v| format!("{v}%")).unwrap_or_else(|| "?".into()),
                now.map(|v| format!("{v}%")).unwrap_or_else(|| "could not be read back".into())
            ))
        }
        "Mute" => {
            let on = value.ok_or("that is not on or off")? != 0.0;
            pactl(&["set-sink-mute", sink, if on { "1" } else { "0" }])?;
            let now = after(&sound.key).map(|s| s.muted);
            match now {
                Some(m) if m == on => Ok(format!("{} and read back", if on { "Muted" } else { "Unmuted" })),
                _ => Err("Asked, but the system does not report the change".into()),
            }
        }
        "Default" => {
            if value.unwrap_or(0.0) == 0.0 {
                return Ok(String::new());
            }
            pactl(&["set-default-sink", sink])?;
            match after(&sound.key) {
                Some(s) if s.default => Ok("This machine's sound now plays here".into()),
                _ => Err("Asked, but the system still plays elsewhere".into()),
            }
        }
        other => Err(format!("no control {other:?} (Volume, Mute, Default)")),
    }
}

fn set_mode(output: &str, size: &str, rate: Option<&str>) -> Result<(), String> {
    let mut args = vec!["--output", output, "--mode", size];
    if let Some(r) = rate {
        args.extend(["--rate", r]);
    }
    xrandr(&args).map(|_| ())
}

fn keep_word(left: Duration) -> String {
    format!("Reverting in {} s unless you press KEEP", left.as_secs())
}

fn screen_verb(screen: &Screen, verb: &str, payload: &[u8], pending: &mut Option<Pending>, keep: Duration) -> Result<String, String> {
    if number_of(payload).unwrap_or(0.0) == 0.0 {
        return Ok(String::new());
    }
    let mine = pending.as_ref().filter(|p| p.output == screen.output);
    match verb {
        "Keep" => match mine {
            Some(_) => {
                *pending = None;
                Ok(format!("Keeping {}", screen.current().map(|m| m.size.as_str()).unwrap_or("?")))
            }
            None => Ok(String::new()),
        },
        "Back" => match mine {
            Some(p) => {
                let (size, rate) = (p.size.clone(), p.rate.clone());
                set_mode(&screen.output, &size, Some(&rate))?;
                *pending = None;
                Ok(format!("Back to {size}"))
            }
            None => Ok(String::new()),
        },
        "Higher" | "Lower" => {
            let next = step(screen, verb == "Higher")?;
            let was = screen.current().ok_or("this screen is not showing anything")?;
            let (size, rate) = match mine {
                // Stepping again keeps the way back to where this began.
                Some(p) => (p.size.clone(), p.rate.clone()),
                None => (was.size.clone(), was.rate.clone()),
            };
            set_mode(&screen.output, &next, None)?;
            let read = read_screens()?;
            let shown = read.iter().find(|s| s.output == screen.output).and_then(|s| s.current().map(|m| m.size.clone()));
            if shown.as_deref() != Some(next.as_str()) {
                return Err(format!("Asked for {next}, but the system reports {}", shown.unwrap_or_else(|| "nothing".into())));
            }
            *pending = Some(Pending { output: screen.output.clone(), size, rate, deadline: Instant::now() + keep });
            Ok(format!("{} → {next}", was.size))
        }
        other => Err(format!("no control {other:?} (Higher, Lower, Keep, Back)")),
    }
}

/// Publishes the cards and screens, obeys their controls, and undoes an unkept resolution.
/// Runs inside the same container as the telemetry, so it starts when that does and no other way.
pub fn run_session_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [desktop_monitor:session] {why}");
            return;
        }
    };
    let filter = match topics::protocols(PROTO, &["Device"]) {
        Ok(root) => format!("{root}/+/+/{}/+", topics::DEVICE_CONTROL_LEAF),
        Err(e) => {
            apk_plugin_runner::elog!(error, "🛑 [desktop_monitor:session] {e:?}");
            return;
        }
    };
    let (client, mut connection) = Session::new(PROTO, "session").to(mqtt_host, mqtt_port).capacity(256).connect();

    let (orders, inbox) = std::sync::mpsc::sync_channel::<(String, String, String, Vec<u8>)>(64);
    let fresh = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (client, fresh, filter) = (client.clone(), fresh.clone(), filter.clone());
        std::thread::spawn(move || {
            let mut backoff = apkaudio_contracts::broker_backoff::Backoff::new();
            for event in connection.iter() {
                let Some(event) = apkaudio_contracts::broker_backoff::step(PROTO, &mut backoff, event, |e| {
                    matches!(e, rumqttc::ConnectionError::ConnectionRefused(_))
                }) else {
                    continue;
                };
                match event {
                    Event::Incoming(Packet::ConnAck(_)) => {
                        let _ = client.try_subscribe(filter.clone(), QoS::AtLeastOnce);
                        fresh.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    // A retained control is a replay, never an order.
                    Event::Incoming(Packet::Publish(p)) if !p.retain => {
                        if let Some((family, key, verb)) = control_parts(&p.topic) {
                            let _ = orders.try_send((family, key, verb, p.payload.to_vec()));
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    let mut leaves = Leaves { client, qos: QoS::AtLeastOnce, said: BTreeMap::new(), usable: BTreeMap::new(), restate: true };
    let mut pending: Option<Pending> = None;
    let mut known: Vec<(String, String)> = Vec::new();
    let mut results: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut next_look = Instant::now();
    let mut next_restate = Instant::now();

    loop {
        // Volume faders come in a stream, so only the last level per card is obeyed.
        let mut batch: Vec<(String, String, String, Vec<u8>)> = Vec::new();
        match inbox.recv_timeout(Duration::from_millis(250)) {
            Ok(first) => batch.push(first),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(more) = inbox.try_recv() {
            batch.retain(|(f, k, v, _)| !(f == &more.0 && k == &more.1 && v == &more.2));
            batch.push(more);
        }
        let acted = !batch.is_empty();
        for (family, key, verb, payload) in batch {
            let outcome = match family.as_str() {
                "Sound" => match read_sounds().0.iter().find(|s| s.key == key) {
                    Some(sound) => set_sound(sound, &verb, &payload),
                    None => Err(format!("no sound card {key}")),
                },
                "Screen" => match read_screens().and_then(|all| {
                    all.into_iter().find(|s| key_of(&s.output) == key).ok_or_else(|| format!("no screen {key}"))
                }) {
                    Ok(screen) => screen_verb(&screen, &verb, &payload, &mut pending, settings.screen_keep),
                    Err(why) => Err(why),
                },
                other => Err(format!("no family {other}")),
            };
            let word = match outcome {
                Ok(text) if text.is_empty() => continue,
                Ok(text) => text,
                Err(why) => format!("⚠ {why}"),
            };
            // The record of who changed what is this line and the retained `result`.
            println!("🎛️  [desktop_monitor:session] {family}/{key} {verb}: {word}");
            results.insert((family, key), word);
        }

        if pending.as_ref().is_some_and(|p| Instant::now() >= p.deadline) {
            let p = pending.take().expect("checked");
            let word = match set_mode(&p.output, &p.size, Some(&p.rate)) {
                Ok(()) => format!("Nobody pressed KEEP, so it went back to {}", p.size),
                Err(why) => format!("⚠ Could not go back to {}: {why}", p.size),
            };
            println!("🎛️  [desktop_monitor:session] Screen/{} {word}", p.output);
            results.insert(("Screen".into(), key_of(&p.output)), word);
            next_look = Instant::now();
        }

        let now = Instant::now();
        if fresh.swap(false, std::sync::atomic::Ordering::Relaxed) {
            leaves.said.clear();
            leaves.usable.clear();
            next_look = now;
        }
        if !acted && now < next_look && pending.is_none() {
            continue;
        }
        leaves.restate = now >= next_restate;
        if leaves.restate {
            next_restate = now + settings.session_restate;
        }
        next_look = now + settings.session_interval;

        let mut seen: Vec<(String, String)> = Vec::new();
        let (cards, audio_down) = read_sounds();
        for s in &cards {
            seen.push(("Sound".into(), s.key.clone()));
            let usable = match (&audio_down, &s.unusable) {
                (Some(why), _) => json!({"ok": false, "label": "not connected", "why": format!("The desktop audio system cannot be reached: {why}")}),
                (None, Some((label, why))) => json!({"ok": false, "label": label, "why": why}),
                (None, None) => json!({"ok": true}),
            };
            let result = results.get(&("Sound".to_string(), s.key.clone())).cloned().unwrap_or_else(|| "—".into());
            leaves.device("Sound", &s.key, vec![
                ("name", s.name.clone()),
                ("model", s.kind.to_string()),
                ("kind", s.kind.to_string()),
                ("state", s.state.clone()),
                ("feeds", s.feeds.clone()),
                ("also", s.also.clone()),
                ("volume", s.volume.map(|v| v.to_string()).unwrap_or_default()),
                ("mute", if s.muted { "1" } else { "0" }.to_string()),
                ("default_output", if s.default { "Yes" } else { "No" }.to_string()),
                ("result", result),
            ], usable);
        }
        match read_screens() {
            Ok(screens) => {
                for s in &screens {
                    let key = key_of(&s.output);
                    seen.push(("Screen".into(), key.clone()));
                    let mode = s.current();
                    let waiting = pending.as_ref().filter(|p| p.output == s.output);
                    let result = results.get(&("Screen".to_string(), key.clone())).cloned().unwrap_or_else(|| "—".into());
                    leaves.device("Screen", &key, vec![
                        ("name", s.output.clone()),
                        ("model", "Screen".to_string()),
                        ("resolution", mode.map(|m| m.size.clone()).unwrap_or_else(|| "off".into())),
                        ("rate", mode.map(|m| format!("{} Hz", m.rate)).unwrap_or_else(|| "—".into())),
                        ("physical", s.physical.clone()),
                        ("position", s.at.clone()),
                        ("rotation", s.turned.clone()),
                        ("primary", if s.primary { "Yes" } else { "No" }.to_string()),
                        ("sizes", s.sizes().join(", ")),
                        ("keep", waiting.map(|p| keep_word(p.deadline.saturating_duration_since(Instant::now()))).unwrap_or_else(|| "—".into())),
                        ("result", result),
                    ], json!({"ok": true}));
                }
            }
            Err(why) => {
                // Known screens stay listed and say why, instead of vanishing.
                for (family, key) in known.iter().filter(|(f, _)| f == "Screen") {
                    seen.push((family.clone(), key.clone()));
                    leaves.device("Screen", key, vec![], json!({"ok": false, "label": "not connected", "why": why}));
                }
            }
        }
        for (family, key) in known.iter().filter(|k| !seen.contains(k)) {
            leaves.gone(family, key);
        }
        known = seen;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARDS: &str = include_str!("../vectors/session/pactl_cards.json");
    const SINKS: &str = include_str!("../vectors/session/pactl_sinks.json");
    const XRANDR: &str = include_str!("../vectors/session/xrandr.txt");
    const ASOUND: &str = include_str!("../vectors/session/asound_cards.txt");
    const DEFAULT: &str = "alsa_output.pci-0000_01_00.1.hdmi-stereo-extra1";

    fn bench() -> Vec<Sound> {
        let alsa = parse_asound_cards(ASOUND);
        let mut facts = BTreeMap::new();
        for n in [0, 2, 3, 5] {
            facts.insert(n, CardFacts { plays: true, monitors: vec![] });
        }
        facts.insert(0, CardFacts { plays: true, monitors: vec!["LEN LT2452pwC".into(), "WD32HW2490".into()] });
        facts.insert(4, CardFacts::default());
        let cards: Vec<Value> = serde_json::from_str(CARDS).unwrap();
        let sinks: Vec<Value> = serde_json::from_str(SINKS).unwrap();
        sounds(&alsa, &facts, &cards, &sinks, DEFAULT)
    }

    fn card<'a>(all: &'a [Sound], key: &str) -> &'a Sound {
        all.iter().find(|s| s.key == key).unwrap()
    }

    #[test]
    fn every_card_the_kernel_sees_is_listed_even_the_ones_nothing_can_use() {
        let keys: Vec<String> = bench().iter().map(|s| s.key.clone()).collect();
        assert_eq!(keys, ["NVidia", "Generic", "Generic_1", "MicroLab", "AES67"]);
    }

    #[test]
    fn the_live_hdmi_output_names_the_monitor_it_feeds_and_the_one_it_cannot_reach() {
        let all = bench();
        let nvidia = card(&all, "NVidia");
        assert_eq!(nvidia.feeds, "WD32HW2490");
        assert!(nvidia.default);
        assert_eq!(nvidia.volume, Some(48));
        assert!(nvidia.unusable.is_none());
        assert!(nvidia.also.contains("LEN LT2452pwC"), "{}", nvidia.also);
        assert!(!nvidia.also.contains("WD32HW2490"));
    }

    #[test]
    fn each_unusable_card_says_its_own_true_reason() {
        let all = bench();
        assert_eq!(card(&all, "Generic").unusable.as_ref().unwrap().0, "no monitor");
        assert_eq!(card(&all, "Generic_1").unusable.as_ref().unwrap().0, "unplugged");
        assert_eq!(card(&all, "MicroLab").unusable.as_ref().unwrap().0, "no audio");
        assert_eq!(card(&all, "MicroLab").kind, "Not an audio output");
        assert_eq!(card(&all, "AES67").kind, "Virtual card");
        assert!(card(&all, "AES67").unusable.is_none());
    }

    #[test]
    fn a_card_with_no_output_has_no_level_to_show() {
        let all = bench();
        assert_eq!(card(&all, "Generic_1").volume, None);
        assert_eq!(card(&all, "Generic_1").sink, None);
    }

    #[test]
    fn with_no_audio_system_the_cards_are_still_listed() {
        let alsa = parse_asound_cards(ASOUND);
        let all = sounds(&alsa, &BTreeMap::new(), &[], &[], "");
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|s| s.sink.is_none() && s.unusable.is_some()));
    }

    #[test]
    fn screens_read_their_size_place_turn_and_modes() {
        let screens = parse_xrandr(XRANDR);
        assert_eq!(screens.iter().map(|s| s.output.as_str()).collect::<Vec<_>>(), ["DVI-D-0", "HDMI-0", "DP-0", "DVI-D-1"]);
        let main = &screens[0];
        assert!(main.primary);
        assert_eq!(main.at, "1920, 768");
        assert_eq!(main.physical, "518mm × 324mm");
        assert_eq!(main.turned, "normal");
        assert_eq!(main.current().map(|m| (m.size.as_str(), m.rate.as_str())), Some(("1920x1200", "59.95")));
        assert_eq!(screens[3].turned, "inverted");
        assert!(!screens[3].primary);
    }

    #[test]
    fn the_next_size_is_by_pixels_and_each_end_says_so() {
        let screens = parse_xrandr(XRANDR);
        let top = &screens[0];
        assert_eq!(step(top, false).unwrap(), "1920x1080");
        assert!(step(top, true).unwrap_err().contains("highest"));
        // This one is showing a size below the most pixels it offers.
        assert_eq!(step(&screens[3], true).unwrap(), screens[3].sizes()[screens[3].sizes().iter().position(|s| s == "1366x768").unwrap() - 1]);
    }

    #[test]
    fn a_volume_is_never_above_full() {
        assert_eq!(volume_arg(48.4).unwrap(), "48%");
        assert_eq!(volume_arg(0.0).unwrap(), "0%");
        assert_eq!(volume_arg(100.0).unwrap(), "100%");
        for bad in [100.1, -1.0, f64::NAN, f64::INFINITY] {
            assert!(volume_arg(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_control_reads_however_the_panel_sent_it() {
        assert_eq!(number_of(b"48"), Some(48.0));
        assert_eq!(number_of(br#"{"value":48,"full_id":"x"}"#), Some(48.0));
        assert_eq!(number_of(br#"{"value":"ON"}"#), Some(1.0));
        assert_eq!(number_of(b"OFF"), Some(0.0));
        assert_eq!(number_of(br#"{"value":true}"#), Some(1.0));
        assert_eq!(number_of(b"nonsense"), None);
    }

    #[test]
    fn a_control_topic_names_its_device() {
        let t = "APK.audio/System/Protocols/desktop_monitor/Device/Sound/NVidia/Control/Volume";
        assert_eq!(control_parts(t), Some(("Sound".into(), "NVidia".into(), "Volume".into())));
        assert_eq!(control_parts("APK.audio/System/Protocols/desktop_monitor/Device/Sound/NVidia/volume"), None);
    }

    #[test]
    fn an_absent_eld_names_no_monitor() {
        assert_eq!(eld_monitor("monitor_present\t\t1\nmonitor_name\t\tWD32HW2490\n"), Some("WD32HW2490".into()));
        assert_eq!(eld_monitor("monitor_present\t\t0\nmonitor_name\t\t\n"), None);
    }

    #[test]
    fn a_key_is_one_topic_segment() {
        assert_eq!(key_of("DVI-D-0"), "DVI_D_0");
    }

    #[test]
    fn both_panels_parse_as_the_runner_templates() {
        for (family, body) in [("sound", include_str!("../gui/sound/sound.json")), ("screen", include_str!("../gui/screen/screen.json"))] {
            apk_plugin_runner::panels::parse_template(family, include_str!("../gui/manifest.json"), body).expect(family);
        }
    }
}
