//! OpenAI-compatible Companion tools on 1-wire.
//!
//! Tier 1: silent reads. Tier 2: reversible effectors with live readback.
//! Tier 3: human-gated Needed confirm (`propose_action` only).
//! Never exposes `action.add` / `action.rm`, a raw shell, agent spawn/stop,
//! destructive deletes, or rule/policy writes.

use serde_json::{json, Value};
use tauri::AppHandle;

pub const MAX_TOOL_ROUNDS: usize = 5;

pub const TIER1: &[&str] = &[
    "windows_list",
    "state_summary",
    "planets_and_board",
    "stars_read",
    "tabbity_list",
    "needed_list",
    "herdr_peek",
    "companion_recall",
    "action_list",
    "brain_read",
];

pub const TIER2: &[&str] = &[
    "windows_focus",
    "open_pane",
    "claim_window",
    "kanban_note_append",
    "stars_log",
    "needed_open",
    "brain_season_set",
    "brain_vip_upsert",
    "brain_vip_touch",
    "brain_vip_rm",
    "brain_promise_add",
    "brain_promise_done",
];

pub const TIER3: &[&str] = &["propose_action"];

pub const FORBIDDEN: &[&str] = &[
    "action.add",
    "action.rm",
    "action_add",
    "action_rm",
    "shell",
    "run_shell",
    "agent.spawn",
    "agent.stop",
    "project.rm",
    "companion.rule_set",
    "companion.rule_rm",
    "companion.rule_accept",
];

pub const PROPOSE_TAG: &str = "Companion-proposed Action";

/// Closed set for `route.table`.
pub fn tool_table() -> Vec<&'static str> {
    let mut v = Vec::with_capacity(TIER1.len() + TIER2.len() + TIER3.len());
    v.extend_from_slice(TIER1);
    v.extend_from_slice(TIER2);
    v.extend_from_slice(TIER3);
    v
}

pub fn openai_tools() -> Value {
    json!([
        fn_tool("windows_list", "List open windows (titles and apps only).", json!({"type":"object","properties":{}})),
        fn_tool("state_summary", "Compact live habitat summary.", json!({"type":"object","properties":{}})),
        fn_tool("planets_and_board", "Current Kanban board cards (todo, doing, open Needed) and planets. Always use this for 'what is on my board' or board/task status questions.", json!({"type":"object","properties":{}})),
        fn_tool("stars_read", "Read today's Stars check-in and log.", json!({"type":"object","properties":{}})),
        fn_tool("tabbity_list", "List claimed browser tabs / tab planets.", json!({"type":"object","properties":{}})),
        fn_tool("needed_list", "List only open Needed decision cards (do not use for general board questions; use planets_and_board instead).", json!({"type":"object","properties":{}})),
        fn_tool("herdr_peek", "Peek a Herdr card transcript.", json!({"type":"object","properties":{"card":{"type":"string"},"lines":{"type":"integer"}}})),
        fn_tool("companion_recall", "Recall Companion memory hits.", json!({"type":"object","properties":{"query":{"type":"string"},"planet":{"type":"string"}}})),
        fn_tool("action_list", "List user Action shortcuts (name, combo status).", json!({"type":"object","properties":{}})),
        fn_tool("brain_read", "Read the user's Personal Brain snapshot (Season, Calendar runway, VIPs, promises, Mirror-vs-Drift).", json!({"type":"object","properties":{}})),
        fn_tool("windows_focus", "Bring a window to the front and focus it ONLY (never closes or quits a window or app).", json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"]})),
        fn_tool("open_pane", "Open planet board, Stars, Settings, or Companion.", json!({"type":"object","properties":{"pane":{"type":"string"},"planet":{"type":"string"}},"required":["pane"]})),
        fn_tool("claim_window", "Claim the frontmost window onto the last-used planet (ONLY when the user explicitly asks to claim a window; never use this to focus an app). Reversible with undo.", json!({"type":"object","properties":{"undo":{"type":"boolean"}}})),
        fn_tool("kanban_note_append", "Append one note line to a card.", json!({"type":"object","properties":{"id":{"type":"string"},"line":{"type":"string"}},"required":["id","line"]})),
        fn_tool("stars_log", "Set Win 1 / Win 2 / Grateful on today's Stars log.", json!({"type":"object","properties":{"win1":{"type":"string"},"win2":{"type":"string"},"grateful":{"type":"string"}}})),
        fn_tool("needed_open", "Open a Needed inbox card.", json!({"type":"object","properties":{"title":{"type":"string"},"projectId":{"type":"string"},"why":{"type":"string"}},"required":["title"]})),
        fn_tool("brain_season_set", "Set Season / North Star text in the local Personal Brain. Update only when the user asks. Local-only files; never touches shell, network, actions, or rules.", json!({"type":"object","properties":{"text":{"type":"string"}},"required":["text"]})),
        fn_tool("brain_vip_upsert", "Add or update a VIP check-in in the local Personal Brain. Update only when the user asks. Local-only files; never touches shell, network, actions, or rules.", json!({"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"},"cadenceDays":{"type":"integer"},"note":{"type":"string"}},"required":["name"]})),
        fn_tool("brain_vip_touch", "Mark a VIP as checked in (by id or unique name). Update only when the user asks. Local-only Personal Brain files; never touches shell, network, actions, or rules.", json!({"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"}}})),
        fn_tool("brain_vip_rm", "Remove a VIP (by id or unique name). Update only when the user asks. Local-only Personal Brain files; never touches shell, network, actions, or rules.", json!({"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"}}})),
        fn_tool("brain_promise_add", "Add a soft promise to the local Personal Brain. Update only when the user asks. Local-only files; never touches shell, network, actions, or rules.", json!({"type":"object","properties":{"text":{"type":"string"},"dueDay":{"type":"string"}},"required":["text"]})),
        fn_tool("brain_promise_done", "Mark a soft promise done (by id or unique text). Update only when the user asks. Local-only Personal Brain files; never touches shell, network, actions, or rules.", json!({"type":"object","properties":{"id":{"type":"string"},"text":{"type":"string"}}})),
        fn_tool("propose_action", "Propose a new user Action. Opens a Needed confirm card; never adds the shortcut silently.", json!({"type":"object","properties":{"name":{"type":"string"},"command":{"type":"string"},"cwd":{"type":"string"},"combo":{"type":"string"},"reason":{"type":"string"}},"required":["name","command"]})),
    ])
}

fn fn_tool(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": { "name": name, "description": description, "parameters": parameters }
    })
}

pub fn tool_names() -> Vec<String> {
    match openai_tools() {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|t| {
                t.get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn dispatch(app: &AppHandle, name: &str, args: &Value) -> Value {
    match name {
        "windows_list" => windows_list(app),
        "state_summary" => state_summary(app),
        "planets_and_board" => planets_and_board(app),
        "stars_read" => stars_read(app),
        "tabbity_list" => tabbity_list(app),
        "needed_list" => needed_list(app),
        "herdr_peek" => herdr_peek(app, args),
        "companion_recall" => companion_recall(app, args),
        "action_list" => action_list(app),
        "brain_read" => brain_read(app),
        "windows_focus" => windows_focus(app, args),
        "open_pane" => open_pane(app, args),
        "claim_window" => claim_window(app, args),
        "kanban_note_append" => kanban_note_append(app, args),
        "stars_log" => stars_log(app, args),
        "needed_open" => needed_open(app, args),
        "brain_season_set" => brain_season_set(app, args),
        "brain_vip_upsert" => brain_vip_upsert(app, args),
        "brain_vip_touch" => brain_vip_touch(app, args),
        "brain_vip_rm" => brain_vip_rm(app, args),
        "brain_promise_add" => brain_promise_add(app, args),
        "brain_promise_done" => brain_promise_done(app, args),
        "propose_action" => propose_action(app, args),
        other => json!({ "ok": false, "error": format!("unknown tool {other}") }),
    }
}

fn arg_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn err(msg: impl Into<String>) -> Value {
    json!({ "ok": false, "error": msg.into() })
}

fn tier2(effect: Value, readback: Value) -> Value {
    json!({ "ok": true, "effect": effect, "readback": readback })
}

fn readback_nonempty(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        _ => true,
    }
}

fn window_brief(w: &crate::windows::WindowInfo) -> Value {
    json!({
        "id": w.id,
        "app": w.app_name,
        "title": w.title,
        "front": w.is_frontmost,
        "minimized": w.is_minimized,
    })
}

fn windows_list(app: &AppHandle) -> Value {
    let _ = app;
    match crate::windows::list_windows() {
        Ok(list) => json!({ "ok": true, "windows": list.iter().map(window_brief).collect::<Vec<_>>() }),
        Err(e) => err(e),
    }
}

fn state_summary(app: &AppHandle) -> Value {
    let st = match crate::state::load_state(app) {
        Ok(s) => s,
        Err(e) => return err(e),
    };
    let needed = st
        .kanban_cards
        .iter()
        .filter(|c| c.kind.as_deref() == Some("needed") && c.needed_state.as_deref() == Some("open"))
        .count();
    json!({
        "ok": true,
        "planets": st.projects.len(),
        "cards": st.kanban_cards.len(),
        "neededOpen": needed,
        "actions": st.action_shortcuts.len(),
        "agents": st.agent_shortcuts.len(),
        "backend": st.companion.backend,
        "replyLane": st.companion.reply_lane,
        "replyModel": st.companion.reply_model,
        "lastPlanet": st.last_claim_project_id,
    })
}

fn planets_and_board(app: &AppHandle) -> Value {
    let st = match crate::state::load_state(app) {
        Ok(s) => s,
        Err(e) => return err(e),
    };
    build_planets_and_board(&st)
}

pub(crate) fn build_planets_and_board(st: &crate::state::PersistedState) -> Value {
    let planets: Vec<Value> = st
        .projects
        .iter()
        .map(|p| json!({ "id": p.id, "name": p.name }))
        .collect();
    let planet_name = |id: &str| {
        st.projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    };
    let closed_needed = |c: &crate::state::KanbanCard| {
        matches!(c.needed_state.as_deref(), Some("answered") | Some("skipped"))
    };
    let total_cards = st.kanban_cards.len();
    let done_cards = st
        .kanban_cards
        .iter()
        .filter(|c| c.status.eq_ignore_ascii_case("done"))
        .count();
    let open_needed = st
        .kanban_cards
        .iter()
        .filter(|c| c.kind.as_deref() == Some("needed") && c.needed_state.as_deref() == Some("open"))
        .count();
    let mut active: Vec<&crate::state::KanbanCard> = st
        .kanban_cards
        .iter()
        .filter(|c| !c.status.eq_ignore_ascii_case("done") && !closed_needed(c))
        .collect();
    let active_cards = active.len();
    active.sort_by(|a, b| {
        b.last_touched_at
            .partial_cmp(&a.last_touched_at)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.created_at
                    .partial_cmp(&a.created_at)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    if active.len() > 40 {
        active.truncate(40);
    }
    let cards: Vec<Value> = active
        .iter()
        .map(|c| {
            let mut row = json!({
                "id": c.id,
                "title": c.title,
                "projectId": c.project_id,
                "planetName": planet_name(&c.project_id),
                "status": c.status,
                "kind": c.kind,
            });
            if let Some(ns) = &c.needed_state {
                row["neededState"] = json!(ns);
            }
            row
        })
        .collect();
    json!({
        "ok": true,
        "planets": planets,
        "cards": cards,
        "totalCards": total_cards,
        "activeCards": active_cards,
        "doneCards": done_cards,
        "openNeeded": open_needed,
    })
}

fn brain_read(app: &AppHandle) -> Value {
    let snap = crate::companion::brain::snapshot(app);
    json!({
        "ok": true,
        "season": snap.get("season").cloned().unwrap_or(json!("")),
        "calendar": snap.get("calendar").cloned().unwrap_or(json!({})),
        "vips": snap.pointer("/runway/vips").cloned().unwrap_or(json!([])),
        "promises": snap.pointer("/runway/promises").cloned().unwrap_or(json!([])),
        "mirrorVsDrift": snap.get("mirrorVsDrift").cloned().unwrap_or(json!({})),
    })
}

fn stars_read(app: &AppHandle) -> Value {
    #[cfg(unix)]
    {
        let mut st = match crate::state::load_state(app) {
            Ok(s) => s,
            Err(e) => return err(e),
        };
        let clock = crate::stars::stars_ctl::Clock::now();
        let log = crate::stars::stars_ctl::handle(&mut st, "stars.log.get", &json!({}), &clock);
        let checkin =
            crate::stars::stars_ctl::handle(&mut st, "stars.checkin.get", &json!({}), &clock);
        json!({
            "ok": true,
            "log": log.unwrap_or(Value::Null),
            "checkin": checkin.unwrap_or(Value::Null),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = app;
        err("stars_read: unix only")
    }
}

fn tabbity_list(app: &AppHandle) -> Value {
    match crate::tabbity::handle(app, "tabbity.planets", &json!({})) {
        Ok(v) => json!({ "ok": true, "planets": v }),
        Err(e) => err(e),
    }
}

fn needed_list(app: &AppHandle) -> Value {
    let st = match crate::state::load_state(app) {
        Ok(s) => s,
        Err(e) => return err(e),
    };
    let rows: Vec<Value> = st
        .kanban_cards
        .iter()
        .filter(|c| c.kind.as_deref() == Some("needed") && c.needed_state.as_deref() != Some("answered"))
        .map(|c| {
            json!({
                "id": c.id,
                "title": c.title,
                "projectId": c.project_id,
                "state": c.needed_state,
                "why": c.needed_why,
            })
        })
        .collect();
    json!({ "ok": true, "needed": rows })
}

fn herdr_peek(app: &AppHandle, args: &Value) -> Value {
    let Some(card) = arg_str(args, "card") else {
        return err("herdr_peek: need card");
    };
    let lines = args.get("lines").and_then(Value::as_u64).unwrap_or(40) as u32;
    crate::herdr::peek_for(app, &card, lines)
}

fn companion_recall(app: &AppHandle, args: &Value) -> Value {
    let query = arg_str(args, "query").unwrap_or_default();
    let planet = arg_str(args, "planet");
    match crate::companion::memory::recall_for_app(app, &query, planet.as_deref()) {
        Ok(v) => v,
        Err(e) => err(e),
    }
}

fn action_list(app: &AppHandle) -> Value {
    #[cfg(unix)]
    {
        match crate::actions::action_list(app) {
            Ok(v) => json!({ "ok": true, "actions": v }),
            Err(e) => err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = app;
        err("action_list: unix only")
    }
}

fn windows_focus(app: &AppHandle, args: &Value) -> Value {
    let Some(id) = arg_str(args, "id") else {
        return err("windows_focus: need id");
    };
    if let Err(e) = crate::windows::focus_window(&id) {
        return err(e);
    }
    let readback = match crate::windows::list_windows() {
        Ok(list) => {
            let target = list
                .iter()
                .find(|w| w.id == id)
                .map(window_brief)
                .unwrap_or(json!({ "id": id, "missing": true }));
            let frontmost = list
                .iter()
                .find(|w| w.is_frontmost)
                .map(window_brief)
                .unwrap_or(Value::Null);
            json!({ "target": target, "frontmost": frontmost })
        }
        Err(e) => json!({
            "target": { "id": id, "error": e },
            "frontmost": Value::Null,
        }),
    };
    let _ = app;
    tier2(json!({ "focused": id }), readback)
}

fn open_pane(app: &AppHandle, args: &Value) -> Value {
    let pane = arg_str(args, "pane").unwrap_or_default().to_ascii_lowercase();
    let planet = arg_str(args, "planet");
    let opened = match pane.as_str() {
        "stars" => crate::panes::show_shared_pane(app, "stars").map(|_| "stars"),
        "settings" => crate::panes::show_labeled(app, "settings").map(|_| "settings"),
        "companion" => crate::panes::show_companion(app).map(|_| "companion"),
        "planet" | "board" | "kanban" => {
            if let Some(id) = planet.as_deref() {
                crate::habitat::bring_planet_front(id);
            }
            crate::panes::show_shared_pane(app, "board").map(|_| "board")
        }
        other => return err(format!("open_pane: unknown pane {other:?}")),
    };
    match opened {
        Ok(which) => {
            let readback = json!({ "pane": which, "planet": planet });
            tier2(json!({ "opened": which }), readback)
        }
        Err(e) => err(e),
    }
}

fn claim_window(app: &AppHandle, args: &Value) -> Value {
    let undo = args.get("undo").and_then(Value::as_bool).unwrap_or(false);
    let origin = crate::claim_front::ClaimOrigin::Agent("companion".into());
    let result = if undo {
        crate::claim_front::undo_last(app, &origin)
    } else {
        crate::claim_front::claim_front(app, &origin)
    };
    if let Err(e) = result {
        return err(e);
    }
    let st = crate::state::load_state(app).ok();
    let project_id = st.as_ref().and_then(|s| s.last_claim_project_id.clone());
    let planet_name = st.as_ref().and_then(|s| {
        let id = s.last_claim_project_id.as_deref()?;
        s.projects.iter().find(|p| p.id == id).map(|p| p.name.clone())
    });
    let claims = st.as_ref().map(|s| s.claims.len()).unwrap_or(0);
    let claimed = st.as_ref().and_then(|s| {
        s.claims.iter().max_by(|a, b| {
            a.last_touched_at
                .partial_cmp(&b.last_touched_at)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    let list = crate::windows::list_windows().ok();
    let frontmost = list
        .as_ref()
        .and_then(|ws| ws.iter().find(|w| w.is_frontmost).map(window_brief))
        .unwrap_or(Value::Null);
    let live = claimed.and_then(|c| {
        list.as_ref()
            .and_then(|ws| ws.iter().find(|w| w.id == c.window_id))
    });
    let window_id = claimed.map(|c| c.window_id.clone());
    let app_name = live
        .map(|w| w.app_name.clone())
        .or_else(|| claimed.and_then(|c| c.app_name.clone()));
    let title = live
        .map(|w| w.title.clone())
        .or_else(|| claimed.and_then(|c| c.title_at_claim.clone()));
    let readback = json!({
        "windowId": window_id,
        "app": app_name,
        "title": title,
        "projectId": project_id,
        "planetName": planet_name,
        "claims": claims,
        "frontmost": frontmost,
    });
    tier2(json!({ "undo": undo }), readback)
}

fn kanban_note_append(app: &AppHandle, args: &Value) -> Value {
    let Some(id) = arg_str(args, "id") else {
        return err("kanban_note_append: need id");
    };
    let Some(line) = arg_str(args, "line") else {
        return err("kanban_note_append: need line");
    };
    match crate::board::kanban_note_append(app, &id, &line) {
        Ok(card) => {
            let readback = json!({
                "id": card.id,
                "title": card.title,
                "notes": card.notes,
            });
            tier2(json!({ "appended": line }), readback)
        }
        Err(e) => err(e),
    }
}

fn stars_log(app: &AppHandle, args: &Value) -> Value {
    #[cfg(unix)]
    {
        let mut st = match crate::state::load_state(app) {
            Ok(s) => s,
            Err(e) => return err(e),
        };
        let before = st.clone();
        let clock = crate::stars::stars_ctl::Clock::now();
        match crate::stars::stars_ctl::handle(&mut st, "stars.log.set", args, &clock) {
            Ok(effect) => {
                if crate::stars::stars_ctl::slices_changed(&before, &st) {
                    if let Err(e) = crate::board::save_with_events(app, &before, &st) {
                        return err(e);
                    }
                }
                let readback =
                    crate::stars::stars_ctl::handle(&mut st, "stars.log.get", &json!({}), &clock)
                        .unwrap_or(Value::Null);
                if !readback_nonempty(&readback) {
                    return err("stars_log: empty readback");
                }
                tier2(effect, readback)
            }
            Err(e) => err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (app, args);
        err("stars_log: unix only")
    }
}

fn active_planet_id(app: &AppHandle) -> String {
    crate::state::load_state(app)
        .ok()
        .and_then(|s| {
            s.last_claim_project_id
                .clone()
                .or_else(|| s.projects.iter().find(|p| p.name.eq_ignore_ascii_case("orbitty")).map(|p| p.id.clone()))
                .or_else(|| s.projects.first().map(|p| p.id.clone()))
        })
        .unwrap_or_default()
}

fn needed_open(app: &AppHandle, args: &Value) -> Value {
    let Some(title) = arg_str(args, "title") else {
        return err("needed_open: need title");
    };
    let project = arg_str(args, "projectId").unwrap_or_else(|| active_planet_id(app));
    let why = arg_str(args, "why");
    match crate::board::needed_open(app, &title, &project, why.as_deref()) {
        Ok(card) => {
            let readback = json!({
                "id": card.id,
                "title": card.title,
                "projectId": card.project_id,
                "state": card.needed_state,
                "why": card.needed_why,
            });
            tier2(json!({ "opened": card.id }), readback)
        }
        Err(e) => err(e),
    }
}

fn arg_u32(args: &Value, key: &str) -> Option<u32> {
    args.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|i| u64::try_from(i).ok()))
            .map(|n| n as u32)
    })
}

fn id_or_name(args: &Value) -> Option<String> {
    arg_str(args, "id").or_else(|| arg_str(args, "name"))
}

fn brain_readback(app: &AppHandle) -> Value {
    let snap = crate::companion::brain::snapshot(app);
    json!({
        "season": snap.get("season").cloned().unwrap_or(json!("")),
        "vips": snap.pointer("/runway/vips").cloned().unwrap_or(json!([])),
        "promises": snap.pointer("/runway/promises").cloned().unwrap_or(json!([])),
    })
}

fn brain_season_set(app: &AppHandle, args: &Value) -> Value {
    let Some(text) = arg_str(args, "text") else {
        return err("brain_season_set: need text");
    };
    match crate::companion::brain::season_set(app, &text) {
        Ok(effect) => {
            let readback = brain_readback(app);
            if !readback_nonempty(&readback) {
                return err("brain_season_set: empty readback");
            }
            tier2(effect, readback)
        }
        Err(e) => err(e),
    }
}

fn brain_vip_upsert(app: &AppHandle, args: &Value) -> Value {
    let Some(name) = arg_str(args, "name") else {
        return err("brain_vip_upsert: need name");
    };
    let id = arg_str(args, "id");
    let cadence = arg_u32(args, "cadenceDays").or_else(|| arg_u32(args, "cadence_days"));
    let note = arg_str(args, "note");
    match crate::companion::brain::vip_upsert(app, id.as_deref(), &name, cadence, note) {
        Ok(effect) => {
            let readback = brain_readback(app);
            if !readback_nonempty(&readback) {
                return err("brain_vip_upsert: empty readback");
            }
            tier2(effect, readback)
        }
        Err(e) => err(e),
    }
}

fn brain_vip_touch(app: &AppHandle, args: &Value) -> Value {
    let Some(key) = id_or_name(args) else {
        return err("brain_vip_touch: need id or name");
    };
    match crate::companion::brain::vip_touch(app, &key) {
        Ok(effect) => {
            let readback = brain_readback(app);
            if !readback_nonempty(&readback) {
                return err("brain_vip_touch: empty readback");
            }
            tier2(effect, readback)
        }
        Err(e) => err(e),
    }
}

fn brain_vip_rm(app: &AppHandle, args: &Value) -> Value {
    let Some(key) = id_or_name(args) else {
        return err("brain_vip_rm: need id or name");
    };
    match crate::companion::brain::vip_rm(app, &key) {
        Ok(effect) => {
            let readback = brain_readback(app);
            if !readback_nonempty(&readback) {
                return err("brain_vip_rm: empty readback");
            }
            tier2(effect, readback)
        }
        Err(e) => err(e),
    }
}

fn brain_promise_add(app: &AppHandle, args: &Value) -> Value {
    let Some(text) = arg_str(args, "text") else {
        return err("brain_promise_add: need text");
    };
    let due = arg_str(args, "dueDay").or_else(|| arg_str(args, "due_day"));
    match crate::companion::brain::promise_add(app, &text, due) {
        Ok(effect) => {
            let readback = brain_readback(app);
            if !readback_nonempty(&readback) {
                return err("brain_promise_add: empty readback");
            }
            tier2(effect, readback)
        }
        Err(e) => err(e),
    }
}

fn brain_promise_done(app: &AppHandle, args: &Value) -> Value {
    let key = arg_str(args, "id").or_else(|| arg_str(args, "text"));
    let Some(key) = key else {
        return err("brain_promise_done: need id or text");
    };
    match crate::companion::brain::promise_done(app, &key) {
        Ok(effect) => {
            let readback = brain_readback(app);
            if !readback_nonempty(&readback) {
                return err("brain_promise_done: empty readback");
            }
            tier2(effect, readback)
        }
        Err(e) => err(e),
    }
}

pub struct ProposedAction {
    pub name: String,
    pub command: String,
    pub cwd: Option<String>,
    pub combo: Option<String>,
    pub reason: String,
}

pub fn propose_why(p: &ProposedAction) -> String {
    let mut s = format!(
        "{PROPOSE_TAG}\nAccepting adds this shortcut; dismissing leaves Actions untouched.\nname: {}\ncommand: {}\n",
        p.name, p.command
    );
    if let Some(cwd) = &p.cwd {
        s.push_str(&format!("cwd: {cwd}\n"));
    }
    if let Some(combo) = &p.combo {
        s.push_str(&format!("combo: {combo}\n"));
    }
    if !p.reason.is_empty() {
        s.push_str(&format!("reason: {}\n", p.reason));
    }
    s
}

pub fn parse_propose_why(why: &str) -> Option<ProposedAction> {
    if !why.starts_with(PROPOSE_TAG) {
        return None;
    }
    let mut name = String::new();
    let mut command = String::new();
    let mut cwd = None;
    let mut combo = None;
    let mut reason = String::new();
    for line in why.lines() {
        if let Some(v) = line.strip_prefix("name: ") {
            name = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("command: ") {
            command = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("cwd: ") {
            cwd = Some(v.trim().to_string()).filter(|s| !s.is_empty());
        } else if let Some(v) = line.strip_prefix("combo: ") {
            combo = Some(v.trim().to_string()).filter(|s| !s.is_empty());
        } else if let Some(v) = line.strip_prefix("reason: ") {
            reason = v.trim().to_string();
        }
    }
    if name.is_empty() || command.is_empty() {
        return None;
    }
    Some(ProposedAction {
        name,
        command,
        cwd,
        combo,
        reason,
    })
}

pub fn approve_answer(answer: &str) -> bool {
    matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "pass" | "yes" | "y" | "ok" | "approve" | "add" | "confirm"
    )
}

fn propose_action(app: &AppHandle, args: &Value) -> Value {
    let Some(name) = arg_str(args, "name") else {
        return err("propose_action: need name");
    };
    let Some(command) = arg_str(args, "command") else {
        return err("propose_action: need command");
    };
    let p = ProposedAction {
        name,
        command,
        cwd: arg_str(args, "cwd"),
        combo: arg_str(args, "combo"),
        reason: arg_str(args, "reason").unwrap_or_default(),
    };
    let why = propose_why(&p);
    let title = format!("Approve Companion Action: {}", p.name);
    let project = active_planet_id(app);
    match crate::board::needed_open(app, &title, &project, Some(&why)) {
        Ok(card) => {
            let _ = crate::panes::show_labeled(app, "next-card");
            let _ = tauri::Emitter::emit(
                app,
                "next-card:focus",
                serde_json::json!({ "cardId": card.id }),
            );
            json!({
                "ok": true,
                "gated": true,
                "neededId": card.id,
                "title": card.title,
                "why": card.needed_why,
                "added": false,
                "message": "Opened a Needed confirm card for user approval; this Action has NOT been created yet.",
            })
        }
        Err(e) => err(e),
    }
}

/// After a Needed is answered, mint the Action only on an explicit approve.
pub fn apply_proposed_action(app: &AppHandle, why: Option<&str>, answer: &str) -> Option<Value> {
    let why = why?;
    let p = parse_propose_why(why)?;
    if !approve_answer(answer) {
        return Some(json!({ "ok": true, "added": false }));
    }
    #[cfg(unix)]
    {
        match crate::actions::action_add(
            app,
            &p.name,
            &p.command,
            p.cwd.as_deref(),
            p.combo.as_deref(),
        ) {
            Ok(a) => Some(json!({ "ok": true, "added": true, "id": a.id, "name": a.name })),
            Err(e) => Some(json!({ "ok": false, "added": false, "error": e })),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = app;
        Some(json!({ "ok": false, "added": false, "error": "unix only" }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_fence_hides_silent_writes() {
        let names = tool_names();
        assert!(names.iter().any(|n| n == "propose_action"));
        assert!(names.iter().any(|n| n == "action_list"));
        assert!(names.iter().any(|n| n == "windows_list"));
        assert!(names.iter().any(|n| n == "brain_read"));
        assert!(TIER1.contains(&"brain_read"));
        for name in [
            "brain_season_set",
            "brain_vip_upsert",
            "brain_vip_touch",
            "brain_vip_rm",
            "brain_promise_add",
            "brain_promise_done",
        ] {
            assert!(names.iter().any(|n| n == name), "missing {name}");
            assert!(TIER2.contains(&name), "{name} not TIER2");
            assert!(tool_table().contains(&name), "{name} not tool_table");
            assert!(!FORBIDDEN.contains(&name), "{name} forbidden");
        }
        for f in FORBIDDEN {
            assert!(!names.iter().any(|n| n == f), "exposed {f}");
        }
        let src = include_str!("companion_tools.rs");
        assert!(src.contains("propose_action"));
        assert!(src.contains("never adds the shortcut silently"));
    }

    #[test]
    fn every_tier2_handler_returns_readback() {
        let src = include_str!("companion_tools.rs");
        for name in TIER2 {
            let sig = format!("fn {name}(");
            let at = src.find(&sig).unwrap_or_else(|| panic!("missing {name}"));
            let rest = &src[at..];
            let body = &rest[..rest.find("\nfn ").unwrap_or(rest.len())];
            assert!(
                body.contains("tier2(") || body.contains("\"readback\""),
                "{name} missing readback"
            );
        }
        let empty = json!({});
        assert!(!readback_nonempty(&Value::Null));
        assert!(!readback_nonempty(&json!("")));
        assert!(readback_nonempty(&json!({"id":"w"})));
        let wrapped = tier2(json!({"focused":"w"}), json!({"id":"w","front":true}));
        assert_eq!(wrapped["ok"], true);
        assert!(readback_nonempty(&wrapped["readback"]));
        let _ = empty;
    }

    #[test]
    fn propose_action_needed_fence() {
        let p = ProposedAction {
            name: "hello".into(),
            command: "echo hi from orbitty".into(),
            cwd: None,
            combo: Some("cmd+alt+m".into()),
            reason: "demo".into(),
        };
        let why = propose_why(&p);
        assert!(why.contains(PROPOSE_TAG));
        assert!(why.contains("echo hi from orbitty"));
        assert!(why.contains("cmd+alt+m"));
        let parsed = parse_propose_why(&why).expect("parse");
        assert_eq!(parsed.name, "hello");
        assert_eq!(parsed.command, "echo hi from orbitty");
        assert_eq!(parsed.combo.as_deref(), Some("cmd+alt+m"));
        assert!(approve_answer("PASS"));
        assert!(approve_answer("yes"));
        assert!(!approve_answer("FAIL"));
        assert!(!approve_answer("no"));
        assert!(parse_propose_why("unrelated needed").is_none());
        let src = include_str!("companion_tools.rs");
        let at = src.find("fn propose_action(").unwrap();
        let body = &src[at..src[at..].find("\npub fn apply_proposed_action").unwrap() + at];
        assert!(body.contains("needed_open"));
        assert!(!body.contains("action_add("));
        assert!(body.contains("show_labeled"));
        assert!(body.contains("next-card:focus"));
    }

    #[test]
    fn openai_tools_are_functions() {
        let tools = openai_tools();
        let arr = tools.as_array().unwrap();
        assert_eq!(arr.len(), tool_table().len());
        for t in arr {
            assert_eq!(t["type"], "function");
            assert!(t["function"]["name"].as_str().unwrap().chars().all(|c| c != '.'));
        }
        assert_eq!(MAX_TOOL_ROUNDS, 5);
    }

    #[test]
    fn windows_focus_is_focus_only_and_windows_close_absent() {
        assert!(!tool_table().iter().any(|n| *n == "windows_close"));
        assert!(!tool_names().iter().any(|n| n == "windows_close"));
        let tools = openai_tools();
        let arr = tools.as_array().unwrap();
        let focus = arr
            .iter()
            .find(|t| t["function"]["name"] == "windows_focus")
            .expect("windows_focus");
        let desc = focus["function"]["description"].as_str().unwrap();
        assert!(desc.contains("ONLY"));
        assert!(desc.contains("never closes"));
        assert!(!arr.iter().any(|t| t["function"]["name"] == "windows_close"));
    }

    fn test_card(
        id: &str,
        title: &str,
        project_id: &str,
        status: &str,
        kind: Option<&str>,
        needed_state: Option<&str>,
        created_at: f64,
        last_touched_at: f64,
    ) -> crate::state::KanbanCard {
        crate::state::KanbanCard {
            id: id.into(),
            title: title.into(),
            project_id: project_id.into(),
            window_id: None,
            kind: kind.map(str::to_string),
            status: status.into(),
            created_at,
            last_touched_at,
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
            needed_state: needed_state.map(str::to_string),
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
        }
    }

    #[test]
    fn planets_and_board_filters_done_and_orders_newest_first() {
        let mut st = crate::state::PersistedState::default();
        st.projects.push(crate::state::Project {
            id: "p1".into(),
            name: "Orbitty".into(),
            trackers: None,
            workspace_root: None,
            git_remote: None,
        });
        for i in 0..50 {
            st.kanban_cards.push(test_card(
                &format!("done-{i}"),
                &format!("old done {i}"),
                "p1",
                "done",
                Some("todo"),
                None,
                i as f64,
                i as f64,
            ));
        }
        st.kanban_cards.push(test_card(
            "need-answered",
            "old needed",
            "p1",
            "todo",
            Some("needed"),
            Some("answered"),
            80.0,
            90.0,
        ));
        st.kanban_cards.push(test_card(
            "todo-1",
            "active todo",
            "p1",
            "todo",
            Some("todo"),
            None,
            100.0,
            200.0,
        ));
        st.kanban_cards.push(test_card(
            "doing-1",
            "active doing",
            "p1",
            "doing",
            Some("todo"),
            None,
            110.0,
            300.0,
        ));
        st.kanban_cards.push(test_card(
            "need-open",
            "active needed",
            "p1",
            "todo",
            Some("needed"),
            Some("open"),
            120.0,
            400.0,
        ));
        let snap = build_planets_and_board(&st);
        let cards = snap["cards"].as_array().unwrap();
        assert_eq!(cards.len(), 3);
        assert!(cards.iter().all(|c| c["status"] != "done"));
        assert_eq!(cards[0]["id"], "need-open");
        assert_eq!(cards[1]["id"], "doing-1");
        assert_eq!(cards[2]["id"], "todo-1");
        assert_eq!(cards[0]["planetName"], "Orbitty");
        assert_eq!(cards[0]["neededState"], "open");
        assert_eq!(snap["totalCards"], 54);
        assert_eq!(snap["activeCards"], 3);
        assert_eq!(snap["doneCards"], 50);
        assert_eq!(snap["openNeeded"], 1);
    }
}
