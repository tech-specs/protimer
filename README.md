<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/hardout-horizontal-dark.svg">
    <img alt="HardOut" src="docs/brand/hardout-horizontal-light.svg" width="360">
  </picture>
</h1>

[![CI](https://github.com/tech-specs/hardout/actions/workflows/ci.yml/badge.svg)](https://github.com/tech-specs/hardout/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/tech-specs/hardout?include_prereleases&label=download)](https://github.com/tech-specs/hardout/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A professional speaker timer for event professionals: rundown-driven speaker
countdowns, TRT (total run time) with count-up / count-down / schedule-diff,
operator messaging, and multi-monitor confidence-display output — fully
offline, in a single self-contained desktop app.

Built with **Rust** (authoritative timing core) and **Tauri 2** (thin webview
UI). The UI never owns time or show state: a monotonic-clock engine in Rust
pushes ~10 Hz state snapshots to every display, so all monitors flip seconds
in lockstep and paused timers can never drift.

## Download

Installers for every platform are on the
**[latest release page](https://github.com/tech-specs/hardout/releases/latest)**
— pick the file for your machine (full steps and unsigned-build notes in
[docs/INSTALL.md](docs/INSTALL.md)):

| Platform | File | Notes |
|---|---|---|
| **Windows 10/11** | `HardOut_<version>_x64.msi` | Standard MSI installer |
| Windows 10/11 | `HardOut_<version>_x64-setup.exe` | Per-user install, no admin needed |
| Windows, **air-gapped rigs** | `HardOut_<version>_x64_offline.msi` | WebView2 runtime embedded — installs with zero internet |
| **macOS 10.15+** (Intel + Apple Silicon) | `HardOut_<version>_universal.dmg` | One universal build; needs a one-time approval on first launch |
| **Debian 12+ / Ubuntu 22.04+** | `HardOut_<version>_amd64.deb` | `sudo apt install ./HardOut_*.deb` |
| **Fedora / RHEL 10** | `HardOut_<version>_x86_64.rpm` | `sudo dnf install ./HardOut_*.rpm`; RHEL needs EPEL |
| **Other Linux** (glibc 2.35+ and WebKitGTK 4.1) | `HardOut_<version>_amd64.AppImage` | `chmod +x`, then run; install `libwebkit2gtk-4.1-0` (or the distro equivalent) |

Every release includes `SHA256SUMS.txt` for download verification. Releases
are built by [`release.yml`](.github/workflows/release.yml) with enforced
size budgets (the standard installers stay in the tens of megabytes — this
is a show tool, not an Electron app). See
[docs/RELEASING.md](docs/RELEASING.md) for the release process.

## Features

- **Rundown / cue list** — segments with title, presenter, allotted time and
  notes; next/prev/jump; auto-start on advance; CSV import/export tolerant of
  real-world producer spreadsheets (columns matched by header name, BOM, CRLF,
  quoted commas, `45`, `5:00`, `1h30m` durations)
- **Time-of-day scheduling** — optional scheduled start per segment, and hard
  anchors for the times a show must hit; starts past midnight are written as
  `26:30`
- **Speaker timer** — green/amber/red thresholds (per-show default and
  per-segment override), negative counting + flash in overtime, live ±time
  adjustments that extend remaining without corrupting the schedule math
- **TRT & schedule diff** — total run time counting up or down from a target;
  schedule diff (`+behind / −ahead`) with explicit **Flexible rundown**
  (default) vs **Fixed schedule** policy for skips/jumps; under-runs banked
  only when the operator advances
- **Show Mode** — arm the show to block structural edits, project load,
  layout/output changes, and unconfirmed resets in Rust (not only the UI);
  live transport and messaging stay immediate; Pause All on the transport bar.
  A preflight check (rundown, schedule, outputs, autosave, LAN) runs before
  arming, and the machine is kept awake while armed
- **Messaging** — preset buttons (keys 1–9) + free text to the confidence
  monitors, optional flashing and auto-clear; blackout and flash-displays
- **Multi-display** — one fullscreen output per monitor, each with its own
  layout (stage countdown vs producer TRT view); fixed 1920×1080 design
  canvas scaled to any resolution, so a single output into a distribution
  amplifier works identically; monitor hotplug detection, Identify, and a
  warning when an open display stops updating
- **Branding** — theme color tokens and logo upload, embedded in the project
- **Show safety** — `.hardout` project files (zip container, atomic writes),
  rolling autosaves, crash recovery that restores cue position, actuals and
  clocks (optionally counting the downtime), close-request interception on
  output windows. Closing the operator console leaves outputs running; launch
  HardOut again to get the console back
- **Keyboard-first operation** — Space start/pause, ←/→ cues, ± adjust,
  B blackout, F flash, M message, 1–9 presets, Ctrl/Cmd+S save
- **WYSIWYG layout editor** — drag/resize/snap components on the 1920×1080
  canvas with a live **preview** fed by the running show; **Save draft**
  never mutates stage outputs; **Publish** promotes the draft (bumps
  `layout_rev`) and is blocked in Show Mode; duplicate a built-in or start
  blank, style with theme tokens, then assign published layouts to outputs
- **LAN remote + OSC** — off by default; when enabled, serves a
  self-contained browser remote (phone/tablet on the venue AP), a REST/WS
  API, and (only if opted in) a Bitfocus-Companion-friendly OSC surface
  (`/hardout/timer/start`, `/hardout/cue/next`, `/hardout/message/set` …).
  HTTP/WS require a PIN of at least 6 digits unless you explicitly allow
  open access. The PIN is not encryption: traffic is plain HTTP, so the
  venue network must be closed. OSC over UDP cannot carry a PIN. Every
  remote command is attributed by source in the operator activity log.
  HTTP/WS return an authoritative applied/rejected ack (optional client
  `id`, resulting snapshot `seq`) — transport acceptance alone is never
  treated as engine success. OSC remains fire-and-forget UDP. Full
  reference: [docs/REMOTE_CONTROL.md](docs/REMOTE_CONTROL.md)
- **Headless/rack options** — `HARDOUT_LAN_PORT` starts the control server
  at launch only with `HARDOUT_LAN_AUTOSTART=1` (or console approval) and a
  PIN or `HARDOUT_LAN_ALLOW_OPEN=1`. `HARDOUT_OSC_PORT` plus
  `HARDOUT_OSC_BIND` opts in to OSC.
  `HARDOUT_AUTO_OPEN=1` opens the default project's output at launch (the
  last project is not reloaded)

See [CHANGELOG.md](CHANGELOG.md) for what changed in each release.

Roadmap: signing/notarization for installers, reopening the last project,
structured audit log + diagnostics, accessibility modes (dense /
high-visibility / reduced-flash), per-output test patterns, rundown
drag-reorder.

## Repository layout

```
crates/hardout-core       Pure domain: timer engine, rundown, layouts, wire types.
                          No I/O, no async — deterministic and fully unit-tested.
crates/hardout-persist    .hardout container, CSV, autosave/recovery (all disk I/O).
crates/hardout-server     axum HTTP/WS + OSC LAN control.
crates/hardout-app        Tauri 2 shell: engine actor, IPC commands, windows.
ui/                       Svelte 5 + Vite multi-page frontend:
                          operator console, layout editor, display renderer.
```

## Building

Prerequisites: Rust (stable), Node 20+, and on Linux the Tauri WebKit deps:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev   # Debian/Ubuntu
```

```sh
cd ui && npm install && npm run build && cd ..
cargo test --workspace          # engine, persistence, wire-contract tests
cargo run -p hardout-app --features tauri/custom-protocol   # run the app
```

Without `--features tauri/custom-protocol` a debug build looks for the Vite dev
server and shows "Connection refused". For hot reload, use `cargo tauri dev`
(requires `cargo install tauri-cli --locked`), which starts that server itself.

Wire-format golden fixtures are checked from both sides: `cargo test` verifies
the Rust serialization, `cd ui && npm test` parses the same fixtures against
the TypeScript mirrors. Regenerate after intentional changes with
`UPDATE_GOLDENS=1 cargo test -p hardout-core`.

## Linux display note

If you see rendering flicker on fullscreen outputs with certain GPU drivers,
launch with `WEBKIT_DISABLE_COMPOSITING_MODE=1` as a troubleshooting flag.
