<script lang="ts">
  // Stars: planet column, five-spoke radar, trackers, journal / sky folio.
  // Check-ins are explicit. Today with nothing saved is a draft at 3 and
  // is not written until a touch. The first real edit autosaves. Past empty
  // days stay empty.
  // The day cursor is session-only. Writes are load → mutate → save of the
  // whole state object.
  import { invoke } from "@tauri-apps/api/core";
  import { emitTo, listen } from "@tauri-apps/api/event";
  import { onMount, onDestroy, tick } from "svelte";
  import RadarDial from "./stars/RadarDial.svelte";
  import AlmanacFolio from "./stars/AlmanacFolio.svelte";
  import DayPositives from "./stars/DayPositives.svelte";
  import StarsTrackers from "./stars/StarsTrackers.svelte";
  import ReflectSheet from "./stars/ReflectSheet.svelte";
  import StarsPlanetColumn from "./stars/StarsPlanetColumn.svelte";
  import StarsLife from "./stars/StarsLife.svelte";
  import { ledgerBody, withNotes } from "./stars/ledgerBody";
  import { reorderProjects } from "./planetOrder";
  import {
    STARS_SPOKES,
    radarDraft,
    stepSpoke,
    type SpokeKey,
  } from "./stars/radarGeom";
  import { starsColumns, starsGridTemplate, starsLayout, starsScopeTargets } from "./stars/starsLayout";
  import {
    AUTOSAVE_MS,
    autosaveDue,
    columnNext,
    focusOrigin,
    focusStep,
    segmentNext,
    starsFieldGate,
    zoneColumn,
    type FocusWorld,
    type StarsCol,
    type StarsFocus,
    type StarsZone,
  } from "./stars/starsFocus";
  import { withCounterHistory, withTimerStop } from "./stars/trackerHistory";
  import { folioFace, reflectTarget, type StarsView } from "./stars/folioDay";
  import { buildDocs, epochSecToDayKey } from "./skyBag";
  import { listenPaneVis } from "./paneVis";
  import { startPaneDrag } from "./dragPane";
  import WindowTitleRow from "./WindowTitleRow.svelte";
  import { chromeMode, navPlatform, navUa } from "./windowChrome";
  import { MenuRing, type RingDir, type RingStop } from "./menuKeys.svelte";
  import {
    applyHostTokens,
    applyWindowOpacity,
    clampWindowOpacity,
  } from "../themes/apply";
  import "./chrome.css";
  import "./orbit-field.css";
  import type {
    AverageWindow,
    LedgerPage,
    MetricFlags,
    PersistedState,
    Project,
    StarsCheckin,
    StarsSlice,
    Tracker,
  } from "./persist";
  import { elapsedSec, formatElapsed, isTimer } from "./stars/timer";
  import { shouldSyncSeasonDraft } from "./kitchenTableModel";

  let {
    hideLabel = "stars",
    embedded = false,
    onClose,
    onPopout,
    onPrep,
    ringActive = false,
    onRingExit,
    outwardDir = "left" as RingDir,
  }: {
    hideLabel?: string;
    embedded?: boolean;
    onClose?: () => void;
    onPopout?: () => void;
    onPrep?: (text: string) => void;
    ringActive?: boolean;
    onRingExit?: () => void;
    outwardDir?: RingDir;
  } = $props();

  const KNOWN_THEMES = new Set(["systemLight", "systemDark", "terminal"]);

  function osThemeId(): string {
    return window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "systemDark"
      : "systemLight";
  }

  let themeId = $state("");
  let windowOpacity = $state(1.0);
  let starsState = $state<StarsSlice>({ promptsOptIn: false, checkins: {} });
  let projects = $state<Project[]>([]);
  let bagState = $state<PersistedState | null>(null);
  let planetDragging = false;
  let orderDirty = false;
  let trackerScope = $state("overall");
  let mainEl: HTMLElement | null = $state(null);
  let mainW = $state(1040);
  let segment = $state<"checkin" | "trackers" | "journal">("checkin");
  let focusCol = $state<StarsCol>("planets");
  let focusPos = $state<StarsFocus>(focusOrigin("Z1"));
  let closeAddForm: (() => void) | null = null;
  let dayPicking = $state(false);
  let spokeLive = $state(false);
  let reflectOpen = $state(false);
  let reflectHint = $state("");
  let reflectPlan = $state<{ dayKey: string; dayKeyEnd?: string } | null>(null);
  let starsLoaded = $state(false);
  let starsDraft = $state<StarsCheckin>(emptyCheckin());
  let starsSavedDay = $state("");
  let savedLabel = $state("");
  let draftDirty = $state(false);
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  let seasonDraft = $state("");
  let savedSeason = $state("");
  let seasonFocused = $state(false);
  let seasonTimer: ReturnType<typeof setTimeout> | null = null;
  let seasonSaveState = $state<"idle" | "saving" | "saved" | "error">("idle");
  let seasonSaveError = $state("");
  let kitchenTableEnabled = $state(true);
  let trackerOfferAllowed = $state(true);
  const seasonDirty = $derived(seasonDraft !== savedSeason);
  const nudgesOn = $derived(starsState.promptsOptIn || kitchenTableEnabled);

  function handlePrep(text: string) {
    if (onPrep) {
      onPrep(text);
      return;
    }
    emitTo("companion", "orbitty:companion-prep", { text }).catch(() => {});
    invoke("arm_companion_mouth", { id: null, title: null }).catch(() => {});
  }

  function clearSeasonTimer() {
    if (seasonTimer) {
      clearTimeout(seasonTimer);
      seasonTimer = null;
    }
  }

  function scheduleSeasonSave() {
    clearSeasonTimer();
    seasonTimer = setTimeout(() => {
      seasonTimer = null;
      void saveSeason();
    }, 800);
  }

  async function loadBrain() {
    try {
      const next = await invoke<{
        season?: string;
        runway?: { trackerOfferAllowed?: boolean };
      }>("brain_snapshot");
      const incomingSaved = String(next.season ?? "");
      const prevSaved = savedSeason;
      if (shouldSyncSeasonDraft(seasonDraft, prevSaved, incomingSaved, seasonFocused)) {
        seasonDraft = incomingSaved;
      }
      savedSeason = incomingSaved;
      trackerOfferAllowed = next.runway?.trackerOfferAllowed !== false;
    } catch {
      /* next brain:changed */
    }
  }

  async function saveSeason() {
    if (!seasonDirty && seasonSaveState !== "error") return;
    clearSeasonTimer();
    seasonSaveState = "saving";
    seasonSaveError = "";
    try {
      await invoke("brain_season_set", { text: seasonDraft });
      savedSeason = seasonDraft;
      seasonSaveState = "saved";
    } catch (e) {
      seasonSaveState = "error";
      seasonSaveError = String(e);
    }
  }

  async function declineTrackerOffer() {
    try {
      await invoke("brain_cue_dismiss", { category: "tracker_offer" });
      trackerOfferAllowed = false;
    } catch {
      trackerOfferAllowed = false;
    }
  }

  const layout = $derived(starsLayout(mainW));
  const cols = $derived(starsColumns(layout));
  const gridCols = $derived(starsGridTemplate(layout, cols));

  function emptyCheckin(): StarsCheckin {
    return { sleep: 0, terroir: 0, athleticism: 0, relationships: 0, self: 0 };
  }

  function todayKey(): string {
    const d = new Date();
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  }

  let cursorDay = $state(todayKey());
  const isToday = $derived(cursorDay === todayKey());
  const cursorSaved = $derived(starsState.checkins[cursorDay]);
  type StarsNav = StarsView;
  let navView = $state<StarsNav>("day");
  const WINDOWS: Record<Exclude<StarsNav, "day" | "custom">, number> = {
    week: 7,
    month: 30,
    year: 365,
  };
  const avgFrom = $derived(starsState.averageFrom || "");
  const avgTo = $derived(starsState.averageTo || "");
  const bounds = $derived.by(() => {
    if (navView === "day") return { from: cursorDay, to: cursorDay };
    if (navView === "custom") {
      let start = avgFrom || shiftDay(cursorDay, -29);
      let end = avgTo || cursorDay;
      if (start > end) [start, end] = [end, start];
      return { from: start, to: end };
    }
    const key: Exclude<StarsNav, "day" | "custom"> =
      navView === "year" || navView === "month" ? navView : "week";
    return { from: shiftDay(cursorDay, -(WINDOWS[key] - 1)), to: cursorDay };
  });
  const windowSaves = $derived.by(() => {
    const { from, to } = bounds;
    return Object.keys(starsState.checkins)
      .filter((d) => d >= from && d <= to)
      .map((d) => starsState.checkins[d]);
  });
  const avgMode = $derived(navView !== "day");
  const dayEditable = $derived(isToday && !avgMode);
  const windowMean = $derived.by<StarsCheckin | null>(() => {
    const saves = windowSaves;
    if (!saves.length) return null;
    const mean = emptyCheckin();
    for (const { key } of STARS_SPOKES) {
      const vals = saves.map((c) => c[key] ?? 0).filter((n) => n >= 1);
      mean[key] = vals.length ? vals.reduce((acc, n) => acc + n, 0) / vals.length : 0;
    }
    return mean;
  });
  const radarShown = $derived<StarsCheckin | null>(
    avgMode ? windowMean : isToday ? starsDraft : (cursorSaved ?? null),
  );
  const radarIsDraft = $derived(isToday && !avgMode && !draftDirty && !cursorSaved);
  const shown = $derived<StarsCheckin | null>(isToday ? starsDraft : (cursorSaved ?? null));

  const dayFace = $derived(
    folioFace(
      cursorDay,
      starsState.ledgerPages ?? [],
      // MICROTAGS: planet-aware journals plug in here
      () => true,
    ),
  );
  const wordDays = $derived.by(() => {
    const set = new Set<string>();
    const s = bagState;
    if (!s) return set;
    const docs = buildDocs(
      s,
      undefined,
      // MICROTAGS: planet-aware journals plug in here
      () => true,
    );
    for (const d of docs) {
      if (!d.stamped || !d.entries.length) continue;
      set.add(epochSecToDayKey(d.at));
    }
    return set;
  });

  function shiftDay(key: string, delta: number): string {
    const [y, m, d] = key.split("-").map(Number);
    const dt = new Date(y, m - 1, d);
    dt.setDate(dt.getDate() + delta);
    return `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, "0")}-${String(dt.getDate()).padStart(2, "0")}`;
  }
  function prevDay() {
    moveDay(shiftDay(cursorDay, -1));
  }
  function nextDay() {
    const n = shiftDay(cursorDay, 1);
    if (n <= todayKey()) moveDay(n);
  }
  function moveDay(next: string) {
    if (next === cursorDay) return;
    flushAutosave();
    cursorDay = next;
  }

  function clockLabel(d = new Date()): string {
    return `${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;
  }

  function scheduleAutosave() {
    if (!autosaveDue(draftDirty)) return;
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = undefined;
      if (autosaveDue(draftDirty)) void saveStarsToday();
    }, AUTOSAVE_MS);
  }

  function flushAutosave() {
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = undefined;
    }
    if (autosaveDue(draftDirty)) void saveStarsToday();
  }

  function noteEdit() {
    starsSavedDay = "";
    draftDirty = true;
    scheduleAutosave();
  }

  function syncStarsDraft() {
    const today = todayKey();
    const saved = starsState.checkins[today];
    const d = radarDraft(today, today, starsState.checkins);
    if (saved) starsDraft = { ...emptyCheckin(), ...saved };
    else if (d.values) starsDraft = { ...emptyCheckin(), ...d.values };
    else starsDraft = emptyCheckin();
    draftDirty = false;
  }

  async function loadState() {
    try {
      const s = await invoke<PersistedState>("load_state");
      themeId = KNOWN_THEMES.has(s.themeId) ? s.themeId : osThemeId();
      windowOpacity = clampWindowOpacity(s.windowOpacity ?? 1);
      starsState = s.stars ?? { promptsOptIn: false, checkins: {} };
      kitchenTableEnabled = s.companion?.kitchenTableEnabled ?? true;
      bagState = s;
      if (!planetDragging) projects = s.projects ?? [];
      if (trackerScope !== "overall" && !projects.some((p) => p.id === trackerScope)) {
        trackerScope = "overall";
      }
      if (!draftDirty) syncStarsDraft();
      starsLoaded = true;
    } catch {
      // next state:changed / visibility refresh retries
    }
  }

  function setSpoke(key: SpokeKey, v: number) {
    if (!dayEditable) return;
    const n = v <= 0 ? 0 : Math.max(1, Math.min(5, Math.round(v)));
    starsDraft = { ...starsDraft, [key]: n };
    noteEdit();
  }

  function setWin(field: "win1" | "win2" | "grateful", raw: string) {
    if (!dayEditable) return;
    starsDraft = { ...starsDraft, [field]: raw };
    noteEdit();
  }

  function filled(raw: string | undefined): string | undefined {
    const t = (raw ?? "").trim();
    return t ? t : undefined;
  }

  async function saveStarsToday() {
    if (!autosaveDue(draftDirty)) return;
    if (!isToday) return;
    const day = todayKey();
    const clean = emptyCheckin();
    for (const { key } of STARS_SPOKES) {
      const n = Math.round(starsDraft[key] ?? 0);
      clean[key] = n >= 1 ? Math.min(5, n) : 0;
    }
    const win1 = filled(starsDraft.win1);
    const win2 = filled(starsDraft.win2);
    const grateful = filled(starsDraft.grateful);
    if (win1) clean.win1 = win1;
    if (win2) clean.win2 = win2;
    if (grateful) clean.grateful = grateful;
    try {
      const s = await invoke<PersistedState>("load_state");
      const stars = s.stars ?? { promptsOptIn: false, checkins: {} };
      stars.checkins = { ...stars.checkins, [day]: clean };
      s.stars = stars;
      await invoke("save_state", { state: s });
      starsState = stars;
      bagState = s;
      starsSavedDay = day;
      savedLabel = clockLabel();
      draftDirty = false;
    } catch {
      // next Save retries; the draft stays put
    }
  }

  async function setAverageWindow(w: AverageWindow, from?: string, to?: string) {
    starsState = {
      ...starsState,
      averageWindow: w,
      averageFrom: from ?? starsState.averageFrom,
      averageTo: to ?? starsState.averageTo,
    };
    try {
      const s = await invoke<PersistedState>("load_state");
      const stars = s.stars ?? { promptsOptIn: false, checkins: {} };
      stars.averageWindow = w;
      if (from !== undefined) stars.averageFrom = from;
      if (to !== undefined) stars.averageTo = to;
      s.stars = stars;
      await invoke("save_state", { state: s });
      starsState = stars;
      bagState = s;
    } catch {
      // state:changed / next load restores the truth
    }
  }

  async function onNavChange(e: Event) {
    const v = (e.target as HTMLSelectElement).value as StarsNav;
    navView = v;
    // The view swap re-renders the title row and drops the imperative ring.
    // After that paint, put it back on the STARS view select (Z0 index 2, depth 0)
    // so the first Esc steps out of Z0 instead of only restoring the ring.
    await tick();
    focusPos = { ...focusPos, zone: "Z0", index: 2, depth: 0, ctl: 0 };
    applyStarsFocus();
    if (v === "day") return;
    if (v === "custom") {
      const from = avgFrom || shiftDay(cursorDay, -29);
      const to = avgTo || cursorDay;
      void setAverageWindow("custom", from, to);
      return;
    }
    void setAverageWindow(v);
  }

  function onCustomDate(which: "from" | "to", raw: string) {
    const from = which === "from" ? raw : avgFrom || shiftDay(cursorDay, -29);
    const to = which === "to" ? raw : avgTo || cursorDay;
    void setAverageWindow("custom", from, to);
  }

  const menuRing = new MenuRing();
  const NAV_ORDER: StarsNav[] = ["day", "week", "month", "year", "custom"];

  function cycleView(delta: number) {
    const i = NAV_ORDER.indexOf(navView);
    const next = NAV_ORDER[(i + delta + NAV_ORDER.length) % NAV_ORDER.length];
    navView = next;
    if (next === "day") return;
    if (next === "custom") {
      void setAverageWindow("custom", avgFrom || shiftDay(cursorDay, -29), avgTo || cursorDay);
      return;
    }
    void setAverageWindow(next);
  }

  function bumpSpoke(key: SpokeKey, delta: number) {
    if (!isToday || avgMode) return;
    const cur = starsDraft[key] ?? 0;
    setSpoke(key, stepSpoke(cur, delta));
  }

  function saveFromRing() {
    if (!isToday || avgMode) return;
    flushAutosave();
  }

  $effect(() => {
    const stops: RingStop[] = [
      {
        id: "stars-nav",
        confirm: () => cycleView(1),
        arrow: (dir) => {
          if (dir === "up") {
            cycleView(-1);
            return true;
          }
          if (dir === "down") {
            cycleView(1);
            return true;
          }
          return false;
        },
      },
    ];
    for (const s of STARS_SPOKES) {
      stops.push({
        id: `spoke-${s.key}`,
        confirm: saveFromRing,
        arrow: (dir) => {
          if (dir === "up") {
            bumpSpoke(s.key, 1);
            return true;
          }
          if (dir === "down") {
            bumpSpoke(s.key, -1);
            return true;
          }
          return false;
        },
      });
    }
    // Stops only while a host has walked in. The standalone window
    // (and a well that has not) leaves the ring empty so it cannot
    // cycle the day / custom view.
    if (embedded && ringActive) menuRing.setStops(stops);
    else menuRing.setStops([]);
  });

  let detachMenuKeys: (() => void) | undefined;

  async function toggleStarsPrompts() {
    const next = !nudgesOn;
    const prevPrompts = starsState.promptsOptIn;
    const prevKitchen = kitchenTableEnabled;
    starsState = { ...starsState, promptsOptIn: next };
    kitchenTableEnabled = next;
    try {
      await Promise.all([
        invoke("set_stars_prompts", { enabled: next }),
        invoke("set_kitchen_table_enabled", { enabled: next }),
      ]);
    } catch {
      starsState = { ...starsState, promptsOptIn: prevPrompts };
      kitchenTableEnabled = prevKitchen;
    }
  }

  $effect(() => {
    if (!themeId) return;
    document.documentElement.dataset.theme = themeId;
    applyHostTokens(themeId);
    invoke("ensure_glass").catch(() => {});
  });

  $effect(() => {
    if (!themeId) return;
    applyWindowOpacity(windowOpacity);
  });

  $effect(() => {
    let alive = true;
    let un: (() => void) | undefined;
    void loadBrain();
    listen("brain:changed", () => {
      if (alive) void loadBrain();
    }).then((u) => {
      if (!alive) u();
      else un = u;
    });
    return () => {
      alive = false;
      un?.();
    };
  });

  const onReshow = () => {
    starsSavedDay = "";
    savedLabel = "";
    draftDirty = false;
    reflectOpen = false;
    cursorDay = todayKey();
    loadState();
  };

  function newId(prefix: string): string {
    return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  }

  function trackerLines(): { planet: string; label: string; value: string }[] {
    const now = Date.now();
    const out: { planet: string; label: string; value: string }[] = [];
    for (const p of projects) {
      for (const tr of p.trackers ?? []) {
        const value = isTimer(tr) ? formatElapsed(elapsedSec(tr, now)) : String(tr.value ?? 0);
        out.push({ planet: p.name, label: tr.label, value });
      }
    }
    return out;
  }

  function openReflect() {
    const plan = reflectTarget(navView, cursorDay, bounds.from, bounds.to, todayKey());
    if (!plan.ok) {
      reflectHint = plan.hint;
      reflectOpen = false;
      return;
    }
    reflectHint = "";
    reflectPlan = { dayKey: plan.dayKey, dayKeyEnd: plan.dayKeyEnd };
    reflectOpen = true;
  }

  async function writeLedgerPage(flags: MetricFlags, notes = "") {
    const plan = reflectPlan ?? reflectTarget(navView, cursorDay, bounds.from, bounds.to, todayKey());
    if (!("dayKey" in plan)) return;
    const day = plan.dayKey;
    const checkin = day === todayKey() ? starsDraft : (starsState.checkins[day] ?? emptyCheckin());
    const body = withNotes(
      ledgerBody({
        dayKey: plan.dayKeyEnd ? `${day}..${plan.dayKeyEnd}` : day,
        scopeLabel: "All",
        flags,
        spokes: STARS_SPOKES.map((s) => ({ label: s.label, value: checkin[s.key] ?? 0 })),
        wins: [checkin.win1, checkin.win2].map((w) => (w ?? "").trim()).filter(Boolean),
        grateful: (checkin.grateful ?? "").trim(),
        trackers: trackerLines(),
      }),
      notes,
    );
    if (!body.trim()) return;
    const page: LedgerPage = {
      id: newId("led"),
      createdAt: Date.now(),
      dayKey: day,
      scope: "overall",
      body,
      metricFlags: flags,
    };
    if (plan.dayKeyEnd) page.dayKeyEnd = plan.dayKeyEnd;
    try {
      const s = await invoke<PersistedState>("load_state");
      const stars = s.stars ?? { promptsOptIn: false, checkins: {} };
      stars.ledgerPages = [...(stars.ledgerPages ?? []), page];
      s.stars = stars;
      await invoke("save_state", { state: s });
      starsState = stars;
      bagState = s;
      reflectOpen = false;
    } catch {
      // next write retries; flags stay on the sheet
    }
  }

  function reorderPlanetsLive(fromId: string, beforeId: string | null) {
    planetDragging = true;
    const next = reorderProjects(projects, fromId, beforeId);
    if (next === projects) return;
    projects = next;
    orderDirty = true;
  }

  function commitPlanetOrder() {
    const dirty = orderDirty;
    const order = projects.map((p) => p.id);
    orderDirty = false;
    if (!dirty) {
      planetDragging = false;
      return;
    }
    void patchProjects((list) => {
      const byId = new Map(list.map((p) => [p.id, p]));
      const next = order.map((id) => byId.get(id)).filter((p): p is Project => !!p);
      const seen = new Set(next.map((p) => p.id));
      for (const p of list) {
        if (!seen.has(p.id)) next.push(p);
      }
      return next;
    }).finally(() => {
      planetDragging = false;
    });
  }

  async function patchProjects(fn: (projects: Project[]) => Project[]) {
    try {
      const s = await invoke<PersistedState>("load_state");
      s.projects = fn(s.projects ?? []);
      await invoke("save_state", { state: s });
      projects = s.projects;
      bagState = s;
    } catch {
      // next edit retries
    }
  }

  function mapTracker(
    list: Project[],
    projectId: string,
    trackerId: string,
    fn: (t: Tracker) => Tracker,
  ): Project[] {
    return list.map((p) => {
      if (p.id !== projectId) return p;
      return {
        ...p,
        trackers: (p.trackers ?? []).map((t) => (t.id === trackerId ? fn(t) : t)),
      };
    });
  }

  function addTracker(projectId: string, raw: string, kind: "number" | "timer") {
    const label = raw.trim().slice(0, 7);
    if (!label || !projectId) return Promise.resolve();
    const tr: Tracker = { id: newId("tr"), label, value: 0, kind };
    return patchProjects((list) =>
      list.map((p) => (p.id === projectId ? { ...p, trackers: [...(p.trackers ?? []), tr] } : p)),
    );
  }

  function bumpTracker(projectId: string, trackerId: string, delta: number) {
    const day = todayKey();
    void patchProjects((list) =>
      mapTracker(list, projectId, trackerId, (t) => withCounterHistory(t, day, t.value + delta)),
    );
  }

  function setTrackerValue(projectId: string, trackerId: string, raw: string) {
    const n = parseInt(raw.trim(), 10);
    if (!Number.isFinite(n)) return;
    const day = todayKey();
    void patchProjects((list) =>
      mapTracker(list, projectId, trackerId, (t) => (t.value === n ? t : withCounterHistory(t, day, n))),
    );
  }

  function removeTracker(projectId: string, trackerId: string) {
    void patchProjects((list) =>
      list.map((p) => {
        if (p.id !== projectId) return p;
        const next = (p.trackers ?? []).filter((t) => t.id !== trackerId);
        return { ...p, trackers: next.length ? next : undefined };
      }),
    );
  }

  function playTimer(projectId: string, trackerId: string) {
    const stamp = Date.now();
    void patchProjects((list) =>
      mapTracker(list, projectId, trackerId, (t) => ({
        ...t,
        kind: "timer",
        runningSince: t.runningSince ?? stamp,
      })),
    );
  }

  function stopTimer(projectId: string, trackerId: string) {
    const stamp = Date.now();
    const day = todayKey();
    void patchProjects((list) =>
      mapTracker(list, projectId, trackerId, (t) => withTimerStop(t, day, stamp)),
    );
  }

  const onVisibility = () => {
    if (document.hidden) {
      flushAutosave();
      return;
    }
    onReshow();
  };

  let unlisten: (() => void) | undefined;
  let unlistenVis: (() => void) | undefined;
  onMount(async () => {
    if (!embedded) invoke("ensure_glass").catch(() => {});
    unlisten = await listen("state:changed", loadState);
    // Standalone: do not attach the menu ring. Arrows, Return and Esc
    // belong to the Z0–Z7 map (the bubble listener below). The ring
    // attaches only after a host walks in — embedded and ringActive —
    // in the effect under this mount. ringActive is never set on the
    // standalone window; the effect's `!embedded` guard still refuses
    // it if a caller forces the prop.
    if (embedded) {
      void loadState().then(() => syncStarsDraft());
      document.addEventListener("visibilitychange", onVisibility);
      return;
    }
    await loadState();
    syncStarsDraft();
    unlistenVis = await listenPaneVis(hideLabel, (visible) => {
      if (visible) onReshow();
      else flushAutosave();
    });
    document.addEventListener("visibilitychange", onVisibility);
  });
  $effect(() => {
    if (!embedded || !ringActive) return;
    const outward = outwardDir;
    menuRing.onEdge = (dir) => {
      if (dir !== outward) return false;
      onRingExit?.();
      return true;
    };
    detachMenuKeys?.();
    detachMenuKeys = menuRing.attach(() => {
      if (reflectOpen) {
        reflectOpen = false;
        return true;
      }
      if (spokeLive) {
        spokeLive = false;
        focusCol = "middle";
        focusStarsCol("middle");
        return true;
      }
      onRingExit?.();
      return true;
    });
    menuRing.select("stars-nav");
    return () => {
      detachMenuKeys?.();
      detachMenuKeys = undefined;
      menuRing.onEdge = null;
    };
  });

  onMount(() => {
    const el = mainEl;
    if (!el) return;
    const syncW = () => {
      const w = Math.round(el.getBoundingClientRect().width);
      if (w > 0) mainW = w;
    };
    const ro = new ResizeObserver(() => syncW());
    ro.observe(el);
    syncW();
    window.addEventListener("resize", syncW);
    return () => {
      ro.disconnect();
      window.removeEventListener("resize", syncW);
    };
  });

  onMount(() => {
    window.addEventListener("keydown", onStarsKey);
    return () => window.removeEventListener("keydown", onStarsKey);
  });

  onDestroy(() => {
    flushAutosave();
    clearSeasonTimer();
    unlisten?.();
    unlistenVis?.();
    detachMenuKeys?.();
    document.removeEventListener("visibilitychange", onVisibility);
  });

  function onBannerMouseDown(e: MouseEvent) {
    startPaneDrag(e);
  }

  function focusStarsCol(col: StarsCol) {
    const root = mainEl;
    if (!root) return;
    const sel =
      col === "planets" ? ".planet-col" : col === "middle" ? ".mid-col" : ".journal-col";
    root.querySelector<HTMLElement>(sel)?.focus();
  }

  function focusWorld(): FocusWorld {
    const root = mainEl;
    const count = (zone: StarsZone) =>
      root?.querySelectorAll(`[data-focus-zone="${zone}"][data-focus-item]`).length ?? 0;
    const items = root
      ? [...root.querySelectorAll<HTMLElement>('[data-focus-zone="Z4"][data-focus-item]')]
      : [];
    const words = root
      ? [...root.querySelectorAll<HTMLElement>('[data-focus-zone="Z7"][data-focus-item]')]
      : [];
    const colsAttr = Number(root?.querySelector("[data-tracker-cols]")?.getAttribute("data-tracker-cols") ?? "1");
    return {
      layout,
      counts: {
        Z0: count("Z0"),
        Z1: count("Z1"),
        Z2: count("Z2"),
        Z3: count("Z3"),
        Z4: count("Z4"),
        Z5: count("Z5"),
        Z6: count("Z6"),
        Z7: count("Z7"),
      },
      trackerCols: Number.isFinite(colsAttr) && colsAttr > 0 ? colsAttr : 1,
      cardControls: items.map((el) => el.querySelectorAll("[data-focus-ctl]").length),
      cardNumberCtl: items.map((el) => {
        const ctls = [...el.querySelectorAll<HTMLElement>("[data-focus-ctl]")];
        return ctls.findIndex((node) => node.hasAttribute("data-focus-num"));
      }),
      spokeItems: root?.querySelectorAll('[data-focus-zone="Z2"][data-spoke]').length ?? 0,
      wordPoints: words.map((el) => {
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      }),
      embedded,
      outward: outwardDir,
      reflectOpen,
      segment,
    };
  }

  function focusElement(): HTMLElement | null {
    const root = mainEl;
    if (!root) return null;
    if (focusPos.zone === "Z4" && focusPos.depth >= 1) {
      const cards = [...root.querySelectorAll<HTMLElement>('[data-focus-zone="Z4"][data-focus-item]')];
      const card = cards[focusPos.index];
      if (!card) return null;
      if (focusPos.depth === 2) {
        return card.querySelector<HTMLElement>("input.num-in") ?? card.querySelector<HTMLElement>("[data-focus-num]");
      }
      const ctls = [...card.querySelectorAll<HTMLElement>("[data-focus-ctl]")];
      return ctls[focusPos.ctl] ?? card;
    }
    const items = [...root.querySelectorAll<HTMLElement>(`[data-focus-zone="${focusPos.zone}"][data-focus-item]`)];
    return items[focusPos.index] ?? null;
  }

  function applyStarsFocus() {
    const root = mainEl;
    if (!root) return;
    for (const el of root.querySelectorAll<HTMLElement>("[data-stars-focus]")) {
      el.removeAttribute("data-stars-focus");
    }
    const el = focusElement();
    if (!el) return;
    el.setAttribute("data-stars-focus", "1");
    const col = zoneColumn(focusPos.zone);
    if (col !== "title") focusCol = col;
    spokeLive = focusPos.zone === "Z2" && focusPos.depth > 0;
    if (document.activeElement !== el) el.focus();
  }

  function activateStarsFocus() {
    focusElement()?.click();
  }

  function hideStars() {
    flushAutosave();
    if (embedded) onClose?.();
    else invoke("hide_window", { label: hideLabel }).catch(() => {});
  }

  function applyStep(stepped: ReturnType<typeof focusStep>, activate: boolean) {
    if (stepped.exit) {
      onRingExit?.();
      return;
    }
    if (stepped.rootEsc === "reflect") {
      reflectOpen = false;
      return;
    }
    if (stepped.rootEsc === "hide") {
      hideStars();
      return;
    }
    if (stepped.segment) segment = stepped.segment;
    focusPos = stepped.pos;
    spokeLive = stepped.pos.zone === "Z2" && stepped.pos.depth > 0;
    const col = zoneColumn(stepped.pos.zone);
    if (col !== "title") focusCol = col;
    if (activate && stepped.activate) activateStarsFocus();
    applyStarsFocus();
  }

  function onFieldKey(key: "Enter" | "Escape") {
    applyStep(focusStep(focusPos, key, focusWorld()), false);
  }

  function onRadarEdit(open: boolean) {
    if (open) {
      focusPos = { ...focusPos, zone: "Z2", depth: 1 };
      spokeLive = true;
      return;
    }
    if (focusPos.zone === "Z2") focusPos = { ...focusPos, depth: 0 };
    spokeLive = false;
  }

  function onTrackerTyping(open: boolean) {
    focusPos = { ...focusPos, zone: "Z4", depth: open ? 2 : 1 };
  }

  $effect(() => {
    const root = mainEl;
    if (!root) return;
    for (const el of root.querySelectorAll<HTMLElement>(".winx")) {
      if (!el.hasAttribute("data-focus-zone")) {
        el.setAttribute("data-focus-zone", "Z0");
        el.setAttribute("data-focus-item", "");
      }
    }
  });

  function fieldKind(target: EventTarget | null): "select" | "text" | "other" | "none" {
    if (!(target instanceof Element)) return "none";
    const el = target.closest("input, textarea, select, [contenteditable='true']");
    if (!el) return "none";
    const tag = el.tagName;
    if (tag === "SELECT") return "select";
    if (tag === "INPUT" || tag === "TEXTAREA" || el.getAttribute("contenteditable") === "true") return "text";
    return "other";
  }

  function onRegisterAdd(api: { close: () => void } | null) {
    closeAddForm = api?.close ?? null;
  }

  async function landAddForm() {
    await tick();
    const n = focusWorld().counts.Z4 ?? 1;
    const index = focusPos.zone === "Z4" ? focusPos.index : Math.max(0, n - 1);
    focusPos = { ...focusPos, zone: "Z4", index, depth: 1, ctl: 0 };
    applyStarsFocus();
  }

  async function keepStarsFocus() {
    await tick();
    applyStarsFocus();
  }

  async function onAddFocus(where: "add" | "commit") {
    await tick();
    if (where === "commit") {
      const ctls = focusWorld().cardControls[focusPos.index] ?? 1;
      focusPos = { ...focusPos, zone: "Z4", depth: 1, ctl: Math.max(0, ctls - 1) };
    } else {
      const n = focusWorld().counts.Z4 ?? 1;
      const index = Math.max(0, n - 1);
      focusPos = { ...focusPos, zone: "Z4", index, depth: 0, ctl: 0 };
    }
    applyStarsFocus();
  }

  function onStarsKey(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
    const t = e.target;
    const kind = fieldKind(t);
    const inAddForm = t instanceof Element && !!t.closest("[data-add-form]");
    const gate = starsFieldGate(kind, e.key, focusPos.depth, inAddForm);
    if (gate === "swallow") return;
    if (gate === "select-native") return;
    const selectArrow =
      kind === "select" &&
      (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "ArrowUp" || e.key === "ArrowDown");
    const eat = () => {
      if (!selectArrow) e.preventDefault();
    };
    if (e.key === "Tab" && inAddForm && focusPos.zone === "Z4" && focusPos.depth >= 1) {
      eat();
      const ctls = focusWorld().cardControls[focusPos.index] ?? 0;
      if (ctls > 0) focusPos = { ...focusPos, depth: 1, ctl: Math.min(ctls - 1, focusPos.ctl + 1) };
      applyStarsFocus();
      return;
    }
    if (e.key === "Escape" && inAddForm && !reflectOpen) {
      eat();
      closeAddForm?.();
      const n = focusWorld().counts.Z4 ?? 1;
      const index = focusPos.zone === "Z4" ? focusPos.index : Math.max(0, n - 1);
      focusPos = { ...focusPos, zone: "Z4", index, depth: 0, ctl: 0 };
      void (async () => {
        await tick();
        applyStarsFocus();
      })();
      return;
    }
    if (layout === "single" && (e.key === "ArrowLeft" || e.key === "ArrowRight") && !(inAddForm && focusPos.depth > 0)) {
      eat();
      const stepped = focusStep(focusPos, e.key, focusWorld());
      segment = stepped.segment ?? segmentNext(segment, e.key === "ArrowRight" ? "right" : "left");
      focusPos = stepped.pos;
      applyStarsFocus();
      return;
    }
    if (e.key === "Enter" || e.key === "Escape" || e.key === "Home" || e.key === "End") {
      eat();
      const el = focusElement();
      const openingAdd =
        e.key === "Enter" &&
        !!el &&
        !el.closest("[data-add-form]") &&
        el.tagName === "BUTTON" &&
        el.classList.contains("add");
      const stepped = focusStep(focusPos, e.key, focusWorld());
      applyStep(stepped, true);
      if (openingAdd) void landAddForm();
      return;
    }
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "ArrowUp" && e.key !== "ArrowDown") {
      return;
    }
    if (spokeLive && (e.key === "ArrowUp" || e.key === "ArrowDown" || e.key === "ArrowLeft" || e.key === "ArrowRight")) return;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      const dir = e.key === "ArrowRight" ? "right" : "left";
      const stepped = focusStep(focusPos, e.key, focusWorld());
      if (layout !== "single" && stepped.column) {
        const from = zoneColumn(focusPos.zone);
        const col = from === "title" ? focusPos.titleFrom : from;
        const next = columnNext(layout, col, dir, { embedded, outward: outwardDir });
        if (next.exit) {
          eat();
          onRingExit?.();
          return;
        }
        if (next.col !== focusCol) {
          eat();
          spokeLive = false;
          focusCol = next.col;
          focusPos = stepped.pos;
          focusStarsCol(next.col);
          applyStarsFocus();
        }
        return;
      }
      eat();
      focusPos = stepped.pos;
      applyStarsFocus();
      return;
    }
    eat();
    const stepped = focusStep(focusPos, e.key, focusWorld());
    focusPos = stepped.pos;
    const col = zoneColumn(stepped.pos.zone);
    if (col !== "title") focusCol = col;
    applyStarsFocus();
  }

  const showCheckin = $derived(layout !== "single" || segment === "checkin");
  const showTrackers = $derived(layout !== "single" || segment === "trackers");
  const showJournal = $derived(layout !== "single" || segment === "journal");
</script>

{#snippet dayNav()}
  <div class="day-nav">
    <button class="mini" data-focus-zone="Z0" data-focus-item onclick={prevDay} title="Previous day" aria-label="Previous day">‹</button>
    <button
      type="button"
      class="day-label"
      data-focus-zone="Z0"
      data-focus-item
      onclick={() => (dayPicking = !dayPicking)}
      aria-label="Choose day"
    >{isToday ? `Today · ${cursorDay}` : cursorDay}</button>
    <button
      class="mini"
      data-focus-zone="Z0"
      data-focus-item={isToday ? undefined : ""}
      onclick={nextDay}
      disabled={isToday}
      title="Next day"
      aria-label="Next day">›</button>
    <select
      class="nav-view"
      class:mkey-sel={menuRing.activeId === "stars-nav"}
      data-mkey="stars-nav"
      data-focus-zone="Z0"
      data-focus-item
      value={navView}
      onchange={onNavChange}
      aria-label="STARS view"
    >
      <option value="day">Day</option>
      <option value="week">7 days</option>
      <option value="month">30 days</option>
      <option value="year">1 year</option>
      <option value="custom">Custom…</option>
    </select>
    <button
      type="button"
      class="pill-switch"
      class:on={nudgesOn}
      role="switch"
      aria-checked={nudgesOn}
      data-focus-zone="Z0"
      data-focus-item
      onmousedown={(e) => e.stopPropagation()}
      onclick={toggleStarsPrompts}
      title="STARS & North Star nudges (same as right-clicking Spark)"
    >
      <span class="pill-label">Nudges: {nudgesOn ? "On" : "Off"}</span>
      <span class="pill-track" aria-hidden="true"><span class="pill-thumb"></span></span>
    </button>
    {#if dayPicking}
      <input
        class="nav-date"
        type="date"
        data-focus-zone="Z0"
        data-focus-item
        value={cursorDay}
        max={todayKey()}
        onchange={(e) => {
          const raw = (e.currentTarget as HTMLInputElement).value;
          if (raw && raw <= todayKey()) moveDay(raw);
          dayPicking = false;
        }}
        aria-label="Jump to day"
      />
    {/if}
    {#if navView === "custom"}
      <input
        class="nav-date"
        type="date"
        data-focus-zone="Z0"
        data-focus-item
        value={avgFrom || shiftDay(cursorDay, -29)}
        max={avgTo || cursorDay}
        onchange={(e) => onCustomDate("from", (e.currentTarget as HTMLInputElement).value)}
        aria-label="Average from"
      />
      <input
        class="nav-date"
        type="date"
        data-focus-zone="Z0"
        data-focus-item
        value={avgTo || cursorDay}
        min={avgFrom || ""}
        max={todayKey()}
        onchange={(e) => onCustomDate("to", (e.currentTarget as HTMLInputElement).value)}
        aria-label="Average to"
      />
    {/if}
  </div>
{/snippet}

<main class="stars orbit-field" class:embedded bind:this={mainEl} data-layout={layout} data-ready={starsLoaded ? "1" : "0"}>
  {#if embedded}
  <!-- Embedded STARS well keeps today's banner, pop-out, and ×. -->
  <header class="s-banner" onmousedown={onBannerMouseDown}>
    <h1>STARS</h1>
    {@render dayNav()}
    <div class="s-banner-acts">
      <button
        type="button"
        class="popout"
        hidden={!onPopout}
        data-focus-zone="Z0"
        data-focus-item
        onmousedown={(e) => e.stopPropagation()}
        onclick={() => onPopout?.()}
        aria-label="Pop out STARS"
        title="Pop out to the STARS window — the well closes, the companion stays"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M15 3h6v6" />
          <path d="M10 14 21 3" />
          <path d="M21 14v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5" />
        </svg>
      </button>
      <button
        class="winx"
        data-focus-zone="Z0"
        data-focus-item
        onmousedown={(e) => e.stopPropagation()}
        onclick={() => {
          flushAutosave();
          onClose?.();
        }}
        title="Dismiss the STARS well — the companion stays"
        aria-label="Dismiss STARS">×</button
      >
    </div>
  </header>
  {:else}
  <WindowTitleRow
    title="Stars"
    mode={chromeMode(navUa(), navPlatform())}
    label="stars"
    closeLabel="Hide STARS"
    onClose={() => hideStars()}
    chips={dayNav}
  />
  {/if}

  {#if layout === "single"}
    <div class="segments" role="tablist" aria-label="Stars sections">
      <button type="button" role="tab" data-seg="checkin" data-focus-zone="Z0" data-focus-item aria-selected={segment === "checkin"} onclick={() => (segment = "checkin")}>Check-in</button>
      <button type="button" role="tab" data-seg="trackers" data-focus-zone="Z0" data-focus-item aria-selected={segment === "trackers"} onclick={() => (segment = "trackers")}>Trackers</button>
      <button type="button" role="tab" data-seg="journal" data-focus-zone="Z0" data-focus-item aria-selected={segment === "journal"} onclick={() => (segment = "journal")}>Journal</button>
    </div>
  {/if}

  <div class="s-body" style="grid-template-columns: {gridCols}">
    {#if layout !== "single"}
      <StarsPlanetColumn
        {projects}
        scope={trackerScope}
        dots={layout === "dots"}
        active={focusCol === "planets" && !spokeLive}
        onScope={(id) => (trackerScope = id)}
        onReorder={reorderPlanetsLive}
        onReorderCommit={commitPlanetOrder}
      />
    {/if}
    {#if showCheckin || showTrackers}
      <div class="mid-col" role="listbox" aria-label="Radar and trackers" tabindex="0" data-stars-col="middle">
        {#if showCheckin}
          <section class="checkin" aria-label="Check-in">
            <RadarDial
              spokes={STARS_SPOKES}
              shown={radarShown}
              editable={dayEditable}
              {avgMode}
              draft={radarIsDraft}
              live={spokeLive}
              activeId={menuRing.activeId}
              onSet={(key, v) => setSpoke(key as SpokeKey, v)}
              onRadarEdit={onRadarEdit}
            />
            <DayPositives
              win1={shown?.win1 ?? ""}
              win2={shown?.win2 ?? ""}
              grateful={shown?.grateful ?? ""}
              editable={dayEditable}
              onChange={setWin}
              onFieldKey={onFieldKey}
            />
            <label class="season-box">
              <span class="season-lbl">Season / North Star</span>
              <p class="season-help">What matters most this stretch (1–3 lines). Your Companion uses this as its compass.</p>
              <textarea
                rows="2"
                bind:value={seasonDraft}
                maxlength="4096"
                placeholder="e.g. Ship Orbitty Alpha cleanly. Protect evenings with family."
                onfocus={() => (seasonFocused = true)}
                onblur={() => {
                  seasonFocused = false;
                  if (seasonDirty) void saveSeason();
                }}
                oninput={scheduleSeasonSave}
              ></textarea>
              <span class="save-row">
                <button class="mini" type="button" data-focus-zone="life" data-focus-item onclick={() => void saveSeason()}>Save</button>
                {#if seasonSaveState === "saving"}
                  <span class="season-help">Saving…</span>
                {:else if seasonSaveState === "saved"}
                  <span class="season-help">Saved</span>
                {:else if seasonSaveState === "error"}
                  <span class="season-help">{seasonSaveError || "Could not save."}</span>
                {/if}
              </span>
            </label>
            <p class="stars-note">
              {#if !isToday}
                {cursorSaved ? `Saved for ${cursorDay}` : "No save"}
              {:else if draftDirty}
                Unsaved
              {:else if starsSavedDay}
                Saved {savedLabel}
              {:else}
                Saved
              {/if}
            </p>
          </section>
          <StarsLife {seasonDraft} onPrep={handlePrep} />
        {/if}
        {#if showTrackers}
          <StarsTrackers
            {projects}
            scope={starsScopeTargets(trackerScope).trackers}
            today={todayKey()}
            showPlanetMenu={layout === "single"}
            onScope={(id) => (trackerScope = id)}
            onAdd={addTracker}
            onBump={bumpTracker}
            onSetValue={setTrackerValue}
            onRemove={removeTracker}
            onPlay={playTimer}
            onStop={stopTimer}
            onTyping={onTrackerTyping}
            onAddFocus={onAddFocus}
            onKeepFocus={keepStarsFocus}
            onRegister={onRegisterAdd}
            {trackerOfferAllowed}
            onDeclineOffer={declineTrackerOffer}
          />
        {/if}
      </div>
    {/if}
    {#if showJournal}
      <div class="journal-col" role="region" aria-label="Journal" tabindex="-1" data-stars-col="trackers">
        <AlmanacFolio
          pages={starsState.ledgerPages ?? []}
          {projects}
          dayKey={cursorDay}
          rangeFrom={bounds.from}
          rangeTo={bounds.to}
          view={navView}
          today={todayKey()}
          face={dayFace}
          hint={reflectHint}
          hasWords={(day) => wordDays.has(day)}
          onReflect={openReflect}
          onSelectDay={(day) => moveDay(day)}
        />
      </div>
    {/if}
  </div>
  {#if reflectOpen}
    <ReflectSheet onClose={() => (reflectOpen = false)} onWrite={writeLedgerPage} />
  {/if}
</main>

<style>
  .season-box {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 8px;
  }
  .season-lbl {
    font-size: 11px;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--dim);
  }
  .season-help {
    margin: 0;
    font-size: 0.72rem;
    color: var(--dim);
  }
  .save-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .season-box textarea {
    width: 100%;
    box-sizing: border-box;
    font: inherit;
    font-size: 13px;
    color: var(--ink);
    background: var(--panel-fill, var(--panel));
    border: 1px solid var(--edge);
    border-radius: 8px;
    padding: 6px 8px;
    resize: vertical;
    min-height: 48px;
  }
  .stars {
    position: relative;
    height: 100vh;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    box-sizing: border-box;
    color: var(--ink);
    background: var(--bg);
    font-family:
      "SF Pro Text", "SF Pro Display", system-ui, -apple-system,
      BlinkMacSystemFont, "Helvetica Neue", sans-serif;
  }

  .stars.embedded {
    height: 100%;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  .s-banner {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 6px 8px;
    min-height: 38px;
    height: auto;
    flex-wrap: wrap;
    padding: 6px 10px;
    border-bottom: 1px solid var(--edge);
    user-select: none;
    -webkit-user-select: none;
    cursor: grab;
  }
  .s-banner:active {
    cursor: grabbing;
  }

  .s-banner h1 {
    margin: 0;
    font-size: 0.9rem;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .s-banner .day-nav,
  :global(.wtr-chips) .day-nav {
    flex: 1;
    margin: 0;
    justify-content: flex-start;
    flex-wrap: wrap;
    gap: 4px 6px;
    min-width: 0;
  }

  .s-banner-acts {
    flex: none;
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .popout[hidden] {
    display: none;
  }

  .popout {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    padding: 0;
    color: var(--dim);
    background: transparent;
    border: none;
    border-radius: 6px;
    cursor: pointer;
  }

  .popout:hover {
    color: var(--accent);
    background: var(--panel-fill, var(--panel));
  }

  .popout svg {
    width: 13px;
    height: 13px;
    display: block;
  }

  .nav-view,
  .nav-date,
  .segments button,
  .mini {
    font: inherit;
    color: var(--ink);
    background: var(--panel-fill, var(--panel));
    border: 1px solid var(--edge);
    border-radius: 7px;
  }

  .nav-view {
    font-size: 0.72rem;
    padding: 2px 6px;
    margin-left: 6px;
  }

  .nav-date {
    font-size: 0.68rem;
    padding: 1px 4px;
    max-width: 9.2rem;
    background: var(--panel-fill, var(--panel));
  }

  .s-banner .winx {
    margin-left: 4px;
  }

  .segments {
    display: flex;
    gap: 4px;
    padding: 8px 12px 0;
    flex: none;
  }

  .segments button {
    font-size: 0.72rem;
    min-height: 28px;
    padding: 2px 10px;
    background: transparent;
    cursor: pointer;
  }

  .segments button[aria-selected="true"] {
    background: var(--panel-fill);
  }

  .s-body {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    display: grid;
    align-items: stretch;
    gap: 10px;
    padding: 10px 12px 12px;
  }

  .s-body > * {
    min-width: 0;
    max-width: 100%;
  }

  .mid-col,
  .journal-col {
    min-width: 0;
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .mid-col > *,
  .journal-col > * {
    flex: 0 0 auto;
    min-width: 0;
    max-width: 100%;
  }

  :global(.stars [data-focus-zone][data-stars-focus="1"]:not(#_)) {
    outline: none;
    box-shadow: var(--focus-ring);
    animation: none;
  }

  :global(.stars select[data-focus-zone][data-stars-focus="1"]:not(#_)) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  :global(:root[data-theme="terminal"] .stars [data-focus-zone][data-stars-focus="1"]:not(#_)) {
    box-shadow: none;
    outline: 1px solid var(--ink);
    background: transparent;
  }

  .checkin {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .checkin > * {
    flex: 0 0 auto;
    min-width: 0;
  }

  .day-nav {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    margin: 2px 0 4px;
  }

  .day-label {
    min-width: 0;
    white-space: nowrap;
    padding: 0 4px;
    text-align: center;
    font: inherit;
    font-size: 0.72rem;
    color: var(--ink);
    font-variant-numeric: tabular-nums;
    background: transparent;
    border: none;
    cursor: pointer;
  }

  .stars-note {
    font-size: 0.64rem;
    color: var(--dim);
    margin: 4px 0 0;
  }

  :global(.checkin .positives .field) {
    border: 1px solid var(--edge);
    border-radius: 6px;
    padding: 5px 8px;
    background: var(--bg-fill, var(--bg));
  }

  .mini {
    font-size: 0.68rem;
    padding: 3px 8px;
    min-height: 24px;
    cursor: pointer;
  }

  .mini:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .pill-switch {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    flex: none;
    font: inherit;
    font-size: 0.72rem;
    color: var(--ink);
    background: transparent;
    border: none;
    cursor: pointer;
    padding: 0;
  }
  .pill-track {
    position: relative;
    width: 34px;
    height: 18px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--dim) 45%, var(--panel));
    border: 1px solid var(--edge);
    flex: none;
  }
  .pill-switch.on .pill-track {
    background: color-mix(in srgb, var(--accent) 85%, var(--panel));
    border-color: var(--accent);
  }
  .pill-thumb {
    position: absolute;
    top: 1px;
    left: 1px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--ink);
    transition: left 120ms ease;
  }
  .pill-switch.on .pill-thumb {
    left: 17px;
  }
</style>
