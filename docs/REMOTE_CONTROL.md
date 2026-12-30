# Remote control: HTTP, WebSocket and OSC

HardOut can be driven from a phone, a script, Bitfocus Companion or a Stream
Deck. The control server is **off by default**. Start it from **LAN Remote ·
OSC** in the operator console, or at launch with environment variables:

| Variable | Effect |
|---|---|
| `HARDOUT_LAN_PORT=4590` | Start HTTP/WebSocket on this port. Required for the others. |
| `HARDOUT_OSC_PORT=4591` | Also listen for OSC on this UDP port. |
| `HARDOUT_LAN_PIN=1234` | Require this PIN from HTTP and WebSocket clients. |
| `HARDOUT_LAN_LEAD_PIN=3456` | A PIN for a [show lead](#show-lead): the crew page, the browser output, and asking for a way to get back on time. |
| `HARDOUT_LAN_CREW_PIN=5678` | A PIN that opens only the [crew page](#crew-page) and the [browser output](#browser-output). |

The lead and crew PINs need `HARDOUT_LAN_PIN`, and all PINs must differ.

It listens on every network interface of the machine. **Without a PIN, anyone
who can reach the port can run the show, and OSC never has a PIN.** Keep it on
an isolated show network. See [SECURITY.md](../SECURITY.md).

Traffic is plain HTTP, so the PIN keeps out casual visitors, not someone
capturing packets on the same network. Ten different wrong PINs from one address
within a minute lock that address out until the minute is over. Repeating the
same wrong PIN counts once.

## Browser remote

Open `http://<machine-ip>:4590/` on a phone or tablet.

## Crew page

Open `http://<machine-ip>:4590/crew` on any phone, tablet or TV backstage. It
shows the whole rundown with start times that move as the show runs late or
early, and it has no controls.

- An item follows straight on from the one before it, but is never expected
  before its own scheduled start. Gaps in the plan absorb lateness.
- A hard anchor always keeps its time. If the items before it no longer fit,
  the page says how much time they must lose.
- Before the first cue the page shows the plan. Once **Show Mode** is armed, a
  late start moves the times too.
- Durations alone are enough once the show is running. "Late" and "early" need
  at least one scheduled start.
- Segment notes are not shown.

To share the page without sharing control, set a control PIN and a different
**crew PIN**, and give the crew only the crew PIN. Without a crew PIN the page
asks for the control PIN. **With no PIN at all, anyone on the network can open
the browser remote and run the show.**

The page updates every two seconds and says so when it loses its connection.

## Show lead

A show lead or producer can choose how to get back on time without touching the
timer. Set a **lead PIN**. They open the crew page, press **Show lead** at the
bottom and enter it.

When the show runs late, the page then offers the same choices as the operator's
**Get back on time** panel. The lead picks one, adjusts it, sees how it would
come out, and presses **Ask the operator**. The running order changes only when
the operator accepts. One request can wait at a time, and it lapses when the
show moves on.

To let the lead's changes apply at once, turn on **Show lead can cut time
without asking** in the show settings. Only the operator can undo them.

The lead PIN gives no other control. The control PIN works here too.

## Browser output

Any published layout as a web page: a browser source in OBS or vMix, a smart
TV, a spare laptop. It has no controls and leaves out segment notes.

The easiest way to get the address is **LAN Remote · OSC** in the operator
console: start the server, choose a layout, and copy the line it shows. By hand:

```
http://<machine-ip>:4590/output?layout=builtin.overlay&transparent=1#pin=5678
```

| Part | Meaning |
|---|---|
| `layout` | Layout id. `builtin.overlay` is a small timer in the bottom right corner. Default: `builtin.stage` |
| `transparent=1` | See-through background, to lay the timer over video |
| `#pin=` | Any of the PINs. Prefer the crew PIN: anyone who sees the address can read it. Browsers do not send this part with the page request or write it to server logs |

In OBS, add a **Browser** source with this address, width 1920 and height 1080.

- Changes to the layout, theme or logo appear by themselves.
- With a transparent background, blackout hides everything, **Flash** does
  nothing, and a lost connection leaves the picture empty instead of showing a
  message or a frozen clock on the stream.
- With a normal background, a lost connection is announced on the page. It
  reconnects by itself either way.

Scripts can open the same stream at `ws://<machine-ip>:4590/ws/v1/output`. It
works like the [WebSocket](#websocket) below, but accepts any of the PINs and
ignores commands.

## HTTP

| Method and path | Purpose |
|---|---|
| `GET /api/v1/state` | Current show state as JSON |
| `POST /api/v1/command` | Run one command |
| `GET /api/v1/crew` | The rundown with live start times; accepts any of the PINs |
| `GET /api/v1/output` | Theme and published layouts for the browser output; accepts any of the PINs |
| `GET /api/v1/recovery` | [Ways to get back on time](#getting-back-on-time); lead or control PIN |
| `POST /api/v1/recovery/preview` | How a set of cuts would come out; lead or control PIN |
| `POST /api/v1/recovery/request` | Ask the operator for a set of cuts; lead or control PIN |

`/api/state` and `/api/command` are aliases kept for existing button mappings.
If a PIN is set, send it in the `X-HardOut-Pin` header.

```sh
curl -X POST http://192.168.1.50:4590/api/v1/command \
  -H 'X-HardOut-Pin: 1234' \
  -d '{"type":"adjust_timer","delta_ms":60000,"id":"button-7"}'
```

```json
{"status":"applied","id":"button-7","seq":412}
```

`id` is optional (up to 128 characters) and is echoed back; one is generated
if you leave it out. `seq` is the state sequence number after the command.

`applied` means the engine accepted the command. One with nothing to act on,
such as a jump to a segment that does not exist, is still `applied` and changes
nothing.

| Status | Meaning |
|---|---|
| 200 | `applied` |
| 409 | `rejected`: the engine refused it; the body has a `reason` |
| 400 | Not valid JSON, not an allowed command, or a value out of range |
| 401 | PIN missing or wrong, or it does not open this |
| 403 | A web page from another site tried to send a command |
| 413 | Body larger than 64 KB |
| 429 | Too many wrong PINs from this address; try again in a minute |
| 503 | The app is not ready |
| 504 | No answer from the engine within 2 seconds |

## Commands

The same list applies to HTTP and WebSocket. Anything else, such as loading a
project or changing layouts, cannot be done remotely. The one way to change the
rundown is [getting back on time](#getting-back-on-time).

| `type` | Other fields | Limits |
|---|---|---|
| `start_timer`, `pause_timer`, `toggle_timer`, `reset_timer` | | |
| `adjust_timer` | `delta_ms` (negative removes time) | ±1 hour per command |
| `next_cue`, `prev_cue` | | |
| `jump_to_index` | `index` (first segment is 0) | |
| `jump_to_cue` | `id` (segment id from the state) | |
| `start_trt`, `pause_trt`, `reset_trt` | | |
| `pause_all` | | |
| `set_message` | `text`, optional `flash`, optional `auto_clear_ms` | 200 characters, 1 hour |
| `message_preset` | `n` | 1 to 9 |
| `clear_message` | | |
| `blackout` | `on` (true or false) | |
| `flash_displays` | | |

`reset_timer` and `reset_trt` are rejected while **Show Mode** is armed. Those
resets need confirmation at the operator console.

## WebSocket

Connect to `ws://<machine-ip>:4590/ws/v1` (`/ws` is an alias).

1. If a PIN is set, the server sends `{"type":"auth_required"}`. Reply with
   `{"type":"authenticate","pin":"1234"}` within 10 seconds. There is one
   attempt per connection. Clients that can set headers may send
   `X-HardOut-Pin` with the upgrade request instead.
2. The server sends `{"type":"authenticated"}`, then the current state, then a
   new state whenever something changes (about 10 per second while a clock
   runs). A slow client skips to the newest state.
3. Send commands in the same JSON form as HTTP. Each valid one is answered
   with `{"type":"ack","status":"applied",…}` or `"rejected"`. State frames
   have no `type` field.

Invalid commands are ignored without a reply, and so is anything beyond 25
commands per second on one connection.

## State

The fields most integrations need:

| Field | Meaning |
|---|---|
| `timer.remaining_ms` | Time left; negative in overtime |
| `timer.running` | Whether the speaker timer is running |
| `timer.phase` | `idle`, `green`, `amber`, `red` or `overtime` |
| `trt.elapsed_ms`, `trt.remaining_ms` | Total run time; `remaining_ms` is null when counting up |
| `diff_ms` | Schedule difference; positive is behind, negative is ahead |
| `cue.index`, `cue.total`, `cue.current`, `cue.next` | Position in the rundown |
| `message` | Message on stage, or null |
| `blackout` | Whether the displays are blacked out |
| `show_mode` | `setup` or `show` |
| `seq` | Increases with each state |

### Crew view

`GET /api/v1/crew` returns `show`, `now_ms`, `timer`, `late_ms`,
`planned_end_ms`, `expected_end_ms` and `items`. Each item has a `status`
(`past`, `standby`, `live` or `upcoming`), `planned_start_ms`,
`expected_start_ms`, `expected_end_ms` and `cut_needed_ms`. Its length is
`planned_ms`, and `original_ms` is what the plan said before it was cut to get
back on time. An item with `dropped` set has no expected times. Times are
milliseconds since midnight on the show day, so 02:30 the next morning is
`95400000`. A time that is unknown or no longer applies is null.

### Getting back on time

`GET /api/v1/recovery` returns:

| Field | Meaning |
|---|---|
| `stamp` | Identifies this state of the rundown; send it with a request |
| `goals` | What the show is running over: `title`, `at_ms`, `over_ms`, and `anchor` (segment id, or null for the end of the show). Empty when on time |
| `items` | What may still be cut: `id`, `title`, `planned_ms`, `can_drop` |
| `options` | Suggestions: `kind` (`trim_evenly`, `fewest_changes` or `drop_one`), `cuts`, and the `goals` as they would then stand |
| `request` | The latest request, or null: `by`, `items`, `cuts`, and `status` (`waiting`, `accepted`, `declined` or `lapsed`) |
| `lead_applies` | Whether a request applies at once |
| `can_undo`, `can_restore` | Whether the operator can undo the last change or restore the original lengths |

A cut is `{"id":"…","planned_ms":1680000,"dropped":false}`, where `planned_ms`
is the new length.

- `preview` takes `{"cuts":[…]}`, returns the `goals` and changes nothing. It
  answers 409 with a `reason` if these cuts cannot be made.
- `request` takes `{"stamp":"…","cuts":[…],"by":"Dana"}`; `by` is optional. It
  returns the updated view, or 409 with a `reason` if the show has moved on or
  another request is waiting.

## OSC

Send to UDP port 4591. In Companion, use the *Generic OSC* module. Numbers may
be integers or floats.

| Address | Arguments |
|---|---|
| `/hardout/timer/start`, `/pause`, `/toggle`, `/reset` | |
| `/hardout/timer/adjust` | seconds (negative removes time) |
| `/hardout/cue/next`, `/hardout/cue/prev` | |
| `/hardout/cue/jump` | index (first segment is 0) |
| `/hardout/trt/start`, `/pause`, `/reset` | |
| `/hardout/message/set` | text, optional flash (0 or 1), optional auto-clear seconds |
| `/hardout/message/preset` | preset number, 1 to 9 |
| `/hardout/message/clear` | |
| `/hardout/display/blackout` | 0 or 1 |
| `/hardout/display/flash` | |

The limits and the Show Mode rule above apply here too. OSC has no reply, so a
refused message is dropped silently; check the activity log in the operator
console. HardOut does not send OSC.
