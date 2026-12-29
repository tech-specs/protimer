<script lang="ts">
  import { dispatch, readPastedRundown } from "../lib/ipc";
  import { fmtDuration, fmtShowDayTime } from "../lib/format";
  import type { RundownImport, StateSnapshot } from "../lib/types";

  let {
    result = $bindable(),
    snapshot,
    onclose,
  }: {
    /** Null while waiting for the operator to paste. */
    result: RundownImport | null;
    snapshot: StateSnapshot;
    onclose: () => void;
  } = $props();

  const flagged = $derived(result?.rows.some((r) => r.problems.length > 0));
  const armed = $derived(snapshot.show_mode === "show");
  const live = $derived(snapshot.cue.current);

  async function onPaste(e: ClipboardEvent) {
    e.preventDefault();
    result = await readPastedRundown(e.clipboardData?.getData("text/plain") ?? "");
  }

  function apply(replace: boolean) {
    const segments = result!.rows.map((r) => r.segment);
    dispatch(
      replace
        ? { type: "set_rundown", rundown: { segments } }
        : { type: "append_segments", segments },
    );
    onclose();
  }

  const focus = (el: HTMLElement) => el.focus();
</script>

<div class="modal-backdrop">
  <div class="modal" role="dialog" aria-modal="true" aria-label="Import rundown">
    <h3>Import rundown</h3>
    {#if result === null}
      <p class="muted">
        Copy the rows in Excel or Google Sheets, header row included, then click below and
        paste. Recognized headers: Title, Presenter, Duration, Notes, Start, Anchor.
      </p>
      <textarea use:focus readonly rows="4" placeholder="Paste here" onpaste={onPaste}
      ></textarea>
    {:else if result.rows.length === 0}
      <p>No segments found. Each row needs at least a title and a duration.</p>
    {:else}
      <p class="muted">
        {result.rows.length} segments, {fmtDuration(
          result.rows.reduce((total, r) => total + r.segment.planned, 0),
        )} in total.
        {#if flagged}<strong class="warn">Check the highlighted rows.</strong>{/if}
      </p>
      <div class="rows">
        <table>
          <thead>
            <tr><th>Start</th><th>Title</th><th>Presenter</th><th>Duration</th></tr>
          </thead>
          <tbody>
            {#each result.rows as { segment, problems } (segment.id)}
              <tr class:flagged={problems.length > 0}>
                <td class="mono">
                  {#if segment.scheduled_start != null}
                    {segment.anchor ? "⚓" : ""}{fmtShowDayTime(segment.scheduled_start)}
                  {/if}
                </td>
                <td>
                  {segment.title}
                  {#each problems as problem}<div class="warn small">{problem}</div>{/each}
                </td>
                <td>{segment.presenter}</td>
                <td class="mono">{fmtDuration(segment.planned)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
    {#each result?.skipped ?? [] as reason}
      <div class="warn small">Skipped: {reason}</div>
    {/each}
    {#if armed}
      <p class="warn">Exit Show Mode to change the rundown.</p>
    {:else if live && result?.rows.length}
      <p class="muted">
        Replacing the rundown stops “{live.title}” and clears this show's run times.
      </p>
    {/if}
    <div class="row">
      {#if result?.rows.length}
        {#if snapshot.cue.total === 0}
          <button class="primary" disabled={armed} onclick={() => apply(true)}>Import</button>
        {:else}
          <button class="primary" disabled={armed} onclick={() => apply(false)}
            >Add to the end</button
          >
          <button class="danger" disabled={armed} onclick={() => apply(true)}
            >Replace rundown</button
          >
        {/if}
      {/if}
      <button onclick={onclose}>Cancel</button>
    </div>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.6);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .modal {
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 20px;
    width: min(760px, 90vw);
    max-height: 90vh;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .modal h3,
  .modal p {
    margin: 0;
  }
  textarea {
    resize: none;
  }
  .rows {
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 6px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    position: sticky;
    top: 0;
    background: var(--bg-panel);
    text-align: left;
    font-size: 12px;
    color: var(--fg-muted);
  }
  th,
  td {
    padding: 5px 8px;
    vertical-align: top;
    border-bottom: 1px solid var(--border);
  }
  .flagged {
    background: rgba(245, 166, 35, 0.1);
  }
  .warn {
    color: var(--amber);
  }
  .small {
    font-size: 12px;
  }
</style>
