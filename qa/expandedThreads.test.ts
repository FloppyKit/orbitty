// 27p-b2 R5: in expanded mode each agent has its own thread; Orbitty's
// main agent keeps the one persistent thread that never forks or resets.
// Pure tables first (threadPick + seatMarks), scan guards the wiring.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { MAIN_SEAT } from "../src/lib/companion/agentChat.ts";
import { seatMarks, threadPick } from "../src/lib/companion/threadPick.ts";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

/** Brace body starting at `{`, skipping comments and strings. */
function braceBody(file: string, open: number): string {
  let i = open;
  let depth = 0;
  while (i < file.length) {
    const c = file[i];
    const n = file[i + 1];
    if (c === "/" && n === "/") {
      const nl = file.indexOf("\n", i);
      i = nl < 0 ? file.length : nl + 1;
      continue;
    }
    if (c === "/" && n === "*") {
      const end = file.indexOf("*/", i + 2);
      i = end < 0 ? file.length : end + 2;
      continue;
    }
    if (c === '"') {
      i++;
      while (i < file.length && file[i] !== '"') {
        if (file[i] === "\\") i += 2;
        else i++;
      }
      i++;
      continue;
    }
    if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) return file.slice(open, i + 1);
    }
    i++;
  }
  throw new Error("unbalanced brace");
}

/** Brace body of `function name`, skipping comments and strings. */
function tsFn(file: string, name: string): string {
  const key = `function ${name}`;
  const at = file.indexOf(key);
  assert.ok(at >= 0, key);
  const open = file.indexOf("{", at);
  assert.ok(open > at, key);
  return braceBody(file, open);
}

test("thread_pick_table", () => {
  // Main agent, however the pick says it: the one main thread.
  assert.equal(threadPick(MAIN_SEAT, true), "main");
  assert.equal(threadPick(null, true), "main");
  assert.equal(threadPick("", true), "main");
  assert.equal(threadPick(MAIN_SEAT, false), "main");
  assert.equal(threadPick("agent:c-1", true), "main");
  // Any other seat: that agent's own thread, never the main one.
  assert.deepEqual(threadPick("agent:c-1", false), { seat: "agent:c-1" });
  assert.deepEqual(threadPick("remote:xyz", false), { seat: "remote:xyz" });
  assert.deepEqual(threadPick("watch:abc", false), { seat: "watch:abc" });
});

test("seat_marks_table", () => {
  const cards = [
    { id: "c-1", title: "Cook seat" },
    { id: "c-2", title: "  " },
  ];
  // Deduped across both doors, main never listed, empty never listed.
  const marks = seatMarks(
    ["agent:c-1", "agent:c-1", MAIN_SEAT, "", "agent:c-3"],
    ["agent:c-2"],
    cards,
  );
  assert.deepEqual(marks, [
    // Label = the board card's title as shown; a seat with no card (or
    // a blank title) falls back to the seat id until its card lands.
    { seat: "agent:c-1", label: "Cook seat" },
    { seat: "agent:c-3", label: "agent:c-3" },
    { seat: "agent:c-2", label: "agent:c-2" },
  ]);
  // A mirror seat still gets its mark (clickable read-only thread).
  assert.deepEqual(seatMarks(["remote:xyz"], [], []), [
    { seat: "remote:xyz", label: "remote:xyz" },
  ]);
});

test("seat_column_scan", () => {
  const page = src("src/lib/CompanionPage.svelte");
  const colStart = page.indexOf('<div class="seatcol"');
  assert.ok(colStart > 0, "the switcher column exists");
  const guard = page.lastIndexOf("{#if expanded}", colStart);
  assert.ok(guard > 0, "the column is expanded-only");
  assert.ok(
    page.lastIndexOf("{/if}", colStart) < guard,
    "the column sits directly inside its expanded guard",
  );
  const col = page.slice(colStart, page.indexOf("{/if}", colStart));
  // The main mark is fixed and first; a click routes through pickThread.
  assert.match(col, /<SeatGlyph seat=\{MAIN_SEAT\} label="Orbitty"/);
  assert.match(col, /onclick=\{\(\) => pickThread\(null, true\)\}/);
  assert.match(col, /onclick=\{\(\) => pickThread\(m\.seat, false\)\}/);
  assert.match(col, /class:on=\{!chatSeat\}/);
  assert.match(col, /class:on=\{chatSeat === m\.seat\}/);
  assert.equal(col.includes("turns"), false, "the column never touches the main thread");
  // Marks are 23's letter discs — no new faces.
  const low = col.toLowerCase();
  for (const w of [/\beyes?\b/, /\bmouths?\b/, /\bsmil/, /\bface(?!_seed)\b/]) {
    assert.ok(!w.test(low), `no new faces: ${w}`);
  }
  // Static labels stay plain: no rail / host / seat words (dynamic
  // labels are the board card titles, checked by the table above).
  for (const m of col.matchAll(/(?:aria-label|title)="([^"]*)"/g)) {
    assert.ok(!/\b(rail|host|seat)\b/i.test(m[1]), `label: ${m[1]}`);
  }
  // Routing: the pure table decides; main closes, a seat opens.
  const pick = tsFn(page, "pickThread");
  assert.match(pick, /threadPick\(/);
  assert.match(pick, /closeAgentChat\(\)/);
  assert.match(pick, /openAgentChat\(pick\.seat\)/);
  assert.doesNotMatch(pick, /turns/);
});

test("seat_turns_never_in_main", () => {
  // 23 seals the Rust side (agent_chat never touches companion.turns);
  // b2's half: both switcher paths in the page never assign, clear or
  // append `turns`, so a seat visit cannot write into the main thread.
  const page = src("src/lib/CompanionPage.svelte");
  const close = tsFn(page, "closeAgentChat");
  assert.match(close, /chatSeat = null/);
  assert.doesNotMatch(close, /turns/);
  const open = tsFn(page, "openAgentChat");
  assert.match(open, /agent_chat_load/);
  assert.doesNotMatch(open, /turns/);
  assert.doesNotMatch(page, /turns\s*=\s*\[\]/);
  // The mount stays 23's shape: a seat chat owns the column, the main
  // dock (and its composer) mounts only outside it.
  const agentAt = page.indexOf("<AgentChat");
  const chatIfAt = page.indexOf("{#if chatSeat}");
  const elseAt = page.indexOf("{:else}", chatIfAt);
  const dockAt = page.indexOf("<CompanionDock");
  assert.ok(chatIfAt >= 0 && chatIfAt < agentAt && elseAt > agentAt);
  assert.ok(dockAt > elseAt, "the main dock mounts only outside a seat chat");
});

test("main_last40_byte_equal_after_seat_visits", () => {
  // Source-scan half of the byte-equal check (the D4 dogfood run is the
  // other half): between a seat pick and the main pick nothing forks,
  // clears or resets the main thread — `turns` is only ever rewritten
  // wholesale by loadState's persisted rows (the same lines) or grown
  // by the main composer's own send, both outside the seat path.
  const page = src("src/lib/CompanionPage.svelte");
  for (const name of ["closeAgentChat", "openAgentChat", "pickThread", "refreshSeats"]) {
    assert.doesNotMatch(tsFn(page, name), /turns/, `${name} never touches turns`);
  }
  // And the main thread's only writers stay the two today already had:
  // loadState (persisted truth) + sendLine (the main composer).
  const pageExpand = src("src/lib/companion/pageExpand.svelte.ts");
  const load = tsFn(pageExpand, "loadState");
  assert.match(load, /scope\.turns = incoming/);
  assert.doesNotMatch(load, /turns\s*=\s*\[\]/);
  const pageNeeded = src("src/lib/companion/pageNeeded.svelte.ts");
  const send = tsFn(pageNeeded, "sendLine");
  assert.match(send, /turns/);
  assert.doesNotMatch(send, /turns\s*=\s*\[\]/);
  assert.doesNotMatch(send, /\.turns\.clear\(/);
});
