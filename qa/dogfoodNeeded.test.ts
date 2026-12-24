import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  classifyNeeded,
  failHasText,
  fixTitle,
  showActionApprove,
  showPassFail,
} from "../src/lib/neededFlavor.ts";

test("dogfood titles classify as dogfood", () => {
  const c = classifyNeeded("Dogfood GO-ORBITTY-KITCHEN-FIX a161833e?", "");
  assert.equal(c.flavor, "dogfood");
  assert.equal(c.go, "GO-ORBITTY-KITCHEN-FIX");
  assert.equal(showPassFail("needed", "open", "Dogfood GO-ORBITTY-KITCHEN-FIX a161833e?", ""), true);
  assert.equal(showPassFail("needed", "later", "Dogfood GO-ORBITTY-KITCHEN-FIX a161833e?", ""), false);
});

test("writer and fact neededs do not get Pass/Fail", () => {
  assert.equal(classifyNeeded("Writer for GO-ORBITTY-X?", "").flavor, "writer");
  assert.equal(showPassFail("needed", "open", "Writer for GO-ORBITTY-X?", ""), false);
  assert.equal(classifyNeeded("What time is dinner?", "").flavor, "fact");
  assert.equal(showPassFail("needed", "open", "What time is dinner?", ""), false);
  assert.equal(showPassFail("todo", "open", "Dogfood GO-ORBITTY-X?", ""), false);
});

test("fail needs text after the prefix", () => {
  assert.equal(failHasText("FAIL: "), false);
  assert.equal(failHasText("FAIL:"), false);
  assert.equal(failHasText("PASS"), false);
  assert.equal(failHasText("FAIL: the Go button did nothing"), true);
});

test("fix needed title keeps the go and tip", () => {
  assert.equal(fixTitle("GO-ORBITTY-KITCHEN-FIX", "a161833e"), "Fix GO-ORBITTY-KITCHEN-FIX a161833e?");
});

const ACTION_WHY = "Companion-proposed Action\nname: ping-test\ncommand: echo pong\n";

test("companion-proposed actions classify and get Approve/Dismiss", () => {
  assert.equal(classifyNeeded("Approve Companion Action: ping-test", ACTION_WHY).flavor, "action-proposal");
  assert.equal(showActionApprove("needed", "open", "Approve Companion Action: ping-test", ACTION_WHY), true);
  assert.equal(showActionApprove("needed", "later", "Approve Companion Action: ping-test", ACTION_WHY), false);
  assert.equal(showActionApprove("needed", "answered", "Approve Companion Action: ping-test", ACTION_WHY), false);
  assert.equal(showActionApprove("todo", "open", "Approve Companion Action: ping-test", ACTION_WHY), false);
  assert.equal(showActionApprove("needed", "open", "Dogfood GO-ORBITTY-KITCHEN-FIX a161833e?", ""), false);
  assert.equal(showActionApprove("needed", "open", "What time is dinner?", "please answer"), false);
});

test("NextCard.svelte mints Actions via needed_answer Approve/Dismiss", () => {
  const src = readFileSync(new URL("../src/lib/NextCard.svelte", import.meta.url), "utf8");
  assert.match(src, /showActionApprove/);
  assert.match(src, /invoke\("needed_answer"/);
  assert.match(src, />Approve</);
  assert.match(src, />Dismiss</);
  assert.match(src, /answerNeeded\(card, "approve"\)/);
  assert.match(src, /answerNeeded\(card, "no"\)/);
});
