<script lang="ts">
  import { dispatch, uploadLogo } from "../lib/ipc";
  import { parseDuration, fmtDuration } from "../lib/format";
  import { ringBell } from "./bell";
  import type { ConfigView } from "../lib/types";
  import { open } from "@tauri-apps/plugin-dialog";

  let { config }: { config: ConfigView } = $props();

  // Show the most useful tokens as quick pickers; full editor comes with
  // the Phase 2 WYSIWYG work.
  const quickTokens = ["green", "amber", "red", "accent", "bg", "fg", "message.bg"];

  let amber = $state("");
  let red = $state("");

  $effect(() => {
    amber = fmtDuration(config.settings.default_thresholds.amber_remaining);
    red = fmtDuration(config.settings.default_thresholds.red_remaining);
  });

  function setColor(token: string, value: string) {
    const theme = structuredClone($state.snapshot(config.theme));
    theme.colors[token] = value;
    dispatch({ type: "set_theme", theme });
  }

  function applyThresholds() {
    const a = parseDuration(amber);
    const r = parseDuration(red);
    if (a == null || r == null) return;
    dispatch({
      type: "set_default_thresholds",
      thresholds: { amber_remaining: a, red_remaining: r },
    });
  }

  async function pickLogo() {
    const path = await open({
      multiple: false,
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "svg", "gif", "webp"] }],
    });
    if (typeof path !== "string") return;
    await uploadLogo(path);
  }
</script>

<div class="panel">
  <h2>Show Settings</h2>

  <div class="row">
    <label class="row">
      <input
        type="checkbox"
        checked={config.settings.auto_start_on_advance}
        onchange={(e) =>
          dispatch({ type: "set_auto_start", on: e.currentTarget.checked })}
      />
      Auto-start on Next
    </label>
  </div>

  <div class="row">
    <label class="row" title="Plays on this computer, not on the stage displays">
      <input
        type="checkbox"
        checked={config.settings.time_up_bell}
        onchange={(e) =>
          dispatch({ type: "set_time_up_bell", on: e.currentTarget.checked })}
      />
      Bell when time is up
    </label>
    <button onclick={ringBell}>Test</button>
  </div>

  <div class="row">
    <label
      class="row"
      title="Off: a show lead's way to get back on time waits for your OK"
    >
      <input
        type="checkbox"
        checked={config.settings.lead_applies}
        onchange={(e) =>
          dispatch({ type: "set_lead_applies", on: e.currentTarget.checked })}
      />
      Show lead can cut time without asking
    </label>
  </div>

  <div class="row">
    <span class="muted">Schedule</span>
    <select
      value={config.settings.schedule_policy}
      onchange={(e) =>
        dispatch({
          type: "set_schedule_policy",
          policy: e.currentTarget.value as "flexible_rundown" | "fixed_schedule",
        })}
    >
      <option value="flexible_rundown">Flexible rundown</option>
      <option value="fixed_schedule">Fixed schedule</option>
    </select>
  </div>

  <div class="row">
    <span class="muted">Amber at</span>
    <input class="short" bind:value={amber} onchange={applyThresholds} />
    <span class="muted">Red at</span>
    <input class="short" bind:value={red} onchange={applyThresholds} />
  </div>

  <div class="colors">
    {#each quickTokens as token (token)}
      <label class="color-cell" title={token}>
        <input
          type="color"
          value={config.theme.colors[token] ?? "#000000"}
          onchange={(e) => setColor(token, e.currentTarget.value)}
        />
        <span class="muted small">{token}</span>
      </label>
    {/each}
  </div>

  <div class="row">
    <button onclick={pickLogo}>Upload logo…</button>
    {#if config.asset_ids.length > 0}
      <span class="muted small">{config.asset_ids.join(", ")}</span>
    {/if}
  </div>
</div>

<style>
  .short {
    width: 64px;
  }
  .colors {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }
  .color-cell {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    cursor: pointer;
  }
  .color-cell input[type="color"] {
    width: 100%;
    height: 28px;
    padding: 1px;
    border-radius: 6px;
    background: var(--bg-inset);
    border: 1px solid var(--border);
  }
  .small {
    font-size: 10px;
  }
</style>
