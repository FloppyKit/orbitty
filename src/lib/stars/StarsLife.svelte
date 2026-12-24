<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";
  import {
    calendarEmptyCopy,
    calendarNeedsConnect,
    emptyBrain,
    formatMirrorSummary,
    formatSyncedCalendars,
    groupEventsByDay,
    prepPrompt,
    sortVips,
    vipStatus,
    type CalEvent,
    type CalInfo,
    type PromiseRow,
    type Vip,
  } from "../kitchenTableModel";

  let {
    seasonDraft,
    onPrep,
  }: {
    seasonDraft: string;
    onPrep: (text: string) => void;
  } = $props();

  let snap = $state(emptyBrain());
  let vipName = $state("");
  let vipDays = $state("14");
  let vipError = $state("");
  let promiseText = $state("");
  let promiseError = $state("");
  let busy = $state(false);

  async function load() {
    try {
      const next = await invoke<typeof snap>("brain_snapshot");
      snap = { ...emptyBrain(), ...next };
    } catch {
      /* next brain:changed */
    }
  }

  let unlisten: (() => void) | null = null;
  onMount(() => {
    void load();
    listen("brain:changed", load).then((u) => {
      unlisten = u;
    });
  });
  onDestroy(() => {
    unlisten?.();
  });

  const vips = $derived(sortVips((snap.runway?.vips ?? []) as Vip[], Date.now() / 1000));
  const promises = $derived((snap.runway?.promises ?? []) as PromiseRow[]);
  const calStatus = $derived(String(snap.calendar?.status ?? "unavailable"));
  const calCount = $derived(Number(snap.calendar?.calendarCount ?? 0));
  const calendars = $derived((snap.calendar?.calendars ?? []) as CalInfo[]);
  const syncedCalendars = $derived(formatSyncedCalendars(calendars));
  const days = $derived(groupEventsByDay((snap.calendar?.events ?? []) as CalEvent[]));
  const eventCount = $derived((snap.calendar?.events ?? []).length);
  const mirrorLines = $derived(formatMirrorSummary(snap.mirrorVsDrift, snap.stars));
  const showPrepHint = $derived(eventCount === 0 && vips.length === 0 && promises.length === 0);

  async function connectCal() {
    busy = true;
    try {
      await invoke("brain_calendar_request");
      await load();
    } finally {
      busy = false;
    }
  }

  async function refreshCal() {
    busy = true;
    try {
      await invoke("brain_calendar_refresh");
      await load();
    } finally {
      busy = false;
    }
  }

  async function touchVip(id: string) {
    await invoke("brain_vip_touch", { id });
    await load();
  }
  async function laterVip(id: string) {
    await invoke("brain_cue_dismiss", { category: "vip" });
    void id;
    await load();
  }
  async function rmVip(id: string) {
    await invoke("brain_vip_rm", { id });
    await load();
  }
  async function addVip() {
    const name = vipName.trim();
    if (!name) return;
    vipError = "";
    const cadenceDays = Math.max(1, Number(vipDays) || 14);
    try {
      await invoke("brain_vip_upsert", { name, cadenceDays });
      vipName = "";
      await load();
    } catch (e) {
      vipError = String(e);
    }
  }
  async function addPromise() {
    const text = promiseText.trim();
    if (!text) return;
    promiseError = "";
    try {
      await invoke("brain_promise_add", { text });
      promiseText = "";
      await load();
    } catch (e) {
      promiseError = String(e);
    }
  }
  async function donePromise(id: string) {
    await invoke("brain_promise_done", { id });
    await load();
  }
</script>

<section class="life" aria-label="Calendar, VIPs, and promises">
  <div class="block">
    <span class="lbl">Calendar (next 7 days)</span>
    <p class="muted">Read-only peek at macOS Calendar (includes Google accounts synced in System Settings → Internet Accounts).</p>
    {#if calendarNeedsConnect(calStatus)}
      <button class="mini" type="button" data-focus-zone="life" data-focus-item onclick={connectCal} disabled={busy}>Connect Calendar (read-only)</button>
    {:else if calStatus !== "authorized"}
      <p class="muted">Calendar {calStatus}.</p>
    {:else}
      <button class="mini" type="button" data-focus-zone="life" data-focus-item onclick={refreshCal} disabled={busy}>Refresh</button>
      {#if syncedCalendars}
        <p class="muted">Synced: {syncedCalendars}</p>
      {/if}
      {#if days.length === 0}
        <p class="muted">{calendarEmptyCopy(calCount, eventCount)}</p>
      {:else}
        {#each days as g}
          <p class="day">{g.day}</p>
          {#each g.events as ev}
            <div class="row">
              <span>{ev.title}</span>
              <button
                class="mini ghost"
                type="button"
                data-focus-zone="life"
                data-focus-item
                onclick={() => onPrep(prepPrompt({ kind: "calendar", title: ev.title }, seasonDraft))}
                >Prep</button
              >
            </div>
          {/each}
        {/each}
      {/if}
    {/if}
  </div>

  <div class="block">
    <span class="lbl">VIP check-ins</span>
    <p class="muted">People you don't want to go dark on, plus target days between check-ins.</p>
    {#if vips.length === 0}
      <p class="muted">No VIPs yet.</p>
    {/if}
    {#each vips as v}
      <div class="row">
        <span>
          {v.name}
          {#if vipStatus(v, Date.now() / 1000) !== "ok"}
            <em class="pill">{vipStatus(v, Date.now() / 1000)}</em>
          {/if}
        </span>
        <span class="acts">
          <button class="mini" type="button" data-focus-zone="life" data-focus-item onclick={() => touchVip(v.id)}>Checked in</button>
          <button class="mini ghost" type="button" data-focus-zone="life" data-focus-item onclick={() => laterVip(v.id)}>Later</button>
          <button
            class="mini ghost"
            type="button"
            data-focus-zone="life"
            data-focus-item
            onclick={() => onPrep(prepPrompt({ kind: "vip", title: v.name, detail: v.note ?? undefined }, seasonDraft))}
            >Prep</button
          >
          <button class="mini ghost" type="button" data-focus-zone="life" data-focus-item onclick={() => rmVip(v.id)}>Remove</button>
        </span>
      </div>
    {/each}
    <form class="row" onsubmit={(e) => { e.preventDefault(); void addVip(); }}>
      <input bind:value={vipName} placeholder="Name (e.g. Mom)" aria-label="VIP name" data-focus-zone="life" data-focus-item />
      <span class="days-hint">
        <input class="days" bind:value={vipDays} aria-label="Cadence days" data-focus-zone="life" data-focus-item />
        <span class="muted">days</span>
      </span>
      <button class="mini" type="submit" data-focus-zone="life" data-focus-item>Add</button>
    </form>
    {#if vipError}
      <p class="err">{vipError}</p>
    {/if}
  </div>

  <div class="block">
    <span class="lbl">Soft promises</span>
    <p class="muted">Light commitments that don't belong on a Kanban board.</p>
    {#if promises.length === 0}
      <p class="muted">None open.</p>
    {/if}
    {#each promises as p}
      <div class="row">
        <span>{p.text}</span>
        <span class="acts">
          <button class="mini" type="button" data-focus-zone="life" data-focus-item onclick={() => donePromise(p.id)}>Done</button>
          <button
            class="mini ghost"
            type="button"
            data-focus-zone="life"
            data-focus-item
            onclick={() => onPrep(prepPrompt({ kind: "promise", title: p.text }, seasonDraft))}
            >Prep</button
          >
        </span>
      </div>
    {/each}
    <form class="row" onsubmit={(e) => { e.preventDefault(); void addPromise(); }}>
      <input bind:value={promiseText} placeholder="e.g. Send Alex the outline Friday" aria-label="Promise text" data-focus-zone="life" data-focus-item />
      <button class="mini" type="submit" data-focus-zone="life" data-focus-item>Add</button>
    </form>
    {#if promiseError}
      <p class="err">{promiseError}</p>
    {/if}
  </div>

  {#if showPrepHint}
    <p class="muted">Once you have a calendar event, VIP, or promise, click Prep next to it to draft a quick note in Companion.</p>
  {/if}

  <div class="block">
    <span class="lbl">Weekly Mirror-vs-Drift</span>
    {#each mirrorLines as line}
      <p class="muted">{line}</p>
    {/each}
    {#if mirrorLines.length === 0}
      <p class="muted">Quiet week.</p>
    {/if}
  </div>
</section>

<style>
  .life {
    display: flex;
    flex-direction: column;
    flex: 0 0 auto;
    min-width: 0;
    gap: 10px;
    color: var(--ink);
    border-top: 1px solid var(--edge);
    padding-top: 10px;
    margin-top: 4px;
  }
  form.row {
    margin: 0;
  }
  .err {
    margin: 0;
    font-size: 0.72rem;
    color: var(--mark);
  }
  .muted {
    margin: 0;
    font-size: 0.72rem;
    color: var(--dim);
  }
  .lbl {
    display: block;
    font-size: 0.68rem;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--dim);
    margin-bottom: 4px;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  input {
    width: 100%;
    box-sizing: border-box;
    font: inherit;
    color: var(--ink);
    background: var(--panel-fill, var(--panel));
    border: 1px solid var(--edge);
    border-radius: 8px;
    padding: 6px 8px;
  }
  .days {
    width: 3.2rem;
    flex: none;
  }
  .days-hint {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px 8px;
    min-width: 0;
    font-size: 0.82rem;
  }
  .row span:first-child {
    min-width: 0;
    overflow-wrap: anywhere;
    flex: 1 1 120px;
  }
  form.row input:not(.days) {
    flex: 1 1 140px;
    min-width: 0;
    width: auto;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    flex: 0 1 auto;
  }
  .mini {
    font: inherit;
    font-size: 0.72rem;
    padding: 3px 8px;
    border-radius: 8px;
    border: 1px solid var(--edge);
    background: var(--panel-fill, var(--panel));
    color: var(--ink);
    cursor: pointer;
  }
  .mini.ghost {
    opacity: 0.85;
  }
  .pill {
    font-style: normal;
    font-size: 0.62rem;
    letter-spacing: 0.03em;
    color: var(--mark);
    margin-left: 6px;
  }
  .day {
    margin: 4px 0 0;
    font-size: 0.68rem;
    color: var(--dim);
  }
</style>
