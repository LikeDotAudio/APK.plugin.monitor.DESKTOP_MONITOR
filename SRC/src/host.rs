// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The host, read — every file and syscall this probe touches, in one place.
//!
//! Owns: opening `/proc` and `/sys`, and the four libc calls (`statvfs`,
//! `getifaddrs`, `uname`, `localtime_r`) that have no text file behind them.
//! Must not: parse. The text goes straight to [`crate::procfs`], so what is
//! testable without a host stays testable without a host.
//!
//! WHY NOTHING HERE IS A LIST OF NAMES
//!
//! Interfaces, disks, sensors and CPUs are enumerated from what the kernel
//! lists at the moment of reading. A bench that grows a second NIC, a USB
//! disk or a GPU with its own hwmon reports it on the next sample with no
//! change here; the only names this file knows are the kernel's own paths.
//! What an operator wants LEFT OUT is config (`exclude_interfaces`,
//! `filesystems`), matched by [`name_matches`].
//!
//! WHY EVERY READ IS AN `Option`
//!
//! sysfs is the stinky broken mess psutil's own comments call it: a hwmon
//! chip whose `temp3_input` returns EIO, a cpufreq policy with no
//! `scaling_cur_freq` inside a VM. One unreadable file costs that one value,
//! never the sample — a telemetry probe that stops reporting because one
//! sensor misbehaved is exactly the probe the Python one refused to be.

use crate::procfs;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

fn read(path: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    read(path).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The entries of a directory, sorted by full path the way psutil's
/// `sorted(glob(...))` ordered them — which decides who wins when two
/// sensors share a label.
fn entries(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn file_name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// A config pattern against a kernel name: exact, or a prefix when the
/// pattern ends in `*` (`veth*`, `br-*`).
pub fn name_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

fn excluded(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|p| name_matches(p, name))
}

pub fn stat() -> procfs::Stat {
    read("/proc/stat").map(|t| procfs::parse_stat(&t)).unwrap_or_default()
}

pub fn meminfo() -> BTreeMap<String, u64> {
    read("/proc/meminfo").map(|t| procfs::parse_meminfo(&t)).unwrap_or_default()
}

pub fn loadavg() -> (f64, f64, f64) {
    read("/proc/loadavg").and_then(|t| procfs::parse_loadavg(&t)).unwrap_or((0.0, 0.0, 0.0))
}

/// Received and sent bytes summed over every interface not excluded —
/// psutil's `net_io_counters()` summed them all, loopback included.
pub fn net_totals(exclude: &[String]) -> Option<(u64, u64)> {
    let rows = procfs::parse_net_dev(&read("/proc/net/dev")?);
    Some(rows.iter().filter(|(name, ..)| !excluded(exclude, name)).fold((0, 0), |(rx, tx), (_, r, t)| (rx + r, tx + t)))
}

/// Read and written bytes summed over whole block devices.
///
/// A partition is in `/proc/diskstats` beside its disk and counting the same
/// I/O, so only names that are a directory under `/sys/block` are summed —
/// psutil's `is_storage_device`. A device name with a `/` in it (cciss/c0d0)
/// is spelt with `!` there.
pub fn disk_totals() -> Option<(u64, u64)> {
    let rows = procfs::parse_diskstats(&read("/proc/diskstats")?);
    let sector = procfs::DISKSTATS_SECTOR_BYTES;
    Some(
        rows.iter()
            .filter(|(name, ..)| Path::new("/sys/block").join(name.replace('/', "!")).exists())
            .fold((0, 0), |(r, w), (_, sr, sw)| (r + sr * sector, w + sw * sector)),
    )
}

/// Numeric directories in `/proc` — psutil's `len(pids())`.
///
/// The HOST's processes only when the container shares the host's PID
/// namespace (`pid: host` in Docker/docker-compose.yml); otherwise this is
/// the container's own handful. LOOSE-desktop-monitor-compose.
pub fn process_count() -> usize {
    std::fs::read_dir("/proc")
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
                .count()
        })
        .unwrap_or(0)
}

/// One mounted filesystem, sized.
pub struct Partition {
    pub mount: procfs::Mount,
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub percent: f64,
}

/// Mounted, device-backed filesystems of the wanted types, sized by statvfs.
///
/// "Device-backed" is psutil's `disk_partitions(all=False)`: a type
/// `/proc/filesystems` does not mark `nodev`. `wanted` narrows that further
/// and is config; empty keeps every device-backed type.
///
/// THE HOST'S MOUNTS, NOT THE CONTAINER'S, when `APK_HOST_ROOT` names where the
/// host's `/` is bound (`/host` in Docker/docker-compose.yml). The table is then
/// `/proc/1/mounts` — PID 1 is the host's init because the service runs with
/// `pid: host` — and each filesystem is sized by `statvfs` through the bind
/// (`/host/home` for the host's `/home`), while the mountpoint published stays
/// the host's own path. Without it this is `/proc/self/mounts`, the mount
/// table of whatever namespace this runs in. LOOSE-desktop-monitor-compose.
pub fn partitions(wanted: &[String]) -> Vec<Partition> {
    let physical = read("/proc/filesystems").map(|t| procfs::parse_physical_filesystems(&t)).unwrap_or_default();
    let root = host_root();
    let table = match &root {
        Some(_) => read("/proc/1/mounts"),
        None => read("/proc/self/mounts").or_else(|| read("/etc/mtab")),
    };
    let Some(mounts) = table else {
        return Vec::new();
    };
    procfs::parse_mounts(&mounts)
        .into_iter()
        .filter(|m| !m.device.is_empty() && m.device != "none" && physical.contains(&m.fstype))
        .filter(|m| wanted.is_empty() || wanted.iter().any(|w| name_matches(w, &m.fstype)))
        .filter_map(|mount| {
            let (total, used, free) = statvfs(&sized_at(root.as_deref(), &mount.mountpoint))?;
            // psutil's percentage is of what an unprivileged user can reach
            // (used + available), not of the raw size — root's reserve is out.
            let percent = procfs::usage_percent(used, used + free);
            Some(Partition { mount, total, used, free, percent })
        })
        .collect()
}

/// `APK_HOST_ROOT`: where the host's `/` is bound inside this container, if
/// anywhere. Empty or `/` is no bind at all.
fn host_root() -> Option<String> {
    std::env::var("APK_HOST_ROOT")
        .ok()
        .map(|r| r.trim().trim_end_matches('/').to_string())
        .filter(|r| !r.is_empty())
}

/// The path that sizes a host mountpoint: through the bind when there is one.
fn sized_at(root: Option<&str>, mountpoint: &str) -> String {
    match root {
        Some(root) => format!("{root}{mountpoint}"),
        None => mountpoint.to_string(),
    }
}

/// `(total, used, free-to-a-user)` in bytes, or `None` for a mountpoint that
/// will not answer (permission, a stale NFS handle).
///
/// The `as u64` casts are no-ops on x86-64 and not on a 32-bit Pi, where the
/// block counts are `u32` — hence the allow.
#[allow(clippy::unnecessary_cast)]
fn statvfs(path: &str) -> Option<(u64, u64, u64)> {
    let c_path = CString::new(path).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated path and a zeroed out-struct of the right type.
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let frsize = s.f_frsize as u64;
    let total = s.f_blocks as u64 * frsize;
    let used = (s.f_blocks as u64).saturating_sub(s.f_bfree as u64) * frsize;
    let free = s.f_bavail as u64 * frsize;
    Some((total, used, free))
}

/// Every IPv4 address, per interface, from `getifaddrs` — psutil's
/// `net_if_addrs()` narrowed to `AF_INET`. An interface with none is absent.
pub fn ipv4_by_interface(exclude: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `head` with a list freed below by freeifaddrs;
    // nothing borrowed from it outlives this function.
    unsafe {
        if libc::getifaddrs(&mut head) != 0 {
            return out;
        }
        let mut cursor = head;
        while !cursor.is_null() {
            let entry = &*cursor;
            cursor = entry.ifa_next;
            if entry.ifa_addr.is_null() || i32::from((*entry.ifa_addr).sa_family) != libc::AF_INET {
                continue;
            }
            let name = CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned();
            if excluded(exclude, &name) {
                continue;
            }
            let sin = &*(entry.ifa_addr as *const libc::sockaddr_in);
            let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
            out.entry(name).or_default().push(ip.to_string());
        }
        libc::freeifaddrs(head);
    }
    out
}

/// `uname`: (sysname, release, machine) — Python's `platform.system()`,
/// `.release()` and `.machine()`.
pub fn uname() -> (String, String, String) {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    // SAFETY: uname fills a zeroed struct of the right type.
    if unsafe { libc::uname(&mut u) } != 0 {
        return Default::default();
    }
    let field = |f: &[libc::c_char]| unsafe { CStr::from_ptr(f.as_ptr()) }.to_string_lossy().into_owned();
    (field(&u.sysname), field(&u.release), field(&u.machine))
}

/// The host name, as `socket.gethostname()` returned it. Host networking puts
/// this container in the host's UTS namespace, so it is the host's.
pub fn hostname() -> String {
    read_trimmed("/proc/sys/kernel/hostname").unwrap_or_default()
}

/// `(current, min, max)` in MHz, averaged over every cpufreq policy the
/// kernel lists — psutil's `cpu_freq()`, step for step:
///
/// * current is `/proc/cpuinfo`'s `cpu MHz` when it lists one per policy
///   (psutil #1851: reading `scaling_cur_freq` wakes idle cores), else
///   `scaling_cur_freq`, else `cpuinfo_cur_freq`;
/// * min and max are the GOVERNOR's limits, `scaling_min_freq` /
///   `scaling_max_freq`, not the silicon's `cpuinfo_*` ones;
/// * no cpufreq at all (most VMs) is `cpu MHz` alone with min and max 0.
///
/// `None` where there is neither — the Python's empty `frequency` object.
pub fn cpu_frequency() -> Option<(f64, f64, f64)> {
    let cpuinfo_mhz = read("/proc/cpuinfo").map(|t| procfs::parse_cpuinfo_mhz(&t)).unwrap_or_default();
    let number = |p: &PathBuf| -> u64 {
        file_name(p).trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)
    };
    let mut dirs: Vec<PathBuf> = entries("/sys/devices/system/cpu/cpufreq")
        .into_iter()
        .filter(|p| file_name(p).strip_prefix("policy").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
        .collect();
    if dirs.is_empty() {
        dirs = cpu_dirs().into_iter().filter(|d| d.join("cpufreq").is_dir()).collect();
        dirs.sort_by_key(number);
        dirs = dirs.into_iter().map(|d| d.join("cpufreq")).collect();
    } else {
        dirs.sort_by_key(number);
    }
    let khz = |dir: &Path, leaf: &str| read_trimmed(dir.join(leaf)).and_then(|v| v.parse::<f64>().ok()).map(|k| k / 1000.0);
    let rows: Vec<(f64, f64, f64)> = if dirs.is_empty() {
        cpuinfo_mhz.iter().map(|&mhz| (mhz, 0.0, 0.0)).collect()
    } else {
        let use_cpuinfo = dirs.len() == cpuinfo_mhz.len();
        dirs.iter()
            .enumerate()
            .filter_map(|(i, dir)| {
                let current = if use_cpuinfo { cpuinfo_mhz.get(i).copied() } else { None }
                    .or_else(|| khz(dir, "scaling_cur_freq"))
                    .or_else(|| khz(dir, "cpuinfo_cur_freq"))?;
                Some((current, khz(dir, "scaling_min_freq").unwrap_or(0.0), khz(dir, "scaling_max_freq").unwrap_or(0.0)))
            })
            .collect()
    };
    if rows.is_empty() {
        return None;
    }
    let n = rows.len() as f64;
    let sum = rows.iter().fold((0.0, 0.0, 0.0), |a, r| (a.0 + r.0, a.1 + r.1, a.2 + r.2));
    Some((sum.0 / n, sum.1 / n, sum.2 / n))
}

/// `/sys/devices/system/cpu/cpuN`, every N the kernel lists.
fn cpu_dirs() -> Vec<PathBuf> {
    entries("/sys/devices/system/cpu")
        .into_iter()
        .filter(|p| file_name(p).strip_prefix("cpu").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
        .collect()
}

/// Distinct physical cores: distinct `core_cpus_list` (else
/// `thread_siblings_list`) across every CPU, else distinct
/// `(physical id, core id)` in `/proc/cpuinfo`. `None` when nothing says —
/// psutil's `cpu_count(logical=False)` returned None too.
pub fn physical_cores() -> Option<usize> {
    let cpus = cpu_dirs();
    for leaf in ["core_cpus_list", "thread_siblings_list"] {
        let distinct: std::collections::BTreeSet<String> =
            cpus.iter().filter_map(|d| read_trimmed(d.join("topology").join(leaf))).collect();
        if !distinct.is_empty() {
            return Some(distinct.len());
        }
    }
    let n = read("/proc/cpuinfo").map(|t| procfs::physical_cores_from_cpuinfo(&t)).unwrap_or(0);
    (n > 0).then_some(n)
}

/// `{label: °C}` for every temperature sensor the kernel exposes.
///
/// psutil's `sensors_temperatures()` walk, flattened the way the Python probe
/// flattened it: each `hwmonN/tempM_input` (and `hwmonN/device/tempM_input`)
/// is keyed by its `tempM_label`, or by the chip's `name` when it has none,
/// in sorted path order so a repeated label goes to the last one. Only a host
/// with no hwmon temperatures at all falls back to `thermal_zone*`, keyed by
/// the zone's `type`.
pub fn temperatures() -> BTreeMap<String, f64> {
    let mut bases: Vec<PathBuf> = Vec::new();
    for chip in entries("/sys/class/hwmon") {
        for dir in [chip.clone(), chip.join("device")] {
            for file in entries(&dir) {
                let name = file_name(&file);
                if name.starts_with("temp") && name.ends_with("_input") {
                    bases.push(dir.join(name.trim_end_matches("_input")));
                }
            }
        }
    }
    bases.sort();
    bases.dedup();

    let mut out = BTreeMap::new();
    for base in &bases {
        let millideg = read_trimmed(format!("{}_input", base.display())).and_then(|v| v.parse::<f64>().ok());
        let chip = base.parent().and_then(|d| read_trimmed(d.join("name")));
        let (Some(millideg), Some(chip)) = (millideg, chip) else { continue };
        let label = read_trimmed(format!("{}_label", base.display())).unwrap_or(chip);
        out.insert(label, procfs::round_to(millideg / 1000.0, 1));
    }
    if bases.is_empty() {
        for zone in entries("/sys/class/thermal").into_iter().filter(|p| file_name(p).starts_with("thermal_zone")) {
            let millideg = read_trimmed(zone.join("temp")).and_then(|v| v.parse::<f64>().ok());
            if let (Some(millideg), Some(kind)) = (millideg, read_trimmed(zone.join("type"))) {
                out.insert(kind, procfs::round_to(millideg / 1000.0, 1));
            }
        }
    }
    out
}

/// Local wall time as Python's `datetime.now().isoformat()` wrote it:
/// `YYYY-MM-DDTHH:MM:SS.ffffff`, no zone, and no fraction at all on an exact
/// second. Local, not UTC, because that is what the retained documents on the
/// bus already say and a reader comparing old to new must not see a jump.
pub fn local_iso_now() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes into our own struct and keeps no pointer.
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return String::new();
    }
    let micros = now.subsec_micros();
    let base = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    );
    if micros == 0 { base } else { format!("{base}.{micros:06}") }
}

/// `HH:MM:SS`, local — the stamp on the console line.
pub fn local_clock() -> String {
    local_iso_now().get(11..19).unwrap_or("").to_string()
}

// ── Reads for the PI/{host} tree (src/pi.rs) ──────────────────────────────

/// Received / sent bytes per interface not excluded, from `/proc/net/dev`.
pub fn net_by_interface(exclude: &[String]) -> BTreeMap<String, (u64, u64)> {
    read("/proc/net/dev")
        .map(|t| procfs::parse_net_dev(&t))
        .unwrap_or_default()
        .into_iter()
        .filter(|(name, ..)| !excluded(exclude, name))
        .map(|(name, rx, tx)| (name, (rx, tx)))
        .collect()
}

/// One network interface as sysfs lists it (host networking: the host's).
pub struct Interface {
    pub name: String,
    pub operstate: Option<String>,
    pub mac: Option<String>,
    pub mtu: Option<u64>,
    /// Mb/s; `None` where the driver reports none (or -1: no link).
    pub speed_mbps: Option<u64>,
}

/// Every interface under `/sys/class/net` not excluded, by name.
pub fn interfaces(exclude: &[String]) -> Vec<Interface> {
    entries("/sys/class/net")
        .into_iter()
        .filter(|p| !excluded(exclude, file_name(p)))
        .map(|p| Interface {
            name: file_name(&p).to_string(),
            operstate: read_trimmed(p.join("operstate")),
            mac: read_trimmed(p.join("address")).filter(|m| m != "00:00:00:00:00:00"),
            mtu: read_trimmed(p.join("mtu")).and_then(|v| v.parse().ok()),
            speed_mbps: read_trimmed(p.join("speed")).and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).map(|v| v as u64),
        })
        .collect()
}

/// `/etc/resolv.conf` — the host's through the `/host` bind first.
pub fn resolv_conf() -> Option<String> {
    host_root().and_then(|root| read(format!("{root}/etc/resolv.conf"))).or_else(|| read("/etc/resolv.conf"))
}

/// What the board says it is: the device-tree model (a Pi), else DMI's
/// vendor + product (a PC). `None` where neither is readable.
pub fn hardware_model() -> Option<String> {
    if let Some(m) = read("/proc/device-tree/model").map(|t| t.trim_end_matches('\0').trim().to_string()).filter(|m| !m.is_empty()) {
        return Some(m);
    }
    let vendor = read_trimmed("/sys/class/dmi/id/sys_vendor");
    let product = read_trimmed("/sys/class/dmi/id/product_name");
    match (vendor, product) {
        (Some(v), Some(p)) => Some(format!("{v} {p}")),
        (v, p) => v.or(p),
    }
}

/// The kernel clock's discipline, from `adjtimex(2)` with no modes set (a
/// read; needs no capability): (synchronised, max error µs, est. error µs).
/// `None` when the call fails.
pub fn clock_discipline() -> Option<(bool, i64, i64)> {
    let mut t: libc::timex = unsafe { std::mem::zeroed() };
    // SAFETY: modes = 0 asks only to read; the kernel fills our struct.
    let state = unsafe { libc::adjtimex(&mut t) };
    if state < 0 {
        return None;
    }
    let synced = state != libc::TIME_ERROR && (t.status & libc::STA_UNSYNC) == 0;
    Some((synced, t.maxerror as i64, t.esterror as i64))
}

/// UTC now as `YYYY-MM-DDTHH:MM:SSZ` — the `last_seen` a BareMetalTelemetry row carries.
pub fn utc_iso_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: gmtime_r writes into our own struct and keeps no pointer.
    if unsafe { libc::gmtime_r(&secs, &mut tm) }.is_null() {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

/// `t` as UTC ISO-8601 with milliseconds — the timeline's stamps, where two
/// samples a second apart must still sort.
pub fn utc_iso_at(t: std::time::SystemTime) -> String {
    let since = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: gmtime_r writes into our own struct and keeps no pointer.
    if unsafe { libc::gmtime_r(&secs, &mut tm) }.is_null() {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        since.subsec_millis()
    )
}

/// Seconds since boot, from `/proc/uptime`.
pub fn uptime_s() -> Option<f64> {
    read("/proc/uptime")?.split_whitespace().next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_mountpoint_is_sized_through_the_bind() {
        assert_eq!(sized_at(Some("/host"), "/"), "/host/");
        assert_eq!(sized_at(Some("/host"), "/home"), "/host/home");
        assert_eq!(sized_at(None, "/home"), "/home");
    }

    #[test]
    fn a_trailing_star_is_a_prefix_and_anything_else_is_exact() {
        assert!(name_matches("veth*", "veth12ab"));
        assert!(!name_matches("veth*", "eth0"));
        assert!(name_matches("lo", "lo"));
        assert!(!name_matches("lo", "lo0"));
    }

    #[test]
    fn the_iso_stamp_has_pythons_shape() {
        let s = local_iso_now();
        assert_eq!(&s[4..5], "-");
        assert_eq!(&s[10..11], "T");
        assert!(s.len() == 19 || s.len() == 26, "{s}");
    }

    /// Reads the real host. Every Linux box has a /proc/stat with a `cpu`
    /// line and a /proc/meminfo with MemTotal; a zero here means a reader
    /// lost its file, not that the host is small.
    #[test]
    fn this_host_reads_as_a_machine() {
        assert!(stat().overall.total > 0);
        assert!(meminfo().get("MemTotal").copied().unwrap_or(0) > 0);
        assert!(process_count() > 0);
        assert!(!uname().0.is_empty());
    }
}
