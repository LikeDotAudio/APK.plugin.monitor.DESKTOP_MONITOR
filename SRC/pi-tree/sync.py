#!/usr/bin/env python3
# Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
# MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
"""Re-vendor DATA.PI's PI.json + IDENTITY/HOST/TIME/NETWORK into this folder.

    python3 sync.py [path/to/DATA.PI/SRC]     # default: the monorepo checkout
    python3 sync.py --check [path]            # exit 1 when the copy differs

DATA.PI owns these manifests (including their `implemented_by`, which names
PLUGIN.DESKTOP_MONITOR on the topics it publishes). The plugin image carries no
DATA.PI tree, so the slice is a build input here; run this after DATA.PI moves.
"""
import filecmp
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOMAINS = ["IDENTITY", "HOST", "TIME", "NETWORK"]


def main(argv):
    check = "--check" in argv
    args = [a for a in argv if a != "--check"]
    src = Path(args[0]) if args else HERE.parents[3] / "DATA" / "DATA.PI" / "SRC"
    if not (src / "PI.json").is_file():
        raise SystemExit(f"no DATA.PI tree at {src}")
    if check:
        diff = [] if filecmp.cmp(src / "PI.json", HERE / "PI.json", shallow=False) else ["PI.json"]
        for d in DOMAINS:
            cmp = filecmp.dircmp(src / d, HERE / d)
            stack = [cmp]
            while stack:
                c = stack.pop()
                diff += c.left_only + c.right_only + c.diff_files
                stack += c.subdirs.values()
        print("in step" if not diff else f"differs: {diff}")
        return 1 if diff else 0
    shutil.copy2(src / "PI.json", HERE / "PI.json")
    for d in DOMAINS:
        shutil.rmtree(HERE / d, ignore_errors=True)
        shutil.copytree(src / d, HERE / d)
    print(f"vendored PI.json + {', '.join(DOMAINS)} from {src}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
