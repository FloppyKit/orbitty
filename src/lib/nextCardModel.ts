// Pure NextCard pile + cursor helpers. Newest-first matches planets_and_board.

export type CardLike = {
  id: string;
  kind?: string | null;
  status?: string | null;
  neededState?: string | null;
  dueAt?: number | null;
  lastTouchedAt?: number | null;
  createdAt: number;
};

function touchedAt(c: CardLike): number {
  return c.lastTouchedAt || c.createdAt;
}

function newestFirst<T extends CardLike>(cards: T[]): T[] {
  return [...cards].sort((a, b) => touchedAt(b) - touchedAt(a));
}

export function openNeededsNewestFirst<T extends CardLike>(
  cards: T[],
  nowSecs: number,
): T[] {
  return newestFirst(
    cards.filter((c) => {
      if (c.kind !== "needed") return false;
      if (c.neededState === "open") return true;
      if (c.neededState === "later") return (c.dueAt ?? 0) <= nowSecs;
      return false;
    }),
  );
}

export function snoozedNeededsNewestFirst<T extends CardLike>(
  cards: T[],
  nowSecs: number,
): T[] {
  return newestFirst(
    cards.filter(
      (c) =>
        c.kind === "needed" &&
        c.neededState === "later" &&
        (c.dueAt ?? 0) > nowSecs,
    ),
  );
}

export function activeTodosNewestFirst<T extends CardLike>(cards: T[]): T[] {
  return newestFirst(
    cards.filter(
      (c) => c.kind !== "needed" && c.kind !== "window" && c.status !== "done",
    ),
  );
}

export function clampIndex(idx: number, len: number): number {
  if (len <= 0) return 0;
  if (idx < 0) return 0;
  if (idx >= len) return len - 1;
  return idx;
}

export function stepIndex(idx: number, delta: number, len: number): number {
  if (len <= 1) return 0;
  const next = idx + delta;
  return ((next % len) + len) % len;
}
