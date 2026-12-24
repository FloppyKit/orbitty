// GO-ORBITTY-AGENT-CHAT. Pure tables first (S1), scan guards the new files.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import {
  MAIN_SEAT,
  draftSnap,
  glyphFor,
  scrollPlan,
  seedFor,
  sendRoute,
  turnMeta,
} from "../src/lib/companion/agentChat.ts";

test("send_route_table", () => {
  // Main seat: today's companion send, unchanged (AC4).
  assert.equal(sendRoute(MAIN_SEAT, null), "companion");
  // A backend picked in CompanionDock rides the same door (AC4).
  assert.equal(sendRoute(MAIN_SEAT, "grok"), "backend");
  assert.equal(sendRoute("agent:c-abc123", "grok"), "backend");
  // Any other seat: the wake inbox (AC4).
  assert.equal(sendRoute("agent:c-abc123", null), "inbox");
  assert.equal(sendRoute("window:abc", null), "inbox");
  // Remote/watch seats are read-only (AC4, amend 2026-11-17: a mirror is a copy).
  assert.equal(sendRoute("remote:xyz", null), "readonly");
  assert.equal(sendRoute("watch:xyz", null), "readonly");
});

test("glyph_initials_and_hue_stable", () => {
  const s1 = seedFor("agent:c-abc123");
  // Stable across calls and launches: same seat, same seed.
  assert.equal(seedFor("agent:c-abc123"), s1);
  assert.notEqual(seedFor("agent:c-def456"), s1);
  // Single word: 1 letter; two words: first + last initial (AC2).
  assert.equal(glyphFor("Cook", s1).text, "C");
  assert.equal(glyphFor("Line Cook", s1).text, "LC");
  assert.equal(glyphFor("one two three", s1).text, "OT");
  assert.equal(glyphFor("", s1).text, "?");
  // Hue comes from the seed and stays in the disc wheel.
  const g = glyphFor("Cook", s1);
  assert.equal(g.hue, glyphFor("Cook", s1).hue);
  assert.ok(g.hue >= 0 && g.hue < 360);
  assert.equal(g.hue, glyphFor("Other", s1).hue);
});

test("scroll_plan_table", () => {
  // First open lands at the bottom; a remembered spot is restored (AC6).
  assert.deepEqual(scrollPlan(null, "mount", true), { kind: "bottom" });
  assert.deepEqual(scrollPlan({ top: 212 }, "mount", false), { kind: "restore", top: 212 });
  // Own send follows to the bottom.
  assert.deepEqual(scrollPlan({ top: 5 }, "ownSend", false), { kind: "bottom" });
  // A reply only follows when you were at the bottom; otherwise hold.
  assert.deepEqual(scrollPlan(null, "newReply", true), { kind: "bottom" });
  assert.deepEqual(scrollPlan({ top: 5 }, "newReply", false), { kind: "hold" });
});

test("draft_survives_flip", () => {
  // Snapshot before a collapse/expand or seat switch; restore after (AC6).
  const snap = draftSnap({ value: "hello wor", selectionStart: 8 });
  assert.deepEqual(snap, { text: "hello wor", caret: 8 });
  // A null composer (never mounted) snaps to an empty draft, not a crash.
  assert.deepEqual(draftSnap(null), { text: "", caret: 0 });
  // Caret at end when the browser reports null (e.g. not focused).
  assert.deepEqual(draftSnap({ value: "hi", selectionStart: null }), { text: "hi", caret: 2 });
});

test("turn_meta_microtags", () => {
  // Folded EXPANDED K8: chips after a turn, through the shipped normalize.
  assert.deepEqual(turnMeta({ text: "done #bug and #Area:desk" }), ["bug", "area:desk"]);
  assert.deepEqual(turnMeta({ text: "no tags here" }), []);
  // normalize refuses junk; duplicates collapse; sentence punctuation drops.
  assert.deepEqual(turnMeta({ text: "#BUG! #bug #kind:nope #status:x" }), ["bug"]);
  assert.deepEqual(turnMeta({ text: "" }), []);
});

test("no_policy_path", () => {
  // AC8: the seat chat cannot change runners, permissions, flags or modes.
  const chat = readFileSync(
    new URL("../src/lib/companion/AgentChat.svelte", import.meta.url),
    "utf8",
  );
  for (const banned of [
    "flags_set",
    "flags.set",
    "set_companion_agent",
    "set_companion_mode",
    "set_companion_view",
    "launch_coordinator",
    "permissions",
  ]) {
    assert.ok(!chat.includes(banned), `AgentChat must not invoke ${banned}`);
  }
  const rust = readFileSync(
    new URL("../src-tauri/src/companion/agent_chat.rs", import.meta.url),
    "utf8",
  );
  assert.ok(!rust.includes("flags::set"), "agent_chat never writes a flag");
  assert.ok(!/policy/i.test(rust), "agent_chat has no policy path");
});

test("primary_window_untouched", () => {
  // AC5 / main-thread ruling: the seat chat never writes companion.turns
  // or state.json — a seat reply can never land in the main thread.
  const rust = readFileSync(
    new URL("../src-tauri/src/companion/agent_chat.rs", import.meta.url),
    "utf8",
  );
  for (const banned of [
    "companion.turns",
    "save_state",
    "cap_companion_turns",
    "CompanionState",
    "companion_send",
  ]) {
    assert.ok(!rust.includes(banned), `agent_chat must not touch ${banned}`);
  }
  // The mount is for a non-main seat only: the page refuses the main seat.
  const page = readFileSync(
    new URL("../src/lib/CompanionPage.svelte", import.meta.url),
    "utf8",
  );
  assert.match(page, /seat && seat !== MAIN_SEAT/);
  // The main composer never fires while a seat chat is up: the dock is
  // inside the else arm.
  const agentAt = page.indexOf("<AgentChat");
  const dockAt = page.indexOf("<CompanionDock");
  const chatIfAt = page.indexOf("{#if chatSeat}");
  const elseAt = page.indexOf("{:else}", chatIfAt);
  assert.ok(agentAt > 0 && chatIfAt < agentAt && elseAt > agentAt);
  assert.ok(dockAt > elseAt, "the main dock mounts only outside a seat chat");
});

test("flag_off_click_unchanged", () => {
  // Off: the droid single-click keeps today's peek capsule (herdr present),
  // and the chat commands refuse. On: the same click summons the chat.
  const up = readFileSync(
    new URL("../src-tauri/src/habitat/habitat_mac/mouse_up.rs", import.meta.url),
    "utf8",
  );
  const at = up.indexOf("Some(BeingAction::Inspect(id))");
  assert.ok(at > 0, "the Inspect arm is the one click place");
  const arm = up.slice(at, up.indexOf("Some(BeingAction::Wake", at));
  assert.match(arm, /flags::on\(&app, "agent_chat"\)/);
  assert.match(arm, /starts_with\("agent:"\)/);
  assert.match(arm, /starts_with\("remote:"\)/);
  assert.match(arm, /starts_with\("watch:"\)/);
  assert.match(arm, /crate::herdr::present\(&app, &id\)/);
  const rust = readFileSync(
    new URL("../src-tauri/src/companion/agent_chat.rs", import.meta.url),
    "utf8",
  );
  // Both commands gate on the flag before anything is read or written.
  assert.equal((rust.match(/flags::on\(&app, FLAG\)/g) ?? []).length, 2);
  assert.match(rust, /refusal\("the seat chat", FLAG\)/);
});

test("no_faces_scan", () => {
  // AC2: no drawing words in the new files (field name face_seed allowed).
  const files = [
    "../src/lib/companion/agentChat.ts",
    "../src/lib/companion/AgentChat.svelte",
    "../src/lib/companion/SeatGlyph.svelte",
  ];
  for (const rel of files) {
    if (!existsSync(new URL(rel, import.meta.url))) continue; // added in S2
    const body = readFileSync(new URL(rel, import.meta.url), "utf8").toLowerCase();
    for (const word of [/\beyes?\b/, /\bmouths?\b/, /\bsmil/, /\bface(?!_seed)\b/]) {
      assert.ok(!word.test(body), `${rel} must not match ${word}`);
    }
  }
});
