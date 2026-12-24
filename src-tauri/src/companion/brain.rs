//! Local-first Personal Brain: season.md + runway.json (0600) and a
//! unified 0-token snapshot. No model calls.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::wake::salience::{
    self, CompactPromise, CompactRefractory, CueBudget as SalienceCues, FocusContext, RunwaySignal,
    SalienceState,
};

const SEASON_MAX: usize = 4096;
const RUNWAY_V: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VipContact {
    pub id: String,
    pub name: String,
    pub cadence_days: u32,
    pub last_touch_ts: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftPromise {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_day: Option<String>,
    pub created_at: f64,
    #[serde(default)]
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RefractoryEntry {
    pub declines: u32,
    pub cooldown_until_ts: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CueBudget {
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub last_cue_ts: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunwayFile {
    #[serde(default = "runway_v")]
    pub v: u32,
    #[serde(default)]
    pub vips: Vec<VipContact>,
    #[serde(default)]
    pub promises: Vec<SoftPromise>,
    #[serde(default)]
    pub refractory: BTreeMap<String, RefractoryEntry>,
    #[serde(default)]
    pub cues_today: CueBudget,
    #[serde(default)]
    pub last_surfaced_keys: BTreeMap<String, f64>,
}

fn runway_v() -> u32 {
    RUNWAY_V
}

impl Default for RunwayFile {
    fn default() -> Self {
        Self {
            v: RUNWAY_V,
            vips: Vec::new(),
            promises: Vec::new(),
            refractory: BTreeMap::new(),
            cues_today: CueBudget::default(),
            last_surfaced_keys: BTreeMap::new(),
        }
    }
}

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", crate::relay::event_log::uuid_v4_hex())
}

pub fn season_path(root: &Path) -> PathBuf {
    root.join("season.md")
}

pub fn runway_path(root: &Path) -> PathBuf {
    root.join("runway.json")
}

pub fn read_season(root: &Path) -> String {
    match std::fs::read_to_string(season_path(root)) {
        Ok(s) => s,
        Err(_) => String::new(),
    }
}

pub fn write_season(root: &Path, text: &str) -> Result<(), String> {
    if text.len() > SEASON_MAX {
        return Err("season is over 4 KB".into());
    }
    crate::companion::memory::write_0600(&season_path(root), text).map_err(|e| e.to_string())
}

pub fn read_runway(root: &Path) -> RunwayFile {
    let raw = match std::fs::read_to_string(runway_path(root)) {
        Ok(s) => s,
        Err(_) => return RunwayFile::default(),
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn write_runway(root: &Path, file: &RunwayFile) -> Result<(), String> {
    let mut file = file.clone();
    file.v = RUNWAY_V;
    compact_file(&mut file, now_ts());
    let body = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    crate::companion::memory::write_0600(&runway_path(root), &body).map_err(|e| e.to_string())
}

fn compact_file(file: &mut RunwayFile, now: f64) {
    let mut promises: Vec<CompactPromise> = file
        .promises
        .iter()
        .map(|p| CompactPromise {
            id: p.id.clone(),
            done: p.done,
            done_at: p.done_at,
        })
        .collect();
    let mut refractory: BTreeMap<String, CompactRefractory> = file
        .refractory
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                CompactRefractory {
                    declines: v.declines,
                    cooldown_until_ts: v.cooldown_until_ts,
                },
            )
        })
        .collect();
    salience::compact_runway(
        now,
        &mut promises,
        &mut refractory,
        &mut file.last_surfaced_keys,
    );
    let keep: std::collections::HashSet<String> = promises.into_iter().map(|p| p.id).collect();
    file.promises.retain(|p| keep.contains(&p.id));
    file.refractory = refractory
        .into_iter()
        .map(|(k, v)| {
            (
                k,
                RefractoryEntry {
                    declines: v.declines,
                    cooldown_until_ts: v.cooldown_until_ts,
                },
            )
        })
        .collect();
}

fn emit_brain(app: &AppHandle) {
    let _ = app.emit("brain:changed", ());
    let _ = app.emit("state:changed", ());
}

fn root() -> PathBuf {
    crate::coordinator::companions_root()
}

fn today() -> String {
    crate::flags::today_ct()
}

fn live_cues(file: &RunwayFile, day: &str) -> CueBudget {
    if file.cues_today.day == day {
        file.cues_today.clone()
    } else {
        CueBudget {
            day: day.to_string(),
            count: 0,
            last_cue_ts: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VipStatus {
    Overdue,
    DueSoon,
    Ok,
}

impl VipStatus {
    fn as_str(self) -> &'static str {
        match self {
            VipStatus::Overdue => "overdue",
            VipStatus::DueSoon => "due-soon",
            VipStatus::Ok => "ok",
        }
    }
}

pub fn vip_status(vip: &VipContact, now: f64) -> VipStatus {
    let cadence = (vip.cadence_days.max(1) as f64) * salience::DAY_SECS;
    let due = if vip.last_touch_ts <= 0.0 {
        now
    } else {
        vip.last_touch_ts + cadence
    };
    if now >= due {
        VipStatus::Overdue
    } else if now + 2.0 * salience::DAY_SECS >= due {
        VipStatus::DueSoon
    } else {
        VipStatus::Ok
    }
}

fn promise_due_today(p: &SoftPromise, day: &str) -> bool {
    !p.done && p.due_day.as_deref() == Some(day)
}

fn stars_summary(st: &crate::state::PersistedState, day: &str) -> Value {
    let today = st.stars.checkins.get(day);
    let mut sums = [0u32; 5];
    let mut n = 0u32;
    for i in 0..7 {
        let key = offset_day(day, -(i as i32));
        if let Some(c) = st.stars.checkins.get(&key) {
            sums[0] += c.sleep as u32;
            sums[1] += c.terroir as u32;
            sums[2] += c.athleticism as u32;
            sums[3] += c.relationships as u32;
            sums[4] += c.self_ as u32;
            n += 1;
        }
    }
    let avg = |i: usize| {
        if n == 0 {
            0.0
        } else {
            sums[i] as f64 / n as f64
        }
    };
    json!({
        "today": today,
        "days": n,
        "averages": {
            "sleep": avg(0),
            "terroir": avg(1),
            "athleticism": avg(2),
            "relationships": avg(3),
            "self": avg(4),
        }
    })
}

fn offset_day(day: &str, delta: i32) -> String {
    let Ok(d) = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") else {
        return day.to_string();
    };
    let next = d
        .checked_add_signed(chrono::Duration::days(delta as i64))
        .unwrap_or(d);
    next.format("%Y-%m-%d").to_string()
}

fn season_tokens(season: &str) -> Vec<String> {
    season
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '\''))
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 3)
        .collect()
}

pub fn mirror_vs_drift(
    season: &str,
    st: &crate::state::PersistedState,
    day: &str,
    now: f64,
) -> Value {
    let week_ago = now - 7.0 * salience::DAY_SECS;
    let mut by_planet: BTreeMap<String, u32> = BTreeMap::new();
    for c in &st.kanban_cards {
        if c.last_touched_at >= week_ago && !c.status.eq_ignore_ascii_case("done") {
            let name = st
                .projects
                .iter()
                .find(|p| p.id == c.project_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| c.project_id.clone());
            *by_planet.entry(name).or_insert(0) += 1;
        }
    }
    let stars = stars_summary(st, day);
    let tokens = season_tokens(season);
    let mut aligned = Vec::new();
    let mut notes = Vec::new();
    if tokens.is_empty() {
        notes.push("Season is empty — nothing to drift against.".to_string());
    } else {
        for (planet, n) in &by_planet {
            let hay = planet.to_ascii_lowercase();
            if tokens.iter().any(|t| hay.contains(t)) {
                aligned.push(json!({ "planet": planet, "cards": n }));
            }
        }
        if aligned.is_empty() && !by_planet.is_empty() {
            notes.push("Active planets this week do not overlap Season words.".into());
        } else if !aligned.is_empty() {
            notes.push("Season words overlap active planet names.".into());
        }
        if tokens.iter().any(|t| t == "sleep" || t == "rest") {
            let sleep = stars["averages"]["sleep"].as_f64().unwrap_or(0.0);
            if sleep > 0.0 && sleep < 3.0 {
                notes.push("Sleep spoke average is thin against a rest-season.".into());
            }
        }
    }
    json!({
        "seasonLines": season.lines().filter(|l| !l.trim().is_empty()).count(),
        "planetTouches": by_planet,
        "starsAverages": stars.get("averages").cloned().unwrap_or(json!({})),
        "aligned": aligned,
        "notes": notes,
    })
}

fn rules_json(app: &AppHandle) -> Value {
    match crate::companion::memory::rule_list_for_app(app) {
        Ok(v) => v.get("rules").cloned().unwrap_or_else(|| json!([])),
        Err(_) => json!([]),
    }
}

fn runway_view(file: &RunwayFile, now: f64, day: &str) -> Value {
    let vips: Vec<Value> = file
        .vips
        .iter()
        .map(|v| {
            json!({
                "id": v.id,
                "name": v.name,
                "cadenceDays": v.cadence_days,
                "lastTouchTs": v.last_touch_ts,
                "note": v.note,
                "status": vip_status(v, now).as_str(),
            })
        })
        .collect();
    let promises: Vec<Value> = file
        .promises
        .iter()
        .filter(|p| !p.done)
        .map(|p| {
            json!({
                "id": p.id,
                "text": p.text,
                "dueDay": p.due_day,
                "createdAt": p.created_at,
                "dueToday": promise_due_today(p, day),
            })
        })
        .collect();
    let cues = live_cues(file, day);
    json!({
        "vips": vips,
        "promises": promises,
        "refractory": file.refractory,
        "cuesToday": cues,
        "trackerOfferAllowed": tracker_offer_allowed(file, now),
    })
}

fn tracker_offer_allowed(file: &RunwayFile, now: f64) -> bool {
    match file.refractory.get("tracker_offer") {
        Some(entry) => now >= entry.cooldown_until_ts,
        None => true,
    }
}

fn signals_from(file: &RunwayFile, cal: &Value, now: f64, day: &str) -> Vec<RunwaySignal> {
    let mut out = Vec::new();
    for v in &file.vips {
        let st = vip_status(v, now);
        let urgency = match st {
            VipStatus::Overdue => 0.85,
            VipStatus::DueSoon => 0.55,
            VipStatus::Ok => 0.15,
        };
        out.push(RunwaySignal {
            key: format!("vip:{}", v.id),
            category: "vip".into(),
            headline: format!("{} · {}", v.name, st.as_str()),
            urgency,
            changed: st != VipStatus::Ok,
        });
    }
    for p in file.promises.iter().filter(|p| !p.done) {
        let due = promise_due_today(p, day);
        out.push(RunwaySignal {
            key: format!("promise:{}", p.id),
            category: "promise".into(),
            headline: p.text.clone(),
            urgency: if due { 0.8 } else { 0.4 },
            changed: due,
        });
    }
    if let Some(arr) = cal.get("events").and_then(Value::as_array) {
        for ev in arr {
            let start = ev.get("startTs").and_then(Value::as_f64).unwrap_or(0.0);
            let delta = start - now;
            let urgency = if delta <= 2.0 * 3600.0 && delta >= -300.0 {
                0.9
            } else if delta <= 24.0 * 3600.0 && delta >= 0.0 {
                0.7
            } else {
                0.3
            };
            let title = ev.get("title").and_then(Value::as_str).unwrap_or("event");
            out.push(RunwaySignal {
                key: format!("cal:{}:{}", start as i64, title),
                category: "calendar".into(),
                headline: title.to_string(),
                urgency,
                changed: urgency >= 0.7,
            });
        }
    }
    out
}

fn salience_json(file: &RunwayFile, cal: &Value, now: f64, day: &str, pull: bool) -> Value {
    let cues_live = live_cues(file, day);
    let cues = SalienceCues {
        day: cues_live.day,
        count: cues_live.count,
        last_cue_ts: cues_live.last_cue_ts,
    };
    let refractory: BTreeMap<String, CompactRefractory> = file
        .refractory
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                CompactRefractory {
                    declines: v.declines,
                    cooldown_until_ts: v.cooldown_until_ts,
                },
            )
        })
        .collect();
    let signals = signals_from(file, cal, now, day);
    let ctx = FocusContext {
        in_sustained_focus: false,
        focus_minutes: 0,
        idle_return_minutes: 5,
        switched_context: false,
    };
    let d = salience::decide(
        &SalienceState::default(),
        &ctx,
        &signals,
        now,
        &refractory,
        &cues,
        &file.last_surfaced_keys,
        pull,
        false,
    );
    json!({
        "regime": d.regime.as_str(),
        "lanternLit": d.lantern_lit,
        "headline": d.top_signal.as_ref().map(|s| s.headline.clone()).unwrap_or_default(),
        "category": d.top_signal.as_ref().map(|s| s.category.clone()).unwrap_or_default(),
        "score": d.score,
        "clinical_claim": false,
    })
}

fn build_snapshot(app: &AppHandle) -> Value {
    let root = root();
    let season = read_season(&root);
    let mut file = read_runway(&root);
    let now = now_ts();
    compact_file(&mut file, now);
    let day = today();
    let cal = crate::companion::calendar::snapshot_json();
    let st = crate::state::load_state(app).unwrap_or_default();
    let board = crate::companion::companion_tools::build_planets_and_board(&st);
    let stars = stars_summary(&st, &day);
    let mirror = mirror_vs_drift(&season, &st, &day, now);
    let rules = rules_json(app);
    let salience = salience_json(&file, &cal, now, &day, true);
    json!({
        "season": season,
        "runway": runway_view(&file, now, &day),
        "calendar": cal,
        "board": board,
        "stars": stars,
        "mirrorVsDrift": mirror,
        "rules": rules,
        "salience": salience,
    })
}

#[tauri::command]
pub fn brain_snapshot(app: AppHandle) -> Value {
    build_snapshot(&app)
}

/// Socket / tools entry that matches the GO name `brain_snapshot(app)`.
pub fn snapshot(app: &AppHandle) -> Value {
    build_snapshot(app)
}

pub fn season_set(app: &AppHandle, text: &str) -> Result<Value, String> {
    write_season(&root(), text)?;
    emit_brain(app);
    Ok(json!({ "ok": true, "season": read_season(&root()) }))
}

fn apply_vip_upsert(
    file: &mut RunwayFile,
    id: Option<&str>,
    name: &str,
    cadence_days: Option<u32>,
    note: Option<String>,
) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("need a VIP name".into());
    }
    let cadence = cadence_days.unwrap_or(14).max(1);
    if let Some(id) = id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(row) = file.vips.iter_mut().find(|v| v.id == id) {
            row.name = name.to_string();
            row.cadence_days = cadence;
            if note.is_some() {
                row.note = note;
            }
            return Ok(id.to_string());
        }
        file.vips.push(VipContact {
            id: id.to_string(),
            name: name.to_string(),
            cadence_days: cadence,
            last_touch_ts: 0.0,
            note,
        });
        return Ok(id.to_string());
    }
    if let Some(row) = file
        .vips
        .iter_mut()
        .find(|v| v.name.eq_ignore_ascii_case(name))
    {
        let id = row.id.clone();
        row.name = name.to_string();
        row.cadence_days = cadence;
        if note.is_some() {
            row.note = note;
        }
        return Ok(id);
    }
    let id = new_id("vip");
    file.vips.push(VipContact {
        id: id.clone(),
        name: name.to_string(),
        cadence_days: cadence,
        last_touch_ts: 0.0,
        note,
    });
    Ok(id)
}

fn find_vip_index(file: &RunwayFile, id_or_name: &str) -> Result<usize, String> {
    let key = id_or_name.trim();
    if key.is_empty() {
        return Err("need a VIP id or name".into());
    }
    if let Some(i) = file.vips.iter().position(|v| v.id == key) {
        return Ok(i);
    }
    let hits: Vec<usize> = file
        .vips
        .iter()
        .enumerate()
        .filter(|(_, v)| v.name.eq_ignore_ascii_case(key))
        .map(|(i, _)| i)
        .collect();
    match hits.as_slice() {
        [i] => Ok(*i),
        [] => Err("unknown VIP".into()),
        _ => Err("ambiguous VIP name".into()),
    }
}

fn find_promise_index(file: &RunwayFile, id_or_text: &str) -> Result<usize, String> {
    let key = id_or_text.trim();
    if key.is_empty() {
        return Err("need a promise id or text".into());
    }
    if let Some(i) = file.promises.iter().position(|p| p.id == key) {
        return Ok(i);
    }
    let open: Vec<usize> = file
        .promises
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.done)
        .map(|(i, _)| i)
        .collect();
    let exact: Vec<usize> = open
        .iter()
        .copied()
        .filter(|&i| file.promises[i].text.eq_ignore_ascii_case(key))
        .collect();
    match exact.as_slice() {
        [i] => return Ok(*i),
        xs if xs.len() > 1 => return Err("ambiguous promise".into()),
        _ => {}
    }
    let needle = key.to_ascii_lowercase();
    let subs: Vec<usize> = open
        .iter()
        .copied()
        .filter(|&i| file.promises[i].text.to_ascii_lowercase().contains(&needle))
        .collect();
    match subs.as_slice() {
        [i] => Ok(*i),
        [] => Err("unknown promise".into()),
        _ => Err("ambiguous promise".into()),
    }
}

pub fn vip_upsert(
    app: &AppHandle,
    id: Option<&str>,
    name: &str,
    cadence_days: Option<u32>,
    note: Option<String>,
) -> Result<Value, String> {
    let mut file = read_runway(&root());
    let id = apply_vip_upsert(&mut file, id, name, cadence_days, note)?;
    write_runway(&root(), &file)?;
    emit_brain(app);
    Ok(json!({ "ok": true, "id": id }))
}

pub fn vip_touch(app: &AppHandle, id_or_name: &str) -> Result<Value, String> {
    let mut file = read_runway(&root());
    let i = find_vip_index(&file, id_or_name)?;
    let now = now_ts();
    file.vips[i].last_touch_ts = now;
    let id = file.vips[i].id.clone();
    write_runway(&root(), &file)?;
    emit_brain(app);
    Ok(json!({ "ok": true, "id": id }))
}

pub fn vip_rm(app: &AppHandle, id_or_name: &str) -> Result<Value, String> {
    let mut file = read_runway(&root());
    let i = find_vip_index(&file, id_or_name)?;
    let id = file.vips[i].id.clone();
    file.vips.remove(i);
    write_runway(&root(), &file)?;
    emit_brain(app);
    Ok(json!({ "ok": true, "id": id }))
}

pub fn promise_add(
    app: &AppHandle,
    text: &str,
    due_day: Option<String>,
) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("need promise text".into());
    }
    let mut file = read_runway(&root());
    let id = new_id("pr");
    file.promises.push(SoftPromise {
        id: id.clone(),
        text: text.to_string(),
        due_day: due_day
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        created_at: now_ts(),
        done: false,
        done_at: None,
    });
    write_runway(&root(), &file)?;
    emit_brain(app);
    Ok(json!({ "ok": true, "id": id }))
}

pub fn promise_done(app: &AppHandle, id_or_text: &str) -> Result<Value, String> {
    let mut file = read_runway(&root());
    let i = find_promise_index(&file, id_or_text)?;
    let now = now_ts();
    file.promises[i].done = true;
    file.promises[i].done_at = Some(now);
    let id = file.promises[i].id.clone();
    write_runway(&root(), &file)?;
    emit_brain(app);
    Ok(json!({ "ok": true, "id": id }))
}

#[tauri::command]
pub fn brain_season_set(app: AppHandle, text: String) -> Result<Value, String> {
    season_set(&app, &text)
}

#[tauri::command]
pub fn brain_vip_upsert(
    app: AppHandle,
    id: Option<String>,
    name: String,
    cadence_days: Option<u32>,
    note: Option<String>,
) -> Result<Value, String> {
    vip_upsert(&app, id.as_deref(), &name, cadence_days, note)
}

#[tauri::command]
pub fn brain_vip_rm(app: AppHandle, id: String) -> Result<Value, String> {
    vip_rm(&app, &id)
}

#[tauri::command]
pub fn brain_vip_touch(app: AppHandle, id: String) -> Result<Value, String> {
    vip_touch(&app, &id)
}

#[tauri::command]
pub fn brain_promise_add(
    app: AppHandle,
    text: String,
    due_day: Option<String>,
) -> Result<Value, String> {
    promise_add(&app, &text, due_day)
}

#[tauri::command]
pub fn brain_promise_done(app: AppHandle, id: String) -> Result<Value, String> {
    promise_done(&app, &id)
}

#[tauri::command]
pub fn brain_cue_dismiss(app: AppHandle, category: String) -> Result<Value, String> {
    let category = category.trim().to_string();
    if category.is_empty() {
        return Err("need category".into());
    }
    let mut file = read_runway(&root());
    let now = now_ts();
    let mut entry = file.refractory.remove(&category).unwrap_or_default();
    entry.declines = entry.declines.saturating_add(1);
    entry.cooldown_until_ts = now + salience::backoff_secs(entry.declines);
    file.refractory.insert(category, entry);
    write_runway(&root(), &file)?;
    emit_brain(&app);
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub fn brain_calendar_request(app: AppHandle) -> Result<Value, String> {
    let granted = crate::companion::calendar::request_access();
    emit_brain(&app);
    Ok(json!({
        "ok": true,
        "granted": granted,
        "status": crate::companion::calendar::status(),
    }))
}

#[tauri::command]
pub fn brain_calendar_refresh(app: AppHandle) -> Result<Value, String> {
    crate::companion::calendar::refresh();
    emit_brain(&app);
    Ok(crate::companion::calendar::snapshot_json())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch() -> PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("orbitty-brain-{n}"));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn season_and_runway_roundtrip_with_0600_perms() {
        let dir = scratch();
        write_season(&dir, "Ship the Kitchen Table.\nKeep evenings quiet.\n").unwrap();
        assert_eq!(
            read_season(&dir).trim(),
            "Ship the Kitchen Table.\nKeep evenings quiet."
        );
        let mode = std::fs::metadata(season_path(&dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        let now = 1_700_000_000.0;
        let mut file = RunwayFile::default();
        file.vips.push(VipContact {
            id: "vip-a".into(),
            name: "Sam".into(),
            cadence_days: 7,
            last_touch_ts: now - 10.0 * salience::DAY_SECS,
            note: Some("tea".into()),
        });
        file.promises.push(SoftPromise {
            id: "pr-a".into(),
            text: "Call Sam".into(),
            due_day: Some("2026-12-14".into()),
            created_at: now,
            done: false,
            done_at: None,
        });
        file.refractory.insert(
            "vip".into(),
            RefractoryEntry {
                declines: 1,
                cooldown_until_ts: now + salience::backoff_secs(1),
            },
        );
        write_runway(&dir, &file).unwrap();
        let mode = std::fs::metadata(runway_path(&dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let back = read_runway(&dir);
        assert_eq!(back.vips[0].name, "Sam");
        assert_eq!(back.promises[0].text, "Call Sam");
        assert_eq!(salience::backoff_days(1), 3);
        assert_eq!(salience::backoff_days(2), 7);
        assert_eq!(salience::backoff_days(3), 14);
        assert_eq!(salience::backoff_days(4), 30);
        let d1 = salience::backoff_secs(1);
        let d2 = salience::backoff_secs(2);
        let d3 = salience::backoff_secs(3);
        let d4 = salience::backoff_secs(4);
        assert_eq!(d1, 3.0 * salience::DAY_SECS);
        assert_eq!(d2, 7.0 * salience::DAY_SECS);
        assert_eq!(d3, 14.0 * salience::DAY_SECS);
        assert_eq!(d4, 30.0 * salience::DAY_SECS);
        assert_eq!(vip_status(&back.vips[0], now), VipStatus::Overdue);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mirror_vs_drift_is_deterministic_zero_token() {
        let mut st = crate::state::PersistedState::default();
        st.projects.push(crate::state::Project {
            id: "p1".into(),
            name: "Kitchen".into(),
            trackers: None,
            workspace_root: None,
            git_remote: None,
        });
        st.kanban_cards.push(crate::state::KanbanCard {
            id: "c1".into(),
            title: "Prep table".into(),
            project_id: "p1".into(),
            window_id: None,
            kind: Some("todo".into()),
            status: "doing".into(),
            created_at: 10.0,
            last_touched_at: 1_000.0,
            completed_at: None,
            goal_aligned: false,
            clinical_or_master: false,
            points_awarded: 0,
            starred: false,
            notes: None,
            difficulty: None,
            subtasks: None,
            due_at: None,
            tag_ids: None,
            needed_state: None,
            needed_why: None,
            needed_answer: None,
            actor: None,
            assigned_agent_id: None,
            parent_id: None,
            rating: None,
            trackers: None,
            task_id: None,
            task_reason: None,
            links: None,
        });
        st.stars.checkins.insert(
            "2026-12-14".into(),
            crate::state::StarsCheckin {
                sleep: 4,
                terroir: 3,
                athleticism: 2,
                relationships: 5,
                self_: 4,
                ..Default::default()
            },
        );
        let a = mirror_vs_drift("Keep the Kitchen calm.\n", &st, "2026-12-14", 1_000.0);
        let b = mirror_vs_drift("Keep the Kitchen calm.\n", &st, "2026-12-14", 1_000.0);
        assert_eq!(a, b);
        assert_eq!(a["planetTouches"]["Kitchen"], 1);
        assert_eq!(a["starsAverages"]["sleep"], 4.0);
        assert!(a["aligned"].as_array().unwrap().len() >= 1);
        let empty = mirror_vs_drift("", &st, "2026-12-14", 1_000.0);
        assert!(empty["notes"][0].as_str().unwrap().contains("empty"));
    }

    fn sample_vip(id: &str, name: &str) -> VipContact {
        VipContact {
            id: id.into(),
            name: name.into(),
            cadence_days: 14,
            last_touch_ts: 0.0,
            note: None,
        }
    }

    fn sample_promise(id: &str, text: &str, done: bool) -> SoftPromise {
        SoftPromise {
            id: id.into(),
            text: text.into(),
            due_day: None,
            created_at: 1.0,
            done,
            done_at: None,
        }
    }

    #[test]
    fn vip_upsert_matches_name_case_insensitive_without_duplicating() {
        let mut file = RunwayFile::default();
        file.vips.push(sample_vip("vip-a", "Sam"));
        let id = apply_vip_upsert(&mut file, None, "sam", Some(7), Some("tea".into())).unwrap();
        assert_eq!(id, "vip-a");
        assert_eq!(file.vips.len(), 1);
        assert_eq!(file.vips[0].cadence_days, 7);
        assert_eq!(file.vips[0].note.as_deref(), Some("tea"));
        apply_vip_upsert(&mut file, None, "Alex", None, None).unwrap();
        assert_eq!(file.vips.len(), 2);
        apply_vip_upsert(&mut file, Some("vip-a"), "Samantha", Some(21), None).unwrap();
        assert_eq!(file.vips[0].name, "Samantha");
        assert_eq!(file.vips[0].cadence_days, 21);
    }

    #[test]
    fn vip_touch_rm_match_id_then_unique_name() {
        let mut file = RunwayFile::default();
        file.vips.push(sample_vip("vip-a", "Sam"));
        file.vips.push(sample_vip("vip-b", "Alex"));
        file.vips.push(sample_vip("vip-c", "Alex"));
        assert_eq!(find_vip_index(&file, "vip-a").unwrap(), 0);
        assert_eq!(find_vip_index(&file, "sam").unwrap(), 0);
        assert_eq!(find_vip_index(&file, "nope").unwrap_err(), "unknown VIP");
        assert_eq!(find_vip_index(&file, "alex").unwrap_err(), "ambiguous VIP name");
        let i = find_vip_index(&file, "Sam").unwrap();
        file.vips[i].last_touch_ts = 99.0;
        assert_eq!(file.vips[0].last_touch_ts, 99.0);
        let i = find_vip_index(&file, "vip-a").unwrap();
        file.vips.remove(i);
        assert_eq!(file.vips.len(), 2);
    }

    #[test]
    fn promise_done_matches_id_then_unique_open_text() {
        let mut file = RunwayFile::default();
        file.promises.push(sample_promise("pr-a", "Call Sam", false));
        file.promises.push(sample_promise("pr-b", "Ship Alpha checklist", false));
        file.promises.push(sample_promise("pr-c", "Call Sam later", false));
        file.promises.push(sample_promise("pr-d", "old", true));
        assert_eq!(find_promise_index(&file, "pr-a").unwrap(), 0);
        assert_eq!(find_promise_index(&file, "ship alpha checklist").unwrap(), 1);
        assert_eq!(find_promise_index(&file, "Call Sam").unwrap(), 0);
        assert_eq!(find_promise_index(&file, "Call").unwrap_err(), "ambiguous promise");
        assert_eq!(find_promise_index(&file, "missing").unwrap_err(), "unknown promise");
        let i = find_promise_index(&file, "pr-b").unwrap();
        file.promises[i].done = true;
        assert!(file.promises[1].done);
    }

    #[test]
    fn name_match_mutations_keep_0600() {
        let dir = scratch();
        let mut file = RunwayFile::default();
        apply_vip_upsert(&mut file, None, "Sam", Some(7), None).unwrap();
        file.promises.push(sample_promise("pr-a", "Call Sam", false));
        write_runway(&dir, &file).unwrap();
        write_season(&dir, "Keep evenings quiet.").unwrap();
        let season_mode = std::fs::metadata(season_path(&dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let runway_mode = std::fs::metadata(runway_path(&dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(season_mode, 0o600);
        assert_eq!(runway_mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tracker_offer_allowed_respects_refractory() {
        let mut file = RunwayFile::default();
        let now = 1_700_000_000.0;
        assert!(tracker_offer_allowed(&file, now));
        file.refractory.insert(
            "tracker_offer".into(),
            RefractoryEntry {
                declines: 1,
                cooldown_until_ts: now + 10.0,
            },
        );
        assert!(!tracker_offer_allowed(&file, now));
        assert!(tracker_offer_allowed(&file, now + 11.0));
        let view = runway_view(&file, now, "2026-12-14");
        assert_eq!(view["trackerOfferAllowed"], false);
        let view_later = runway_view(&file, now + 11.0, "2026-12-14");
        assert_eq!(view_later["trackerOfferAllowed"], true);
    }
}
