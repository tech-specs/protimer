// The Phase 1 keyboard surface, in one auditable table. Actions that need
// UI state (selection, toggles) resolve in Operator.svelte; pure commands
// dispatch directly.

import type { Command } from "../lib/types";

export type KeyAction =
  | { kind: "command"; cmd: Command }
  | { kind: "action"; action:
      | "blackout-toggle"
      | "focus-message"
      | "select-up"
      | "select-down"
      | "jump-selected"
      | "save"
      | "clear-or-blur"
      | `preset-${number}` };

export function resolveKey(e: KeyboardEvent): KeyAction | null {
  const inInput =
    document.activeElement instanceof HTMLInputElement ||
    document.activeElement instanceof HTMLTextAreaElement ||
    document.activeElement instanceof HTMLSelectElement;

  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
    return { kind: "action", action: "save" };
  }
  if (e.key === "Escape") {
    return { kind: "action", action: "clear-or-blur" };
  }
  // Everything else is suppressed while typing in a field.
  if (inInput || e.ctrlKey || e.metaKey || e.altKey) return null;

  const adjust = (delta_ms: number): KeyAction => ({
    kind: "command",
    cmd: { type: "adjust_timer", delta_ms },
  });

  switch (e.key) {
    case " ":
      return { kind: "command", cmd: { type: "toggle_timer" } };
    case "ArrowRight":
    case "n":
    case "N":
      return { kind: "command", cmd: { type: "next_cue" } };
    case "ArrowLeft":
    case "p":
    case "P":
      return { kind: "command", cmd: { type: "prev_cue" } };
    case "r":
    case "R":
      // Bare R is rejected in Show Mode; Shift+R confirms deliberate reset.
      return {
        kind: "command",
        cmd: { type: "reset_timer", confirm: e.shiftKey },
      };
    case "+":
    case "=":
      return adjust(e.shiftKey ? 10_000 : 60_000);
    case "-":
    case "_":
      return adjust(e.shiftKey ? -10_000 : -60_000);
    case "b":
    case "B":
      return { kind: "action", action: "blackout-toggle" };
    case "f":
    case "F":
      return { kind: "command", cmd: { type: "flash_displays" } };
    case "m":
    case "M":
      return { kind: "action", action: "focus-message" };
    case "ArrowUp":
      return { kind: "action", action: "select-up" };
    case "ArrowDown":
      return { kind: "action", action: "select-down" };
    case "Enter":
      return { kind: "action", action: "jump-selected" };
    default: {
      if (/^[1-9]$/.test(e.key)) {
        return { kind: "action", action: `preset-${Number(e.key)}` };
      }
      return null;
    }
  }
}
