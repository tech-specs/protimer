// Two-sided wire contract: parse the golden fixtures cargo test writes and
// assert they satisfy the TypeScript mirrors in types.ts.

import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type {
  Command,
  CrewView,
  Layout,
  Project,
  RecoveryView,
  StateSnapshot,
  Theme,
} from "./types";
import { fmtShowDayTime, fmtTimeOfDay, parseTimeOfDay } from "./format";
import { changeText, goalText } from "./recovery";

const FIXTURES = join(__dirname, "../../../crates/hardout-core/tests/fixtures/wire");

function load<T>(name: string): T {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), "utf8")) as T;
}

describe("wire contract", () => {
  it("fixtures exist (run cargo test with UPDATE_GOLDENS=1 first)", () => {
    expect(readdirSync(FIXTURES).length).toBeGreaterThan(0);
  });

  it("snapshot parses with expected shape", () => {
    const snap = load<StateSnapshot>("snapshot");
    expect(typeof snap.seq).toBe("number");
    expect(typeof snap.timer.remaining_ms).toBe("number");
    expect(["idle", "green", "amber", "red", "overtime"]).toContain(snap.timer.phase);
    expect(snap.timer.running).toBe(true);
    expect(snap.trt.running).toBe(true);
    expect(typeof snap.diff_ms).toBe("number");
    expect(snap.cue.current?.title).toBe("Keynote");
    // Time-of-day fields ride along even on duration-only rundowns.
    expect(snap.cue.current).toHaveProperty("scheduled_start_ms");
    expect(snap.cue.current?.anchor).toBe(false);
    expect(snap.cue.next?.title).toBe("Q&A");
    expect(snap.message?.text).toBe("SMILE");
    expect(typeof snap.flash_seq).toBe("number");
    expect(typeof snap.time_up_seq).toBe("number");
    expect(typeof snap.rundown_rev).toBe("number");
    expect(typeof snap.doc_rev).toBe("number");
    expect(["setup", "show"]).toContain(snap.show_mode);
  });

  it("crew view parses with expected shape", () => {
    const crew = load<CrewView>("crew_view");
    expect(crew.show).toBe("Demo Show");
    expect(crew.timer?.running).toBe(true);
    const [live, anchor] = crew.items;
    expect(live.status).toBe("live");
    expect(live.expected_start_ms).toBeNull();
    expect(live.expected_end_ms).toBe(crew.now_ms! + crew.timer!.remaining_ms);
    expect(anchor.status).toBe("upcoming");
    expect(anchor.expected_start_ms).toBe(anchor.planned_start_ms);
    expect(anchor.cut_needed_ms).toBe(300000);
    expect(anchor.original_ms).toBe(anchor.planned_ms);
    expect(anchor.dropped).toBe(false);
    // The operator's notes never leave the machine this way.
    expect(live).not.toHaveProperty("notes");
  });

  it("recovery options parse with expected shape", () => {
    const view = load<RecoveryView>("recovery");
    const [goal] = view.goals;
    expect(goal.title).toBe("Satellite");
    expect(goalText(goal)).toBe("4 min over");
    const [trim, drop] = view.options;
    expect(trim.kind).toBe("trim_evenly");
    expect(goalText(trim.goals[0])).toBe("on time");
    expect(changeText(view.items, trim.cuts[0])).toBe("Panel 15:00 → 11:00");
    expect(goalText(drop.goals[0])).toBe("11 min to spare");
    expect(changeText(view.items, drop.cuts[0])).toBe("Panel dropped");
    expect(view.request?.status).toBe("waiting");
    expect(view.request?.items[0].id).toBe(view.request?.cuts[0].id);
  });

  it("command fixtures parse as tagged unions", () => {
    const files = readdirSync(FIXTURES).filter((f) => f.startsWith("cmd_"));
    expect(files.length).toBeGreaterThanOrEqual(10);
    for (const f of files) {
      const cmd = load<Command>(f.replace(/\.json$/, ""));
      expect(typeof cmd.type).toBe("string");
    }
    const adjust = load<Command>("cmd_adjust_timer");
    if (adjust.type === "adjust_timer") {
      expect(adjust.delta_ms).toBe(-60000);
    } else {
      throw new Error("wrong tag");
    }
    const trt = load<Command>("cmd_set_trt_mode");
    if (trt.type === "set_trt_mode" && trt.mode.mode === "count_down") {
      expect(trt.mode.from).toBe(3600000);
    } else {
      throw new Error("wrong trt mode shape");
    }
  });

  it("theme + layout fixtures parse", () => {
    const theme = load<Theme>("theme_default");
    expect(theme.colors["green"]).toMatch(/^#/);
    expect(theme.fonts["mono"]).toBeTruthy();
    const layout = load<Layout>("layout_stage");
    expect(layout.id).toBe("builtin.stage");
    expect(layout.canvas.w).toBe(1920);
    expect(layout.components.some((c) => c.kind === "speaker_timer")).toBe(true);
  });

  it("project fixture parses", () => {
    const project = load<Project>("project");
    expect(project.schema).toBe(1);
    expect(project.settings.auto_start_on_advance).toBe(true);
    expect(project.settings.schedule_policy).toBe("flexible_rundown");
    expect(project.settings.time_up_bell).toBe(false);
    expect(project.outputs[0].window_id).toBe("display-1");
    expect(project.rundown.segments[0].planned).toBe(600000);
  });
});

describe("time-of-day helpers", () => {
  // These mirror Rust's TimeOfDay::parse/format — both sides must agree or a
  // rundown means something different in the editor than in the engine.
  it("parses the forms an operator actually types", () => {
    expect(parseTimeOfDay("9:15")).toBe(555);
    expect(parseTimeOfDay("09:15")).toBe(555);
    expect(parseTimeOfDay("0915")).toBe(555);
    expect(parseTimeOfDay("915")).toBe(555);
    expect(parseTimeOfDay(" 9:05 ")).toBe(545);
  });

  it("rejects anything ambiguous rather than guessing", () => {
    for (const bad of ["", "9", "9:60", "99:00", "nine", "9:1", "9:15pm"]) {
      expect(parseTimeOfDay(bad)).toBeNull();
    }
  });

  it("formats on a 24-hour clock, wrapping past midnight", () => {
    expect(fmtTimeOfDay(555)).toBe("09:15");
    expect(fmtTimeOfDay(0)).toBe("00:00");
    expect(fmtTimeOfDay(1590)).toBe("02:30"); // 26:30 -> next day
  });

  it("keeps a past-midnight start intact through an edit field", () => {
    expect(fmtShowDayTime(1590)).toBe("26:30");
    for (const minutes of [0, 555, 1439, 1440, 1590, 2879]) {
      expect(parseTimeOfDay(fmtShowDayTime(minutes))).toBe(minutes);
    }
  });

  it("round-trips", () => {
    for (const t of ["00:00", "09:15", "12:00", "23:59"]) {
      expect(fmtTimeOfDay(parseTimeOfDay(t)!)).toBe(t);
    }
  });
});
