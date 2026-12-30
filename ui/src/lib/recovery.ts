// Getting back on time: wording, and the numbers as adjusted by hand. What to
// suggest and how it comes out is worked out in Rust.

import { fmtDuration, fmtTimeOfDay } from "./format";
import type { Cut, Goal, RecoveryItem, RecoveryOption, RecoveryRequest, Segment } from "./types";

/** To the nearest minute: less than half a minute over is on time. */
export function goalText(goal: Goal): string {
  const minutes = Math.round(goal.over_ms / 60000);
  if (minutes > 0) return `${minutes} min over`;
  return minutes < 0 ? `${-minutes} min to spare` : "on time";
}

export const isMissed = (goal: Goal) => goal.over_ms >= 30000;

/** "Lunch 12:00", "End of show 17:30". */
export function goalName(goal: Goal): string {
  const name = goal.anchor === null ? "End of show" : goal.title;
  return goal.at_ms === null ? name : `${name} ${fmtTimeOfDay(Math.floor(goal.at_ms / 60000))}`;
}

/** Only the role is certain; the name is what they typed. */
export const askerName = (request: RecoveryRequest) =>
  request.by ? `Show lead ${request.by}` : "The show lead";

export function changeText(items: RecoveryItem[], cut: Cut): string {
  const item = items.find((i) => i.id === cut.id);
  if (!item) return "";
  return cut.dropped
    ? `${item.title} dropped`
    : `${item.title} ${fmtDuration(item.planned_ms)} → ${fmtDuration(cut.planned_ms)}`;
}

/** What an option does, in a few words. */
export function optionText(items: RecoveryItem[], option: RecoveryOption): string {
  const [first] = option.cuts;
  return option.cuts.length === 1
    ? changeText(items, first)
    : `${option.cuts.length} items ${first.dropped ? "dropped" : "shorter"}`;
}

/** One item of the chosen option, with the minutes to cut as adjusted so far. */
export interface Line {
  item: RecoveryItem;
  minutes: number;
  dropped: boolean;
}

export const linesOf = (items: RecoveryItem[], option: RecoveryOption): Line[] =>
  items.map((item) => {
    const cut = option.cuts.find((c) => c.id === item.id);
    const dropped = cut?.dropped ?? false;
    return {
      item,
      dropped,
      minutes: cut && !dropped ? (item.planned_ms - cut.planned_ms) / 60000 : 0,
    };
  });

export const cutsOf = (lines: Line[]): Cut[] =>
  lines
    .filter((l) => l.dropped || l.minutes > 0)
    .map((l) => ({
      id: l.item.id,
      planned_ms: l.item.planned_ms - (l.dropped ? 0 : l.minutes * 60000),
      dropped: l.dropped,
    }));

/**
 * The length after an edit in the rundown form. A length changed there is a new
 * plan. Otherwise the segment keeps the one it has now: it may have been cut
 * while the form was open.
 */
export const editedLength = (
  opened: Segment,
  now: Segment,
  typed: number,
): Pick<Segment, "planned" | "original_planned"> =>
  typed === opened.planned
    ? { planned: now.planned, original_planned: now.original_planned }
    : { planned: typed, original_planned: null };
