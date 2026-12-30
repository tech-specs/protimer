<script lang="ts">
  import {
    acceptRecovery,
    checkRecovery,
    declineRecovery,
    dispatch,
    exportCsv,
    getConfig,
    getSnapshot,
    getTimeRecovery,
    loadProject,
    onAutosaveHealth,
    onShowLog,
    onSnapshot,
    onTimeRecovery,
    readCsvFile,
    readPastedRundown,
    runShowPreflight,
    saveProject,
    type AutosaveHealth,
    type PreflightReport,
  } from "../lib/ipc";
  import { fmtClock, fmtTimer } from "../lib/format";
  import { askerName, goalName, goalText } from "../lib/recovery";
  import type { ConfigView, RecoveryView, RundownImport, StateSnapshot } from "../lib/types";
  import { ringBell } from "./bell";
  import { resolveKey } from "./keymap";
  import RundownPanel from "./RundownPanel.svelte";
  import TransportPanel from "./TransportPanel.svelte";
  import MessagePanel from "./MessagePanel.svelte";
  import OutputsPanel from "./OutputsPanel.svelte";
  import SettingsPanel from "./SettingsPanel.svelte";
  import LanPanel from "./LanPanel.svelte";
  import ImportDialog from "./ImportDialog.svelte";
  import RecoveryPanel, { type Confirm } from "./RecoveryPanel.svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { invoke } from "@tauri-apps/api/core";

  let snapshot: StateSnapshot | null = $state(null);
  let config: ConfigView | null = $state(null);
  let selectedIndex = $state(0);
  // Stable identity of the selected rundown row — survives edits/moves.
  let selectedId: string | null = $state(null);
  let logLines: string[] = $state([]);
  let recovery: {
    wall_ms: number;
    downtime_ms: number;
    has_runtime: boolean;
  } | null = $state(null);
  let lastProjectPath: string | null = $state(null);
  let autosaveHealth: AutosaveHealth | null = $state(null);
  let messageInput: HTMLInputElement | null = $state(null);
  // Last operation the backend refused (save, open, import, open output…).
  let failure: string | null = $state(null);
  // Open import dialog; `result` is null until there is something to preview.
  let importing: { result: RundownImport | null } | null = $state(null);
  // Ways to get back on time (`recovery` above is about crashes).
  let backOnTime: RecoveryView | null = $state(null);
  // A change to the running order the operator is being asked about.
  let confirmCut: Confirm | null = $state(null);
  let lastRevs = "";

  async function refetchConfig() {
    config = await getConfig();
  }

  $effect(() => {
    (async () => {
      await refetchConfig();
      snapshot = await getSnapshot();
      backOnTime ??= await getTimeRecovery();
      recovery = await checkRecovery();
    })();
    const unsubs = [
      onSnapshot((snap) => {
        // A run-out seen on the first snapshot is old news, not a cue to ring.
        const timeUp = snapshot !== null && snap.time_up_seq > snapshot.time_up_seq;
        snapshot = snap;
        if (timeUp && config?.settings.time_up_bell) void ringBell();
        // doc_rev covers settings changes that bump neither theme nor
        // layout revs (schedule policy, auto-start, presets…).
        const revs = `${snap.theme_rev}:${snap.layout_rev}:${snap.doc_rev}`;
        if (revs !== lastRevs) {
          lastRevs = revs;
          refetchConfig();
        }
      }),
      onTimeRecovery((view) => (backOnTime = view)),
      onShowLog((line) => {
        logLines = [...logLines.slice(-199), line];
      }),
      onAutosaveHealth((health) => {
        autosaveHealth = health;
      }),
    ];
    window.addEventListener("keydown", onKey);
    window.addEventListener("paste", onPaste);
    // Every panel awaits backend calls that can reject. One handler here means
    // none of them can fail without the operator being told.
    const onRejection = (e: PromiseRejectionEvent) => {
      failure = e.reason instanceof Error ? e.reason.message : String(e.reason);
    };
    window.addEventListener("unhandledrejection", onRejection);
    return () => {
      unsubs.forEach((p) => p.then((un) => un()));
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("paste", onPaste);
      window.removeEventListener("unhandledrejection", onRejection);
    };
  });

  function onKey(e: KeyboardEvent) {
    // While a dialog is open, keys belong to it: Space must press its
    // buttons, not start the show timer behind it.
    if (importing || confirmCut) {
      if (e.key === "Escape") importing = confirmCut = null;
      return;
    }
    const resolved = resolveKey(e);
    if (!resolved) return;
    e.preventDefault();
    if (resolved.kind === "command") {
      dispatch(resolved.cmd, "keyboard");
      return;
    }
    const total = config?.settings ? (snapshot?.cue.total ?? 0) : 0;
    switch (resolved.action) {
      case "blackout-toggle":
        dispatch({ type: "blackout", on: !snapshot?.blackout }, "keyboard");
        break;
      case "focus-message":
        messageInput?.focus();
        break;
      case "select-up":
        selectedIndex = Math.max(0, selectedIndex - 1);
        break;
      case "select-down":
        selectedIndex = Math.min(Math.max(total - 1, 0), selectedIndex + 1);
        break;
      case "jump-selected":
        // Jump by stable id: an edit reordering the rundown between
        // selection and GO must not send the show to the wrong segment.
        if (selectedId) {
          dispatch({ type: "jump_to_cue", id: selectedId }, "keyboard");
        } else {
          dispatch({ type: "jump_to_index", index: selectedIndex }, "keyboard");
        }
        break;
      case "save":
        doSave();
        break;
      case "clear-or-blur":
        if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body) {
          document.activeElement.blur();
        } else {
          dispatch({ type: "clear_message" }, "keyboard");
        }
        break;
      default: {
        const m = /^preset-(\d)$/.exec(resolved.action);
        if (m) {
          // Resolved authoritatively in the engine (same path as OSC).
          dispatch({ type: "message_preset", n: Number(m[1]) }, "keyboard");
        }
      }
    }
  }

  async function doSave() {
    const path =
      lastProjectPath ??
      (await save({
        defaultPath: "show.hardout",
        filters: [{ name: "HardOut Show", extensions: ["hardout"] }],
      }));
    if (!path) return;
    await saveTo(path);
  }

  // Save targets a path only once it has worked there. After a failed open or
  // save, Ctrl+S must not overwrite a file that never became this show.
  async function saveTo(path: string) {
    await saveProject(path);
    lastProjectPath = path;
    failure = null;
  }

  async function doSaveAs() {
    const path = await save({
      defaultPath: lastProjectPath ?? "show.hardout",
      filters: [{ name: "HardOut Show", extensions: ["hardout"] }],
    });
    if (!path) return;
    await saveTo(path);
  }

  async function doOpen() {
    const path = await open({
      multiple: false,
      // .ptshow: the same format, saved by test builds from before the rename.
      filters: [{ name: "HardOut Show", extensions: ["hardout", "ptshow"] }],
    });
    if (typeof path !== "string") return;
    await loadProject(path);
    lastProjectPath = path;
    failure = null;
    await refetchConfig();
  }

  // Cells copied from a spreadsheet are tab-separated: pasting them anywhere
  // but a text field opens the import preview. Adapted from the paste handler
  // in ProTimer by Srdjan Kotarlic (MIT, see THIRD_PARTY_NOTICES.md):
  // https://github.com/srdjankotarlic/protimer/blob/ce2daafa75589d20635a2c89bf0866a2952cdc52/controller.html#L2732-L2738
  async function onPaste(e: ClipboardEvent) {
    const field = document.activeElement;
    if (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) return;
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (importing || confirmCut || !text.includes("\t")) return;
    e.preventDefault();
    importing = { result: await readPastedRundown(text) };
  }

  async function doImportCsv() {
    const path = await open({
      multiple: false,
      filters: [{ name: "CSV", extensions: ["csv"] }],
    });
    if (typeof path !== "string") return;
    importing = { result: await readCsvFile(path) };
    failure = null;
  }

  // Arming Show Mode runs the deterministic preflight first (review §19):
  // the operator sees exactly what is not show-ready and may override
  // warnings deliberately. Disarming never needs a gate.
  let preflight: PreflightReport | null = $state(null);
  async function toggleShowMode() {
    if (snapshot?.show_mode === "show") {
      dispatch({ type: "set_show_mode", mode: "setup" });
      return;
    }
    preflight = await runShowPreflight();
  }
  function armShowMode() {
    dispatch({ type: "set_show_mode", mode: "show" });
    preflight = null;
  }

  function showBackOnTime() {
    document.getElementById("get-back-on-time")?.scrollIntoView({ block: "nearest" });
  }

  async function doExportCsv() {
    const path = await save({
      defaultPath: "rundown.csv",
      filters: [{ name: "CSV", extensions: ["csv"] }],
    });
    if (!path) return;
    await exportCsv(path);
  }
</script>

{#if snapshot && config}
  <div class="shell">
    <header>
      <div class="brand">
        <span class="logo-dot"></span>
        <strong>HardOut</strong>
        <span class="muted show-name">{config.meta.name || "Untitled Show"}</span>
      </div>
      <div class="row">
        <button
          class="mode-btn"
          class:armed={snapshot.show_mode === "show"}
          title="Show Mode blocks structural edits and unconfirmed resets"
          onclick={toggleShowMode}
        >
          {snapshot.show_mode === "show" ? "SHOW MODE" : "Setup mode"}
        </button>
        <button onclick={doOpen} disabled={snapshot.show_mode === "show"}>Open…</button>
        <button onclick={doSave}>Save</button>
        <button onclick={doSaveAs}>Save As…</button>
        <button onclick={doImportCsv} disabled={snapshot.show_mode === "show"}>Import CSV…</button>
        <button
          onclick={() => (importing = { result: null })}
          disabled={snapshot.show_mode === "show"}>Paste rundown…</button
        >
        <button onclick={doExportCsv}>Export CSV…</button>
        <button onclick={() => invoke("open_editor")}>Layout Editor</button>
      </div>
      <div class="row">
        {#if autosaveHealth && autosaveHealth.status !== "healthy"}
          <span
            class="health-chip"
            class:failed={autosaveHealth.status === "failed"}
            title={autosaveHealth.error ?? ""}
          >
            {autosaveHealth.status === "failed"
              ? "AUTOSAVE FAILED"
              : "Autosave delayed"}
          </span>
        {/if}
        <div class="clock mono">{fmtClock(snapshot.clock_ms)}</div>
      </div>
    </header>

    {#if failure}
      <div class="failure" role="alert">
        <span>{failure}</span>
        <button onclick={() => (failure = null)}>Dismiss</button>
      </div>
    {/if}

    <main>
      <RundownPanel {snapshot} bind:selectedIndex bind:selectedId>
        {#snippet notice()}
          {#if backOnTime?.request?.status === "waiting"}
            <button class="time-chip asking" onclick={showBackOnTime}>
              {askerName(backOnTime.request)} asks for a change
            </button>
          {:else if backOnTime?.goals.length}
            <button class="time-chip" onclick={showBackOnTime}>
              {goalName(backOnTime.goals[0])}: {goalText(backOnTime.goals[0])}
            </button>
          {/if}
        {/snippet}
      </RundownPanel>
      <div class="center">
        <TransportPanel {snapshot} />
        <MessagePanel {snapshot} settings={config.settings} bind:messageInput />
        <RecoveryPanel view={backOnTime} bind:confirm={confirmCut} />
      </div>
      <div class="right">
        <OutputsPanel {config} />
        <SettingsPanel {config} />
        <LanPanel layouts={config.layouts} />
        <div class="panel log-panel">
          <h2>Activity</h2>
          <div class="log mono">
            {#each logLines.slice().reverse() as line}
              <div>{line}</div>
            {/each}
          </div>
        </div>
      </div>
    </main>
  </div>

  {#if importing}
    <ImportDialog
      bind:result={importing.result}
      {snapshot}
      onclose={() => (importing = null)}
    />
  {/if}

  {#if recovery}
    <div class="modal-backdrop">
      <div class="modal">
        <h3>Recover interrupted show?</h3>
        {#if recovery.has_runtime}
          <p class="muted">
            An earlier session did not end cleanly. A show was in progress
            (autosaved at {fmtClock(recovery.wall_ms)},
            {fmtTimer(recovery.downtime_ms)} ago).
          </p>
        {:else}
          <p class="muted">
            An earlier session did not end cleanly. The show project can be
            restored, but no consistent timer checkpoint was found — clocks
            and cue position will start fresh.
          </p>
        {/if}
        <div class="row">
          {#if recovery.has_runtime}
            <button
              class="primary"
              onclick={async () => {
                await acceptRecovery(true);
                recovery = null;
                await refetchConfig();
              }}>Resume + count downtime</button
            >
            <button
              onclick={async () => {
                await acceptRecovery(false);
                recovery = null;
                await refetchConfig();
              }}>Resume at crash point</button
            >
          {:else}
            <button
              class="primary"
              onclick={async () => {
                await acceptRecovery(false);
                recovery = null;
                await refetchConfig();
              }}>Restore project</button
            >
          {/if}
          <button
            class="danger"
            onclick={async () => {
              await declineRecovery();
              recovery = null;
            }}>Discard</button
          >
        </div>
      </div>
    </div>
  {/if}

  {#if preflight}
    <div class="modal-backdrop">
      <div class="modal">
        <h3>Show Mode preflight</h3>
        <div class="preflight-list">
          {#each preflight.checks as check (check.id)}
            <div class="preflight-check {check.status}">
              <span class="pf-icon">
                {check.status === "pass" ? "✓" : check.status === "warn" ? "⚠" : "✕"}
              </span>
              <span class="pf-body">
                <span class="pf-label">{check.label}</span>
                {#if check.detail}
                  <span class="pf-detail muted">{check.detail}</span>
                {/if}
              </span>
            </div>
          {/each}
        </div>
        {#if preflight.checks.some((c) => c.status === "warn")}
          <p class="muted pf-note">
            Warnings can be overridden — arming anyway is a deliberate choice.
          </p>
        {/if}
        <div class="row">
          <button class="primary" disabled={!preflight.can_arm} onclick={armShowMode}>
            Arm Show Mode
          </button>
          <button onclick={() => (preflight = null)}>Cancel</button>
        </div>
      </div>
    </div>
  {/if}
{:else}
  <div class="loading muted">Starting engine…</div>
{/if}

<style>
  .preflight-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 12px 0;
    max-height: 50vh;
    overflow-y: auto;
  }
  .preflight-check {
    display: flex;
    gap: 10px;
    align-items: flex-start;
  }
  .pf-icon {
    width: 18px;
    text-align: center;
    flex-shrink: 0;
  }
  .preflight-check.pass .pf-icon {
    color: var(--green);
  }
  .preflight-check.warn .pf-icon {
    color: var(--amber);
  }
  .preflight-check.fail .pf-icon {
    color: var(--red);
  }
  .pf-body {
    display: flex;
    flex-direction: column;
  }
  .pf-label {
    font-weight: 600;
  }
  .pf-detail {
    font-size: 12px;
  }
  .pf-note {
    font-size: 12px;
  }
  .failure {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 14px;
    background: var(--red);
    color: #fff;
    font-weight: 600;
  }
  .shell {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-panel);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 15px;
  }
  .logo-dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 8px var(--accent);
  }
  .show-name {
    margin-left: 8px;
  }
  .mode-btn {
    font-weight: 700;
    letter-spacing: 0.04em;
  }
  .mode-btn.armed {
    background: var(--red);
    border-color: var(--red);
    color: #fff;
  }
  .clock {
    font-size: 22px;
    font-weight: 600;
  }
  .health-chip {
    background: var(--amber);
    color: #000;
    font-weight: 700;
    font-size: 12px;
    padding: 4px 10px;
    border-radius: 6px;
  }
  .time-chip {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 2px 10px;
    font-size: 12px;
    border-color: var(--amber);
    color: var(--amber);
  }
  .time-chip.asking {
    background: var(--amber);
    color: #000;
    font-weight: 700;
  }
  .health-chip.failed {
    background: var(--red);
    color: #fff;
    animation: blink-chip 1s steps(2, start) infinite;
  }
  @keyframes blink-chip {
    50% {
      opacity: 0.4;
    }
  }
  main {
    flex: 1;
    display: grid;
    grid-template-columns: 380px 1fr 340px;
    gap: 10px;
    padding: 10px;
    min-height: 0;
  }
  .center,
  .right {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 0;
  }
  /* Panels keep their height and the column scrolls. Squeezed, they would
     spill over each other. */
  .center,
  .right {
    overflow-y: auto;
  }
  .center > :global(.panel),
  .right > :global(.panel) {
    flex-shrink: 0;
  }
  .right > .log-panel {
    flex: 1 0 140px;
    max-height: 100%;
  }
  .log {
    overflow-y: auto;
    font-size: 11px;
    color: var(--fg-muted);
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .loading {
    display: flex;
    height: 100%;
    align-items: center;
    justify-content: center;
  }
  .modal {
    max-width: 480px;
  }
  .modal h3 {
    margin-top: 0;
  }
</style>
