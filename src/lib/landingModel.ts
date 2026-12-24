/** Pure Beat 0 landing decisions. No Svelte. node:test imports this file. */

export type LandingStory = {
  v: number;
  skipped: boolean;
  coachDone: boolean;
};

export type LandingChip = {
  id: string;
  app: string;
  title: string;
  suggestedPlanet: string;
};

export type LandingWindowIn = {
  id?: string | null;
  appName?: string | null;
  app?: string | null;
  title?: string | null;
  bundleId?: string | null;
  stableKey?: string | null;
};

export function landingDue(input: {
  trusted: boolean;
  stateLoaded: boolean;
  claimsCount: number;
  projectsCount: number;
  story: LandingStory;
  embedded: boolean;
}): boolean {
  return (
    input.trusted &&
    input.stateLoaded &&
    !input.embedded &&
    input.claimsCount === 0 &&
    input.projectsCount === 0 &&
    input.story.v === 1 &&
    !input.story.skipped &&
    !input.story.coachDone
  );
}

function isOrbittyWindow(w: LandingWindowIn): boolean {
  const bundle = (w.bundleId ?? "").toLowerCase();
  if (bundle.includes("space.orbitty")) return true;
  const app = (w.appName || w.app || "").trim().toLowerCase();
  return app === "orbitty" || app.startsWith("orbitty ");
}

function isNamelessHelper(w: LandingWindowIn): boolean {
  const id = (w.id ?? "").trim();
  if (!id) return true;
  const app = (w.appName || w.app || "").trim();
  const title = (w.title ?? "").trim();
  if (!app && !title) return true;
  if (!title && /helper|agent|item-0|window/i.test(app)) return true;
  return false;
}

export function suggestPlanetName(app: string, title: string): string {
  const a = app.trim();
  const t = title.trim();
  let raw = a;
  if (t && t.toLowerCase() !== a.toLowerCase() && !/^(untitled|window)$/i.test(t)) {
    const base = t.split(/[/\\]/).pop() || t;
    const cut = base.split(/\s+[—–\-|•]\s+/)[0] || base;
    raw = cut.replace(/\.[a-z0-9]{1,5}$/i, "").trim() || a;
  }
  const out = raw.slice(0, 24).trim();
  return out || "Planet";
}

export function pickLandingWindows(
  windows: LandingWindowIn[],
  limit = 3,
): LandingChip[] {
  const cap = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 3;
  const seenIds = new Set<string>();
  const seenNames = new Set<string>();
  const out: LandingChip[] = [];
  for (const w of windows) {
    if (out.length >= cap) break;
    if (isOrbittyWindow(w) || isNamelessHelper(w)) continue;
    const id = (w.id ?? "").trim();
    if (seenIds.has(id)) continue;
    const app = (w.appName || w.app || "").trim() || "App";
    const title = (w.title ?? "").trim() || app;
    const key = `${app.toLowerCase()}|${title.toLowerCase()}`;
    if (seenNames.has(key)) continue;
    seenIds.add(id);
    seenNames.add(key);
    out.push({
      id,
      app,
      title,
      suggestedPlanet: suggestPlanetName(app, title),
    });
  }
  return out;
}
