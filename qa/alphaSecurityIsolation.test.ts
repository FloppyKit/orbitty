import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("bundled CLI/MCP resolve CFBundleIdentifier instead of hardcoding space.orbitty.mac", () => {
  for (const rel of [
    "src-tauri/src/bin/orbitty_mcp.rs",
    "src-tauri/src/bin/orbittyctl/imp/print.rs",
  ]) {
    const text = src(rel);
    assert.match(text, /fn default_bundle_support_id_for_exe/);
    assert.match(text, /CFBundleIdentifier/);
    assert.match(text, /Info\.plist/);
    assert.match(text, /space\.orbitty\.alpha/);
    assert.doesNotMatch(
      text,
      /fn default_sock\(\)[\s\S]{0,200}space\.orbitty\.mac\/control\.sock/,
    );
  }
});

test("control.rs denies thread_mirror, thread.pull, hold.send, hold.resume, and Needed Action self-approval", () => {
  const control = src("src-tauri/src/agents/control.rs");
  const flagsAt = control.indexOf("const AGENT_DENY_FLAGS");
  assert.ok(flagsAt > 0);
  const flags = control.slice(flagsAt, control.indexOf("];", flagsAt));
  assert.match(flags, /"thread_mirror"/);
  const verbsAt = control.indexOf("const AGENT_DENY_VERBS");
  assert.ok(verbsAt > 0);
  const verbs = control.slice(verbsAt, control.indexOf("];", verbsAt));
  assert.match(verbs, /"thread\.pull"/);
  assert.match(verbs, /"hold\.send"/);
  assert.match(verbs, /"hold\.resume"/);
  assert.match(control, /needed_answer_denied_for_agent/);
  assert.match(
    control,
    /Only the human in Orbitty can approve a Companion-proposed Action/,
  );
  assert.match(control, /Companion-proposed Action/);
});

test("seats.rs gates companion/shift verbs and fail-closes missing parent app", () => {
  const seats = src("src-tauri/src/agents/seats.rs");
  const gatedAt = seats.indexOf("const COMMANDER_GATED");
  assert.ok(gatedAt > 0);
  const gated = seats.slice(gatedAt, seats.indexOf("];", gatedAt));
  assert.match(gated, /"companion\.free_mode"/);
  assert.match(gated, /"companion\.mode"/);
  assert.match(gated, /"shift\.on"/);
  assert.match(gated, /"shift\.tick"/);
  assert.match(seats, /actual: "unknown"/);
  assert.match(
    seats,
    /check_parent_binding\(Some\("\/Applications\/Claude\.app"\), None\)/,
  );
});

test("crew_sandbox.rs refuses $HOME ancestors, fences app_data, denies lsopen/appleevent-send, protects git and cursor", () => {
  const sb = src("src-tauri/src/coordinator/crew_sandbox.rs");
  assert.match(sb, /home\.starts_with\(&ws\)/);
  assert.match(sb, /Library\/Application Support\/space\.orbitty\.alpha/);
  assert.match(sb, /\(deny lsopen\)/);
  assert.match(sb, /\(deny appleevent-send\)/);
  assert.match(sb, /\.git\/hooks/);
  assert.match(sb, /\.git\/config/);
  assert.match(sb, /\.cursor\/mcp\.json/);
});

test("Hardened Runtime entitlements and Developer ID codesign", () => {
  const plist = src("src-tauri/Entitlements.alpha.plist");
  assert.match(plist, /com\.apple\.security\.device\.audio-input/);
  assert.match(plist, /com\.apple\.security\.personal-information\.calendars/);
  assert.match(plist, /com\.apple\.security\.automation\.apple-events/);
  assert.doesNotMatch(plist, /disable-library-validation/);
  assert.doesNotMatch(plist, /get-task-allow/);
  assert.doesNotMatch(plist, /allow-unsigned-executable-memory/);
  const dmg = src("scripts/build-tester-dmg.sh");
  assert.match(dmg, /Developer\\ ID\\ Application:\*/);
  assert.match(dmg, /--options runtime/);
  assert.match(dmg, /Entitlements\.alpha\.plist/);
  assert.match(dmg, /--remap-path-prefix=/);
});

test("TmpFile::write creates 0600 via OpenOptions", () => {
  const wire = src("src-tauri/src/companion/one_wire.rs");
  const at = wire.indexOf("impl TmpFile");
  assert.ok(at > 0);
  const writeAt = wire.indexOf("fn write(", at);
  const body = wire.slice(writeAt, wire.indexOf("impl Drop for TmpFile"));
  assert.match(body, /OpenOptions::new\(\)/);
  assert.match(body, /create_new\(true\)/);
  assert.match(body, /mode\(0o600\)/);
});

test("uninstall docs mention space.orbitty.seat.", () => {
  const readme = src("README.md");
  const guide = src("docs/TESTER_OPEN_ANYWAY.md");
  assert.match(readme, /space\.orbitty\.seat\./);
  assert.match(guide, /space\.orbitty\.seat\./);
});
