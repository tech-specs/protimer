<script lang="ts" module>
  import type { Command } from "../lib/types";

  /** A change to the running order, waiting for a yes. */
  export interface Confirm {
    title: string;
    lines: string[];
    button: string;
    cmd: Command;
  }
</script>

<script lang="ts">
  import { dispatch, previewCuts } from "../lib/ipc";
  import { fmtDuration } from "../lib/format";
  import { askerName, changeText, goalName, goalText, isMissed } from "../lib/recovery";
  import type { Cut, Goal, OptionKind, RecoveryItem, RecoveryView } from "../lib/types";

  let {
    view,
    confirm = $bindable(null),
  }: {
    view: RecoveryView | null;
    /** While set, keys belong to the dialog, not to the show. */
    confirm: Confirm | null;
  } = $props();

  const NAMES: Record<OptionKind, string> = {
    trim_evenly: "Trim evenly",
    fewest_changes: "Fewest changes",
    drop_one: "Drop one",
  };

  // The chosen option with its numbers as adjusted so far. They stay put while
  // the clock runs; only the result below them keeps up.
  let draft: {
    kind: OptionKind;
    stamp: string;
    lines: { item: RecoveryItem; minutes: number; dropped: boolean }[];
  } | null = $state(null);
  let outcome: Goal[] = $state([]);
  let requestOutcome: Goal[] = $state([]);
  let notice: string | null = $state(null);

  const request = $derived.by(() =>
    view?.request?.status === "waiting" ? view.request : null,
  );
  const cuts: Cut[] = $derived.by(() =>
    (draft?.lines ?? [])
      .filter((l) => l.dropped || l.minutes > 0)
      .map((l) => ({
        id: l.item.id,
        planned_ms: l.item.planned_ms - (l.dropped ? 0 : l.minutes * 60000),
        dropped: l.dropped,
      })),
  );

  $effect(() => {
    if (!draft || !view) return;
    if (view.stamp !== draft.stamp) {
      draft = null;
      notice = "The show moved on. Look at the new options.";
    } else if (view.goals.length === 0) {
      draft = null;
    }
  });

  // The result changes with every adjustment, and with the clock. Cuts from
  // before the show moved on are refused; an update is then on its way.
  function preview(wanted: Cut[], show: (goals: Goal[]) => void) {
    let current = true;
    previewCuts(wanted).then(
      (goals) => current && show(goals),
      () => {},
    );
    return () => {
      current = false;
    };
  }
  $effect(() => {
    void view;
    if (draft) return preview(cuts, (goals) => (outcome = goals));
  });
  $effect(() => {
    if (request) return preview(request.cuts, (goals) => (requestOutcome = goals));
  });

  function choose(kind: OptionKind) {
    const option = view!.options.find((o) => o.kind === kind)!;
    notice = null;
    outcome = option.goals;
    draft = {
      kind,
      stamp: view!.stamp,
      lines: view!.items.map((item) => {
        const cut = option.cuts.find((c) => c.id === item.id);
        const dropped = cut?.dropped ?? false;
        return {
          item,
          dropped,
          minutes: cut && !dropped ? (item.planned_ms - cut.planned_ms) / 60000 : 0,
        };
      }),
    };
  }

  /** By hand, an item can be cut down to one minute. */
  const most = (item: RecoveryItem) => Math.max(0, Math.floor(item.planned_ms / 60000) - 1);

  function setMinutes(line: { item: RecoveryItem; minutes: number }, input: HTMLInputElement) {
    const typed = Math.round(input.valueAsNumber) || 0;
    line.minutes = Math.min(Math.max(typed, 0), most(line.item));
    input.value = String(line.minutes);
  }

  const summary = (goals: Goal[]) => goals.map((g) => `${goalName(g)}: ${goalText(g)}`);

  function askToApply(items: RecoveryItem[], wanted: Cut[], goals: Goal[]) {
    confirm = {
      title: "Change the running order?",
      lines: [...wanted.map((c) => changeText(items, c)), ...summary(goals)],
      button: "Apply",
      cmd: { type: "apply_recovery", stamp: view!.stamp, cuts: wanted },
    };
  }

  async function run(cmd: Command) {
    confirm = null;
    draft = null;
    notice = await dispatch(cmd);
  }

  const focus = (el: HTMLElement) => el.focus();
</script>

<div class="panel" id="get-back-on-time" class:asking={request}>
  <h2>Get back on time</h2>

  {#if notice}<div class="warn" role="status">{notice}</div>{/if}

  {#if request}
    <div class="request" role="alert">
      <strong>{askerName(request)} asks for this change</strong>
      {#each request.cuts as cut (cut.id)}
        <div>{changeText(request.items, cut)}</div>
      {/each}
      {#each summary(requestOutcome) as line}<div class="muted">{line}</div>{/each}
      <div class="row">
        <button
          class="primary"
          onclick={() => askToApply(request.items, request.cuts, requestOutcome)}
          >Accept…</button
        >
        <button onclick={() => run({ type: "decline_recovery" })}>Decline</button>
      </div>
    </div>
  {/if}

  {#if !view || view.goals.length === 0}
    <div class="muted">On time. Nothing to win back.</div>
  {:else}
    {#each view.goals as goal (goal.anchor)}
      <div class="late">{goalName(goal)}: <strong>{goalText(goal)}</strong></div>
    {/each}

    {#if view.options.length === 0}
      <div class="muted">Nothing left that may be cut.</div>
    {:else}
      <div class="options" role="group" aria-label="Ways to get back on time">
        {#each view.options as option (option.kind)}
          <button
            aria-pressed={draft?.kind === option.kind}
            onclick={() => choose(option.kind)}
          >
            <strong>{NAMES[option.kind]}</strong>
            <span class="small">
              {option.cuts.length === 1
                ? changeText(view.items, option.cuts[0])
                : `${option.cuts.length} items shorter`}
            </span>
            {#each option.goals as goal (goal.anchor)}
              <span class="small" class:warn={isMissed(goal)} class:ok={!isMissed(goal)}>
                {option.goals.length > 1 ? `${goalName(goal)}: ` : ""}{goalText(goal)}
              </span>
            {/each}
          </button>
        {/each}
        <button aria-pressed={draft === null} onclick={() => (draft = null)}>
          <strong>Change nothing</strong>
        </button>
      </div>
    {/if}
  {/if}

  {#if draft}
    <table>
      <thead>
        <tr><th>Item</th><th>Now</th><th>Cut (min)</th><th>New</th><th>Drop</th></tr>
      </thead>
      <tbody>
        {#each draft.lines as line (line.item.id)}
          <tr class:changed={line.dropped || line.minutes > 0}>
            <td class="name">{line.item.title}</td>
            <td class="mono">{fmtDuration(line.item.planned_ms)}</td>
            <td>
              <input
                type="number"
                min="0"
                max={most(line.item)}
                aria-label="Minutes to cut from {line.item.title}"
                disabled={line.dropped}
                value={line.minutes}
                onchange={(e) => setMinutes(line, e.currentTarget)}
              />
            </td>
            <td class="mono">
              {line.dropped
                ? "dropped"
                : fmtDuration(line.item.planned_ms - line.minutes * 60000)}
            </td>
            <td>
              <input
                type="checkbox"
                aria-label="Drop {line.item.title}"
                disabled={!line.item.can_drop}
                title={line.item.can_drop ? undefined : "Has a fixed start time"}
                bind:checked={line.dropped}
              />
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#each outcome as goal (goal.anchor)}
      <div class:warn={isMissed(goal)} class:ok={!isMissed(goal)}>
        {goalName(goal)}: {goalText(goal)}
      </div>
    {/each}
    <div class="row">
      <button
        class="primary"
        disabled={cuts.length === 0}
        onclick={() => askToApply(view!.items, cuts, outcome)}>Apply…</button
      >
      <button onclick={() => (draft = null)}>Cancel</button>
    </div>
  {/if}

  {#if view?.can_undo || view?.can_restore}
    <div class="row">
      {#if view.can_undo}
        <button onclick={() => run({ type: "undo_recovery" })}>Undo last change</button>
      {/if}
      {#if view.can_restore}
        <button
          onclick={() =>
            (confirm = {
              title: "Restore the original lengths?",
              lines: ["Everything still ahead gets its planned length, and dropped items return."],
              button: "Restore",
              cmd: { type: "restore_originals" },
            })}>Restore original lengths…</button
        >
      {/if}
    </div>
  {/if}
</div>

{#if confirm}
  {@const asked = confirm}
  <div class="modal-backdrop">
    <div class="modal" role="dialog" aria-modal="true" aria-label={asked.title}>
      <h3>{asked.title}</h3>
      {#each asked.lines as line}<div>{line}</div>{/each}
      <div class="row">
        <button class="primary" use:focus onclick={() => run(asked.cmd)}>{asked.button}</button>
        <button onclick={() => (confirm = null)}>Cancel</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .asking {
    border-color: var(--amber);
  }
  .request {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px;
    border-radius: 6px;
    background: rgba(245, 166, 35, 0.12);
  }
  .request .row {
    margin-top: 4px;
  }
  .options {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 6px;
  }
  .options button {
    display: flex;
    flex-direction: column;
    gap: 2px;
    text-align: left;
    white-space: normal;
  }
  .options button[aria-pressed="true"] {
    border-color: var(--accent);
    background: #10314f;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    text-align: left;
    font-size: 12px;
    font-weight: normal;
    color: var(--fg-muted);
  }
  th,
  td {
    padding: 3px 8px 3px 0;
  }
  tr:not(.changed) td {
    color: var(--fg-muted);
  }
  .name {
    width: 99%;
  }
  input[type="number"] {
    width: 64px;
  }
  .small {
    font-size: 12px;
  }
  .warn {
    color: var(--amber);
  }
  .ok {
    color: var(--green);
  }
  .modal {
    width: min(460px, 90vw);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .modal h3 {
    margin: 0;
  }
  .modal .row {
    margin-top: 8px;
  }
</style>
