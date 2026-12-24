import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  claimEnable,
  claimRequest,
  railStepFor,
} from "../src/lib/rail/claimPrompt.ts";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("claim prompt is a pane, not a rail card", () => {
  const list = src("src/lib/rail/List.svelte");
  assert.equal(list.includes('class="nudge"'), false);
  assert.equal(list.includes("nudgeWindow"), false);

  const page = src("src/routes/+page.svelte");
  assert.match(page, /windowLabel === "claim-prompt"/);
  assert.match(page, /<ClaimPromptPage \/>/);

  const panes = src("src-tauri/src/windows/panes.rs");
  assert.match(panes, /"claim-prompt"/);
  assert.match(panes, /place_beside_rail_display/);
  assert.match(panes, /fn show_claim_prompt/);

  const ui = src("src/lib/ClaimPromptPage.svelte");
  assert.match(ui, /Put \$\{arm.appName\}/);
  assert.match(ui, /on a planet/);
  assert.match(ui, /claim_prompt_act/);
  assert.match(ui, /claim_prompt_later/);
  assert.match(src("src-tauri/capabilities/default.json"), /claim-prompt/);
  assert.match(src("src/lib/rail/pageDrag.svelte.ts"), /orbitty:window-minimized/);
  assert.match(src("src-tauri/src/windows/minimize_watch.rs"), /AXWindowMiniaturized/);
  assert.match(src("src/lib/rail/nudgeTrigger.ts"), /export function armOnShrink/);
  assert.match(ui, /nudgeClaim/);
  assert.match(ui, /nudgeCreate/);
  assert.match(ui, /<select/);
  assert.equal(ui.includes('class="nudge"'), false);
  assert.equal(ui.includes("{#each projects as p (p.id)}\n        <button"), false);
  assert.match(ui, /disabled=\{!canClaim\}/);
  assert.match(src("src/lib/rail/pageDrag.svelte.ts"), /railStepFor/);
});

test("claim is disabled with no planet and an empty new-planet field", () => {
  assert.equal(claimEnable("", ""), false);
  assert.equal(claimEnable("", "   "), false);
  assert.equal(claimEnable("p1", ""), true);
  assert.equal(claimEnable("", "Mars"), true);
  assert.equal(claimEnable("p1", "Mars"), true);
});

test("a typed name with no planet creates that planet and claims the window", () => {
  assert.equal(claimRequest("", "", "Mars"), null);
  assert.equal(claimRequest("w1", "", ""), null);
  assert.deepEqual(claimRequest("w1", "", "Mars"), {
    kind: "create",
    windowId: "w1",
    name: "Mars",
  });
  assert.deepEqual(claimRequest("w1", "p1", ""), {
    kind: "claim",
    windowId: "w1",
    projectId: "p1",
  });
  assert.deepEqual(claimRequest("w1", "p1", "Mars"), {
    kind: "create",
    windowId: "w1",
    name: "Mars",
  });
  assert.deepEqual(railStepFor({ kind: "create", windowId: "w1", name: "Mars" }), {
    act: "create",
    windowId: "w1",
    name: "Mars",
  });
  assert.deepEqual(railStepFor({ kind: "claim", windowId: "w1", projectId: "p1" }), {
    act: "claim",
    windowId: "w1",
    projectId: "p1",
  });
  assert.equal(railStepFor({ kind: "create", windowId: "w1", name: "" }), null);
  assert.deepEqual(
    railStepFor({ kind: "create", windowId: "w1", name: "", projectId: "p1" }),
    { act: "claim", windowId: "w1", projectId: "p1" },
  );
});
