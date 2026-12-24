import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("orbitty-mcp Keychain seat store is stdin-only and env-gated", () => {
  const mcp = src("src-tauri/src/bin/orbitty_mcp.rs");
  assert.match(mcp, /trait SeatTokenStore/);
  assert.match(mcp, /struct MemorySeatStore/);
  assert.match(mcp, /struct KeychainSeatStore/);
  assert.match(mcp, /ORBITTY_MCP_NO_KEYCHAIN/);
  assert.match(mcp, /fn seat_keychain_service/);
  assert.match(mcp, /space\.orbitty\.seat\./);
  assert.match(mcp, /security_args/);
  assert.match(mcp, /"\/usr\/bin\/security"/);
  const argsAt = mcp.indexOf("fn security_args");
  assert.ok(argsAt > 0);
  const argsFn = mcp.slice(argsAt, mcp.indexOf("\nfn ", argsAt + 1));
  assert.match(argsFn, /"-i"/);
  assert.doesNotMatch(argsFn, /add-generic-password/);
  const tokenAt = mcp.indexOf("fn token(");
  const tokenFn = mcp.slice(tokenAt, mcp.indexOf("\nfn ", tokenAt + 1));
  assert.match(tokenFn, /ORBITTY_SEAT_TOKEN/);
  assert.match(tokenFn, /ORBITTY_CONTROL_TOKEN/);
  assert.doesNotMatch(tokenFn, /control\.token/);
  assert.match(mcp, /seat_auth_clears_stored_token/);
  assert.match(mcp, /parent-app mismatch/);
});

test("orbittyctl connect engine is shared Path B zero-JSON", () => {
  const engineFull = src("src-tauri/src/agents/connect.rs");
  const engine = engineFull.split("#[cfg(test)]")[0];
  assert.match(engine, /claude-desktop/);
  assert.match(engine, /claude_desktop_config\.json/);
  assert.match(engine, /\.cursor\/mcp\.json/);
  assert.match(engine, /windsurf\/mcp_config\.json/);
  assert.match(engine, /\.config\/goose\/config\.yaml/);
  assert.match(engine, /claude mcp add --transport stdio orbitty --/);
  assert.match(engine, /codex mcp add orbitty --/);
  assert.match(engine, /bak-orbitty/);
  assert.match(engine, /malformed JSON/);
  assert.match(engine, /args": \[\]|args: \[\]/);
  assert.doesNotMatch(engine, /ORBITTY_SEAT_TOKEN/);
  const ctl = src("src-tauri/src/bin/orbittyctl/imp/connect.rs");
  assert.match(ctl, /#\[path = "\.\.\/\.\.\/\.\.\/agents\/connect\.rs"\]/);
  assert.match(ctl, /No control socket/);
  const parse = src("src-tauri/src/bin/orbittyctl/imp/parse.rs");
  assert.match(parse, /"--detect"/);
  assert.match(parse, /"--mcp-path"/);
  assert.match(parse, /"--home"/);
  const usage = src("src-tauri/src/bin/orbittyctl/imp/usage.rs");
  assert.match(usage, /connect --detect/);
  const modrs = src("src-tauri/src/bin/orbittyctl/imp/mod.rs");
  assert.match(modrs, /mod connect/);
  assert.match(modrs, /Some\("connect"\)/);
});

test("in-app 1-click connect and zero-JSON setup prompt", () => {
  const lib = src("src-tauri/src/lib.rs");
  assert.match(lib, /seats_connect_detect/);
  assert.match(lib, /seats_connect_apply/);
  const card = src("src/lib/ConnectCommanderCard.svelte");
  assert.match(card, /seats_connect_detect/);
  assert.match(card, /seats_connect_apply/);
  assert.match(card, /Connect /);
  assert.match(card, /Copy setup prompt/);
  assert.match(card, /Copy JSON/);
  const copyAt = card.indexOf("async function copyPrompt");
  const copyFn = card.slice(copyAt, card.indexOf("async function copyJson"));
  assert.match(copyFn, /seats_setup_prompt/);
  assert.doesNotMatch(copyFn, /mintCommander/);
  assert.match(card, /async function copyJson/);
  const jsonAt = card.indexOf("async function copyJson");
  const jsonFn = card.slice(jsonAt, card.indexOf("onMount(async"));
  assert.match(jsonFn, /mintCommander/);

  assert.match(lib, /seats_setup_prompt/);
  const settings = src("src/lib/SettingsAgents.svelte");
  assert.match(settings, /ConnectCommanderCard/);
  assert.match(settings, /Connected Agents/);
  const seats = src("src-tauri/src/agents/seats.rs");
  const promptAt = seats.indexOf("pub fn setup_prompt");
  const promptFn = seats.slice(promptAt, seats.indexOf("\npub fn ", promptAt + 1));
  assert.match(promptFn, /orbittyctl connect/);
  assert.match(promptFn, /orbitty_first_tour/);
  assert.doesNotMatch(promptFn.split("None =>")[1] || "", /ORBITTY_SEAT_TOKEN=/);
});

test("agent install playbook is zero-JSON and marker-clean", () => {
  const book = src("docs/AGENT_INSTALL_PLAYBOOK.md");
  assert.match(book, /open -a Orbitty/);
  assert.match(book, /orbittyctl connect/);
  assert.match(book, /Allow as Commander/);
  assert.match(book, /orbitty_first_tour/);
  assert.match(book, /never ask the human to edit or copy-paste JSON/i);
  assert.doesNotMatch(book, /\/Users\/[A-Za-z]/);
  assert.doesNotMatch(book, /100\.70\./);
});

test("tester DMG optional --notarize path stays off by default", () => {
  const sh = src("scripts/build-tester-dmg.sh");
  assert.match(sh, /--notarize/);
  assert.match(sh, /notarytool submit/);
  assert.match(sh, /stapler staple/);
  assert.match(sh, /--options runtime/);
  assert.match(sh, /Developer ID Application/);
  const localSign = sh.indexOf("timestamp=none");
  assert.ok(localSign > 0);
  const test = src("scripts/test_build_tester_dmg.sh");
  assert.match(test, /--notarize/);
  assert.match(test, /notarytool/);
  assert.doesNotMatch(src("scripts/install-nightly.sh"), /notarytool/);
  assert.doesNotMatch(src("scripts/install-stable.sh"), /notarytool/);
});
