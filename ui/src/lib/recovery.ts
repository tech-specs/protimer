// Wording for getting back on time. The numbers all come from Rust.

import { fmtDuration, fmtTimeOfDay } from "./format";
import type { Cut, Goal, RecoveryItem, RecoveryRequest } from "./types";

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
