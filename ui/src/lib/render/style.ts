import type { Phase, RectShape, Style, Theme } from "../types";

/** Theme tokens -> CSS custom properties on the canvas root. */
export function themeToVars(theme: Theme): string {
  const parts: string[] = [];
  for (const [k, v] of Object.entries(theme.colors)) {
    parts.push(`--pt-${k.replace(/\./g, "-")}: ${v}`);
  }
  for (const [k, v] of Object.entries(theme.fonts)) {
    parts.push(`--pt-font-${k.replace(/\./g, "-")}: ${v}`);
  }
  return parts.join("; ");
}

/** "$token" -> var(--pt-token); "$timer.auto" resolves by engine phase. */
export function resolveColor(
  c: string | undefined,
  phase: Phase = "idle",
): string | undefined {
  if (!c) return undefined;
  if (c === "$timer.auto") {
    switch (phase) {
      case "green":
        return "var(--pt-green)";
      case "amber":
        return "var(--pt-amber)";
      case "red":
      case "overtime":
        return "var(--pt-red)";
      default:
        return "var(--pt-muted)";
    }
  }
  if (c.startsWith("$")) return `var(--pt-${c.slice(1).replace(/\./g, "-")})`;
  return c;
}

export function resolveFont(f: string | undefined): string | undefined {
  if (!f) return undefined;
  if (f.startsWith("$")) return `var(--pt-font-${f.slice(1).replace(/\./g, "-")})`;
  return f;
}

/**
 * Fit text into a rect. Char width ~0.62em for tabular/mono digits,
 * height capped at 80% of the rect.
 */
export function autoFitPx(charCount: number, rect: RectShape, widthFactor = 0.62): number {
  const byWidth = rect.w / (Math.max(charCount, 1) * widthFactor);
  const byHeight = rect.h * 0.8;
  return Math.floor(Math.min(byWidth, byHeight));
}

export function blockTextStyle(
  style: Style,
  phase: Phase,
  fontSizePx: number,
): string {
  const parts = [
    `font-size: ${style.fontSize ?? fontSizePx}px`,
    `font-variant-numeric: tabular-nums`,
  ];
  const color = resolveColor(style.color, phase);
  if (color) parts.push(`color: ${color}`);
  const bg = resolveColor(style.background, phase);
  if (bg && bg !== "transparent") parts.push(`background: ${bg}`);
  const font = resolveFont(style.fontFamily);
  if (font) parts.push(`font-family: ${font}`);
  if (style.fontWeight) parts.push(`font-weight: ${style.fontWeight}`);
  return parts.join("; ");
}

export function alignToFlex(align: string | undefined): string {
  switch (align) {
    case "left":
      return "flex-start";
    case "right":
      return "flex-end";
    default:
      return "center";
  }
}
