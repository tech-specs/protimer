<script lang="ts">
  import type { Layout, StateSnapshot, Theme } from "../types";
  import { themeToVars } from "./style";
  import Block from "./Block.svelte";

  let {
    layout,
    theme,
    snapshot,
    assetResolver = () => "",
    transparent = false,
  }: {
    layout: Layout;
    theme: Theme;
    snapshot: StateSnapshot;
    assetResolver?: (id: string) => string;
    /** Drop the theme background, to lay the canvas over video. */
    transparent?: boolean;
  } = $props();

  let host: HTMLDivElement | undefined = $state();
  let scale = $state(1);
  let offsetX = $state(0);
  let offsetY = $state(0);

  // Fixed design canvas scaled to the actual viewport; letterbox/pillarbox
  // falls out of the black host background. DPI is irrelevant: we scale from
  // CSS-pixel viewport size.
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
    void layout.canvas.h;
    recompute();
    const ro = new ResizeObserver(recompute);
    ro.observe(host!);
    return () => ro.disconnect();
  });
</script>

<div
  class="pt-canvas-host"
  class:pt-transparent={transparent}
  bind:this={host}
  style={themeToVars(theme)}
>
  <div
    class="pt-canvas"
    style="width: {layout.canvas.w}px; height: {layout.canvas
      .h}px; transform: translate({offsetX}px, {offsetY}px) scale({scale});"
  >
    {#each layout.components as comp (comp.id)}
      <Block {comp} {snapshot} {assetResolver} />
    {/each}
  </div>
</div>

<style>
  .pt-canvas-host {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: var(--pt-bg, #000);
  }
  .pt-transparent {
    background: transparent;
  }
  .pt-canvas {
    position: absolute;
    top: 0;
    left: 0;
    transform-origin: top left;
    color: var(--pt-fg, #fff);
  }
</style>
