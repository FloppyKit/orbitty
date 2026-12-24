import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { HARNESS_GROUP, HARNESSES, LMSTUDIO_OFF, isOpenRouterHost } from "../src/lib/modelSetupCopy.ts";

test("model setup is a solid card inside the chat, not a floating overlay", () => {
  const page = readFileSync("src/lib/CompanionPage.svelte", "utf8");
  assert.doesNotMatch(page, /<ModelSetup/);
  const caption = readFileSync("src/lib/CaptionPane.svelte", "utf8");
  assert.match(caption, /<ModelSetup cue=\{botLine\} \/>/);
  const setup = readFileSync("src/lib/ModelSetup.svelte", "utf8");
  assert.match(setup, /class="model-setup-card"/);
  assert.match(setup, /--bg-solid/);
  assert.match(setup, /aria-label="Base URL"/);
  assert.match(setup, /\{HARNESS_GROUP\}/);
  assert.match(setup, /Look again/);
  assert.match(setup, /class:active/);
  assert.match(setup, /Disconnect/);
  assert.match(setup, /Skip for now \(stay 0-model\)/);
  assert.match(setup, /Optional: connect 1 model/);
  assert.match(setup, /Connected:/);
  assert.match(setup, /envOverride/);
  assert.match(setup, /isOpenRouterHost/);
  assert.doesNotMatch(setup, /\.includes\("openrouter\.ai"\)/);
  assert.equal(HARNESS_GROUP, "Agent harnesses");
  assert.equal(HARNESSES.length, 5);
  for (const h of HARNESSES) {
    assert.ok(h.line.length > 12, h.id);
  }
  assert.match(LMSTUDIO_OFF, /Developer > Start Server/);
  assert.match(LMSTUDIO_OFF, /1234/);
  assert.match(LMSTUDIO_OFF, /Look again/);
  assert.equal(isOpenRouterHost("https://openrouter.ai/api/v1"), true);
  assert.equal(isOpenRouterHost("https://openrouter.ai.evil.example/api/v1"), false);
  const settings = readFileSync("src/lib/SettingsPage.svelte", "utf8");
  assert.match(settings, /SettingsActions/);
  assert.match(settings, />Actions</);
});
