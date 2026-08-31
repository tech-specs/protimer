// Two-sided wire contract: parse the golden fixtures cargo test writes and
// assert they satisfy the TypeScript mirrors in types.ts.

import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type { Command, Layout, Project, StateSnapshot, Theme } from "./types";

const FIXTURES = join(__dirname, "../../../crates/protimer-core/tests/fixtures/wire");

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
    expect(typeof snap.rundown_rev).toBe("number");
    expect(typeof snap.doc_rev).toBe("number");
    expect(["setup", "show"]).toContain(snap.show_mode);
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
    expect(project.outputs[0].window_id).toBe("display-1");
    expect(project.rundown.segments[0].planned).toBe(600000);
  });
});
