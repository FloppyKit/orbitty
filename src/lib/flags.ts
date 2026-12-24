export type FlagReply = { on: boolean; source: string };

/** Pure parse of a `flags_get` reply. One page load memoizes `flagOn`. */
export function parseFlagReply(raw: unknown): FlagReply {
  if (raw === null || typeof raw !== "object") {
    throw new Error("flags_get: reply");
  }
  const rec = raw as { on?: unknown; source?: unknown };
  if (typeof rec.on !== "boolean") {
    throw new Error("flags_get: on");
  }
  if (typeof rec.source !== "string" || rec.source.length === 0) {
    throw new Error("flags_get: source");
  }
  return { on: rec.on, source: rec.source };
}

/** One event per `flags_set`, from `src-tauri/src/flags.rs`. */
export const FLAG_EVENT = "orbitty:flag-changed";

/** What the event carries: the id that changed and its new bit. */
export type FlagChange = { id: string; on: boolean };

export type FlagReader = (id: string) => Promise<boolean>;

/**
 * One promise per id for the life of the page. `forget` drops one id so the
 * next `flagOn` asks again. A failed read is dropped too: a rejection must not
 * stick for the whole page.
 */
export class FlagMemo {
  private memo = new Map<string, Promise<boolean>>();

  read(id: string, load: FlagReader): Promise<boolean> {
    const hit = this.memo.get(id);
    if (hit) return hit;
    const p = (async () => load(id))();
    this.memo.set(id, p);
    p.catch(() => {
      if (this.memo.get(id) === p) this.memo.delete(id);
    });
    return p;
  }

  forget(id: string): void {
    this.memo.delete(id);
  }

  clear(): void {
    this.memo.clear();
  }

  has(id: string): boolean {
    return this.memo.has(id);
  }
}

async function readFromApp(id: string): Promise<boolean> {
  const { invoke } = await import("@tauri-apps/api/core");
  const raw = await invoke("flags_get", { id });
  return parseFlagReply(raw).on;
}

const memo = new FlagMemo();
const watchers = new Set<(change: FlagChange) => void>();
let reader: FlagReader = readFromApp;
let wiring: Promise<void> | null = null;

/** Test seam. `null` puts the real `flags_get` reader back. */
export function setFlagReader(load: FlagReader | null): void {
  reader = load ?? readFromApp;
}

/** Test seam. Drops every memoized answer. */
export function clearFlagMemo(): void {
  memo.clear();
}

/**
 * Pure: check one event payload, drop that id from the memo, tell the
 * watchers. A malformed payload is ignored, never half-applied.
 */
export function applyFlagChange(raw: unknown): FlagChange | null {
  if (raw === null || typeof raw !== "object") return null;
  const rec = raw as { id?: unknown; on?: unknown };
  if (typeof rec.id !== "string" || rec.id.length === 0) return null;
  if (typeof rec.on !== "boolean") return null;
  const change: FlagChange = { id: rec.id, on: rec.on };
  memo.forget(change.id);
  for (const watch of watchers) {
    try {
      watch(change);
    } catch {
      /* one page's watcher must not starve the others */
    }
  }
  return change;
}

/** Subscribe once, on the first flag read. A failure retries next call. */
function wire(): void {
  if (wiring) return;
  wiring = (async () => {
    const { listen } = await import("@tauri-apps/api/event");
    await listen<FlagChange>(FLAG_EVENT, (event) => {
      applyFlagChange(event.payload);
    });
  })().catch(() => {
    wiring = null;
  });
}

/**
 * Read one flag. The first answer is memoized until a `flags_set` event drops
 * that id, so an open window hears a change without a relaunch.
 */
export async function flagOn(id: string): Promise<boolean> {
  wire();
  return memo.read(id, reader);
}

/**
 * For a page that shows something gated by a flag: read again when the id
 * changes. Returns the unsubscribe. No polling.
 */
export function onFlagChange(fn: (change: FlagChange) => void): () => void {
  wire();
  watchers.add(fn);
  return () => {
    watchers.delete(fn);
  };
}
