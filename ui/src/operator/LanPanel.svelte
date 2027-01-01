<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  interface LanStatus {
    running: boolean;
    http_port: number | null;
    osc_port: number | null;
    osc_bind: string | null;
    pin_required: boolean;
    autostart_approved: boolean;
    addresses: string[];
  }

  let status: LanStatus | null = $state(null);
  let httpPort = $state("4590");
  let oscEnabled = $state(false);
  let oscPort = $state("4591");
  let oscBind = $state("");
  let pin = $state("");
  let allowOpen = $state(false);
  let error = $state("");

  async function refresh() {
    status = await invoke<LanStatus>("lan_status");
    if (!oscBind && status?.addresses?.[0]) {
      oscBind = status.addresses[0];
    }
  }

  $effect(() => {
    refresh();
  });

  async function setAutostart(approved: boolean) {
    error = "";
    try {
      status = await invoke<LanStatus>("set_lan_autostart_approved", { approved });
    } catch (e) {
      error = String(e);
    }
  }

  async function toggle() {
    error = "";
    try {
      if (status?.running) {
        await invoke("stop_lan_server");
      } else {
        const trimmed = pin.trim();
        if (!allowOpen && !/^\d{6,16}$/.test(trimmed)) {
          error = "PIN must be at least 6 digits, or check Allow open access.";
          return;
        }
        if (oscEnabled && !oscBind.trim()) {
          error = "Choose an OSC bind address. OSC over UDP cannot carry a PIN.";
          return;
        }
        status = await invoke<LanStatus>("start_lan_server", {
          httpPort: Number(httpPort) || 4590,
          oscEnabled,
          oscPort: Number(oscPort) || 4591,
          oscBind: oscEnabled ? oscBind.trim() : null,
          // Disabled leftover PIN must not override the labelled allow-open choice.
          pin: allowOpen ? null : trimmed || null,
          allowOpen,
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
      {#if status.osc_port}
        · OSC {status.osc_bind}:{status.osc_port}
      {/if}
      {#if status.pin_required}· PIN required{/if}
    </div>
    {#if !status.pin_required}
      <div class="banner">
        Open access — anyone on this network has full show control. The PIN is
        not encryption: traffic is plain HTTP, so the venue network must be
        closed.
      </div>
    {/if}
    {#if status.osc_port}
      <div class="warn small">
        OSC is unauthenticated UDP and cannot carry a PIN. Rely on a closed
        venue network.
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
    {#if oscEnabled}
      <div class="row">
        <span class="muted">OSC bind</span>
        <input class="bind" bind:value={oscBind} placeholder="interface IP" />
      </div>
      <div class="warn small">
        OSC over UDP cannot carry a PIN. Bind one interface only.
      </div>
    {/if}
    <div class="row">
      <span class="muted">PIN</span>
      <input
        class="pin"
        bind:value={pin}
        placeholder="6+ digits"
        maxlength="16"
        inputmode="numeric"
        disabled={allowOpen}
      />
      <span class="spacer"></span>
      <button class="primary" onclick={toggle}>Start server</button>
    </div>
    <label class="row">
      <input type="checkbox" bind:checked={allowOpen} />
      Allow open access (no PIN — anyone on the show network has full control)
    </label>
    <label class="row">
      <input
        type="checkbox"
        checked={status?.autostart_approved ?? false}
        onchange={(e) => setAutostart(e.currentTarget.checked)}
      />
      Allow HARDOUT_LAN_PORT to start the server at launch
    </label>
    <div class="muted small">
      Browser remote + Companion/Stream Deck control on your closed show
      network. Off by default; nothing leaves this machine until started. The
      PIN is not encryption — HTTP is plaintext, so the venue network must be
      closed.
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
  .pin {
    width: 110px;
  }
  .bind {
    width: 140px;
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
  .banner {
    color: var(--red);
    font-size: 12px;
    font-weight: 600;
  }
  .warn {
    color: var(--amber);
  }
</style>
