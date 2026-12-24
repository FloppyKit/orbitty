import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("universal orbitty-mcp is lipo'd in nightly, stable, and tester dmg", () => {
  for (const rel of [
    "scripts/install-nightly.sh",
    "scripts/install-stable.sh",
    "scripts/build-tester-dmg.sh",
  ]) {
    const sh = src(rel);
    assert.match(sh, /lipo -create/);
    assert.match(sh, /aarch64-apple-darwin/);
    assert.match(sh, /x86_64-apple-darwin/);
    assert.match(sh, /orbitty-mcp/);
    assert.match(sh, /universal-orbitty-mcp/);
    assert.doesNotMatch(
      sh,
      /lipo -create[\s\S]*?-output[^\n]*target\/release\/orbitty-mcp/,
    );
    assert.doesNotMatch(sh, /cp [^\n]*target\/release\/orbitty-mcp/);
    const tauriAt = sh.search(/npm[^\n]*tauri build|"\$\{tauri_cmd\[@\]\}"/);
    const plantAt = sh.lastIndexOf("universal-orbitty-mcp");
    assert.ok(
      tauriAt >= 0 && plantAt > tauriAt,
      `${rel} must plant universal-orbitty-mcp after tauri build`,
    );
  }
  const dmg = src("scripts/build-tester-dmg.sh");
  assert.match(dmg, /orbitty-mcp[\s\S]*x86_64 arm64/);
  const ctl = src("scripts/check_bundled_ctl.sh");
  assert.match(ctl, /orbitty-mcp/);
  assert.match(ctl, /x86_64 arm64/);
});

test("hash-only seats, two roles, and pairing live in seats.rs", () => {
  const seats = src("src-tauri/src/agents/seats.rs");
  assert.match(seats, /control_seats\.json/);
  assert.match(seats, /token_sha256/);
  assert.match(seats, /orbitty_seat_/);
  assert.match(seats, /\/dev\/urandom/);
  assert.match(seats, /Sha256/);
  assert.match(seats, /SeatRole::Commander/);
  assert.match(seats, /demote_commanders/);
  assert.match(seats, /elevated_access/);
  assert.match(seats, /needed\.open/);
  assert.match(seats, /normalize_parent_app/);
  assert.match(seats, /check_parent_binding/);
  assert.match(seats, /pair_request/);
  assert.match(seats, /orbitty_first_tour/);
  assert.match(seats, /orbittyctl connect/);
  assert.doesNotMatch(seats, /control\.token/);
});

test("orbitty-mcp charter, prompts, seat.led, no control.token disk read", () => {
  const mcp = src("src-tauri/src/bin/orbitty_mcp.rs");
  assert.match(mcp, /COMMANDER_CHARTER/);
  assert.match(mcp, /"prompts": \{\}/);
  assert.match(mcp, /prompts\/list/);
  assert.match(mcp, /prompts\/get/);
  assert.match(mcp, /orbitty_first_tour/);
  assert.match(mcp, /name: "seat\.led"/);
  assert.match(mcp, /ORBITTY_SEAT_TOKEN/);
  const tokenAt = mcp.indexOf("fn token(");
  const nextFn = mcp.indexOf("\nfn ", tokenAt + 1);
  const tokenFn = mcp.slice(tokenAt, nextFn);
  assert.doesNotMatch(tokenFn, /control\.token/);
});

test("control.rs binds LOCAL_PEERPID and enforces seat auth for mcp", () => {
  const control = src("src-tauri/src/agents/control.rs");
  assert.match(control, /LOCAL_PEERPID/);
  assert.match(control, /proc_pidpath/);
  assert.match(control, /PROC_PIDTBSDINFO/);
  assert.match(control, /seat:parent-mismatch/);
  assert.match(control, /valid seat token required/);
  assert.match(control, /"seat\.led"/);
});

test("Settings Connected Agents and Tauri seat commands", () => {
  const settings = src("src/lib/SettingsPage.svelte");
  assert.match(settings, /Connected Agents/);
  assert.match(settings, /<SettingsAgents/);
  const agents = src("src/lib/SettingsAgents.svelte");
  assert.match(agents, /Higher Access/);
  assert.match(agents, /Trust this app/);
  assert.match(agents, /Revoke/);
  assert.match(agents, /Make Commander/);
  const lib = src("src-tauri/src/lib.rs");
  for (const cmd of [
    "seats_list",
    "seats_mint",
    "seats_set_role",
    "seats_set_elevated",
    "seats_revoke",
    "seats_trust_mismatch",
    "seats_pair_decide",
    "seats_connect_detect",
    "seats_connect_apply",
  ]) {
    assert.match(lib, new RegExp(cmd));
  }
  const parity = src("docs/ORBITTY_COMMAND_PARITY.md");
  assert.match(parity, /seat\.led/);
});
