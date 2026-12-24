export type VipStatus = "overdue" | "due-soon" | "ok";

export type Vip = {
  id: string;
  name: string;
  cadenceDays: number;
  lastTouchTs: number;
  note?: string | null;
  status?: VipStatus;
};

export type CalEvent = {
  title: string;
  startTs: number;
  endTs: number;
  allDay?: boolean;
  calendar?: string;
};

export type CalInfo = {
  title: string;
  source: string;
};

export function formatSyncedCalendars(calendars: CalInfo[]): string {
  const groups = new Map<string, string[]>();
  for (const c of calendars) {
    const title = (c.title ?? "").trim();
    if (!title) continue;
    const source = (c.source ?? "").trim() || "Other";
    const row = groups.get(source) ?? [];
    row.push(title);
    groups.set(source, row);
  }
  return [...groups.entries()]
    .map(([src, titles]) => `${src}: ${titles.join(", ")}`)
    .join(" · ");
}

export type PromiseRow = {
  id: string;
  text: string;
  dueDay?: string | null;
  dueToday?: boolean;
};

export type PrepKind = "calendar" | "vip" | "promise";

export type PrepItem = {
  kind: PrepKind;
  title: string;
  detail?: string;
};

export function vipStatus(vip: Vip, nowTs: number): VipStatus {
  if (vip.status) return vip.status;
  const cadence = Math.max(1, vip.cadenceDays || 1) * 86400;
  const due = vip.lastTouchTs > 0 ? vip.lastTouchTs + cadence : nowTs;
  if (nowTs >= due) return "overdue";
  if (nowTs + 2 * 86400 >= due) return "due-soon";
  return "ok";
}

export function sortVips(vips: Vip[], nowTs: number): Vip[] {
  const rank = (s: VipStatus) => (s === "overdue" ? 0 : s === "due-soon" ? 1 : 2);
  return [...vips].sort((a, b) => {
    const ra = rank(vipStatus(a, nowTs));
    const rb = rank(vipStatus(b, nowTs));
    if (ra !== rb) return ra - rb;
    return a.name.localeCompare(b.name);
  });
}

export function dayKey(ts: number): string {
  const d = new Date(ts * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function groupEventsByDay(events: CalEvent[]): { day: string; events: CalEvent[] }[] {
  const map = new Map<string, CalEvent[]>();
  const sorted = [...events].sort((a, b) => a.startTs - b.startTs);
  for (const ev of sorted) {
    const key = dayKey(ev.startTs);
    const row = map.get(key) ?? [];
    row.push(ev);
    map.set(key, row);
  }
  return [...map.entries()].map(([day, events]) => ({ day, events }));
}

export function prepPrompt(item: PrepItem, season: string): string {
  const seasonBit = season.trim()
    ? `Season:\n${season.trim()}\n\n`
    : "";
  if (item.kind === "calendar") {
    return `${seasonBit}Prep me for this calendar event (local titles only, no cloud): ${item.title}${item.detail ? ` (${item.detail})` : ""}. Keep it short.`;
  }
  if (item.kind === "vip") {
    return `${seasonBit}Help me check in with ${item.title}${item.detail ? ` — ${item.detail}` : ""}. One warm, short note.`;
  }
  return `${seasonBit}I promised: ${item.title}. Help me keep it in one short step.`;
}

export function emptyBrain() {
  return {
    season: "",
    runway: { vips: [] as Vip[], promises: [] as PromiseRow[], cuesToday: { day: "", count: 0, lastCueTs: 0 } },
    calendar: { status: "unavailable", calendarCount: 0, sourceCount: 0, calendars: [] as CalInfo[], events: [] as CalEvent[] },
    board: { activeCards: 0, openNeeded: 0, planets: [] as { id: string; name: string }[] },
    stars: { days: 0, averages: {} as Record<string, number> },
    mirrorVsDrift: { notes: [] as string[], planetTouches: {} as Record<string, number>, starsAverages: {} as Record<string, number>, aligned: [] as unknown[] },
    salience: { regime: "HoldQuiet", lanternLit: false, headline: "", category: "", score: 0 },
  };
}

export function calendarNeedsConnect(status: string): boolean {
  return status === "not_determined" || status === "denied";
}

export function shouldSyncSeasonDraft(
  localDraft: string,
  prevSaved: string,
  incomingSaved: string,
  focused: boolean,
): boolean {
  if (focused) return false;
  if (localDraft !== prevSaved) return false;
  void incomingSaved;
  return true;
}

export function calendarEmptyCopy(calendarCount: number, eventCount: number): string {
  if (eventCount > 0) return "";
  if (calendarCount === 0) {
    return "Connected, but macOS Calendar reports 0 synced calendars. Open Calendar.app or System Settings → Internet Accounts to check sync.";
  }
  return `Connected (${calendarCount} calendars). No upcoming events in the next 7 days.`;
}

export function formatMirrorSummary(
  mirrorVsDrift:
    | {
        notes?: string[];
        planetTouches?: Record<string, number>;
        starsAverages?: Record<string, number>;
      }
    | null
    | undefined,
  stars: { days?: number; averages?: Record<string, number> } | null | undefined,
): string[] {
  const lines: string[] = [];
  const touches = mirrorVsDrift?.planetTouches ?? {};
  const parts: string[] = [];
  for (const [key, n] of Object.entries(touches)) {
    if (typeof n !== "number" || n === 0) continue;
    const label = key.trim() === "" ? "unassigned" : key;
    parts.push(`${label} (${n})`);
  }
  if (parts.length > 0) {
    lines.push(`Board activity (7d): ${parts.join(", ")}`);
  }
  const days = stars?.days ?? 0;
  if (days > 0) {
    const avgs = stars?.averages ?? mirrorVsDrift?.starsAverages ?? {};
    for (const [spoke, n] of Object.entries(avgs)) {
      if (typeof n !== "number") continue;
      lines.push(`${spoke}: ${n.toFixed(1)}`);
    }
  } else {
    lines.push("STARS: no check-ins logged yet this week.");
  }
  for (const note of mirrorVsDrift?.notes ?? []) {
    const t = String(note).trim();
    if (t) lines.push(t);
  }
  return lines;
}
