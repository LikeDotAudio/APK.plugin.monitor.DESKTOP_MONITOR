// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Who this host IS, as opposed to what it is called (audit 2026-10-30).
//!
//! The house rule is identity = serial/MAC, never a name an operator sets: a
//! hostname can be renamed or collide. So every telemetry and status document
//! carries the host's `machine_id` (`/etc/machine-id`, read through the
//! read-only `/host` bind first) and the MAC of the interface that holds the
//! default route. A consumer that must tell two hosts apart keys on these.
//!
//! THE TOPIC IS STILL KEYED BY HOSTNAME, deliberately: the multiviewer and the
//! NMOS bridge address `MonitorProbes/LinuxDesktop/<hostname>/…` (the Python
//! probe's address), so the name stays the ADDRESS and these two are the
//! IDENTITY inside the document. Moving the key is the consumers' change too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub hostname: String,
    /// `/etc/machine-id`, 32 hex digits; `None` where the host has none.
    pub machine_id: Option<String>,
    /// The default-route interface's MAC, lower-case `aa:bb:…`; `None` without one.
    pub mac: Option<String>,
}

impl Identity {
    /// A name with no identity behind it — tests, and a host that has neither.
    pub fn named(hostname: &str) -> Self {
        Identity { hostname: hostname.to_string(), machine_id: None, mac: None }
    }

    /// This host, read once at start (neither changes while the probe runs).
    pub fn of_this_host(hostname: String) -> Self {
        let machine_id = ["/host/etc/machine-id", "/etc/machine-id"]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| parse_machine_id(&t)));
        let mac = std::fs::read_to_string("/proc/net/route")
            .ok()
            .and_then(|t| default_route_interface(&t))
            .and_then(|iface| std::fs::read_to_string(format!("/sys/class/net/{iface}/address")).ok())
            .and_then(|t| parse_mac(&t));
        Identity { hostname, machine_id, mac }
    }
}

/// `/etc/machine-id`: 32 lower-case hex digits, else nothing.
pub fn parse_machine_id(text: &str) -> Option<String> {
    let id = text.trim().to_ascii_lowercase();
    (id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) && id.chars().any(|c| c != '0')).then_some(id)
}

/// The interface of the first default route (`Destination 00000000`, `Mask
/// 00000000`) in `/proc/net/route`.
pub fn default_route_interface(text: &str) -> Option<String> {
    text.lines().skip(1).find_map(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        (cols.len() > 7 && cols[1] == "00000000" && cols[7] == "00000000").then(|| cols[0].to_string())
    })
}

/// A sysfs `address` file: six octets, not all zero (loopback has no MAC).
pub fn parse_mac(text: &str) -> Option<String> {
    let mac = text.trim().to_ascii_lowercase();
    let octets: Vec<&str> = mac.split(':').collect();
    let shaped = octets.len() == 6 && octets.iter().all(|o| o.len() == 2 && o.chars().all(|c| c.is_ascii_hexdigit()));
    (shaped && mac != "00:00:00:00:00:00").then_some(mac)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_route_names_its_interface() {
        let route = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                     docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n\
                     enp5s0\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n";
        assert_eq!(default_route_interface(route).as_deref(), Some("enp5s0"));
        assert_eq!(default_route_interface("Iface\tDestination\n"), None);
    }

    #[test]
    fn a_mac_and_a_machine_id_are_read_strictly() {
        assert_eq!(parse_mac("A0:36:BC:12:34:56\n").as_deref(), Some("a0:36:bc:12:34:56"));
        assert_eq!(parse_mac("00:00:00:00:00:00"), None);
        assert_eq!(parse_mac("not-a-mac"), None);
        assert_eq!(parse_machine_id("0123456789abcdef0123456789ABCDEF\n").as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(parse_machine_id("uninitialized"), None);
        assert_eq!(parse_machine_id(&"0".repeat(32)), None);
    }
}
