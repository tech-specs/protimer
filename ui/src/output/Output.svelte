<script lang="ts">
  // The browser output, served by the LAN server at /output. It runs in OBS,
  // a TV or any other browser, so it must not touch the Tauri bridge (ipc.ts).
  //
  // /output?layout=builtin.overlay&transparent=1#pin=1234
  // The PIN sits after the # because browsers never send that part anywhere.
  import Canvas from "../lib/render/Canvas.svelte";
  import "../lib/render/overlays.css";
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
  let wasOnAir = $state(false);
  let status = $state("Connecting…");
  let flashing = $state(false);
  let lastRevs = "";

  async function get(path: string): Promise<Response> {
    const response = await fetch(path, { headers: pin ? { "X-HardOut-Pin": pin } : {} });
    if (!response.ok) throw new Error(`${path}: ${response.status}`);
    return response;
  }

  let loads = 0;

  async function loadLooks(): Promise<void> {
    const mine = ++loads;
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
    // A newer load may have finished while this one waited for a big logo.
    const stale = mine !== loads ? images : looks?.images;
    stale?.forEach((url) => URL.revokeObjectURL(url));
    if (mine !== loads) return;
    looks = layout ? { layout, theme, images } : null;
    if (layout) wasOnAir = true;
    else status = `There is no published layout “${layoutId}”.`;
  }

  function show(snap: StateSnapshot, onFailure: () => void) {
    if (snapshot && live && snap.flash_seq > snapshot.flash_seq) {
      flashing = true;
      setTimeout(() => (flashing = false), 900);
    }
    snapshot = snap;
    live = true;
    const revs = `${snap.theme_rev}:${snap.layout_rev}`;
    if (revs !== lastRevs) {
      lastRevs = revs;
      loadLooks().catch(onFailure);
    }
  }

  function connect() {
    const ws = new WebSocket(`ws://${location.host}/ws/v1/output`);
    let silence: ReturnType<typeof setTimeout> | undefined;
    let done = false;
    // The app may have restarted with another show: ask for the looks again.
    lastRevs = "";

    const retry = (why: string, afterMs: number) => {
      if (done) return;
      done = true;
      clearTimeout(silence);
      status = why;
      live = false;
      ws.close();
      setTimeout(connect, afterMs);
    };
    const lost = () => retry("Connection lost. Reconnecting…", 1000);
    const refused = (why: string) => retry(why, 10_000);
    // A dead network does not close the socket by itself, and a frozen
    // countdown is worse than none.
    const expectMore = () => {
      clearTimeout(silence);
      silence = setTimeout(lost, SILENCE_MS);
    };

    ws.onclose = lost;
    ws.onmessage = (e) => {
      if (done) return;
      expectMore();
      const msg = JSON.parse(e.data);
      if (msg.type === "auth_required") {
        if (pin) ws.send(JSON.stringify({ type: "authenticate", pin }));
        else refused("This output needs a PIN. Add #pin= and the crew PIN to the address.");
      } else if (msg.type === "auth_failed") {
        refused("Wrong PIN. Check the end of the address.");
      } else if (msg.type === undefined) {
        show(msg, lost);
      }
    };
    expectMore();
  }
  document.documentElement.style.background = transparent ? "transparent" : "#000";
  connect();
</script>

{#if live && looks && snapshot}
  <!-- Over a camera picture, blackout means "nothing", not a black frame, and
       a white flash would hit the audience instead of the speaker. -->
  {#if !(transparent && snapshot.blackout)}
    <!-- Drawn afresh for new looks, or a logo that once failed to load would
         stay missing. -->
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
{:else if !(transparent && wasOnAir)}
  <!-- Setup trouble has to be readable, but once an overlay has been on air
       it goes blank rather than put a message on the stream. -->
  <div class="overlay status">{status}</div>
{/if}

<style>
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
</style>
