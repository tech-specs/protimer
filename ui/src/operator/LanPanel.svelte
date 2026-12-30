<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import type { Layout } from "../lib/types";

  let { layouts }: { layouts: Layout[] } = $props();

  interface LanStatus {
    running: boolean;
    http_port: number | null;
    osc_port: number | null;
    pin_required: boolean;
    lead_pin_set: boolean;
    crew_pin_set: boolean;
    addresses: string[];
  }

  let status: LanStatus | null = $state(null);
  let httpPort = $state("4590");
  let oscEnabled = $state(false);
  let oscPort = $state("4591");
  let pin = $state("");
  let leadPin = $state("");
  let crewPin = $state("");
  let error = $state("");
  let outputLayout = $state("builtin.overlay");
  let outputTransparent = $state(true);

  /** Address of a browser output, with the PIN left for a person to fill in. */
  const outputPath = $derived.by(
    () =>
      `/output?layout=${encodeURIComponent(outputLayout)}` +
      (outputTransparent ? "&transparent=1" : "") +
      (status?.pin_required ? "#pin=PIN" : ""),
  );

  async function refresh() {
    status = await invoke<LanStatus>("lan_status");
  }

  $effect(() => {
    refresh();
  });

  async function toggle() {
    error = "";
    try {
      if (status?.running) {
        await invoke("stop_lan_server");
      } else {
        status = await invoke<LanStatus>("start_lan_server", {
          config: {
            http_port: Number(httpPort) || 4590,
            osc_port: oscEnabled ? Number(oscPort) || 4591 : null,
            pin: pin.trim() || null,
            // Without a control PIN these two fields are disabled.
            lead_pin: (pin.trim() && leadPin.trim()) || null,
            crew_pin: (pin.trim() && crewPin.trim()) || null,
          },
        });
        return;
      }
    } catch (e) {
      error = String(e);
    }
    await refresh();
  }
</script>

<div class="panel">
  <h2>LAN Remote · OSC</h2>
  {#if status?.running}
    <div class="live">
      <span class="dot"></span> Serving on port {status.http_port}
      {#if status.osc_port}· OSC {status.osc_port}{/if}
      {#if status.pin_required}· PIN required{/if}
    </div>
    {#if status.osc_port}
      <div class="muted small">
        ⚠ OSC has no authentication (UDP) — rely on network isolation.
      </div>
    {/if}
    <div class="addrs mono">
      {#each status.addresses as addr (addr)}
        <div>http://{addr}:{status.http_port}/</div>
        <div>http://{addr}:{status.http_port}/crew</div>
      {/each}
      {#if status.addresses.length === 0}
        <div class="muted">No LAN addresses detected</div>
      {/if}
    </div>
    <div class="muted small">
      The /crew page is view only: the rundown with live start times.
      {#if status.crew_pin_set}
        Give your crew the crew PIN, not the control PIN.
      {:else if status.pin_required}
        It needs the control PIN, which can also run the show. To share it
        safely, restart the server with a crew PIN.
      {/if}
      {#if status.lead_pin_set}
        A show lead opens the same page, presses <em>Show lead</em> at the
        bottom and enters the lead PIN to pick a way to get back on time.
      {/if}
    </div>
    <div class="row">
      <span class="muted">Browser output</span>
      <select bind:value={outputLayout} aria-label="Layout for the browser output">
        {#each layouts as layout (layout.id)}
          <option value={layout.id}>{layout.name}</option>
        {/each}
      </select>
      <label class="row">
        <input type="checkbox" bind:checked={outputTransparent} /> Transparent
      </label>
    </div>
    {#if status.addresses[0]}
      <div class="addrs mono">http://{status.addresses[0]}:{status.http_port}{outputPath}</div>
    {/if}
    <div class="muted small">
      View only, for an OBS browser source, a TV or a laptop.
      {#if status.pin_required}
        Replace the word PIN at the end with your
        {status.crew_pin_set ? "crew" : "control"} PIN.
      {/if}
    </div>
    <div class="row">
      <button class="danger" onclick={toggle}>Stop server</button>
    </div>
  {:else}
    <div class="row">
      <span class="muted">HTTP</span>
      <input class="port" bind:value={httpPort} />
      <label class="row">
        <input type="checkbox" bind:checked={oscEnabled} /> OSC
      </label>
      <input class="port" bind:value={oscPort} disabled={!oscEnabled} />
    </div>
    <div class="row">
      <span class="muted">PIN</span>
      <input class="port" bind:value={pin} placeholder="none" maxlength="8" />
      <label
        class="row"
        title="Opens the crew page with ways to get back on time. No other control"
      >
        <span class="muted">Lead PIN</span>
        <input
          class="port"
          bind:value={leadPin}
          placeholder="none"
          maxlength="8"
          disabled={!pin.trim()}
        />
      </label>
      <label class="row" title="Opens the view-only crew page and browser output, nothing else">
        <span class="muted">Crew PIN</span>
        <input
          class="port"
          bind:value={crewPin}
          placeholder="none"
          maxlength="8"
          disabled={!pin.trim()}
        />
      </label>
      <span class="spacer"></span>
      <button class="primary" onclick={toggle}>Start server</button>
    </div>
    <div class="muted small">
      Browser remote + Companion/Stream Deck control on your closed show
      network. Off by default; nothing leaves this machine until started.
    </div>
  {/if}
  {#if error}
    <div class="error">{error}</div>
  {/if}
</div>

<style>
  .live {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--green);
    font-weight: 600;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--green);
    box-shadow: 0 0 6px var(--green);
  }
  .addrs {
    font-size: 13px;
    color: var(--accent);
    user-select: text;
    overflow-wrap: anywhere;
  }
  .port {
    width: 64px;
  }
  .spacer {
    flex: 1;
  }
  .small {
    font-size: 11px;
  }
  .error {
    color: var(--red);
    font-size: 12px;
  }
</style>
