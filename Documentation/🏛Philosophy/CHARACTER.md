# The character of PLUGIN.DESKTOP_MONITOR

← [Philosophy](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

## What it cares about

It cares that a number is measured, not assumed. It cares that a person cannot lock themselves out of their own screen. It cares that private details stay at home.

## Its voice

It quotes the owner at the top of the timeline module: "STATUS OF TIME IS MORE VALUABLE THAN STATUS NOW NOW NOW" (`src/timeline.rs:3`).

On privacy: "MACHINE DETAIL STAYS IN LEAVES. `Gui/Panels/#` is bridged to a public broker and leaves are not" (`src/session.rs:22`).

On safety: "the person who picked a mode their monitor cannot show cannot see the button to undo it" (`src/session.rs`).

## Odd choices, and the scars behind them

- **`xrandr --current`, not `xrandr`.** A bare call probes the outputs again, and a timer would make monitors blink.
- **A 1 MiB packet limit.** The default of the MQTT library is 10 KiB. A larger publish kills the session, and the reconnect replays the queue. The config records it: 224 000 reconnects and 6.4 GB of queued tables on 2026-11-06 (`config.ini`).
- **A change is bigger than noise.** A byte rate moves by tens of percent between samples. At 5 percent, one post carried 1 084 bandwidth changes.
- **Identity is not the name.** The hostname is the address. `machine_id` and the MAC are the identity (`src/identity.rs:5`).
- **It was Python once.** The old probe used psutil. The new one parses `/proc` itself, so `cargo test` can check the arithmetic (`src/procfs.rs`).
- **One bad sensor does not stop the report.** See `src/host.rs:24`.

*Part of APK.audio. MIT Licence.*
