<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, onDestroy } from "svelte";

  type Seat = {
    seatId: string;
    agentName: string;
    role: string;
    boundParentApp?: string | null;
  };

  type ConnectTarget = {
    id: string;
    label: string;
    installed: boolean;
    configured: boolean;
    matchesCurrentPath: boolean;
    kind: string;
    cliCommand?: string | null;
  };

  let mcpPath = $state("");
  let connected = $state<Seat | null>(null);
  let targets = $state<ConnectTarget[]>([]);
  let restartHint = $state("");
  let note = $state("");
  let confirmJsonMint = $state(false);
  let confirmConnectId = $state("");
  let unlisten: (() => void) | undefined;

  const handshake = $derived(
    connected
      ? `Connected: ${connected.agentName} (Commander)`
      : "Waiting for your Commander to connect",
  );

  async function load() {
    try {
      const v = await invoke<{ seats?: Seat[]; mcpPath?: string | null }>("seats_list");
      mcpPath = v?.mcpPath || mcpPath;
      connected = (v?.seats ?? []).find((s) => s.role === "commander") ?? null;
    } catch (e) {
      note = String(e);
    }
    try {
      const d = await invoke<{ mcpPath?: string; targets?: ConnectTarget[] }>("seats_connect_detect");
      if (d?.mcpPath) mcpPath = d.mcpPath;
      targets = (d?.targets ?? []).filter((t) => t.installed);
    } catch {
      /* detect is best-effort; copy buttons still work */
    }
  }

  function connectLabel(t: ConnectTarget): string {
    if (!t.installed) return `Connect ${t.label}`;
    if (t.configured && t.matchesCurrentPath) return `Configured · ${t.label} (restart ${t.label})`;
    if (t.configured) return `Update path · ${t.label}`;
    return `Connect ${t.label}`;
  }

  async function connectTarget(t: ConnectTarget) {
    note = "";
    restartHint = "";
    if (confirmConnectId !== t.id) {
      confirmConnectId = t.id;
      note = t.configured
        ? `${t.label} is already configured. Click again to write the config.`
        : `Click again to connect ${t.label}.`;
      return;
    }
    confirmConnectId = "";
    try {
      const out = await invoke<{
        status?: string;
        restartHint?: string | null;
        message?: string;
        targets?: Array<{ restartHint?: string | null; message?: string }>;
      }>("seats_connect_apply", { target: t.id });
      restartHint = out?.restartHint || "";
      note = out?.message || `Connect ${t.label}: ${out?.status || "ok"}`;
      await load();
    } catch (e) {
      note = String(e);
    }
  }

  async function mintCommander(): Promise<{ token: string; mcpPath: string; jsonSnippet: string; setupPrompt: string } | null> {
    const name = connected?.agentName || "Commander";
    try {
      return await invoke("seats_mint", { agentName: name, role: "commander" });
    } catch (e) {
      note = String(e);
      return null;
    }
  }

  async function copyPrompt() {
    note = "";
    try {
      const out = await invoke<{ mcpPath?: string; setupPrompt: string }>("seats_setup_prompt");
      if (out?.mcpPath) mcpPath = out.mcpPath;
      const text = out.setupPrompt;
      try {
        await navigator.clipboard.writeText(text);
        note = "Setup prompt copied.";
      } catch {
        note = text;
      }
    } catch (e) {
      note = String(e);
    }
  }

  async function copyJson() {
    note = "";
    if (connected && !confirmJsonMint) {
      confirmJsonMint = true;
      note = `${connected.agentName} is already Commander. Click Copy JSON again to mint a replacement token (demotes ${connected.agentName} to Crew).`;
      return;
    }
    confirmJsonMint = false;
    const minted = await mintCommander();
    if (!minted) return;
    try {
      await navigator.clipboard.writeText(minted.jsonSnippet);
      note = "JSON copied.";
    } catch {
      note = minted.jsonSnippet;
    }
    await load();
  }

  onMount(async () => {
    await load();
    const u1 = await listen("seat:connected", () => {
      void load();
    });
    const u2 = await listen("seat:changed", () => {
      void load();
    });
    unlisten = () => {
      u1();
      u2();
    };
  });
  onDestroy(() => unlisten?.());
</script>

<section class="connect-card" data-panel="connect-commander">
  <p class="head">Connect your Commander</p>
  <p class="help">Recommended. Point Claude Desktop, Cursor, OpenBot, Goose, or any MCP client at the bundled universal orbitty-mcp.</p>
  {#if mcpPath}
    <p class="path">{mcpPath}</p>
  {/if}
  <p class="live">{handshake}</p>
  {#if targets.length}
    <div class="row">
      {#each targets as t (t.id)}
        <button type="button" class="mini" onclick={() => connectTarget(t)} disabled={t.configured && t.matchesCurrentPath}>
          {connectLabel(t)}
        </button>
      {/each}
    </div>
  {/if}
  <div class="row">
    <button type="button" class="mini" onclick={copyPrompt}>Copy setup prompt</button>
    <button type="button" class="mini" onclick={copyJson}>Copy JSON</button>
  </div>
  {#if restartHint}<p class="help">{restartHint}</p>{/if}
  {#if note}<p class="help">{note}</p>{/if}
</section>

<style>
  .connect-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0 0 10px;
    padding: 12px;
    width: 100%;
    box-sizing: border-box;
    border-radius: 12px;
    background: var(--bg-solid, #14161c);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #2a2e36);
  }
  .head { margin: 0; font-weight: 700; }
  .help, .path, .live {
    margin: 0;
    color: var(--dim, #8a8f98);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .live { color: var(--ink, #f4f5f7); font-weight: 600; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  button {
    background: color-mix(in srgb, var(--bg-solid, #14161c) 72%, #000);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
    padding: 4px 8px;
  }
</style>
