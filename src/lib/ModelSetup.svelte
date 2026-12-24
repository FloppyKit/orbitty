<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open as shellOpen } from "@tauri-apps/plugin-shell";
  import { onMount, onDestroy } from "svelte";
  import {
    HARNESS_BLURB,
    HARNESS_GROUP,
    HARNESSES,
    LMSTUDIO_OFF,
    isOpenRouterHost,
  } from "./modelSetupCopy";
  import ConnectCommanderCard from "./ConnectCommanderCard.svelte";

  let { cue = "", alwaysOffer = false }: { cue?: string; alwaysOffer?: boolean } = $props();

  const OLLAMA_DOWNLOAD = "https://ollama.com/download";
  const NO_MODEL = "I don't have a model yet. Click Set up a model to connect one.";

  type Hit = { source: string; id: string; base: string };
  type Lm = { installed: boolean; serving: boolean; line: string };
  type Pinned = { agent: string; harness: string; planet?: string | null };
  type Active = {
    effectiveBackend: string;
    effectiveSource: string;
    replyLane: string;
    replyModel: string;
    directBaseUrl: string;
    directModel: string;
    envOverride: string | null;
    pinnedAgents: Pinned[];
  };

  let alpha = $state(false);
  let open = $state(false);
  const SKIP_KEY = "orbitty.skip0ai";
  function readSkip() {
    try {
      return localStorage.getItem(SKIP_KEY) === "1";
    } catch {
      return false;
    }
  }
  let skipped = $state(readSkip());
  let commsNudge = $state(false);
  let hits = $state<Hit[]>([]);
  let clis = $state<string[]>([]);
  let lm = $state<Lm>({ installed: false, serving: false, line: "" });
  let probed = $state(false);
  let note = $state("");
  let walkOpen = $state(true);
  let apiKey = $state("");
  let remoteBase = $state("https://openrouter.ai/api/v1");
  let remoteModel = $state("");
  let active = $state<Active>({
    effectiveBackend: "",
    effectiveSource: "",
    replyLane: "none",
    replyModel: "",
    directBaseUrl: "",
    directModel: "",
    envOverride: null,
    pinnedAgents: [],
  });

  const cueText = $derived(cue ?? "");
  const show = $derived(
    !skipped &&
      (alwaysOffer ||
        open ||
        commsNudge ||
        cueText.includes("Set up a model") ||
        cueText.includes(NO_MODEL)),
  );
  const lmOff = $derived(lm.installed && !lm.serving && !hits.some((h) => h.source === "lmstudio"));
  const lane = $derived(active.replyLane || "none");
  const attached = $derived(lane !== "none" || !!active.effectiveBackend);
  const activeLabel = $derived.by(() => {
    if (lane === "none" && !active.effectiveBackend) return "No model";
    if (lane === "local" || active.directModel) {
      const src = hits.find((h) => h.id === (active.replyModel || active.directModel))?.source
        || (active.directBaseUrl.includes("1234") ? "lmstudio" : active.directBaseUrl.includes("11434") ? "ollama" : "local");
      const model = active.replyModel || active.directModel;
      return model ? `${src} · ${model}` : src;
    }
    if (["grok", "goose", "hermes"].includes(active.effectiveBackend)) {
      return `${active.effectiveBackend} (CLI seat)`;
    }
    if (lane === "openrouter" || lane === "compat") {
      return `${lane}${active.replyModel || active.directModel ? ` · ${active.replyModel || active.directModel}` : ""}`;
    }
    return active.effectiveBackend || lane;
  });

  function hitActive(hit: Hit): boolean {
    if (lane !== "local" && lane !== "free") return false;
    const model = active.replyModel || active.directModel;
    return !!model && hit.id === model;
  }

  function harnessActive(id: string): boolean {
    return active.effectiveBackend === id && lane !== "none";
  }

  async function loadActive() {
    try {
      active = await invoke<Active>("model_setup_active");
    } catch {
      /* next probe still paints */
    }
  }

  async function probe() {
    note = "";
    try {
      hits = await invoke<Hit[]>("model_setup_probe");
      clis = await invoke<string[]>("model_setup_clis");
      lm = await invoke<Lm>("model_setup_lmstudio");
      await loadActive();
      probed = true;
    } catch (e) {
      note = `${e}`;
    }
  }

  let unlisten: (() => void) | undefined;
  onMount(async () => {
    try {
      alpha = await invoke<boolean>("alpha_build");
    } catch {
      alpha = false;
    }
    await loadActive();
    if (alwaysOffer || cueText.includes(NO_MODEL) || cueText.includes("Set up a model")) {
      open = true;
      void probe();
    }
    unlisten = await listen("state:changed", () => {
      loadActive();
    });
    const unComms = await listen("starter:comms-ready", () => {
      void loadActive().then(() => {
        if (skipped) return;
        const laneNow = active.replyLane || "none";
        if (laneNow === "none" && !active.effectiveBackend) {
          commsNudge = true;
          open = true;
          void probe();
        }
      });
    });
    const onStore = (e: StorageEvent) => {
      if (e.key === SKIP_KEY) skipped = e.newValue === "1";
    };
    window.addEventListener("storage", onStore);
    const prev = unlisten;
    unlisten = () => {
      prev?.();
      unComms();
      window.removeEventListener("storage", onStore);
    };
  });
  onDestroy(() => unlisten?.());

  $effect(() => {
    if (cueText.includes("Set up a model") || cueText.includes(NO_MODEL)) open = true;
  });

  async function useLocal(hit: Hit) {
    const base =
      hit.source === "ollama" ? "http://127.0.0.1:11434/v1" : "http://127.0.0.1:1234/v1";
    await invoke("set_direct_endpoint", { base, model: hit.id });
    await invoke("set_companion_backend", { id: "direct" });
    await invoke("set_companion_reply_model", { model: hit.id });
    await invoke("set_companion_reply_lane", { lane: "local" });
    note = `Using ${hit.id}`;
    await loadActive();
  }

  async function useCli(laneId: string) {
    const h = HARNESSES.find((x) => x.id === laneId);
    if (!h?.companion) {
      note = `${laneId} is a Planet seat.`;
      return;
    }
    if (!clis.includes(laneId)) {
      note = `${laneId} is not on PATH.`;
      return;
    }
    await invoke("set_companion_backend", { id: laneId });
    await invoke("set_companion_reply_lane", { lane: laneId });
    note = `Using ${laneId}`;
    await loadActive();
  }

  async function useNone() {
    await invoke("set_companion_reply_lane", { lane: "none" });
    await invoke("set_companion_backend", { id: "" });
    note = "No model";
    await loadActive();
  }

  async function saveRemote() {
    const base = remoteBase.trim();
    const model = remoteModel.trim();
    const key = apiKey.trim();
    const openrouter = isOpenRouterHost(base);
    await invoke("set_direct_endpoint", { base, model });
    if (openrouter) {
      await invoke("set_openrouter_key", { key });
      await invoke("set_companion_reply_lane", { lane: "openrouter" });
    } else {
      await invoke("set_direct_key", { key });
      await invoke("set_companion_reply_lane", { lane: "compat" });
    }
    await invoke("set_companion_backend", { id: "direct" });
    apiKey = "";
    note = alpha ? "Key saved in Keychain" : "Key saved";
    await loadActive();
  }

  async function clearRemoteKey() {
    const openrouter = isOpenRouterHost(remoteBase.trim());
    if (openrouter) {
      await invoke("set_openrouter_key", { key: "" });
    } else {
      await invoke("set_direct_key", { key: "" });
    }
    note = "Key cleared";
  }

  async function download() {
    await shellOpen(OLLAMA_DOWNLOAD);
  }
</script>

{#if show}
  <section class="model-setup-card" data-panel="model-setup">
    <button type="button" class="mini" onclick={() => { open = true; probe(); }}>Set up a model</button>
    {#if open}
      <ConnectCommanderCard />
      <p class="help keychain-help">
        No model until you attach one. {alpha ? "Keys stay in Keychain." : "Keys stay local on this Mac."}
      </p>
      <div class="row active-summary">
        <span>
          {#if attached}
            Connected: {activeLabel}
          {:else}
            Optional: connect 1 model (0-model play works fine)
          {/if}
        </span>
        {#if attached}
          <button type="button" class="mini ghost" onclick={useNone}>Disconnect</button>
        {:else}
          <button
            type="button"
            class="mini ghost"
            aria-label="Skip for now (stay 0-model)"
            onclick={() => {
              skipped = true;
              open = false;
              commsNudge = false;
              try {
                localStorage.setItem(SKIP_KEY, "1");
              } catch {
                /* persist is best-effort */
              }
            }}
          >Skip for now (stay 0-AI)</button>
        {/if}
      </div>
      {#if active.envOverride}
        <p class="help warn">
          ORBITTY_COMPANION_BACKEND={active.envOverride} overrides the UI pick.
        </p>
      {/if}
      <button type="button" class="mini" onclick={probe}>Look again</button>
      {#if lmOff}
        <p class="help">{lm.line || LMSTUDIO_OFF}</p>
      {/if}
      {#if probed && hits.length === 0 && !lmOff}
        <p class="help">Neither Ollama nor LM Studio answered.</p>
      {/if}
      {#if probed && hits.length === 0}
        <button type="button" class="mini" onclick={download}>Download Ollama</button>
      {/if}
      {#if hits.length > 0}
        <p class="group">Local models</p>
      {/if}
      {#each hits as hit (hit.source + hit.id)}
        <div class="row" class:active={hitActive(hit)}>
          <span>{hit.source}: {hit.id}</span>
          {#if hitActive(hit)}
            <span class="badge">Active</span>
            <button type="button" class="mini ghost" aria-pressed="true" onclick={useNone}>Disconnect</button>
          {:else}
            <button type="button" class="mini" aria-pressed="false" onclick={() => useLocal(hit)}>Use</button>
          {/if}
        </div>
      {/each}
      <p class="group">{HARNESS_GROUP}</p>
      <p class="help">{HARNESS_BLURB}</p>
      {#each HARNESSES as h (h.id)}
        <div class="row" class:active={harnessActive(h.id)}>
          <span class="harness-name">{h.id}</span>
          <span class="pill">{clis.includes(h.id) ? "Installed" : "Not found"}</span>
          <span class="pill">{h.companion ? "Companion + Planets" : "Planets"}</span>
          <span class="help">{h.line}</span>
          {#if h.companion}
            {#if harnessActive(h.id)}
              <span class="badge">Active</span>
              <button type="button" class="mini ghost" aria-pressed="true" onclick={useNone} disabled={!clis.includes(h.id)}>Disconnect</button>
            {:else}
              <button type="button" class="mini" aria-pressed="false" onclick={() => useCli(h.id)} disabled={!clis.includes(h.id)}>Use for Companion</button>
            {/if}
          {:else}
            <span class="pill">Planet seat</span>
          {/if}
        </div>
      {/each}
      {#if active.pinnedAgents.length > 0}
        <p class="group">Pinned on planets</p>
        {#each active.pinnedAgents as p (p.agent + p.harness)}
          <p class="help">{p.agent} ({p.harness}) -&gt; {p.planet || "unpinned"}</p>
        {/each}
      {/if}
      <p class="group">OpenRouter or any OpenAI-compatible URL</p>
      <div class="remote">
        <label>
          <span class="help">Base URL</span>
          <input bind:value={remoteBase} aria-label="Base URL" placeholder="https://openrouter.ai/api/v1" />
        </label>
        <label>
          <span class="help">Model id</span>
          <input bind:value={remoteModel} placeholder="Model id" />
        </label>
        <label>
          <span class="help">API key</span>
          <input type="password" bind:value={apiKey} placeholder="API key" />
        </label>
        <div class="row">
          <button type="button" class="mini" disabled={!remoteBase.trim() || !remoteModel.trim()} onclick={saveRemote}>Save</button>
          <button type="button" class="mini ghost" onclick={clearRemoteKey}>Clear</button>
        </div>
      </div>
      {#if walkOpen}
        <div class="walk">
          <p class="group">Local walkthrough</p>
          <ol>
            <li>Claim a window onto a named planet</li>
            <li>Plant your first real sapling</li>
            <li>Open STARS</li>
          </ol>
          <button type="button" class="mini ghost" onclick={() => (walkOpen = false)}>Hide walkthrough</button>
        </div>
      {/if}
      {#if note}<p class="help">{note}</p>{/if}
    {/if}
  </section>
{:else if alwaysOffer && skipped && !attached}
  <section class="model-setup-card" data-panel="model-setup">
    <p class="help">0-AI mode · <button type="button" class="mini" onclick={() => { skipped = false; try { localStorage.removeItem(SKIP_KEY); } catch { /* */ } open = true; void probe(); }}>Set up a model</button></p>
  </section>
{:else if skipped && !attached && (commsNudge || cueText.includes("Set up a model") || cueText.includes(NO_MODEL))}
  <section class="model-setup-card" data-panel="model-setup">
    <p class="help">0-AI mode · <button type="button" class="mini" onclick={() => { skipped = false; try { localStorage.removeItem(SKIP_KEY); } catch { /* */ } open = true; void probe(); }}>Set up a model</button></p>
  </section>
{/if}

<style>
  /* MODEL-CARD-SCROLL: the open card scrolls itself. It used to have no
     cap, so the companion window's clip cut the lower controls off — the
     Use buttons, the key fields, and Base URL were unreachable. The cap
     is a fixed rem against the viewport, never a share of the measured
     window: the hug that sizes the bar measures this card, and a cap that
     grew with the window would chase itself. Cap + own scroll keeps every
     control reachable in the collapsed bar, the expanded transcript, and
     Settings. */
  .model-setup-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 8px 10px;
    padding: 12px;
    width: 100%;
    max-width: 28rem;
    max-height: min(26rem, calc(100vh - 168px));
    overflow-y: auto;
    overscroll-behavior: contain;
    border-radius: 12px;
    background: var(--bg-solid, #14161c);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #2a2e36);
    box-sizing: border-box;
  }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; width: 100%; }
  .row.active { border: 1px solid var(--accent, #6ea8ff); border-radius: 8px; padding: 4px 6px; }
  .active-summary { font-weight: 600; }
  .badge {
    border: 1px solid var(--accent, #6ea8ff);
    color: var(--accent, #6ea8ff);
    border-radius: 6px;
    padding: 0 6px;
    font-size: 11px;
  }
  .pill {
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
    padding: 0 6px;
    font-size: 11px;
    color: var(--dim, #8a8f98);
  }
  .warn { color: var(--accent, #6ea8ff); }
  .group { margin: 4px 0 0; font-weight: 600; color: var(--ink, #f4f5f7); }
  .harness-name { font-weight: 600; text-transform: none; }
  .help {
    display: block;
    margin: 0;
    width: 100%;
    max-width: 100%;
    color: var(--dim, #8a8f98);
    font-size: 12px;
    line-height: 1.45;
    white-space: normal;
    writing-mode: horizontal-tb;
    word-break: normal;
    overflow-wrap: break-word;
  }
  .keychain-help {
    display: block;
    width: 100%;
    min-width: 0;
    max-width: 100%;
    flex-basis: 100%;
  }
  .walk ol {
    margin: 0;
    padding-left: 1.2rem;
    color: var(--dim, #8a8f98);
    font-size: 12px;
  }
  .remote {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
  }
  label {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
    width: 100%;
  }
  button, input {
    background: color-mix(in srgb, var(--bg-solid, #14161c) 72%, #000);
    color: var(--ink, #f4f5f7);
    border: 1px solid var(--edge, #3a3f48);
    border-radius: 6px;
    padding: 4px 8px;
  }
  input { width: 100%; box-sizing: border-box; }
  button:disabled { opacity: 0.45; }
</style>
