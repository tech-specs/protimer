# Changelog

Notable changes to HardOut. Versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

- Crew page: a view-only page on the show network with the whole rundown and
  start times that move with the show. An optional crew PIN opens it without
  giving away control. See [docs/REMOTE_CONTROL.md](docs/REMOTE_CONTROL.md#crew-page).
- Bell when time is up: an optional sound on the operator's computer, off by
  default. Press **Test** to check that it can be heard.
- Browser output: any layout as a web page, for an OBS browser source, a TV or
  a spare laptop, with a see-through background if you want one. View only, and
  the crew PIN opens it. Includes a new *Stream Overlay* layout. See
  [docs/REMOTE_CONTROL.md](docs/REMOTE_CONTROL.md#browser-output).
- Get back on time: when the show runs late, HardOut offers ways to win the
  minutes back before the next fixed start or the end of the show: trim
  everything a little, cut the longest item, or drop one. Adjust the numbers,
  see the result, apply it in one step, undo it in one step. Items marked
  *Protected* are never touched. Works in Show Mode.
- A show lead or producer can pick the way back on time on their own phone: open
  the crew page, press **Show lead** and enter the new lead PIN. The operator
  accepts or declines, unless you let the lead's changes apply at once. The lead
  PIN gives no other control.
- Ten different wrong PINs from one address within a minute lock that address
  out until the minute is over.
- Paste a rundown straight from Excel or Google Sheets.
- CSV files and pasted rows open in a preview first, where you add them to the
  rundown or replace it. A duration or start time that could not be read is
  pointed out. It used to become 10 minutes, or no start time, without a word.
- Imports understand more of what spreadsheets write: `9:00 AM`, `45 min`, and
  files separated by semicolons.

The bell's timing and the paste feature are adapted from
[ProTimer](https://github.com/srdjankotarlic/protimer) by Srdjan Kotarlic, and
the browser output is inspired by it, with thanks. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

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
  See [docs/REMOTE_CONTROL.md](docs/REMOTE_CONTROL.md).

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

### Known limitations

- Installers are not code-signed, so each operating system shows a warning.
  See [docs/INSTALL.md](docs/INSTALL.md).
- Under the fixed-schedule policy, the difference is measured against the
  segment's scheduled end. A segment that starts on time reads as ahead by its
  full length and counts down to zero.
- HardOut does not reopen the last project at launch, so
  `HARDOUT_AUTO_OPEN=1` opens only the default project's output.
