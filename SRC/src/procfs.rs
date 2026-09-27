// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The kernel's text files, parsed — and nothing that opens them.
//!
//! Owns: turning the contents of `/proc/stat`, `/proc/meminfo`, `/proc/net/dev`,
//! `/proc/diskstats`, `/proc/loadavg`, `/proc/filesystems`, `/proc/self/mounts`
//! and `/proc/cpuinfo` into numbers, and the arithmetic psutil did on them.
//! Must not: read a file. [`crate::host`] does that.
//!
//! WHY THE PARSERS TAKE `&str` AND NOT A PATH
//!
//! The probe this replaces leaned on psutil, which is a C extension nobody on
//! the bench could test without the machine it was describing. Every function
//! here is a pure function of the file's text, so `cargo test` runs them
//! against fixture strings copied from a real host, and a kernel that changes
//! a column shows up as a failing test instead of a silently wrong gauge.
//!
//! WHY THE ARITHMETIC IS PSUTIL'S, NOT A CLEANER ONE
//!
//! The telemetry document is read by the multiviewer and the NMOS bridge, and
//! a gauge that moved by a few percent the day the probe was rewritten would
//! look like the host changed. So `used` memory is `total − free − cached −
//! buffers`, CPU busy time leaves out iowait, and guest time is not counted
//! twice — each exactly as psutil 5.9 computed it.

use std::collections::BTreeMap;

/// One line of `/proc/stat`'s `cpu` block, reduced to the two sums a
/// percentage needs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    /// Every tick the CPU spent, guest time excluded (it is already inside
    /// `user` and `nice`, and psutil does not count it twice).
    pub total: u64,
    /// Ticks spent idle or waiting on I/O — the two psutil calls not busy.
    pub idle: u64,
}

/// What `/proc/stat` says that this probe reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stat {
    pub overall: CpuTimes,
    /// One per `cpuN` line, in the kernel's order — the online CPUs.
    pub cores: Vec<CpuTimes>,
    /// `btime`, seconds since the epoch.
    pub boot_time: Option<u64>,
}

/// The ten `/proc/stat` columns, by position: user nice system idle iowait
/// irq softirq steal guest guest_nice. Older kernels print fewer; a missing
/// column is zero.
fn cpu_times(fields: &[&str]) -> CpuTimes {
    let n: Vec<u64> = fields.iter().map(|f| f.parse().unwrap_or(0)).collect();
    let at = |i: usize| n.get(i).copied().unwrap_or(0);
    let sum: u64 = n.iter().take(10).sum();
    let guest = at(8) + at(9);
    CpuTimes { total: sum.saturating_sub(guest), idle: at(3) + at(4) }
}

pub fn parse_stat(text: &str) -> Stat {
    let mut stat = Stat::default();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let rest: Vec<&str> = parts.collect();
        if key == "cpu" {
            stat.overall = cpu_times(&rest);
        } else if key.starts_with("cpu") && key[3..].chars().all(|c| c.is_ascii_digit()) {
            stat.cores.push(cpu_times(&rest));
        } else if key == "btime" {
            stat.boot_time = rest.first().and_then(|v| v.parse().ok());
        }
    }
    stat
}

/// Busy share of the ticks between two readings, one decimal — psutil's
/// `cpu_percent(interval=None)`. No ticks elapsed reads 0.0, as psutil did.
pub fn cpu_percent(before: CpuTimes, after: CpuTimes) -> f64 {
    let total = after.total.saturating_sub(before.total);
    if total == 0 {
        return 0.0;
    }
    let idle = after.idle.saturating_sub(before.idle);
    let busy = total.saturating_sub(idle) as f64;
    round_to(busy / total as f64 * 100.0, 1).clamp(0.0, 100.0)
}

/// `/proc/meminfo` as `{Key: bytes}`. Values the kernel prints in kB are
/// scaled; the few it prints bare (HugePages counts) are kept as printed.
pub fn parse_meminfo(text: &str) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else { continue };
        let mut words = rest.split_whitespace();
        let Some(value) = words.next().and_then(|v| v.parse::<u64>().ok()) else { continue };
        let scale = if words.next() == Some("kB") { 1024 } else { 1 };
        out.insert(key.trim().to_string(), value * scale);
    }
    out
}

/// psutil's `virtual_memory()`, in bytes, plus its percentage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub used: u64,
    pub percent: f64,
}

impl Memory {
    pub fn from_meminfo(info: &BTreeMap<String, u64>) -> Self {
        let get = |k: &str| info.get(k).copied().unwrap_or(0);
        let total = get("MemTotal");
        let free = get("MemFree");
        let buffers = get("Buffers");
        // psutil folds the reclaimable slab into "cached", as `free` does.
        let cached = get("Cached") + get("SReclaimable");
        // MemAvailable is the kernel's own estimate (3.14+). psutil's fallback
        // for older kernels is a page of heuristics; free + buffers + cached
        // is the honest lower bound and nothing on this bench predates 3.14.
        let available = info.get("MemAvailable").copied().unwrap_or(free + buffers + cached);
        let used = match total.checked_sub(free + cached + buffers) {
            Some(used) => used,
            None => total.saturating_sub(free),
        };
        let percent = usage_percent(total.saturating_sub(available), total);
        Memory { total, available: available.min(total), used, percent }
    }
}

/// psutil's `swap_memory()`: total, used, percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swap {
    pub total: u64,
    pub used: u64,
    pub percent: f64,
}

impl Swap {
    pub fn from_meminfo(info: &BTreeMap<String, u64>) -> Self {
        let total = info.get("SwapTotal").copied().unwrap_or(0);
        let free = info.get("SwapFree").copied().unwrap_or(0);
        let used = total.saturating_sub(free);
        Swap { total, used, percent: usage_percent(used, total) }
    }
}

/// `/proc/net/dev`: `(interface, rx_bytes, tx_bytes)` per line, every
/// interface the kernel lists — none named here.
pub fn parse_net_dev(text: &str) -> Vec<(String, u64, u64)> {
    text.lines()
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let fields: Vec<u64> = counters.split_whitespace().filter_map(|f| f.parse().ok()).collect();
            // Receive is eight columns, transmit starts at the ninth.
            Some((name.trim().to_string(), *fields.first()?, *fields.get(8)?))
        })
        .collect()
}

/// `/proc/diskstats`: `(device, sectors_read, sectors_written)`. The columns
/// are major, minor, name, then reads, merged, SECTORS READ, ms, writes,
/// merged, SECTORS WRITTEN.
pub fn parse_diskstats(text: &str) -> Vec<(String, u64, u64)> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let num = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
            Some((f.get(2)?.to_string(), num(5)?, num(9)?))
        })
        .collect()
}

/// The unit `/proc/diskstats` counts sectors in. It is 512 bytes whatever the
/// device's own sector size — the kernel's ABI, not a tunable.
pub const DISKSTATS_SECTOR_BYTES: u64 = 512;

/// `/proc/loadavg`'s first three fields.
pub fn parse_loadavg(text: &str) -> Option<(f64, f64, f64)> {
    let mut it = text.split_whitespace().map(|v| v.parse::<f64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// The filesystem types `/proc/filesystems` does NOT mark `nodev` — the ones
/// backed by a device, which is what psutil's `disk_partitions(all=False)`
/// kept. `zfs` is `nodev` to the kernel and psutil kept it anyway; so does this.
pub fn parse_physical_filesystems(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let first = words.next()?;
            match words.next() {
                None => Some(first.to_string()),
                Some("zfs") if first == "nodev" => Some("zfs".to_string()),
                _ => None,
            }
        })
        .collect()
}

/// One line of `/proc/self/mounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub device: String,
    pub mountpoint: String,
    pub fstype: String,
}

pub fn parse_mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            Some(Mount {
                device: unescape_octal(f.next()?),
                mountpoint: unescape_octal(f.next()?),
                fstype: f.next()?.to_string(),
            })
        })
        .collect()
}

/// The mounts table writes a space as `\040`, a tab as `\011` and so on —
/// three octal digits after a backslash. Anything else passes through.
fn unescape_octal(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() &&bytes[i + 1..i + 4].iter().all(|b| (b'0'..=b'7').contains(b)) {
            let code = (bytes[i + 1] - b'0') * 64 + (bytes[i + 2] - b'0') * 8 + (bytes[i + 3] - b'0');
            out.push(code);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Every `cpu MHz` value in `/proc/cpuinfo`, in order — psutil's fallback for
/// a host without cpufreq in sysfs (most VMs).
pub fn parse_cpuinfo_mhz(text: &str) -> Vec<f64> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            if key.trim().eq_ignore_ascii_case("cpu MHz") {
                value.trim().parse().ok()
            } else {
                None
            }
        })
        .collect()
}

/// Distinct `(physical id, core id)` pairs in `/proc/cpuinfo` — psutil's last
/// resort for the physical core count when sysfs has no topology.
pub fn physical_cores_from_cpuinfo(text: &str) -> usize {
    let mut pairs = std::collections::BTreeSet::new();
    let (mut package, mut core) = (None::<String>, None::<String>);
    for line in text.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if let (Some(p), Some(c)) = (package.take(), core.take()) {
                pairs.insert((p, c));
            }
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            match key.trim() {
                "physical id" => package = Some(value.trim().to_string()),
                "core id" => core = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    pairs.len()
}

/// `used / total` as a percentage, one decimal; 0.0 for an empty total —
/// psutil's `usage_percent(…, round_=1)`.
pub fn usage_percent(used: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    round_to(used as f64 / total as f64 * 100.0, 1)
}

/// Python's `round(x, n)` for the magnitudes this probe publishes.
pub fn round_to(x: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (x * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  100 10 50 800 40 0 0 0 20 0\n\
cpu0 50 5 25 400 20 0 0 0 10 0\n\
cpu1 50 5 25 400 20 0 0 0 10 0\n\
intr 12345 0 0\n\
ctxt 999\n\
btime 1758800000\n\
processes 4242\n";

    #[test]
    fn stat_splits_overall_cores_and_boot_time() {
        let s = parse_stat(STAT);
        // 100+10+50+800+40+20 = 1020, less 20 of guest time already in user.
        assert_eq!(s.overall, CpuTimes { total: 1000, idle: 840 });
        assert_eq!(s.cores.len(), 2);
        assert_eq!(s.cores[0], CpuTimes { total: 500, idle: 420 });
        assert_eq!(s.boot_time, Some(1_758_800_000));
    }

    #[test]
    fn cpu_percent_is_busy_over_total_between_two_readings() {
        let a = CpuTimes { total: 1000, idle: 800 };
        let b = CpuTimes { total: 1200, idle: 950 };
        // 200 ticks, 150 of them idle: 25 % busy.
        assert_eq!(cpu_percent(a, b), 25.0);
        assert_eq!(cpu_percent(b, b), 0.0, "no ticks elapsed reads zero, not NaN");
    }

    const MEMINFO: &str = "MemTotal:       16000000 kB\n\
MemFree:         2000000 kB\n\
MemAvailable:    8000000 kB\n\
Buffers:          500000 kB\n\
Cached:          4000000 kB\n\
SReclaimable:     500000 kB\n\
SwapTotal:       4000000 kB\n\
SwapFree:        3000000 kB\n\
HugePages_Total:       0\n";

    #[test]
    fn meminfo_scales_kilobytes_and_keeps_bare_counts() {
        let m = parse_meminfo(MEMINFO);
        assert_eq!(m["MemTotal"], 16_000_000 * 1024);
        assert_eq!(m["HugePages_Total"], 0);
    }

    #[test]
    fn memory_is_psutils_arithmetic() {
        let mem = Memory::from_meminfo(&parse_meminfo(MEMINFO));
        assert_eq!(mem.total, 16_000_000 * 1024);
        assert_eq!(mem.available, 8_000_000 * 1024);
        // total − free − (cached + sreclaimable) − buffers
        assert_eq!(mem.used, (16_000_000 - 2_000_000 - 4_500_000 - 500_000) * 1024);
        assert_eq!(mem.percent, 50.0);
        let swap = Swap::from_meminfo(&parse_meminfo(MEMINFO));
        assert_eq!(swap.used, 1_000_000 * 1024);
        assert_eq!(swap.percent, 25.0);
    }

    #[test]
    fn no_swap_is_zero_percent_not_a_division_by_zero() {
        let swap = Swap::from_meminfo(&parse_meminfo("SwapTotal: 0 kB\nSwapFree: 0 kB\n"));
        assert_eq!(swap.percent, 0.0);
    }

    const NET_DEV: &str = "Inter-|   Receive                                                |  Transmit\n \
face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    \
lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0\n  \
eth0:5000 50 0 0 0 0 0 3 7000 60 0 0 0 0 0 0\n";

    #[test]
    fn net_dev_reads_rx_and_tx_bytes_per_interface() {
        let rows = parse_net_dev(NET_DEV);
        assert_eq!(rows, vec![("lo".into(), 1000, 1000), ("eth0".into(), 5000, 7000)]);
    }

    #[test]
    fn diskstats_reads_sector_columns() {
        let rows = parse_diskstats(
            "   7       0 loop0 14 0 34 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n \
259       0 nvme0n1 100 2 2048 30 200 4 4096 60 0 90 90\n",
        );
        assert_eq!(rows[1], ("nvme0n1".into(), 2048, 4096));
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn loadavg_is_the_first_three_fields() {
        assert_eq!(parse_loadavg("0.52 0.58 0.59 2/1234 56789\n"), Some((0.52, 0.58, 0.59)));
        assert_eq!(parse_loadavg("garbage"), None);
    }

    #[test]
    fn physical_filesystems_are_the_ones_not_marked_nodev() {
        let fs = parse_physical_filesystems("nodev\tsysfs\nnodev\ttmpfs\n\text4\n\tvfat\nnodev\tzfs\n");
        assert_eq!(fs, vec!["ext4", "vfat", "zfs"]);
    }

    #[test]
    fn mounts_unescape_spaces_in_paths() {
        let m = parse_mounts("/dev/sda1 /mnt/My\\040Disk ext4 rw,relatime 0 0\nproc /proc proc rw 0 0\n");
        assert_eq!(m[0].mountpoint, "/mnt/My Disk");
        assert_eq!(m[0].fstype, "ext4");
        assert_eq!(m[1].device, "proc");
    }

    const CPUINFO: &str = "processor\t: 0\nphysical id\t: 0\ncore id\t\t: 0\ncpu MHz\t\t: 2400.000\n\n\
processor\t: 1\nphysical id\t: 0\ncore id\t\t: 0\ncpu MHz\t\t: 2600.500\n\n\
processor\t: 2\nphysical id\t: 0\ncore id\t\t: 1\ncpu MHz\t\t: 1200.000\n";

    #[test]
    fn cpuinfo_gives_frequencies_and_distinct_cores() {
        assert_eq!(parse_cpuinfo_mhz(CPUINFO), vec![2400.0, 2600.5, 1200.0]);
        // Three logical CPUs, two of them hyperthreads of core 0.
        assert_eq!(physical_cores_from_cpuinfo(CPUINFO), 2);
    }
}
