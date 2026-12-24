<script lang="ts">
  // Own small window (not dock chrome).
  // ⌘⇧N or the dock pip toggles it. Drag the banner. Click-off (blur),
  // Esc, ×, or the chord again hides. Quiet ochre — no red badge.
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { startPaneDrag } from "./dragPane";
  import { onMount, onDestroy, tick } from "svelte";
  import {
    applyHostTokens,
    applyWindowOpacity,
    clampWindowOpacity,
  } from "../themes/apply";
  import { mdLite, mdLiteLinkUrl, mdLiteKeyUrl } from "./mdLite";
  import { linkErrText, requestLink } from "./linkOpen.svelte";
  import "./mdLite.css";
  import type {
    KanbanCard,
    PersistedState,
  } from "./persist";
  import { showActionApprove } from "./neededFlavor";
  import {
    activeTodosNewestFirst,
    clampIndex,
    openNeededsNewestFirst,
    snoozedNeededsNewestFirst,
    stepIndex,
  } from "./nextCardModel";

  const THEME_IDS = new Set(["systemLight", "systemDark", "terminal"]);
  function osThemeId(): string {
    return window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "systemDark"
      : "systemLight";
  }

  let linkMsg = $state("");
  let actionErr = $state("");

  function openLite(e: MouseEvent | KeyboardEvent) {
    const url = e instanceof KeyboardEvent ? mdLiteKeyUrl(e) : mdLiteLinkUrl(e.target);
    if (!url) return;
    e.preventDefault();
    e.stopPropagation();
    requestLink(url).then(
      () => {
        linkMsg = "";
      },
      (err) => {
        const msg = linkErrText(err);
        linkMsg = /file not found/i.test(msg) ? "file not found" : msg;
      },
    );
  }
  let themeId = $state(osThemeId());
  let windowOpacity = $state(1.0);

  const DAILY_CAP = 12;

  let cards = $state<KanbanCard[]>([]);
  let lpTab = $state<"needed" | "todo">("needed");
  let showSnoozed = $state(false);
  let neededIdx = $state(0);
  let todoIdx = $state(0);
  let snoozedIdx = $state(0);
  let answerDraft = $state("");
  let answerEl = $state<HTMLInputElement | null>(null);

  function todayKey(): string {
    const d = new Date();
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  }
  function nowSecs() {
    return Date.now() / 1000;
  }

  let neededPile = $derived(openNeededsNewestFirst(cards, nowSecs()));
  let snoozedPile = $derived(snoozedNeededsNewestFirst(cards, nowSecs()));
  let todoPile = $derived(activeTodosNewestFirst(cards));
  let neededCard = $derived(neededPile[clampIndex(neededIdx, neededPile.length)]);
  let snoozedCard = $derived(snoozedPile[clampIndex(snoozedIdx, snoozedPile.length)]);
  let todoCard = $derived(todoPile[clampIndex(todoIdx, todoPile.length)]);

  $effect(() => {
    const next = clampIndex(neededIdx, neededPile.length);
    if (next !== neededIdx) neededIdx = next;
  });
  $effect(() => {
    const next = clampIndex(todoIdx, todoPile.length);
    if (next !== todoIdx) todoIdx = next;
  });
  $effect(() => {
    const next = clampIndex(snoozedIdx, snoozedPile.length);
    if (next !== snoozedIdx) snoozedIdx = next;
    if (showSnoozed && snoozedPile.length === 0) showSnoozed = false;
  });

  $effect(() => {
    const id = showSnoozed ? snoozedCard?.id : neededCard?.id;
    void id;
    answerDraft = "";
    if (lpTab !== "needed" || showSnoozed || !neededCard) return;
    tick().then(() => answerEl?.focus());
  });

  function hide() {
    invoke("hide_window", { label: "next-card" }).catch(() => {});
  }

  function onBannerMouseDown(e: MouseEvent) {
    startPaneDrag(e);
  }

  async function load() {
    try {
      const s = await invoke<PersistedState>("load_state");
      themeId = THEME_IDS.has(s.themeId) ? s.themeId : osThemeId();
      windowOpacity = clampWindowOpacity(s.windowOpacity ?? 1);
      cards = s.kanbanCards ?? [];
    } catch {
      /* next state:changed */
    }
  }

  async function mutate(fn: (s: PersistedState) => void): Promise<boolean> {
    try {
      const s = await invoke<PersistedState>("load_state");
      s.kanbanCards ??= [];
      s.pointsLedger ??= [];
      s.claims ??= [];
      s.projects ??= [];
      s.stars ??= { promptsOptIn: false, checkins: {} };
      fn(s);
      await invoke("save_state", { state: s });
      return true;
    } catch {
      return false;
    }
  }

  function logEvent(
    eType: string,
    content: Record<string, unknown>,
    projectId?: string,
  ) {
    invoke("log_event", {
      eType,
      content,
      projectId: projectId || null,
      actor: "user",
    }).catch(() => {});
  }

  function errText(e: unknown): string {
    return String(e);
  }

  async function answerNeeded(card: KanbanCard, answer = answerDraft.trim()) {
    if (!answer) return;
    actionErr = "";
    const now = nowSecs();
    const prev = cards;
    cards = cards.map((c) =>
      c.id === card.id
        ? {
            ...c,
            neededAnswer: answer,
            neededState: "answered" as const,
            lastTouchedAt: now,
          }
        : c,
    );
    answerDraft = "";
    try {
      await invoke("needed_answer", { id: card.id, answer });
    } catch (e) {
      cards = prev;
      actionErr = errText(e);
    }
  }

  function approveAction(card: KanbanCard) {
    return answerNeeded(card, "approve");
  }

  function dismissAction(card: KanbanCard) {
    return answerNeeded(card, "no");
  }

  async function laterNeeded(card: KanbanCard) {
    actionErr = "";
    const now = nowSecs();
    const prev = cards;
    cards = cards.map((c) =>
      c.id === card.id
        ? { ...c, neededState: "later" as const, dueAt: now + 86400, lastTouchedAt: now }
        : c,
    );
    try {
      await invoke("needed_later", { id: card.id });
    } catch (e) {
      cards = prev;
      actionErr = errText(e);
    }
  }

  async function reopenNeeded(card: KanbanCard) {
    actionErr = "";
    const now = nowSecs();
    const prev = cards;
    cards = cards.map((c) =>
      c.id === card.id
        ? { ...c, neededState: "open" as const, dueAt: null, lastTouchedAt: now }
        : c,
    );
    try {
      await invoke("needed_reopen", { id: card.id });
    } catch (e) {
      cards = prev;
      actionErr = errText(e);
    }
  }

  async function completeTodo(card: KanbanCard) {
    const now = nowSecs();
    const day = todayKey();
    const prev = cards;
    cards = cards.map((c) =>
      c.id === card.id
        ? {
            ...c,
            status: "done" as const,
            completedAt: now,
            lastTouchedAt: now,
          }
        : c,
    );
    const ok = await mutate((s) => {
      const todayPts = (s.pointsLedger ?? [])
        .filter((e) => e.day === day)
        .reduce((a, e) => a + e.amount, 0);
      const already = (s.pointsLedger ?? []).some((e) => e.cardId === card.id);
      const base = card.clinicalOrMaster ? 2 : 1;
      const award = !already && todayPts + base <= DAILY_CAP ? base : 0;
      s.kanbanCards = s.kanbanCards.map((c) =>
        c.id === card.id
          ? {
              ...c,
              status: "done" as const,
              completedAt: now,
              lastTouchedAt: now,
              pointsAwarded: award,
            }
          : c,
      );
      if (award > 0) {
        s.pointsLedger = [
          ...(s.pointsLedger ?? []),
          {
            id: `pt-${Date.now().toString(36)}`,
            cardId: card.id,
            amount: award,
            day,
            at: now,
            actor: "user" as const,
          },
        ];
      }
    });
    if (!ok) {
      cards = prev;
      return;
    }
    logEvent("board-move", { from: card.status, to: "done", cardId: card.id }, card.projectId);
  }

  function jumpToNeeded(cardId: string | undefined) {
    lpTab = "needed";
    showSnoozed = false;
    const i = neededPile.findIndex((c) => c.id === cardId);
    neededIdx = i >= 0 ? i : 0;
  }

  $effect(() => {
    if (!themeId) return;
    document.documentElement.dataset.theme = themeId;
    applyHostTokens(themeId);
    applyWindowOpacity(windowOpacity);
  });

  let unlisten: (() => void) | null = null;
  let unlistenFocus: (() => void) | null = null;
  onMount(() => {
    void load();
    listen("state:changed", load).then((u) => {
      unlisten = u;
    });
    listen<{ cardId?: string }>("next-card:focus", (e) => {
      const id = e.payload?.cardId;
      void load().then(() => jumpToNeeded(id));
    }).then((u) => {
      unlistenFocus = u;
    });
    // Click-off is native (nextcard.rs). Tauri focus events do not fire
    // on this always-on-top pane.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      hide();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });
  onDestroy(() => {
    unlisten?.();
    unlistenFocus?.();
  });
</script>

<main class="nextwin">
  <header class="nc-banner" onmousedown={onBannerMouseDown}>
    <span class="nc-tabs" role="tablist">
          <button
            class="nc-tab"
            class:on={lpTab === "needed" && !showSnoozed}
            onclick={() => {
              lpTab = "needed";
              showSnoozed = false;
            }}>Needed ({neededPile.length})</button
          >
          <button
            class="nc-tab"
            class:on={lpTab === "todo"}
            onclick={() => {
              lpTab = "todo";
              showSnoozed = false;
            }}>Todos ({todoPile.length})</button
          >
        </span>
  </header>
  <div class="nc-body">
      {#if lpTab === "needed"}
        {#if snoozedPile.length > 0 || showSnoozed}
          <div class="nc-acts">
            <button
              class="mini ghost"
              class:on={showSnoozed}
              onclick={() => (showSnoozed = !showSnoozed)}
              >Snoozed ({snoozedPile.length})</button
            >
          </div>
        {/if}
        {#if showSnoozed && snoozedCard}
          <div class="nc-nav">
            <button
              class="mini"
              onclick={() => (snoozedIdx = stepIndex(snoozedIdx, -1, snoozedPile.length))}
              >←</button
            >
            <span class="nc-kicker">{clampIndex(snoozedIdx, snoozedPile.length) + 1} / {snoozedPile.length}</span>
            <button
              class="mini"
              onclick={() => (snoozedIdx = stepIndex(snoozedIdx, 1, snoozedPile.length))}
              >→</button
            >
          </div>
          <p class="nc-title">{snoozedCard.title}</p>
          {#if snoozedCard.neededWhy}
            <div
              class="nc-why md-lite"
              role="button"
              tabindex="0"
              onclick={(e) => openLite(e)}
              onkeydown={(e) => openLite(e)}
            >{@html mdLite(snoozedCard.neededWhy)}</div>
          {/if}
          {#if actionErr}<p class="nc-err">{actionErr}</p>{/if}
          <button class="nc-defer" onclick={() => reopenNeeded(snoozedCard)}>Bring back</button>
          <button class="mini ghost" onclick={() => (showSnoozed = false)}>Back to Neededs</button>
        {:else if neededCard}
          <div class="nc-nav">
            <button
              class="mini"
              onclick={() => (neededIdx = stepIndex(neededIdx, -1, neededPile.length))}
              >←</button
            >
            <span class="nc-kicker">{clampIndex(neededIdx, neededPile.length) + 1} / {neededPile.length}</span>
            <button
              class="mini"
              onclick={() => (neededIdx = stepIndex(neededIdx, 1, neededPile.length))}
              >→</button
            >
          </div>
          <p class="nc-title">{neededCard.title}</p>
          {#if neededCard.neededWhy}
            <div
              class="nc-why md-lite"
              role="button"
              tabindex="0"
              onclick={(e) => openLite(e)}
              onkeydown={(e) => openLite(e)}
            >{@html mdLite(neededCard.neededWhy)}</div>
            {#if linkMsg}<p class="nc-why">{linkMsg}</p>{/if}
          {/if}
          {#if actionErr}<p class="nc-err">{actionErr}</p>{/if}
          {#if showActionApprove(neededCard.kind, neededCard.neededState, neededCard.title, neededCard.neededWhy ?? "")}
            <div class="nc-acts">
              <button class="nc-defer nc-act" onclick={() => approveAction(neededCard)}>Approve</button>
              <button class="nc-defer nc-act" onclick={() => dismissAction(neededCard)}>Dismiss</button>
            </div>
          {/if}
          <div class="nc-answer">
            <input
              bind:this={answerEl}
              bind:value={answerDraft}
              placeholder="Your answer…"
              aria-label="Your answer"
              onkeydown={(e) => {
                if (e.key === "Enter") answerNeeded(neededCard);
              }}
            />
          </div>
          <button class="nc-defer" onclick={() => laterNeeded(neededCard)}>Later</button>
        {:else}
          <p class="nc-why">All caught up.</p>
          <div class="nc-acts">
            {#if snoozedPile.length > 0}
              <button class="mini" onclick={() => (showSnoozed = true)}
                >Snoozed ({snoozedPile.length})</button
              >
            {/if}
            <button
              class="mini"
              onclick={() => {
                lpTab = "todo";
              }}>Todos ({todoPile.length})</button
            >
          </div>
        {/if}
      {:else if todoCard}
        <div class="nc-nav">
          <button class="mini" onclick={() => (todoIdx = stepIndex(todoIdx, -1, todoPile.length))}
            >←</button
          >
          <span class="nc-kicker">{clampIndex(todoIdx, todoPile.length) + 1} / {todoPile.length}</span>
          <button class="mini" onclick={() => (todoIdx = stepIndex(todoIdx, 1, todoPile.length))}
            >→</button
          >
        </div>
        <p class="nc-title">{todoCard.title}</p>
        {#if todoCard.notes}
          <div
            class="nc-why md-lite"
            role="button"
            tabindex="0"
            onclick={(e) => openLite(e)}
            onkeydown={(e) => openLite(e)}
          >{@html mdLite(todoCard.notes)}</div>
        {/if}
        {#if linkMsg}
          <p class="nc-why">{linkMsg}</p>
        {/if}
        <button class="nc-defer" onclick={() => completeTodo(todoCard)}>Done</button>
      {:else}
        <p class="nc-why">No todos.</p>
      {/if}
  </div>
</main>

<style>
  .nextwin {
    height: 100vh;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    color: var(--ink);
    background: var(--bg-fill, var(--panel-fill, var(--panel)));
    border: 1px solid var(--edge);
    border-radius: 12px;
    overflow: hidden;
  }
  .nc-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px 6px;
    cursor: grab;
  }
  .nc-body {
    flex: 1;
    min-height: 0;
    padding: 4px 12px 12px;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .nc-kicker {
    font-size: 0.68rem;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--dim);
  }
  .nc-tabs {
    display: flex;
    gap: 4px;
  }
  .nc-tab,
  .mini {
    font: inherit;
    font-size: 0.78rem;
    padding: 2px 8px;
    border-radius: 8px;
    border: 1px solid var(--edge);
    background: transparent;
    color: var(--ink);
    cursor: pointer;
  }
  .nc-tab.on,
  .mini.on {
    background: var(--panel-fill, var(--panel));
  }
  .mini.ghost {
    color: var(--dim);
  }
  .nc-title {
    margin: 0 0 4px;
    font-size: 0.92rem;
    line-height: 1.3;
    flex-shrink: 0;
  }
  .nc-why {
    margin: 0 0 6px;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    font-size: 0.82rem;
    color: var(--ink);
  }
  .nc-err {
    margin: 0 0 6px;
    font-size: 0.78rem;
    color: var(--ink);
  }
  .nc-nav {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 4px 0;
    flex-shrink: 0;
  }
  .nc-acts {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 4px;
  }
  .nc-answer {
    display: flex;
    gap: 6px;
    margin: 6px 0 4px;
    flex-shrink: 0;
  }
  .nc-answer input {
    flex: 1;
    min-width: 0;
    font: inherit;
    font-size: 0.92rem;
    padding: 8px 10px;
    border-radius: 10px;
    border: 1px solid var(--ink);
    background: var(--panel-fill, var(--panel));
    color: var(--ink);
  }
  .nc-defer {
    display: block;
    width: 100%;
    margin-top: 10px;
    padding: 8px 12px;
    font: inherit;
    font-size: 0.88rem;
    font-weight: 600;
    color: var(--ink);
    background: var(--panel-fill, var(--panel));
    border: 1px solid var(--ink);
    border-radius: 10px;
    cursor: pointer;
    flex-shrink: 0;
  }
  .nc-act {
    width: auto;
    flex: 1;
    margin-top: 4px;
  }
  .nc-defer:hover {
    background: var(--bg-fill, var(--panel));
  }
</style>
