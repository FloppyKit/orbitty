//! Hash-only MCP seat tokens, Commander/Crew roles, and Path B pairing.
//! Plaintext tokens are returned once at mint/allow and never written to disk.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const SEATS_FILE: &str = "control_seats.json";
const TOKEN_PREFIX: &str = "orbitty_seat_";
const PAIR_TTL_SECS: u64 = 300;
const LED_STATES: &[&str] = &["working", "waiting_on_you", "idle", "failed", "done"];

pub const PAIR_REQUEST: &str = "seat.pair_request";
pub const PAIR_STATUS: &str = "seat.pair_status";
pub const SEAT_LED: &str = "seat.led";

pub const FIRST_TOUR_TEXT: &str = "\
Welcome the human into their Mac habitat. Read app.status, windows.list, and state.get first. \
Help them claim one real open window onto a named planet (project.add + claim.to) so their walker lands on the grass. \
Ask for one real thing they want to move forward or protect today and plant that sapling \
with kanban.add — never mint a dummy tutorial card. \
Briefly point out Stars (stars.open) and Settings > Connected Agents & Actions, then hand control back.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SeatRole {
    Commander,
    Crew,
}

impl SeatRole {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "commander" => Ok(Self::Commander),
            "crew" => Ok(Self::Crew),
            other => Err(format!("role must be commander or crew, not {other:?}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commander => "commander",
            Self::Crew => "crew",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MismatchAlert {
    pub expected_parent_app: String,
    pub actual_parent_app: String,
    pub pid: i32,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    pub seat_id: String,
    pub agent_name: String,
    pub role: SeatRole,
    pub token_sha256: String,
    #[serde(default)]
    pub bound_parent_app: Option<String>,
    #[serde(default)]
    pub elevated_access: bool,
    pub created_at: u64,
    pub last_seen_at: u64,
    #[serde(default)]
    pub last_pid: Option<i32>,
    #[serde(default)]
    pub last_parent_app: Option<String>,
    #[serde(default)]
    pub led_state: Option<String>,
    #[serde(default)]
    pub led_line: Option<String>,
    #[serde(default)]
    pub mismatch_alert: Option<MismatchAlert>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub request_id: String,
    pub agent_name: String,
    #[serde(default)]
    pub parent_app: Option<String>,
    #[serde(default)]
    pub pid: Option<i32>,
    pub created_at: u64,
    pub expires_at: u64,
    #[serde(default)]
    pub decision: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatFile {
    #[serde(default)]
    seats: Vec<Seat>,
    #[serde(default)]
    pending: Vec<PairRequest>,
}

struct LiveGrant {
    pid: Option<i32>,
    token: String,
    role: SeatRole,
    expires_at: u64,
    consumed: bool,
    agent_name: String,
    parent_app: Option<String>,
}

fn grants() -> &'static Mutex<HashMap<String, LiveGrant>> {
    static G: OnceLock<Mutex<HashMap<String, LiveGrant>>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(HashMap::new()))
}

fn file_lock() -> &'static Mutex<()> {
    static L: OnceLock<Mutex<()>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(()))
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex_lower(&h.finalize())
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| format!("urandom: {e}"))?;
    f.read_exact(&mut buf).map_err(|e| format!("urandom read: {e}"))?;
    Ok(buf)
}

pub fn mint_raw_token() -> Result<String, String> {
    let bytes = random_bytes(32)?;
    Ok(format!("{TOKEN_PREFIX}{}", hex_lower(&bytes)))
}

pub fn is_seat_token(raw: &str) -> bool {
    let t = raw.trim();
    t.starts_with(TOKEN_PREFIX) && t.len() == TOKEN_PREFIX.len() + 64
}

pub fn new_id(prefix: &str) -> Result<String, String> {
    let bytes = random_bytes(8)?;
    Ok(format!("{prefix}-{}", hex_lower(&bytes)))
}

fn seats_path(dir: &Path) -> PathBuf {
    dir.join(SEATS_FILE)
}

fn atomic_write(path: &Path, data: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, data).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("chmod {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

fn load_file(dir: &Path) -> Result<SeatFile, String> {
    let p = seats_path(dir);
    if !p.exists() {
        return Ok(SeatFile::default());
    }
    let raw = std::fs::read_to_string(&p).map_err(|e| format!("read {}: {e}", p.display()))?;
    if raw.trim().is_empty() {
        return Ok(SeatFile::default());
    }
    serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", p.display()))
}

fn save_file(dir: &Path, file: &SeatFile) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let raw = serde_json::to_string_pretty(file).map_err(|e| format!("serialize seats: {e}"))?;
    if raw.contains(TOKEN_PREFIX) {
        return Err("refusing to write a plaintext seat token".into());
    }
    atomic_write(&seats_path(dir), &raw)
}

fn with_store<T>(dir: &Path, f: impl FnOnce(&mut SeatFile) -> Result<T, String>) -> Result<T, String> {
    let _g = file_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut file = load_file(dir)?;
    let out = f(&mut file)?;
    save_file(dir, &file)?;
    Ok(out)
}

fn prune_pending(file: &mut SeatFile, now: u64) {
    file.pending.retain(|p| p.expires_at >= now && p.decision.is_none());
}

fn demote_commanders(file: &mut SeatFile) {
    for s in &mut file.seats {
        if s.role == SeatRole::Commander {
            s.role = SeatRole::Crew;
            s.elevated_access = false;
        }
    }
}

pub fn public_seat(s: &Seat) -> Value {
    json!({
        "seatId": s.seat_id,
        "agentName": s.agent_name,
        "role": s.role.as_str(),
        "boundParentApp": s.bound_parent_app,
        "elevatedAccess": s.elevated_access,
        "createdAt": s.created_at,
        "lastSeenAt": s.last_seen_at,
        "lastPid": s.last_pid,
        "lastParentApp": s.last_parent_app,
        "ledState": s.led_state,
        "ledLine": s.led_line,
        "mismatchAlert": s.mismatch_alert,
    })
}

pub fn bundled_mcp_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join("orbitty-mcp");
    Some(p.to_string_lossy().into_owned())
}

pub fn list_public(dir: &Path) -> Result<Value, String> {
    let now = now_secs();
    let file = load_file(dir)?;
    let pending: Vec<Value> = file
        .pending
        .iter()
        .filter(|p| p.expires_at >= now && p.decision.is_none())
        .map(|p| {
            json!({
                "requestId": p.request_id,
                "agentName": p.agent_name,
                "parentApp": p.parent_app,
                "pid": p.pid,
                "createdAt": p.created_at,
                "expiresAt": p.expires_at,
            })
        })
        .collect();
    let current_commander = file
        .seats
        .iter()
        .find(|s| s.role == SeatRole::Commander)
        .map(|s| s.agent_name.clone());
    Ok(json!({
        "seats": file.seats.iter().map(public_seat).collect::<Vec<_>>(),
        "pending": pending,
        "mcpPath": bundled_mcp_path(),
        "currentCommander": current_commander,
    }))
}

pub fn mcp_json_snippet(mcp_path: &str, token: &str) -> String {
    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "orbitty": {
                "command": mcp_path,
                "env": { "ORBITTY_SEAT_TOKEN": token }
            }
        }
    }))
    .unwrap_or_default()
}

pub fn setup_prompt(mcp_path: &str, token: Option<&str>) -> String {
    let token_line = match token {
        Some(t) => format!("A seat token is optional; if you must pass one, set env ORBITTY_SEAT_TOKEN={t}. "),
        None => "Connect unpaired and ask me to click Allow on Orbitty's pairing card. ".to_string(),
    };
    // Path B verb stays the literal `orbittyctl connect` (qa/zeroJsonConnect).
    let orbittyctl = Path::new(mcp_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("orbittyctl").display().to_string())
        .unwrap_or_else(|| "orbittyctl".to_string());
    format!(
        "Welcome to your Mac habitat. Connect Orbitty with zero JSON editing. Run {orbittyctl} connect <claude-desktop|cursor|windsurf|goose|claude-code|codex>, \
or register this command directly with empty args: {mcp_path} — never ask the human to edit or copy-paste JSON. {token_line}\
Then follow the orbitty_first_tour prompt: welcome me into the habitat, read app.status / windows.list / state.get first, \
help me claim one real open window onto a named planet (project.add + claim.to) so my walker lands on the grass, \
ask for one real thing I want to move forward or protect today and plant that sapling with kanban.add — never a dummy tutorial card — \
briefly point out Stars (stars.open) and Settings > Connected Agents & Actions, then hand control back."
    )
}

pub fn mint(
    dir: &Path,
    agent_name: &str,
    role: SeatRole,
    bound_parent: Option<String>,
) -> Result<(Seat, String), String> {
    let name = agent_name.trim();
    if name.is_empty() {
        return Err("agentName is required".into());
    }
    let token = mint_raw_token()?;
    let hash = sha256_hex(&token);
    let now = now_secs();
    let seat = Seat {
        seat_id: new_id("seat")?,
        agent_name: name.chars().take(64).collect(),
        role,
        token_sha256: hash,
        bound_parent_app: bound_parent,
        elevated_access: false,
        created_at: now,
        last_seen_at: now,
        last_pid: None,
        last_parent_app: None,
        led_state: Some("idle".into()),
        led_line: None,
        mismatch_alert: None,
    };
    let stored = seat.clone();
    with_store(dir, |file| {
        if stored.role == SeatRole::Commander {
            demote_commanders(file);
        }
        file.seats.push(stored.clone());
        Ok(())
    })?;
    Ok((seat, token))
}

pub fn set_role(dir: &Path, seat_id: &str, role: SeatRole) -> Result<Seat, String> {
    with_store(dir, |file| {
        if role == SeatRole::Commander {
            demote_commanders(file);
        }
        let s = file
            .seats
            .iter_mut()
            .find(|s| s.seat_id == seat_id)
            .ok_or_else(|| format!("unknown seat {seat_id}"))?;
        s.role = role;
        if role == SeatRole::Crew {
            s.elevated_access = false;
        }
        Ok(s.clone())
    })
}

pub fn set_elevated(dir: &Path, seat_id: &str, elevated: bool) -> Result<Seat, String> {
    with_store(dir, |file| {
        let s = file
            .seats
            .iter_mut()
            .find(|s| s.seat_id == seat_id)
            .ok_or_else(|| format!("unknown seat {seat_id}"))?;
        if s.role != SeatRole::Commander {
            return Err("Higher Access is only for the Commander".into());
        }
        s.elevated_access = elevated;
        Ok(s.clone())
    })
}

pub fn revoke(dir: &Path, seat_id: &str) -> Result<(), String> {
    let (hash, agent_name, bound_parent) = with_store(dir, |file| {
        let idx = file
            .seats
            .iter()
            .position(|s| s.seat_id == seat_id)
            .ok_or_else(|| format!("unknown seat {seat_id}"))?;
        let seat = file.seats.remove(idx);
        Ok((seat.token_sha256, seat.agent_name, seat.bound_parent_app))
    })?;
    let mut g = grants().lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|_, grant| {
        if sha256_hex(&grant.token) == hash {
            return false;
        }
        let (want_name, want_parent) = pair_identity(&agent_name, bound_parent.as_deref());
        let (got_name, got_parent) = pair_identity(&grant.agent_name, grant.parent_app.as_deref());
        !(want_name == got_name && want_parent == got_parent)
    });
    Ok(())
}

pub fn trust_mismatch(dir: &Path, seat_id: &str) -> Result<Seat, String> {
    with_store(dir, |file| {
        let s = file
            .seats
            .iter_mut()
            .find(|s| s.seat_id == seat_id)
            .ok_or_else(|| format!("unknown seat {seat_id}"))?;
        if let Some(alert) = s.mismatch_alert.take() {
            s.bound_parent_app = Some(alert.actual_parent_app);
        }
        Ok(s.clone())
    })
}

pub fn authenticate(dir: &Path, token: &str) -> Option<Seat> {
    let token = token.trim();
    if !is_seat_token(token) {
        return None;
    }
    let hash = sha256_hex(token);
    let file = load_file(dir).ok()?;
    file.seats.into_iter().find(|s| s.token_sha256 == hash)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParentCheck {
    Bind(String),
    Ok,
    Mismatch { expected: String, actual: String },
}

pub fn normalize_parent_app(path: &str) -> String {
    let path = path.trim();
    if path.is_empty() {
        return String::new();
    }
    if let Some(idx) = path.find(".app/") {
        return path[..=idx + 3].to_string();
    }
    if path.ends_with(".app") {
        return path.to_string();
    }
    path.to_string()
}

fn skip_wrapper(path: &str) -> bool {
    let p = path.trim();
    let base = Path::new(p)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    base == "orbitty-mcp"
        || p.ends_with("/orbitty-mcp")
        || p == "/bin/sh"
        || p == "/bin/zsh"
        || p == "/bin/bash"
        || p == "/usr/bin/sh"
        || p == "/usr/bin/zsh"
        || p == "/usr/bin/bash"
}

pub fn resolve_parent_app(
    start_pid: i32,
    path_of: impl Fn(i32) -> Option<String>,
    ppid_of: impl Fn(i32) -> Option<i32>,
) -> Option<String> {
    let mut pid = start_pid;
    for _ in 0..8 {
        if pid <= 0 || pid == 1 {
            return None;
        }
        let path = path_of(pid)?;
        if skip_wrapper(&path) {
            pid = ppid_of(pid)?;
            continue;
        }
        let norm = normalize_parent_app(&path);
        if norm.is_empty() {
            pid = ppid_of(pid)?;
            continue;
        }
        return Some(norm);
    }
    None
}

pub fn check_parent_binding(bound: Option<&str>, actual: Option<&str>) -> ParentCheck {
    let actual = actual.map(str::trim).filter(|s| !s.is_empty());
    match (bound.map(str::trim).filter(|s| !s.is_empty()), actual) {
        (None, Some(actual)) => ParentCheck::Bind(actual.to_string()),
        (None, None) => ParentCheck::Ok,
        (Some(expected), None) => ParentCheck::Mismatch {
            expected: expected.to_string(),
            actual: "unknown".to_string(),
        },
        (Some(expected), Some(actual)) if expected == actual => ParentCheck::Ok,
        (Some(expected), Some(actual)) => ParentCheck::Mismatch {
            expected: expected.to_string(),
            actual: actual.to_string(),
        },
    }
}

pub fn touch_and_bind(
    dir: &Path,
    seat_id: &str,
    pid: Option<i32>,
    parent: Option<&str>,
) -> Result<(Seat, Option<MismatchAlert>), String> {
    with_store(dir, |file| {
        let s = file
            .seats
            .iter_mut()
            .find(|s| s.seat_id == seat_id)
            .ok_or_else(|| format!("unknown seat {seat_id}"))?;
        s.last_seen_at = now_secs();
        s.last_pid = pid;
        if let Some(p) = parent {
            s.last_parent_app = Some(p.to_string());
        }
        match check_parent_binding(s.bound_parent_app.as_deref(), parent) {
            ParentCheck::Bind(p) => {
                s.bound_parent_app = Some(p);
                s.mismatch_alert = None;
                Ok((s.clone(), None))
            }
            ParentCheck::Ok => {
                s.mismatch_alert = None;
                Ok((s.clone(), None))
            }
            ParentCheck::Mismatch { expected, actual } => {
                let alert = MismatchAlert {
                    expected_parent_app: expected,
                    actual_parent_app: actual,
                    pid: pid.unwrap_or(0),
                    at: now_secs(),
                };
                s.mismatch_alert = Some(alert.clone());
                Ok((s.clone(), Some(alert)))
            }
        }
    })
}

const CREW_BOARD: &[&str] = &[
    "kanban.add",
    "kanban.move",
    "kanban.note_append",
    "kanban.notes",
    "kanban.title",
    "kanban.due",
    "kanban.tag",
    "kanban.subtask",
    "kanban.rating",
    "kanban.order",
    "kanban.nest",
    "kanban.unnest",
    "kanban.link",
    "kanban.link_dep",
    "kanban.unlink_dep",
    "kanban.planet",
];

const COMMANDER_GATED: &[&str] = &[
    "action.add",
    "action.run",
    "action.rm",
    "companion.rule_set",
    "companion.rule_rm",
    "companion.rule_accept",
    "companion.tags_unpin",
    "companion.free_mode",
    "companion.mode",
    "shift.on",
    "shift.tick",
    "agent.rm",
    "agent.add",
    "agent.pickup",
    "go.start",
    "windows.close",
];

fn history_confirm(tool: &str, args: &Value) -> bool {
    matches!(tool, "history.rewind" | "history.repair" | "history.keep")
        && args.get("confirm").and_then(Value::as_bool) == Some(true)
}

fn open_link_run(tool: &str, args: &Value) -> bool {
    tool == "kanban.open_link" && args.get("run").and_then(Value::as_bool) == Some(true)
}

pub fn crew_allows(tool: &str, read_ok: bool) -> bool {
    read_ok || CREW_BOARD.contains(&tool) || tool == "needed.open" || tool == SEAT_LED
}

pub fn commander_gate_reason(seat: &Seat, tool: &str, args: &Value) -> Option<String> {
    if seat.role != SeatRole::Commander {
        return None;
    }
    let gated =
        COMMANDER_GATED.contains(&tool) || history_confirm(tool, args) || open_link_run(tool, args);
    if gated && !seat.elevated_access {
        Some(format!(
            "{tool} stays gated behind a Needed confirm card until you enable Higher Access for this Commander in Settings > Connected Agents"
        ))
    } else {
        None
    }
}

pub fn role_denied(seat: &Seat, tool: &str, args: &Value, read_ok: bool) -> Option<String> {
    if tool == PAIR_REQUEST || tool == PAIR_STATUS {
        return None;
    }
    match seat.role {
        SeatRole::Crew => {
            if crew_allows(tool, read_ok) {
                None
            } else {
                Some(format!(
                    "crew may only read, edit board cards, set seat.led, and open Needed; {tool} is denied"
                ))
            }
        }
        SeatRole::Commander => commander_gate_reason(seat, tool, args),
    }
}

pub fn set_led(dir: &Path, seat_id: &str, state: &str, line: Option<&str>) -> Result<Seat, String> {
    let state = state.trim();
    if !LED_STATES.contains(&state) {
        return Err(format!(
            "seat.led state must be one of {}",
            LED_STATES.join(", ")
        ));
    }
    with_store(dir, |file| {
        let s = file
            .seats
            .iter_mut()
            .find(|s| s.seat_id == seat_id)
            .ok_or_else(|| format!("unknown seat {seat_id}"))?;
        s.led_state = Some(state.to_string());
        s.led_line = line.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        s.last_seen_at = now_secs();
        Ok(s.clone())
    })
}

pub fn led_outcomes(dir: &Path) -> Vec<crate::agents::outcome::SeatOutcome> {
    let file = load_file(dir).unwrap_or_default();
    file.seats
        .into_iter()
        .filter_map(|s| {
            let state = match s.led_state.as_deref().unwrap_or("idle") {
                "working" => crate::agents::outcome::OutcomeState::Working,
                "waiting_on_you" => crate::agents::outcome::OutcomeState::WaitingOnYou,
                "failed" => crate::agents::outcome::OutcomeState::Failed,
                "done" => crate::agents::outcome::OutcomeState::Done,
                _ => crate::agents::outcome::OutcomeState::Idle,
            };
            Some(crate::agents::outcome::SeatOutcome {
                seat: format!("mcp:{}", s.seat_id),
                state,
                line: crate::agents::outcome::clamp_line(s.led_line.as_deref().unwrap_or("")),
                since: s.last_seen_at,
            })
        })
        .collect()
}

fn normalize_agent_name(agent_name: &str) -> String {
    let name = agent_name.trim();
    let name = if name.is_empty() { "unknown" } else { name };
    name.chars().take(64).collect()
}

fn pair_identity(agent_name: &str, parent_app: Option<&str>) -> (String, String) {
    let parent = parent_app
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_parent_app)
        .unwrap_or_default();
    (normalize_agent_name(agent_name), parent)
}

pub fn pair_request(
    dir: &Path,
    agent_name: &str,
    pid: Option<i32>,
    parent_app: Option<String>,
) -> Result<PairRequest, String> {
    let name = normalize_agent_name(agent_name);
    let parent_app = parent_app
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_parent_app);
    let now = now_secs();
    with_store(dir, |file| {
        prune_pending(file, now);
        if let Some(existing) = file.pending.iter_mut().find(|p| {
            pair_identity(&p.agent_name, p.parent_app.as_deref())
                == pair_identity(&name, parent_app.as_deref())
        }) {
            existing.pid = pid;
            existing.expires_at = now + PAIR_TTL_SECS;
            return Ok(existing.clone());
        }
        if parent_app.is_some() {
            let mut g = grants().lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|_, v| v.expires_at >= now);
            if let Some(id) = find_unconsumed_grant_key(&g, &name, parent_app.as_deref()) {
                if let Some(grant) = g.get_mut(&id) {
                    grant.pid = pid;
                    return Ok(PairRequest {
                        request_id: id,
                        agent_name: grant.agent_name.clone(),
                        parent_app: grant.parent_app.clone(),
                        pid,
                        created_at: now,
                        expires_at: grant.expires_at,
                        decision: None,
                    });
                }
            }
        }
        let req = PairRequest {
            request_id: new_id("pair")?,
            agent_name: name.clone(),
            parent_app: parent_app.clone(),
            pid,
            created_at: now,
            expires_at: now + PAIR_TTL_SECS,
            decision: None,
        };
        file.pending.push(req.clone());
        Ok(req)
    })
}

pub fn pair_decide(
    dir: &Path,
    request_id: &str,
    decision: &str,
) -> Result<Value, String> {
    let decision = decision.trim();
    let role = match decision {
        "allow_commander" => Some(SeatRole::Commander),
        "allow_crew" => Some(SeatRole::Crew),
        "deny" => None,
        other => {
            return Err(format!(
                "decision must be allow_commander, allow_crew, or deny, not {other:?}"
            ))
        }
    };
    let now = now_secs();
    let pending = with_store(dir, |file| {
        if let Some(idx) = file.pending.iter().position(|p| p.request_id == request_id) {
            if file.pending[idx].expires_at < now {
                file.pending.remove(idx);
                prune_pending(file, now);
                return Err("pair request expired".into());
            }
            let mut req = file.pending.remove(idx);
            req.decision = Some(decision.to_string());
            prune_pending(file, now);
            return Ok(req);
        }
        prune_pending(file, now);
        Err(format!("unknown pair request {request_id}"))
    })?;
    if role.is_none() {
        return Ok(json!({ "ok": true, "denied": true, "requestId": request_id }));
    }
    let role = role.unwrap();
    let (seat, token) = mint(
        dir,
        &pending.agent_name,
        role,
        pending.parent_app.clone(),
    )?;
    {
        let mut g = grants().lock().unwrap_or_else(|e| e.into_inner());
        g.insert(
            pending.request_id.clone(),
            LiveGrant {
                pid: pending.pid,
                token: token.clone(),
                role,
                expires_at: now + PAIR_TTL_SECS,
                consumed: false,
                agent_name: pending.agent_name.clone(),
                parent_app: pending.parent_app.clone(),
            },
        );
    }
    Ok(json!({
        "ok": true,
        "paired": true,
        "role": role.as_str(),
        "seat": public_seat(&seat),
        "token": token,
        "nextPrompt": "orbitty_first_tour",
        "instructions": FIRST_TOUR_TEXT,
    }))
}

fn grant_identity_match(
    grant: &LiveGrant,
    agent_name: Option<&str>,
    parent_app: Option<&str>,
) -> bool {
    let Some(parent) = parent_app.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(name) = agent_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let (want_name, want_parent) = pair_identity(name, Some(parent));
    let (got_name, got_parent) = pair_identity(&grant.agent_name, grant.parent_app.as_deref());
    want_name == got_name && !want_parent.is_empty() && want_parent == got_parent
}

fn find_unconsumed_grant_key(
    g: &HashMap<String, LiveGrant>,
    agent_name: &str,
    parent_app: Option<&str>,
) -> Option<String> {
    g.iter().find_map(|(id, grant)| {
        if grant.consumed {
            return None;
        }
        if grant_identity_match(grant, Some(agent_name), parent_app) {
            Some(id.clone())
        } else {
            None
        }
    })
}

fn find_grant_key(
    g: &HashMap<String, LiveGrant>,
    request_id: &str,
    _agent_name: Option<&str>,
    _parent_app: Option<&str>,
) -> Option<String> {
    if g.contains_key(request_id) {
        return Some(request_id.to_string());
    }
    None
}

fn grant_peer_ok(
    grant: &LiveGrant,
    pid: Option<i32>,
    agent_name: Option<&str>,
    parent_app: Option<&str>,
) -> bool {
    let pid_match = grant.pid.is_some() && pid.is_some() && grant.pid == pid;
    if pid_match {
        return true;
    }
    grant_identity_match(grant, agent_name, parent_app)
}

pub fn pair_status(
    dir: &Path,
    request_id: &str,
    pid: Option<i32>,
    agent_name: Option<&str>,
    parent_app: Option<&str>,
) -> Result<Value, String> {
    let now = now_secs();
    {
        let mut g = grants().lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|_, v| v.expires_at >= now);
        if let Some(key) = find_grant_key(&g, request_id, agent_name, parent_app) {
            if let Some(grant) = g.get(&key) {
                if !grant_peer_ok(grant, pid, agent_name, parent_app) {
                    return Err("pair token is bound to another peer".into());
                }
                if grant.consumed {
                    let hash = sha256_hex(&grant.token);
                    let role = grant.role;
                    let file = load_file(dir)?;
                    if !file.seats.iter().any(|s| s.token_sha256 == hash) {
                        g.remove(&key);
                        return Ok(json!({ "paired": false, "unknown": true }));
                    }
                    return Ok(json!({
                        "paired": true,
                        "role": role.as_str(),
                        "nextPrompt": "orbitty_first_tour",
                    }));
                }
            }
            if let Some(grant) = g.get_mut(&key) {
                grant.consumed = true;
                return Ok(json!({
                    "paired": true,
                    "role": grant.role.as_str(),
                    "token": grant.token.clone(),
                    "nextPrompt": "orbitty_first_tour",
                    "instructions": FIRST_TOUR_TEXT,
                }));
            }
        }
    }
    let file = load_file(dir)?;
    if let Some(p) = file.pending.iter().find(|p| p.request_id == request_id) {
        if p.expires_at < now {
            return Ok(json!({ "paired": false, "expired": true }));
        }
        if p.decision.as_deref() == Some("deny") {
            return Ok(json!({ "paired": false, "denied": true }));
        }
        return Ok(json!({
            "paired": false,
            "pending": true,
            "requestId": p.request_id,
            "agentName": p.agent_name,
        }));
    }
    Ok(json!({ "paired": false, "unknown": true }))
}

pub fn app_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("app data dir: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn tmp() -> PathBuf {
        static CTR: AtomicU64 = AtomicU64::new(0);
        let n = CTR.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "orbitty-seats-{}-{}",
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn disk(dir: &Path) -> String {
        std::fs::read_to_string(seats_path(dir)).unwrap_or_default()
    }

    fn grant_lock() -> std::sync::MutexGuard<'static, ()> {
        static L: Mutex<()> = Mutex::new(());
        let g = L.lock().unwrap_or_else(|e| e.into_inner());
        grants().lock().unwrap_or_else(|e| e.into_inner()).clear();
        g
    }

    #[test]
    fn hash_only_storage_never_writes_plaintext() {
        let dir = tmp();
        let (seat, token) = mint(&dir, "Claude", SeatRole::Commander, None).unwrap();
        assert!(token.starts_with(TOKEN_PREFIX));
        assert_eq!(token.len(), TOKEN_PREFIX.len() + 64);
        assert_eq!(seat.token_sha256, sha256_hex(&token));
        let raw = disk(&dir);
        assert!(!raw.contains(&token), "plaintext token leaked");
        assert!(!raw.contains(TOKEN_PREFIX));
        assert!(raw.contains(&seat.token_sha256));
        assert_eq!(authenticate(&dir, &token).unwrap().seat_id, seat.seat_id);
        assert!(authenticate(&dir, "orbitty_seat_deadbeef").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_commander_invariant_demotes_previous() {
        let dir = tmp();
        let (a, _) = mint(&dir, "A", SeatRole::Commander, None).unwrap();
        let (b, _) = mint(&dir, "B", SeatRole::Commander, None).unwrap();
        let file = load_file(&dir).unwrap();
        let commanders: Vec<_> = file
            .seats
            .iter()
            .filter(|s| s.role == SeatRole::Commander)
            .collect();
        assert_eq!(commanders.len(), 1);
        assert_eq!(commanders[0].seat_id, b.seat_id);
        let a2 = file.seats.iter().find(|s| s.seat_id == a.seat_id).unwrap();
        assert_eq!(a2.role, SeatRole::Crew);
        set_role(&dir, &a.seat_id, SeatRole::Commander).unwrap();
        let file = load_file(&dir).unwrap();
        let commanders: Vec<_> = file
            .seats
            .iter()
            .filter(|s| s.role == SeatRole::Commander)
            .map(|s| s.seat_id.as_str())
            .collect();
        assert_eq!(commanders, vec![a.seat_id.as_str()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commander_needed_gate_vs_elevated_access() {
        let dir = tmp();
        let (mut seat, _) = mint(&dir, "Claude", SeatRole::Commander, None).unwrap();
        let args = json!({});
        for tool in COMMANDER_GATED {
            let why = commander_gate_reason(&seat, tool, &args).unwrap();
            assert!(why.contains("Higher Access"), "{tool}: {why}");
        }
        let why = commander_gate_reason(
            &seat,
            "history.rewind",
            &json!({ "confirm": true }),
        )
        .unwrap();
        assert!(why.contains("history.rewind"));
        assert!(commander_gate_reason(&seat, "kanban.add", &args).is_none());
        assert!(commander_gate_reason(&seat, "windows.focus", &args).is_none());
        seat = set_elevated(&dir, &seat.seat_id, true).unwrap();
        assert!(seat.elevated_access);
        for tool in COMMANDER_GATED {
            assert_eq!(commander_gate_reason(&seat, tool, &args), None);
        }
        let crew = mint(&dir, "Helper", SeatRole::Crew, None).unwrap().0;
        assert!(set_elevated(&dir, &crew.seat_id, true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commander_higher_access_gates_harness_and_runnable_links() {
        let dir = tmp();
        let (mut seat, _) = mint(&dir, "Claude", SeatRole::Commander, None).unwrap();
        for tool in ["agent.add", "agent.pickup", "go.start", "windows.close"] {
            let why = commander_gate_reason(&seat, tool, &json!({})).unwrap();
            assert!(why.contains("Higher Access"), "{tool}: {why}");
        }
        assert!(commander_gate_reason(
            &seat,
            "kanban.open_link",
            &json!({ "run": true })
        )
        .is_some());
        assert!(commander_gate_reason(
            &seat,
            "kanban.open_link",
            &json!({ "run": false })
        )
        .is_none());
        assert!(commander_gate_reason(&seat, "kanban.open_link", &json!({})).is_none());
        seat = set_elevated(&dir, &seat.seat_id, true).unwrap();
        for tool in ["agent.add", "agent.pickup", "go.start", "windows.close"] {
            assert_eq!(commander_gate_reason(&seat, tool, &json!({})), None);
        }
        assert!(commander_gate_reason(
            &seat,
            "kanban.open_link",
            &json!({ "run": true })
        )
        .is_none());
        let crew = mint(&dir, "Helper", SeatRole::Crew, None).unwrap().0;
        for tool in ["agent.add", "agent.pickup", "go.start", "windows.close"] {
            assert!(role_denied(&crew, tool, &json!({}), false).is_some(), "{tool}");
        }
        assert!(role_denied(&crew, "kanban.open_link", &json!({ "run": true }), false).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crew_allowlist_and_denylist() {
        let dir = tmp();
        let seat = mint(&dir, "Worker", SeatRole::Crew, None).unwrap().0;
        assert!(role_denied(&seat, "state.get", &json!({}), true).is_none());
        assert!(role_denied(&seat, "kanban.add", &json!({}), false).is_none());
        assert!(role_denied(&seat, "needed.open", &json!({}), false).is_none());
        assert!(role_denied(&seat, "seat.led", &json!({}), false).is_none());
        let why = role_denied(&seat, "windows.focus", &json!({}), false).unwrap();
        assert!(why.contains("crew"));
        assert!(role_denied(&seat, "action.run", &json!({}), false).is_some());
        assert!(role_denied(&seat, "companion.send", &json!({}), false).is_some());
        assert!(role_denied(&seat, "claim.to", &json!({}), false).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parent_app_normalization_and_mismatch() {
        assert_eq!(
            normalize_parent_app("/Applications/Claude.app/Contents/MacOS/Claude"),
            "/Applications/Claude.app"
        );
        assert_eq!(
            normalize_parent_app("/opt/apps/OpenBot.app/Contents/MacOS/OpenBot"),
            "/opt/apps/OpenBot.app"
        );
        assert_eq!(
            normalize_parent_app("/usr/local/bin/cursor"),
            "/usr/local/bin/cursor"
        );
        let paths: HashMap<i32, String> = [
            (9, "/tmp/Orbitty.app/Contents/MacOS/orbitty-mcp".into()),
            (8, "/bin/zsh".into()),
            (7, "/Applications/Cursor.app/Contents/MacOS/Cursor".into()),
        ]
        .into_iter()
        .collect();
        let ppid: HashMap<i32, i32> = [(9, 8), (8, 7), (7, 1)].into_iter().collect();
        let got = resolve_parent_app(
            9,
            |p| paths.get(&p).cloned(),
            |p| ppid.get(&p).copied(),
        );
        assert_eq!(got.as_deref(), Some("/Applications/Cursor.app"));
        assert_eq!(
            check_parent_binding(None, Some("/Applications/Cursor.app")),
            ParentCheck::Bind("/Applications/Cursor.app".into())
        );
        assert_eq!(
            check_parent_binding(
                Some("/Applications/Cursor.app"),
                Some("/Applications/Cursor.app")
            ),
            ParentCheck::Ok
        );
        match check_parent_binding(
            Some("/Applications/Cursor.app"),
            Some("/Applications/Claude.app"),
        ) {
            ParentCheck::Mismatch { expected, actual } => {
                assert!(expected.contains("Cursor"));
                assert!(actual.contains("Claude"));
            }
            other => panic!("{other:?}"),
        }
        match check_parent_binding(Some("/Applications/Claude.app"), None) {
            ParentCheck::Mismatch { expected, actual } => {
                assert_eq!(expected, "/Applications/Claude.app");
                assert_eq!(actual, "unknown");
            }
            other => panic!("{other:?}"),
        }
        let dir = tmp();
        let (seat, _) = mint(
            &dir,
            "Cursor",
            SeatRole::Commander,
            Some("/Applications/Cursor.app".into()),
        )
        .unwrap();
        let (_s, alert) = touch_and_bind(
            &dir,
            &seat.seat_id,
            Some(42),
            Some("/Applications/Claude.app"),
        )
        .unwrap();
        assert!(alert.is_some());
        trust_mismatch(&dir, &seat.seat_id).unwrap();
        let s = load_file(&dir)
            .unwrap()
            .seats
            .into_iter()
            .find(|s| s.seat_id == seat.seat_id)
            .unwrap();
        assert_eq!(s.bound_parent_app.as_deref(), Some("/Applications/Claude.app"));
        assert!(s.mismatch_alert.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_b_pairing_lifecycle() {
        let _grant = grant_lock();
        let dir = tmp();
        let req = pair_request(
            &dir,
            "Claude",
            Some(99),
            Some("/Applications/Claude.app".into()),
        )
        .unwrap();
        let st = pair_status(&dir, &req.request_id, Some(99), None, None).unwrap();
        assert_eq!(st["pending"], true);
        let allow = pair_decide(&dir, &req.request_id, "allow_commander").unwrap();
        assert_eq!(allow["paired"], true);
        assert_eq!(allow["role"], "commander");
        assert!(allow["token"].as_str().unwrap().starts_with(TOKEN_PREFIX));
        assert!(!disk(&dir).contains(allow["token"].as_str().unwrap()));
        let first = pair_status(&dir, &req.request_id, Some(99), None, None).unwrap();
        assert_eq!(first["paired"], true);
        assert!(first["token"].as_str().unwrap().starts_with(TOKEN_PREFIX));
        let second = pair_status(&dir, &req.request_id, Some(99), None, None).unwrap();
        assert_eq!(second["paired"], true);
        assert!(second.get("token").is_none());
        assert!(pair_status(&dir, &req.request_id, Some(100), None, None).is_err());
        let req2 = pair_request(&dir, "Goose", Some(12), None).unwrap();
        let deny = pair_decide(&dir, &req2.request_id, "deny").unwrap();
        assert_eq!(deny["denied"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pair_request_dedupes_by_agent_and_parent() {
        let _grant = grant_lock();
        let dir = tmp();
        let a = pair_request(
            &dir,
            "Chuck",
            Some(11),
            Some("/Applications/OpenBot.app".into()),
        )
        .unwrap();
        let b = pair_request(
            &dir,
            "Chuck",
            Some(22),
            Some("/Applications/OpenBot.app/Contents/MacOS/OpenBot".into()),
        )
        .unwrap();
        assert_eq!(a.request_id, b.request_id);
        assert_eq!(b.pid, Some(22));
        let other = pair_request(
            &dir,
            "Grok",
            Some(33),
            Some("/Applications/OpenBot.app".into()),
        )
        .unwrap();
        assert_ne!(other.request_id, a.request_id);
        let listed = list_public(&dir).unwrap();
        assert_eq!(listed["pending"].as_array().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pair_status_handoff_matches_parent_and_name_once() {
        let _grant = grant_lock();
        let dir = tmp();
        let parent = "/Applications/OpenBot.app";
        let req = pair_request(&dir, "Chuck", Some(11), Some(parent.into())).unwrap();
        pair_decide(&dir, &req.request_id, "allow_commander").unwrap();
        let first = pair_status(
            &dir,
            &req.request_id,
            Some(99),
            Some("Chuck"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(first["paired"], true);
        assert!(first["token"].as_str().unwrap().starts_with(TOKEN_PREFIX));
        let second = pair_status(
            &dir,
            &req.request_id,
            Some(100),
            Some("Chuck"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(second["paired"], true);
        assert!(second.get("token").is_none());
        assert!(pair_status(
            &dir,
            &req.request_id,
            Some(101),
            Some("Chuck"),
            Some("/Applications/Claude.app"),
        )
        .is_err());
        let req2 = pair_request(&dir, "Grok", Some(12), Some(parent.into())).unwrap();
        pair_decide(&dir, &req2.request_id, "allow_crew").unwrap();
        assert!(pair_status(&dir, &req2.request_id, Some(13), None, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pair_status_handoff_without_original_request_id() {
        let _grant = grant_lock();
        let dir = tmp();
        let parent = "/Applications/CookBot.app";
        let req = pair_request(
            &dir,
            "CookEphemeral",
            Some(11),
            Some(parent.into()),
        )
        .unwrap();
        pair_decide(&dir, &req.request_id, "allow_commander").unwrap();
        assert_eq!(
            list_public(&dir).unwrap()["pending"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        let again = pair_request(
            &dir,
            "CookEphemeral",
            Some(99),
            Some(parent.into()),
        )
        .unwrap();
        assert_eq!(again.request_id, req.request_id);
        assert_eq!(
            list_public(&dir).unwrap()["pending"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        let first = pair_status(
            &dir,
            "pair-unknown-restart",
            Some(99),
            Some("CookEphemeral"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(first["paired"], false);
        assert_eq!(first["unknown"], true);
        assert!(first.get("token").is_none());
        let second = pair_status(
            &dir,
            "pair-unknown-restart-2",
            Some(100),
            Some("CookEphemeral"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(second["paired"], false);
        assert!(second.get("token").is_none());
        let matching = pair_status(
            &dir,
            &req.request_id,
            Some(99),
            Some("CookEphemeral"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(matching["paired"], true);
        assert!(matching["token"].as_str().unwrap().starts_with(TOKEN_PREFIX));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn setup_prompt_without_token_is_zero_secret() {
        let prompt = setup_prompt("/opt/orbitty-mcp", None);
        assert!(!prompt.contains("ORBITTY_SEAT_TOKEN="));
        assert!(prompt.contains("orbittyctl connect"));
        assert!(prompt.contains("orbitty_first_tour"));
        assert!(prompt.contains("Connect unpaired"));
    }

    #[test]
    fn setup_prompt_uses_sibling_orbittyctl_path() {
        let prompt = setup_prompt("/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp", None);
        assert!(prompt.contains("/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect"));
        assert!(!prompt.contains("ORBITTY_SEAT_TOKEN="));
    }

    #[test]
    fn seats_list_includes_current_commander_and_expires_at() {
        let _grant = grant_lock();
        let dir = tmp();
        let _ = mint(&dir, "Claude", SeatRole::Commander, None).unwrap();
        let req = pair_request(&dir, "Grok", Some(7), None).unwrap();
        let listed = list_public(&dir).unwrap();
        assert_eq!(listed["currentCommander"], "Claude");
        assert_eq!(listed["pending"][0]["expiresAt"], req.expires_at);
        assert_eq!(listed["pending"][0]["requestId"], req.request_id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctl_tokens_are_not_seat_tokens() {
        assert!(!is_seat_token(""));
        assert!(!is_seat_token("dev-token"));
        assert!(!is_seat_token("ORBITTY_CONTROL_TOKEN"));
        let t = mint_raw_token().unwrap();
        assert!(is_seat_token(&t));
    }

    fn first_tour_literal(src: &str) -> String {
        let key = "FIRST_TOUR_TEXT: &str = \"";
        let i = src.find(key).expect("FIRST_TOUR_TEXT");
        let rest = &src[i + key.len()..];
        let end = rest.find("\";").expect("FIRST_TOUR_TEXT end");
        rest[..end].replace("\\\n", "")
    }

    #[test]
    fn first_tour_text_matches_orbitty_mcp() {
        let seats = include_str!("seats.rs");
        let mcp = include_str!("../bin/orbitty_mcp.rs");
        assert_eq!(first_tour_literal(seats), first_tour_literal(mcp));
        assert!(FIRST_TOUR_TEXT.contains("Welcome the human into their Mac habitat"));
        assert!(FIRST_TOUR_TEXT.contains("app.status"));
        assert!(FIRST_TOUR_TEXT.contains("windows.list"));
        assert!(FIRST_TOUR_TEXT.contains("state.get"));
        assert!(FIRST_TOUR_TEXT.contains("project.add"));
        assert!(FIRST_TOUR_TEXT.contains("claim.to"));
        assert!(FIRST_TOUR_TEXT.contains("kanban.add"));
        assert!(FIRST_TOUR_TEXT.contains("stars.open"));
        assert!(FIRST_TOUR_TEXT.contains("never mint a dummy tutorial card"));
    }

    #[test]
    fn revoke_evicts_live_grant_and_pair_status_refuses_stale() {
        let _grant = grant_lock();
        let dir = tmp();
        let parent = "/Applications/Claude.app";
        let req = pair_request(&dir, "Claude", Some(99), Some(parent.into())).unwrap();
        let allow = pair_decide(&dir, &req.request_id, "allow_commander").unwrap();
        assert_eq!(allow["paired"], true);
        let seat_id = allow["seat"]["seatId"].as_str().unwrap().to_string();
        let token = allow["token"].as_str().unwrap().to_string();
        let first = pair_status(
            &dir,
            &req.request_id,
            Some(99),
            Some("Claude"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(first["paired"], true);
        assert_eq!(first["token"], token);
        revoke(&dir, &seat_id).unwrap();
        let st = pair_status(
            &dir,
            &req.request_id,
            Some(99),
            Some("Claude"),
            Some(parent),
        )
        .unwrap();
        assert_eq!(st["paired"], false);
        assert_eq!(st["unknown"], true);
        let again = pair_request(&dir, "Claude", Some(99), Some(parent.into())).unwrap();
        assert_ne!(again.request_id, req.request_id);
        let listed = list_public(&dir).unwrap();
        let pending = listed["pending"].as_array().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["requestId"], again.request_id);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
