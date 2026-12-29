<script lang="ts">
  // The browser output, served by the LAN server at /output. It runs in OBS,
  // a TV or any other browser, so it must not touch the Tauri bridge (ipc.ts).
  //
  // /output?layout=builtin.overlay&transparent=1#pin=1234
  // The PIN sits after the # because browsers never send that part anywhere.
  import Canvas from "../lib/render/Canvas.svelte";
  import type { Layout, StateSnapshot, Theme } from "../lib/types";

  const params = new URLSearchParams(location.search);
  const layoutId = params.get("layout") ?? "builtin.stage";
  const transparent = params.get("transparent") === "1";
  const pin = new URLSearchParams(location.hash.slice(1)).get("pin") ?? "";

  /** The app sends a frame every second even when nothing moves. */
  const SILENCE_MS = 3000;

  interface Looks {
    layout: Layout;
    theme: Theme;
    /** Asset id to object URL. */
    images: Map<string, string>;
  }
  let looks: Looks | null = $state.raw(null);
  let snapshot: StateSnapshot | null = $state.raw(null);
  let live = $state(false);
  let wasLive = $state(false);
  let status = $state("Connecting…");
  let flashing = $state(false);
  let lastRevs = "";

  async function get(path: string): Promise<Response> {
    const response = await fetch(path, { headers: pin ? { "X-HardOut-Pin": pin } : {} });
    if (!response.ok) throw new Error(`${path}: ${response.status}`);
    return response;
  }

  async function loadLooks(): Promise<void> {
    const { theme, layouts } = (await (await get("/api/v1/output")).json()) as {
      theme: Theme;
      layouts: Layout[];
    };
    const layout = layouts.find((l) => l.id === layoutId);
    const images = new Map<string, string>();
    for (const comp of layout?.components ?? []) {
      const id = comp.props.assetId;
      if (comp.kind !== "logo" || typeof id !== "string" || images.has(id)) continue;
      // Fetched here because an <img> cannot send the PIN. No logo uploaded
      // yet is normal: the block then stays empty.
      const blob = await get(`/api/v1/output/image/${encodeURIComponent(id)}`)
        .then((r) => r.blob())
        .catch(() => null);
      if (blob) images.set(id, URL.createObjectURL(blob));
    }
    looks?.images.forEach((url) => URL.revokeObjectURL(url));
    looks = layout ? { layout, theme, images } : null;
    if (!layout) status = `There is no published layout “${layoutId}”.`;
  }

  function show(snap: StateSnapshot, ws: WebSocket) {
    if (snapshot && live && snap.flash_seq > snapshot.flash_seq) {
      flashing = true;
      setTimeout(() => (flashing = false), 900);
    }
    snapshot = snap;
    live = wasLive = true;
    const revs = `${snap.theme_rev}:${snap.layout_rev}`;
    if (revs !== lastRevs) {
      lastRevs = revs;
      loadLooks().catch(() => ws.close());
    }
  }

  function connect() {
    const ws = new WebSocket(`ws://${location.host}/ws/v1/output`);
    let retryMs = 1000;
    let silence: ReturnType<typeof setTimeout> | undefined;
    // The app may have restarted with another show: ask for the looks again.
    lastRevs = "";

    const refuse = (why: string) => {
      status = why;
      retryMs = 10_000;
      ws.close();
    };
    ws.onmessage = (e) => {
      const msg = JSON.parse(e.data);
      if (msg.type === "auth_required") {
        if (pin) ws.send(JSON.stringify({ type: "authenticate", pin }));
        else refuse("This output needs a PIN. Add #pin= and the crew PIN to the address.");
      } else if (msg.type === "auth_failed") {
        refuse("Wrong PIN. Check the end of the address.");
      } else if (msg.type === undefined) {
        clearTimeout(silence);
        silence = setTimeout(() => {
          // A frozen countdown is worse than none.
          live = false;
          ws.close();
        }, SILENCE_MS);
        show(msg, ws);
      }
    };
    ws.onclose = () => {
      clearTimeout(silence);
      if (live || retryMs === 1000) status = "Connection lost. Reconnecting…";
      live = false;
      setTimeout(connect, retryMs);
    };
  }
  document.documentElement.style.background = transparent ? "transparent" : "#000";
  connect();
</script>

{#if live && looks && snapshot}
  <!-- Over a camera picture, blackout means "nothing", not a black frame, and
       a white flash would hit the audience instead of the speaker. -->
  {#if !(transparent && snapshot.blackout)}
    {#key looks}
      <Canvas
        layout={looks.layout}
        theme={looks.theme}
        {snapshot}
        {transparent}
        assetResolver={(id) => looks?.images.get(id) ?? ""}
      />
    {/key}
  {/if}
  {#if !transparent && snapshot.blackout}
    <div class="overlay blackout"></div>
  {/if}
  {#if !transparent && flashing}
    <div class="overlay flash"></div>
  {/if}
{:else if !(transparent && wasLive)}
  <!-- Setup trouble has to be readable, but once an overlay has been on air
       it goes blank rather than put a message on the stream. -->
  <div class="overlay status">{status}</div>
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
  .status {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 5vw;
    text-align: center;
    background: #000;
    color: #bbb;
    font: 600 3vw system-ui, sans-serif;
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
