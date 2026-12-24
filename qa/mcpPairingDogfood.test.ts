import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("ConnectCommanderCard copyPrompt is zero-secret", () => {
  const card = src("src/lib/ConnectCommanderCard.svelte");
  const copyAt = card.indexOf("async function copyPrompt");
  assert.ok(copyAt > 0);
  const copyFn = card.slice(copyAt, card.indexOf("async function copyJson"));
  assert.match(copyFn, /seats_setup_prompt/);
  assert.doesNotMatch(copyFn, /mintCommander/);
  assert.doesNotMatch(copyFn, /seats_mint/);
  const jsonFn = card.slice(card.indexOf("async function copyJson"));
  assert.match(jsonFn, /mintCommander/);
});

test("PairRequestCard timer, newest pending, timeout copy, demotion warning", () => {
  const pair = src("src/lib/PairRequestCard.svelte");
  assert.match(pair, /expiresAt/);
  assert.match(pair, /remainingLabel/);
  assert.match(pair, /data-timer/);
  assert.match(pair, /pickNewest/);
  assert.match(pair, /createdAt/);
  assert.doesNotMatch(pair, /pending\?\.pending\?\.\[0\]/);
  assert.match(pair, /isExpired/);
  assert.match(pair, /pending = null/);
  assert.match(
    pair,
    /Pairing request timed out\. Ask your agent to request again\./,
  );
  assert.match(pair, /data-panel="pair-request-note"/);
  assert.match(pair, /\{:else if note\}/);
  assert.match(pair, /note = ""/);
  assert.match(pair, /currentCommander/);
  assert.match(
    pair,
    /Allowing as Commander will demote \{pending\.currentCommander\} to Crew\./,
  );
  assert.match(pair, /var\(--bg-solid/);
  assert.match(pair, /var\(--ink/);
  assert.doesNotMatch(pair, /backdrop-filter|blur\(/);
});
