<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  interface LanStatus {
    running: boolean;
    http_port: number | null;
    osc_port: number | null;
    pin_required: boolean;
    addresses: string[];
  }

  let status: LanStatus | null = $state(null);
  let httpPort = $state("4590");
  let oscEnabled = $state(false);
  let oscPort = $state("4591");
  let pin = $state("");
  let error = $state("");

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
          httpPort: Number(httpPort) || 4590,
          oscEnabled,
          oscPort: Number(oscPort) || 4591,
          pin: pin.trim() || null,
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
      {/each}
      {#if status.addresses.length === 0}
        <div class="muted">No LAN addresses detected</div>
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
