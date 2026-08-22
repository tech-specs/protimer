<script lang="ts">
  import type { ComponentInstance, StateSnapshot } from "../types";
  import { fmtClock, fmtDiff, fmtTimer } from "../format";
  import { alignToFlex, autoFitPx, blockTextStyle, resolveColor } from "./style";

  let {
    comp,
    snapshot,
    assetResolver,
  }: {
    comp: ComponentInstance;
    snapshot: StateSnapshot;
    assetResolver: (id: string) => string;
  } = $props();

  const cprops = $derived((comp.props ?? {}) as Record<string, any>);
  const phase = $derived(snapshot.timer.phase);

  const text = $derived.by((): string => {
    switch (comp.kind) {
      case "speaker_timer": {
        const ms = snapshot.timer.remaining_ms;
        const shown = cprops.showSign === false ? Math.max(ms, 0) : ms;
        return fmtTimer(shown, cprops.format ?? "auto");
      }
      case "trt":
        return snapshot.trt.remaining_ms != null
          ? fmtTimer(snapshot.trt.remaining_ms)
          : fmtTimer(snapshot.trt.elapsed_ms);
      case "diff":
        return fmtDiff(snapshot.diff_ms);
      case "clock":
        return fmtClock(snapshot.clock_ms, cprops.seconds !== false);
      case "presenter": {
        const cur = snapshot.cue.current;
        return cur ? cur.presenter || cur.title : "";
      }
      case "next_up": {
        const next = snapshot.cue.next;
        if (!next) return "";
        const who = next.presenter ? ` — ${next.presenter}` : "";
        const planned =
          cprops.showPlanned !== false ? `  (${fmtTimer(next.planned_ms)})` : "";
        return `${next.title}${who}${planned}`;
      }
      case "label":
        return String(cprops.text ?? "");
      case "message":
        return snapshot.message?.text ?? "";
      default:
        return "";
    }
  });

  const fontPx = $derived(autoFitPx(Math.max(text.length, 4), comp.rect));

  const diffColor = $derived.by(() => {
    if (comp.kind !== "diff") return undefined;
    if (snapshot.diff_ms > 0) return resolveColor(cprops.behindColor ?? "$red", phase);
    if (snapshot.diff_ms < 0) return resolveColor(cprops.aheadColor ?? "$green", phase);
    return "var(--pt-fg)";
  });

  const flashing = $derived(
    (comp.kind === "speaker_timer" &&
      cprops.flashOnOvertime === true &&
      phase === "overtime") ||
      (comp.kind === "message" && snapshot.message?.flash === true),
  );

  const progressFraction = $derived.by(() => {
    const effective = snapshot.timer.allotted_ms + snapshot.timer.adjustment_ms;
    if (effective <= 0) return 0;
    return Math.min(snapshot.timer.elapsed_ms / effective, 1);
  });

  let logoFailed = $state(false);
</script>

<div
  class="pt-block pt-{comp.kind}"
  class:pt-flashing={flashing}
  style="left: {comp.rect.x}px; top: {comp.rect.y}px; width: {comp.rect
    .w}px; height: {comp.rect.h}px; justify-content: {alignToFlex(
    comp.style.align,
  )};"
>
  {#if comp.kind === "logo"}
    {#if cprops.assetId && !logoFailed}
      <img
        class="pt-logo-img"
        src={assetResolver(String(cprops.assetId))}
        alt=""
        style="object-fit: {cprops.fit ?? 'contain'};"
        onerror={() => (logoFailed = true)}
      />
    {/if}
  {:else if comp.kind === "progress_bar"}
    <div
      class="pt-progress-track"
      style="background: {resolveColor(comp.style.background, phase) ?? '#222'};"
    >
      <div
        class="pt-progress-fill"
        style="width: {progressFraction * 100}%; background: {resolveColor(
          comp.style.color ?? '$timer.auto',
          phase,
        )};"
      ></div>
    </div>
  {:else if comp.kind === "message"}
    {#if snapshot.message}
      <div
        class="pt-message-box"
        style={blockTextStyle(comp.style, phase, fontPx)}
      >
        {text}
      </div>
    {/if}
  {:else if text}
    <span
      class="pt-text"
      style={comp.kind === "diff" && diffColor
        ? blockTextStyle({ ...comp.style, color: undefined }, phase, fontPx) +
          `; color: ${diffColor}`
        : blockTextStyle(comp.style, phase, fontPx)}
    >
      {text}
    </span>
  {/if}
</div>

<style>
  .pt-block {
    position: absolute;
    display: flex;
    align-items: center;
    overflow: hidden;
    white-space: nowrap;
  }
  .pt-text {
    line-height: 1;
    padding: 0 0.1em;
  }
  .pt-logo-img {
    width: 100%;
    height: 100%;
  }
  .pt-progress-track {
    width: 100%;
    height: 100%;
    border-radius: 999px;
    overflow: hidden;
  }
  .pt-progress-fill {
    height: 100%;
    transition: width 120ms linear;
  }
  .pt-message-box {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 12px;
  }
  .pt-flashing {
    animation: pt-blink 1s steps(2, start) infinite;
  }
  @keyframes pt-blink {
    50% {
      opacity: 0.15;
    }
  }
</style>
