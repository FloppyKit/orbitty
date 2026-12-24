<script lang="ts">
  // GO-ORBITTY-AGENT-CHAT (23). The per-seat chat in the expanded-companion
  // layout: the same column the main transcript uses (pageExpand survival +
  // dock.css classes), one thread per seat in <app data>/chats/<seat>.jsonl.
  // Sends go only where a send path exists (herdr primary, wake inbox
  // fallback); remote/watch seats are read-only with a one-line reason.
  // This component cannot change runners, flags or Developer mode.
  import { invoke } from "@tauri-apps/api/core";
  import { onDestroy, tick } from "svelte";
  import SeatGlyph from "./SeatGlyph.svelte";
  // @ts-expect-error Node's test runner needs the .ts suffix; the bundler flag for it is off.
  import { MAIN_SEAT, draftSnap, scrollPlan, turnMeta, type ScrollAction } from "./agentChat.ts";
  // @ts-expect-error Node's test runner needs the .ts suffix; the bundler flag for it is off.
  import { recallDraft, recallScroll, rememberDraft, rememberScroll } from "./pageExpand.svelte.ts";

  let { seat, label, onClose }: { seat: string; label: string; onClose: () => void } = $props();

  type Row = { role: string; text: string; via?: string };

  let rows = $state<Row[]>([]);
  let name = $state("");
  let route = $state("inbox");
  let note = $state("");
  let draft = $state("");
  let sending = $state(false);
  let logEl = $state<HTMLElement | null>(null);
  let fieldEl = $state<HTMLTextAreaElement | null>(null);
  let primed = $state(false);

  const readonlyReason =
    "read-only — this seat's thread is a mirrored copy; there is no send path to it yet";

  async function load(): Promise<void> {
    try {
      const v = await invoke<{ rows: Row[]; route: string; label: string; note?: string }>(
        "agent_chat_load",
        { seat },
      );
      rows = v.rows;
      route = v.route;
      if (typeof v.label === "string") name = v.label;
      note = v.note ?? "";
    } catch (e) {
      rows = [];
      note = `${e}`;
    }
  }

  // Seat switch reloads the thread; the survival slot is per seat.
  $effect(() => {
    void seat;
    primed = false;
    void load().then(() => {
      primed = true;
    });
  });

  // Draft + caret survive a seat switch / collapse / minimize (AC6).
  $effect(() => {
    const snap = recallDraft(seat);
    draft = snap ? snap.text : "";
    void tick().then(() => {
      if (fieldEl && snap) fieldEl.selectionStart = fieldEl.selectionEnd = snap.caret;
    });
  });

  async function applyScroll(act: ScrollAction): Promise<void> {
    await tick();
    if (!logEl) return;
    if (act.kind === "bottom") logEl.scrollTop = logEl.scrollHeight;
    else if (act.kind === "restore") logEl.scrollTop = act.top;
    // hold: the reader stays where they are — a reply never yanks the view.
  }

  // Mount restores the remembered spot; a reply follows only when the
  // reader was already at the bottom; an own send follows (AC6).
  $effect(() => {
    const n = rows.length;
    void n;
    if (!logEl || !primed) return;
    const el = logEl;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 4;
    const last = rows.length > 0 ? rows[rows.length - 1] : null;
    const ev = last?.role === "you" ? "ownSend" : "newReply";
    void applyScroll(scrollPlan(recallScroll(seat), ev, atBottom));
  });

  function newKey(): string {
    if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
      return crypto.randomUUID();
    }
    return `k-${Date.now()}-${Math.floor(Math.random() * 1e9).toString(36)}`;
  }

  async function send(): Promise<void> {
    const text = draft.trim();
    if (!text || sending) return;
    if (route === "readonly" || seat === MAIN_SEAT) return;
    sending = true;
    try {
      const v = await invoke<{ via: string; note: string }>("agent_chat_send", {
        seat,
        text,
        key: newKey(),
      });
      note = v.note;
      await load();
      await applyScroll({ kind: "bottom" });
    } catch (e) {
      note = `${e}`;
    } finally {
      sending = false;
    }
  }

  function onKey(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      rememberNow();
      onClose();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void send();
    }
  }

  // Collapse / hide / close: remember scroll + draft, forget nothing.
  function rememberNow(): void {
    if (logEl) rememberScroll(seat, logEl.scrollTop);
    rememberDraft(seat, draftSnap(fieldEl));
  }

  onDestroy(() => {
    rememberNow();
  });
</script>

<div class="achat">
  <div class="achat-head">
    <SeatGlyph seat={seat} label={name || label} />
    <span class="achat-title" title={name || label}>{name || label}</span>
    <button
      class="achat-x"
      type="button"
      aria-label="Close chat"
      title="Close chat"
      onclick={onClose}
    >
      ✕
    </button>
  </div>
  <div class="achat-log" bind:this={logEl}>
    {#each rows as r}
      {@const tags = turnMeta({ text: r.text })}
      <div class="achat-row" class:you={r.role === "you"} class:them={r.role !== "you"}>
        <p class="bub">{r.text}</p>
      </div>
      {#if tags.length}
        <div class="achat-chips" class:you={r.role === "you"}>
          {#each tags as t}<i>#{t}</i>{/each}
        </div>
      {/if}
    {/each}
  </div>
  {#if note}<div class="achat-note">{note}</div>{/if}
  {#if route === "readonly"}
    <div class="achat-ro">{readonlyReason}</div>
  {:else}
    <div class="achat-send">
      <textarea
        bind:this={fieldEl}
        bind:value={draft}
        rows="1"
        placeholder="To {name || label} — an inbox send is read on its next run, not a live reply"
        onkeydown={onKey}
      ></textarea>
      <button type="button" onclick={() => void send()} disabled={!draft.trim() || sending}>
        Send
      </button>
    </div>
  {/if}
</div>
