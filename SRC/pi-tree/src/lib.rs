// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The slice of DATA.PI's manifest tree PLUGIN.DESKTOP_MONITOR serves: the
//! root `PI.json` and the IDENTITY, HOST, TIME and NETWORK domains — the four
//! that hold on any Linux host. Vendored from DATA.PI `SRC/` by `sync.py`;
//! the rules are apkaudio-ocabin's, the same reader DATA.PI's own crate uses.

include!(concat!(env!("OUT_DIR"), "/manifests.rs"));

pub use apkaudio_ocabin::{Module, Phase, Tree};

/// The tree, as DATA.PI's crate names it: target `PI`, node placeholder `{host}`.
pub const TREE: Tree = Tree { target: "PI", placeholder: "{host}", manifests: MANIFESTS, folders: FOLDERS, strays: STRAYS };

/// The four domains vendored here (folder names under DATA.PI `SRC/`).
pub const DOMAINS: [&str; 4] = ["IDENTITY", "HOST", "TIME", "NETWORK"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vendored_slice_reads_by_the_shared_rules() {
        let all = TREE.read().unwrap();
        assert!(all.len() > 4);
        assert!(all.iter().all(|m| m.path == "PI.json" || DOMAINS.iter().any(|d| m.path.starts_with(&format!("{d}/")))));
    }
}
