import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  activeTodosNewestFirst,
  clampIndex,
  openNeededsNewestFirst,
  snoozedNeededsNewestFirst,
  stepIndex,
  type CardLike,
} from "../src/lib/nextCardModel.ts";

function card(partial: Partial<CardLike> & Pick<CardLike, "id" | "createdAt">): CardLike {
  return {
    kind: "needed",
    status: "todo",
    neededState: "open",
    dueAt: null,
    lastTouchedAt: partial.createdAt,
    ...partial,
  };
}

test("openNeededsNewestFirst is newest-first and due snoozes reopen", () => {
  const now = 1_000;
  const cards: CardLike[] = [
    card({ id: "old", createdAt: 10, lastTouchedAt: 10 }),
    card({ id: "fresh", createdAt: 20, lastTouchedAt: 80 }),
    card({ id: "due", createdAt: 30, lastTouchedAt: 40, neededState: "later", dueAt: 900 }),
    card({ id: "future", createdAt: 50, lastTouchedAt: 90, neededState: "later", dueAt: 2_000 }),
    card({ id: "todo", kind: "todo", createdAt: 99, lastTouchedAt: 99 }),
    card({ id: "answered", createdAt: 70, lastTouchedAt: 70, neededState: "answered" }),
  ];
  const snapshot = JSON.stringify(cards);
  const open = openNeededsNewestFirst(cards, now);
  assert.deepEqual(
    open.map((c) => c.id),
    ["fresh", "due", "old"],
  );
  assert.equal(JSON.stringify(cards), snapshot, "does not mutate cards");
});

test("snoozedNeededsNewestFirst keeps future laters only", () => {
  const now = 1_000;
  const cards: CardLike[] = [
    card({ id: "due", createdAt: 1, lastTouchedAt: 50, neededState: "later", dueAt: 900 }),
    card({ id: "a", createdAt: 2, lastTouchedAt: 20, neededState: "later", dueAt: 1_500 }),
    card({ id: "b", createdAt: 3, lastTouchedAt: 80, neededState: "later", dueAt: 2_000 }),
    card({ id: "open", createdAt: 4, lastTouchedAt: 90, neededState: "open" }),
  ];
  const snapshot = JSON.stringify(cards);
  const snoozed = snoozedNeededsNewestFirst(cards, now);
  assert.deepEqual(
    snoozed.map((c) => c.id),
    ["b", "a"],
  );
  assert.equal(JSON.stringify(cards), snapshot);
});

test("activeTodosNewestFirst skips needed, window, and done", () => {
  const cards: CardLike[] = [
    card({ id: "need", kind: "needed", createdAt: 9, lastTouchedAt: 9 }),
    card({ id: "win", kind: "window", status: "doing", createdAt: 8, lastTouchedAt: 8 }),
    card({ id: "done", kind: "todo", status: "done", createdAt: 7, lastTouchedAt: 7 }),
    card({ id: "old-todo", kind: "todo", status: "todo", createdAt: 1, lastTouchedAt: 1 }),
    card({ id: "new-todo", kind: "todo", status: "doing", createdAt: 2, lastTouchedAt: 5 }),
  ];
  const snapshot = JSON.stringify(cards);
  const todos = activeTodosNewestFirst(cards);
  assert.deepEqual(
    todos.map((c) => c.id),
    ["new-todo", "old-todo"],
  );
  assert.equal(JSON.stringify(cards), snapshot);
});

test("clampIndex and stepIndex wrap without mutating", () => {
  assert.equal(clampIndex(-3, 4), 0);
  assert.equal(clampIndex(9, 4), 3);
  assert.equal(clampIndex(1, 4), 1);
  assert.equal(clampIndex(0, 0), 0);
  assert.equal(stepIndex(0, 1, 1), 0);
  assert.equal(stepIndex(0, 1, 0), 0);
  assert.equal(stepIndex(0, 1, 3), 1);
  assert.equal(stepIndex(2, 1, 3), 0);
  assert.equal(stepIndex(0, -1, 3), 2);
  assert.equal(stepIndex(1, -1, 3), 0);
});

test("NextCard.svelte uses Rust needed commands and no todo auto-trap", () => {
  const src = readFileSync(new URL("../src/lib/NextCard.svelte", import.meta.url), "utf8");
  assert.match(src, /invoke\("needed_answer"/);
  assert.match(src, /invoke\("needed_later"/);
  assert.match(src, /invoke\("needed_reopen"/);
  assert.match(src, /showActionApprove/);
  assert.equal(
    src.includes('if (lpTab === "needed" && !neededCard && todoCard) lpTab = "todo"'),
    false,
  );
  assert.equal(src.includes(">Launchpad<"), false);
  assert.equal(src.includes(">STARS<"), false);
  assert.equal(src.includes(">Planets<"), false);
  assert.equal(src.includes("list_windows"), false);
  assert.match(src, /Needed \(/);
  assert.match(src, /Todos \(/);
});
