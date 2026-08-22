<script lang="ts">
  import { dispatch } from "../lib/ipc";
  import { fmtDiff, fmtTimer, parseDuration } from "../lib/format";
  import type { StateSnapshot } from "../lib/types";

  let { snapshot }: { snapshot: StateSnapshot } = $props();

  let trtTarget = $state("60:00");

  const phaseColor = $derived.by(() => {
    switch (snapshot.timer.phase) {
      case "green":
        return "var(--green)";
      case "amber":
        return "var(--amber)";
      case "red":
      case "overtime":
        return "var(--red)";
      default:
        return "var(--fg-muted)";
    }
  });

  function setTrtCountdown() {
    const ms = parseDuration(trtTarget);
    if (ms == null) return;
    dispatch({ type: "set_trt_mode", mode: { mode: "count_down", from: ms } });
  }
</script>

<div class="panel">
  <h2>Now</h2>
  <div class="now-head">
    {#if snapshot.cue.current}
      <div class="cue-title">
        <span class="mono muted">{(snapshot.cue.index ?? 0) + 1}/{snapshot.cue.total}</span>
        {snapshot.cue.current.title}
        {#if snapshot.cue.current.presenter}
          <span class="muted">— {snapshot.cue.current.presenter}</span>
        {/if}
      </div>
      {#if snapshot.cue.current.notes}
        <div class="muted notes">{snapshot.cue.current.notes}</div>
      {/if}
    {:else}
      <div class="cue-title muted">No segment live — press Space or GO</div>
    {/if}
  </div>

  <div
    class="big-time mono"
    class:overtime={snapshot.timer.phase === "overtime"}
    style="color: {phaseColor}"
  >
    {fmtTimer(snapshot.timer.remaining_ms)}
  </div>

  <div class="row sub mono muted">
    <span>elapsed {fmtTimer(snapshot.timer.elapsed_ms)}</span>
    <span>allotted {fmtTimer(snapshot.timer.allotted_ms)}</span>
    {#if snapshot.timer.adjustment_ms !== 0}
      <span class="adj">
        adj {snapshot.timer.adjustment_ms > 0 ? "+" : ""}{fmtTimer(
          snapshot.timer.adjustment_ms,
        )}
      </span>
    {/if}
  </div>

  <div class="row transport">
    <button class="big" onclick={() => dispatch({ type: "prev_cue" })}>⏮ Prev</button>
    <button
      class="big primary"
      onclick={() => dispatch({ type: "toggle_timer" })}
    >
      {snapshot.timer.running ? "⏸ Pause" : "▶ Start"}
    </button>
    <button class="big" onclick={() => dispatch({ type: "next_cue" })}>Next ⏭</button>
    <button
      title={snapshot.show_mode === "show" ? "Show Mode: use Confirm reset" : "Reset timer"}
      onclick={() =>
        dispatch({
          type: "reset_timer",
          confirm: snapshot.show_mode === "show",
        })}
    >
      {snapshot.show_mode === "show" ? "Confirm reset" : "Reset"}
    </button>
    <button onclick={() => dispatch({ type: "pause_all" })}>Pause All</button>
  </div>

  <div class="row">
    <span class="muted">Adjust</span>
    <button onclick={() => dispatch({ type: "adjust_timer", delta_ms: -60000 })}>−1:00</button>
    <button onclick={() => dispatch({ type: "adjust_timer", delta_ms: -10000 })}>−0:10</button>
    <button onclick={() => dispatch({ type: "adjust_timer", delta_ms: 10000 })}>+0:10</button>
    <button onclick={() => dispatch({ type: "adjust_timer", delta_ms: 60000 })}>+1:00</button>
    <span class="spacer"></span>
    <button
      class:active-danger={snapshot.blackout}
      onclick={() => dispatch({ type: "blackout", on: !snapshot.blackout })}
    >
      {snapshot.blackout ? "Blackout ON" : "Blackout"}
    </button>
    <button onclick={() => dispatch({ type: "flash_displays" })}>Flash</button>
  </div>
</div>

<div class="panel">
  <h2>TRT · Schedule</h2>
  <div class="trt-grid">
    <div>
      <div class="muted small">TRT {snapshot.trt.mode === "count_down" ? "remaining" : "elapsed"}</div>
      <div class="mid-time mono" style="color: var(--accent)">
        {fmtTimer(snapshot.trt.remaining_ms ?? snapshot.trt.elapsed_ms)}
      </div>
    </div>
    <div>
      <div class="muted small">Schedule diff</div>
      <div
        class="mid-time mono"
        style="color: {snapshot.diff_ms > 0
          ? 'var(--red)'
          : snapshot.diff_ms < 0
            ? 'var(--green)'
            : 'var(--fg)'}"
      >
        {fmtDiff(snapshot.diff_ms)}
      </div>
    </div>
  </div>
  <div class="row">
    <button
      class="primary"
      onclick={() =>
        dispatch({ type: snapshot.trt.running ? "pause_trt" : "start_trt" })}
    >
      {snapshot.trt.running ? "⏸ Pause TRT" : "▶ Start TRT"}
    </button>
    <button
      onclick={() =>
        dispatch({
          type: "reset_trt",
          confirm: snapshot.show_mode === "show",
        })}
    >
      {snapshot.show_mode === "show" ? "Confirm reset TRT" : "Reset TRT"}
    </button>
    <span class="spacer"></span>
    <select
      value={snapshot.trt.mode}
      onchange={(e) => {
        if (e.currentTarget.value === "count_up") {
          dispatch({ type: "set_trt_mode", mode: { mode: "count_up" } });
        } else {
          setTrtCountdown();
        }
      }}
    >
      <option value="count_up">Count up</option>
      <option value="count_down">Count down from…</option>
    </select>
    {#if snapshot.trt.mode === "count_down"}
      <input
        class="trt-target"
        bind:value={trtTarget}
        onchange={setTrtCountdown}
        placeholder="60:00"
      />
    {/if}
  </div>
</div>

<style>
  .now-head {
    min-height: 40px;
  }
  .cue-title {
    font-size: 17px;
    font-weight: 600;
  }
  .notes {
    font-size: 12px;
    margin-top: 2px;
  }
  .big-time {
    font-size: 96px;
    font-weight: 700;
    line-height: 1;
    text-align: center;
    padding: 8px 0;
    font-variant-numeric: tabular-nums;
  }
  .big-time.overtime {
    animation: blink 1s steps(2, start) infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0.25;
    }
  }
  .sub {
    justify-content: center;
    gap: 18px;
  }
  .adj {
    color: var(--accent);
  }
  .transport {
    justify-content: center;
    padding: 6px 0;
  }
  .spacer {
    flex: 1;
  }
  .active-danger {
    background: var(--red);
    border-color: var(--red);
  }
  .trt-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    text-align: center;
  }
  .mid-time {
    font-size: 44px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .small {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.08em;
  }
  .trt-target {
    width: 80px;
  }
</style>
