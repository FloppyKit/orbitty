import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  landingDue,
  pickLandingWindows,
  suggestPlanetName,
} from "../src/lib/landingModel.ts";
import { landingDue as coachLandingDue, normalizeStory } from "../src/lib/rail/coach.ts";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

const fresh = { v: 1, skipped: false, coachDone: false };

test("landingDue only on a fresh trusted unbuilt profile", () => {
  const base = {
    trusted: true,
    stateLoaded: true,
    claimsCount: 0,
    projectsCount: 0,
    story: fresh,
    embedded: false,
  };
  assert.equal(landingDue(base), true);
  assert.equal(landingDue({ ...base, trusted: false }), false);
  assert.equal(landingDue({ ...base, claimsCount: 1 }), false);
  assert.equal(landingDue({ ...base, projectsCount: 1 }), false);
  assert.equal(landingDue({ ...base, embedded: true }), false);
  assert.equal(landingDue({ ...base, story: { ...fresh, skipped: true } }), false);
  assert.equal(landingDue({ ...base, story: { ...fresh, coachDone: true } }), false);
  assert.equal(landingDue({ ...base, story: { ...fresh, v: 0 } }), false);
  assert.equal(coachLandingDue(base), true);
});

test("pickLandingWindows drops Orbitty and nameless helpers, caps at 3", () => {
  const chips = pickLandingWindows(
    [
      { id: "1", appName: "Orbitty", title: "Rail", bundleId: "space.orbitty.mac" },
      { id: "", appName: "Ghost", title: "x" },
      { id: "2", appName: "", title: "" },
      { id: "3", appName: "Safari", title: "Docs" },
      { id: "3", appName: "Safari", title: "Docs" },
      { id: "4", appName: "Safari", title: "Docs" },
      { id: "5", appName: "Notes", title: "List" },
      { id: "6", appName: "Mail", title: "Inbox" },
      { id: "7", appName: "Calendar", title: "Today" },
    ],
    3,
  );
  assert.equal(chips.length, 3);
  assert.deepEqual(
    chips.map((c) => c.app),
    ["Safari", "Notes", "Mail"],
  );
  assert.equal(chips[0].suggestedPlanet, suggestPlanetName("Safari", "Docs"));
});

test("suggestPlanetName is short and friendly", () => {
  assert.equal(suggestPlanetName("Safari", "Safari"), "Safari");
  assert.ok(suggestPlanetName("Code", "orbitty/src/lib/LandingPage.svelte").length <= 24);
  assert.ok(suggestPlanetName("", "").length > 0);
});

test("Beat 0 landing window is a transparent floating pane", () => {
  const page = src("src/routes/+page.svelte");
  assert.match(page, /windowLabel === "landing"/);
  assert.match(page, /<LandingPage \/>/);
  assert.doesNotMatch(page, /initialLabel === "landing"/);
  const panes = src("src-tauri/src/windows/panes.rs");
  assert.match(panes, /"landing" => Some\(\("", 540\.0, 480\.0, None\)\)/);
  assert.match(panes, /fn show_landing/);
  assert.match(panes, /fn hide_landing/);
  const ui = src("src/lib/LandingPage.svelte");
  assert.match(ui, /Tuck to edge/);
  assert.match(ui, /Name an empty planet/);
  assert.doesNotMatch(ui, /\brail\b/i);
  assert.match(ui, /hide_landing/);
  assert.match(ui, /starter_note_act/);
  const rail = src("src/lib/RailPage.svelte");
  assert.match(rail, /show_landing/);
  assert.match(rail, /landingDue/);
  assert.match(src("src-tauri/capabilities/default.json"), /landing/);
});

test("Beat 1/2 starter wiring retires dummy cards and plants one sapling", () => {
  const starter = src("src-tauri/src/agents/starter.rs");
  assert.match(starter, /fn apply_seed/);
  assert.doesNotMatch(starter, /TITLE_COMMS/);
  assert.match(starter, /starter_plant_first_sapling|plant_first_sapling/);
  assert.match(starter, /first_sapling_done/);
  assert.match(starter, /stars_plot_ready/);
  assert.match(starter, /companion_unlocked/);
  assert.match(starter, /starter:comms-ready/);
  assert.match(starter, /⌘⇧O/);
  assert.match(starter, /move forward or protect today/);
  const lib = src("src-tauri/src/lib.rs");
  assert.match(lib, /starter_plant_first_sapling/);
  assert.match(lib, /starter_mark_stars_ready/);
  const caption = src("src/lib/CaptionPane.svelte");
  assert.match(caption, /Plant on your planet/);
  const companion = src("src/lib/CompanionPage.svelte");
  assert.match(companion, /starter_plant_first_sapling/);
  const setup = src("src/lib/ModelSetup.svelte");
  assert.match(setup, /Skip for now \(stay 0-model\)/);
  assert.match(setup, /Skip for now \(stay 0-AI\)/);
  assert.match(setup, /Optional: connect 1 model/);
  assert.match(setup, /<ConnectCommanderCard/);
  assert.match(setup, /Local walkthrough/);
  const connect = src("src/lib/ConnectCommanderCard.svelte");
  assert.match(connect, /Connect your Commander/);
  assert.match(connect, /Copy setup prompt/);
  assert.match(connect, /Copy JSON/);
  assert.match(connect, /Connected: \$\{connected\.agentName\} \(Commander\)/);
  const pair = src("src/lib/PairRequestCard.svelte");
  assert.match(pair, /Allow \{pending\.agentName\} as Commander to walk you through Orbitty/);
  assert.match(src("src/lib/LandingPage.svelte"), /<PairRequestCard/);
  assert.match(companion, /<PairRequestCard/);
  assert.match(src("src/lib/RailPage.svelte"), /<PairRequestCard/);
});

test("Beat 3 Stars season box, empty trackers, refractory offer", () => {
  const stars = src("src/lib/StarsPage.svelte");
  assert.match(stars, /Season \/ North Star/);
  assert.match(stars, /brain_season_set/);
  assert.match(stars, /brain_snapshot/);
  assert.match(stars, /trackerOfferAllowed/);
  const trackers = src("src/lib/stars/StarsTrackers.svelte");
  assert.match(trackers, /Trackers are optional\. Add one only if it helps — no streaks, no guilt\./);
  assert.match(trackers, /Not now/);
  assert.match(stars, /tracker_offer/);
  const brain = src("src-tauri/src/companion/brain.rs");
  assert.match(brain, /trackerOfferAllowed/);
  assert.match(brain, /tracker_offer/);
});

test("pill toggle switch in STARS and Appearance", () => {
  const stars = src("src/lib/StarsPage.svelte");
  assert.match(stars, /role="switch"/);
  assert.match(stars, /aria-checked=\{nudgesOn\}/);
  const appearance = src("src/lib/SettingsAppearance.svelte");
  assert.match(appearance, /role="switch"/);
  assert.match(appearance, /aria-checked=\{nudgesOn\}/);
});

test("tester README covers Manual, Agent-First, and Safety (no retired pre-GO-D claims)", () => {
  const readme = src("README.md");
  assert.doesNotMatch(readme, /Four starter todos/);
  assert.doesNotMatch(readme, /short coach line/);
  assert.doesNotMatch(readme, /Kitchen Table/);
  assert.match(readme, /grass planet/);
  assert.match(readme, /Tuck to edge/);
  assert.match(readme, /Skip for now/);
  assert.match(readme, /STARS/);
  assert.match(readme, /Settings/);
  assert.match(readme, /Commander/);
  assert.match(readme, /Copy setup prompt/);
  assert.match(readme, /Seatbelt/);
});

test("normalizeStory keeps additive sapling keys", () => {
  const out = normalizeStory({
    v: 1,
    firstSaplingDone: true,
    starsPlotReady: true,
  });
  assert.equal(out.firstSaplingDone, true);
  assert.equal(out.starsPlotReady, true);
  assert.equal(out.skipped, false);
});
