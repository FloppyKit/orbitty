import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("CaptionPane collapsed them-row stacks vertically", () => {
  const caption = src("src/lib/CaptionPane.svelte");
  const themAt = caption.indexOf(".ccrow.them {");
  assert.ok(themAt > 0);
  const themCss = caption.slice(themAt, caption.indexOf("}", themAt));
  assert.match(themCss, /flex-direction:\s*column/);
});

test("CompanionPage 0-model first sapling does not fall through to sendLineBody", () => {
  const companion = src("src/lib/CompanionPage.svelte");
  const sendAt = companion.indexOf("async function sendLine()");
  assert.ok(sendAt > 0);
  const sendFn = companion.slice(sendAt, companion.indexOf("async function loadAgents"));
  assert.match(sendFn, /plantDue && line/);
  assert.match(sendFn, /model_setup_active/);
  assert.match(sendFn, /Planted on your planet\. When you pause, the Stars plot is ready to build\./);
  const zeroAt = sendFn.indexOf("if (!attached)");
  assert.ok(zeroAt > 0);
  const zero = sendFn.slice(zeroAt, sendFn.indexOf("return sendLineBody"));
  assert.doesNotMatch(zero, /sendLineBody/);
  assert.doesNotMatch(zero, /companion_send/);
  assert.match(sendFn, /return sendLineBody/);
});

test("PAIR_REQUEST raises show_pair_surface instead of locked companion", () => {
  const control = src("src-tauri/src/agents/control.rs");
  assert.match(control, /panes::show_pair_surface/);
  const panes = src("src-tauri/src/windows/panes.rs");
  const at = panes.indexOf("fn show_pair_surface");
  assert.ok(at > 0);
  const fn = panes.slice(at, panes.indexOf("\npub", at + 1));
  assert.match(fn, /companion_unlocked/);
  assert.match(fn, /show_companion/);
  assert.match(fn, /show_landing/);
  assert.match(fn, /"main"/);
  assert.match(fn, /!crate::starter::companion_unlocked|if crate::starter::companion_unlocked/);
});

test("LandingPage auto-hides on projects or claims and keeps the planet round", () => {
  const landing = src("src/lib/LandingPage.svelte");
  assert.match(landing, /state:changed/);
  assert.match(landing, /hide_landing/);
  assert.match(landing, /projects\.length/);
  assert.match(landing, /claims\.length/);
  const planetAt = landing.indexOf(".planet {");
  assert.ok(planetAt > 0);
  const planetCss = landing.slice(planetAt, landing.indexOf("}", planetAt));
  assert.match(planetCss, /flex-shrink:\s*0/);
});

test("Settings tabs wrap so Connected Agents is not clipped", () => {
  const settings = src("src/lib/SettingsPage.svelte");
  const tabsAt = settings.indexOf(".tabs {");
  assert.ok(tabsAt > 0);
  const tabsCss = settings.slice(tabsAt, settings.indexOf("}", tabsAt));
  assert.match(tabsCss, /flex-wrap:\s*wrap/);
});

test("Accessibility copy names Device Control and drops not-by-Apple wording", () => {
  const list = src("src/lib/rail/List.svelte");
  const readme = src("README.md");
  const guide = src("docs/TESTER_OPEN_ANYWAY.md");
  for (const text of [list, readme, guide]) {
    assert.match(text, /Device Control and Data Access/);
    assert.doesNotMatch(text, /not by Apple/);
  }
  assert.match(guide, /Open Anyway/);
  assert.match(guide, /xattr -dr com\.apple\.quarantine/);
  assert.match(guide, /signed with an Apple Developer ID certificate and notarized by Apple/);
  assert.match(guide, /If macOS ever prompts on an unnotarized test build/);
  assert.doesNotMatch(guide, /^# /m);
  assert.doesNotMatch(guide, /\*\*/);
  assert.doesNotMatch(guide, /`/);
});

test("ModelSetup alwaysOffer skip keeps a restore path", () => {
  const setup = src("src/lib/ModelSetup.svelte");
  assert.match(setup, /alwaysOffer && skipped/);
  assert.match(setup, /0-AI mode ·/);
  assert.match(setup, /skipped = false/);
  assert.match(setup, /Set up a model/);
});

test("Copy JSON confirms before minting over an active Commander", () => {
  const card = src("src/lib/ConnectCommanderCard.svelte");
  const jsonAt = card.indexOf("async function copyJson");
  assert.ok(jsonAt > 0);
  const jsonFn = card.slice(jsonAt, card.indexOf("onMount(async"));
  assert.match(jsonFn, /confirmJsonMint/);
  assert.match(jsonFn, /mintCommander/);
  assert.match(
    jsonFn,
    /is already Commander\. Click Copy JSON again to mint a replacement token/,
  );
});

test("Info.plist has no Kitchen Table copy", () => {
  const plist = src("src-tauri/Info.plist");
  assert.equal(plist.includes("Kitchen Table"), false);
  assert.match(plist, /private STARS calendar view/);
});
