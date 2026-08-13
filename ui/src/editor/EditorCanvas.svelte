<script lang="ts">
  import type { Layout, StateSnapshot, Theme } from "../lib/types";
  import { themeToVars } from "../lib/render/style";
  import Block from "../lib/render/Block.svelte";
  import { assetUrl } from "../lib/ipc";

  let {
    layout = $bindable(),
    theme,
    snapshot,
    selectedId = $bindable(),
    snap = 8,
  }: {
    layout: Layout;
    theme: Theme;
    snapshot: StateSnapshot;
    selectedId: string | null;
    snap: number;
  } = $props();

  let host: HTMLDivElement | undefined = $state();
  let scale = $state(1);
  let offsetX = $state(0);
  let offsetY = $state(0);

  function recompute() {
    if (!host) return;
    const cw = host.clientWidth;
    const ch = host.clientHeight;
    scale = Math.min(cw / layout.canvas.w, ch / layout.canvas.h);
    offsetX = (cw - layout.canvas.w * scale) / 2;
    offsetY = (ch - layout.canvas.h * scale) / 2;
  }

  $effect(() => {
    void layout.canvas.w;
    recompute();
    const ro = new ResizeObserver(recompute);
    ro.observe(host!);
    return () => ro.disconnect();
  });

  const snapTo = (v: number) => Math.round(v / snap) * snap;

  type DragMode =
    | { kind: "move" }
    | { kind: "resize"; handle: string };

  let drag: {
    mode: DragMode;
    compId: string;
    startX: number;
    startY: number;
    orig: { x: number; y: number; w: number; h: number };
  } | null = null;

  function beginDrag(e: PointerEvent, compId: string, mode: DragMode) {
    e.preventDefault();
    e.stopPropagation();
    selectedId = compId;
    const comp = layout.components.find((c) => c.id === compId);
    if (!comp) return;
    drag = {
      mode,
      compId,
      startX: e.clientX,
      startY: e.clientY,
      orig: { ...comp.rect },
    };
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (!drag) return;
    const comp = layout.components.find((c) => c.id === drag!.compId);
    if (!comp) return;
    const dx = (e.clientX - drag.startX) / scale;
    const dy = (e.clientY - drag.startY) / scale;
    const { orig } = drag;
    const MIN = 24;

    if (drag.mode.kind === "move") {
      comp.rect.x = snapTo(
        Math.min(Math.max(orig.x + dx, 0), layout.canvas.w - orig.w),
      );
      comp.rect.y = snapTo(
        Math.min(Math.max(orig.y + dy, 0), layout.canvas.h - orig.h),
      );
    } else {
      const h = drag.mode.handle;
      let { x, y, w, h: hh } = orig;
      if (h.includes("e")) w = Math.max(MIN, snapTo(orig.w + dx));
      if (h.includes("s")) hh = Math.max(MIN, snapTo(orig.h + dy));
      if (h.includes("w")) {
        const nx = snapTo(Math.min(orig.x + dx, orig.x + orig.w - MIN));
        w = orig.w + (orig.x - nx);
        x = nx;
      }
      if (h.includes("n")) {
        const ny = snapTo(Math.min(orig.y + dy, orig.y + orig.h - MIN));
        hh = orig.h + (orig.y - ny);
        y = ny;
      }
      comp.rect = { x, y, w, h: hh };
    }
  }

  function endDrag(e: PointerEvent) {
    drag = null;
  }

  const HANDLES = ["nw", "ne", "sw", "se"];
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="editor-host"
  bind:this={host}
  style={themeToVars(theme)}
  role="application"
  onpointermove={onPointerMove}
  onpointerup={endDrag}
  onpointerdown={() => (selectedId = null)}
>
  <div
    class="editor-canvas"
    style="width: {layout.canvas.w}px; height: {layout.canvas
      .h}px; transform: translate({offsetX}px, {offsetY}px) scale({scale});"
  >
    {#if snap > 1}
      <div
        class="grid"
        style="background-size: {snap * 4}px {snap * 4}px;"
      ></div>
    {/if}
    {#each layout.components as comp (comp.id)}
      <Block {comp} {snapshot} assetResolver={assetUrl} />
      <div
        class="hit"
        class:selected={selectedId === comp.id}
        role="button"
        tabindex="0"
        style="left: {comp.rect.x}px; top: {comp.rect.y}px; width: {comp.rect
          .w}px; height: {comp.rect.h}px;"
        onpointerdown={(e) => beginDrag(e, comp.id, { kind: "move" })}
      >
        <span class="tag">{comp.kind}</span>
        {#if selectedId === comp.id}
          {#each HANDLES as handle (handle)}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
              class="handle {handle}"
              role="presentation"
              style="transform: scale({1 / Math.max(scale, 0.01)});"
              onpointerdown={(e) =>
                beginDrag(e, comp.id, { kind: "resize", handle })}
            ></div>
          {/each}
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .editor-host {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: #000;
    touch-action: none;
  }
  .editor-canvas {
    position: absolute;
    top: 0;
    left: 0;
    transform-origin: top left;
    outline: 1px solid #333;
    background: var(--pt-bg, #000);
    color: var(--pt-fg, #fff);
  }
  .grid {
    position: absolute;
    inset: 0;
    background-image:
      linear-gradient(to right, rgba(255, 255, 255, 0.04) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(255, 255, 255, 0.04) 1px, transparent 1px);
    pointer-events: none;
  }
  .hit {
    position: absolute;
    border: 1px dashed rgba(255, 255, 255, 0.25);
    cursor: move;
  }
  .hit:hover {
    border-color: rgba(56, 189, 248, 0.7);
  }
  .hit.selected {
    border: 2px solid #38bdf8;
  }
  .tag {
    position: absolute;
    top: -26px;
    left: 0;
    font-size: 16px;
    color: #38bdf8;
    background: rgba(0, 0, 0, 0.7);
    padding: 1px 8px;
    border-radius: 4px;
    pointer-events: none;
  }
  .handle {
    position: absolute;
    width: 14px;
    height: 14px;
    background: #38bdf8;
    border: 2px solid #0d1117;
    border-radius: 3px;
    transform-origin: center;
  }
  .handle.nw { top: -7px; left: -7px; cursor: nwse-resize; }
  .handle.ne { top: -7px; right: -7px; cursor: nesw-resize; }
  .handle.sw { bottom: -7px; left: -7px; cursor: nesw-resize; }
  .handle.se { bottom: -7px; right: -7px; cursor: nwse-resize; }
</style>
