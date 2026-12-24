<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, onDestroy } from "svelte";
  import ConnectCommanderCard from "./ConnectCommanderCard.svelte";
  import PairRequestCard from "./PairRequestCard.svelte";

  type Seat = {
    seatId: string;
    agentName: string;
    role: "commander" | "crew" | string;
    boundParentApp?: string | null;
    elevatedAccess?: boolean;
    lastSeenAt?: number;
    ledState?: string | null;
    ledLine?: string | null;
    mismatchAlert?: {
      expectedParentApp: string;
      actualParentApp: string;
      pid: number;
      at: number;
    } | null;
  };

  let seats = $state<Seat[]>([]);
  let sortedSeats = $derived(
    [...seats].sort((a, b) => {
      const aCmd = a.role === "commander" ? 0 : 1;
      const bCmd = b.role === "commander" ? 0 : 1;
      if (aCmd !== bCmd) return aCmd - bCmd;
      const seen = (b.lastSeenAt ?? 0) - (a.lastSeenAt ?? 0);
      if (seen !== 0) return seen;
      return (a.agentName || "").localeCompare(b.agentName || "");
    }),
  );
  let note = $state("");
  let unlisten: (() => void) | undefined;
  let excludedApps = $state<string[]>([]);
  let titlePatterns = $state<string[]>([]);
  let appDraft = $state("");
  let titleDraft = $state("");

  async function load() {
    try {
      const v = await invoke<{ seats?: Seat[] }>("seats_list");
      seats = v?.seats ?? [];
    } catch (e) {
      note = String(e);
    }
    try {
      const p = await invoke<{ excludedApps?: string[]; redactTitlePatterns?: string[] }>(
        "privacy_settings_get",
      );
      excludedApps = p?.excludedApps ?? [];
      titlePatterns = p?.redactTitlePatterns ?? [];
    } catch (e) {
      note = String(e);
    }
  }

  async function savePrivacy(nextApps: string[], nextTitles: string[]) {
    note = "";
    try {
      const p = await invoke<{ excludedApps?: string[]; redactTitlePatterns?: string[] }>(
        "privacy_settings_set",
        { excludedApps: nextApps, redactTitlePatterns: nextTitles },
      );
      excludedApps = p?.excludedApps ?? nextApps;
      titlePatterns = p?.redactTitlePatterns ?? nextTitles;
    } catch (e) {
      note = String(e);
    }
  }

  function addApp() {
    const v = appDraft.trim();
    if (!v) return;
    appDraft = "";
    if (excludedApps.some((a) => a.toLowerCase() === v.toLowerCase())) return;
    void savePrivacy([...excludedApps, v], titlePatterns);
  }

  function addTitle() {
    const v = titleDraft.trim();
    if (!v) return;
    titleDraft = "";
    if (titlePatterns.some((a) => a.toLowerCase() === v.toLowerCase())) return;
    void savePrivacy(excludedApps, [...titlePatterns, v]);
  }

  async function setRole(seat: Seat, role: string) {
    note = "";
    try {
      await invoke("seats_set_role", { seatId: seat.seatId, role });
      await load();
    } catch (e) {
      note = String(e);
    }
  }

  async function setElevated(seat: Seat, elevated: boolean) {
    note = "";
    try {
      await invoke("seats_set_elevated", { seatId: seat.seatId, elevated });
      await load();
    } catch (e) {
      note = String(e);
    }
  }

  async function revoke(seat: Seat) {
    note = "";
    try {
      await invoke("seats_revoke", { seatId: seat.seatId });
      await load();
    } catch (e) {
      note = String(e);
    }
  }

  async function trust(seat: Seat) {
    note = "";
    try {
      await invoke("seats_trust_mismatch", { seatId: seat.seatId });
      await load();
    } catch (e) {
      note = String(e);
    }
  }

  function seen(s: Seat): string {
    if (!s.lastSeenAt) return "never";
    const d = new Date(s.lastSeenAt * 1000);
    return Number.isNaN(d.getTime()) ? "—" : d.toLocaleString();
  }

  onMount(async () => {
    await load();
    const u1 = await listen("seat:changed", () => void load());
    const u2 = await listen("seat:connected", () => void load());
    const u3 = await listen("seat:parent-mismatch", () => void load());
    unlisten = () => {
      u1();
      u2();
      u3();
    };
  });
  onDestroy(() => unlisten?.());
</script>

<section class="agents">
  <h2>Connected Agents</h2>
  <p class="help">One Commander. Any number of Crew. Hash-only seat tokens — the secret is shown once when you copy JSON. Use 1-click Connect on a detected Mac agent app, or Copy setup prompt / Copy JSON for any other MCP client.</p>
  <PairRequestCard />
  <ConnectCommanderCard />
  {#each sortedSeats as seat (seat.seatId)}
    <article class="seat" class:commander={seat.role === "commander"}>
      <div class="row">
        <strong>{seat.agentName}</strong>
        <span class="badge">{seat.role}</span>
        {#if seat.ledState}<span class="pill">{seat.ledState}</span>{/if}
      </div>
      <p class="help">
        Bound: {seat.boundParentApp || "unbound"} · Last seen: {seen(seat)}
        {#if seat.ledLine} · {seat.ledLine}{/if}
      </p>
      {#if seat.mismatchAlert}
        <p class="warn">
          Parent-app mismatch: expected {seat.mismatchAlert.expectedParentApp}, saw {seat.mismatchAlert.actualParentApp}.
        </p>
        <div class="row">
          <button type="button" class="mini" onclick={() => trust(seat)}>Trust this app</button>
          <button type="button" class="mini ghost" onclick={() => revoke(seat)}>Revoke seat</button>
        </div>
      {/if}
      <div class="row">
        {#if seat.role === "commander"}
          <label class="help">
            <input type="checkbox" checked={!!seat.elevatedAccess} onchange={(e) => setElevated(seat, e.currentTarget.checked)} />
            Higher Access (shell Actions, runnable card links, agent harness launches, rule writes, deletes, and closing windows — off stays behind Needed)
          </label>
        {:else}
          <button type="button" class="mini" onclick={() => setRole(seat, "commander")}>Make Commander</button>
        {/if}
        <button type="button" class="mini ghost" onclick={() => revoke(seat)}>Revoke</button>
      </div>
    </article>
  {/each}
  {#if note}<p class="help">{note}</p>{/if}
  <article class="seat privacy">
    <h3>Crew Privacy</h3>
    <p class="help">Hide apps and redact window titles from Crew. Commander and the rail stay unchanged. Password managers are already hidden.</p>
    <p class="help">Excluded apps</p>
    <div class="row">
      <input type="text" bind:value={appDraft} placeholder="App name or bundle id" onkeydown={(e) => { if (e.key === "Enter") addApp(); }} />
      <button type="button" class="mini" onclick={addApp}>Add</button>
    </div>
    {#each excludedApps as app (app)}
      <div class="row">
        <span class="pill">{app}</span>
        <button type="button" class="mini ghost" onclick={() => void savePrivacy(excludedApps.filter((a) => a !== app), titlePatterns)}>Remove</button>
      </div>
    {/each}
    <p class="help">Redacted title keywords</p>
    <div class="row">
      <input type="text" bind:value={titleDraft} placeholder="Keyword" onkeydown={(e) => { if (e.key === "Enter") addTitle(); }} />
      <button type="button" class="mini" onclick={addTitle}>Add</button>
    </div>
    {#each titlePatterns as kw (kw)}
      <div class="row">
        <span class="pill">{kw}</span>
        <button type="button" class="mini ghost" onclick={() => void savePrivacy(excludedApps, titlePatterns.filter((a) => a !== kw))}>Remove</button>
      </div>
    {/each}
  </article>
</section>

<style>
  .agents { display: flex; flex-direction: column; gap: 10px; color: var(--ink, #f4f5f7); }
  h2, h3 { margin: 0; font-size: 14px; }
  h3 { font-size: 13px; }
  input[type="text"] {
    padding: 4px 8px;
    flex: 1;
    min-width: 120px;
    background: color-mix(in srgb, var(--bg-solid, #14161c) 72%, #000);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
  }
  input[type="checkbox"] { flex: 0 0 auto; min-width: 0; width: auto; }
  .help { margin: 0; color: var(--dim, #8a8f98); font-size: 12px; }
  .warn { margin: 0; color: var(--accent, #6ea8ff); font-size: 12px; }
  .seat {
    padding: 10px;
    border-radius: 10px;
    border: 1px solid var(--edge, #2a2e36);
    background: var(--bg-solid, #14161c);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .badge, .pill {
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
    padding: 0 6px;
    font-size: 11px;
  }
  .commander .badge { border-color: var(--accent, #6ea8ff); color: var(--accent, #6ea8ff); }
  button {
    background: color-mix(in srgb, var(--bg-solid, #14161c) 72%, #000);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
    padding: 4px 8px;
  }
</style>
