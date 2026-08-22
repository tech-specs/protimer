<script lang="ts">
  import {
    closeOutput,
    dispatch,
    identifyOutputs,
    listMonitors,
    onDisplayHealth,
    onMonitorsChanged,
    openOutput,
    type OutputHealth,
  } from "../lib/ipc";
  import type { ConfigView, MonitorInfo } from "../lib/types";

  let { config }: { config: ConfigView } = $props();

  let monitors: MonitorInfo[] = $state([]);
  let chosenMonitor: Record<string, number | null> = $state({});
  let health: Record<string, OutputHealth> = $state({});

  const HEALTH_LABEL: Record<OutputHealth["status"], string> = {
    live: "LIVE",
    stale: "STALE",
    opening: "OPENING",
    closed: "CLOSED",
    monitor_disconnected: "MONITOR LOST",
  };

  async function refresh() {
    monitors = await listMonitors();
  }

  $effect(() => {
    refresh();
    const uns = [
      onMonitorsChanged(refresh),
      onDisplayHealth((entries) => {
        const next: Record<string, OutputHealth> = {};
        for (const h of entries) next[h.window_id] = h;
        health = next;
      }),
    ];
    return () => {
      uns.forEach((p) => p.then((u) => u()));
    };
  });

  function addOutput() {
    const n =
      Math.max(
        0,
        ...config.outputs.map((o) => Number(o.window_id.split("-")[1]) || 0),
      ) + 1;
    dispatch({
      type: "set_outputs",
      outputs: [
        ...config.outputs,
        { window_id: `display-${n}`, monitor: null, layout_id: "builtin.stage" },
      ],
    });
  }

  function removeOutput(windowId: string) {
    closeOutput(windowId);
    dispatch({
      type: "set_outputs",
      outputs: config.outputs.filter((o) => o.window_id !== windowId),
    });
  }
</script>

<div class="panel">
  <h2>Displays</h2>
  <div class="muted small">
    {monitors.length} monitor{monitors.length === 1 ? "" : "s"} detected
  </div>
  {#each config.outputs as output (output.window_id)}
    <div class="output">
      <div class="row head">
        <strong>{output.window_id}</strong>
        {#if health[output.window_id]}
          {@const h = health[output.window_id]}
          <span
            class="chip {h.status}"
            title={h.status === "monitor_disconnected"
              ? "Saved target monitor is not connected — output will not be moved automatically during Show Mode"
              : h.status === "stale"
                ? "Display stopped confirming frames"
                : undefined}>{HEALTH_LABEL[h.status]}</span
          >
        {/if}
        <span class="spacer"></span>
        <button
          onclick={() =>
            openOutput(output.window_id, chosenMonitor[output.window_id] ?? null)}
          >Open</button
        >
        <button onclick={() => closeOutput(output.window_id)}>Close</button>
        <button class="danger" onclick={() => removeOutput(output.window_id)}>✕</button>
      </div>
      <div class="row">
        <select
          value={output.layout_id}
          onchange={(e) =>
            dispatch({
              type: "assign_layout",
              window: output.window_id,
              layout_id: e.currentTarget.value,
            })}
        >
          {#each config.layouts as layout (layout.id)}
            <option value={layout.id}>{layout.name}</option>
          {/each}
        </select>
        <select
          onchange={(e) =>
            (chosenMonitor[output.window_id] =
              e.currentTarget.value === "" ? null : Number(e.currentTarget.value))}
        >
          <option value="">Auto monitor</option>
          {#each monitors as m (m.index)}
            <option value={m.index}>
              #{m.index + 1} {m.name ?? "Unknown"} {m.size[0]}×{m.size[1]}
              {m.is_primary ? "(primary)" : ""}
              {m.in_use_by ? `— ${m.in_use_by}` : ""}
            </option>
          {/each}
        </select>
      </div>
    </div>
  {/each}
  <div class="row">
    <button onclick={addOutput}>+ Add output</button>
    <button onclick={() => identifyOutputs()}>Identify</button>
  </div>
</div>

<style>
  .chip {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.06em;
    padding: 2px 6px;
    border-radius: 4px;
    margin-left: 8px;
    background: var(--bg-inset);
    color: var(--fg-muted);
  }
  .chip.live {
    background: color-mix(in srgb, var(--green) 25%, transparent);
    color: var(--green);
  }
  .chip.stale {
    background: color-mix(in srgb, var(--amber) 25%, transparent);
    color: var(--amber);
  }
  .chip.monitor_disconnected {
    background: var(--red);
    color: #fff;
  }
  .output {
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .head {
    justify-content: space-between;
  }
  .spacer {
    flex: 1;
  }
  .small {
    font-size: 12px;
  }
  select {
    max-width: 100%;
    flex: 1;
  }
</style>
