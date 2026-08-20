<script lang="ts">
  import Canvas from "../lib/render/Canvas.svelte";
  import {
    assetUrl,
    dispatch,
    displayEscape,
    displayHeartbeat,
    displayReady,
    getConfig,
    getSnapshot,
    onSnapshot,
  } from "../lib/ipc";
  import type { ConfigView, StateSnapshot } from "../lib/types";

  const windowId =
    new URLSearchParams(location.search).get("window") ?? "display-1";

  let config: ConfigView | null = $state(null);
  let snapshot: StateSnapshot | null = $state(null);
  let identify = $state<string | null>(null);
  let flashActive = $state(false);
  let ready = false;
  let lastFlashSeq = -1;
  let lastRevs = "";
  let lastBeatAt = 0;

  const layout = $derived.by(() => {
    if (!config) return null;
    const output = config.outputs.find((o) => o.window_id === windowId);
    const id = output?.layout_id ?? "builtin.stage";
    return (
      config.layouts.find((l) => l.id === id) ??
      config.layouts.find((l) => l.id === "builtin.stage") ??
      config.layouts[0] ??
      null
    );
  });

  async function refetchConfig() {
    config = await getConfig();
  }

  $effect(() => {
    (async () => {
      await refetchConfig();
      snapshot = await getSnapshot();
    })();

    const unsubs = [
      onSnapshot((snap) => {
        snapshot = snap;
        // Health heartbeat, throttled to ~1 Hz: the operator console judges
        // this window LIVE/STALE from these self-reports.
        const now = Date.now();
        if (ready && now - lastBeatAt >= 1000) {
          lastBeatAt = now;
          displayHeartbeat(windowId, snap.seq);
        }
        // Config (layouts/theme/outputs) is pulled, not pushed at 10 Hz.
        const revs = `${snap.theme_rev}:${snap.layout_rev}`;
        if (revs !== lastRevs) {
          lastRevs = revs;
          refetchConfig();
        }
        if (lastFlashSeq >= 0 && snap.flash_seq !== lastFlashSeq) {
          flashActive = true;
          setTimeout(() => (flashActive = false), 900);
        }
        lastFlashSeq = snap.flash_seq;
      }),
      // Operator's "Identify" flashes this window's number.
      import("@tauri-apps/api/event").then((ev) =>
        ev.listen<string>("identify", (e) => {
          identify = e.payload;
          setTimeout(() => (identify = null), 3000);
        }),
      ),
    ];

    const onKey = (e: KeyboardEvent) => {
      // Operator escape hatch on the physical machine.
      if (e.key === "Escape") displayEscape(windowId);
    };
    window.addEventListener("keydown", onKey);

    return () => {
      unsubs.forEach((p) => p.then((un: any) => typeof un === "function" && un()));
      window.removeEventListener("keydown", onKey);
    };
  });

  // Reveal the window only after real content is in the DOM — no white
  // flash on a confidence monitor. Svelte effects run post-DOM-update, and
  // rAF must NOT be used here: hidden windows never fire animation frames
  // (WebKit suspends them), which would deadlock the reveal handshake.
  $effect(() => {
    if (layout && snapshot && !ready) {
      ready = true;
      displayReady(windowId);
    }
  });
</script>

{#if layout && snapshot && config}
  <Canvas {layout} theme={config.theme} {snapshot} assetResolver={assetUrl} />
  {#if snapshot.blackout}
    <div class="overlay blackout"></div>
  {/if}
  {#if flashActive}
    <div class="overlay flash"></div>
  {/if}
  {#if identify !== null}
    <div class="overlay identify">{identify}</div>
  {/if}
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
  }
  .blackout {
    background: #000;
  }
  .flash {
    background: #fff;
    animation: fade 900ms ease-out forwards;
  }
  .identify {
    background: rgba(0, 0, 0, 0.85);
    color: #fff;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 40vh;
    font-weight: 800;
    font-family: system-ui, sans-serif;
  }
  @keyframes fade {
    from {
      opacity: 1;
    }
    to {
      opacity: 0;
    }
  }
</style>
