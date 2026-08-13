<script lang="ts">
  import { dispatch } from "../lib/ipc";
  import type { Settings, StateSnapshot } from "../lib/types";

  let {
    snapshot,
    settings,
    messageInput = $bindable(null),
  }: {
    snapshot: StateSnapshot;
    settings: Settings;
    messageInput: HTMLInputElement | null;
  } = $props();

  let text = $state("");
  let flash = $state(false);
  let autoClear = $state("none");

  function send(t: string, f: boolean, clearMs: number | null) {
    if (!t.trim()) return;
    dispatch({
      type: "set_message",
      text: t.trim(),
      flash: f,
      auto_clear_ms: clearMs,
    });
  }

  function sendFree() {
    const clearMs =
      autoClear === "none" ? null : Number(autoClear) * 1000;
    send(text, flash, clearMs);
    text = "";
  }
</script>

<div class="panel">
  <h2>Message to Stage</h2>

  {#if snapshot.message}
    <div class="active-msg" class:flashing={snapshot.message.flash}>
      <span>{snapshot.message.text}</span>
      <button class="danger" onclick={() => dispatch({ type: "clear_message" })}>
        Clear
      </button>
    </div>
  {/if}

  <div class="presets">
    {#each settings.message_presets as preset, i}
      <button
        title="Key {i + 1}"
        onclick={() => send(preset.text, preset.flash, preset.auto_clear_ms)}
      >
        <span class="key mono">{i + 1}</span>
        {preset.text}
      </button>
    {/each}
  </div>

  <div class="row">
    <input
      class="free-text"
      placeholder="Custom message… (M to focus, Enter to send)"
      bind:this={messageInput}
      bind:value={text}
      onkeydown={(e) => e.key === "Enter" && sendFree()}
    />
  </div>
  <div class="row">
    <label class="row"><input type="checkbox" bind:checked={flash} /> Flash</label>
    <select bind:value={autoClear}>
      <option value="none">No auto-clear</option>
      <option value="10">Clear after 10s</option>
      <option value="30">Clear after 30s</option>
      <option value="60">Clear after 1m</option>
    </select>
    <span class="spacer"></span>
    <button class="primary" onclick={sendFree}>Send</button>
    <button onclick={() => dispatch({ type: "clear_message" })}>Clear</button>
  </div>
</div>

<style>
  .active-msg {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    background: #1d4ed8;
    border-radius: 6px;
    padding: 8px 10px;
    font-weight: 600;
  }
  .active-msg.flashing {
    animation: blink 1s steps(2, start) infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0.4;
    }
  }
  .presets {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  .presets button {
    text-align: left;
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .key {
    color: var(--fg-muted);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 0 5px;
    font-size: 11px;
  }
  .free-text {
    flex: 1;
  }
  .spacer {
    flex: 1;
  }
</style>
