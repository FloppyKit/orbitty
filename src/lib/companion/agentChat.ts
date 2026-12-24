/**
 * GO-ORBITTY-AGENT-CHAT pure helpers.
 *
 * No Svelte, no invoke, no DOM: everything here is a table the UI and the
 * tests can share. The send route table is AC4, the glyph is AC2 (hue from
 * a stable hash of the seat id until 09p feeds face_seed), scrollPlan and
 * draftSnap are the folded EXPANDED K3/K4 survival bits (AC6), turnMeta is
 * the folded K8 microtag seam (AC7) and reuses the shipped microtag
 * `normalize` (GO 8), never its own rules.
 */

// @ts-expect-error Node's test runner needs the .ts suffix; the bundler flag for it is off.
import { normalize } from "../microtags.ts";

/** The one main Orbitty agent seat. Its thread is companion.turns, forever. */
export const MAIN_SEAT = "orbitty";

export type SendRoute = "companion" | "backend" | "inbox" | "readonly";

/**
 * AC4. A picked companion backend (CompanionDock pickAgent) rides today's
 * door even on the main seat; the main seat otherwise keeps the companion
 * send; remote/watch seats are read-only (a mirror is a copy, not a send
 * path); every other seat goes to its wake inbox.
 */
export function sendRoute(seat: string, pickedBackend: string | null): SendRoute {
  if (pickedBackend) return "backend";
  if (seat === MAIN_SEAT) return "companion";
  if (seat.startsWith("remote:") || seat.startsWith("watch:")) return "readonly";
  return "inbox";
}

/** FNV-1a 64 over the seat id. Stable across launches, no state. */
export function seedFor(seat: string): bigint {
  let h = 0xcbf29ce484222325n;
  for (let i = 0; i < seat.length; i++) {
    h ^= BigInt(seat.charCodeAt(i) & 0xffff);
    h = BigInt.asUintN(64, h * 0x100000001b3n);
  }
  return h;
}

/**
 * AC2 glyph: 1-2 initials from the label on a hue from the seat's seed.
 * Letters and a disc color only — the disc itself is drawn in SeatGlyph.
 */
export function glyphFor(label: string, seed: bigint): { text: string; hue: number } {
  const words = label.trim().split(/\s+/).filter((w) => /[a-z0-9]/i.test(w));
  let text: string;
  if (words.length === 0) text = "?";
  else if (words.length === 1) text = words[0].slice(0, 1);
  else text = words[0].slice(0, 1) + words[words.length - 1].slice(0, 1);
  return { text: text.toUpperCase(), hue: Number(seed % 360n) };
}

export interface ScrollMem {
  top: number;
}

export type ScrollAction =
  | { kind: "restore"; top: number }
  | { kind: "bottom" }
  | { kind: "hold" };

/**
 * AC6 scroll plan. Mount restores a remembered position (bottom on first
 * open), your own send follows to the bottom, a reply only follows when
 * you were already at the bottom — otherwise the view holds still.
 */
export function scrollPlan(
  prev: ScrollMem | null,
  ev: "mount" | "newReply" | "ownSend",
  atBottom: boolean,
): ScrollAction {
  if (ev === "mount") return prev ? { kind: "restore", top: prev.top } : { kind: "bottom" };
  if (ev === "ownSend") return { kind: "bottom" };
  return atBottom ? { kind: "bottom" } : { kind: "hold" };
}

export interface DraftMem {
  text: string;
  caret: number;
}

/** AC6: snapshot the composer (text + caret) so a flip cannot eat a draft. */
export function draftSnap(
  el: { value: string; selectionStart: number | null } | null,
): DraftMem {
  if (!el) return { text: "", caret: 0 };
  return { text: el.value, caret: el.selectionStart ?? el.value.length };
}

/**
 * AC7 microtag seam: the `#tags` in one turn, through the shipped
 * `normalize` (empty when none survive). Rendered as chips after the turn.
 */
export function turnMeta(turn: { text: string }): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const m of turn.text.matchAll(/(?:^|\s)#([^\s#]+)/g)) {
    const raw = m[1].replace(/[.,;:!?]+$/, "");
    const n = normalize(raw);
    if (n === null || seen.has(n)) continue;
    seen.add(n);
    out.push(n);
  }
  return out;
}
