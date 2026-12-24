<script lang="ts">
  import type { KanbanCard, Project, Tag } from "../persist";
  import { mdLiteLinkUrl, mdLiteKeyUrl } from "../mdLite";
  import { invoke } from "@tauri-apps/api/core";
  import {
    restoreConfirm,
    rowWords,
    skippedWords,
    when,
    who,
    type HistoryPage,
    type HistoryRow,
    type Plan,
  } from "../history/words";
  let linkUrl = $state("");
  let linkLabel = $state("");
  let linkFor = "";
  let goShow = $state(false);
  let goMsg = $state("");
  let goBusy = $state(false);
  let goFor = "";
  let {
    addTagToCard,
    agentName,
    agentShortcuts,
    attachChild,
    cardHasTag,
    childrenOf,
    dateInputValue,
    deleteSubtask,
    deleteTodo,
    detachChild,
    detailCard,
    displayTitle,
    dueInfo,
    focusCard,
    linkableTodos,
    livePlanetId,
    mdLite,
    menuRing,
    moveCard,
    newTagName = $bindable(),
    onEastSplitDown,
    openDetail,
    planetCss,
    planetDdOpen = $bindable(),
    previewEdit = $bindable(),
    previewWidth = $bindable(),
    projectName,
    projects,
    resetPreviewWidth,
    saveNotes,
    saveTitle,
    addCardLink,
    removeCardLink,
    openCardLink,
    openUrl,
    selected = $bindable(),
    setAgent,
    setDue,
    setPlanet,
    setRating,
    tags,
    toggleCardTag,
    toggleSubtask,
    undoThisTask,
    winFor,
  } = $props();

  $effect(() => {
    const id = detailCard?.id ?? "";
    if (id !== linkFor) {
      linkFor = id;
      linkUrl = "";
      linkLabel = "";
      histFor = "";
      histAsk = null;
      goMsg = "";
    }
  });

  $effect(() => {
    const card = detailCard;
    const id = card?.id ?? "";
    const title = card?.title ?? "";
    const column = card?.status ?? "";
    if (!id || card?.kind === "needed" || (column !== "todo" && column !== "doing")) {
      goShow = false;
      goFor = "";
      return;
    }
    if (!/\bGO-[A-Z0-9][-A-Z0-9]*\b/.test(title.toUpperCase().replace(/\?/g, " "))) {
      goShow = false;
      goFor = "";
      return;
    }
    goFor = id;
    let cancelled = false;
    invoke<{ show?: boolean }>("go_preview", { card: id, title, column })
      .then((v) => {
        if (!cancelled && goFor === id) goShow = !!v.show;
      })
      .catch(() => {
        if (!cancelled) goShow = false;
      });
    return () => {
      cancelled = true;
    };
  });

  async function startGo(card: { id: string }) {
    goBusy = true;
    goMsg = "";
    try {
      const v = await invoke<{ run_id?: string }>("go_start", { card: card.id });
      goMsg = v.run_id ? `run ${v.run_id}` : "started";
    } catch (e) {
      goMsg = String(e);
    } finally {
      goBusy = false;
    }
  }

  let histFor = $state("");
  let histRows = $state<HistoryRow[]>([]);
  let histAsk = $state<{ row: string; at: number; plan: Plan } | null>(null);
  let histErr = $state("");

  async function toggleHistory(card: KanbanCard) {
    histAsk = null;
    histErr = "";
    if (histFor === card.id) {
      histFor = "";
      return;
    }
    histFor = card.id;
    try {
      histRows = (await invoke<HistoryPage>("history_list", { card: card.id, limit: 50 })).rows;
    } catch (e) {
      histRows = [];
      histErr = String(e);
    }
  }

  async function askRestore(card: KanbanCard, row: HistoryRow) {
    histErr = "";
    try {
      const plan = await invoke<Plan>("history_plan", { to: row.id, card: card.id, removeAdded: false });
      histAsk = { row: row.id, at: row.at, plan };
    } catch (e) {
      histErr = String(e);
    }
  }

  async function restore(card: KanbanCard) {
    if (!histAsk) return;
    try {
      await invoke<Plan>("history_apply", { to: histAsk.row, card: card.id, removeAdded: false });
      histAsk = null;
      histRows = (await invoke<HistoryPage>("history_list", { card: card.id, limit: 50 })).rows;
    } catch (e) {
      histErr = String(e);
    }
  }

  function onLiteClick(e: MouseEvent) {
    const url = mdLiteLinkUrl(e.target);
    if (!url) return;
    e.preventDefault();
    e.stopPropagation();
    openUrl(url);
  }

  function onLiteKey(e: KeyboardEvent) {
    const url = mdLiteKeyUrl(e);
    if (!url) return;
    e.preventDefault();
    e.stopPropagation();
    openUrl(url);
  }
</script>

    <div
      class="mail-east-split"
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize preview"
      title="Drag to resize preview · double-click resets"
      onpointerdown={onEastSplitDown}
      ondblclick={resetPreviewWidth}
    ></div>
    <div class="k-east" style="width: {previewWidth}px">
    <aside class="k-detail" aria-label="Item details">
      <div class="k-preview-head">Preview:</div>
      {#if detailCard}
      {@const card = detailCard}
        {#if card.kind === "needed"}
          {@const npid = livePlanetId(card)}
          <p class="d-need-title">{card.title}</p>
          <label class="d-label">Planet</label>
          <div class="planet-dd">
            <button
              type="button"
              class="d-input planet-dd-btn"
              onclick={() => (planetDdOpen = !planetDdOpen)}
            >
              {#if npid}
                <span class="planet-chip" style="background: {planetCss(npid)}"></span>
                {projectName(npid)}
              {:else}
                Inbox
              {/if}
            </button>
            {#if planetDdOpen}
              <div class="planet-dd-list" role="listbox">
                <button
                  type="button"
                  class="planet-dd-opt"
                  onclick={() => {
                    setPlanet(card, "");
                    planetDdOpen = false;
                  }}
                >Inbox</button>
                {#each projects as p (p.id)}
                  <button
                    type="button"
                    class="planet-dd-opt"
                    onclick={() => {
                      setPlanet(card, p.id);
                      planetDdOpen = false;
                    }}
                  >
                    <span class="planet-chip" style="background: {planetCss(p.id)}"></span>
                    {p.name}
                  </button>
                {/each}
              </div>
            {/if}
          </div>
          {#if card.neededWhy}
            <div class="kn-why md-lite" role="button" tabindex="0" onclick={onLiteClick} onkeydown={onLiteKey}>{@html mdLite(card.neededWhy)}</div>
          {/if}
        {:else}
        {#if !previewEdit}
          {@const pid = livePlanetId(card)}
          {@const due = dueInfo(card)}
          <div class="d-read-top">
            <h3 class="d-need-title">{displayTitle(card)}</h3>
            {#if goShow}
              <button type="button" class="mini" disabled={goBusy} onclick={() => startGo(card)}>Go</button>
            {/if}
            <button type="button" class="mini" class:active={histFor === card.id} onclick={() => toggleHistory(card)}>History</button>
            <button type="button" class="mini" onclick={() => (previewEdit = true)}>Edit</button>
          </div>
          {#if goMsg}
            <p class="d-hint">{goMsg}</p>
          {/if}
          {#if histFor === card.id}
            <div class="d-links">
              {#each histRows as row (row.id)}
                <div class="d-linkrow">
                  <span class="d-read-line">{when(row.at)} · {who(row.actor)} · {rowWords(row)}</span>
                  <button type="button" class="mini" onclick={() => askRestore(card, row)}>Restore to this</button>
                </div>
                {#if histAsk?.row === row.id}
                  <p class="d-hint">{restoreConfirm(when(histAsk.at), histAsk.plan)}</p>
                  {#each histAsk.plan.skipped as s (s.id)}
                    <p class="d-hint">{skippedWords(s)}</p>
                  {/each}
                  <div class="d-linkrow">
                    <button type="button" class="mini" onclick={() => restore(card)}>Restore</button>
                    <button type="button" class="mini ghost" onclick={() => (histAsk = null)}>Cancel</button>
                  </div>
                {/if}
              {:else}
                <p class="d-hint">No history for this card yet.</p>
              {/each}
              {#if histErr}
                <p class="d-hint">{histErr}</p>
              {/if}
            </div>
          {/if}
          {#if pid}
            <p class="d-read-line">
              <span class="planet-chip" style="background: {planetCss(pid)}"></span>
              {projectName(pid)}
            </p>
          {:else}
            <p class="d-read-line dim">Inbox</p>
          {/if}
          {#if agentName(card)}
            <p class="d-read-line">{agentName(card)}</p>
          {/if}
          {#if card.rating}
            <p class="d-read-line">Rating {card.rating}</p>
          {/if}
          {#if card.notes}
            <div class="d-read-notes md-lite" role="button" tabindex="0" onclick={onLiteClick} onkeydown={onLiteKey}>{@html mdLite(card.notes)}</div>
          {/if}
          {#if due}
            <p class="d-read-line" class:overdue={due.overdue}>{due.label}</p>
          {/if}
          {#if childrenOf(card.id).length}
            <ul class="d-read-subs">
              {#each childrenOf(card.id) as kid (kid.id)}
                <li class:strike={kid.status === "done"}>{kid.title}</li>
              {/each}
            </ul>
          {/if}
          {#if (card.tagIds ?? []).length}
            <div class="d-tags">
              {#each tags.filter((t: Tag) => cardHasTag(card, t.id)) as t (t.id)}
                <span class="mini active">{t.name}</span>
              {/each}
            </div>
          {/if}
        {:else}
        <div class="d-read-top">
          <span class="d-label" style="margin:0">Edit</span>
          <div class="d-edit-acts">
            {#if card.kind !== "window" && card.kind !== "needed"}
              <button
                type="button"
                class="d-trash"
                class:mkey-sel={menuRing.activeId === "d-trash"}
                data-mkey="d-trash"
                onclick={() => deleteTodo(card)}
                aria-label="Delete to-do"
                title="Delete this to-do — does not mark it done"
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
                  <path d="M4 7h16" stroke-linecap="round"/>
                  <path d="M9 7V5h6v2"/>
                  <path d="M6 7l1 13h10l1-13"/>
                  <path d="M10 11v6M14 11v6" stroke-linecap="round"/>
                </svg>
              </button>
            {/if}
            <button type="button" class="mini ghost" onclick={() => (previewEdit = false)}>Done</button>
          </div>
        </div>
        <label class="d-label" for="d-name">Title</label>
        <input
          id="d-name"
          class="d-input"
          class:mkey-sel={menuRing.activeId === "d-title"}
          data-mkey="d-title"
          value={card.title}
          onchange={(e) => saveTitle(card, e.currentTarget.value)}
          required
        />

        <label class="d-label" for="d-planet">Planet</label>
        <select
          id="d-planet"
          class="d-input"
          class:mkey-sel={menuRing.activeId === "d-planet"}
          data-mkey="d-planet"
          value={livePlanetId(card) ?? ""}
          onchange={(e) => setPlanet(card, e.currentTarget.value)}
        >
          <option value="">Inbox</option>
          {#each projects as p (p.id)}
            <option value={p.id}>{p.name}</option>
          {/each}
        </select>

        <label class="d-label" for="d-agent">Agent</label>
        <select
          id="d-agent"
          class="d-input"
          class:mkey-sel={menuRing.activeId === "d-agent"}
          data-mkey="d-agent"
          value={card.assignedAgentId ?? ""}
          onchange={(e) => setAgent(card, e.currentTarget.value)}
        >
          <option value="">None</option>
          {#each agentShortcuts as a (a.id)}
            <option value={a.id}>{a.name}</option>
          {/each}
        </select>

        {#if card.taskId}
          <button
            type="button"
            class="mini"
            onclick={() => undoThisTask(card)}
            title="Restore this planet's workspace root to the snapshot taken when the task started"
          >Undo this task</button>
        {/if}

        <label class="d-label" for="d-notes">Notes</label>
        <textarea
          id="d-notes"
          class="d-input d-textarea d-notes-lg"
          class:mkey-sel={menuRing.activeId === "d-notes"}
          data-mkey="d-notes"
          rows="10"
          placeholder="Add notes…"
          value={card.notes ?? ""}
          onchange={(e) => saveNotes(card, e.currentTarget.value)}
        ></textarea>

        <span class="d-label">Rating</span>
        <div class="d-diff" role="group" aria-label="Rating 1 to 7">
          {#each [1, 2, 3, 4, 5, 6, 7] as n}
            <button
              type="button"
              class="mini"
              class:active={card.rating === n}
              class:mkey-sel={menuRing.activeId === `d-rate-${n}`}
              data-mkey={`d-rate-${n}`}
              aria-pressed={card.rating === n}
              onclick={() => setRating(card, card.rating === n ? null : n)}
            >{n}</button>
          {/each}
        </div>

        <label class="d-label" for="d-due">Due date</label>
        <div class="d-duerow">
          <input
            id="d-due"
            class="d-input"
            class:mkey-sel={menuRing.activeId === "d-due"}
            data-mkey="d-due"
            type="date"
            value={dateInputValue(card)}
            onchange={(e) => setDue(card, e.currentTarget.value)}
          />
          {#if card.dueAt}
            <button
              class="mini ghost"
              class:mkey-sel={menuRing.activeId === "d-due-clear"}
              data-mkey="d-due-clear"
              onclick={() => setDue(card, "")}>Clear</button
            >
          {/if}
        </div>

        <span class="d-label">Subtasks</span>
        <ul class="d-subs">
          {#each childrenOf(card.id) as kid (kid.id)}
            <li class="d-sub">
              <button
                class="k-check"
                class:checked={kid.status === "done"}
                onclick={() => moveCard(kid, kid.status === "done" ? "todo" : "done")}
                aria-label={kid.status === "done" ? "Reopen subtask" : "Complete subtask"}
              >{kid.status === "done" ? "✓" : ""}</button>
              <button
                type="button"
                class="d-subtitle"
                class:strike={kid.status === "done"}
                onclick={() => openDetail(kid)}
              >{kid.title}</button>
              <button
                class="d-del"
                onclick={() => detachChild(kid.id)}
                aria-label="Unlink subtask"
                title="Unlink — stays a to-do">×</button
              >
            </li>
          {/each}
          {#each card.subtasks ?? [] as sub (sub.id)}
            <li class="d-sub">
              <button
                class="k-check"
                class:checked={sub.done}
                class:mkey-sel={menuRing.activeId === `d-sub-check-${sub.id}`}
                data-mkey={`d-sub-check-${sub.id}`}
                onclick={() => toggleSubtask(card, sub.id)}
                aria-label={sub.done ? "Reopen subtask" : "Complete subtask"}
                title={sub.done ? "Reopen" : "Complete"}>{sub.done ? "✓" : ""}</button
              >
              <span class="d-subtitle" class:strike={sub.done}>{sub.title}</span>
              <button
                class="d-del"
                class:mkey-sel={menuRing.activeId === `d-sub-del-${sub.id}`}
                data-mkey={`d-sub-del-${sub.id}`}
                onclick={() => deleteSubtask(card, sub.id)}
                aria-label="Delete subtask"
                title="Delete">×</button
              >
            </li>
          {/each}
          {#if childrenOf(card.id).length === 0 && !(card.subtasks ?? []).length}
            <li class="d-hint">No subtasks yet — tag a to-do below.</li>
          {/if}
        </ul>
        {#if linkableTodos(card).length > 0}
          <select
            class="d-input"
            aria-label="Tag an existing to-do as a subtask"
            onchange={(e) => {
              attachChild(card, e.currentTarget.value);
              e.currentTarget.value = "";
            }}
          >
            <option value="">Tag a to-do as subtask…</option>
            {#each linkableTodos(card) as t (t.id)}
              <option value={t.id}>{t.title}</option>
            {/each}
          </select>
        {/if}

        <span class="d-label">Tags</span>
        {#if tags.length > 0}
          <div class="d-tags">
            {#each tags as t (t.id)}
              <button
                class="mini"
                class:active={cardHasTag(card, t.id)}
                class:mkey-sel={menuRing.activeId === `d-tag-${t.id}`}
                data-mkey={`d-tag-${t.id}`}
                aria-pressed={cardHasTag(card, t.id)}
                onclick={() => toggleCardTag(card, t.id)}>{t.name}</button
              >
            {/each}
          </div>
        {/if}
        <div class="d-subadd">
          <input
            class="d-input"
            class:mkey-sel={menuRing.activeId === "d-tag-new"}
            data-mkey="d-tag-new"
            bind:value={newTagName}
            placeholder="New tag"
            onkeydown={(e) => e.key === "Enter" && addTagToCard(card, newTagName)}
          />
          <button
            class="mini"
            onclick={() => addTagToCard(card, newTagName)}>Add</button
          >
        </div>

        {#if card.kind === "window" || card.windowId}
          {@const w = winFor(card)}
          <span class="d-label">Linked window</span>
          <div class="d-win">
            {#if w?.iconBase64}
              <img class="k-icon" src="data:image/png;base64,{w.iconBase64}" alt="" />
            {/if}
            <span class="d-winname" title={displayTitle(card)}>
              {card.windowId ? displayTitle(card) : "Not linked"}
            </span>
            {#if w}
              <button
                class="mini"
                class:mkey-sel={menuRing.activeId === "d-win-focus"}
                data-mkey="d-win-focus"
                onclick={() => focusCard(card)}>Focus</button
              >
            {/if}
          </div>
          <p class="d-hint">Window links are made by claiming in the rail — read-only here.</p>
        {/if}
        {/if}
        <span class="d-label">Links</span>
        <div class="d-links">
          {#each card.links ?? [] as link, i (link.url)}
            <div class="d-linkrow">
              <button
                type="button"
                class="d-linkopen"
                title={link.url}
                onclick={() => openCardLink(card, i)}
              >{link.label || link.url}</button>
              <button
                type="button"
                class="mini ghost"
                aria-label="Remove link"
                title="Remove link"
                onclick={() => removeCardLink(card, link.url)}>×</button>
            </div>
          {:else}
            <p class="d-hint">No links yet.</p>
          {/each}
          <div class="d-linkadd">
            <!-- Paths/URLs, not prose: no autocorrect / auto-capital
                 ("users" → "Users", "~/" mangled) and no spell squiggles. -->
            <input
              class="d-input"
              placeholder="https://…, /path, ~/path or file:///…"
              title="Accepts https://…, file:///…, /absolute/path or ~/path"
              aria-label="Link URL"
              type="text"
              autocomplete="off"
              autocorrect="off"
              autocapitalize="off"
              spellcheck="false"
              bind:value={linkUrl}
              onkeydown={(e) => {
                if (e.key === "Enter") {
                  addCardLink(card, linkUrl, linkLabel);
                  linkUrl = "";
                  linkLabel = "";
                }
              }}
            />
            <input
              class="d-input"
              placeholder="Label (optional)"
              aria-label="Link label"
              bind:value={linkLabel}
            />
            <button
              type="button"
              class="mini"
              onclick={() => {
                addCardLink(card, linkUrl, linkLabel);
                linkUrl = "";
                linkLabel = "";
              }}>Add link</button>
          </div>
        </div>
        {/if}
      {:else}
        <p class="d-hint">Highlight a row to preview it here.</p>
      {/if}
    </aside>
    </div>
