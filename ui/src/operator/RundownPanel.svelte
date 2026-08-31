<script lang="ts">
  import { dispatch, getRunLedger } from "../lib/ipc";
  import { fmtDuration, parseDuration } from "../lib/format";
  import type { Segment, SegmentRun, StateSnapshot } from "../lib/types";
  import { invoke } from "@tauri-apps/api/core";

  let {
    snapshot,
    selectedIndex = $bindable(0),
    selectedId = $bindable(null),
  }: {
    snapshot: StateSnapshot;
    selectedIndex: number;
    selectedId: string | null;
  } = $props();

  // The rundown itself isn't in the 10 Hz snapshot (it can be large);
  // fetch it exactly when `rundown_rev` says its content changed.
  let segments: Segment[] = $state([]);
  let editing: Segment | null = $state(null);
  let editTitle = $state("");
  let editPresenter = $state("");
  let editDuration = $state("");
  let editNotes = $state("");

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
      notes: "",
      thresholds: null,
      scheduled_start: null,
      anchor: false,
    };
    editTitle = editing.title;
    editPresenter = editing.presenter;
    editDuration = seg ? fmtDuration(editing.planned) : "10:00";
    editNotes = editing.notes;
  }

  function commitEdit() {
    if (!editing || !editTitle.trim()) return;
    const planned = parseDuration(editDuration) ?? editing.planned;
    const isNew = !segments.some((s) => s.id === editing!.id);
    dispatch({
      type: "upsert_segment",
      segment: {
        ...editing,
        title: editTitle.trim(),
        presenter: editPresenter.trim(),
        planned,
        notes: editNotes.trim(),
      },
      at: isNew ? null : undefined,
    });
    editing = null;
  }

  function move(seg: Segment, delta: number) {
    const from = segments.findIndex((s) => s.id === seg.id);
    const to = from + delta;
    if (to < 0 || to >= segments.length) return;
    dispatch({ type: "move_segment", id: seg.id, to });
  }

  const totalPlanned = $derived(segments.reduce((a, s) => a + s.planned, 0));
</script>

<div class="panel rundown">
  <h2>Rundown</h2>
  <div class="list">
    {#each segments as seg, i (seg.id)}
      <div
        class="seg"
        class:selected={i === selectedIndex}
        class:current={snapshot.cue.index === i}
        role="button"
        tabindex="0"
        onclick={() => (selectedIndex = i)}
        ondblclick={() => dispatch({ type: "jump_to_cue", id: seg.id })}
        onkeydown={(e) => e.key === "Enter" && (selectedIndex = i)}
      >
        <span class="num mono">{i + 1}</span>
        <span class="titles">
          <span class="title">{seg.title}</span>
          {#if seg.presenter}<span class="muted presenter">{seg.presenter}</span>{/if}
        </span>
        <span class="mono planned">
          {fmtDuration(seg.planned)}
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
      <div class="muted empty">No segments yet — add one below or import a CSV.</div>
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
