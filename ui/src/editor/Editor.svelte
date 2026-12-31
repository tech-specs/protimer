<script lang="ts">
  import {
    dispatch,
    getConfig,
    getSnapshot,
    onSnapshot,
  } from "../lib/ipc";
  import type {
    ComponentInstance,
    ComponentKind,
    ConfigView,
    Layout,
    StateSnapshot,
  } from "../lib/types";
  import EditorCanvas from "./EditorCanvas.svelte";

  const KINDS: { kind: ComponentKind; label: string }[] = [
    { kind: "speaker_timer", label: "Speaker timer" },
    { kind: "trt", label: "TRT" },
    { kind: "diff", label: "Schedule diff" },
    { kind: "clock", label: "Time of day" },
    { kind: "message", label: "Message area" },
    { kind: "presenter", label: "Presenter" },
    { kind: "next_up", label: "Next up" },
    { kind: "progress_bar", label: "Progress bar" },
    { kind: "logo", label: "Logo" },
    { kind: "label", label: "Text label" },
  ];

  const COLOR_TOKENS = [
    "$timer.auto", "$fg", "$muted", "$green", "$amber", "$red",
    "$accent", "$message.fg", "$message.bg", "$bg",
  ];

  let config: ConfigView | null = $state(null);
  let snapshot: StateSnapshot | null = $state(null);
  let layout = $state<Layout | null>(null);
  let selectedId: string | null = $state(null);
  let snapSize = $state(8);
  let saved = $state(true);
  let publishing = $state(false);
  let statusMsg = $state<string | null>(null);

  const selected = $derived(
    layout?.components.find((c) => c.id === selectedId) ?? null,
  );
  const hasDraft = $derived.by(() => {
    const cfg = config;
    const lay = layout;
    if (!cfg || !lay) return false;
    return cfg.layout_drafts.some((d) => d.id === lay.id);
  });
  const isPublished = $derived.by(() => {
    const cfg = config;
    const lay = layout;
    if (!cfg || !lay || lay.id.startsWith("builtin.")) return false;
    return cfg.layouts.some((l) => l.id === lay.id);
  });
  const showModeArmed = $derived.by(() => snapshot?.show_mode === "show");

  $effect(() => {
    (async () => {
      config = await getConfig();
      snapshot = await getSnapshot();
      const draft = config.layout_drafts[0];
      const user = config.layouts.find((l) => !l.id.startsWith("builtin."));
      startFrom(draft ?? user ?? config.layouts[0]);
    })();
    const un = onSnapshot((snap) => (snapshot = snap));
    window.addEventListener("keydown", onKey);
    return () => {
      un.then((u) => u());
      window.removeEventListener("keydown", onKey);
    };
  });

  function resolveWorkingCopy(src: Layout): Layout {
    const draft = config?.layout_drafts.find((d) => d.id === src.id);
    return structuredClone($state.snapshot((draft ?? src) as Layout));
  }

  function startFrom(src: Layout | undefined) {
    if (!src) return newBlank();
    const clone = resolveWorkingCopy(src);
    if (clone.id.startsWith("builtin.")) {
      clone.id = `user.${clone.id.slice("builtin.".length)}-${Date.now().toString(36)}`;
      clone.name = `${clone.name} (copy)`;
      saved = false;
    } else {
      saved = true;
    }
    layout = clone;
    selectedId = null;
    statusMsg = null;
  }

  function newBlank() {
    layout = {
      schema: 1,
      id: `user.layout-${Date.now().toString(36)}`,
      name: "New Layout",
      canvas: { w: 1920, h: 1080 },
      components: [],
    };
    selectedId = null;
    saved = false;
  }

  function addComponent(kind: ComponentKind) {
    if (!layout) return;
    const defaults: Record<string, Partial<ComponentInstance>> = {
      speaker_timer: {
        rect: { x: 360, y: 320, w: 1200, h: 400 },
        style: { color: "$timer.auto", fontFamily: "$mono", fontWeight: 700, align: "center" },
        props: { showSign: true, flashOnOvertime: true, format: "auto" },
      },
      trt: { rect: { x: 660, y: 440, w: 600, h: 200 }, style: { color: "$accent", fontFamily: "$mono", align: "center" } },
      diff: { rect: { x: 660, y: 440, w: 600, h: 200 }, style: { fontFamily: "$mono", align: "center" }, props: { aheadColor: "$green", behindColor: "$red" } },
      clock: { rect: { x: 660, y: 60, w: 600, h: 160 }, style: { color: "$fg", fontFamily: "$mono", align: "center" }, props: { seconds: true } },
      message: { rect: { x: 160, y: 840, w: 1600, h: 180 }, style: { color: "$message.fg", background: "$message.bg", fontFamily: "$main", fontWeight: 700, align: "center" } },
      presenter: { rect: { x: 360, y: 60, w: 1200, h: 110 }, style: { color: "$fg", fontFamily: "$main", align: "center" } },
      next_up: { rect: { x: 160, y: 900, w: 1600, h: 120 }, style: { color: "$fg", fontFamily: "$main", align: "left" }, props: { showPlanned: true } },
      progress_bar: { rect: { x: 160, y: 780, w: 1600, h: 24 }, style: { color: "$timer.auto", background: "#222222" } },
      logo: { rect: { x: 60, y: 40, w: 260, h: 130 }, props: { assetId: "logo-main", fit: "contain" } },
      label: { rect: { x: 760, y: 500, w: 400, h: 80 }, style: { color: "$muted", fontFamily: "$main", align: "center" }, props: { text: "LABEL" } },
    };
    const base = defaults[kind] ?? {};
    const comp: ComponentInstance = {
      id: `c${Date.now().toString(36)}${Math.floor(Math.random() * 1000)}`,
      kind,
      rect: (base.rect as ComponentInstance["rect"]) ?? { x: 760, y: 440, w: 400, h: 200 },
      style: base.style ?? {},
      props: base.props ?? {},
    };
    layout.components.push(comp);
    selectedId = comp.id;
    saved = false;
  }

  function removeSelected() {
    if (!layout || !selectedId) return;
    layout.components = layout.components.filter((c) => c.id !== selectedId);
    selectedId = null;
    saved = false;
  }

  function duplicateSelected() {
    if (!layout || !selected) return;
    const copy = structuredClone($state.snapshot(selected) as ComponentInstance);
    copy.id = `c${Date.now().toString(36)}${Math.floor(Math.random() * 1000)}`;
    copy.rect.x = Math.min(copy.rect.x + 24, layout.canvas.w - copy.rect.w);
    copy.rect.y = Math.min(copy.rect.y + 24, layout.canvas.h - copy.rect.h);
    layout.components.push(copy);
    selectedId = copy.id;
    saved = false;
  }

  function reorder(delta: number) {
    if (!layout || !selectedId) return;
    const i = layout.components.findIndex((c) => c.id === selectedId);
    const j = i + delta;
    if (i < 0 || j < 0 || j >= layout.components.length) return;
    const [comp] = layout.components.splice(i, 1);
    layout.components.splice(j, 0, comp);
    saved = false;
  }

  function onKey(e: KeyboardEvent) {
    if (
      document.activeElement instanceof HTMLInputElement ||
      document.activeElement instanceof HTMLSelectElement
    )
      return;
    if (!selected || !layout) return;
    const step = e.shiftKey ? 1 : snapSize;
    switch (e.key) {
      case "ArrowLeft": selected.rect.x = Math.max(0, selected.rect.x - step); break;
      case "ArrowRight": selected.rect.x = Math.min(layout.canvas.w - selected.rect.w, selected.rect.x + step); break;
      case "ArrowUp": selected.rect.y = Math.max(0, selected.rect.y - step); break;
      case "ArrowDown": selected.rect.y = Math.min(layout.canvas.h - selected.rect.h, selected.rect.y + step); break;
      case "Delete":
      case "Backspace": removeSelected(); break;
      case "d": if (e.ctrlKey || e.metaKey) { e.preventDefault(); duplicateSelected(); } break;
      default: return;
    }
    saved = false;
    e.preventDefault();
  }

  async function saveDraft() {
    if (!layout) return;
    statusMsg = null;
    await dispatch({
      type: "upsert_layout",
      layout: $state.snapshot(layout) as Layout,
    });
    saved = true;
    config = await getConfig();
    statusMsg = "Draft saved — live outputs unchanged";
  }

  async function publish() {
    if (!layout) return;
    statusMsg = null;
    if (!saved) {
      await saveDraft();
    }
    publishing = true;
    try {
      await dispatch({
        type: "publish_layout",
        id: layout.id,
      });
      config = await getConfig();
      if (config.layout_drafts.some((d) => d.id === layout!.id)) {
        statusMsg = showModeArmed
          ? "Publish blocked while Show Mode is armed — draft kept"
          : "Publish did not clear draft — check operator log";
      } else {
        statusMsg = "Published — stage outputs will refetch";
      }
    } catch (e) {
      statusMsg = String(e);
    } finally {
      publishing = false;
    }
  }

  async function discardDraft() {
    if (!layout) return;
    statusMsg = null;
    await dispatch({
      type: "discard_layout_draft",
      id: layout.id,
    });
    config = await getConfig();
    const published = config.layouts.find((l) => l.id === layout!.id);
    if (published) {
      layout = structuredClone($state.snapshot(published) as Layout);
      saved = true;
      statusMsg = "Draft discarded — reverted to published";
    } else {
      statusMsg = "Draft discarded — layout is no longer saved";
      saved = false;
    }
  }

  function setStyleField(field: string, value: string | number | undefined) {
    if (!selected) return;
    (selected.style as Record<string, unknown>)[field] =
      value === "" ? undefined : value;
    saved = false;
  }

  function setPropField(field: string, value: unknown) {
    if (!selected) return;
    (selected.props as Record<string, unknown>)[field] = value;
    saved = false;
  }
</script>

{#if layout && snapshot && config}
  <div class="shell">
    <header>
      <strong>Layout Editor</strong>
      <input class="name" bind:value={layout.name} oninput={() => (saved = false)} />
      <select
        onchange={(e) => {
          const src = config!.layouts.find((l) => l.id === e.currentTarget.value);
          startFrom(src);
        }}
      >
        <option value="">Start from…</option>
        {#each config.layouts as l (l.id)}
          <option value={l.id}>{l.name}{l.id.startsWith("builtin.") ? " (built-in)" : ""}</option>
        {/each}
      </select>
      <button onclick={newBlank}>New blank</button>
      <span class="spacer"></span>
      {#if hasDraft || !saved}
        <span class="badge draft">Draft</span>
      {:else if isPublished}
        <span class="badge live">Published</span>
      {/if}
      {#if showModeArmed}
        <span class="badge armed" title="Publish is blocked while Show Mode is armed">Show Mode</span>
      {/if}
      <label class="row muted">
        Snap
        <select bind:value={snapSize}>
          <option value={1}>off</option>
          <option value={8}>8 px</option>
          <option value={16}>16 px</option>
        </select>
      </label>
      <button class="primary" onclick={saveDraft} disabled={saved}>
        {saved ? "Draft saved" : "Save draft"}
      </button>
      <button
        class="primary"
        onclick={publish}
        disabled={publishing || showModeArmed || (!hasDraft && saved && isPublished)}
        title={showModeArmed ? "Exit Show Mode to publish" : "Push draft to live outputs"}
      >
        Publish
      </button>
      {#if hasDraft}
        <button onclick={discardDraft}>Discard draft</button>
      {/if}
    </header>
    {#if statusMsg}
      <div class="status">{statusMsg}</div>
    {/if}

    <main>
      <aside class="palette panel">
        <h2>Add component</h2>
        {#each KINDS as k (k.kind)}
          <button onclick={() => addComponent(k.kind)}>{k.label}</button>
        {/each}
      </aside>

      <section class="canvas-wrap">
        <div class="preview-label muted">Live preview (draft — not on stage)</div>
        <EditorCanvas
          bind:layout
          bind:selectedId
          theme={config.theme}
          {snapshot}
          snap={snapSize}
        />
      </section>

      <aside class="inspector panel">
        <h2>Inspector</h2>
        {#if selected}
          <div class="muted small">{selected.kind} · {selected.id}</div>
          <div class="grid4">
            <label>x<input type="number" bind:value={selected.rect.x} oninput={() => (saved = false)} /></label>
            <label>y<input type="number" bind:value={selected.rect.y} oninput={() => (saved = false)} /></label>
            <label>w<input type="number" bind:value={selected.rect.w} oninput={() => (saved = false)} /></label>
            <label>h<input type="number" bind:value={selected.rect.h} oninput={() => (saved = false)} /></label>
          </div>

          <label class="field">Color
            <select value={selected.style.color ?? ""} onchange={(e) => setStyleField("color", e.currentTarget.value)}>
              <option value="">default</option>
              {#each COLOR_TOKENS as t (t)}<option value={t}>{t}</option>{/each}
            </select>
          </label>
          <label class="field">Background
            <select value={selected.style.background ?? ""} onchange={(e) => setStyleField("background", e.currentTarget.value)}>
              <option value="">none</option>
              {#each COLOR_TOKENS as t (t)}<option value={t}>{t}</option>{/each}
            </select>
          </label>
          <label class="field">Font
            <select value={selected.style.fontFamily ?? ""} onchange={(e) => setStyleField("fontFamily", e.currentTarget.value)}>
              <option value="">default</option>
              <option value="$main">$main</option>
              <option value="$mono">$mono</option>
            </select>
          </label>
          <div class="row">
            <label class="field half">Weight
              <select value={String(selected.style.fontWeight ?? "")} onchange={(e) => setStyleField("fontWeight", e.currentTarget.value ? Number(e.currentTarget.value) : undefined)}>
                <option value="">auto</option>
                <option value="400">400</option>
                <option value="600">600</option>
                <option value="700">700</option>
                <option value="800">800</option>
              </select>
            </label>
            <label class="field half">Align
              <select value={selected.style.align ?? "center"} onchange={(e) => setStyleField("align", e.currentTarget.value)}>
                <option value="left">left</option>
                <option value="center">center</option>
                <option value="right">right</option>
              </select>
            </label>
          </div>

          {#if selected.kind === "label"}
            <label class="field">Text
              <input value={String(selected.props?.text ?? "")} oninput={(e) => setPropField("text", e.currentTarget.value)} />
            </label>
          {/if}
          {#if selected.kind === "logo"}
            <label class="field">Asset id
              <input value={String(selected.props?.assetId ?? "logo-main")} oninput={(e) => setPropField("assetId", e.currentTarget.value)} />
            </label>
          {/if}
          {#if selected.kind === "speaker_timer"}
            <label class="row"><input type="checkbox" checked={selected.props?.flashOnOvertime === true} onchange={(e) => setPropField("flashOnOvertime", e.currentTarget.checked)} /> Flash in overtime</label>
          {/if}
          {#if selected.kind === "clock"}
            <label class="row"><input type="checkbox" checked={selected.props?.seconds !== false} onchange={(e) => setPropField("seconds", e.currentTarget.checked)} /> Show seconds</label>
          {/if}

          <div class="row">
            <button onclick={() => reorder(1)}>Forward</button>
            <button onclick={() => reorder(-1)}>Back</button>
            <button onclick={duplicateSelected}>Duplicate</button>
            <button class="danger" onclick={removeSelected}>Delete</button>
          </div>
        {:else}
          <div class="muted">
            Click a component to edit it. Drag to move, corner handles to
            resize. Arrows nudge (Shift = 1 px), Ctrl+D duplicates, Delete
            removes.
          </div>
        {/if}

        <h2>Publish</h2>
        <div class="muted small">
          Save draft to keep editor work without changing stage outputs.
          Publish promotes the draft; live displays refetch on
          <code>layout_rev</code>. Publish is blocked while Show Mode is armed.
        </div>
      </aside>
    </main>
  </div>
{:else}
  <div class="loading muted">Loading editor…</div>
{/if}

<style>
  .shell { display: flex; flex-direction: column; height: 100%; }
  header {
    display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
    padding: 8px 14px; border-bottom: 1px solid var(--border);
    background: var(--bg-panel);
  }
  .name { width: 220px; font-weight: 600; }
  .spacer { flex: 1; }
  .status {
    padding: 6px 14px; font-size: 12px; color: var(--fg-muted);
    border-bottom: 1px solid var(--border);
  }
  .badge {
    font-size: 11px; font-weight: 700; letter-spacing: 0.04em;
    text-transform: uppercase; padding: 2px 8px; border-radius: 4px;
  }
  .badge.draft { background: #3b2f14; color: #f5a623; }
  .badge.live { background: #143b24; color: #21c55d; }
  .badge.armed { background: #3b1414; color: #ef4444; }
  main {
    flex: 1; display: grid; grid-template-columns: 170px 1fr 280px;
    gap: 10px; padding: 10px; min-height: 0;
  }
  .palette { overflow-y: auto; }
  .palette button { text-align: left; }
  .canvas-wrap {
    min-width: 0; min-height: 0; border-radius: 8px; overflow: hidden;
    border: 1px solid var(--border); display: flex; flex-direction: column;
  }
  .preview-label {
    font-size: 11px; padding: 4px 8px; border-bottom: 1px solid var(--border);
    background: var(--bg-panel);
  }
  .inspector { overflow-y: auto; }
  .grid4 { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
  .grid4 label, .field { display: flex; flex-direction: column; gap: 2px; font-size: 12px; color: var(--fg-muted); }
  .field input, .field select { width: 100%; }
  .half { flex: 1; }
  .small { font-size: 11px; }
  .loading { display: flex; height: 100%; align-items: center; justify-content: center; }
</style>
