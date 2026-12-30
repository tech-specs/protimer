<script lang="ts">
  import { dispatch, getRunLedger } from "../lib/ipc";
  import {
    fmtDuration,
    fmtShowDayTime,
    fmtTimeOfDay,
    parseDuration,
    parseTimeOfDay,
  } from "../lib/format";
  import type { Segment, SegmentRun, StateSnapshot } from "../lib/types";
  import { invoke } from "@tauri-apps/api/core";
  import type { Snippet } from "svelte";

  let {
    snapshot,
    selectedIndex = $bindable(0),
    selectedId = $bindable(null),
    notice,
  }: {
    snapshot: StateSnapshot;
    selectedIndex: number;
    selectedId: string | null;
    notice?: Snippet; // beside the title, which never scrolls away
  } = $props();

  // The rundown itself isn't in the 10 Hz snapshot (it can be large);
  // fetch it exactly when `rundown_rev` says its content changed.
  let segments: Segment[] = $state([]);
  let editing: Segment | null = $state(null);
  let editTitle = $state("");
  let editPresenter = $state("");
  let editDuration = $state("");
  let editNotes = $state("");
  let editStart = $state("");
  let editAnchor = $state(false);
  let editProtected = $state(false);

  // Effective actual per segment: the LATEST closed run wins (append-only
  // ledger; live runs excluded — the ticking clock is authoritative).
  let ledger: SegmentRun[] = $state([]);
  const actuals = $derived.by(() => {
    const out = new Map<string, SegmentRun>();
    for (const run of ledger) {
      if (run.outcome !== "live") out.set(run.segment_id, run);
      else out.delete(run.segment_id);
    }
    return out;
  });

  let lastRundownRev = -1;
  let lastCueIndex: number | null = -1;
  $effect(() => {
    // Explicit freshness: refetch only when the engine says the rundown's
    // content actually changed (or on first render) — never on a timer.
    if (snapshot.rundown_rev !== lastRundownRev) {
      lastRundownRev = snapshot.rundown_rev;
      invoke<{ segments: Segment[] }>("get_rundown").then((r) => {
        segments = r.segments;
        // Selection is an identity, not a position: follow the selected
        // segment to wherever the edit moved it; if it was deleted, keep
        // the nearest position.
        if (selectedId != null) {
          const at = segments.findIndex((s) => s.id === selectedId);
          if (at >= 0) {
            selectedIndex = at;
          } else {
            selectedIndex = Math.min(selectedIndex, Math.max(segments.length - 1, 0));
            selectedId = segments[selectedIndex]?.id ?? null;
          }
        } else {
          selectedId = segments[selectedIndex]?.id ?? null;
        }
      });
    }
    if (snapshot.cue.index !== lastCueIndex) {
      lastCueIndex = snapshot.cue.index;
      getRunLedger().then((runs) => (ledger = runs));
    }
  });

  // Keyboard select-up/down (and clicks) move by position; recapture the
  // identity every time the position changes.
  $effect(() => {
    const id = segments[selectedIndex]?.id ?? null;
    if (id !== selectedId) selectedId = id;
  });

  function startEdit(seg: Segment | null) {
    editing = seg ?? {
      id: crypto.randomUUID(),
      title: "",
      presenter: "",
      planned: 600000,
      original_planned: null,
      dropped: false,
      protected: false,
      notes: "",
      thresholds: null,
      scheduled_start: null,
      anchor: false,
    };
    editTitle = editing.title;
    editPresenter = editing.presenter;
    editDuration = seg ? fmtDuration(editing.planned) : "10:00";
    editNotes = editing.notes;
    editStart =
      editing.scheduled_start != null ? fmtShowDayTime(editing.scheduled_start) : "";
    editAnchor = editing.anchor;
    editProtected = editing.protected;
  }

  function commitEdit() {
    if (!editing || !editTitle.trim()) return;
    // Cuts may have been made while the form was open: keep those, unless the
    // length was edited here. That makes a new plan.
    const existing = segments.find((s) => s.id === editing!.id);
    const base = existing ?? editing;
    const typed = parseDuration(editDuration) ?? editing.planned;
    const planned =
      typed === editing.planned
        ? { planned: base.planned, original_planned: base.original_planned }
        : { planned: typed, original_planned: null };
    // An unparseable time clears the schedule rather than guessing at it;
    // an anchor without a time is meaningless, so it can't survive either.
    const scheduled_start = parseTimeOfDay(editStart);
    dispatch({
      type: "upsert_segment",
      segment: {
        ...base,
        ...planned,
        title: editTitle.trim(),
        presenter: editPresenter.trim(),
        notes: editNotes.trim(),
        scheduled_start,
        anchor: scheduled_start != null && editAnchor,
        protected: editProtected,
      },
      at: existing ? undefined : null,
    });
    editing = null;
  }

  function move(seg: Segment, delta: number) {
    const from = segments.findIndex((s) => s.id === seg.id);
    const to = from + delta;
    if (to < 0 || to >= segments.length) return;
    dispatch({ type: "move_segment", id: seg.id, to });
  }

  /**
   * Projected start per segment, in minutes since local midnight.
   *
   * Everything from the live cue onward is projected forward from the wall
   * clock: the live segment's remaining plan, then each following segment's
   * full plan. A hard anchor resets the projection to its scheduled time —
   * that is what "hard" means. Segments already past, or dropped, get no
   * projection.
   */
  const projected = $derived.by(() => {
    const out = new Map<string, number>();
    const live = snapshot.cue.index;
    if (live == null || segments.length === 0) return out;
    // Carried in milliseconds and converted only when storing: accumulating
    // rounded minutes drifts a full minute around boundaries (09:00:50 with
    // 20s left would project the next start at 09:00, not 09:01).
    const nowDate = new Date(snapshot.clock_ms);
    let cursor =
      nowDate.getHours() * 3600000 +
      nowDate.getMinutes() * 60000 +
      nowDate.getSeconds() * 1000 +
      nowDate.getMilliseconds();
    for (let i = live; i < segments.length; i++) {
      const seg = segments[i];
      if (seg.dropped) continue;
      if (seg.anchor && seg.scheduled_start != null) {
        cursor = seg.scheduled_start * 60000;
      }
      out.set(seg.id, Math.floor(cursor / 60000));
      const spent =
        i === live ? Math.max(0, snapshot.timer.remaining_ms) : seg.planned;
      cursor += spent;
    }
    return out;
  });

  /** Minutes late (positive) / early (negative), or null when not comparable. */
  function drift(seg: Segment): number | null {
    if (seg.scheduled_start == null) return null;
    const p = projected.get(seg.id);
    if (p == null) return null;
    return p - seg.scheduled_start;
  }

  const hasSchedule = $derived(segments.some((s) => s.scheduled_start != null));

  const totalPlanned = $derived(segments.reduce((a, s) => a + (s.dropped ? 0 : s.planned), 0));
</script>

<div class="panel rundown">
  <div class="title">
    <h2>Rundown</h2>
    {@render notice?.()}
  </div>
  <div class="list">
    {#each segments as seg, i (seg.id)}
      <div
        class="seg"
        class:selected={i === selectedIndex}
        class:current={snapshot.cue.index === i}
        class:dropped={seg.dropped}
        title={seg.dropped ? "Dropped to get back on time. Next passes over it; GO brings it back." : undefined}
        role="button"
        tabindex="0"
        onclick={() => (selectedIndex = i)}
        ondblclick={() => dispatch({ type: "jump_to_cue", id: seg.id })}
        onkeydown={(e) => e.key === "Enter" && (selectedIndex = i)}
      >
        <span class="num mono">{i + 1}</span>
        {#if hasSchedule}
          <span class="mono sched">
            {#if seg.scheduled_start != null}
              <span class="sched-time" class:anchored={seg.anchor}>
                {#if seg.anchor}⚓{/if}{fmtTimeOfDay(seg.scheduled_start)}
              </span>
              {#if drift(seg) !== null && Math.abs(drift(seg)!) >= 1}
                {@const d = drift(seg)!}
                <span class="proj" class:late={d > 0} class:early={d < 0}>
                  →{fmtTimeOfDay(projected.get(seg.id)!)}
                </span>
              {/if}
            {:else}
              <span class="muted sched-none">—</span>
            {/if}
          </span>
        {/if}
        <span class="titles">
          <span class="title">
            {#if seg.protected}<span title="Protected: never cut to get back on time">🔒</span>{/if}
            <span class="name">{seg.title}</span>
          </span>
          {#if seg.presenter}<span class="muted presenter">{seg.presenter}</span>{/if}
        </span>
        <span class="mono planned">
          <span class="length">{fmtDuration(seg.planned)}</span>
          {#if seg.original_planned != null}
            <span class="original" title="The original length">{fmtDuration(seg.original_planned)}</span>
          {/if}
          {#if actuals.get(seg.id)}
            {@const run = actuals.get(seg.id)!}
            <span
              class="actual"
              class:over={run.outcome === "completed" && run.actual > run.planned}
              title="actual ({run.outcome})"
            >
              {run.outcome === "completed" ? `✓ ${fmtDuration(run.actual)}` : "—"}
            </span>
          {/if}
        </span>
        <span class="state">
          {#if snapshot.cue.index === i}▶{/if}
        </span>
      </div>
    {/each}
    {#if segments.length === 0}
      <div class="muted empty">No segments yet. Add one below, import a CSV, or paste rows from a spreadsheet.</div>
    {/if}
  </div>

  <div class="row total">
    <span class="muted">Total planned</span>
    <span class="mono">{fmtDuration(totalPlanned)}</span>
  </div>

  {#if editing}
    <div class="edit-form">
      <input placeholder="Title" bind:value={editTitle} />
      <input placeholder="Presenter" bind:value={editPresenter} />
      <input placeholder="Duration (10:00, 45, 1h30m)" bind:value={editDuration} />
      <div class="row start-row">
        <input
          class="start-input"
          placeholder="Start 09:15 (optional)"
          bind:value={editStart}
        />
        <label class="anchor-toggle" title="Starts at its scheduled time no matter what ran long before it">
          <input
            type="checkbox"
            bind:checked={editAnchor}
            disabled={parseTimeOfDay(editStart) == null}
          />
          ⚓ Hard anchor
        </label>
      </div>
      <label
        class="anchor-toggle"
        title="Never shortened or dropped to get back on time"
      >
        <input type="checkbox" bind:checked={editProtected} />
        🔒 Protected
      </label>
      <input placeholder="Notes" bind:value={editNotes} />
      <div class="row">
        <button class="primary" onclick={commitEdit}>Apply</button>
        <button onclick={() => (editing = null)}>Cancel</button>
      </div>
    </div>
  {:else}
    <div class="row">
      <button class="primary" onclick={() => startEdit(null)}>+ Add</button>
      <button
        disabled={!segments[selectedIndex]}
        onclick={() => startEdit(segments[selectedIndex])}>Edit</button
      >
      <button
        disabled={!segments[selectedIndex]}
        onclick={() => move(segments[selectedIndex], -1)}>↑</button
      >
      <button
        disabled={!segments[selectedIndex]}
        onclick={() => move(segments[selectedIndex], 1)}>↓</button
      >
      <button
        class="danger"
        disabled={!segments[selectedIndex]}
        onclick={() =>
          dispatch({ type: "remove_segment", id: segments[selectedIndex].id })}
        >Delete</button
      >
      <button
        disabled={!segments[selectedIndex]}
        onclick={() =>
          dispatch({ type: "jump_to_cue", id: segments[selectedIndex].id })}
        >GO</button
      >
    </div>
  {/if}
</div>

<style>
  /* As high with a notice as without, so that the rows below never move. */
  .title {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 24px;
    flex-shrink: 0;
  }
  .title h2 {
    flex-shrink: 0;
  }
  .rundown {
    min-height: 0;
  }
  .list {
    flex: 1;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-height: 0;
  }
  .seg {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 8px;
    border-radius: 6px;
    border: 1px solid transparent;
    cursor: pointer;
  }
  .seg:hover {
    background: var(--bg-inset);
  }
  .seg.selected {
    border-color: var(--accent);
  }
  .seg.current {
    background: #10314f;
  }
  .sched {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    font-size: 11px;
    flex-shrink: 0;
    min-width: 52px;
  }
  .sched-time.anchored {
    font-weight: 700;
  }
  .sched-none {
    opacity: 0.4;
  }
  .proj.late {
    color: var(--red);
  }
  .proj.early {
    color: var(--green);
  }
  .start-row {
    gap: 8px;
    align-items: center;
  }
  .start-input {
    flex: 1;
    min-width: 0;
  }
  .anchor-toggle {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    white-space: nowrap;
  }
  .num {
    color: var(--fg-muted);
    width: 20px;
    text-align: right;
    flex-shrink: 0;
  }
  .titles {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .presenter {
    font-size: 12px;
  }
  .state {
    width: 16px;
    color: var(--green);
  }
  .planned {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
  }
  .dropped .name,
  .dropped .length,
  .original {
    text-decoration: line-through;
  }
  .dropped {
    opacity: 0.55;
  }
  .original {
    font-size: 11px;
    color: var(--fg-muted);
  }
  .actual {
    font-size: 11px;
    color: var(--green);
  }
  .actual.over {
    color: var(--red);
  }
  .empty {
    padding: 16px;
    text-align: center;
  }
  .total {
    justify-content: space-between;
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
  .edit-form {
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-top: 1px solid var(--border);
    padding-top: 8px;
  }
</style>
