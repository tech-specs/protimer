// Unit tests for format.ts — the single source of formatting truth for every
// surface. Pure functions, so these pin the contract without needing a DOM.

import { describe, expect, it } from "vitest";
import { fmtTimer, fmtDiff, fmtClock, fmtDuration, parseDuration } from "./format";

describe("fmtTimer", () => {
  it("formats zero", () => {
    expect(fmtTimer(0)).toBe("0:00");
  });

  it("formats negative values with a leading minus", () => {
    expect(fmtTimer(-5000)).toBe("-0:05");
    expect(fmtTimer(-65000)).toBe("-1:05");
    expect(fmtTimer(-3661000)).toBe("-1:01:01");
  });

  it("truncates sub-second precision toward zero", () => {
    expect(fmtTimer(999)).toBe("0:00");
    expect(fmtTimer(1999)).toBe("0:01");
    expect(fmtTimer(-999)).toBe("-0:00"); // floors toward zero via abs
    expect(fmtTimer(59999)).toBe("0:59");
  });

  it("uses M:SS (minutes not zero-padded) below an hour in auto mode", () => {
    expect(fmtTimer(5000)).toBe("0:05");
    expect(fmtTimer(60000)).toBe("1:00");
    expect(fmtTimer(61000)).toBe("1:01");
    expect(fmtTimer(599000)).toBe("9:59");
    expect(fmtTimer(3599000)).toBe("59:59");
  });

  it("rolls over to H:MM:SS at exactly 3600s in auto mode", () => {
    expect(fmtTimer(3599999)).toBe("59:59"); // sub-second truncation keeps us under an hour
    expect(fmtTimer(3600000)).toBe("1:00:00");
    expect(fmtTimer(3601000)).toBe("1:00:01");
    expect(fmtTimer(3661000)).toBe("1:01:01");
    expect(fmtTimer(36000000)).toBe("10:00:00");
  });

  it("pads minutes and seconds inside H:MM:SS", () => {
    expect(fmtTimer(3605000)).toBe("1:00:05");
    expect(fmtTimer(3660000)).toBe("1:01:00");
  });

  it("auto mode never zero-pads the leading unit", () => {
    // Below an hour the leading minutes grow past two digits instead of padding.
    expect(fmtTimer(600000)).toBe("10:00");
    expect(fmtTimer(3599000)).toBe("59:59");
  });

  it("forces H:MM:SS with format=hms even below an hour", () => {
    expect(fmtTimer(0, "hms")).toBe("0:00:00");
    expect(fmtTimer(5000, "hms")).toBe("0:00:05");
    expect(fmtTimer(61000, "hms")).toBe("0:01:01");
    expect(fmtTimer(3599000, "hms")).toBe("0:59:59");
    expect(fmtTimer(-65000, "hms")).toBe("-0:01:05");
  });

  it("treats unknown formats as plain M:SS and never rolls to hours", () => {
    // Only "hms" (or "auto" past an hour) selects the H:MM:SS branch; any other
    // string falls through to the M:SS branch even past an hour, where the
    // leading minutes keep growing (61:01) instead of rolling over.
    expect(fmtTimer(61000, "ms")).toBe("1:01");
    expect(fmtTimer(3661000, "ms")).toBe("61:01");
  });

  it("handles boundary at exactly 60s", () => {
    expect(fmtTimer(59000)).toBe("0:59");
    expect(fmtTimer(60000)).toBe("1:00");
    expect(fmtTimer(-60000)).toBe("-1:00");
  });

  it("handles negative hours rollover at -3600s", () => {
    expect(fmtTimer(-3599000)).toBe("-59:59");
    expect(fmtTimer(-3600000)).toBe("-1:00:00");
  });
});

describe("fmtDiff", () => {
  it("formats zero as ±0:00", () => {
    expect(fmtDiff(0)).toBe("±0:00");
  });

  it("prefixes positive (behind schedule) with +", () => {
    expect(fmtDiff(5000)).toBe("+0:05");
    expect(fmtDiff(65000)).toBe("+1:05");
    expect(fmtDiff(3661000)).toBe("+1:01:01");
  });

  it("prefixes negative (ahead of schedule) with -", () => {
    expect(fmtDiff(-5000)).toBe("-0:05");
    expect(fmtDiff(-65000)).toBe("-1:05");
    expect(fmtDiff(-3661000)).toBe("-1:01:01");
  });

  it("truncates sub-second diffs", () => {
    expect(fmtDiff(999)).toBe("+0:00");
    expect(fmtDiff(-999)).toBe("-0:00");
  });
});

describe("fmtClock", () => {
  // Local-time dependent; construct fixed epochs via Date components so the
  // assertions hold in any timezone.
  it("formats HH:MM:SS by default", () => {
    const epoch = new Date(2026, 0, 15, 9, 5, 3).getTime();
    expect(fmtClock(epoch)).toBe("09:05:03");
  });

  it("omits seconds when seconds=false", () => {
    const epoch = new Date(2026, 0, 15, 9, 5, 3).getTime();
    expect(fmtClock(epoch, false)).toBe("09:05");
  });

  it("zero-pads hours, minutes and seconds", () => {
    const epoch = new Date(2026, 0, 15, 0, 0, 0).getTime();
    expect(fmtClock(epoch)).toBe("00:00:00");
    expect(fmtClock(epoch, false)).toBe("00:00");
  });

  it("formats afternoon hours on a 24-hour clock", () => {
    const epoch = new Date(2026, 0, 15, 23, 59, 59).getTime();
    expect(fmtClock(epoch)).toBe("23:59:59");
  });
});

describe("fmtDuration", () => {
  it("is an alias of fmtTimer with auto format", () => {
    expect(fmtDuration(0)).toBe("0:00");
    expect(fmtDuration(300000)).toBe("5:00");
    expect(fmtDuration(3750000)).toBe("1:02:30");
  });
});

describe("parseDuration", () => {
  it("parses M:SS and H:MM:SS", () => {
    expect(parseDuration("5:00")).toBe(300000);
    expect(parseDuration("0:05")).toBe(5000);
    expect(parseDuration("1:02:30")).toBe(3750000);
    expect(parseDuration("0:00:00")).toBe(0);
  });

  it("parses bare numbers as minutes", () => {
    expect(parseDuration("5")).toBe(300000);
    expect(parseDuration("0")).toBe(0);
    expect(parseDuration("1.5")).toBe(90000);
  });

  it("parses h/m/s suffix forms", () => {
    expect(parseDuration("30s")).toBe(30000);
    expect(parseDuration("5m")).toBe(300000);
    expect(parseDuration("2h")).toBe(7200000);
    expect(parseDuration("1h30m")).toBe(5400000);
    expect(parseDuration("1h30m15s")).toBe(5415000);
    expect(parseDuration("1.5h")).toBe(5400000);
  });

  it("trims whitespace and is case-insensitive", () => {
    expect(parseDuration(" 5:00 ")).toBe(300000);
    expect(parseDuration(" 5M")).toBe(300000);
    expect(parseDuration("2H")).toBe(7200000);
  });

  it("rejects empty and whitespace-only input", () => {
    expect(parseDuration("")).toBeNull();
    expect(parseDuration("   ")).toBeNull();
  });

  it("rejects malformed colon forms", () => {
    expect(parseDuration("1:2:3:4")).toBeNull(); // too many parts
    expect(parseDuration("a:b")).toBeNull(); // non-numeric
  });

  it("pins the empty-part quirk: Number('') is 0, so empty parts parse as zero", () => {
    // Documented current behavior — an empty part coerces to 0 rather than
    // being rejected. If the parser is ever hardened to reject these, these
    // should flip to toBeNull().
    expect(parseDuration("1::2")).toBe(3602000); // 1:00:02
    expect(parseDuration(":")).toBe(0); // 0:00
  });

  it("rejects trailing garbage in suffix forms", () => {
    expect(parseDuration("30sec")).toBeNull(); // "ec" not consumed
    expect(parseDuration("5m30")).toBeNull(); // bare digits after unit
  });

  it("rejects non-numeric input", () => {
    expect(parseDuration("five")).toBeNull();
    expect(parseDuration("--5")).toBeNull();
  });

  it("round-trips through fmtDuration for common shapes", () => {
    for (const s of ["5:00", "0:05", "1:02:30"]) {
      const ms = parseDuration(s)!;
      expect(fmtDuration(ms)).toBe(s);
    }
  });
});
