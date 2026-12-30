# Design: Get back on time

Status: **built.** For how to use it, see
[REMOTE_CONTROL.md](../REMOTE_CONTROL.md#show-lead).

When the show runs late, HardOut already says by how much. This feature works
out how to win the time back, offers two to four ways to do it, and applies the
one a person picks.

## Can a show lead or producer choose?

Yes, there is no reason they can't. The person who decides what to cut is often
not the person at the timer. Two conditions make it safe:

1. **Their own PIN.** The crew PIN is handed out widely and must stay view
   only. A third, *lead* PIN opens the choices and nothing else: no Start, Next
   or blackout.
2. **The operator sees it first.** By default the lead's choice arrives in the
   operator window as a request to accept or decline, so the running order
   never changes under the operator's hands. A setting lets the lead's choice
   apply immediately, for teams that work that way.

| | Operator | Lead (producer) | Crew |
|---|---|---|---|
| See live times | yes | yes | yes |
| See the options | yes | yes | no |
| Pick or adjust one | applies | asks, or applies if allowed | no |
| Undo | yes | no | no |
| Run the show | yes | no | no |

## What people see

Lunch is fixed at 12:00. Three items are left before it, and the show is 12
minutes late:

| | Now | Trim evenly | Fewest changes | Drop one |
|---|---|---|---|---|
| Panel | 40 | 34 | **28** | 40 |
| Demo | 20 | 17 | 20 | 20 |
| Q&A | 15 | 12 | 15 | **dropped** |
| Lunch | 12 min short | on time | on time | on time, 3 min spare |

There is always a fourth choice, *Change nothing*. Each number can be adjusted
before applying, and the result updates as they do.

The operator gets this as a panel in the main window. The lead gets it on the
crew page they already have open, after entering the lead PIN.

## Rules

- **What must be met:** every hard anchor still ahead, each with the items in
  front of it. Without anchors, the planned end of the show. Without scheduled
  times, the running schedule difference.
- **What may be cut:** items that have not started. Never the live one, the one
  standing by, or one marked **Protected** in the rundown. An anchor keeps its
  start time.
- **How far:** whole minutes, and never below 5 minutes. Items of 5 minutes or
  less are not trimmed, though a short one may be suggested for dropping. A
  person adjusting by hand may go down to 1.
- **Trim evenly** shares the cut in proportion to length. **Fewest changes**
  takes it from the longest item first. **Drop one** removes the shortest item
  that is enough by itself, and is offered only if there is one. When several
  fixed times will be missed, it drops one item for each.
- If the cuts allowed cannot win back everything, the option says how many
  minutes are still missing. Options that come out the same are shown once.
- **Dropped** items stay in the rundown, struck through. Next and Prev pass
  over them, and the operator can still jump to one.

## What must stay true

- **The original plan is kept.** Each item remembers its original length. "How
  late are we" is measured against that, or cutting ten minutes would make the
  plan ten minutes shorter and the show would look just as late as before.
- **One step, one undo.** All changes of an option apply together, and one Undo
  puts them back, also after a crash and restart. A crash within about five
  seconds of applying loses the change, like any other edit today.
- **No stale choices.** If the show has moved on since the options were worked
  out, applying is refused with "The show moved on. Look at the new options."
- **Allowed in Show Mode.** This is the one edit to the rundown Show Mode
  permits, because that is when it is needed. It always asks to confirm, Undo
  included.
- **One request at a time.** It lapses when the show moves on and is not kept
  across a restart.

## How it is built

- `hardout-core/src/recovery.rs`: works out the options. Pure and tested like
  the rest of the core, with property tests (never cuts a protected item, never
  goes below the minimum, always reports the true remainder).
- `Segment` gains `protected`, `dropped` and `original_planned`, all optional
  in the file so existing shows open unchanged. `crew.rs` and `ledger.rs`
  measure the plan by the original length and the estimate by the current one.
- Engine commands: apply, undo, and restore the original lengths. Options carry
  a stamp that changes with the plan, which is how stale ones are spotted.
- Server: `GET /api/v1/recovery`, `POST /api/v1/recovery/preview` and
  `POST /api/v1/recovery/request`, for the lead and control PINs only. Not
  reachable through `/api/v1/command`, WebSocket or OSC. The role comes from the
  PIN, never from what the browser claims.
- After ten different wrong PINs within a minute an address is refused, the
  right PIN included, or the answer would tell a guesser which one it was. Only
  different PINs count, so a tablet still set to last week's PIN does not lock
  out everyone behind the same router.
- `HARDOUT_LAN_LEAD_PIN` for unattended machines. It needs a control PIN, and
  all PINs must differ.

As with the other pages, traffic is plain HTTP: the PIN keeps out visitors, not
someone capturing packets on the same network. A lead's name in a request is
what they typed, so only the role is certain.

## Alternatives considered

| | Smaller version | **Recommended** |
|---|---|---|
| A dropped item | Length set to 0 | Its own mark, so a 0-minute item still works |
| Spotting stale choices | Revision number, which restarts at 0 on relaunch | A stamp that never repeats |
| Going back later | Undo only | Undo, and restore original lengths |
| Size | about 1,400 lines | about 1,600, plus 700 of tests |

The wrong-PIN limit comes from the smaller version. The recommended one costs a
little more and avoids two ways of quietly getting a live show wrong.

## Choices made

1. The lead's pick needs the operator's OK unless the setting says otherwise.
2. Nothing is trimmed below 5 minutes automatically.
3. The item standing by next is not cut.
