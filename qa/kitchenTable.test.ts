import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import {
  calendarEmptyCopy,
  calendarNeedsConnect,
  emptyBrain,
  formatMirrorSummary,
  formatSyncedCalendars,
  groupEventsByDay,
  prepPrompt,
  shouldSyncSeasonDraft,
  sortVips,
  vipStatus,
  type Vip,
} from "../src/lib/kitchenTableModel.ts";

test("vip overdue sorting and empty-state", () => {
  const now = 1_000_000;
  const vips: Vip[] = [
    { id: "ok", name: "Zed", cadenceDays: 30, lastTouchTs: now },
    { id: "late", name: "Ann", cadenceDays: 7, lastTouchTs: now - 20 * 86400 },
    { id: "soon", name: "Bo", cadenceDays: 7, lastTouchTs: now - 6 * 86400 },
  ];
  assert.equal(vipStatus(vips[1], now), "overdue");
  assert.equal(vipStatus(vips[2], now), "due-soon");
  assert.equal(vipStatus(vips[0], now), "ok");
  assert.deepEqual(
    sortVips(vips, now).map((v) => v.id),
    ["late", "soon", "ok"],
  );
  const empty = emptyBrain();
  assert.equal(empty.season, "");
  assert.equal(empty.calendar.events.length, 0);
  assert.equal(empty.runway.vips.length, 0);
  assert.equal(calendarNeedsConnect("not_determined"), true);
  assert.equal(calendarNeedsConnect("denied"), true);
  assert.equal(calendarNeedsConnect("authorized"), false);
});

test("calendar day grouping and prep prompt builder", () => {
  const groups = groupEventsByDay([
    { title: "Later", startTs: 200_000, endTs: 200_100 },
    { title: "Earlier", startTs: 100_000, endTs: 100_100 },
  ]);
  assert.ok(groups.length >= 1);
  assert.equal(groups[0].events[0].title, "Earlier");
  const p = prepPrompt({ kind: "calendar", title: "Standup", detail: "9am" }, "Keep evenings quiet.");
  assert.match(p, /Season:/);
  assert.match(p, /Standup/);
  assert.match(p, /Keep evenings quiet/);
  const v = prepPrompt({ kind: "vip", title: "Sam" }, "");
  assert.match(v, /Sam/);
  assert.equal(v.includes("Season:"), false);
  const pr = prepPrompt({ kind: "promise", title: "Call Sam" }, "");
  assert.match(pr, /Call Sam/);
});

test("Season draft-wipe protection", () => {
  assert.equal(shouldSyncSeasonDraft("typed", "saved", "saved", false), false);
  assert.equal(shouldSyncSeasonDraft("saved", "saved", "incoming", true), false);
  assert.equal(shouldSyncSeasonDraft("typed", "saved", "incoming", true), false);
  assert.equal(shouldSyncSeasonDraft("saved", "saved", "incoming", false), true);
  assert.equal(shouldSyncSeasonDraft("", "", "hello", false), true);
});

test("Mirror-vs-Drift formatting skips empty keys and zeroed STARS", () => {
  const lines = formatMirrorSummary(
    {
      notes: ["Season words overlap active planet names."],
      planetTouches: { "": 3, orbitty: 4, fkt: 1, stars: 1, quiet: 0 },
      starsAverages: { sleep: 0, terroir: 0 },
    },
    { days: 0, averages: { sleep: 0, terroir: 0 } },
  );
  assert.equal(lines[0], "Board activity (7d): unassigned (3), orbitty (4), fkt (1), stars (1)");
  assert.ok(!lines[0].includes(": 3"));
  assert.ok(lines.includes("STARS: no check-ins logged yet this week."));
  assert.ok(!lines.some((l) => l.startsWith("sleep:")));
  assert.ok(lines.includes("Season words overlap active planet names."));
  const withStars = formatMirrorSummary(
    { notes: [], planetTouches: { orbitty: 2 } },
    { days: 3, averages: { sleep: 4, terroir: 3.5 } },
  );
  assert.ok(withStars.includes("Board activity (7d): orbitty (2)"));
  assert.ok(withStars.includes("sleep: 4.0"));
  assert.ok(withStars.includes("terroir: 3.5"));
});

test("Calendar empty-state diagnostics", () => {
  assert.match(
    calendarEmptyCopy(0, 0),
    /0 synced calendars/,
  );
  assert.equal(
    calendarEmptyCopy(3, 0),
    "Connected (3 calendars). No upcoming events in the next 7 days.",
  );
  assert.equal(calendarEmptyCopy(3, 2), "");
});

test("KitchenTable.svelte is gone; StarsLife uses brain_* commands and never auto-prompts calendar", () => {
  assert.equal(existsSync(new URL("../src/lib/KitchenTable.svelte", import.meta.url)), false);
  const dock = readFileSync(new URL("../src/lib/CompanionDock.svelte", import.meta.url), "utf8");
  assert.equal(dock.includes("KitchenTable"), false);
  assert.equal(dock.includes("kitchenOpen"), false);
  const src = readFileSync(new URL("../src/lib/stars/StarsLife.svelte", import.meta.url), "utf8");
  for (const cmd of [
    "brain_calendar_request",
    "brain_calendar_refresh",
    "brain_vip_touch",
    "brain_cue_dismiss",
    "brain_vip_upsert",
    "brain_vip_rm",
    "brain_promise_add",
    "brain_promise_done",
    "brain_snapshot",
  ]) {
    assert.match(src, new RegExp(`invoke(?:<[^>]+>)?\\("${cmd}"`));
  }
  const mount = src.indexOf("onMount");
  assert.ok(mount >= 0);
  const body = src.slice(mount, mount + 800);
  assert.equal(body.includes('invoke("brain_calendar_request"'), false);
  assert.match(src, /<form class="row"/);
  assert.match(src, /type="submit"/);
  assert.match(src, /vipError/);
  assert.match(src, /promiseError/);
  assert.match(src, /formatSyncedCalendars/);
});

test("formatSyncedCalendars groups titles by source and skips blanks", () => {
  assert.equal(formatSyncedCalendars([]), "");
  assert.equal(
    formatSyncedCalendars([
      { title: "Home", source: "iCloud" },
      { title: "Work", source: "iCloud" },
      { title: "Birthdays", source: "" },
      { title: "  ", source: "Google" },
      { title: "US Holidays", source: "Other" },
    ]),
    "iCloud: Home, Work · Other: Birthdays, US Holidays",
  );
});

test("Spark left-click opens STARS; right-click is a nudge color toggle", () => {
  const left = readFileSync(new URL("../src/lib/companion/AgentLeft.svelte", import.meta.url), "utf8");
  assert.equal(/class="lantern\b/.test(left), false);
  assert.equal(left.includes("sparkpop"), false);
  assert.equal(left.includes("sparkrow"), false);
  assert.equal(left.includes("sparkopt"), false);
  assert.match(left, /oncontextmenu=\{onSparkRight\}/);
  assert.match(left, /toggleNudges\(\)/);
  assert.match(left, /toggleStars\(\)/);
  assert.match(left, /class:on=\{nudgesOn\}/);
  assert.match(left, /Right-click: toggle STARS & North Star nudges/);
  assert.equal(left.includes("Kitchen Table"), false);
  const css = readFileSync(new URL("../src/lib/companion/dock.css", import.meta.url), "utf8");
  assert.equal(css.includes(".sparkpop"), false);
  const dock = readFileSync(new URL("../src/lib/CompanionDock.svelte", import.meta.url), "utf8");
  assert.equal(dock.includes("kitchenOpen"), false);
  const page = readFileSync(new URL("../src/lib/CompanionPage.svelte", import.meta.url), "utf8");
  assert.match(page, /set_kitchen_table_enabled/);
  assert.match(page, /set_stars_prompts/);
  assert.match(page, /function toggleStars\(\)/);
  assert.match(page, /enterHost\("stars"\)/);
  assert.match(page, /dismissHost\(\)/);
  assert.match(page, /"orbitty:companion-prep"/);
  assert.equal(page.includes("if (!kitchenTableEnabled) return"), false);
  const stars = readFileSync(new URL("../src/lib/StarsPage.svelte", import.meta.url), "utf8");
  assert.match(stars, /<StarsLife/);
  assert.match(stars, /brain_season_set/);
  assert.match(stars, /shouldSyncSeasonDraft/);
  assert.match(stars, /Saving…/);
  assert.match(stars, />Saved</);
  assert.match(stars, /role="switch"/);
  assert.match(stars, /Nudges:/);
  assert.match(stars, /set_stars_prompts/);
  assert.match(stars, /set_kitchen_table_enabled/);
  assert.match(stars, /"orbitty:companion-prep"/);
  assert.match(stars, /arm_companion_mouth/);
  const appearance = readFileSync(new URL("../src/lib/SettingsAppearance.svelte", import.meta.url), "utf8");
  assert.match(appearance, /STARS & North Star nudges/);
  assert.match(appearance, /STARS still opens on a left-click/);
  assert.equal(appearance.includes("Kitchen Table"), false);
  const rustLib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  assert.match(rustLib, /set_kitchen_table_enabled/);
  assert.match(rustLib, /brain_calendar_refresh/);
  const cmds = readFileSync(new URL("../src-tauri/src/coordinator/commands.rs", import.meta.url), "utf8");
  assert.match(cmds, /pub fn set_kitchen_table_enabled/);
  const brain = readFileSync(new URL("../src-tauri/src/companion/brain.rs", import.meta.url), "utf8");
  assert.match(brain, /pub fn brain_calendar_refresh/);
  assert.match(brain, /pub fn season_set/);
  assert.match(brain, /pub fn vip_upsert/);
  assert.match(brain, /pub fn vip_touch/);
  assert.match(brain, /pub fn vip_rm/);
  assert.match(brain, /pub fn promise_add/);
  assert.match(brain, /pub fn promise_done/);
  const tools = readFileSync(new URL("../src-tauri/src/companion/companion_tools.rs", import.meta.url), "utf8");
  for (const name of [
    "brain_season_set",
    "brain_vip_upsert",
    "brain_vip_touch",
    "brain_vip_rm",
    "brain_promise_add",
    "brain_promise_done",
  ]) {
    assert.match(tools, new RegExp(`"${name}"`));
  }
  const control = readFileSync(new URL("../src-tauri/src/agents/control.rs", import.meta.url), "utf8");
  for (const name of [
    "brain.season_set",
    "brain.vip_upsert",
    "brain.vip_touch",
    "brain.vip_rm",
    "brain.promise_add",
    "brain.promise_done",
  ]) {
    assert.match(control, new RegExp(`"${name.replace(".", "\\.")}"`));
  }
  const mcp = readFileSync(new URL("../src-tauri/src/bin/orbitty_mcp.rs", import.meta.url), "utf8");
  assert.match(mcp, /brain\.season_set/);
  assert.match(mcp, /brain\.vip_upsert/);
  assert.match(mcp, /brain\.promise_done/);
});

test("STARS mid-col sections do not shrink and embedded pop-out matches Launchpad", () => {
  const stars = readFileSync(new URL("../src/lib/StarsPage.svelte", import.meta.url), "utf8");
  assert.match(stars, /\.mid-col > \*,\s*\.journal-col > \* \{[\s\S]*?flex:\s*0 0 auto/);
  assert.equal(/\.checkin \{[\s\S]*?min-height:\s*0/.test(stars), false);
  assert.match(stars, /\.s-banner \{[\s\S]*?flex-wrap:\s*wrap/);
  assert.match(stars, /\.s-banner \.day-nav,[\s\S]*?flex-wrap:\s*wrap/);
  assert.match(stars, /onPopout\?: \(\) => void/);
  const pop = stars.indexOf('class="popout"');
  const winx = stars.indexOf('class="winx"');
  assert.ok(pop >= 0 && winx > pop);
  assert.match(stars, /<path d="M15 3h6v6" \/>/);
  assert.match(stars, /<path d="M10 14 21 3" \/>/);
  assert.match(stars, /<path d="M21 14v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5" \/>/);
  const life = readFileSync(new URL("../src/lib/stars/StarsLife.svelte", import.meta.url), "utf8");
  assert.match(life, /\.life \{[\s\S]*?flex:\s*0 0 auto/);
  assert.match(life, /\.row \{[\s\S]*?flex-wrap:\s*wrap/);
  assert.match(life, /overflow-wrap:\s*anywhere/);
  const page = readFileSync(new URL("../src/lib/CompanionPage.svelte", import.meta.url), "utf8");
  assert.match(page, /popoutStars as popoutStarsBody/);
  assert.match(page, /async function popoutStars\(\)/);
  const well = readFileSync(new URL("../src/lib/companion/Well.svelte", import.meta.url), "utf8");
  assert.match(well, /onPopout=\{popoutStars\}/);
  const expand = readFileSync(new URL("../src/lib/companion/pageExpand.svelte.ts", import.meta.url), "utf8");
  assert.match(expand, /export async function popoutStars/);
  const fn = expand.slice(expand.indexOf("export async function popoutStars"));
  assert.match(fn, /set_companion_host", \{ mode: "off" \}/);
  assert.match(fn, /dest_show", \{ dest: "stars" \}/);
});
