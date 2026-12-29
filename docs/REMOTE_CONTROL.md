# Remote control: HTTP, WebSocket and OSC

ProTimer can be driven from a phone, a script, Bitfocus Companion or a Stream
Deck. The control server is **off by default**. Start it from **LAN Remote ·
OSC** in the operator console, or at launch with environment variables:

| Variable | Effect |
|---|---|
| `PROTIMER_LAN_PORT=4590` | Start HTTP/WebSocket on this port. Required for the others. |
| `PROTIMER_OSC_PORT=4591` | Also listen for OSC on this UDP port. |
| `PROTIMER_LAN_PIN=1234` | Require this PIN from HTTP and WebSocket clients. |
| `PROTIMER_LAN_CREW_PIN=5678` | A second PIN that opens only the [crew page](#crew-page). Needs `PROTIMER_LAN_PIN`, and must differ from it. |

It listens on every network interface of the machine. **Without a PIN, anyone
who can reach the port can run the show, and OSC never has a PIN.** Keep it on
an isolated show network. See [SECURITY.md](../SECURITY.md).

Traffic is plain HTTP, so the PIN keeps out casual visitors, not someone
capturing packets on the same network.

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

## HTTP

| Method and path | Purpose |
|---|---|
| `GET /api/v1/state` | Current show state as JSON |
| `GET /api/v1/crew` | The rundown with live start times; accepts either PIN |
| `POST /api/v1/command` | Run one command |

`/api/state` and `/api/command` are aliases kept for existing button mappings.
If a PIN is set, send it in the `X-ProTimer-Pin` header.

```sh
curl -X POST http://192.168.1.50:4590/api/v1/command \
  -H 'X-ProTimer-Pin: 1234' \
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
| 401 | PIN missing or wrong |
| 403 | A web page from another site tried to send a command |
| 413 | Body larger than 64 KB |
| 503 | The app is not ready |
| 504 | No answer from the engine within 2 seconds |

## Commands

The same list applies to HTTP and WebSocket. Anything else, such as editing
the rundown, loading a project or changing layouts, cannot be done remotely.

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
   `X-ProTimer-Pin` with the upgrade request instead.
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
`expected_start_ms`, `expected_end_ms` and `cut_needed_ms`. Times are
milliseconds since midnight on the show day, so 02:30 the next morning is
`95400000`. A time that is unknown or no longer applies is null.

## OSC

Send to UDP port 4591. In Companion, use the *Generic OSC* module. Numbers may
be integers or floats.

| Address | Arguments |
|---|---|
| `/protimer/timer/start`, `/pause`, `/toggle`, `/reset` | |
| `/protimer/timer/adjust` | seconds (negative removes time) |
| `/protimer/cue/next`, `/protimer/cue/prev` | |
| `/protimer/cue/jump` | index (first segment is 0) |
| `/protimer/trt/start`, `/pause`, `/reset` | |
| `/protimer/message/set` | text, optional flash (0 or 1), optional auto-clear seconds |
| `/protimer/message/preset` | preset number, 1 to 9 |
| `/protimer/message/clear` | |
| `/protimer/display/blackout` | 0 or 1 |
| `/protimer/display/flash` | |

The limits and the Show Mode rule above apply here too. OSC has no reply, so a
refused message is dropped silently; check the activity log in the operator
console. ProTimer does not send OSC.
