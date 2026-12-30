import { describe, expect, it } from "vitest";
import { askerName, cutsOf, editedLength, linesOf, optionText } from "./recovery";
import type { Cut, RecoveryItem, RecoveryOption, Segment } from "./types";

const MIN = 60000;
const item = (id: string, minutes: number): RecoveryItem => ({
  id,
  title: id,
  planned_ms: minutes * MIN,
  can_drop: true,
});
const items = [item("Panel", 40), item("Demo", 20), item("Q&A", 15)];
const trim = (id: string, to: number): Cut => ({ id, planned_ms: to * MIN, dropped: false });
const drop = (id: string, length: number): Cut => ({ id, planned_ms: length * MIN, dropped: true });
const option = (cuts: Cut[]): RecoveryOption => ({ kind: "trim_evenly", cuts, goals: [] });

describe("getting back on time", () => {
  it("says what an option does, and never calls a dropped item shorter", () => {
    expect(optionText(items, option([trim("Panel", 28)]))).toBe("Panel 40:00 → 28:00");
    expect(optionText(items, option([drop("Q&A", 15)]))).toBe("Q&A dropped");
    expect(optionText(items, option([trim("Panel", 34), trim("Demo", 17)]))).toBe(
      "2 items shorter",
    );
    expect(optionText(items, option([drop("Demo", 20), drop("Q&A", 15)]))).toBe(
      "2 items dropped",
    );
  });

  it("sends an untouched option exactly as suggested", () => {
    for (const cuts of [[trim("Panel", 34), trim("Demo", 17)], [drop("Q&A", 15)]]) {
      const lines = linesOf(items, option(cuts));
      expect(lines.map((l) => l.item.id)).toEqual(["Panel", "Demo", "Q&A"]);
      expect(cutsOf(lines)).toEqual(cuts);
    }
  });

  it("sends the numbers as adjusted, and leaves out what is not cut", () => {
    const lines = linesOf(items, option([trim("Panel", 34), trim("Demo", 17)]));
    lines[0].minutes = 10;
    lines[1].minutes = 0;
    lines[2].dropped = true;
    expect(cutsOf(lines)).toEqual([trim("Panel", 30), drop("Q&A", 15)]);
  });

  it("names whoever asked only as far as known", () => {
    const request = { by: "", items: [], cuts: [], status: "waiting" as const };
    expect(askerName(request)).toBe("The show lead");
    expect(askerName({ ...request, by: "Dana" })).toBe("Show lead Dana");
  });
});

describe("editing a segment that is cut meanwhile", () => {
  const opened = { planned: 40 * MIN, original_planned: null } as Segment;
  const cut = { planned: 28 * MIN, original_planned: 40 * MIN } as Segment;

  it("keeps the cut when only other fields were edited", () => {
    expect(editedLength(opened, cut, 40 * MIN)).toEqual(cut);
  });
  it("takes a new length as the new plan", () => {
    expect(editedLength(opened, cut, 35 * MIN)).toEqual({
      planned: 35 * MIN,
      original_planned: null,
    });
  });
});
