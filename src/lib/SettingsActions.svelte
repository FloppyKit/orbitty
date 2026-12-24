<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, onDestroy } from "svelte";

  type ComboStatus = "ok" | "conflict" | null;

  interface ActionRow {
    id: string;
    name: string;
    command: string;
    cwd?: string | null;
    combo?: string | null;
    status?: ComboStatus;
  }

  interface RunResult {
    ok: boolean;
    code?: number | null;
    stdout?: string;
    stderr?: string;
  }

  let rows = $state<ActionRow[]>([]);
  let name = $state("");
  let command = $state("");
  let cwd = $state("");
  let combo = $state("");
  let editingId = $state<string | null>(null);
  let note = $state("");
  let err = $state("");
  let runningId = $state<string | null>(null);
  let output = $state("");

  async function load() {
    try {
      rows = (await invoke<ActionRow[]>("list_actions")) ?? [];
    } catch (e) {
      err = String(e);
    }
  }

  function resetForm() {
    name = "";
    command = "";
    cwd = "";
    combo = "";
    editingId = null;
  }

  async function save() {
    err = "";
    note = "";
    try {
      const payload = {
        name: name.trim(),
        command: command.trim(),
        cwd: cwd.trim() || null,
        combo: combo.trim() || null,
      };
      if (editingId) {
        await invoke("update_user_action", { id: editingId, ...payload });
        note = "Updated.";
      } else {
        await invoke("add_user_action", payload);
        note = "Saved.";
      }
      resetForm();
      await load();
    } catch (e) {
      err = String(e);
    }
  }

  function edit(row: ActionRow) {
    editingId = row.id;
    name = row.name;
    command = row.command;
    cwd = row.cwd ?? "";
    combo = row.combo ?? "";
    err = "";
    note = "";
  }

  async function remove(row: ActionRow) {
    err = "";
    note = "";
    try {
      await invoke("delete_user_action", { id: row.id });
      if (editingId === row.id) resetForm();
      note = "Deleted.";
      await load();
    } catch (e) {
      err = String(e);
    }
  }

  async function run(row: ActionRow) {
    if (runningId) return;
    runningId = row.id;
    output = "";
    err = "";
    try {
      const r = await invoke<RunResult>("run_action", {
        command: row.command,
        cwd: row.cwd ?? null,
      });
      const bits = [
        r.ok ? "ok" : `exit ${r.code ?? "?"}`,
        r.stdout?.trim(),
        r.stderr?.trim(),
      ].filter(Boolean);
      output = bits.join("\n");
    } catch (e) {
      err = String(e);
    }
    runningId = null;
  }

  let unlisten: (() => void) | undefined;
  onMount(async () => {
    await load();
    unlisten = await listen("state:changed", () => {
      load();
    });
  });
  onDestroy(() => unlisten?.());
</script>

<section class="actions">
  <p class="help trust">
    Actions you create here are yours. Companion can only propose a new Action as a Needed confirm card for you to approve.
  </p>

  <p class="group">Saved Actions</p>
  {#if rows.length === 0}
    <p class="help">None yet.</p>
  {/if}
  {#each rows as row (row.id)}
    <div class="row">
      <div class="meta">
        <strong>{row.name}</strong>
        <code>{row.command}</code>
        {#if row.cwd}<span class="help">cwd {row.cwd}</span>{/if}
        {#if row.combo}
          <span class="combo">
            {row.combo}
            {#if row.status}
              <span class="badge" class:conflict={row.status === "conflict"}>{row.status}</span>
            {/if}
          </span>
        {/if}
      </div>
      <div class="btns">
        <button type="button" class="mini" disabled={runningId === row.id} onclick={() => run(row)}>Run</button>
        <button type="button" class="mini" onclick={() => edit(row)}>Edit</button>
        <button type="button" class="mini ghost" onclick={() => remove(row)}>Delete</button>
      </div>
    </div>
  {/each}

  <p class="group">{editingId ? "Edit Action" : "New Action"}</p>
  <label>
    <span class="help">Name</span>
    <input bind:value={name} placeholder="hello" />
  </label>
  <label>
    <span class="help">Shell command</span>
    <input bind:value={command} placeholder="echo hi from orbitty" />
  </label>
  <label>
    <span class="help">Working folder (optional)</span>
    <input bind:value={cwd} placeholder="~/orbitty" />
  </label>
  <label>
    <span class="help">Global shortcut (optional) — e.g. cmd+alt+m</span>
    <input bind:value={combo} placeholder="cmd+alt+m" />
  </label>
  <div class="btns">
    <button type="button" class="mini" disabled={!name.trim() || !command.trim()} onclick={save}>
      {editingId ? "Save" : "Add"}
    </button>
    {#if editingId}
      <button type="button" class="mini ghost" onclick={resetForm}>Cancel</button>
    {/if}
  </div>
  {#if note}<p class="help">{note}</p>{/if}
  {#if err}<p class="help err">{err}</p>{/if}
  {#if output}<pre class="out">{output}</pre>{/if}
</section>

<style>
  .actions {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 4px 24px;
    color: var(--ink);
  }
  .group {
    margin: 8px 0 0;
    font-weight: 600;
    font-size: 0.78rem;
  }
  .help {
    margin: 0;
    color: var(--dim);
    font-size: 0.72rem;
    line-height: 1.45;
  }
  .trust { max-width: 36rem; }
  .err { color: var(--accent); }
  .row {
    display: flex;
    gap: 8px;
    justify-content: space-between;
    align-items: flex-start;
    flex-wrap: wrap;
    padding: 8px 0;
    border-bottom: 1px solid var(--edge);
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 12rem;
    flex: 1;
  }
  code {
    font-size: 0.72rem;
    color: var(--dim);
  }
  .combo {
    display: flex;
    gap: 6px;
    align-items: center;
    font-size: 0.72rem;
  }
  .badge {
    border: 1px solid var(--edge);
    border-radius: 6px;
    padding: 0 6px;
    font-size: 0.64rem;
    text-transform: lowercase;
  }
  .badge.conflict { color: var(--accent); }
  .btns { display: flex; gap: 6px; flex-wrap: wrap; }
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  input, button, pre {
    background: color-mix(in srgb, var(--bg-solid, var(--bg)) 72%, #000);
    color: var(--ink);
    border: 1px solid var(--edge);
    border-radius: 6px;
  }
  input { padding: 4px 8px; }
  button { padding: 4px 8px; cursor: pointer; }
  button:disabled { opacity: 0.45; }
  .out {
    margin: 0;
    padding: 8px;
    white-space: pre-wrap;
    font-size: 0.72rem;
  }
</style>
