import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { ptrUpRelease } from "../src/lib/board/pagePointer.svelte.ts";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("pointer grab never captures the pointer", () => {
  const ptr = src("src/lib/board/pagePointer.svelte.ts");
  // setPointerCapture on the card is the bug: the held row is repainted
  // mid-grab and WebKit swallows the capture target's pointerup.
  assert.equal(ptr.includes("setPointerCapture"), false);
  // The window listeners are the release.
  assert.match(ptr, /window\.addEventListener\("pointerup", scope\.onPtrUp\)/);
});

test("pure release helper: over a column drops, outside ungrabs", () => {
  assert.equal(ptrUpRelease(true), "drop");
  assert.equal(ptrUpRelease(false), "ungrab");
});

test("pointer-up always releases a held grab", () => {
  const ptr = src("src/lib/board/pagePointer.svelte.ts");
  const start = ptr.indexOf("export function onPtrUp(");
  assert.notEqual(start, -1);
  const next = ptr.indexOf("\nexport function ", start + 10);
  const body = ptr.slice(start, next === -1 ? undefined : next);
  // Over a column (or the start strip) the grab drops; outside every
  // column it ungrabs — either way the grab is gone without Escape.
  assert.match(body, /if \(ptrUpRelease\(overColumn\) === "drop"\) scope\.dropGrab\(\);\s*\n\s*else scope\.ungrab\(\);/);
  assert.match(body, /overStart \|\| !!scope\.colAtPoint\(/);
  // The release must not depend on the pointer stream surviving.
  assert.match(body, /if \(!scope\.grabbedId\) return;/);
});

test("Escape ungrabs whenever a grab is held — no ptr.held gate", () => {
  const ptr = src("src/lib/board/pagePointer.svelte.ts");
  const start = ptr.indexOf("export function onPtrKey(");
  assert.notEqual(start, -1);
  const next = ptr.indexOf("\nexport function ", start + 10);
  const body = ptr.slice(start, next === -1 ? undefined : next);
  assert.equal(body.includes("held"), false);
  assert.equal(body.includes("ptr"), false);
  assert.match(body, /if \(e\.key !== "Escape" \|\| !scope\.grabbedId\) return;/);
  assert.match(body, /scope\.ungrab\(\)/);
});

test("the card is not HTML5-draggable — pointer grab is the only drag", () => {
  const cols = src("src/lib/board/Columns.svelte");
  assert.equal(cols.includes('draggable="true"'), false);
  // ondragstart must not also start a grab: it can only preventDefault.
  const ptr = src("src/lib/board/pagePointer.svelte.ts");
  const start = ptr.indexOf("export function onCardDragStart(");
  const next = ptr.indexOf("\nexport function ", start + 10);
  const body = ptr.slice(start, next === -1 ? undefined : next);
  assert.equal(body.includes("startGrab"), false);
  assert.match(body, /preventDefault/);
});

test("the floating row keeps pointer events; the ghost is a separate body child", () => {
  const cols = src("src/lib/board/Columns.svelte");

  // The only pointer-events:none in the board markup is the ghost, and
  // the ghost is its own element portaled to document.body — never the
  // node (or subtree) that received onpointerdown.
  const hits = cols.split("pointer-events:none").length - 1;
  assert.equal(hits, 1, "pointer-events:none must appear exactly once");
  const at = cols.indexOf("pointer-events:none");
  const tagStart = cols.lastIndexOf("<div", at);
  const tag = cols.slice(tagStart, cols.indexOf(">", at));
  assert.match(tag, /b-ghost/);
  assert.match(tag, /use:portalToBody/);
  assert.equal(tag.includes("onpointerdown"), false);

  // The node that receives onpointerdown (the article card) never
  // drops pointer events.
  const artStart = cols.indexOf("<article");
  const artTag = cols.slice(artStart, cols.indexOf("\n  >", artStart));
  assert.match(artTag, /onpointerdown/);
  assert.equal(artTag.includes("pointer-events:none"), false);

  // The held row hides instead of eating events.
  const rowStart = cols.indexOf('class="b-row"');
  const rowTag = cols.slice(cols.lastIndexOf("<div", rowStart), cols.indexOf(">", rowStart));
  assert.equal(rowTag.includes("pointer-events:none"), false);
  assert.match(rowTag, /style=\{floating \? "display:none" : undefined\}/);

  // The ghost escapes .rail.stage-shell's overflow: clip.
  assert.match(cols, /document\.body\.appendChild\(node\)/);
});
