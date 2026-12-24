import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

function src(rel: string): string {
  return readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");
}

test("zero Matt bible in bitty-crew packs; SettingsPacks constrains license width", () => {
  const packs = new URL("../brand/bitty-crew/packs", import.meta.url);
  for (const name of readdirSync(packs)) {
    const man = new URL(`../brand/bitty-crew/packs/${name}/manifest.json`, import.meta.url);
    try {
      const text = readFileSync(man, "utf8");
      assert.doesNotMatch(text, /Matt bible/);
      assert.match(text, /Orbitty Season 1 \(Bundled\)/);
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code === "ENOENT") continue;
      throw e;
    }
  }
  const packsUi = src("src/lib/SettingsPacks.svelte");
  const licAt = packsUi.indexOf(".pack-license {");
  assert.ok(licAt > 0);
  const licCss = packsUi.slice(licAt, packsUi.indexOf("}", licAt));
  assert.match(licCss, /max-width:\s*140px/);
});

test("zero -fkt placeholder leaks in Mouth.svelte", () => {
  const mouth = src("src/lib/companion/Mouth.svelte");
  assert.doesNotMatch(mouth, /-fkt/);
});

test("ClaimPromptPage guards empty/placeholder App prompts", () => {
  const claim = src("src/lib/ClaimPromptPage.svelte");
  assert.match(claim, /placeholderArm/);
  assert.match(claim, /n === "App"/);
  assert.match(claim, /projects\.length === 0/);
  assert.match(claim, /hide_claim_prompt/);
});

test("SettingsPage standalone close button keeps Connected Agents and flex-wrap", () => {
  const settings = src("src/lib/SettingsPage.svelte");
  assert.match(settings, /Connected Agents/);
  const tabsAt = settings.indexOf(".tabs {");
  assert.ok(tabsAt > 0);
  const tabsCss = settings.slice(tabsAt, settings.indexOf("}", tabsAt));
  assert.match(tabsCss, /flex-wrap:\s*wrap/);
  assert.match(settings, /aria-label="Close settings"/);
  assert.match(settings, /hide_window[\s\S]*settings/);
});

test("bundled pack manifests scrub leftover bible/imagine copy", () => {
  const dirs = [
    "brand/bitty-crew/packs",
    "brand/imagine-walkers/packs",
    "brand/droid-crew/packs",
  ];
  let counted = 0;
  for (const dir of dirs) {
    const packs = new URL(`../${dir}`, import.meta.url);
    for (const name of readdirSync(packs)) {
      const man = new URL(`../${dir}/${name}/manifest.json`, import.meta.url);
      try {
        const text = readFileSync(man, "utf8");
        assert.doesNotMatch(text, /Matt bible/);
        assert.doesNotMatch(text, /Grok Imagine/);
        assert.doesNotMatch(text, /blessed 2026/);
        counted++;
      } catch (e) {
        if ((e as NodeJS.ErrnoException).code === "ENOENT") continue;
        throw e;
      }
    }
  }
  assert.ok(counted > 0);
});

test("Herding Cats Easter egg stays in Settings and YardWarn", () => {
  const settings = src("src/lib/SettingsAppearance.svelte");
  assert.match(settings, />Herding Cats\u2026<\/button>/);
  assert.match(settings, /Open the Herding Cats confirm/);
  const yard = src("src/lib/YardWarnPage.svelte");
  assert.match(yard, /<h1>Herding Cats\?<\/h1>/);
  assert.match(yard, /aria-label="Close Herding Cats"/);
});

test("ModelSetup persists 0-AI skip across views", () => {
  const setup = src("src/lib/ModelSetup.svelte");
  assert.match(setup, /orbitty\.skip0ai/);
  assert.match(setup, /localStorage\.setItem\(SKIP_KEY, "1"\)/);
  assert.match(setup, /localStorage\.removeItem\(SKIP_KEY\)/);
  assert.match(setup, /alwaysOffer && skipped/);
  assert.match(setup, /alwaysOffer && skipped && !attached/);
  assert.match(setup, /skipped && !attached/);
  assert.match(setup, /0-AI mode ·/);
});

test("panes.rs lowers always_on_top when untrusted, pre-Comms show_companion, pair surface", () => {
  const panes = src("src-tauri/src/windows/panes.rs");
  assert.match(panes, /fn apply_untrusted_chrome/);
  assert.match(panes, /set_always_on_top\(false\)/);
  assert.match(panes, /accessibility_status\(\)\.trusted/);
  const companionAt = panes.indexOf("fn show_companion");
  assert.ok(companionAt > 0);
  const companionFn = panes.slice(companionAt, panes.indexOf("\npub", companionAt + 1));
  assert.match(companionFn, /companion_unlocked/);
  assert.match(companionFn, /show_landing/);
  assert.match(companionFn, /projects\.is_empty/);
  const pairAt = panes.indexOf("fn show_pair_surface");
  assert.ok(pairAt > 0);
  const pairFn = panes.slice(pairAt, panes.indexOf("\npub", pairAt + 1));
  assert.match(pairFn, /show_landing/);
  assert.match(pairFn, /show_settings/);
  assert.match(pairFn, /orbitty:settings-tab/);
  assert.match(pairFn, /"agents"/);
  assert.match(pairFn, /"main"/);
});

test("build-tester-dmg packages Open Anyway txt guide", () => {
  const sh = src("scripts/build-tester-dmg.sh");
  assert.match(sh, /Open Anyway - read me first\.txt/);
  const testSh = src("scripts/test_build_tester_dmg.sh");
  assert.match(testSh, /Open Anyway - read me first\.txt/);
});

test("lib.rs wires Settings in the macOS app menu", () => {
  const lib = src("src-tauri/src/lib.rs");
  assert.match(lib, /macos_settings/);
  assert.match(lib, /Settings…/);
  assert.match(lib, /CmdOrCtrl\+,/);
  assert.match(lib, /panes::show_settings/);
});

test("stage-arch does not paint a stray Planets chrome bar", () => {
  const chrome = src("src/lib/rail/Chrome.svelte");
  const input = src("src/lib/rail/railInput.ts");
  assert.match(input, /export function stageShowsPlanetsChrome/);
  assert.match(chrome, /\{#if rail\.embedded\}/);
  assert.doesNotMatch(chrome, /rail-crumb-row/);
  assert.match(src("src-tauri/src/windows/panes.rs"), /rail_stage_apply\(&app, false\)/);
});

test("Landing .stone scrolls chips and does not clip the empty-planet footer", () => {
  const landing = src("src/lib/LandingPage.svelte");
  const stoneAt = landing.indexOf(".stone {");
  assert.ok(stoneAt > 0);
  const stoneCss = landing.slice(stoneAt, landing.indexOf("}", stoneAt));
  assert.match(stoneCss, /overflow:\s*hidden/);
  assert.doesNotMatch(stoneCss, /overflow:\s*auto/);
  const chipsAt = landing.indexOf(".chips {");
  assert.ok(chipsAt > 0);
  const chipsCss = landing.slice(chipsAt, landing.indexOf("}", chipsAt));
  assert.match(chipsCss, /overflow-y:\s*auto/);
  assert.match(chipsCss, /min-height:\s*0/);
  assert.match(landing, /\+ Name an empty planet/);
});

test("Herding Cats yard-warn banner spacing and content-fit height", () => {
  const panes = src("src-tauri/src/windows/panes.rs");
  assert.match(panes, /"yard-warn" => Some\(\("", 400\.0, 268\.0, None\)\)/);
  const yard = src("src/lib/YardWarnPage.svelte");
  const bannerAt = yard.indexOf(".s-banner {");
  assert.ok(bannerAt > 0);
  const bannerCss = yard.slice(bannerAt, yard.indexOf("}", bannerAt));
  assert.match(bannerCss, /gap:\s*12px/);
  const bodyAt = yard.indexOf(".s-body {");
  assert.ok(bodyAt > 0);
  const bodyCss = yard.slice(bodyAt, yard.indexOf("}", bodyAt));
  assert.match(bodyCss, /display:\s*flex/);
  const panelAt = yard.indexOf(".panel {");
  assert.ok(panelAt > 0);
  const panelCss = yard.slice(panelAt, yard.indexOf("}", panelAt));
  assert.match(panelCss, /flex:\s*1/);
});

test("BUILD_INFO notarize_line follows --notarize", () => {
  const sh = src("scripts/build-tester-dmg.sh");
  assert.match(sh, /notarize_line=/);
  assert.match(sh, /notarized \(Apple Notary\)/);
  assert.match(sh, /\$notarize_line/);
});
