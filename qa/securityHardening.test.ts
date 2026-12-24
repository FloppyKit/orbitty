import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("SettingsAgents Higher Access scope, Crew Privacy editor, theme variables", () => {
  const agents = src("src/lib/SettingsAgents.svelte");
  assert.match(agents, /Higher Access/);
  assert.match(agents, /shell Actions/);
  assert.match(agents, /runnable card links/);
  assert.match(agents, /agent harness launches/);
  assert.match(agents, /closing windows/);
  assert.match(agents, /Crew Privacy/);
  assert.match(agents, /privacy_settings_get/);
  assert.match(agents, /privacy_settings_set/);
  assert.match(agents, /var\(--ink/);
  assert.match(agents, /var\(--dim/);
  assert.match(agents, /var\(--edge/);
  assert.match(agents, /var\(--bg-solid/);
  assert.doesNotMatch(agents, /#fff|#ffffff|#f5f5|#fafafa|#eeeeee/i);
  const styleAt = agents.indexOf("<style>");
  const style = agents.slice(styleAt);
  assert.doesNotMatch(style, /background:\s*#(f|e|d|c)[0-9a-f]{2,5}/i);
  const lib = src("src-tauri/src/lib.rs");
  assert.match(lib, /privacy_settings_get/);
  assert.match(lib, /privacy_settings_set/);
  const playbook = src("docs/AGENT_INSTALL_PLAYBOOK.md");
  assert.match(playbook, /kanban\.open_link run/);
  assert.match(playbook, /agent\.add/);
  assert.match(playbook, /windows/);
});
