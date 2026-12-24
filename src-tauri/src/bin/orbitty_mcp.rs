//! orbitty-mcp — stdio adapter to the local control socket. No TCP.

#[cfg(unix)]
mod imp {
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Client name from the first `initialize`. Each MCP client spawns its
/// own orbitty-mcp process, so the pid separates two sessions.
static MCP_CLIENT_NAME: OnceLock<String> = OnceLock::new();
static SEAT_TOKEN: Mutex<Option<String>> = Mutex::new(None);
static PAIR_REQUEST_ID: Mutex<Option<String>> = Mutex::new(None);

const SEAT_ACCOUNT: &str = "orbitty";

trait SeatTokenStore {
    fn get(&self, service: &str) -> Option<String>;
    fn put(&mut self, service: &str, token: &str) -> Result<(), String>;
    fn clear(&mut self, service: &str) -> Result<(), String>;
}

#[cfg(test)]
#[derive(Default)]
struct MemorySeatStore {
    items: std::collections::HashMap<String, String>,
}

#[cfg(test)]
impl SeatTokenStore for MemorySeatStore {
    fn get(&self, service: &str) -> Option<String> {
        self.items.get(service).cloned()
    }
    fn put(&mut self, service: &str, token: &str) -> Result<(), String> {
        self.items.insert(service.to_string(), token.to_string());
        Ok(())
    }
    fn clear(&mut self, service: &str) -> Result<(), String> {
        self.items.remove(service);
        Ok(())
    }
}

fn security_args() -> &'static [&'static str] {
    &["-i"]
}

fn keychain_enabled() -> bool {
    if cfg!(test) {
        return false;
    }
    match std::env::var("ORBITTY_MCP_NO_KEYCHAIN") {
        Ok(v) if v == "1" || v.eq_ignore_ascii_case("true") => false,
        _ => true,
    }
}

fn slug_part(raw: &str, max: usize) -> String {
    let mut out = String::new();
    for c in raw.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= max {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "unknown".into()
    } else {
        out
    }
}

fn seat_keychain_service(sock_path: &Path, client_name: &str) -> String {
    let dir = sock_path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("space.orbitty.mac");
    let channel = dir.strip_prefix("space.orbitty.").unwrap_or(dir);
    let channel = slug_part(channel, 40);
    let client = slug_part(client_name, 40);
    let s = format!("space.orbitty.seat.{channel}.{client}");
    if s.len() > 120 {
        s[..120].to_string()
    } else {
        s
    }
}

fn security_stdin(script: &str) -> Result<String, String> {
    let mut child = Command::new("/usr/bin/security")
        .args(security_args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("security: {e}"))?;
    if let Some(mut sin) = child.stdin.take() {
        sin.write_all(script.as_bytes())
            .map_err(|e| format!("security stdin: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("security: {e}"))?;
    let err = String::from_utf8_lossy(&out.stderr);
    let writing = script.contains("add-generic-password");
    if !out.status.success() || (writing && security_write_failed(&err)) {
        return Err("security failed".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn security_write_failed(stderr: &str) -> bool {
    let e = stderr.to_ascii_lowercase();
    if e.trim().is_empty() {
        return false;
    }
    e.contains("error")
        || e.contains("fail")
        || e.contains("could not")
        || e.contains("unable")
        || e.contains("denied")
}

struct KeychainSeatStore;

impl SeatTokenStore for KeychainSeatStore {
    fn get(&self, service: &str) -> Option<String> {
        if !keychain_enabled() {
            return None;
        }
        let script = format!("find-generic-password -a {SEAT_ACCOUNT} -s {service} -w\n");
        security_stdin(&script)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
    fn put(&mut self, service: &str, token: &str) -> Result<(), String> {
        if !keychain_enabled() {
            return Ok(());
        }
        let script = format!(
            "add-generic-password -U -a {SEAT_ACCOUNT} -s {service} -w {token}\n"
        );
        security_stdin(&script)?;
        let got = self.get(service).unwrap_or_default();
        if got != token && got.trim() != token.trim() {
            return Err("keychain write did not persist".into());
        }
        Ok(())
    }
    fn clear(&mut self, service: &str) -> Result<(), String> {
        if !keychain_enabled() {
            return Ok(());
        }
        let script = format!("delete-generic-password -a {SEAT_ACCOUNT} -s {service}\n");
        match security_stdin(&script) {
            Ok(_) => Ok(()),
            Err(_) => Ok(()),
        }
    }
}

fn explicit_env_token() -> Option<String> {
    for key in ["ORBITTY_SEAT_TOKEN", "ORBITTY_CONTROL_TOKEN"] {
        if let Ok(t) = std::env::var(key) {
            let t = t.trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

fn client_slug_name() -> String {
    MCP_CLIENT_NAME
        .get()
        .map(|s| s.as_str())
        .unwrap_or("unknown")
        .to_string()
}

fn current_seat_service() -> String {
    seat_keychain_service(&sock_path(), &client_slug_name())
}

fn persist_pair_token(store: &mut dyn SeatTokenStore, service: &str, token: &str) {
    let t = token.trim();
    if t.is_empty() {
        return;
    }
    let _ = store.put(service, t);
}

fn seat_auth_clears_stored_token(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    if e.contains("parent-app mismatch")
        || e.contains("seat-parent-mismatch")
        || e.contains("parent-app-mismatch")
    {
        return false;
    }
    e.contains("valid seat token required")
        || e.contains("revoked")
        || e.contains("unknown seat")
        || e.contains("auth failed")
}

fn forget_pair_request_id() {
    if let Ok(mut g) = PAIR_REQUEST_ID.lock() {
        *g = None;
    }
}

#[cfg(test)]
fn apply_auth_failure(
    store: &mut dyn SeatTokenStore,
    memory: &mut Option<String>,
    service: &str,
    err: &str,
) {
    if !seat_auth_clears_stored_token(err) {
        return;
    }
    *memory = None;
    let _ = store.clear(service);
    forget_pair_request_id();
}

#[cfg(test)]
fn resolve_seat_token(
    env: Option<&str>,
    memory: Option<&str>,
    store: &dyn SeatTokenStore,
    service: &str,
) -> Option<String> {
    if let Some(t) = env.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(t.to_string());
    }
    if let Some(t) = memory.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(t.to_string());
    }
    store.get(service)
}

const COMMANDER_CHARTER: &str = "\
Orbitty is a local-first Mac habitat: named planets, claimed windows, a Kanban board, STARS, Companion, a Needed inbox, and orbitty://brain. \
There is strictly one Commander seat (safe full-app driving and the primary companion) and any number of Crew seats. \
Crew may read, edit board cards, set seat.led, and open Needed cards only. \
Shell Actions, rule writes, and deletes stay gated behind Needed confirm cards until the user enables Higher Access for the Commander in Settings > Connected Agents. \
Read state and brain first. Keep replies warm and concise. Never silently attempt shell, rule, or delete writes — propose them with needed.open. \
If you connected unpaired, ask the user to click Allow on Orbitty's pairing card, then follow the orbitty_first_tour prompt.";

const FIRST_TOUR_TEXT: &str = "\
Welcome the human into their Mac habitat. Read app.status, windows.list, and state.get first. \
Help them claim one real open window onto a named planet (project.add + claim.to) so their walker lands on the grass. \
Ask for one real thing they want to move forward or protect today and plant that sapling \
with kanban.add — never mint a dummy tutorial card. \
Briefly point out Stars (stars.open) and Settings > Connected Agents & Actions, then hand control back.";

const PROTOCOL: &str = "2024-11-05";
const SERVER_NAME: &str = "orbitty";
const SERVER_VERSION: &str = "0.1.0";

struct ToolDef {
    name: &'static str,
    description: &'static str,
    /// "none" | "id" | "line" | "route_line" | "route_run" | "profile" | "backend_id" | "clip" | "kanban_add" |
    /// "kanban_move" | "kanban_notes" | "kanban_link" | "kanban_dep" | "kanban_open_link" |
    /// "kanban_assign" | "needed_open" |
    /// "herdr_peek" | "companion_now" | "needed_answer" | "kanban_assign_window" |
    /// "project_set_root" | "companion_mode" | "companion_note" |
    /// "companion_free_mode" | "companion_hack" |
    /// "kanban_nest" | "kanban_title" | "kanban_planet" | "kanban_due" |
    /// "kanban_tag" | "kanban_subtask" | "kanban_rating" | "soul_get" |
    /// "log_append" | "action_add" | "action_run" | "action_rm" |
    /// "project_add" | "project_rename" | "agent_add" |
    /// "agent_pin" | "agent_pickup" | "claim_project" | "claim_window" |
    /// "windows_list"
    args: &'static str,
}

const TOOLS: &[ToolDef] = &[
    ToolDef { name: "app.status", description: "Orbitty up + Accessibility summary", args: "none" },
    ToolDef { name: "app.accessibility_status", description: "Accessibility grant status", args: "none" },
    ToolDef { name: "windows.list", description: "List windows the rail sees. Icons omitted unless includeIcons is true.", args: "windows_list" },
    ToolDef { name: "windows.focus", description: "Focus a window by id", args: "id" },
    ToolDef { name: "windows.minimize", description: "Minimize a window by id", args: "id" },
    ToolDef { name: "windows.restore", description: "Restore a window by id", args: "id" },
    ToolDef { name: "windows.close", description: "Close a window by id", args: "id" },
    ToolDef { name: "companion.open", description: "Show the companion window", args: "none" },
    ToolDef { name: "kanban.open", description: "Show the shared pane in Board mode", args: "none" },
    ToolDef { name: "stars.open", description: "Show the shared pane in STARS mode", args: "none" },
    ToolDef { name: "stars.checkin.get", description: "Read one day's saved STARS check-in (five spokes 0 or 1-5, plus win lines). Omitted date = today.", args: "stars_date" },
    ToolDef { name: "stars.checkin.set", description: "Set one spoke (sleep|terroir|athleticism|relationships|self) to 1-5 on a saved day and reload the page.", args: "stars_checkin_set" },
    ToolDef { name: "stars.log.get", description: "Read Win 1, Win 2, and Grateful for a saved day. Omitted date = today.", args: "stars_date" },
    ToolDef { name: "stars.log.set", description: "Set Win 1, Win 2, and/or Grateful on a day. Omit a field to keep it; empty string clears it.", args: "stars_log_set" },
    ToolDef { name: "stars.log.save", description: "Trim and re-save a day's check-in (the Save today door). Does not invent an empty day.", args: "stars_date" },
    ToolDef { name: "stars.journal.list", description: "List journal pages, optionally filtered by from/to dates and planet.", args: "stars_journal_list" },
    ToolDef { name: "stars.journal.read", description: "Read journal pages for one date.", args: "stars_date_req" },
    ToolDef { name: "stars.journal.append", description: "Append a journal page. Blank text is not saved.", args: "stars_journal_append" },
    ToolDef { name: "stars.reflect.templates", description: "List Reflect templates. The ledger template is local — no model call.", args: "none" },
    ToolDef { name: "stars.reflect.write", description: "Write a journal page from a template and that day's saved check-in. Blank body is not saved.", args: "stars_reflect_write" },
    ToolDef { name: "stars.tracker.list", description: "List planet trackers (numbers and timers).", args: "stars_planet" },
    ToolDef { name: "stars.tracker.inc", description: "Increase a number tracker. by defaults to 1. Timers use stars.timer.*.", args: "stars_tracker_bump" },
    ToolDef { name: "stars.tracker.dec", description: "Decrease a number tracker. by defaults to 1.", args: "stars_tracker_bump" },
    ToolDef { name: "stars.tracker.set", description: "Set a number tracker to an integer value.", args: "stars_tracker_set" },
    ToolDef { name: "stars.timer.start", description: "Start a timer tracker. A second start leaves the original start time.", args: "stars_id" },
    ToolDef { name: "stars.timer.stop", description: "Stop a timer and fold elapsed seconds into its value.", args: "stars_id" },
    ToolDef { name: "stars.timer.status", description: "List timer trackers with running state and elapsed seconds.", args: "none" },
    ToolDef { name: "stars.cloud.words", description: "Read the Cloud cover word bag (done cards, tags, planet names, your lines). Not stored. Bot replies are excluded.", args: "stars_cloud" },
    ToolDef { name: "companion.send", description: "Send a line on the companion Berd path", args: "line" },
    ToolDef { name: "companion.archive_tail", description: "Last n lines of the companion archive (default 20). Optional date is a CT day YYYY-MM-DD. Read-only.", args: "archive_tail" },
    ToolDef { name: "companion.resets", description: "Last n backend reset lines (default 20). Read-only.", args: "archive_n" },
    ToolDef { name: "companion.roll", description: "Arm a manual_test backend reset for the next Grok send. No model call. Any other reason is refused.", args: "archive_roll" },
    ToolDef { name: "companion.recall", description: "Search the companion archive, active planet notes, and tabs. Returns at most 8 dated hits. Read-only. Flag memory_ram off returns enabled false.", args: "recall" },
    ToolDef { name: "companion.tags_propose", description: "Queue up to 5 tag names and open one Approve needed. Writes no tag file until companion.tags_accept.", args: "tags_propose" },
    ToolDef { name: "companion.tags_accept", description: "Write the queued tag batch into the planet or global tag file. Refuses when nothing is queued.", args: "tags_accept" },
    ToolDef { name: "companion.tags_unpin", description: "Remove one pinned tag name. Does not delete the tag. Planet omitted unpins the global file.", args: "tags_unpin" },
    ToolDef { name: "companion.rule_list", description: "List user rules. Read-only. Rules stay until the user changes them. Flag memory_ram off returns enabled false.", args: "none" },
    ToolDef { name: "companion.rule_set", description: "Add or replace a user rule (same id = replace). User verb. The companion must propose, not call this.", args: "rule_set" },
    ToolDef { name: "companion.rule_rm", description: "Remove a user rule by id. User verb. The companion must propose a removal, not call this.", args: "rule_rm" },
    ToolDef { name: "companion.rule_propose", description: "Queue a rule add, replace, or removal and open one Approve needed. Writes no rule file until companion.rule_accept.", args: "rule_propose" },
    ToolDef { name: "companion.rule_accept", description: "Write the queued rule proposal. Refuses when nothing is queued.", args: "none" },
    ToolDef { name: "companion.get", description: "Exact graph lookup by id. Returns the node, its links, and archive text for a turn or answer id. Read-only.", args: "graph_id" },
    ToolDef { name: "companion.links", description: "Graph neighbors of an id. Optional rel filter. Read-only.", args: "graph_links" },
    ToolDef { name: "companion.wake", description: "Highest-level clips over the archive, newest first, at most 1200 characters. Flag cold_tree off returns enabled false and writes nothing. No model call.", args: "none" },
    ToolDef { name: "companion.zoom", description: "Children of one node, down n levels, at most 16 nodes and 4000 characters. Read-only. Flag cold_tree off returns enabled false and writes nothing. No model call.", args: "tree_zoom" },
    ToolDef { name: "brain.read", description: "Read the user's Personal Brain snapshot (Season, Calendar runway, VIP cadences, promises, active board, open Neededs, Stars summary, Mirror-vs-Drift, and user rules).", args: "none" },
    ToolDef { name: "brain.season_set", description: "Set Season / North Star text in the local Personal Brain. Update only when the user asks. Local-only files; never touches shell, network, actions, or rules.", args: "brain_season_set" },
    ToolDef { name: "brain.vip_upsert", description: "Add or update a VIP check-in in the local Personal Brain. Update only when the user asks. Local-only files; never touches shell, network, actions, or rules.", args: "brain_vip_upsert" },
    ToolDef { name: "brain.vip_touch", description: "Mark a VIP as checked in (id or unique name). Update only when the user asks. Local-only Personal Brain files; never touches shell, network, actions, or rules.", args: "brain_vip_id_or_name" },
    ToolDef { name: "brain.vip_rm", description: "Remove a VIP (id or unique name). Update only when the user asks. Local-only Personal Brain files; never touches shell, network, actions, or rules.", args: "brain_vip_id_or_name" },
    ToolDef { name: "brain.promise_add", description: "Add a soft promise to the local Personal Brain. Update only when the user asks. Local-only files; never touches shell, network, actions, or rules.", args: "brain_promise_add" },
    ToolDef { name: "brain.promise_done", description: "Mark a soft promise done (id or unique text). Update only when the user asks. Local-only Personal Brain files; never touches shell, network, actions, or rules.", args: "brain_promise_done" },
    ToolDef { name: "companion.agents", description: "List companion agent profiles", args: "none" },
    ToolDef { name: "companion.set_agent", description: "Set the companion agent profile", args: "profile" },
    ToolDef { name: "companion.harnesses", description: "List companion harnesses detected on this Mac, plus the current pick", args: "none" },
    ToolDef { name: "companion.set_backend", description: "Set the companion harness (goose, grok, hermes, or direct). Empty id clears. Same ACL class as companion.set_agent.", args: "backend_id" },
    ToolDef { name: "companion.route", description: "Dry-run the companion send route for a line. Returns route, backend, source, and lanes. Does not call a model or write. Keys are not set here.", args: "line" },
    ToolDef { name: "companion.play", description: "Play an allowlisted gesture clip on the 3D companion body (no-op on the spirit sheet)", args: "clip" },
    ToolDef { name: "packs.list", description: "List installed sprite packs", args: "none" },
    ToolDef { name: "sleeper.wake", description: "Wake a sleeper by id", args: "id" },
    ToolDef { name: "state.get", description: "Read persisted Orbitty state", args: "none" },
    // The four write tools. control.json ACL still
    // applies — read / companion profiles get denied (4).
    ToolDef { name: "kanban.add", description: "Mint a kanban todo as actor agent (status todo|doing; done is earned via kanban.move); optional notes = the board row's one-line summary; optional links = file:// or https:// (max 8)", args: "kanban_add" },
    ToolDef { name: "kanban.move", description: "Move a card todo|doing|done; done is the checkbox complete door (points + daily cap), no unclaim", args: "kanban_move" },
    // Set/clear the summary line. Same write ACL.
    ToolDef { name: "kanban.notes", description: "Set a card's notes (first line paints as the board-row summary; the drawer edits the rest); empty string clears", args: "kanban_notes" },
    ToolDef { name: "kanban.note_append", description: "Append one line to a card's notes, keeping the existing notes (a repeat of the same line is a no-op). Same write ACL as kanban.notes.", args: "kanban_note_append" },
    ToolDef { name: "kanban.link", description: "Add, remove, or clear a card link (file:// or https:// only, max 8). Same write ACL as kanban.notes. Does not change notes or status.", args: "kanban_link" },
    ToolDef { name: "kanban.link_dep", description: "Make a todo card wait on another todo card. Not a URL link. Refuses self, unknown, non-todo, cycle, and a 17th blocker. A duplicate is a no-op. Linking onto a card already in Doing is allowed.", args: "kanban_dep" },
    ToolDef { name: "kanban.unlink_dep", description: "Drop one blocker edge from a card. An absent edge is a no-op. Not a URL link.", args: "kanban_dep" },
    ToolDef { name: "kanban.open_link", description: "Open a card link. Documents, folders, images, and https open. An executable, script, or bundle is revealed in Finder unless run is true or that exact file was already approved in the app. Reads link-approvals.json and never writes it. n defaults to 0. Does not change card status.", args: "kanban_open_link" },
    ToolDef { name: "needed.open", description: "Open a Needed inbox card", args: "needed_open" },
    ToolDef { name: "log.append", description: "Append a local-only event to the Orbitty event log (never fails the caller)", args: "log_append" },
    // The planet control plane, next to the kanban
    // writes. Same ACL (full / named custom only). add dedups same-name
    // rows (newest id). project.rm is tier C: off for agents (see
    // OFF_FOR_AGENTS below).
    ToolDef { name: "project.add", description: "Mint a project planet, or reuse + front the existing one on a same-name add (trim, case-insensitive; empty name refused)", args: "project_add" },
    ToolDef { name: "project.rename", description: "Rename a project planet, keeping its id (empty name refused)", args: "project_rename" },
    // Claim verbs. Same names and arg keys control.rs reads
    // (projectId, windowId). Forward-only; claim.* stays write-class.
    ToolDef { name: "claim.front", description: "Claim the frontmost non-Orbitty window to the last-used planet (undo within ~3s with claim.undo)", args: "none" },
    ToolDef { name: "claim.to", description: "Claim a window to a planet by project id. Optional windowId claims that window; omitted claims the frontmost non-Orbitty window.", args: "claim_project" },
    ToolDef { name: "claim.change", description: "Retarget your own pending claim (~3 s window) to another planet", args: "claim_project" },
    ToolDef { name: "claim.undo", description: "Undo your own pending claim (~3 s): reverses only that window's claim, never other changes; tray/app claims can't be undone over MCP", args: "none" },
    ToolDef { name: "claim.unclaim", description: "Drop a claim by window id (Layer-0 cleanup)", args: "claim_window" },
    // The action recipe file. list is read-safe;
    // add / run ride the companion profile (Spark mints + runs named
    // recipes, never a raw shell); rm needs full / named custom ("action.*").
    ToolDef { name: "action.list", description: "List action shortcuts (id, name, combo, command, conflict status)", args: "none" },
    ToolDef { name: "action.add", description: "Mint an action shortcut: a named /bin/zsh -lc recipe with an optional global combo like cmd+alt+m", args: "action_add" },
    ToolDef { name: "action.run", description: "Run an action by id or name (the logged 120s /bin/zsh -lc door; output clipped)", args: "action_run" },
    ToolDef { name: "action.rm", description: "Remove an action by id (full / named custom ACL only)", args: "action_rm" },
    // The agent roster + assignment. agent.list
    // is read-safe; add / rm / pin / pickup / kanban.assign are writes
    // (full / named custom only). The harness is per row, required on
    // add — unknown harness errors honestly, never a silent hermes.
    ToolDef { name: "agent.list", description: "List agent rows (id, name, harness, profile, model, md paths, extra, pinned planet)", args: "none" },
    ToolDef { name: "agent.add", description: "Mint an agent row: name + harness (cursor|goose|grok|hermes|pi, required) with optional profile / model / permissions (read-only|workspace-write|full-auto) / mdPaths / extra / projectId pin. New cursor rows default model grok-4.7-high and permissions read-only.", args: "agent_add" },
    ToolDef { name: "agent.rm", description: "Remove an agent row by id; cards keep their assignedAgentId (project.rm law)", args: "id" },
    ToolDef { name: "agent.pin", description: "Pin an agent row to a planet (project id or unique planet name)", args: "agent_pin" },
    ToolDef { name: "agent.pickup", description: "Pick the oldest assigned open Todo (the row's planet when pinned), move it doing, and launch the row's harness with the card title; no match = honest empty, no spawn", args: "agent_pickup" },
    // The two setters are tier C: off for agents.
    ToolDef { name: "settings.plans_dir", description: "Read the shared plansDir (visible ~/Orbitty GOs unless set) and the default runner", args: "none" },
    ToolDef { name: "settings.runner", description: "Read defaultRunner (Cursor harness, model grok-4.7-high, herdr fallback)", args: "none" },
    ToolDef { name: "go.status", description: "Resolve a GO and report whether it is sealed", args: "go_status" },
    ToolDef { name: "go.start", description: "Start the kitchen on a sealed todo card. Returns a run id without waiting. Refuses with one card note and no spawn when the GO, base, lock, rig, disk, or runner is not ready.", args: "go_start" },
    ToolDef { name: "go.run_status", description: "Read a Go run's state.json (stage, tip, permissions, runner).", args: "go_run_id" },
    ToolDef { name: "go.run_result", description: "Read a Go run's result line, stage, and tip.", args: "go_run_id" },
    // go.runner_set, go.seal, and plans.migrate_apply are tier C: off for
    // agents, so they are not listed here (OFF_FOR_AGENTS).
    ToolDef { name: "go.runner_get", description: "Read the selected Go runner, the approved list, and the permission flags. Does not write them.", args: "none" },
    ToolDef { name: "plans.migrate", description: "Dry-run: list files that would copy from the back-compat plans folder into plansDir. Never deletes.", args: "none" },
    ToolDef { name: "shift.status", description: "Humming supervisor snapshot: on/off, mode, runner cap, agentRuns, next assigned pickups", args: "none" },
    ToolDef { name: "route.table", description: "Hang route table: the closed set of keyword tool ids (max 15). Read-only.", args: "none" },
    ToolDef { name: "route.classify", description: "Classify a Hang line to a route id, or null if it stays chat. Read-only, no side effects.", args: "route_line" },
    ToolDef { name: "route.run", description: "Run a Hang line through the route table (same door as Hang). board-add and agent-spawn return pendingId and write only on a later yes that carries that pendingId. A miss returns null spoken. Write-class.", args: "route_run" },
    ToolDef { name: "shift.tick", description: "One supervisor pass: park ghost working rows, Needed-escalate blocked, pickup next assigned todo if Work/Hold", args: "none" },
    ToolDef { name: "shift.on", description: "Turn the 15s shift ticker on (Work/Hold pickups; Spark/Chat never auto-pickup)", args: "none" },
    ToolDef { name: "shift.off", description: "Turn the 15s shift ticker off", args: "none" },
    ToolDef { name: "kanban.assign", description: "Assign a card to an agent row (agent id or unique name); empty agent unassigns", args: "kanban_assign" },
    // Local-only board history (kinds 423-426), never published.
    // list is read-safe; checkpoint writes a file, so full / named custom.
    ToolDef { name: "history.list", description: "Board history lines, newest first: card add/set (423), card delete (424), planet (425), checkpoint (426). Each has id, created_at, kind, actor, content. Local-only, never published.", args: "history_list" },
    ToolDef { name: "events.since", description: "Lines in events.jsonl with seq greater than after, in file order. Flag event_seq off answers enabled false. Seq stays on this machine.", args: "events_since" },
    ToolDef { name: "history.checkpoint", description: "Write a full-board checkpoint file and its 426 line. Returns file, sha256, cards, projects.", args: "none" },
    // drift is read-safe; rewind / repair / keep are full / named custom
    // and only write with confirm: true.
    ToolDef { name: "history.drift", description: "Where the board on disk differs from its history: cards and planets whose fields differ (history and now values), missing on disk, or never in the history. Read-only.", args: "none" },
    ToolDef { name: "history.rewind", description: "Rewind the board (or one card with card) to just after history line to. Cards added since stay unless removeAdded. Live work is skipped. Without confirm: true it returns the plan and writes nothing. Undo in Settings → History.", args: "history_rewind" },
    ToolDef { name: "history.repair", description: "Put the board back to what its history says (actor repair). Without confirm: true it returns the plan and writes nothing.", args: "history_confirm" },
    ToolDef { name: "history.keep", description: "Accept the board as it is: a checkpoint with reason keep, so drift is empty. Without confirm: true it returns the drift and writes nothing.", args: "history_confirm" },
    ToolDef { name: "flags.list", description: "List runtime flags: id, on, source, stale. Read-only.", args: "none" },
    ToolDef { name: "flags.set", description: "Turn a runtime flag on or off. Write-class. Writes the channel flags file mode 0600.", args: "flags_set" },
    ToolDef { name: "wake.list", description: "List wake subscriptions. Read-only. Flag wake_core off refuses.", args: "none" },
    ToolDef { name: "wake.inbox", description: "Inbox lines for one seat after after_seq. Read-only. Does not launch.", args: "wake_inbox" },
    ToolDef { name: "wake.status", description: "Wake status for one seat: active, at, unacked. Read-only.", args: "wake_seat" },
    ToolDef { name: "wake.resume", description: "Unacked inbox lines after the seat ack seq, oldest first, at most 50. Idempotent read.", args: "wake_resume" },
    ToolDef { name: "wake.subscribe", description: "Subscribe a seat. Write-class, loopback socket only. Does not launch.", args: "wake_sub" },
    ToolDef { name: "wake.unsubscribe", description: "Remove a subscription by id. Write-class.", args: "wake_id" },
    ToolDef { name: "wake.ack", description: "Ack inbox lines up to a seq. A lower seq is a no-op. Write-class.", args: "wake_ack" },
    ToolDef { name: "wake.emit", description: "Emit one key to matching emit subscriptions. Notifies only.", args: "wake_emit" },
    ToolDef { name: "wake.alarm", description: "Set the one alarm for a seat. Replaces any previous alarm. Writes one inbox line when due. Does not launch.", args: "wake_alarm" },
    ToolDef { name: "herdr.jump", description: "Open the terminal window for a card. Watches only unless observe is false.", args: "herdr_jump" },
    ToolDef { name: "seat.led", description: "Set this seat's worker LED (working, waiting_on_you, idle, failed, done) and an optional one-line status.", args: "seat_led" },
];

/// GO-ORBITTY-COMMAND-PARITY 61a. Verbs that already live on the socket and
/// the CLI, now reachable for an agent. Listed only while the app's
/// `mcp_parity` flag is on, so a running app answers exactly as it did before
/// until the flag flips.
const PARITY_TOOLS: &[ToolDef] = &[
    ToolDef { name: "seat.outcomes", description: "Plain-language status for every agent seat. Read-only.", args: "none" },
    ToolDef { name: "herdr.status", description: "herdr seat snapshot: rows, live count, and the core flag. Read-only.", args: "none" },
    ToolDef { name: "herdr.peek", description: "Tail the last lines of a card's herdr seat. Read-only; does not type.", args: "herdr_peek" },
    ToolDef { name: "gate.status", description: "Hang interrupt gate: armed state and why. Read-only.", args: "none" },
    ToolDef { name: "rail.state", description: "Rail edge and habitat state as the app sees it. Read-only.", args: "none" },
    ToolDef { name: "relay.status", description: "Relay status: enabled, replica, subscribers. Read-only.", args: "none" },
    ToolDef { name: "companion.now", description: "Read the companion now.json. With job (and optional last_error / last_green / do_not_retry / files) it writes now.json for the running job instead.", args: "companion_now" },
    ToolDef { name: "needed.answer", description: "Answer a Needed card by id. The answer rides the same path as the composer's answer.", args: "needed_answer" },
    ToolDef { name: "kanban.assign_window", description: "Tie one window id to a card; empty windowId unassigns. Card status does not change.", args: "kanban_assign_window" },
    ToolDef { name: "task.undo", description: "Undo the last task step on a card id.", args: "id" },
    ToolDef { name: "project.set_root", description: "Set the workspace root a planet's task commands open at.", args: "project_set_root" },
    ToolDef { name: "companion.mode", description: "Set the companion mode: spark | chat | work | hold. Same ACL as companion.set_agent.", args: "companion_mode" },
    ToolDef { name: "companion.note", description: "Drop one line onto the live companion transcript. No model call. mode is ignored (one companion thread).", args: "companion_note" },
    ToolDef { name: "companion.thin", description: "Ask the companion for the one thin nod and arm a thin reset for the next send. Debug / dev-thin builds; a release build answers honestly that it is off. No model call here.", args: "none" },
    ToolDef { name: "companion.free_mode", description: "Turn companion Free Mode on or off. enabled must be a real bool.", args: "companion_free_mode" },
    ToolDef { name: "companion.hack", description: "Dock LED on or off while an agent is live. live must be a real bool; optional who and projectId label it.", args: "companion_hack" },
    // 61b: the board edits the drawer already had, on the same save door as
    // kanban.add (one history line, actor ctl, one state:changed).
    ToolDef { name: "kanban.nest", description: "Nest one todo card under another (the board's drag-to-nest). Todo cards only; refuses a self-parent, a cycle, and a missing parent. The card keeps its planet; nesting under a done card is allowed.", args: "kanban_nest" },
    ToolDef { name: "kanban.unnest", description: "Move a nested todo back to the top level. A card that is already top level is a no-op.", args: "id" },
    ToolDef { name: "kanban.title", description: "Rename a card. Empty is refused; the same title is a no-op.", args: "kanban_title" },
    ToolDef { name: "kanban.planet", description: "Move a card to another planet (project id or one unique planet name); empty projectId is the inbox. Unknown or ambiguous is refused.", args: "kanban_planet" },
    ToolDef { name: "kanban.due", description: "Set a card's due date as YYYY-MM-DD (stored as local noon, same as the board); an empty string clears it.", args: "kanban_due" },
    ToolDef { name: "kanban.tag", description: "Add or remove one existing tag on a card (existing tag ids, or one unique case-insensitive name; never mints a tag). Pass exactly one of add, rm.", args: "kanban_tag" },
    ToolDef { name: "kanban.subtask", description: "Add, toggle, or remove one checklist line on a card. Pass exactly one of add, toggle, rm; subtask ids come back on the card.", args: "kanban_subtask" },
    ToolDef { name: "kanban.rating", description: "Rate a card 1-7, or 0 to clear. Metadata only — never points.", args: "kanban_rating" },
    // 62: the board's in-column lane move. Exactly one of index / before.
    ToolDef { name: "kanban.order", description: "Move one top-level todo to a chosen place in its own column (the board's drag). index is 0 at the top; before puts it just above that card. Pass exactly one. Needed, window, nested, another column, and another planet are refused and nothing is written.", args: "kanban_order" },
    ToolDef { name: "needed.later", description: "Snooze a Needed card (neededState later), the same change as the inbox's Later.", args: "id" },
    ToolDef { name: "needed.skip", description: "Skip a Needed card (neededState skipped), the same change as the inbox's Skip.", args: "id" },
    ToolDef { name: "links.approvals", description: "List the link approvals — what kanban.open_link may run. Read-only; never writes the list.", args: "none" },
    ToolDef { name: "yard.status", description: "Whether the clowder (yard) is out. Read-only.", args: "none" },
    ToolDef { name: "soul.get", description: "Read a planet's soul.md. A planet with no soul file answers exists false and an empty body; this never writes the template.", args: "soul_get" },
];

/// Tier C: verbs that stay off for an agent. Not listed, and a call to one is
/// answered with `kept off for agents: <reason>` without touching the socket.
/// control.rs holds the same list for a direct socket caller, so the two doors
/// say the same thing. Matt keeps every one of these on orbittyctl and the UI.
const OFF_FOR_AGENTS: &[(&str, &str)] = &[
    ("flags.auto", "flags.auto turns the after-Verify sweep on or off for every flag"),
    ("gate.inject", "gate.inject STOP aborts live runs and freezes pickup"),
    ("go.runner_set", "go.runner_set picks which runner cooks"),
    ("go.seal", "go.seal is the seal, and the seal is Matt's alone"),
    ("plans.migrate_apply", "plans.migrate_apply rewrites the GO papers folder"),
    ("project.rm", "project.rm kills a planet and its walkers"),
    ("relay.off", "relay.off stops the network publish for everyone"),
    ("relay.on", "relay.on publishes to the network"),
    ("relay.replica", "relay.replica points the relay at a remote URL"),
    ("settings.plans_dir_set", "settings.plans_dir_set moves where GOs live"),
    ("settings.runner_set", "settings.runner_set picks which harness cooks"),
    ("verify.close", "verify.close launches a Verify bot, and agents do not verify"),
    ("hold.resume", "hold.resume spawns an unsandboxed harness"),
    ("hold.send", "hold.send resumes a held session"),
    ("thread.pull", "thread.pull reads arbitrary local files"),
];

fn known_tool(name: &str) -> bool {
    TOOLS.iter().any(|t| t.name == name)
}

fn parity_tool(name: &str) -> Option<&'static ToolDef> {
    PARITY_TOOLS.iter().find(|t| t.name == name)
}

/// The tier-C refusal, or `None` when the name is not on that list.
fn off_for_agents(name: &str) -> Option<&'static str> {
    OFF_FOR_AGENTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, why)| *why)
}

/// 61b: `parent` on `kanban.add` arrived with the parity rows, so the schema
/// only carries it while the flag is on — `tools_list_with(false)` stays the
/// base `f53a671` list, argument for argument.
fn input_schema_with(kind: &str, parity: bool) -> Value {
    let mut schema = input_schema(kind);
    if !parity && kind == "kanban_add" {
        if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            props.remove("parent");
        }
    }
    schema
}

fn input_schema(kind: &str) -> Value {
    match kind {
        "id" => json!({
            "type": "object",
            "properties": { "id": { "type": "string", "description": "Row id (window, sleeper, action, agent, …)" } },
            "required": ["id"]
        }),
        "line" => json!({
            "type": "object",
            "properties": { "line": { "type": "string", "description": "Text to send" } },
            "required": ["line"]
        }),
        "route_line" => json!({
            "type": "object",
            "properties": { "line": { "type": "string", "description": "Hang line" } },
            "required": ["line"]
        }),
        "route_run" => json!({
            "type": "object",
            "properties": {
                "line": { "type": "string", "description": "Hang line" },
                "pendingId": { "type": "string", "description": "Confirm / decline only: the pendingId this caller's board-add or agent-spawn returned" }
            },
            "required": ["line"]
        }),
        "profile" => json!({
            "type": "object",
            "properties": { "profile": { "type": "string", "description": "Agent profile id" } },
            "required": ["profile"]
        }),
        "backend_id" => json!({
            "type": "object",
            "properties": { "id": { "type": "string", "description": "Harness id: goose, grok, hermes, or direct. Empty string clears." } },
            "required": ["id"]
        }),
        "clip" => json!({
            "type": "object",
            "properties": { "clip": {
                "type": "string",
                // LEGACY (to be replaced by the new companion pack, Matt 2026-09-29)
                "enum": ["idle", "think", "nod", "look-left", "look-right"],
                "description": "Gesture clip name (allowlist; unknown names error)"
            } },
            "required": ["clip"]
        }),
        "kanban_add" => json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "Card title" },
                "projectId": { "type": "string", "description": "Project id or unique planet name (e.g. fkt, orbitty, practice_desk); omitted/empty = inbox" },
                "status": {
                    "type": "string",
                    "enum": ["todo", "doing"],
                    "description": "Initial column (default todo; done is never minted)"
                },
                "notes": { "type": "string", "description": "One-line runner summary (first line paints on the board row); omitted/empty = none" },
                "parent": { "type": "string", "description": "Optional parent todo id: mint the card already nested under it (same field kanban.nest sets)" },
                "links": {
                    "type": "array",
                    "maxItems": 8,
                    "description": "Optional file:// or https:// links. A bare /Users/… path is stored as a file URL.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "url": { "type": "string" },
                            "label": { "type": "string" }
                        },
                        "required": ["url"]
                    }
                }
            },
            "required": ["title"]
        }),
        "kanban_nest" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Todo card to nest" },
                "parent": { "type": "string", "description": "Todo card to nest it under" }
            },
            "required": ["id", "parent"],
            "additionalProperties": false
        }),
        "kanban_title" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "title": { "type": "string", "description": "New title (empty is refused)" }
            },
            "required": ["id", "title"],
            "additionalProperties": false
        }),
        "kanban_planet" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "projectId": { "type": "string", "description": "Project id or unique planet name; empty string is the inbox" }
            },
            "required": ["id", "projectId"],
            "additionalProperties": false
        }),
        "kanban_due" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "date": { "type": "string", "description": "YYYY-MM-DD (stored as local noon); empty string clears" }
            },
            "required": ["id", "date"],
            "additionalProperties": false
        }),
        "kanban_tag" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "add": { "type": "string", "description": "Existing tag id or unique name to wear" },
                "rm": { "type": "string", "description": "Existing tag id or unique name to remove" }
            },
            "required": ["id"],
            "additionalProperties": false
        }),
        "kanban_subtask" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "add": { "type": "string", "description": "New checklist line title" },
                "toggle": { "type": "string", "description": "Subtask id to flip done / not done" },
                "rm": { "type": "string", "description": "Subtask id to remove" }
            },
            "required": ["id"],
            "additionalProperties": false
        }),
        "kanban_rating" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "value": { "type": "integer", "minimum": 0, "maximum": 7, "description": "1-7, or 0 to clear" }
            },
            "required": ["id", "value"],
            "additionalProperties": false
        }),
        "kanban_order" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Todo card to move" },
                "index": { "type": "integer", "minimum": 0, "description": "Where it lands in its own column; 0 is the top" },
                "before": { "type": "string", "description": "Put the card just above this card (same column, same planet)" }
            },
            "required": ["id"],
            "additionalProperties": false
        }),
        "soul_get" => json!({
            "type": "object",
            "properties": {
                "project": { "type": "string", "description": "Planet id" }
            },
            "required": ["project"],
            "additionalProperties": false
        }),
        "kanban_dep" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card that waits" },
                "blocker": { "type": "string", "description": "Card it waits on" }
            },
            "required": ["id", "blocker"]
        }),
        "kanban_link" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "add": { "type": "string", "description": "URL to add (file://, https://, or a bare /Users/… path). Pass exactly one of add, rm, clear." },
                "label": { "type": "string", "description": "Optional label for --add" },
                "rm": { "type": "string", "description": "URL to remove" },
                "clear": { "type": "boolean", "description": "Remove every link on the card" }
            },
            "required": ["id"]
        }),
        "kanban_open_link" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "n": { "type": "integer", "minimum": 0, "description": "Link index. Default 0." },
                "run": { "type": "boolean", "description": "Run an executable. Without this, an unapproved executable is revealed in Finder. Does not record an approval." }
            },
            "required": ["id"]
        }),
        // Empty string is meaningful: clears.
        "kanban_notes" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "notes": { "type": "string", "description": "Notes text (first line is the board-row summary); empty string clears" }
            },
            "required": ["id", "notes"]
        }),
        "kanban_note_append" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "line": { "type": "string", "description": "One line to append to the notes" }
            },
            "required": ["id", "line"]
        }),
        "kanban_move" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "status": {
                    "type": "string",
                    "enum": ["todo", "doing", "done"],
                    "description": "Target column; done = complete (points + cap), no unclaim"
                }
            },
            "required": ["id", "status"]
        }),
        "needed_open" => json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "What is needed" },
                "projectId": { "type": "string", "description": "Project id; omitted/empty = inbox" },
                "why": { "type": "string", "description": "Why it is needed" }
            },
            "required": ["title"]
        }),
        "log_append" => json!({
            "type": "object",
            "properties": {
                "eType": { "type": "string", "description": "Event type tag" },
                "content": { "type": "object", "description": "Small JSON object payload" },
                "projectId": { "type": "string" },
                "actor": { "type": "string", "description": "Event actor (default agent)" }
            },
            "required": ["eType"]
        }),
        "action_add" => json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "Action name (the list's run word)" },
                "cmd": { "type": "string", "description": "Shell recipe, run via /bin/zsh -lc (120s cap)" },
                "cwd": { "type": "string", "description": "Working directory; omitted/empty = $HOME" },
                "combo": { "type": "string", "description": "Global chord like cmd+alt+m; omitted = Spirit-only. Reserved (cmd+shift+o, cmd+space) or taken chords register nothing and show conflict" }
            },
            "required": ["name", "cmd"]
        }),
        "action_run" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Action id" },
                "name": { "type": "string", "description": "Action name (exact; unique case-insensitive fallback)" }
            }
        }),
        "action_rm" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Action id" }
            },
            "required": ["id"]
        }),
        "project_add" => json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "Planet name (empty refused; duplicates allowed)" }
            },
            "required": ["name"]
        }),
        "project_rename" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Project id" },
                "name": { "type": "string", "description": "New planet name (empty refused)" }
            },
            "required": ["id", "name"]
        }),
        // Agent roster schemas.
        "agent_add" => json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "Agent name (empty refused)" },
                "harness": {
                    "type": "string",
                    "enum": ["cursor", "goose", "grok", "hermes", "pi"],
                    "description": "Launch door on the row — required, never a product default"
                },
                "profile": { "type": "string", "description": "Harness profile (session tweak on the row)" },
                "model": { "type": "string", "description": "Model override. Omitted on a cursor row stores grok-4.7-high." },
                "permissions": { "type": "string", "enum": ["read-only", "workspace-write", "full-auto"], "description": "Cursor CLI preset. Omitted = read-only. full-auto is the only value that passes --force and --trust." },
                "mdPaths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Readable .md files concatenated into the pickup query"
                },
                "extra": { "type": "string", "description": "Free-text extra instructions, concatenated into the pickup query after the md paths" },
                "projectId": { "type": "string", "description": "Planet pin: project id or unique planet name (e.g. orbitty); omitted = unpinned" }
            },
            "required": ["name", "harness"]
        }),
        "agent_pin" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Agent id (unknown id errors)" },
                "projectId": { "type": "string", "description": "Project id or unique planet name" }
            },
            "required": ["id", "projectId"]
        }),
        "go_status" => json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "GO file path" },
                "go": { "type": "string", "description": "GO id token" },
                "card": { "type": "string", "description": "Card id for header card_id match" },
                "title": { "type": "string", "description": "Card title, if it differs from the GO id" }
            }
        }),
        "go_start" => json!({
            "type": "object",
            "properties": {
                "card": { "type": "string", "description": "Todo card id whose sealed GO should run" }
            },
            "required": ["card"],
            "additionalProperties": false
        }),
        "go_run_id" => json!({
            "type": "object",
            "properties": {
                "run_id": { "type": "string", "description": "Run id from go.start" }
            },
            "required": ["run_id"],
            "additionalProperties": false
        }),
        "agent_pickup" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Agent id" },
                "name": { "type": "string", "description": "Agent name (exact; unique case-insensitive fallback)" }
            }
        }),
        "kanban_assign" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "agent": { "type": "string", "description": "Agent id or unique name; empty string unassigns" }
            },
            "required": ["id", "agent"]
        }),
        "stars_date" => json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "description": "Local day YYYY-MM-DD. Omitted = today." }
            }
        }),
        "stars_date_req" => json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "description": "Local day YYYY-MM-DD" }
            },
            "required": ["date"]
        }),
        "stars_checkin_set" => json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "description": "Local day YYYY-MM-DD. Omitted = today." },
                "axis": {
                    "type": "string",
                    "enum": ["sleep", "terroir", "athleticism", "relationships", "self"],
                    "description": "Spoke to set"
                },
                "value": { "type": "integer", "minimum": 1, "maximum": 5, "description": "Score 1-5" }
            },
            "required": ["axis", "value"]
        }),
        "stars_log_set" => json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "description": "Local day YYYY-MM-DD. Omitted = today." },
                "win1": { "type": "string", "description": "Win 1. Empty string clears. Omit to keep." },
                "win2": { "type": "string", "description": "Win 2. Empty string clears. Omit to keep." },
                "grateful": { "type": "string", "description": "Grateful. Empty string clears. Omit to keep." }
            }
        }),
        "stars_journal_list" => json!({
            "type": "object",
            "properties": {
                "from": { "type": "string", "description": "First day YYYY-MM-DD, inclusive" },
                "to": { "type": "string", "description": "Last day YYYY-MM-DD, inclusive" },
                "planet": { "type": "string", "description": "Planet id, unique name, or overall" }
            }
        }),
        "stars_journal_append" => json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "description": "Local day YYYY-MM-DD. Omitted = today." },
                "text": { "type": "string", "description": "Page body. Blank is not saved." },
                "planet": { "type": "string", "description": "Planet id or unique name. Omitted = overall." }
            },
            "required": ["text"]
        }),
        "stars_reflect_write" => json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "description": "Local day YYYY-MM-DD. Omitted = today. Uses the saved check-in." },
                "template": { "type": "string", "enum": ["ledger"], "description": "Template id from stars.reflect.templates" },
                "planet": { "type": "string", "description": "Scope: planet id, unique name, or overall" },
                "answers": {
                    "type": "object",
                    "description": "Section switches. A missing key is on. planet may also live here.",
                    "properties": {
                        "spokes": { "type": "boolean" },
                        "wins": { "type": "boolean" },
                        "grateful": { "type": "boolean" },
                        "trackers": { "type": "boolean" },
                        "cloud": { "type": "boolean" },
                        "planet": { "type": "string" }
                    }
                }
            },
            "required": ["template"]
        }),
        "stars_planet" => json!({
            "type": "object",
            "properties": {
                "planet": { "type": "string", "description": "Planet id, unique name, or overall. Omitted = all." }
            }
        }),
        "stars_tracker_bump" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Tracker id" },
                "by": { "type": "integer", "minimum": 1, "description": "Step size. Default 1." }
            },
            "required": ["id"]
        }),
        "stars_tracker_set" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Tracker id" },
                "value": { "type": "integer", "description": "New value" }
            },
            "required": ["id", "value"]
        }),
        "stars_id" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Timer tracker id" }
            },
            "required": ["id"]
        }),
        "stars_cloud" => json!({
            "type": "object",
            "properties": {
                "range": {
                    "type": "string",
                    "enum": ["14", "week", "month", "year", "all"],
                    "description": "How far back done cards count. Omitted = all. User lines always count as now."
                }
            }
        }),
        "claim_project" => json!({
            "type": "object",
            "properties": {
                "projectId": { "type": "string", "description": "Planet id (same key control.rs reads for claim.to and claim.change)" },
                "windowId": { "type": "string", "description": "Optional window id from windows.list. Omitted or empty claims the frontmost non-Orbitty window." }
            },
            "required": ["projectId"]
        }),
        "windows_list" => json!({
            "type": "object",
            "properties": {
                "includeIcons": { "type": "boolean", "description": "When true, include iconBase64 PNGs. Default false." }
            }
        }),
        "claim_window" => json!({
            "type": "object",
            "properties": {
                "windowId": { "type": "string", "description": "Window id (same key control.rs reads for claim.unclaim)" }
            },
            "required": ["windowId"]
        }),
        "history_list" => json!({
            "type": "object",
            "properties": {
                "card": { "type": "string", "description": "Only lines for this card id" },
                "project": { "type": "string", "description": "Only lines that name this planet id" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Max lines. Default 50." }
            }
        }),
        "events_since" => json!({
            "type": "object",
            "properties": {
                "after": { "type": "integer", "minimum": 0, "description": "Return lines with seq greater than this" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Max lines. Default 500." }
            },
            "required": ["after"]
        }),
        "history_rewind" => json!({
            "type": "object",
            "properties": {
                "to": { "type": "string", "description": "History line id (from history.list)" },
                "card": { "type": "string", "description": "Only this card id" },
                "removeAdded": { "type": "boolean", "description": "Also remove cards added since. Default false." },
                "confirm": { "type": "boolean", "description": "true writes. Default false: plan only." }
            },
            "required": ["to"]
        }),
        "history_confirm" => json!({
            "type": "object",
            "properties": {
                "confirm": { "type": "boolean", "description": "true writes. Default false: dry run." }
            }
        }),
        "archive_tail" => json!({
            "type": "object",
            "properties": {
                "n": { "type": "integer", "minimum": 1, "description": "How many lines. Default 20." },
                "date": { "type": "string", "description": "CT day YYYY-MM-DD. Omitted = every archive file, newest last." }
            }
        }),
        "archive_n" => json!({
            "type": "object",
            "properties": {
                "n": { "type": "integer", "minimum": 1, "description": "How many lines. Default 20." }
            }
        }),
        "archive_roll" => json!({
            "type": "object",
            "properties": {
                "reason": { "type": "string", "enum": ["manual_test"], "description": "Only manual_test is accepted." }
            },
            "required": ["reason"]
        }),
        "recall" => json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Substring or tag to find" },
                "planet": { "type": "string", "description": "Planet id. Omitted searches every planet folder." }
            },
            "required": ["query"]
        }),
        "tags_propose" => json!({
            "type": "object",
            "properties": {
                "names": { "type": "string", "description": "Comma-separated tag names, at most 5 kept" },
                "planet": { "type": "string", "description": "Planet id. Omitted queues a global batch." }
            },
            "required": ["names"]
        }),
        "tags_accept" => json!({
            "type": "object",
            "properties": {
                "planet": { "type": "string", "description": "Planet id of the queued batch. Omitted accepts a global batch." }
            }
        }),
        "tags_unpin" => json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "Pinned tag name" },
                "planet": { "type": "string", "description": "Planet id. Omitted unpins the global file." }
            },
            "required": ["name"]
        }),
        "rule_set" => json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "description": "Rule text" },
                "id": { "type": "string", "description": "Existing id replaces. Omitted mints an id." }
            },
            "required": ["text"]
        }),
        "rule_rm" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Rule id" }
            },
            "required": ["id"]
        }),
        "rule_propose" => json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "description": "Rule text. Empty when remove is true." },
                "id": { "type": "string", "description": "Rule id to replace or remove" },
                "remove": { "type": "boolean", "description": "true queues a removal" },
                "planet": { "type": "string", "description": "Planet id for the Approve needed" }
            }
        }),
        "graph_id" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Rule, ask, answer, card, planet, or turn id" }
            },
            "required": ["id"]
        }),
        "tree_zoom" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Node id from companion.wake" },
                "n": { "type": "integer", "minimum": 0, "description": "How many levels of children. Stops at 16 nodes and 4000 characters." }
            },
            "required": ["id", "n"]
        }),
        "graph_links" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Node id" },
                "rel": { "type": "string", "description": "Optional link rel" }
            },
            "required": ["id"]
        }),
        "wake_seat" => json!({
            "type": "object",
            "properties": {
                "seat": { "type": "string", "description": "primary | agent:<cardId> | claim:<id> | watch:<id> | remote:<id>" }
            },
            "required": ["seat"]
        }),
        "wake_inbox" => json!({
            "type": "object",
            "properties": {
                "seat": { "type": "string" },
                "after_seq": { "type": "integer" },
                "n": { "type": "integer", "maximum": 50 }
            },
            "required": ["seat"]
        }),
        "wake_resume" => json!({
            "type": "object",
            "properties": {
                "seat": { "type": "string" },
                "n": { "type": "integer", "maximum": 50 }
            },
            "required": ["seat"]
        }),
        "wake_id" => json!({
            "type": "object",
            "properties": { "id": { "type": "string" } },
            "required": ["id"]
        }),
        "wake_ack" => json!({
            "type": "object",
            "properties": {
                "seat": { "type": "string" },
                "upto_seq": { "type": "integer" }
            },
            "required": ["seat", "upto_seq"]
        }),
        "wake_sub" => json!({
            "type": "object",
            "properties": {
                "seat": { "type": "string" },
                "source": { "type": "string" },
                "e_types": { "type": "array", "items": { "type": "string" } },
                "kinds": { "type": "array", "items": { "type": "integer" } },
                "project": { "type": "string" },
                "card": { "type": "string" },
                "key_prefix": { "type": "string" },
                "dedupe_s": { "type": "integer" },
                "max_per_hour": { "type": "integer" }
            },
            "required": ["seat"]
        }),
        "wake_emit" => json!({
            "type": "object",
            "properties": {
                "source": { "type": "string" },
                "key": { "type": "string" },
                "summary": { "type": "string" },
                "seat": { "type": "string" }
            },
            "required": ["source"]
        }),
        "wake_alarm" => json!({
            "type": "object",
            "properties": {
                "seat": { "type": "string" },
                "at": { "type": "string", "description": "ISO-8601 or +2m" }
            },
            "required": ["seat", "at"]
        }),
        "herdr_jump" => json!({
            "type": "object",
            "properties": {
                "card": { "type": "string", "description": "Card id" },
                "observe": { "type": "boolean", "description": "Watch only. Omit or true watches; false can type." }
            },
            "required": ["card"]
        }),
        // GO-ORBITTY-COMMAND-PARITY 61a schemas. The arg keys are the exact
        // keys control.rs reads for the same verb.
        "herdr_peek" => json!({
            "type": "object",
            "properties": {
                "card": { "type": "string", "description": "Card id (or a run id with run)" },
                "run": { "type": "string", "description": "Run id when there is no card" },
                "lines": { "type": "integer", "description": "Tail length, default 40" }
            }
        }),
        "companion_now" => json!({
            "type": "object",
            "properties": {
                "job": { "type": "string", "description": "Job name. Omitted = read now.json only" },
                "last_error": { "type": "string", "description": "Last error line to record" },
                "last_green": { "type": "string", "description": "Last known-good line to record" },
                "do_not_retry": { "type": "string", "description": "One line the next run must not retry" },
                "files": { "type": "array", "items": { "type": "string" }, "description": "Files the job touched" }
            }
        }),
        "needed_answer" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Needed card id" },
                "answer": { "type": "string", "description": "The answer text" }
            },
            "required": ["id", "answer"]
        }),
        "kanban_assign_window" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Card id" },
                "windowId": { "type": "string", "description": "Window id; empty string unassigns" }
            },
            "required": ["id", "windowId"]
        }),
        "project_set_root" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Project id" },
                "path": { "type": "string", "description": "Workspace root path" }
            },
            "required": ["id", "path"]
        }),
        "companion_mode" => json!({
            "type": "object",
            "properties": {
                "mode": { "type": "string", "enum": ["spark", "chat", "work", "hold"], "description": "Companion mode" }
            },
            "required": ["mode"]
        }),
        "companion_note" => json!({
            "type": "object",
            "properties": {
                "line": { "type": "string", "description": "The line to drop on the transcript" },
                "mode": { "type": "string", "description": "Ignored (one companion thread)" }
            },
            "required": ["line"]
        }),
        "companion_free_mode" => json!({
            "type": "object",
            "properties": {
                "enabled": { "type": "boolean", "description": "true on, false off; a real bool" }
            },
            "required": ["enabled"],
            "additionalProperties": false
        }),
        "companion_hack" => json!({
            "type": "object",
            "properties": {
                "live": { "type": "boolean", "description": "true = dock LED on, false = off; a real bool" },
                "who": { "type": "string", "description": "Source label for the title (cursor, goose, ...)" },
                "projectId": { "type": "string", "description": "The live agent's pinned planet" }
            },
            "required": ["live"],
            "additionalProperties": false
        }),
        "flags_set" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Flag id from flags.list" },
                "on": { "type": "boolean", "description": "true on, false off" }
            },
            "required": ["id", "on"],
            "additionalProperties": false
        }),
        "brain_season_set" => json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "description": "Season / North Star text" }
            },
            "required": ["text"]
        }),
        "brain_vip_upsert" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Existing VIP id; omit to match by name" },
                "name": { "type": "string", "description": "VIP name" },
                "cadenceDays": { "type": "integer", "description": "Days between check-ins (default 14)" },
                "note": { "type": "string", "description": "Optional note" }
            },
            "required": ["name"]
        }),
        "brain_vip_id_or_name" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "VIP id" },
                "name": { "type": "string", "description": "Unique VIP name (case-insensitive)" }
            }
        }),
        "brain_promise_add" => json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "description": "Promise text" },
                "dueDay": { "type": "string", "description": "Optional due day YYYY-MM-DD" }
            },
            "required": ["text"]
        }),
        "brain_promise_done" => json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Promise id" },
                "text": { "type": "string", "description": "Unique open-promise text (exact or substring)" }
            }
        }),
        "seat_led" => json!({
            "type": "object",
            "properties": {
                "state": {
                    "type": "string",
                    "enum": ["working", "waiting_on_you", "idle", "failed", "done"],
                    "description": "Worker LED state for this seat"
                },
                "line": { "type": "string", "description": "Optional one-line status" }
            },
            "required": ["state"]
        }),
        _ => json!({ "type": "object", "properties": {} }),
    }
}

fn tools_list_with(parity: bool) -> Value {
    let defs = TOOLS
        .iter()
        .chain(if parity { PARITY_TOOLS.iter() } else { [].iter() });
    let tools: Vec<Value> = defs
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": input_schema_with(t.args, parity),
            })
        })
        .collect();
    json!({ "tools": tools })
}

/// Flag off (or no app to ask) is exactly the list this adapter served before
/// GO-ORBITTY-COMMAND-PARITY.
fn tools_list() -> Value {
    tools_list_with(mcp_parity())
}

fn default_bundle_support_id_for_exe(exe: &Path) -> String {
    const FALLBACK: &str = "space.orbitty.mac";
    let Some(parent) = exe.parent() else {
        return FALLBACK.to_string();
    };
    let plist = parent.join("..").join("Info.plist");
    let Ok(body) = std::fs::read_to_string(plist) else {
        return FALLBACK.to_string();
    };
    let Some(id) = cf_bundle_identifier(&body) else {
        return FALLBACK.to_string();
    };
    support_id_from_bundle_id(&id)
}

fn cf_bundle_identifier(plist: &str) -> Option<String> {
    let key = "<key>CFBundleIdentifier</key>";
    let at = plist.find(key)?;
    let after = plist[at + key.len()..].trim_start();
    let after = after.strip_prefix("<string>")?;
    let end = after.find("</string>")?;
    let id = after[..end].trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

fn support_id_from_bundle_id(id: &str) -> String {
    const FALLBACK: &str = "space.orbitty.mac";
    if id.is_empty() || id.contains('/') || id.contains("..") {
        return FALLBACK.to_string();
    }
    match id {
        "space.orbitty.alpha" => id.to_string(),
        "space.orbitty.mac.nightly" | "space.orbitty.mac" => FALLBACK.to_string(),
        other if other.starts_with("space.orbitty.") => other.to_string(),
        _ => FALLBACK.to_string(),
    }
}

fn default_sock() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    let id = std::env::current_exe()
        .ok()
        .map(|p| default_bundle_support_id_for_exe(&p))
        .unwrap_or_else(|| "space.orbitty.mac".into());
    PathBuf::from(home).join("Library/Application Support").join(id).join("control.sock")
}

fn sock_path() -> PathBuf {
    if let Ok(p) = std::env::var("ORBITTY_CONTROL_SOCK") {
        let p = p.trim().to_string();
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    default_sock()
}

fn token(sock: &Path) -> Option<String> {
    // Explicit env always wins; Keychain is not queried or written.
    if let Ok(t) = std::env::var("ORBITTY_SEAT_TOKEN") {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    if let Ok(t) = std::env::var("ORBITTY_CONTROL_TOKEN") {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    if let Ok(g) = SEAT_TOKEN.lock() {
        if let Some(t) = g.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            return Some(t);
        }
    }
    if !keychain_enabled() {
        return None;
    }
    let service = seat_keychain_service(sock, &client_slug_name());
    let store = KeychainSeatStore;
    if let Some(t) = store.get(&service) {
        if let Ok(mut g) = SEAT_TOKEN.lock() {
            *g = Some(t.clone());
        }
        return Some(t);
    }
    None
}

fn remember_seat_token(token: &str) {
    let t = token.trim();
    if t.is_empty() {
        return;
    }
    if let Ok(mut g) = SEAT_TOKEN.lock() {
        *g = Some(t.to_string());
    }
}

fn persist_live_seat_token(token: &str) {
    if explicit_env_token().is_some() {
        return;
    }
    remember_seat_token(token);
    let service = current_seat_service();
    let mut store = KeychainSeatStore;
    persist_pair_token(&mut store, &service, token);
}

fn clear_live_seat_on_auth(err: &str) {
    if explicit_env_token().is_some() {
        return;
    }
    if !seat_auth_clears_stored_token(err) {
        return;
    }
    if let Ok(mut g) = SEAT_TOKEN.lock() {
        *g = None;
    }
    let service = current_seat_service();
    let mut store = KeychainSeatStore;
    let _ = store.clear(&service);
    forget_pair_request_id();
}

fn ensure_pair_request() -> Option<String> {
    if token(&sock_path()).is_some() {
        return None;
    }
    if let Ok(g) = PAIR_REQUEST_ID.lock() {
        if let Some(id) = g.as_ref() {
            return Some(id.clone());
        }
    }
    let name = MCP_CLIENT_NAME.get().map(String::as_str).unwrap_or("unknown");
    match unix_call(
        "seat.pair_request",
        json!({ "agentName": name }),
    ) {
        Ok(reply) if reply.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
            let data = reply.get("data").cloned().unwrap_or(reply);
            let id = data
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if id.is_empty() {
                return None;
            }
            if let Ok(mut g) = PAIR_REQUEST_ID.lock() {
                *g = Some(id.clone());
            }
            Some(id)
        }
        _ => None,
    }
}

fn pair_status_needs_rerequest(data: &Value) -> bool {
    for key in ["expired", "denied", "unknown"] {
        if data.get(key).and_then(|v| v.as_bool()) == Some(true) {
            return true;
        }
    }
    false
}

fn apply_pair_status_data(data: &Value) {
    if pair_status_needs_rerequest(data) {
        if let Ok(mut g) = PAIR_REQUEST_ID.lock() {
            *g = None;
        }
        return;
    }
    if data.get("paired").and_then(|v| v.as_bool()) == Some(true) {
        if let Some(t) = data.get("token").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            persist_live_seat_token(t);
        }
    }
}

fn poll_pair_once() {
    if token(&sock_path()).is_some() {
        return;
    }
    let Some(id) = ensure_pair_request() else {
        return;
    };
    let name = MCP_CLIENT_NAME.get().map(String::as_str).unwrap_or("unknown");
    let Ok(reply) = unix_call("seat.pair_status", json!({ "requestId": id, "agentName": name })) else {
        return;
    };
    if reply.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return;
    }
    let data = reply.get("data").cloned().unwrap_or(reply);
    apply_pair_status_data(&data);
}

fn client_name_from(msg: &Value) -> String {
    msg.pointer("/params/clientInfo/name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string()
}

fn remember_client_name(msg: &Value) {
    let _ = MCP_CLIENT_NAME.set(client_name_from(msg));
}

fn mcp_caller() -> String {
    let name = MCP_CLIENT_NAME.get().map(String::as_str).unwrap_or("unknown");
    format!("mcp:{name}:{}", std::process::id())
}

/// Control-socket body. `caller` is top-level so it cannot be set from
/// tool arguments. `args` is forwarded unchanged.
fn control_request(tool: &str, args: Value) -> Value {
    json!({
        "v": 1,
        "id": "1",
        "tool": tool,
        "args": args,
        "caller": mcp_caller(),
    })
}

/// One request → one reply on the Unix control socket.
fn unix_call(tool: &str, args: Value) -> Result<Value, String> {
    unix_call_within(tool, args, 360)
}

/// Same, with a named read timeout. The flag read behind `tools/list` gets a
/// short one so a busy app cannot stall a client's tool list.
fn unix_call_within(tool: &str, args: Value, secs: u64) -> Result<Value, String> {
    let sock = sock_path();
    let mut stream = match UnixStream::connect(&sock) {
        Ok(s) => s,
        Err(e) => {
            let why = match e.kind() {
                io::ErrorKind::NotFound => "no control socket".to_string(),
                _ => e.to_string(),
            };
            return Err(format!(
                "Orbitty is not running ({why}: {})",
                sock.display()
            ));
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(secs)));

    let mut req = control_request(tool, args);
    if let Some(t) = token(&sock) {
        req["token"] = Value::String(t);
    }
    let mut line = serde_json::to_string(&req).unwrap_or_else(|_| "{}".into());
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("write to Orbitty: {e}"))?;

    let mut reply_line = String::new();
    let mut reader = io::BufReader::new((&stream).take(64 << 20));
    match reader.read_line(&mut reply_line) {
        Ok(0) => return Err("Orbitty closed the connection without a reply".into()),
        Ok(_) => {}
        Err(e) => return Err(format!("read from Orbitty: {e}")),
    }
    serde_json::from_str(reply_line.trim())
        .map_err(|e| format!("bad reply from Orbitty: {e}"))
}

/// Whether the 61a parity rows are listed. The app owns the flag, so it is
/// read over the same socket (`flags.list`): one flag reader, no channel guess,
/// no second parser here. No app running answers off, which is the list this
/// adapter has always served.
fn mcp_parity() -> bool {
    if cfg!(test) {
        // Tests pass the bit in; they never open a live socket.
        return false;
    }
    let Ok(reply) = unix_call_within("flags.list", json!({}), 5) else {
        return false;
    };
    if reply.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return false;
    }
    reply
        .get("data")
        .and_then(|d| d.as_array())
        .map(|rows| {
            rows.iter().any(|r| {
                r.get("id").and_then(|v| v.as_str()) == Some("mcp_parity")
                    && r.get("on").and_then(|v| v.as_bool()) == Some(true)
            })
        })
        .unwrap_or(false)
}

fn rpc_ok(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_err(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn call_result_ok(data: &Value) -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(data).unwrap_or_else(|_| "null".into())
        }]
    })
}

fn call_result_err(msg: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg }],
        "isError": true
    })
}

fn dispatch(msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let id = msg.get("id").cloned();
    // Notifications have no id — no reply.
    if id.is_none() {
        return None;
    }
    let id = id.unwrap();

    match method {
        "initialize" => {
            remember_client_name(msg);
            let client_ver = msg
                .pointer("/params/protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(PROTOCOL);
            let ver = if client_ver.is_empty() { PROTOCOL } else { client_ver };
            if token(&sock_path()).is_none() {
                let _ = ensure_pair_request();
            }
            Some(rpc_ok(
                &id,
                json!({
                    "protocolVersion": ver,
                    "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                    "instructions": COMMANDER_CHARTER,
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION }
                }),
            ))
        }
        "ping" => Some(rpc_ok(&id, json!({}))),
        "prompts/list" => Some(rpc_ok(
            &id,
            json!({
                "prompts": [{
                    "name": "orbitty_first_tour",
                    "title": "Orbitty first tour",
                    "description": "Gentle live first tour: greet, inspect state, claim a real window onto a named planet, plant one real sapling, point out STARS and Connected Agents."
                }]
            }),
        )),
        "prompts/get" => {
            let name = msg
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if name != "orbitty_first_tour" {
                return Some(rpc_err(&id, -32602, &format!("unknown prompt {name:?}")));
            }
            poll_pair_once();
            Some(rpc_ok(
                &id,
                json!({
                    "description": "Walk the Commander through claiming a window and planting a real sapling.",
                    "messages": [{
                        "role": "user",
                        "content": { "type": "text", "text": FIRST_TOUR_TEXT }
                    }]
                }),
            ))
        }
        "tools/list" => {
            poll_pair_once();
            Some(rpc_ok(&id, tools_list()))
        }
        "resources/list" => Some(rpc_ok(
            &id,
            json!({
                "resources": [{
                    "uri": "orbitty://brain",
                    "name": "Personal Brain",
                    "mimeType": "application/json",
                    "description": "Season, calendar runway, VIPs, promises, board, Stars, Mirror-vs-Drift, rules."
                }]
            }),
        )),
        "resources/read" => {
            let uri = msg
                .pointer("/params/uri")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if uri != "orbitty://brain" {
                return Some(rpc_err(&id, -32602, &format!("unknown resource {uri:?}")));
            }
            match unix_call("brain.read", json!({})) {
                Err(e) => Some(rpc_err(&id, -32002, &e)),
                Ok(reply) => {
                    if reply.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                        let data = reply.get("data").cloned().unwrap_or(Value::Null);
                        let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "null".into());
                        Some(rpc_ok(
                            &id,
                            json!({
                                "contents": [{
                                    "uri": "orbitty://brain",
                                    "mimeType": "application/json",
                                    "text": text
                                }]
                            }),
                        ))
                    } else {
                        let err = reply.get("error").and_then(|v| v.as_str()).unwrap_or("unknown error");
                        Some(rpc_err(&id, -32002, err))
                    }
                }
            }
        },
        "tools/call" => {
            poll_pair_once();
            let name = msg
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                return Some(rpc_err(&id, -32602, "tools/call missing params.name"));
            }
            if !known_tool(&name) {
                // Tier C: answer the refusal here, without touching the socket.
                if let Some(why) = off_for_agents(&name) {
                    return Some(rpc_ok(
                        &id,
                        call_result_err(&format!("kept off for agents: {why}")),
                    ));
                }
                if parity_tool(&name).is_none() {
                    return Some(rpc_err(
                        &id,
                        -32602,
                        &format!("unknown tool {name:?} (v0 list only)"),
                    ));
                }
                if !mcp_parity() {
                    return Some(rpc_err(
                        &id,
                        -32602,
                        &format!("unknown tool {name:?} (flag mcp_parity is off)"),
                    ));
                }
            }
            let args = msg
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or(json!({}));
            let args = if args.is_null() {
                json!({})
            } else if args.is_object() {
                args
            } else {
                json!({})
            };
            match unix_call(&name, args) {
                Err(e) => Some(rpc_err(&id, -32002, &e)),
                Ok(reply) => {
                    if reply.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                        let data = reply.get("data").cloned().unwrap_or(Value::Null);
                        Some(rpc_ok(&id, call_result_ok(&data)))
                    } else {
                        let code = reply.get("code").and_then(|v| v.as_i64()).unwrap_or(1);
                        let err = reply
                            .get("error")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown error");
                        let mut tagged = match code {
                            3 => format!("auth failed (3): {err}"),
                            4 => format!("denied (4): {err}"),
                            5 => format!("accessibility (5): {err}"),
                            _ => format!("orbitty error ({code}): {err}"),
                        };
                        if code == 3 {
                            clear_live_seat_on_auth(err);
                            if explicit_env_token().is_none() && seat_auth_clears_stored_token(err) {
                                let _ = ensure_pair_request();
                                tagged.push_str(
                                    " A fresh pairing card was opened in Orbitty so the user can click Allow.",
                                );
                            }
                        }
                        Some(rpc_ok(&id, call_result_err(&tagged)))
                    }
                }
            }
        }
        "" => {
            // Bare JSON-RPC without method — ignore if we somehow got here.
            Some(rpc_err(&id, -32600, "missing method"))
        }
        other => Some(rpc_err(&id, -32601, &format!("method not found: {other}"))),
    }
}

/// Goose / rmcp speak MCP newline-delimited JSON. Older smoke tests used
/// LSP Content-Length. Accept both; reply in the same framing as the request.
#[derive(Clone, Copy)]
enum Framing {
    Ndjson,
    Lsp,
}

fn parse_json_bytes(buf: &[u8]) -> io::Result<Value> {
    serde_json::from_slice(buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad JSON: {e}")))
}

fn read_lsp_body(stdin: &mut impl BufRead, first_len: usize) -> io::Result<Option<Value>> {
    if first_len > 16 << 20 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    // Consume remaining headers until blank line.
    loop {
        let mut header = String::new();
        let n = stdin.read_line(&mut header)?;
        if n == 0 {
            return Ok(None);
        }
        if header.trim_end_matches(['\r', '\n']).is_empty() {
            break;
        }
    }
    let mut buf = vec![0u8; first_len];
    stdin.read_exact(&mut buf)?;
    Ok(Some(parse_json_bytes(&buf)?))
}

/// Read one MCP message. `framing` is set from the first request.
fn read_message(
    stdin: &mut impl BufRead,
    framing: &mut Option<Framing>,
) -> io::Result<Option<(Value, Framing)>> {
    loop {
        let mut line = String::new();
        let n = stdin.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            let len = rest.trim().parse::<usize>().map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("Content-Length: {e}"))
            })?;
            let mode = Framing::Lsp;
            *framing = Some(mode);
            let Some(v) = read_lsp_body(stdin, len)? else {
                return Ok(None);
            };
            return Ok(Some((v, mode)));
        }
        let mode = Framing::Ndjson;
        *framing = Some(mode);
        let v = parse_json_bytes(trimmed.as_bytes())?;
        return Ok(Some((v, mode)));
    }
}

fn write_message(stdout: &mut impl Write, v: &Value, framing: Framing) -> io::Result<()> {
    let body = serde_json::to_vec(v).unwrap_or_else(|_| b"{}".to_vec());
    match framing {
        Framing::Ndjson => {
            stdout.write_all(&body)?;
            stdout.write_all(b"\n")?;
        }
        Framing::Lsp => {
            write!(stdout, "Content-Length: {}\r\n\r\n", body.len())?;
            stdout.write_all(&body)?;
        }
    }
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flag on, so the helper sees every row. `parity_off_lists_exactly_the_old_rows`
    /// pins the list the flag-off app serves.
    fn tool(name: &str) -> Value {
        tools_list_with(true)["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"))
            .clone()
    }

    fn required(name: &str) -> Vec<String> {
        tool(name)["inputSchema"]["required"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn brain_write_tools_list_schemas() {
        assert_eq!(required("brain.season_set"), vec!["text".to_string()]);
        assert_eq!(required("brain.vip_upsert"), vec!["name".to_string()]);
        assert_eq!(required("brain.promise_add"), vec!["text".to_string()]);
        for name in [
            "brain.season_set",
            "brain.vip_upsert",
            "brain.vip_touch",
            "brain.vip_rm",
            "brain.promise_add",
            "brain.promise_done",
        ] {
            let t = tool(name);
            assert_eq!(t["name"], name);
            assert!(t["description"].as_str().unwrap().contains("user asks"));
            assert_eq!(t["inputSchema"]["type"], "object");
        }
        assert_eq!(tool("brain.vip_upsert")["inputSchema"]["properties"]["cadenceDays"]["type"], "integer");
        assert!(tool("brain.vip_touch")["inputSchema"]["properties"].get("id").is_some());
        assert!(tool("brain.promise_done")["inputSchema"]["properties"].get("text").is_some());
    }

    #[test]
    fn claim_tools_list_schemas() {
        assert!(required("claim.front").is_empty(), "claim.front args none");
        assert!(required("claim.undo").is_empty(), "claim.undo args none");
        assert_eq!(required("claim.to"), vec!["projectId".to_string()]);
        assert_eq!(required("claim.change"), vec!["projectId".to_string()]);
        assert_eq!(required("claim.unclaim"), vec!["windowId".to_string()]);
        for name in ["claim.to", "claim.change"] {
            assert_eq!(
                tool(name)["inputSchema"]["properties"]["projectId"]["type"],
                "string",
                "{name}"
            );
        }
        assert_eq!(
            tool("claim.unclaim")["inputSchema"]["properties"]["windowId"]["type"],
            "string"
        );
        assert_eq!(
            tool("claim.to")["inputSchema"]["properties"]["windowId"]["type"],
            "string"
        );
        assert!(!required("claim.to").contains(&"windowId".to_string()));
    }

    #[test]
    fn windows_list_schema_exposes_optional_include_icons() {
        assert!(required("windows.list").is_empty());
        assert_eq!(
            tool("windows.list")["inputSchema"]["properties"]["includeIcons"]["type"],
            "boolean"
        );
    }

    #[test]
    fn pair_status_flags_clear_request_id_for_rerequest() {
        assert!(pair_status_needs_rerequest(&json!({ "expired": true })));
        assert!(pair_status_needs_rerequest(&json!({ "denied": true })));
        assert!(pair_status_needs_rerequest(&json!({ "unknown": true })));
        assert!(!pair_status_needs_rerequest(&json!({ "pending": true })));
        assert!(!pair_status_needs_rerequest(&json!({ "paired": true })));
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = Some("pair_dead".into());
        }
        apply_pair_status_data(&json!({ "paired": false, "expired": true }));
        assert!(PAIR_REQUEST_ID.lock().unwrap().is_none());
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = Some("pair_denied".into());
        }
        apply_pair_status_data(&json!({ "denied": true }));
        assert!(PAIR_REQUEST_ID.lock().unwrap().is_none());
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = Some("pair_unknown".into());
        }
        apply_pair_status_data(&json!({ "unknown": true }));
        assert!(PAIR_REQUEST_ID.lock().unwrap().is_none());
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = Some("pair_live".into());
        }
        apply_pair_status_data(&json!({ "pending": true }));
        assert_eq!(PAIR_REQUEST_ID.lock().unwrap().as_deref(), Some("pair_live"));
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = None;
        }
    }

    /// Every `"claim.<x>" =>` arm in control.rs, and every claim.* ToolDef.
    fn control_claim_arms() -> Vec<String> {
        let src = include_str!("../agents/control.rs");
        let mut names = Vec::new();
        for line in src.lines() {
            let t = line.trim_start();
            let Some(rest) = t.strip_prefix("\"claim.") else {
                continue;
            };
            let Some(end) = rest.find('"') else {
                continue;
            };
            let verb = &rest[..end];
            if verb.is_empty()
                || !verb
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            if rest[end + 1..].trim_start().starts_with("=>") {
                names.push(format!("claim.{verb}"));
            }
        }
        names.sort();
        names.dedup();
        names
    }

    #[test]
    fn archive_verbs_tooldef_arm_match() {
        let control = include_str!("../agents/control.rs");
        for name in ["companion.archive_tail", "companion.resets", "companion.roll"] {
            assert!(known_tool(name), "{name}");
            assert!(control.contains(&format!("\"{name}\" =>")), "{name}");
        }
        assert!(control.contains("\"companion.archive_tail\","));
        assert!(control.contains("\"companion.resets\","));
        assert!(!control.contains("\"companion.roll\","));
        let roll = tool("companion.roll");
        assert_eq!(roll["inputSchema"]["required"], json!(["reason"]));
        assert_eq!(
            roll["inputSchema"]["properties"]["reason"]["enum"],
            json!(["manual_test"])
        );
        assert!(required("companion.archive_tail").is_empty());
        assert!(required("companion.resets").is_empty());
    }

    #[test]
    fn recall_is_read_and_tag_writes_are_not() {
        let control = include_str!("../agents/control.rs");
        assert!(known_tool("companion.recall"));
        assert!(control.contains("\"companion.recall\","));
        assert!(control.contains("\"companion.recall\" =>"));
        assert!(control.contains("\"companion.tags_propose\" =>"));
        assert!(control.contains("\"companion.tags_accept\" =>"));
        assert!(!control.contains("\"companion.tags_propose\","));
        assert!(!control.contains("\"companion.tags_accept\","));
        let recall = tool("companion.recall");
        assert_eq!(recall["inputSchema"]["required"], json!(["query"]));
        assert_eq!(tool("companion.tags_propose")["inputSchema"]["required"], json!(["names"]));
        assert!(required("companion.tags_accept").is_empty());
        assert!(known_tool("companion.rule_list"));
        assert!(known_tool("companion.rule_set"));
        assert!(known_tool("companion.get"));
        assert!(known_tool("companion.links"));
        assert!(control.contains("\"companion.rule_list\","));
        assert!(control.contains("\"companion.get\","));
        assert!(control.contains("\"companion.links\","));
        assert!(!control.contains("\"companion.rule_set\","));
        assert!(control.contains("\"companion.rule_set\" =>"));
        assert!(control.contains("\"companion.tags_unpin\" =>"));
        assert_eq!(tool("companion.rule_set")["inputSchema"]["required"], json!(["text"]));
        assert_eq!(tool("companion.get")["inputSchema"]["required"], json!(["id"]));
        assert_eq!(tool("companion.rule_rm")["inputSchema"]["required"], json!(["id"]));
        assert!(known_tool("companion.wake"));
        assert!(known_tool("companion.zoom"));
        assert!(control.contains("\"companion.wake\","));
        assert!(control.contains("\"companion.zoom\","));
        assert!(control.contains("\"companion.wake\" =>"));
        assert!(control.contains("\"companion.zoom\" =>"));
        assert!(required("companion.wake").is_empty());
        assert_eq!(required("companion.zoom"), vec!["id".to_string(), "n".to_string()]);
    }

    #[test]
    fn claim_tooldefs_match_control_arms() {
        let arms = control_claim_arms();
        let mut tools: Vec<String> = TOOLS
            .iter()
            .filter(|t| t.name.starts_with("claim."))
            .map(|t| t.name.to_string())
            .collect();
        tools.sort();
        assert_eq!(
            tools, arms,
            "each control.rs claim.* arm needs a ToolDef, and each claim.* ToolDef needs an arm"
        );
        assert!(
            arms.contains(&"claim.change".to_string()),
            "control.rs claim.change arm missing from the parity set"
        );
    }

    #[test]
    fn history_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        for name in ["history.list", "history.checkpoint"] {
            assert!(known_tool(name), "{name}");
            assert!(control.contains(&format!("\"{name}\" =>")), "{name}");
        }
        assert!(required("history.list").is_empty());
        let props = &tool("history.list")["inputSchema"]["properties"];
        assert_eq!(props["card"]["type"], "string");
        assert_eq!(props["project"]["type"], "string");
        assert_eq!(props["limit"]["type"], "integer");
        assert_eq!(props["limit"]["maximum"], 500);
    }

    #[test]
    fn events_since_tool_matches_control() {
        let control = include_str!("../agents/control.rs");
        assert!(known_tool("events.since"));
        assert!(control.contains("\"events.since\" =>"));
        assert_eq!(required("events.since"), vec!["after".to_string()]);
        let props = &tool("events.since")["inputSchema"]["properties"];
        assert_eq!(props["after"]["type"], "integer");
        assert_eq!(props["limit"]["maximum"], 500);
    }

    #[test]
    fn flags_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        for name in ["flags.list", "flags.set"] {
            assert!(known_tool(name), "{name}");
            assert!(control.contains(&format!("\"{name}\" =>")), "{name}");
        }
        assert!(required("flags.list").is_empty());
        assert_eq!(
            required("flags.set"),
            vec!["id".to_string(), "on".to_string()]
        );
        assert!(!known_tool("flags.auto"));
    }

    #[test]
    fn wake_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        for name in [
            "wake.list",
            "wake.inbox",
            "wake.status",
            "wake.resume",
            "wake.subscribe",
            "wake.unsubscribe",
            "wake.ack",
            "wake.emit",
            "wake.alarm",
        ] {
            assert!(known_tool(name), "{name}");
            assert!(control.contains(&format!("\"{name}\"")), "{name}");
        }
        assert!(required("wake.list").is_empty());
        assert_eq!(required("wake.status"), vec!["seat".to_string()]);
        assert_eq!(required("wake.alarm"), vec!["seat".to_string(), "at".to_string()]);
    }

    #[test]
    fn go_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        for name in [
            "go.start",
            "go.run_status",
            "go.run_result",
            "go.runner_get",
        ] {
            assert!(known_tool(name), "{name}");
            assert!(control.contains(&format!("\"{name}\" =>")), "{name}");
        }
        assert_eq!(required("go.start"), vec!["card"]);
        assert_eq!(required("go.run_status"), vec!["run_id"]);
        assert_eq!(required("go.run_result"), vec!["run_id"]);
        assert!(required("go.runner_get").is_empty());
        // Tier C: the socket still has the arm, the agent door does not list it.
        assert!(control.contains("\"go.runner_set\" =>"));
        assert!(!known_tool("go.runner_set"));
        assert!(off_for_agents("go.runner_set").is_some());
        let listed: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
        for banned in ["permission", "developer", "approve", "runner_add"] {
            assert!(
                !listed.iter().any(|n| n.to_ascii_lowercase().contains(banned)),
                "{banned}"
            );
        }
        for name in ["go.permissions_set", "go.runner_add"] {
            let msg = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": {} }
            });
            let reply = dispatch(&msg).expect("reply");
            assert_eq!(reply["error"]["code"], -32602, "{name}");
        }
    }

    #[test]
    fn history_rewind_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        assert!(control.contains("\"history.drift\" =>"));
        assert!(control.contains("\"history.rewind\" | \"history.repair\" | \"history.keep\" =>"));
        for name in ["history.drift", "history.rewind", "history.repair", "history.keep"] {
            assert!(known_tool(name), "{name}");
        }
        assert!(required("history.drift").is_empty());
        assert_eq!(required("history.rewind"), vec!["to"]);
        let props = &tool("history.rewind")["inputSchema"]["properties"];
        assert_eq!(props["card"]["type"], "string");
        assert_eq!(props["removeAdded"]["type"], "boolean");
        assert_eq!(props["confirm"]["type"], "boolean");
        for name in ["history.repair", "history.keep"] {
            assert!(required(name).is_empty(), "{name}");
            assert_eq!(tool(name)["inputSchema"]["properties"]["confirm"]["type"], "boolean");
        }
    }

    #[test]
    fn companion_harness_tools_are_listed() {
        assert!(TOOLS
            .iter()
            .any(|t| t.name == "companion.harnesses" && t.args == "none"));
        assert!(TOOLS
            .iter()
            .any(|t| t.name == "companion.set_backend" && t.args == "backend_id"));
        assert_eq!(required("companion.set_backend"), vec!["id".to_string()]);
        assert!(TOOLS.iter().any(|t| t.name == "companion.route" && t.args == "line"));
        assert_eq!(required("companion.route"), vec!["line".to_string()]);
        assert_eq!(
            tool("companion.route")["inputSchema"]["properties"]["line"]["type"],
            "string"
        );
        let args = json!({ "line": "board" });
        let req = json!({ "v": 1, "id": "1", "tool": "companion.route", "args": args });
        assert_eq!(
            serde_json::to_string(&req).unwrap(),
            r#"{"args":{"line":"board"},"id":"1","tool":"companion.route","v":1}"#
        );
        let args = json!({ "line": "say \"hi\"" });
        let req = json!({ "v": 1, "id": "1", "tool": "companion.route", "args": args });
        assert_eq!(
            serde_json::to_string(&req).unwrap(),
            "{\"args\":{\"line\":\"say \\\"hi\\\"\"},\"id\":\"1\",\"tool\":\"companion.route\",\"v\":1}"
        );
    }

    #[test]
    fn unknown_claim_tool_is_rejected() {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "claim.bogus", "arguments": {} }
        });
        let reply = dispatch(&msg).expect("reply");
        assert_eq!(reply["error"]["code"], -32602);
    }

    /// T9. caller is top-level on the forwarded request. args pass through.
    #[test]
    fn forwarded_request_pins_top_level_caller() {
        let init = json!({
            "params": { "clientInfo": { "name": "  cursor  " } }
        });
        assert_eq!(client_name_from(&init), "cursor");
        let blank = json!({ "params": { "clientInfo": { "name": "   " } } });
        assert_eq!(client_name_from(&blank), "unknown");

        let args = json!({ "projectId": "planet-a", "caller": "not-me" });
        let req = control_request("claim.to", args);
        let caller = req["caller"].as_str().expect("top-level caller");
        assert!(caller.starts_with("mcp:"), "{caller}");
        let pid = caller.rsplit(':').next().unwrap();
        assert!(pid.chars().all(|c| c.is_ascii_digit()), "{caller}");
        assert_eq!(req["args"]["caller"], "not-me");
        assert_eq!(req["args"]["projectId"], "planet-a");
        assert_eq!(req["tool"], "claim.to");
        assert_ne!(req["caller"], "not-me");
        assert!(tool("claim.undo")["description"]
            .as_str()
            .unwrap()
            .contains("your own pending claim"));
        assert!(tool("claim.change")["description"]
            .as_str()
            .unwrap()
            .contains("~3 s"));
    }

    #[test]
    fn kanban_dep_tools_are_not_url_links() {
        assert!(known_tool("kanban.link_dep"));
        assert!(known_tool("kanban.unlink_dep"));
        assert_ne!(
            TOOLS.iter().find(|t| t.name == "kanban.link_dep").map(|t| t.args),
            Some("kanban_link")
        );
        assert_eq!(required("kanban.link_dep"), vec!["id".to_string(), "blocker".to_string()]);
        assert_eq!(required("kanban.unlink_dep"), vec!["id".to_string(), "blocker".to_string()]);
        let control = include_str!("../agents/control.rs");
        assert!(control.contains("\"kanban.link_dep\" =>"));
        assert!(control.contains("\"kanban.unlink_dep\" =>"));
        let reads = &control[control.find("const READ_TOOLS").unwrap()..control.find("fn read_ok").unwrap()];
        assert!(!reads.contains("kanban.link_dep"));
        assert!(!reads.contains("kanban.unlink_dep"));
    }

    #[test]
    fn herdr_jump_requires_card_and_is_not_a_read() {
        assert!(known_tool("herdr.jump"));
        assert_eq!(required("herdr.jump"), vec!["card".to_string()]);
        let tool = tool("herdr.jump");
        assert_eq!(tool["inputSchema"]["properties"]["observe"]["type"], "boolean");
        let control = include_str!("../agents/control.rs");
        assert!(control.contains("\"herdr.jump\" =>"));
        let reads = &control[control.find("const READ_TOOLS").unwrap()..control.find("fn read_ok").unwrap()];
        assert!(!reads.contains("herdr.jump"));
    }

    // GO-ORBITTY-COMMAND-PARITY 61a.

    fn listed(parity: bool) -> Vec<String> {
        tools_list_with(parity)["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|t| t["name"].as_str().unwrap_or("").to_string())
            .collect()
    }

    /// The doc's machine block: one `mcp …` / `off …` line per family, names
    /// space separated. This is what keeps docs/ORBITTY_COMMAND_PARITY.md
    /// honest against the two tables.
    fn doc_rows(doc: &str, tag: &str) -> Vec<String> {
        let begin = "<!-- parity-verbs:begin -->";
        let end = "<!-- parity-verbs:end -->";
        let at = doc.find(begin).expect("parity block begin");
        let stop = doc.find(end).expect("parity block end");
        let body = &doc[at + begin.len()..stop];
        let mut out = Vec::new();
        for line in body.lines() {
            let line = line.trim();
            let mut parts = line.split_whitespace();
            if parts.next() != Some(tag) {
                continue;
            }
            for tok in parts {
                out.push(tok.to_string());
            }
        }
        out
    }

    /// `AGENT_DENY_VERBS` read straight out of control.rs, so the socket half
    /// and the adapter half cannot drift apart.
    fn control_deny_verbs() -> Vec<String> {
        let src = include_str!("../agents/control.rs");
        let at = src
            .find("const AGENT_DENY_VERBS: &[&str] = &[")
            .expect("AGENT_DENY_VERBS");
        let body = &src[at..];
        let end = body.find("];").expect("const end");
        body[..end]
            .lines()
            .filter_map(|l| {
                let t = l.trim().strip_suffix(',')?;
                let s = t.strip_prefix('"')?.strip_suffix('"')?;
                Some(s.to_string())
            })
            .collect()
    }

    /// Flag off must be the exact list this adapter served before 61a, in the
    /// same order — and no tier-C row, on or off.
    #[test]
    fn parity_off_lists_exactly_the_old_rows() {
        let off = listed(false);
        let base: Vec<String> = TOOLS.iter().map(|t| t.name.to_string()).collect();
        assert_eq!(off, base, "flag off is the base list, byte for byte");
        for t in PARITY_TOOLS {
            assert!(!off.contains(&t.name.to_string()), "{}", t.name);
        }
        for (name, _) in OFF_FOR_AGENTS {
            assert!(!off.contains(&name.to_string()), "{name}");
        }
        let on = listed(true);
        let mut want = base.clone();
        want.extend(PARITY_TOOLS.iter().map(|t| t.name.to_string()));
        assert_eq!(on, want, "flag on appends the parity rows");
        let mut dedup = on.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), on.len(), "no tool is listed twice");
    }

    /// 61b FIX1: the off list is the base `f53a671` list argument for
    /// argument, so `parent` on `kanban.add` only exists while the flag is on.
    #[test]
    fn parity_off_kanban_add_has_no_parent_arg() {
        let list = |parity: bool| tools_list_with(parity)["tools"].as_array().cloned().unwrap();
        let off = list(false);
        let on = list(true);
        let find = |rows: &[Value], name: &str| {
            rows.iter()
                .find(|t| t["name"] == name)
                .unwrap_or_else(|| panic!("missing {name}"))
                .clone()
        };
        assert!(
            find(&off, "kanban.add")["inputSchema"]["properties"]
                .get("parent")
                .is_none(),
            "flag off is the base schema"
        );
        assert_eq!(
            find(&on, "kanban.add")["inputSchema"]["properties"]["parent"]["type"],
            "string",
            "flag on advertises the 61b argument"
        );
        // Every other off row is identical to its on row, description and all.
        for row in &off {
            let name = row["name"].as_str().unwrap_or("");
            if name == "kanban.add" {
                continue;
            }
            assert_eq!(*row, find(&on, name), "{name} is unchanged by the flag");
        }
        // And kanban.add off == kanban.add on minus that one property.
        let mut want = find(&on, "kanban.add");
        let props = want["inputSchema"]["properties"]
            .as_object_mut()
            .expect("properties");
        assert!(props.remove("parent").is_some(), "the on row has it");
        assert_eq!(find(&off, "kanban.add"), want, "only parent differs");
    }

    /// Every parity verb is a real control.rs arm, and the read/write split is
    /// the same one the ACL uses.
    #[test]
    fn parity_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        let reads =
            &control[control.find("const READ_TOOLS").unwrap()..control.find("fn read_ok").unwrap()];
        for t in PARITY_TOOLS {
            assert!(
                control.contains(&format!("\"{}\" =>", t.name)),
                "{} has no control arm",
                t.name
            );
        }
        for name in [
            "gate.status",
            "herdr.peek",
            "herdr.status",
            "rail.state",
            "relay.status",
            "seat.outcomes",
        ] {
            assert!(reads.contains(&format!("\"{name}\",")), "{name} is a read");
        }
        for name in [
            "companion.free_mode",
            "companion.hack",
            "companion.mode",
            "companion.note",
            "companion.now",
            "companion.thin",
            "kanban.assign_window",
            "needed.answer",
            "project.set_root",
            "task.undo",
        ] {
            assert!(
                !reads.contains(&format!("\"{name}\",")),
                "{name} is a write"
            );
        }
        // A read takes no required arg unless it names the row it reads.
        assert!(required("seat.outcomes").is_empty());
        assert!(required("herdr.status").is_empty());
        assert!(required("gate.status").is_empty());
        assert!(required("rail.state").is_empty());
        assert!(required("relay.status").is_empty());
        assert!(required("companion.thin").is_empty());
        assert!(required("companion.now").is_empty());
        assert!(required("herdr.peek").is_empty());
        assert_eq!(required("needed.answer"), vec!["id", "answer"]);
        assert_eq!(required("kanban.assign_window"), vec!["id", "windowId"]);
        assert_eq!(required("project.set_root"), vec!["id", "path"]);
        assert_eq!(required("task.undo"), vec!["id"]);
        assert_eq!(required("companion.mode"), vec!["mode"]);
        assert_eq!(required("companion.note"), vec!["line"]);
        assert_eq!(required("companion.free_mode"), vec!["enabled"]);
        assert_eq!(required("companion.hack"), vec!["live"]);
        assert_eq!(
            tool("companion.mode")["inputSchema"]["properties"]["mode"]["enum"],
            json!(["spark", "chat", "work", "hold"])
        );
        assert_eq!(
            tool("companion.free_mode")["inputSchema"]["properties"]["enabled"]["type"],
            "boolean"
        );
        assert_eq!(
            tool("companion.hack")["inputSchema"]["properties"]["live"]["type"],
            "boolean"
        );
        assert_eq!(
            tool("companion.now")["inputSchema"]["properties"]["files"]["type"],
            "array"
        );
    }

    /// Tier C is not listed, says why, and answers without touching the socket.
    #[test]
    fn tier_c_is_not_listed_and_says_why() {
        for (name, why) in OFF_FOR_AGENTS {
            assert!(!known_tool(name), "{name} must not be listed");
            assert!(parity_tool(name).is_none(), "{name}");
            assert!(!why.is_empty(), "{name}");
            let msg = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": {} }
            });
            let reply = dispatch(&msg).expect("reply");
            assert!(reply.get("error").is_none(), "{name} is refused in band");
            assert_eq!(reply["result"]["isError"], true, "{name}");
            let text = reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default();
            assert!(text.starts_with("kept off for agents: "), "{name}: {text}");
            assert!(text.contains(why), "{name}: {text}");
        }
        // The C arguments ride a listed tool; the socket refuses those.
        for name in ["agent.add", "flags.set", "herdr.jump", "history.rewind"] {
            assert!(known_tool(name), "{name} stays listed");
        }
    }

    /// 61b: the board edits. Every one is a real control.rs arm, the read /
    /// write split is the ACL's, and the flag still gates the whole set.
    #[test]
    fn parity_61b_tools_match_control_arms() {
        let control = include_str!("../agents/control.rs");
        let reads =
            &control[control.find("const READ_TOOLS").unwrap()..control.find("fn read_ok").unwrap()];
        let writes = [
            "kanban.nest",
            "kanban.unnest",
            "kanban.title",
            "kanban.planet",
            "kanban.due",
            "kanban.tag",
            "kanban.subtask",
            "kanban.rating",
            "kanban.order",
            "needed.later",
            "needed.skip",
        ];
        let reads_61b = ["links.approvals", "yard.status", "soul.get"];
        for name in writes.iter().chain(reads_61b.iter()) {
            let tool = parity_tool(name).unwrap_or_else(|| panic!("{name} is not listed"));
            assert!(
                control.contains(&format!("\"{name}\" =>")),
                "{name} has no control arm"
            );
            assert!(!tool.description.is_empty(), "{name}");
        }
        for name in writes {
            assert!(!reads.contains(&format!("\"{name}\",")), "{name} is a write");
        }
        for name in reads_61b {
            assert!(reads.contains(&format!("\"{name}\",")), "{name} is a read");
        }
        assert_eq!(required("kanban.nest"), vec!["id", "parent"]);
        assert_eq!(required("kanban.unnest"), vec!["id"]);
        assert_eq!(required("kanban.title"), vec!["id", "title"]);
        assert_eq!(required("kanban.planet"), vec!["id", "projectId"]);
        assert_eq!(required("kanban.due"), vec!["id", "date"]);
        assert_eq!(required("kanban.tag"), vec!["id"]);
        assert_eq!(required("kanban.subtask"), vec!["id"]);
        assert_eq!(required("kanban.rating"), vec!["id", "value"]);
        assert_eq!(required("kanban.order"), vec!["id"]);
        assert_eq!(
            tool("kanban.order")["inputSchema"]["properties"]["index"]["minimum"],
            json!(0)
        );
        assert_eq!(required("needed.later"), vec!["id"]);
        assert_eq!(required("needed.skip"), vec!["id"]);
        assert_eq!(required("soul.get"), vec!["project"]);
        assert!(required("links.approvals").is_empty());
        assert!(required("yard.status").is_empty());
        assert_eq!(
            tool("kanban.rating")["inputSchema"]["properties"]["value"]["maximum"],
            json!(7)
        );
        // kanban.add's new optional parent is not a required arg.
        assert!(!required("kanban.add").contains(&"parent".to_string()));
        assert_eq!(
            tool("kanban.add")["inputSchema"]["properties"]["parent"]["type"],
            "string"
        );
    }

    /// A parity verb with the flag off is an unknown tool, not a quiet write.
    #[test]
    fn parity_verb_with_the_flag_off_is_unknown() {
        assert!(!mcp_parity(), "tests never open a live socket");
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "needed.answer", "arguments": { "id": "n1", "answer": "yes" } }
        });
        let reply = dispatch(&msg).expect("reply");
        assert_eq!(reply["error"]["code"], -32602);
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("mcp_parity"));
    }

    #[test]
    fn doc_inventory_matches_the_tables() {
        let doc = include_str!("../../../docs/ORBITTY_COMMAND_PARITY.md");
        let mut want: Vec<String> = TOOLS.iter().map(|t| t.name.to_string()).collect();
        want.extend(PARITY_TOOLS.iter().map(|t| t.name.to_string()));
        let got = doc_rows(doc, "mcp");
        let mut got_sorted = got.clone();
        got_sorted.sort();
        got_sorted.dedup();
        assert_eq!(got_sorted.len(), got.len(), "a verb is listed twice");
        let mut want_sorted = want.clone();
        want_sorted.sort();
        assert_eq!(
            got_sorted, want_sorted,
            "docs/ORBITTY_COMMAND_PARITY.md lists every MCP verb"
        );

        let mut want_off: Vec<String> = OFF_FOR_AGENTS
            .iter()
            .map(|(n, _)| n.to_string())
            .collect();
        want_off.sort();
        let mut got_off = doc_rows(doc, "off");
        got_off.sort();
        assert_eq!(
            got_off, want_off,
            "docs/ORBITTY_COMMAND_PARITY.md lists every tier-C verb"
        );
        assert_eq!(
            control_deny_verbs().len(),
            want_off.len(),
            "control.rs AGENT_DENY_VERBS is the same set"
        );
        let mut control = control_deny_verbs();
        control.sort();
        assert_eq!(control, want_off, "the socket half holds the same list");
    }

    #[test]
    fn initialize_charter_and_prompts_capability() {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": PROTOCOL, "clientInfo": { "name": "claude" } }
        });
        let reply = dispatch(&msg).expect("reply");
        let result = &reply["result"];
        assert_eq!(result["capabilities"]["prompts"], json!({}));
        assert_eq!(result["capabilities"]["tools"], json!({}));
        assert_eq!(result["capabilities"]["resources"], json!({}));
        let instructions = result["instructions"].as_str().unwrap_or("");
        assert!(instructions.contains("Commander"));
        assert!(instructions.contains("Crew"));
        assert!(instructions.contains("Higher Access"));
        assert!(instructions.contains("needed.open"));
        assert!(instructions.contains("orbitty_first_tour"));
    }

    #[test]
    fn prompts_list_and_get_first_tour() {
        let list = dispatch(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "prompts/list"
        }))
        .expect("list");
        let prompts = list["result"]["prompts"].as_array().expect("prompts");
        assert_eq!(prompts[0]["name"], "orbitty_first_tour");
        assert!(prompts[0]["description"].as_str().unwrap().contains("sapling"));
        let got = dispatch(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "prompts/get",
            "params": { "name": "orbitty_first_tour" }
        }))
        .expect("get");
        let text = got["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap_or("");
        assert!(text.contains("kanban.add"));
        assert!(text.contains("stars.open"));
        assert!(text.contains("claim"));
        let miss = dispatch(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "prompts/get",
            "params": { "name": "nope" }
        }))
        .expect("miss");
        assert_eq!(miss["error"]["code"], -32602);
    }

    #[test]
    fn seat_keychain_service_isolates_channels_and_clients() {
        let nightly = Path::new(
            "/x/Library/Application Support/space.orbitty.mac.nightly/control.sock",
        );
        let alpha =
            Path::new("/x/Library/Application Support/space.orbitty.alpha/control.sock");
        let stable =
            Path::new("/x/Library/Application Support/space.orbitty.mac/control.sock");
        let n = seat_keychain_service(nightly, "Claude Desktop");
        let a = seat_keychain_service(alpha, "Claude Desktop");
        let s = seat_keychain_service(stable, "Claude Desktop");
        assert_ne!(n, a);
        assert_ne!(n, s);
        assert_ne!(a, s);
        assert!(n.starts_with("space.orbitty.seat."));
        assert!(n.contains("mac.nightly"));
        assert!(a.contains(".alpha."));
        assert_eq!(n, seat_keychain_service(nightly, "Claude Desktop!!"));
        let cursor = seat_keychain_service(nightly, "Cursor");
        assert_ne!(n, cursor);
        for svc in [&n, &a, &s, &cursor] {
            assert!(svc
                .chars()
                .all(|c| c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || c == '.'
                    || c == '_'
                    || c == '-'));
            assert!(svc.len() <= 120);
        }
    }

    #[test]
    fn memory_seat_store_restart_env_override_and_auth_clear() {
        let service = seat_keychain_service(
            Path::new("/x/Library/Application Support/space.orbitty.mac/control.sock"),
            "claude-desktop",
        );
        let mut store = MemorySeatStore::default();
        persist_pair_token(&mut store, &service, "orbitty_seat_pairgrant");
        // Simulated restart: empty memory, reload from store.
        let memory: Option<String> = None;
        let loaded = resolve_seat_token(None, memory.as_deref(), &store, &service);
        assert_eq!(loaded.as_deref(), Some("orbitty_seat_pairgrant"));
        let env_wins = resolve_seat_token(
            Some("orbitty_seat_fromenv"),
            Some("orbitty_seat_pairgrant"),
            &store,
            &service,
        );
        assert_eq!(env_wins.as_deref(), Some("orbitty_seat_fromenv"));
        let mut memory = loaded;
        apply_auth_failure(
            &mut store,
            &mut memory,
            &service,
            "auth failed: valid seat token required",
        );
        assert!(memory.is_none());
        assert!(store.get(&service).is_none());
        persist_pair_token(&mut store, &service, "orbitty_seat_keep");
        let mut memory = Some("orbitty_seat_keep".into());
        apply_auth_failure(
            &mut store,
            &mut memory,
            &service,
            "parent-app mismatch: seat bound to /Applications/Claude.app, call came from /Applications/Cursor.app (pid 9). Trust the new app or revoke the seat in Settings > Connected Agents",
        );
        assert_eq!(memory.as_deref(), Some("orbitty_seat_keep"));
        assert_eq!(store.get(&service).as_deref(), Some("orbitty_seat_keep"));
    }

    #[test]
    fn revoked_auth_clears_pair_request_id_mismatch_preserves() {
        let service = seat_keychain_service(
            Path::new("/x/Library/Application Support/space.orbitty.mac/control.sock"),
            "claude-desktop",
        );
        let mut store = MemorySeatStore::default();
        persist_pair_token(&mut store, &service, "orbitty_seat_revoked");
        let mut memory = Some("orbitty_seat_revoked".into());
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = Some("pair_old".into());
        }
        apply_auth_failure(
            &mut store,
            &mut memory,
            &service,
            "auth failed: seat revoked",
        );
        assert!(memory.is_none());
        assert!(store.get(&service).is_none());
        assert!(PAIR_REQUEST_ID.lock().unwrap().is_none());
        persist_pair_token(&mut store, &service, "orbitty_seat_keep");
        let mut memory = Some("orbitty_seat_keep".into());
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = Some("pair_keep".into());
        }
        apply_auth_failure(
            &mut store,
            &mut memory,
            &service,
            "parent-app mismatch: seat bound to /Applications/Claude.app, call came from /Applications/Cursor.app (pid 9). Trust the new app or revoke the seat in Settings > Connected Agents",
        );
        assert_eq!(memory.as_deref(), Some("orbitty_seat_keep"));
        assert_eq!(store.get(&service).as_deref(), Some("orbitty_seat_keep"));
        assert_eq!(PAIR_REQUEST_ID.lock().unwrap().as_deref(), Some("pair_keep"));
        {
            let mut g = PAIR_REQUEST_ID.lock().unwrap();
            *g = None;
        }
        let src = include_str!("orbitty_mcp.rs");
        let at = src.find("if code == 3").expect("code == 3");
        let body = &src[at..at + 900];
        assert!(body.contains("clear_live_seat_on_auth"));
        assert!(body.contains("forget_pair_request_id") || src.contains("forget_pair_request_id"));
        assert!(body.contains("ensure_pair_request"));
        assert!(body.contains("click Allow"));
    }

    #[test]
    fn security_command_builder_is_stdin_only() {
        assert_eq!(security_args(), &["-i"]);
        let token = "orbitty_seat_secretvalue";
        let argv = security_args();
        assert!(!argv.iter().any(|a| a.contains(token)));
        assert_eq!(argv.len(), 1);
    }

    #[test]
    fn security_i_stderr_is_a_write_failure() {
        assert!(security_write_failed(
            "SecKeychainItemCreateFromContent: The specified item could not be added to the keychain.\n"
        ));
        assert!(security_write_failed("security: SecKeychainItemCreateFromContent failed"));
        assert!(!security_write_failed(""));
        assert!(!security_write_failed("password has been found in the keychain"));
        let src = include_str!("orbitty_mcp.rs");
        let at = src.find("fn security_stdin").expect("security_stdin");
        let body = &src[at..at + 900];
        assert!(body.contains("security_write_failed"));
        assert!(body.contains("add-generic-password"));
        assert!(src.contains("security -i") || src.contains("args(\"-i\")") || src.contains("\"-i\""));
    }

    #[test]
    fn seat_led_is_listed_and_never_reads_control_token() {
        assert!(known_tool("seat.led"));
        assert_eq!(required("seat.led"), vec!["state".to_string()]);
        let src = include_str!("orbitty_mcp.rs");
        let token_fn = {
            let at = src.find("fn token(").expect("token fn");
            &src[at..src[at..].find("\nfn ").unwrap() + at]
        };
        assert!(
            !token_fn.contains("control.token"),
            "orbitty-mcp must not auto-read control.token"
        );
        assert!(token_fn.contains("ORBITTY_SEAT_TOKEN"));
    }

    fn fake_bundle_exe(root: &Path, bin: &str, bundle_id: &str) -> PathBuf {
        let macos = root.join("Orbitty.app/Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let exe = macos.join(bin);
        std::fs::write(&exe, b"").unwrap();
        std::fs::write(
            root.join("Orbitty.app/Contents/Info.plist"),
            format!(
                "<?xml version=\"1.0\"?>\n<plist><dict>\n<key>CFBundleIdentifier</key>\n<string>{bundle_id}</string>\n</dict></plist>\n"
            ),
        )
        .unwrap();
        exe
    }

    #[test]
    fn bundle_plist_maps_alpha_nightly_and_bare_exe() {
        let root = std::env::temp_dir().join(format!(
            "orbitty-mcp-bundle-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let home = Path::new("/x");
        let alpha = fake_bundle_exe(&root, "orbitty-mcp", "space.orbitty.alpha");
        let id = default_bundle_support_id_for_exe(&alpha);
        assert_eq!(id, "space.orbitty.alpha");
        let sock = home
            .join("Library/Application Support")
            .join(&id)
            .join("control.sock");
        assert_eq!(
            sock,
            Path::new("/x/Library/Application Support/space.orbitty.alpha/control.sock")
        );
        assert_eq!(
            seat_keychain_service(&sock, "Claude Desktop"),
            seat_keychain_service(
                Path::new("/x/Library/Application Support/space.orbitty.alpha/control.sock"),
                "Claude Desktop"
            )
        );
        assert!(seat_keychain_service(&sock, "Claude Desktop").contains(".alpha."));

        for bundle in ["space.orbitty.mac.nightly", "space.orbitty.mac"] {
            let exe = fake_bundle_exe(&root, "orbitty-mcp", bundle);
            let id = default_bundle_support_id_for_exe(&exe);
            assert_eq!(id, "space.orbitty.mac", "{bundle}");
            let sock = home
                .join("Library/Application Support")
                .join(&id)
                .join("control.sock");
            assert_eq!(
                sock,
                Path::new("/x/Library/Application Support/space.orbitty.mac/control.sock")
            );
        }
        let bare = root.join("orbitty-mcp");
        std::fs::write(&bare, b"").unwrap();
        assert_eq!(
            default_bundle_support_id_for_exe(&bare),
            "space.orbitty.mac"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

pub fn run() {
    let mut stdin = io::BufReader::new(io::stdin());
    let mut stdout = io::stdout();
    let mut framing: Option<Framing> = None;
    loop {
        let (msg, mode) = match read_message(&mut stdin, &mut framing) {
            Ok(Some(pair)) => pair,
            Ok(None) => break,
            Err(e) => {
                eprintln!("orbitty-mcp: read: {e}");
                break;
            }
        };
        // Batch arrays not required for MCP-0.
        if let Some(reply) = dispatch(&msg) {
            if let Err(e) = write_message(&mut stdout, &reply, mode) {
                eprintln!("orbitty-mcp: write: {e}");
                break;
            }
        }
    }
}

} // mod imp

#[cfg(unix)]
fn main() {
    imp::run();
}

#[cfg(not(unix))]
fn main() {
    eprintln!("orbitty-mcp is unix-only (Orbitty control socket)");
    std::process::exit(1);
}
