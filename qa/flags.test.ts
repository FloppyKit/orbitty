import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  applyFlagChange,
  clearFlagMemo,
  flagOn,
  FlagMemo,
  onFlagChange,
  parseFlagReply,
  setFlagReader,
  type FlagChange,
} from "../src/lib/flags.ts";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("flags_get reply parses on and source", () => {
  assert.deepEqual(parseFlagReply({ on: true, source: "default" }), {
    on: true,
    source: "default",
  });
  assert.deepEqual(parseFlagReply({ on: false, source: "env" }), {
    on: false,
    source: "env",
  });
  assert.deepEqual(parseFlagReply({ on: true, source: "auto-verify" }), {
    on: true,
    source: "auto-verify",
  });
  assert.throws(() => parseFlagReply({ on: "yes", source: "file" }));
  assert.throws(() => parseFlagReply({ on: true }));
  assert.throws(() => parseFlagReply({ source: "default" }));
  assert.throws(() => parseFlagReply(null));
});

test("one flag read per id per page", async () => {
  let calls = 0;
  const memo = new FlagMemo();
  const load = async () => {
    calls += 1;
    return calls > 1;
  };
  assert.equal(await memo.read("planet_scenes", load), false);
  assert.equal(await memo.read("planet_scenes", load), false);
  assert.equal(calls, 1);
  assert.equal(memo.has("planet_scenes"), true);
  memo.forget("planet_scenes");
  assert.equal(memo.has("planet_scenes"), false);
  assert.equal(await memo.read("planet_scenes", load), true);
  assert.equal(calls, 2);
  // Another id keeps its own answer.
  assert.equal(await memo.read("go_start", load), true);
  assert.equal(calls, 3);
});

test("a failed read does not stick in the memo", async () => {
  let calls = 0;
  const memo = new FlagMemo();
  const boom = async () => {
    calls += 1;
    throw new Error("flags_get: no app");
  };
  await assert.rejects(() => memo.read("seat_outcomes", boom));
  await assert.rejects(() => memo.read("seat_outcomes", boom));
  assert.equal(calls, 2, "a rejection is dropped, the next read tries again");
  assert.equal(memo.has("seat_outcomes"), false);
  assert.equal(await memo.read("seat_outcomes", async () => true), true);
});

test("a set event drops the memo, so flagOn asks again", async () => {
  let calls = 0;
  let answer = false;
  clearFlagMemo();
  setFlagReader(async () => {
    calls += 1;
    return answer;
  });
  try {
    assert.equal(await flagOn("planet_scenes"), false);
    assert.equal(calls, 1);
    assert.equal(await flagOn("planet_scenes"), false);
    assert.equal(calls, 1, "an unchanged page stays on the first answer");
    answer = true;
    assert.deepEqual(applyFlagChange({ id: "planet_scenes", on: true }), {
      id: "planet_scenes",
      on: true,
    });
    assert.equal(await flagOn("planet_scenes"), true, "the open page hears it");
    assert.equal(calls, 2);
  } finally {
    setFlagReader(null);
    clearFlagMemo();
  }
});

test("a watcher hears the change; a bad payload changes nothing", async () => {
  const heard: FlagChange[] = [];
  clearFlagMemo();
  const off = onFlagChange((change) => heard.push(change));
  try {
    applyFlagChange({ id: "planet_scenes", on: true });
    assert.deepEqual(heard, [{ id: "planet_scenes", on: true }]);
    assert.equal(applyFlagChange({ id: "planet_scenes" }), null);
    assert.equal(applyFlagChange({ on: true }), null);
    assert.equal(applyFlagChange(null), null);
    assert.equal(applyFlagChange("planet_scenes"), null);
    assert.equal(heard.length, 1, "a half payload is never applied");
    off();
    applyFlagChange({ id: "go_start", on: false });
    assert.equal(heard.length, 1, "unsubscribe stops the calls");
  } finally {
    off();
  }
});

test("a watcher that throws does not starve the others", () => {
  const heard: string[] = [];
  const offBad = onFlagChange(() => {
    throw new Error("bad page");
  });
  const offGood = onFlagChange((change) => heard.push(change.id));
  try {
    applyFlagChange({ id: "microtags", on: true });
    assert.deepEqual(heard, ["microtags"]);
  } finally {
    offBad();
    offGood();
  }
});

test("flags_set emits the change for windows already open", () => {
  const rust = src("src-tauri/src/flags.rs");
  const at = rust.indexOf("pub fn set(app: &tauri::AppHandle");
  assert.ok(at >= 0, "the set fn is there");
  const end = rust.indexOf("\npub fn set_auto", at);
  assert.ok(end > at, "the set fn ends where set_auto begins");
  const body = rust.slice(at, end);
  // One emit, and it happens after the file is stored: the id and the bit.
  assert.equal(
    (body.match(/app\.emit\(\s*FLAG_EVENT/g) ?? []).length,
    1,
    "the emit is in set, exactly once",
  );
  assert.match(body, /"id": eff\.id/);
  assert.match(body, /"on": eff\.on/);
  assert.ok(
    body.indexOf("store_at(&path, &file)?;") < body.indexOf("app.emit("),
    "store first, then tell the pages",
  );
  // Both sides spell the event the same way. Rename one, this fails.
  const named = rust.match(/pub const FLAG_EVENT: &str = "([^"]+)";/);
  assert.ok(named, "the event name is one const");
  const ts = src("src/lib/flags.ts");
  assert.match(ts, new RegExp(`FLAG_EVENT = "${named[1]}"`));
  // The page drops that id from its memo: no polling, no relaunch.
  assert.match(ts, /memo\.forget\(change\.id\)/);
  assert.doesNotMatch(ts, /setInterval|setTimeout\(\s*\(\)\s*=>\s*\{\s*wire/);
});

test("no flag default moved and no flag row was added", () => {
  const rust = src("src-tauri/src/flags.rs");
  const rows = rust.match(/id: "[a-z0-9_]+"/g) ?? [];
  // The table is data; this pins the count so a row cannot slip in by accident.
  // 15 after GO-ORBITTY-LIVE-FLAGS (60); 16 adds mcp_parity
  // (GO-ORBITTY-COMMAND-PARITY 61a); 17 adds thread_mirror
  // (GO-ORBITTY-THREAD-MIRROR 68); 18 adds hold_mouth
  // (GO-ORBITTY-HOLD-OR-RESUME 69); 19 adds agent_chat
  // (GO-ORBITTY-AGENT-CHAT 23); 20 adds pointer_gate
  // (GO-ORBITTY-POINTER-GATE 72); 21 adds cold_tree
  // (GO-ORBITTY-COLD-LEAVES 73). Each of those GOs names its own row.
  assert.equal(rows.length, 21);
  // The 18th row is that GO's row: off, so a launch is unchanged until on.
  const hold = rust.indexOf('id: "hold_mouth"');
  assert.ok(hold > 0, "hold_mouth is one of the rows");
  const holdRow = rust.slice(hold, rust.indexOf("},", hold));
  assert.match(holdRow, /default: false/);
  assert.match(holdRow, /go: "GO-ORBITTY-HOLD-OR-RESUME"/);
  // The 19th row is this GO's row: off, so a walker click is unchanged
  // until the flag turns on.
  const chat = rust.indexOf('id: "agent_chat"');
  assert.ok(chat > 0, "agent_chat is one of the rows");
  const chatRow = rust.slice(chat, rust.indexOf("},", chat));
  assert.match(chatRow, /default: false/);
  assert.match(chatRow, /go: "GO-ORBITTY-AGENT-CHAT"/);
  // The 17th row is that GO's row, and it is off until a flag turns it on.
  const mirror = rust.indexOf('id: "thread_mirror"');
  assert.ok(mirror > 0, "thread_mirror is one of the rows");
  const mirrorRow = rust.slice(mirror, rust.indexOf("},", mirror));
  assert.match(mirrorRow, /default: false/);
  assert.match(mirrorRow, /go: "GO-ORBITTY-THREAD-MIRROR"/);
  const scenes = rust.indexOf('id: "planet_scenes"');
  const row = rust.slice(scenes, rust.indexOf("},", scenes));
  assert.match(row, /default: false/);
  assert.match(row, /auto_on_verify: false/);
  const pointer = rust.indexOf('id: "pointer_gate"');
  assert.ok(pointer > 0, "pointer_gate is one of the rows");
  const pointerRow = rust.slice(pointer, rust.indexOf("},", pointer));
  assert.match(pointerRow, /default: false/);
  assert.match(pointerRow, /auto_on_verify: false/);
  assert.match(pointerRow, /go: "GO-ORBITTY-POINTER-GATE"/);
  assert.match(pointerRow, /remove_after: "2027-01-24"/);
  const cold = rust.indexOf('id: "cold_tree"');
  assert.ok(cold > 0, "cold_tree is one of the rows");
  const coldRow = rust.slice(cold, rust.indexOf("},", cold));
  assert.match(coldRow, /default: false/);
  assert.match(coldRow, /auto_on_verify: false/);
  assert.match(coldRow, /go: "GO-ORBITTY-COLD-LEAVES"/);
  assert.match(coldRow, /remove_after: "2027-01-24"/);
});
