// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! desktop_monitor's self test — the config loads, the parsers still parse,
//! and (at device depth) this host reads as a machine.
//!
//! Owns: the checks THIS crate can make about itself, and nothing about how
//! they are asked for. The contract in `apkaudio_contracts::self_test` owns the
//! inputs, the withdrawal and the words the answer may carry.
//!
//! WHAT A CHECK HERE MAY DO
//!
//! At [`Depth::Own`], nothing that leaves the process: the compiled-in config
//! and fixture text only. Reading `/proc` is reading the host, so that check
//! is [`Depth::Device`] and is not even evaluated when the run did not ask for
//! it — a skipped check that still opened the files would be a lie about what
//! was touched.

use apkaudio_contracts::self_test::{Check, Depth, Report};

/// The token the bus knows this plugin by, and the `[section]` in
/// `config.ini` — which `config_section_still_names_this_module` asserts.
pub const MODULE: &str = "desktop_monitor";

const CONFIG_INI: &str = include_str!("../config.ini");

pub fn self_test(depth: Depth) -> Report {
    let mut report = Report::new(MODULE, depth);

    report.record(Check::from_result(
        "landing_spots_build",
        Depth::Own,
        "both inputs and all three readbacks address a legal topic",
        landing_spots(),
    ));
    report.record(Check::from_result(
        "config_section_still_names_this_module",
        Depth::Own,
        "config.ini declares this module under the name the bus knows it by",
        config_declares_module(),
    ));
    report.record(Check::from_result(
        "every_setting_comes_from_config_ini",
        Depth::Own,
        "the compiled-in config.ini carries every key the agent reads",
        crate::Settings::from_ini(CONFIG_INI).map(|_| ()),
    ));
    report.record(Check::from_result(
        "the_pi_tree_binds_every_served_topic",
        Depth::Own,
        "each PI/{host} module this probe fills is declared by its vendored DATA.PI manifest, naming this plugin",
        {
            let (_, refused) = crate::pi::served("selftest");
            if refused.is_empty() { Ok(()) } else { Err(refused.join("; ")) }
        },
    ));
    report.record(Check::from_result(
        "a_proc_stat_line_still_parses",
        Depth::Own,
        "a fixture /proc/stat reads back as the ticks it holds",
        {
            let s = crate::procfs::parse_stat("cpu  10 0 10 70 10 0 0 0 0 0\ncpu0 10 0 10 70 10 0 0 0 0 0\nbtime 1\n");
            if s.overall.total == 100 && s.overall.idle == 80 && s.cores.len() == 1 && s.boot_time == Some(1) {
                Ok(())
            } else {
                Err(format!("parsed {s:?}"))
            }
        },
    ));

    let name = "this_host_reads_as_a_machine";
    let detail = "/proc/stat, /proc/meminfo and /proc list a CPU, memory and processes";
    if depth.covers(Depth::Device) {
        let ok = crate::host::stat().overall.total > 0
            && crate::host::meminfo().get("MemTotal").copied().unwrap_or(0) > 0
            && crate::host::process_count() > 0;
        report.record(Check::from_result(
            name,
            Depth::Device,
            detail,
            if ok { Ok(()) } else { Err("a /proc reader came back empty") },
        ));
    } else {
        report.record(Check::skipped(name, Depth::Device, detail));
    }

    report
}

fn landing_spots() -> Result<(), String> {
    use apkaudio_contracts::self_test as st;
    st::engage_topic(MODULE).map_err(|e| format!("{e:?}"))?;
    st::run_topic(MODULE).map_err(|e| format!("{e:?}"))?;
    apkaudio_contracts::baremetal_io::module_incoming(MODULE, st::LEAF_RESULT).map_err(|e| format!("{e:?}"))?;
    apkaudio_contracts::baremetal_io::module_incoming(MODULE, st::LEAF_REPORT).map_err(|e| format!("{e:?}"))?;
    Ok(())
}

/// Does `config.ini` declare `[desktop_monitor]`? The runner publishes the
/// file under the section's name; a renamed section is this plugin's config on
/// the bus under a name nothing reads.
fn config_declares_module() -> Result<(), String> {
    let wanted = format!("[{MODULE}]");
    if CONFIG_INI.lines().any(|line| line.trim() == wanted) {
        Ok(())
    } else {
        Err(format!("config.ini does not declare {wanted}"))
    }
}

/// The same self test across the workspace boundary: a depth word in, JSON out.
pub fn self_test_json(depth_word: &str) -> String {
    apkaudio_contracts::self_test::run_as_json(MODULE, depth_word, self_test)
}

#[cfg(test)]
mod tests {
    use super::*;
    use apkaudio_contracts::self_test::{Outcome, Verdict};

    #[test]
    fn the_self_test_passes_against_this_build() {
        let report = self_test(Depth::Own);
        assert_eq!(report.verdict(), Verdict::Pass, "{}", report.headline());
    }

    #[test]
    fn a_self_depth_run_reaches_no_hardware() {
        for check in self_test(Depth::Own).checks() {
            if check.depth == Depth::Device {
                assert_eq!(check.outcome, Outcome::Skipped, "{} ran at self depth", check.name);
            }
        }
    }

    #[test]
    fn a_device_run_reads_this_host() {
        let report = self_test(Depth::All);
        assert_eq!(report.verdict(), Verdict::Pass, "{}", report.headline());
    }

    #[test]
    fn the_module_name_is_a_legal_topic_segment() {
        assert!(apkaudio_contracts::topics::is_segment(MODULE));
        assert_eq!(landing_spots(), Ok(()));
    }

    #[test]
    fn the_json_door_answers_what_the_typed_one_does() {
        let typed = self_test(Depth::Own);
        let parsed = Report::from_json(&self_test_json("self")).expect("the door emits a report this crate can read back");
        assert_eq!(parsed.verdict(), typed.verdict());
        assert_eq!(parsed.counts(), typed.counts());
    }
}
