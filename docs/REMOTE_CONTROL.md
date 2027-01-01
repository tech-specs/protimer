# Remote control: HTTP, WebSocket and OSC

HardOut can be driven from a phone, a script, Bitfocus Companion or a Stream
Deck. The control server is **off by default**. Start it from **LAN Remote ·
OSC** in the operator console, or at launch with environment variables:

| Variable | Effect |
|---|---|
| `HARDOUT_LAN_PORT=4590` | HTTP/WebSocket port. Does nothing at launch unless auto-start is approved. |
| `HARDOUT_LAN_AUTOSTART=1` | Consent to start the LAN server at launch when `HARDOUT_LAN_PORT` is set. The operator console has the same approval. |
| `HARDOUT_LAN_PIN=123456` | Require this PIN from HTTP and WebSocket clients. At least 6 digits. |
| `HARDOUT_LAN_ALLOW_OPEN=1` | Explicit labelled choice to run HTTP/WS with no PIN. A PIN still wins if both are set. |
| `HARDOUT_OSC_PORT=4591` | Opt in to OSC on this UDP port. OSC stays off unless this is set (or the operator enables OSC in the console). |
| `HARDOUT_OSC_BIND=127.0.0.1` | Interface OSC binds. Required when `HARDOUT_OSC_PORT` is set; there is no `0.0.0.0` default. |

HTTP listens on every network interface of the machine. OSC binds the address
you chose.

**The PIN is not encryption.** HTTP and WebSocket traffic is plaintext, so
the PIN only keeps out casual visitors on a closed venue network. Someone
capturing packets on that network can read it. OSC over UDP cannot carry a
PIN at all — on-screen messages, blackout and every other OSC command are
unauthenticated. Keep the venue network closed. See
[SECURITY.md](../SECURITY.md).

## Browser remote

Open `http://<machine-ip>:4590/` on a phone or tablet.

## HTTP

| Method and path | Purpose |
|---|---|
| `GET /api/v1/state` | Current show state as JSON |
| `POST /api/v1/command` | Run one command |

`/api/state` and `/api/command` are aliases kept for existing button mappings.
If a PIN is set, send it in the `X-HardOut-Pin` header.

```sh
curl -X POST http://192.168.1.50:4590/api/v1/command \
  -H 'X-HardOut-Pin: 123456' \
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
| 429 | Too many wrong PIN attempts from this address; wait and retry |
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
   `{"type":"authenticate","pin":"123456"}` within 10 seconds. There is one
   attempt per connection. Wrong PINs also count toward a per-address limit
   with backoff. Clients that can set headers may send `X-HardOut-Pin` with
   the upgrade request instead.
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

## OSC

OSC is **off unless you opt in**. Send to the UDP port and bind address you
chose (Companion: *Generic OSC*). Numbers may be integers or floats.

OSC over UDP cannot carry a PIN. On-screen messages, blackout and the rest of
this table run with no HTTP-style auth. Bind one interface on a closed venue
network.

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
