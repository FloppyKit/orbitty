/**
 * GO-ORBITTY-COMPANION-EXPANDED 27p-b2 (R5). Pure thread routing for the
 * expanded companion's agent switch. No Svelte, no invoke, no DOM: the
 * UI and the tests share this table.
 *
 * THREAD RULE (Matt 2026-10-31): in expanded mode each board agent has
 * its own thread — 23's `<app data>/chats/<seat>.jsonl` — while
 * Orbitty's main agent keeps the one persistent thread
 * (`companion.turns`) that never forks or resets. `threadPick` is the
 * one place that decides which thread a pick means; `seatMarks` is the
 * one place that builds the switcher list. Neither reads or writes a
 * thread — the page only routes a pick.
 */

// @ts-expect-error Node's test runner needs the .ts suffix; the bundler flag for it is off.
import { MAIN_SEAT } from "./agentChat.ts";

/**
 * R5. The thread a pick shows: "main" = the one main thread (never
 * forked, never reset); any other seat = that agent's own thread.
 * The main seat id and an honest isMain both mean main — the main
 * thread has no seat file and can never be picked as one.
 */
export function threadPick(
  seat: string | null,
  isMain: boolean,
): "main" | { seat: string } {
  if (isMain || !seat || seat === MAIN_SEAT) return "main";
  return { seat };
}

export interface SeatMark {
  seat: string;
  label: string;
}

/** The label a mark shows: the board card's title, else the seat id. */
export function seatLabel(
  seat: string,
  cards: readonly { id: string; title?: string }[],
): string {
  const card = seat.startsWith("agent:")
    ? cards.find((c) => c.id === seat.slice("agent:".length))
    : undefined;
  const title = card?.title?.trim();
  return title || seat;
}

/**
 * The switcher list: one mark per board agent — the seat doors merged
 * and deduped, the main agent never in it (its mark is separate and
 * fixed). A seat with no card yet still shows; its label falls back to
 * the seat id until the card lands.
 */
export function seatMarks(
  doorSeats: readonly string[],
  runSeats: readonly string[],
  cards: readonly { id: string; title?: string }[],
): SeatMark[] {
  const out: SeatMark[] = [];
  const seen = new Set<string>();
  for (const seat of [...doorSeats, ...runSeats]) {
    if (!seat || seat === MAIN_SEAT || seen.has(seat)) continue;
    seen.add(seat);
    out.push({ seat, label: seatLabel(seat, cards) });
  }
  return out;
}
