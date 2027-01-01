# Changelog

Notable changes to HardOut. Versions follow [Semantic Versioning](https://semver.org/).

## 0.2.0

The first packaged release, for Windows, macOS and Linux.

### Highlights

- Rundown-driven speaker timer with green, amber, red and overtime states,
  live time adjustments, and total run time counting up or down.
- Time-of-day rundowns: give segments a scheduled start, and mark hard anchors
  that the show must hit. Starts past midnight are supported (`26:30`).
- Schedule difference, with a flexible or fixed-schedule policy.
- One fullscreen output per monitor, each with its own layout, and a layout
  editor with separate draft and published versions.
- Messages to stage, blackout and flash.
- Show Mode, which blocks structural edits during a show, runs a preflight
  check before arming, and keeps the machine awake.
- CSV rundown import and export, `.hardout` project files, autosave, and crash
  recovery.
- Optional LAN control by browser, HTTP, WebSocket and OSC, off by default.
  HTTP/WS require a PIN of at least 6 digits unless open access is explicitly
  allowed. OSC is a separate opt-in and cannot carry a PIN. See
  [docs/REMOTE_CONTROL.md](docs/REMOTE_CONTROL.md).

### Renamed

- ProTimer is now HardOut. Coming from a development build, uninstall it first:
  HardOut installs as a separate app. OSC addresses now start with `/hardout`,
  the PIN header is `X-HardOut-Pin`, and environment variables start with
  `HARDOUT_`. Shows are saved as `.hardout`; older `.ptshow` files still open,
  and a show interrupted by a crash in a development build is still offered for
  recovery.

### Fixed since the 0.1.0 development builds

Timing and data:

- Loading or importing a new show no longer inherits the previous show's
  anchor position, which skewed the schedule difference.
- Under the fixed-schedule policy, segments before a hard anchor are no longer
  counted as time behind once the anchor has started.
- The schedule difference is now correct after recovering from a crash that
  followed a hard anchor.
- Start times past midnight survive CSV export and editing. `26:30` used to
  become `02:30`.
- Crash-recovery checkpoints are flushed to disk, so they are more likely to
  survive a power cut.

Operator console:

- If the operator window is closed while an output is open, launching HardOut
  again brings the window back.
- A failed save, open or import now shows an error.
- After a failed open, Save no longer overwrites the file that failed to open.
- Discard draft works in the layout editor.
- Drop-down menus are readable on Linux.
- The activity log uses local time.
- Opening an output or the layout editor no longer uses a call that can
  deadlock on Windows.

Security:

- A malformed OSC packet could crash the app.
- A web page from another site could send commands to a control server that
  had no PIN.
- **Stop server** now disconnects everyone. Phones and scripts that were already
  connected used to stay connected and could still run the show, even after a
  restart with a new PIN.
- An extreme time adjustment could bypass the one-hour limit.
- Updated `cookie` to 0.18.3.
- LAN HTTP/WS no longer start without a PIN unless the operator labels
  allow-open access. PIN comparison is constant-time, failed attempts are
  limited per address, and a PIN must be at least 6 digits.
- OSC stays off unless opted in, and then binds the chosen interface.
  `HARDOUT_OSC_BIND` is required with `HARDOUT_OSC_PORT`; there is no
  `0.0.0.0` default. UDP cannot carry a PIN.
- Environment auto-start now requires `HARDOUT_LAN_AUTOSTART=1` (or console
  approval) plus a PIN of 6 or more digits; the old example `1234` is
  refused. `HARDOUT_OSC_BIND` is required whenever `HARDOUT_OSC_PORT` is
  set. The PIN is not encryption: the venue network must be closed.

### Known limitations

- Installers are not code-signed, so each operating system shows a warning.
  See [docs/INSTALL.md](docs/INSTALL.md).
- Under the fixed-schedule policy, the difference is measured against the
  segment's scheduled end. A segment that starts on time reads as ahead by its
  full length and counts down to zero.
- HardOut does not reopen the last project at launch, so
  `HARDOUT_AUTO_OPEN=1` opens only the default project's output.
- Linux deb and rpm need **glibc 2.35** and **WebKitGTK 4.1**
  (`libwebkit2gtk-4.1-0`) at runtime. The AppImage needs glibc 2.35 and
  bundles WebKitGTK 4.1; prefer deb or rpm on show machines so WebKit
  security patches come from the OS. See
  [docs/INSTALL.md](docs/INSTALL.md).
