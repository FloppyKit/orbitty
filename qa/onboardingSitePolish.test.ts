import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("PairRequestCard tracks pendingCount, badge, and refresh after decide", () => {
  const pair = src("src/lib/PairRequestCard.svelte");
  assert.match(pair, /let pendingCount = \$state\(0\)/);
  assert.match(pair, /pendingCount = valid\.length/);
  assert.match(pair, /1 of \{pendingCount\} pending/);
  assert.match(pair, /data-pending-count/);
  assert.match(pair, /pendingCount > 1/);
  const decideAt = pair.indexOf("async function decide");
  assert.ok(decideAt > 0);
  const decideFn = pair.slice(decideAt, pair.indexOf("$effect"));
  assert.match(decideFn, /await refresh\(\)/);
  assert.match(pair, /seat:pair-request/);
  assert.match(pair, /seat:changed/);
  assert.match(pair, /void refresh\(\)/);
  assert.match(pair, /data-timer/);
  assert.match(pair, /pickNewest/);
  assert.match(pair, /data-panel="pair-request-note"/);
  assert.match(pair, /Allowing as Commander will demote/);
  assert.doesNotMatch(pair, /backdrop-filter|blur\(/);
});

test("SettingsAgents scopes text inputs and sorts Commander first", () => {
  const agents = src("src/lib/SettingsAgents.svelte");
  assert.match(agents, /input\[type="text"\]/);
  assert.match(agents, /input\[type="checkbox"\]/);
  assert.match(agents, /flex: 0 0 auto/);
  assert.match(agents, /sortedSeats = \$derived/);
  assert.match(agents, /role === "commander"/);
  assert.match(agents, /lastSeenAt/);
  assert.match(agents, /localeCompare/);
  assert.match(agents, /\{#each sortedSeats as seat/);
  const style = agents.slice(agents.indexOf("<style>"));
  assert.doesNotMatch(style, /(?:^|\n)\s*input \{/);
  assert.match(style, /input\[type="text"\][^{]*\{[^}]*flex:\s*1/);
  assert.match(style, /input\[type="text"\][^{]*\{[^}]*min-width:\s*120px/);
  assert.match(agents, /var\(--ink/);
  assert.match(agents, /var\(--dim/);
  assert.match(agents, /var\(--edge/);
  assert.match(agents, /var\(--bg-solid/);
  assert.doesNotMatch(style, /#fff|#ffffff|#f5f5|#fafafa|#eeeeee/i);
});

test("1-paste install prompt and site snippet stay warm, zero-JSON, zero-secret", () => {
  const book = src("docs/AGENT_INSTALL_PLAYBOOK.md");
  const site = src("docs/ORBITTY_SITE_PROMPT.md");
  for (const text of [book, site]) {
    assert.match(text, /1-paste agent install prompt/i);
    assert.match(text, /zero JSON/i);
    assert.match(text, /Never ask me to edit or copy-paste JSON/i);
    assert.match(text, /welcome me into my Mac habitat/i);
    assert.match(text, /app\.status/);
    assert.match(text, /windows\.list/);
    assert.match(text, /state\.get/);
    assert.match(text, /project\.add/);
    assert.match(text, /claim\.to/);
    assert.match(text, /walker lands on the grass/);
    assert.match(text, /kanban\.add/);
    assert.match(text, /never mint a dummy tutorial card/);
    assert.match(text, /stars\.open/);
    assert.match(text, /Connected Agents/);
    assert.doesNotMatch(text, /orbitty_seat_/);
    assert.doesNotMatch(text, /ORBITTY_SEAT_TOKEN=/);
    assert.doesNotMatch(text, /\/Users\/[A-Za-z]/);
    assert.doesNotMatch(text, /100\.70\./);
  }
  assert.match(site, /ALPHA_DMG_URL/);
  assert.match(site, /orbitty-copy-prompt/);
  assert.match(site, /--bg/);
  assert.match(site, /--ink/);
  assert.doesNotMatch(site, /https?:\/\/cdn\./);
  assert.doesNotMatch(site, /googleapis|gstatic|unpkg|jsdelivr/i);
});
