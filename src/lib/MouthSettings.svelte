<script lang="ts">
  // 1-wire Mouth card. ModelSetup is the setup surface in Nightly and Alpha.
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, onDestroy } from "svelte";
  import type { PersistedState } from "./persist";
  import ModelSetup from "./ModelSetup.svelte";

  let replyLane = $state("");
  let replyModel = $state("");
  let backend = $state("");

  async function loadState() {
    try {
      const s = await invoke<PersistedState>("load_state");
      replyLane = s.companion?.replyLane ?? "";
      replyModel = s.companion?.replyModel ?? "";
      backend = s.companion?.backend ?? "";
    } catch {
      /* next mount still paints */
    }
  }

  let unlisten: (() => void) | undefined;
  onMount(async () => {
    await loadState();
    unlisten = await listen("state:changed", () => {
      loadState();
    });
  });
  onDestroy(() => {
    unlisten?.();
  });

  const summary = $derived(
    !replyLane || replyLane === "none"
      ? "No model"
      : (replyLane || "none") +
        (replyModel ? ` · ${replyModel}` : "") +
        (backend ? ` · ${backend}` : ""),
  );
</script>

<p class="block-label">Mouth</p>
<p class="help">One wire: a local server, OpenRouter, or any OpenAI-compatible URL. No model until you attach one.</p>
<p class="help">Now: {summary}</p>

<ModelSetup alwaysOffer={true} />

<style>
  .block-label {
    margin: 8px 0 4px;
    font-size: 0.64rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--dim);
  }
  .help {
    display: block;
    margin: 6px 0 0;
    width: 100%;
    max-width: 28rem;
    font-size: 0.64rem;
    line-height: 1.5;
    color: var(--dim);
    white-space: normal;
    writing-mode: horizontal-tb;
  }
</style>
