// Single source of formatting truth for every surface.

/** Signed countdown/elapsed formatter. auto: H:MM:SS above an hour, else M:SS. */
export function fmtTimer(ms: number, format: string = "auto"): string {
  const sign = ms < 0 ? "-" : "";
  const total = Math.floor(Math.abs(ms) / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (format === "hms" || (format === "auto" && h > 0)) {
    return `${sign}${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }
  const mm = Math.floor(total / 60);
  return `${sign}${mm}:${String(s).padStart(2, "0")}`;
}

/** Schedule diff: positive = behind (over), shown "+"; negative = ahead "-". */
export function fmtDiff(ms: number): string {
  if (ms === 0) return "±0:00";
  const sign = ms > 0 ? "+" : "-";
  return sign + fmtTimer(Math.abs(ms));
}

/** Wall clock from epoch ms, local time. */
export function fmtClock(epochMs: number, seconds = true): string {
  const d = new Date(epochMs);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  if (!seconds) return `${hh}:${mm}`;
  const ss = String(d.getSeconds()).padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}

/** Duration for rundown editing: "5:00", "1:02:30". */
export const fmtDuration = (ms: number) => fmtTimer(ms);

/** Parse operator-entered durations. Bare numbers are minutes. */
export function parseDuration(raw: string): number | null {
  const s = raw.trim().toLowerCase();
  if (!s) return null;
  if (s.includes(":")) {
    const parts = s.split(":").map((p) => Number(p));
    if (parts.some((n) => Number.isNaN(n))) return null;
    if (parts.length === 2) return (parts[0] * 60 + parts[1]) * 1000;
    if (parts.length === 3) return (parts[0] * 3600 + parts[1] * 60 + parts[2]) * 1000;
    return null;
  }
  if (/[hms]/.test(s)) {
    let total = 0;
    const re = /(\d+(?:\.\d+)?)([hms])/g;
    let match: RegExpExecArray | null;
    let consumed = 0;
    while ((match = re.exec(s)) !== null) {
      const v = Number(match[1]);
      total += match[2] === "h" ? v * 3600 : match[2] === "m" ? v * 60 : v;
      consumed += match[0].length;
    }
    if (consumed !== s.replace(/\s/g, "").length) return null;
    return total * 1000;
  }
  const mins = Number(s);
  return Number.isNaN(mins) ? null : mins * 60 * 1000;
}

/**
 * Wall-clock time of day from minutes since local midnight. Mirrors Rust's
 * `TimeOfDay::format`: values past 24h (a show running into the next day)
 * wrap back onto a 24-hour clock, so 26:30 displays as 02:30.
 */
export function fmtTimeOfDay(minutes: number): string {
  const h = Math.floor(minutes / 60) % 24;
  const m = minutes % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
}

/**
 * Time of day for an edit field, on the show day and never wrapped: 26:30
 * stays 26:30. Mirrors Rust's `TimeOfDay::format_show_day`. Prefilling a field
 * with the wrapped form would move a past-midnight start a day earlier the
 * next time the segment is saved.
 */
export function fmtShowDayTime(minutes: number): string {
  const h = Math.floor(minutes / 60);
  return `${String(h).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;
}

/**
 * Parse an operator-entered time of day into minutes since local midnight.
 * Accepts "9:15", "09:15" and bare "0915"; returns null for anything else so
 * a half-typed field never silently becomes a wrong schedule.
 */
export function parseTimeOfDay(raw: string): number | null {
  const s = raw.trim();
  if (!s) return null;
  const m = /^(\d{1,2}):?([0-5]\d)$/.exec(s);
  if (!m) return null;
  const h = Number(m[1]);
  if (h > 47) return null;
  return h * 60 + Number(m[2]);
}
