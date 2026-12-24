<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { applyHostTokens, applyWindowOpacity } from "../themes/apply";
  import type { Claim, PersistedState, WindowInfo } from "./persist";
  import {
    pickLandingWindows,
    type LandingChip,
  } from "./landingModel";
  import PairRequestCard from "./PairRequestCard.svelte";

  const THEME_IDS = new Set(["systemLight", "systemDark", "terminal"]);

  function osThemeId(): string {
    return window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "systemDark"
      : "systemLight";
  }

  let themeId = $state(osThemeId());
  let windowOpacity = $state(1);
  let chips = $state<LandingChip[]>([]);
  let namingId = $state<string | null>(null);
  let planetName = $state("");
  let emptyOpen = $state(false);
  let emptyName = $state("");
  let busy = $state(false);
  let note = $state("");
  let nameEl: HTMLInputElement | null = $state(null);

  $effect(() => {
    if (!themeId) return;
    document.documentElement.dataset.theme = themeId;
    applyHostTokens(themeId);
    invoke("ensure_glass").catch(() => {});
  });
  $effect(() => {
    if (!themeId) return;
    applyWindowOpacity(windowOpacity);
  });
  $effect(() => {
    if ((namingId || emptyOpen) && nameEl) nameEl.focus();
  });

  async function refreshWindows() {
    try {
      const windows = await invoke<WindowInfo[]>("list_windows");
      chips = pickLandingWindows(windows, 3);
    } catch {
      chips = [];
    }
  }

  async function refreshTheme() {
    try {
      const s = await invoke<PersistedState>("load_state");
      if (THEME_IDS.has(s.themeId)) themeId = s.themeId;
      windowOpacity = s.windowOpacity ?? 1;
    } catch {
      /* keep os theme */
    }
  }

  function newPlanetId(): string {
    return `p-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  }

  function titleIndexFor(windows: WindowInfo[], w: WindowInfo): number {
    const key = `${w.bundleId || w.appName}|${w.title}`;
    let n = 0;
    for (const x of windows) {
      const k = `${x.bundleId || x.appName}|${x.title}`;
      if (k === key) n += 1;
      if (x.id === w.id) return n;
    }
    return 1;
  }

  async function persistPlanet(name: string, windowId: string | null) {
    const trimmed = name.trim().slice(0, 24);
    if (!trimmed) return;
    busy = true;
    note = "";
    try {
      const s = await invoke<PersistedState>("load_state");
      const planet = { id: newPlanetId(), name: trimmed };
      const projects = [...(s.projects ?? []), planet];
      const collapsed = [...(s.collapsedSectionIds ?? [])];
      if (!collapsed.includes(planet.id)) collapsed.push(planet.id);
      let claims = [...(s.claims ?? [])];
      if (windowId) {
        const windows = await invoke<WindowInfo[]>("list_windows").catch(() => [] as WindowInfo[]);
        const w = windows.find((x) => x.id === windowId);
        const now = Date.now() / 1000;
        const claim: Claim = {
          windowId,
          projectId: planet.id,
          lastTouchedAt: now,
          walkerHome: null,
          ...(w
            ? {
                bundleId: w.bundleId ?? null,
                appName: w.appName,
                titleAtClaim: w.title,
                titleIndex: titleIndexFor(windows, w),
              }
            : {}),
        };
        claims = [...claims.filter((c) => c.windowId !== windowId), claim];
      }
      await invoke("save_state", {
        state: {
          ...s,
          projects,
          claims,
          collapsedSectionIds: collapsed.filter((id) => id !== planet.id),
          lastClaimProjectId: planet.id,
        },
      });
      invoke("starter_note_act").catch(() => {});
      if (!windowId) {
        await invoke("starter_land_empty_planet", { projectId: planet.id }).catch(() =>
          invoke("set_starter_coach_done"),
        );
      }
      await invoke("hide_landing");
    } catch (e) {
      note = typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  function startName(chip: LandingChip) {
    namingId = chip.id;
    emptyOpen = false;
    planetName = chip.suggestedPlanet;
  }

  function plantChip() {
    if (!namingId || busy) return;
    void persistPlanet(planetName, namingId);
  }

  function plantEmpty() {
    if (busy) return;
    void persistPlanet(emptyName || "Planet", null);
  }

  async function tuck() {
    try {
      await invoke("set_starter_coach_done");
    } catch {
      /* flag lands on the next state:changed */
    }
    invoke("hide_landing").catch(() => {});
  }

  onMount(() => {
    const offs: Array<() => void> = [];
    void listen<{ label?: string; visible?: boolean }>("orbitty:pane-vis", (e) => {
      if (e.payload.label === "landing" && e.payload.visible) {
        void refreshTheme();
        void refreshWindows();
      }
    }).then((un) => offs.push(un));
    void listen("state:changed", () => {
      void invoke<PersistedState>("load_state")
        .then((s) => {
          const projects = s.projects ?? [];
          const claims = s.claims ?? [];
          if (projects.length > 0 || claims.length > 0) {
            invoke("hide_landing").catch(() => {});
          }
        })
        .catch(() => {});
    }).then((un) => offs.push(un));
    const tick = setInterval(() => void refreshWindows(), 2500);
    void refreshTheme();
    void refreshWindows();
    return () => {
      clearInterval(tick);
      for (const un of offs) un();
    };
  });
</script>

<main class="landing" aria-label="Name a planet">
  <div class="planet" aria-hidden="false">
    <div class="stone">
      <p class="lead">Open windows nearby</p>
      {#if chips.length === 0}
        <p class="quiet">Nothing else is open yet. Name an empty planet to begin.</p>
      {:else}
        <ul class="chips">
          {#each chips as chip (chip.id)}
            <li>
              {#if namingId === chip.id}
                <form
                  class="name-row"
                  onsubmit={(e) => {
                    e.preventDefault();
                    plantChip();
                  }}
                >
                  <input
                    bind:this={nameEl}
                    bind:value={planetName}
                    maxlength="24"
                    aria-label="Planet name"
                    disabled={busy}
                  />
                  <button type="submit" disabled={busy || !planetName.trim()}>Plant</button>
                </form>
              {:else}
                <button type="button" class="chip" disabled={busy} onclick={() => startName(chip)}>
                  <span class="app">{chip.app}</span>
                  <span class="title">{chip.title}</span>
                </button>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
      {#if emptyOpen}
        <form
          class="name-row"
          onsubmit={(e) => {
            e.preventDefault();
            plantEmpty();
          }}
        >
          <input
            bind:this={nameEl}
            bind:value={emptyName}
            maxlength="24"
            placeholder="Planet name"
            aria-label="Empty planet name"
            disabled={busy}
          />
          <button type="submit" disabled={busy || !emptyName.trim()}>Plant</button>
        </form>
      {:else}
        <button type="button" class="empty" disabled={busy} onclick={() => { namingId = null; emptyOpen = true; emptyName = ""; }}>
          + Name an empty planet
        </button>
      {/if}
      {#if note}
        <p class="quiet">{note}</p>
      {/if}
    </div>
  </div>
  <PairRequestCard />
  <button type="button" class="tuck" onclick={tuck}>Tuck to edge</button>
</main>

<style>
  .landing {
    box-sizing: border-box;
    position: relative;
    height: 100vh;
    width: 100vw;
    margin: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    background: transparent;
    color: var(--ink, #e8f0e4);
    font: 13px/1.4 "SF Pro Text", system-ui, sans-serif;
    user-select: none;
  }

  .planet {
    width: 360px;
    height: 360px;
    flex-shrink: 0;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    background:
      radial-gradient(circle at 42% 32%, #7bc56a 0%, #3d8a4a 42%, #1f5a32 78%, #143f24 100%);
    box-shadow:
      0 18px 40px color-mix(in srgb, #062010 55%, transparent),
      inset 0 0 0 3px color-mix(in srgb, #b6e39a 35%, transparent),
      inset 0 -18px 28px color-mix(in srgb, #0b2414 45%, transparent);
  }

  :global(:root[data-theme="systemLight"]) .planet {
    background:
      radial-gradient(circle at 42% 32%, #9ed98a 0%, #5aa85a 46%, #2f7a3e 80%, #1e5a2c 100%);
    box-shadow:
      0 16px 36px color-mix(in srgb, #1a3d22 28%, transparent),
      inset 0 0 0 3px color-mix(in srgb, #d7f3c8 55%, transparent),
      inset 0 -16px 24px color-mix(in srgb, #1b4a28 28%, transparent);
  }

  .stone {
    width: 250px;
    max-height: 250px;
    overflow: hidden;
    padding: 14px 12px 14px;
    border-radius: 18px;
    background: color-mix(in srgb, var(--panel, #1b2420) 88%, #0d1612);
    border: 1px solid color-mix(in srgb, #d7f0c4 35%, var(--edge, #3a4a3c));
    box-shadow:
      0 0 18px color-mix(in srgb, #c8f3a6 28%, transparent),
      inset 0 1px 0 color-mix(in srgb, #f2ffe6 18%, transparent);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .lead {
    margin: 0;
    flex-shrink: 0;
    font-weight: 700;
    font-size: 12px;
    letter-spacing: 0.02em;
  }

  .quiet {
    margin: 0;
    flex-shrink: 0;
    color: var(--dim, #8aa08c);
    font-size: 12px;
  }

  .chips {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    overflow-y: auto;
    min-height: 0;
    flex: 1 1 auto;
  }

  .chip,
  .empty,
  .name-row button {
    font: inherit;
    color: var(--ink, #e8f0e4);
    background: color-mix(in srgb, var(--bg, #141c18) 70%, #000);
    border: 1px solid var(--edge, #3a4a3c);
    border-radius: 10px;
    padding: 8px 10px;
    cursor: pointer;
    text-align: left;
  }

  .chip {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
  }

  .chip .app {
    font-weight: 700;
    font-size: 12px;
  }

  .chip .title {
    color: var(--dim, #8aa08c);
    font-size: 11px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty {
    width: 100%;
    flex-shrink: 0;
    font-weight: 600;
  }

  .name-row {
    display: flex;
    gap: 6px;
    margin: 0;
    flex-shrink: 0;
  }

  .name-row input {
    flex: 1;
    min-width: 0;
    font: inherit;
    color: var(--ink, #e8f0e4);
    background: color-mix(in srgb, var(--bg, #141c18) 70%, #000);
    border: 1px solid var(--accent, #6ea86e);
    border-radius: 8px;
    padding: 6px 8px;
  }

  .landing :global(.pair-card) {
    position: absolute;
    left: 50%;
    bottom: 36px;
    z-index: 3;
    transform: translateX(-50%);
    margin: 0;
    max-width: min(28rem, calc(100vw - 24px));
    box-sizing: border-box;
  }

  .tuck {
    position: relative;
    z-index: 4;
    font: inherit;
    font-size: 12px;
    color: var(--dim, #8aa08c);
    background: transparent;
    border: none;
    cursor: pointer;
    padding: 4px 8px;
  }

  .tuck:hover {
    color: var(--ink, #e8f0e4);
  }
</style>
