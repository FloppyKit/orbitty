<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, onDestroy } from "svelte";

  type Pending = {
    requestId: string;
    agentName: string;
    parentApp?: string | null;
    pid?: number | null;
    createdAt?: number;
    expiresAt?: number;
    currentCommander?: string | null;
  };

  let pending = $state<Pending | null>(null);
  let pendingCount = $state(0);
  let note = $state("");
  let busy = $state(false);
  let nowSecs = $state(Math.floor(Date.now() / 1000));
  let unlisten: (() => void) | undefined;
  let tick: ReturnType<typeof setInterval> | undefined;

  function parentLabel(p: Pending): string {
    const raw = (p.parentApp || "").trim();
    if (!raw) return "";
    const base = raw.split("/").filter(Boolean).pop() || raw;
    return base.replace(/\.app$/i, "");
  }

  function remainingLabel(expiresAt: number | undefined): string {
    const left = Math.max(0, (expiresAt ?? 0) - nowSecs);
    const m = Math.floor(left / 60);
    const s = left % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  function isExpired(p: Pending, now: number): boolean {
    return typeof p.expiresAt === "number" && p.expiresAt <= now;
  }

  function pickNewest(pendingList: Pending[], now: number): Pending | null {
    const valid = pendingList.filter((p) => !isExpired(p, now));
    if (!valid.length) return null;
    return valid.reduce((a, b) => ((b.createdAt ?? 0) >= (a.createdAt ?? 0) ? b : a));
  }

  async function refresh() {
    try {
      const v = await invoke<{ pending?: Pending[]; currentCommander?: string | null }>("seats_list");
      const now = Math.floor(Date.now() / 1000);
      nowSecs = now;
      const valid = (v?.pending ?? []).filter((p) => !isExpired(p, now));
      pendingCount = valid.length;
      const picked = pickNewest(v?.pending ?? [], now);
      if (picked) {
        note = "";
        pending = {
          ...picked,
          currentCommander: picked.currentCommander ?? v?.currentCommander ?? null,
        };
      } else {
        pending = null;
      }
    } catch {
      /* next event */
    }
  }

  async function decide(decision: "allow_commander" | "allow_crew" | "deny") {
    if (!pending) return;
    busy = true;
    note = "";
    try {
      await invoke("seats_pair_decide", { requestId: pending.requestId, decision });
      pending = null;
    } catch (e) {
      const raw = String(e);
      if (/unknown pair request|pair request expired|expired/i.test(raw)) {
        pending = null;
        note = "Pairing request timed out. Ask your agent to request again.";
      } else {
        note = raw;
      }
    }
    busy = false;
    await refresh();
  }

  $effect(() => {
    if (pending && isExpired(pending, nowSecs)) {
      pending = null;
    }
  });

  onMount(async () => {
    await refresh();
    tick = setInterval(() => {
      nowSecs = Math.floor(Date.now() / 1000);
    }, 1000);
    const u1 = await listen<Pending>("seat:pair-request", (e) => {
      note = "";
      nowSecs = Math.floor(Date.now() / 1000);
      pending = e.payload;
      void refresh();
    });
    const u2 = await listen("seat:changed", () => {
      void refresh();
    });
    unlisten = () => {
      u1();
      u2();
    };
  });
  onDestroy(() => {
    unlisten?.();
    if (tick) clearInterval(tick);
  });
</script>

{#if pending}
  <section class="pair-card" data-panel="pair-request">
    <div class="head-row">
      <p class="head">Allow {pending.agentName} as Commander to walk you through Orbitty</p>
      {#if pendingCount > 1}
        <span class="queue" data-pending-count>1 of {pendingCount} pending</span>
      {/if}
    </div>
    {#if parentLabel(pending)}
      <p class="help">Parent app: {parentLabel(pending)}</p>
    {/if}
    <p class="help timer" data-timer>{remainingLabel(pending.expiresAt)}</p>
    {#if pending.currentCommander && pending.currentCommander !== pending.agentName}
      <p class="help warn">Allowing as Commander will demote {pending.currentCommander} to Crew.</p>
    {/if}
    <div class="row">
      <button type="button" class="mini" disabled={busy} onclick={() => decide("allow_commander")}>Allow as Commander</button>
      <button type="button" class="mini ghost" disabled={busy} onclick={() => decide("allow_crew")}>Allow as Crew</button>
      <button type="button" class="mini ghost" disabled={busy} onclick={() => decide("deny")}>Not now</button>
    </div>
    {#if note}<p class="help">{note}</p>{/if}
  </section>
{:else if note}
  <section class="pair-card" data-panel="pair-request-note">
    <p class="help">{note}</p>
  </section>
{/if}

<style>
  .pair-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 8px 10px;
    padding: 12px;
    max-width: 28rem;
    border-radius: 12px;
    background: var(--bg-solid, #14161c);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #2a2e36);
  }
  .head-row { display: flex; gap: 8px; flex-wrap: wrap; align-items: baseline; }
  .head { margin: 0; font-weight: 700; font-size: 13px; }
  .queue { color: var(--dim, #8a8f98); font-size: 11px; }
  .help { margin: 0; color: var(--dim, #8a8f98); font-size: 12px; }
  .timer { font-variant-numeric: tabular-nums; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  button {
    background: color-mix(in srgb, var(--bg-solid, #14161c) 72%, #000);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
    padding: 4px 8px;
  }
</style>
