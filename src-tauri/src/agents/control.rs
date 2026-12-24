//! Local control socket (Unix only). Same functions as Tauri invoke.
//! Sock 0600 + auto-generated 0600 control.token. Unreadable allowlist = fail closed.
//! Writes are never companion.* (Spark does not spawn a harness).

use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

use super::seats;

use crate::stars::stars_ctl;

pub const ERR_OTHER: i32 = 1;
pub const ERR_AUTH: i32 = 3;
pub const ERR_DENIED: i32 = 4;
pub const ERR_AX: i32 = 5;

/// Set when WE bound the sock, so app-exit cleanup only unlinks our own.
static BOUND_SOCK: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn control_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("app data dir: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    Ok(dir)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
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

fn token_eq(got: &str, want: &str) -> bool {
    let a = got.as_bytes();
    let b = want.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Create `control.token` (32-byte CSPRNG hex, mode 0600) when missing or
/// empty; keep an existing non-empty value and tighten it to 0600.
pub fn ensure_control_token(dir: &Path) -> Result<String, String> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join("control.token");
    let existing = std::fs::read_to_string(&path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(token) = existing {
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        return Ok(token);
    }
    let bytes = random_bytes(32)?;
    let token = hex_lower(&bytes);
    let tmp = path.with_extension("token.tmp");
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        f.write_all(token.as_bytes())
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        f.write_all(b"\n")
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
    }
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("chmod {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Ok(token)
}

fn token_matches(got: &str, want: Option<&str>) -> bool {
    match want {
        Some(w) => token_eq(got, w),
        None => false,
    }
}

fn control_token_ok(dir: &Path, got: &str) -> bool {
    token_matches(got, configured_token(dir).as_deref())
}

/// Setup hook: bind + serve on a background thread. Any failure logs once
/// and the app runs on without the control plane.
pub fn start(app: &tauri::AppHandle) {
    let dir = match control_dir(app) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("orbitty control: {e} — control socket disabled");
            return;
        }
    };
    if let Err(e) = ensure_control_token(&dir) {
        eprintln!("orbitty control: {e} — control socket disabled");
        return;
    }
    let sock = dir.join("control.sock");
    if sock.exists() {
        let _ = std::fs::remove_file(&sock); // stale sock from a crash
    }
    let listener = match UnixListener::bind(&sock) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "orbitty control: bind {}: {e} — control socket disabled",
                sock.display()
            );
            return;
        }
    };
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) =
            std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600))
        {
            eprintln!("orbitty control: chmod 0600 {}: {e}", sock.display());
        }
    }
    let _ = BOUND_SOCK.set(sock.clone());
    let handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("orbitty-control".into())
        .spawn(move || accept_loop(listener, handle));
    if spawned.is_ok() {
        eprintln!("orbitty control: listening on {}", sock.display());
    } else {
        eprintln!("orbitty control: couldn't spawn accept thread — disabled");
    }
}

/// Best-effort app-exit unlink (only a sock we bound ourselves).
pub fn cleanup() {
    if let Some(p) = BOUND_SOCK.get() {
        let _ = std::fs::remove_file(p);
    }
}

fn accept_loop(listener: UnixListener, app: tauri::AppHandle) {
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let app = app.clone();
                // Thread per connection: a 5-minute companion.send must not
                // queue windows.list behind it. Never the UI thread.
                let _ = std::thread::Builder::new()
                    .name("orbitty-control-conn".into())
                    .spawn(move || handle_conn(s, app));
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

#[derive(Deserialize)]
struct Request {
    v: Option<u32>,
    id: Option<Value>,
    token: Option<String>,
    tool: Option<String>,
    args: Option<Value>,
    /// Top-level caller. Not read from `args`, so a tool argument cannot
    /// impersonate the socket client. Missing or blank becomes `"socket"`.
    #[serde(default)]
    caller: Option<String>,
}

fn claim_origin_from(raw: Option<&str>) -> crate::claim_front::ClaimOrigin {
    let trimmed = raw.unwrap_or("").trim();
    let name = if trimmed.is_empty() {
        "socket".to_string()
    } else {
        trimmed.chars().take(128).collect()
    };
    crate::claim_front::ClaimOrigin::Agent(name)
}

/// Claim-caller pins live here, not at the tail of `mod tests`, so a
/// later append in that module (kanban open-link) does not collide.
#[cfg(test)]
mod claim_caller_tests {
    use super::*;

    fn strip_rust_comments(src: &str) -> String {
        let chars: Vec<char> = src.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '"' {
                out.push('"');
                i += 1;
                while i < chars.len() {
                    let c = chars[i];
                    out.push(c);
                    i += 1;
                    if c == '\\' && i < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                        continue;
                    }
                    if c == '"' {
                        break;
                    }
                }
                continue;
            }
            if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                i += 2;
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                if i + 1 < chars.len() {
                    i += 2;
                }
                continue;
            }
            out.push(chars[i]);
            i += 1;
        }
        out
    }

    /// T8. Caller is the top-level request field. Claim arms never mint User.
    #[test]
    fn claim_caller_is_top_level_only() {
        let req: Request = serde_json::from_str(
            r#"{"v":1,"tool":"claim.undo","caller":"  mcp:cursor:9  ","args":{"caller":"spoof","projectId":"p"}}"#,
        )
        .unwrap();
        assert_eq!(
            claim_origin_from(req.caller.as_deref()),
            crate::claim_front::ClaimOrigin::Agent("mcp:cursor:9".into())
        );
        assert_eq!(req.args.unwrap()["caller"], "spoof");

        let missing: Request =
            serde_json::from_str(r#"{"tool":"claim.undo","args":{"caller":"spoof"}}"#).unwrap();
        assert_eq!(
            claim_origin_from(missing.caller.as_deref()),
            crate::claim_front::ClaimOrigin::Agent("socket".into())
        );

        let empty: Request =
            serde_json::from_str(r#"{"caller":"   ","tool":"claim.front"}"#).unwrap();
        assert_eq!(
            claim_origin_from(empty.caller.as_deref()),
            crate::claim_front::ClaimOrigin::Agent("socket".into())
        );

        assert_eq!(
            claim_origin_from(Some("user")),
            crate::claim_front::ClaimOrigin::Agent("user".into())
        );

        let long = "y".repeat(200);
        match claim_origin_from(Some(&long)) {
            crate::claim_front::ClaimOrigin::Agent(s) => assert_eq!(s.chars().count(), 128),
            crate::claim_front::ClaimOrigin::User => panic!("caller must stay Agent"),
        }

        let stripped = strip_rust_comments(include_str!("control.rs"));
        // Newline anchor: this module sits above `run_tool`, so a bare
        // `fn run_tool(` would hit the string in this test first.
        let start = stripped.find("\nfn run_tool(").expect("run_tool");
        let body = &stripped[start..];
        let claim_at = body.find("\"claim.").expect("claim arm");
        let end = body[claim_at..]
            .find("\"task.undo\"")
            .expect("task.undo follows claim arms");
        let region = &body[claim_at..claim_at + end];
        assert!(
            !region.contains("ClaimOrigin::User"),
            "claim arms must not construct a User origin:\n{region}"
        );
    }
}

/// GO-ORBITTY-COMMAND-PARITY tier C, the socket half. A caller that stamps
/// itself `mcp:` gets the same refusal the adapter gives, before any handler
/// runs. Every other caller (orbittyctl, tray, UI) is untouched.
#[cfg(test)]
mod parity_deny_tests {
    use super::*;

    fn denied(tool: &str, args: Value) -> String {
        agent_denied(tool, &args).unwrap_or_else(|| panic!("{tool} must be refused"))
    }

    fn allowed_tool(tool: &str, args: Value) {
        assert_eq!(agent_denied(tool, &args), None, "{tool} {args}");
    }

    #[test]
    fn only_the_mcp_stamp_is_an_agent() {
        assert!(mcp_caller(Some("mcp:pi:1234")));
        assert!(mcp_caller(Some("  mcp:cursor:7 ")));
        assert!(!mcp_caller(None));
        assert!(!mcp_caller(Some("")));
        assert!(!mcp_caller(Some("ctl")));
        assert!(!mcp_caller(Some("user")));
        assert!(!mcp_caller(Some("socket")));
        assert!(!mcp_caller(Some("xmcp:pi:1")));
    }

    #[test]
    fn every_tier_c_verb_is_refused_for_an_agent() {
        for verb in AGENT_DENY_VERBS {
            let why = denied(*verb, json!({}));
            assert!(why.starts_with("kept off for agents: "), "{verb}: {why}");
            assert!(why.contains(verb), "{verb}: {why}");
        }
        // The verbs an agent keeps: the door is wide for board work.
        for verb in [
            "kanban.add",
            "kanban.move",
            "needed.open",
            "needed.answer",
            "project.add",
            "go.start",
            "flags.list",
            "flags.set",
            "gate.status",
            "history.rewind",
        ] {
            allowed_tool(verb, json!({}));
        }
    }

    #[test]
    fn agent_add_refuses_full_auto_and_keeps_the_other_presets() {
        // Every spelling agent_add would store as full-auto is refused, not
        // just the exact string: the row would be full-auto either way.
        for raw in [
            "full-auto",
            "full_auto",
            "fullauto",
            "Full-Auto",
            "FULL_AUTO",
            "FullAuto",
            "full-auto\n",
        ] {
            let why = denied(
                "agent.add",
                json!({ "name": "x", "harness": "pi", "permissions": raw }),
            );
            assert!(why.contains("full-auto"), "{raw:?}: {why}");
        }
        // Surrounding whitespace is not a different preset.
        for raw in [" full-auto", "full-auto ", "\tfull_auto  "] {
            denied(
                "agent.add",
                json!({ "name": "x", "harness": "pi", "permissions": raw }),
            );
        }
        allowed_tool("agent.add", json!({ "name": "x", "harness": "pi" }));
        for raw in [
            "read-only",
            "workspace-write",
            "workspace_write",
            " READ-ONLY ",
            "Workspace_Write",
        ] {
            allowed_tool(
                "agent.add",
                json!({ "name": "x", "harness": "pi", "permissions": raw }),
            );
        }
    }

    /// One reader, not two: the deny agrees with the normalizer that stores
    /// the row, so no future spelling can be full-auto on one side only.
    #[test]
    fn agent_add_deny_agrees_with_normalize_permissions() {
        for raw in [
            "",
            "nope",
            "read-only",
            "workspace-write",
            "workspace_write",
            "full-auto",
            "full_auto",
            "fullauto",
            "FULLAUTO",
            "Full_Auto",
            " full-auto ",
        ] {
            let stored = crate::agents::normalize_permissions(Some(raw));
            let refused = agent_denied(
                "agent.add",
                &json!({ "name": "x", "harness": "pi", "permissions": raw }),
            )
            .is_some();
            assert_eq!(refused, stored == "full-auto", "{raw:?} stores {stored}");
        }
    }

    #[test]
    fn herdr_jump_refuses_typing_and_keeps_observe() {
        let why = denied("herdr.jump", json!({ "card": "c1", "observe": false }));
        assert!(why.contains("observe false"), "{why}");
        allowed_tool("herdr.jump", json!({ "card": "c1" }));
        allowed_tool("herdr.jump", json!({ "card": "c1", "observe": true }));
    }

    #[test]
    fn flags_set_refuses_the_kill_switches_and_keeps_the_rest() {
        for id in AGENT_DENY_FLAGS {
            let why = denied("flags.set", json!({ "id": *id, "on": true }));
            assert!(why.contains(*id), "{id}: {why}");
        }
        for id in crate::flags::MANUAL_ONLY {
            let why = denied("flags.set", json!({ "id": *id, "on": false }));
            assert!(why.contains(*id), "{id}: {why}");
        }
        allowed_tool("flags.set", json!({ "id": "event_seq", "on": true }));
        // The whole manual-only list is refused even when it is not repeated here.
        assert!(crate::flags::MANUAL_ONLY.contains(&"net_guard"));
        let why = denied("flags.set", json!({ "id": "thread_mirror", "on": true }));
        assert!(why.contains("thread_mirror"), "{why}");
    }

    #[test]
    fn agent_doors_cannot_pull_threads_or_resume_holds() {
        for verb in ["thread.pull", "hold.send", "hold.resume"] {
            let why = denied(verb, json!({}));
            assert!(why.contains(verb), "{verb}: {why}");
            assert!(caller_seat_denied(
                None,
                Some("mcp:pi:1"),
                verb,
                &json!({})
            )
            .is_some());
        }
        let commander = seats::Seat {
            seat_id: "s-1".into(),
            agent_name: "T".into(),
            role: seats::SeatRole::Commander,
            token_sha256: "ab".into(),
            bound_parent_app: None,
            elevated_access: true,
            created_at: 0,
            last_seen_at: 0,
            last_pid: None,
            last_parent_app: None,
            led_state: None,
            led_line: None,
            mismatch_alert: None,
        };
        for verb in ["thread.pull", "hold.send", "hold.resume"] {
            assert!(
                caller_seat_denied(Some(&commander), Some("socket"), verb, &json!({})).is_some(),
                "{verb}"
            );
        }
        assert!(caller_seat_denied(
            Some(&commander),
            Some("socket"),
            "flags.set",
            &json!({ "id": "thread_mirror", "on": true })
        )
        .is_some());
        assert!(needed_answer_denied_for_agent(
            true,
            Some("Companion-proposed Action\nname: ping\ncommand: echo pong\n")
        ));
        assert!(!needed_answer_denied_for_agent(false, Some("Companion-proposed Action")));
        assert!(!needed_answer_denied_for_agent(true, Some("plain needed")));
        assert_eq!(NEEDED_ACTION_HUMAN_ONLY, "Only the human in Orbitty can approve a Companion-proposed Action.");
    }

    #[test]
    fn history_confirms_are_refused_and_the_plan_reads_are_not() {
        for tool in ["history.rewind", "history.repair", "history.keep"] {
            let why = denied(tool, json!({ "to": "423", "confirm": true }));
            assert!(why.contains("confirm"), "{tool}: {why}");
            allowed_tool(tool, json!({ "to": "423" }));
            allowed_tool(tool, json!({ "to": "423", "confirm": false }));
        }
    }

    /// 61b: every new board write is write-class (denied under `read`, allowed
    /// under `full`), every new read is read-safe, and none of them is tier C.
    #[test]
    fn parity_61b_writes_are_full_only_and_reads_are_read_safe() {
        for verb in [
            "kanban.nest",
            "kanban.unnest",
            "kanban.title",
            "kanban.planet",
            "kanban.due",
            "kanban.tag",
            "kanban.subtask",
            "kanban.rating",
            // 62: the in-column lane move. Write-class, like the rest.
            "kanban.order",
            "needed.later",
            "needed.skip",
        ] {
            assert!(!read_ok(verb), "{verb} must not be read-class");
            assert!(!allowed(&Acl::Read, verb), "{verb} is denied under read");
            assert!(allowed(&Acl::Full, verb), "{verb} needs full");
            allowed_tool(verb, json!({}));
        }
        for verb in ["links.approvals", "yard.status", "soul.get"] {
            assert!(read_ok(verb), "{verb} is a read");
            assert!(allowed(&Acl::Read, verb), "{verb} is read-safe");
            assert!(allowed(&Acl::Companion, verb), "{verb} for the companion profile");
            assert!(allowed(&Acl::Full, verb), "{verb}");
            allowed_tool(verb, json!({}));
        }
        // kanban.add keeps its write class; the new parent arg rides it.
        assert!(!read_ok("kanban.add"));
        assert!(!allowed(&Acl::Read, "kanban.add"));

        // The handoff doors move a card or set a fallback, so they are
        // writes: a read or companion caller is refused before a handler
        // runs, and `full` is enough. An agent keeps them (no launch).
        for verb in ["agent.backup", "agent.handoff"] {
            assert!(!read_ok(verb), "{verb} must not be read-class");
            assert!(!allowed(&Acl::Read, verb), "{verb} is denied under read");
            assert!(!allowed(&Acl::Companion, verb), "{verb} is write-class");
            assert!(allowed(&Acl::Full, verb), "{verb} needs full");
            allowed_tool(verb, json!({}));
        }
    }

    /// 61b FIX1: `parent` on `kanban.add` is a parity row. A hand-built call
    /// from an MCP caller with the flag off drops it; `ctl:` keeps it.
    #[test]
    fn kanban_add_parent_rides_the_parity_flag() {
        // mcp caller, flag off: dropped, the old un-nested mint.
        let mut args = json!({ "title": "T", "parent": "c-p" });
        drop_parity_parent("kanban.add", &mut args, Some("mcp:pi:1234"), || false);
        assert_eq!(args, json!({ "title": "T" }));
        // mcp caller, flag on: it is listed, so it is applied.
        let mut args = json!({ "title": "T", "parent": "c-p" });
        drop_parity_parent("kanban.add", &mut args, Some(" mcp:cursor:7 "), || true);
        assert_eq!(args["parent"], json!("c-p"));
        // orbittyctl always applies it, flag on or off.
        for parity in [true, false] {
            let mut args = json!({ "title": "T", "parent": "c-p" });
            drop_parity_parent("kanban.add", &mut args, Some("ctl:4242"), || parity);
            assert_eq!(args["parent"], json!("c-p"), "ctl parity {parity}");
            // No caller at all (tray, UI) is not an MCP caller either.
            let mut args = json!({ "title": "T", "parent": "c-p" });
            drop_parity_parent("kanban.add", &mut args, None, || parity);
            assert_eq!(args["parent"], json!("c-p"), "no caller parity {parity}");
        }
        // Other tools' `parent` (kanban.nest) is not this flag's business,
        // and a call that is not kanban.add never reads the flag.
        let mut args = json!({ "id": "c-a", "parent": "c-b" });
        drop_parity_parent("kanban.nest", &mut args, Some("mcp:pi:1"), || {
            panic!("the flag is not read for another tool")
        });
        assert_eq!(args["parent"], json!("c-b"));
        let mut args = json!({ "title": "T", "parent": "c-p" });
        drop_parity_parent("kanban.add", &mut args, Some("ctl:1"), || {
            panic!("the flag is not read for a non-MCP caller")
        });
        assert_eq!(args["parent"], json!("c-p"));
        // The gate sits above dispatch and before the handler.
        let src = include_str!("control.rs");
        let body = &src[src.find("\nfn dispatch(").expect("dispatch")..];
        let gate = body.find("drop_parity_parent(").expect("parity parent gate");
        let run = body.find("run_tool(").expect("run_tool call");
        assert!(gate < run, "the gate runs before the handler");
    }

    /// The refusal sits above dispatch, so a tier-C verb reaches no handler.
    #[test]
    fn the_deny_sits_above_dispatch() {
        let src = include_str!("control.rs");
        let at = src.find("\nfn dispatch(").expect("dispatch");
        let body = &src[at..];
        let deny = body
            .find("caller_seat_denied(")
            .or_else(|| body.find("agent_denied("))
            .expect("deny hook");
        let run = body.find("run_tool(").expect("run_tool call");
        assert!(deny < run, "the agent deny runs before the handler");
        assert!(body.contains("ERR_DENIED, &reason"), "the refusal is code 4");
        assert!(
            body.contains("seat.is_some() || mcp_caller(caller.as_deref())")
                || body.contains("caller_seat_denied(seat.as_ref(), caller.as_deref()"),
            "seat tokens without mcp: still hit role and agent deny"
        );
    }
}

fn reply_ok(id: &Value, data: Value) -> Value {
    json!({ "v": 1, "id": id, "ok": true, "data": data })
}

fn reply_err(id: &Value, code: i32, msg: &str) -> Value {
    json!({ "v": 1, "id": id, "ok": false, "code": code, "error": msg })
}

#[derive(Clone, Default)]
struct ConnInfo {
    peer_pid: Option<i32>,
    parent_app: Option<String>,
}

#[cfg(target_os = "macos")]
mod peer {
    use super::*;
    use std::os::fd::AsRawFd;

    const SOL_LOCAL: i32 = 0;
    const LOCAL_PEERPID: i32 = 2;
    const PROC_PIDTBSDINFO: i32 = 3;

    #[link(name = "proc")]
    extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut u8, buffersize: i32) -> i32;
        fn proc_pidpath(pid: i32, buffer: *mut u8, buffersize: u32) -> i32;
    }
    extern "C" {
        fn getsockopt(
            socket: i32,
            level: i32,
            name: i32,
            option_value: *mut std::ffi::c_void,
            option_len: *mut u32,
        ) -> i32;
    }

    pub fn peer_pid(stream: &UnixStream) -> Option<i32> {
        let mut pid: i32 = 0;
        let mut len: u32 = std::mem::size_of::<i32>() as u32;
        let rc = unsafe {
            getsockopt(
                stream.as_raw_fd(),
                SOL_LOCAL,
                LOCAL_PEERPID,
                &mut pid as *mut i32 as *mut std::ffi::c_void,
                &mut len,
            )
        };
        if rc == 0 && pid > 0 {
            Some(pid)
        } else {
            None
        }
    }

    fn pid_path(pid: i32) -> Option<String> {
        let mut buf = [0u8; 4096];
        let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr(), buf.len() as u32) };
        if n <= 0 {
            return None;
        }
        let n = n as usize;
        let bytes = if n < buf.len() { &buf[..n] } else { &buf };
        std::str::from_utf8(bytes).ok().map(|s| s.to_string())
    }

    fn pid_ppid(pid: i32) -> Option<i32> {
        let mut buf = [0u8; 512];
        let n = unsafe {
            proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, buf.as_mut_ptr(), buf.len() as i32)
        };
        if n < 20 {
            return None;
        }
        let ppid = u32::from_ne_bytes(buf[16..20].try_into().ok()?);
        Some(ppid as i32)
    }

    pub fn parent_app(pid: i32) -> Option<String> {
        seats::resolve_parent_app(pid, pid_path, pid_ppid)
    }
}

fn conn_info(stream: &UnixStream) -> ConnInfo {
    #[cfg(target_os = "macos")]
    {
        let peer_pid = peer::peer_pid(stream);
        let parent_app = peer_pid.and_then(peer::parent_app);
        ConnInfo {
            peer_pid,
            parent_app,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = stream;
        ConnInfo {
            peer_pid: None,
            parent_app: None,
        }
    }
}

thread_local! {
    static CONN: std::cell::RefCell<ConnInfo> = std::cell::RefCell::new(ConnInfo {
        peer_pid: None,
        parent_app: None,
    });
}

fn handle_conn(stream: UnixStream, app: tauri::AppHandle) {
    let info = conn_info(&stream);
    CONN.with(|c| *c.borrow_mut() = info);
    let reply = match read_request(&stream) {
        Ok(req) => crate::state::with_actor("ctl", || dispatch(&app, req)),
        Err((code, msg)) => reply_err(&Value::Null, code, &msg),
    };
    let mut line = serde_json::to_string(&reply).unwrap_or_else(|_| {
        r#"{"v":1,"id":null,"ok":false,"code":1,"error":"serialize reply"}"#.to_string()
    });
    line.push('\n');
    let mut w = &stream;
    let _ = w.write_all(line.as_bytes());
    let _ = w.flush();
}

/// One request = one line of JSON, capped at 1 MiB (requests are tiny;
/// the cap keeps a broken client from streaming forever).
fn read_request(stream: &UnixStream) -> Result<Request, (i32, String)> {
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(1 << 20));
    reader
        .read_line(&mut line)
        .map_err(|e| (ERR_OTHER, format!("read: {e}")))?;
    let line = line.trim();
    if line.is_empty() {
        return Err((ERR_OTHER, "empty request".into()));
    }
    serde_json::from_str(line).map_err(|e| (ERR_OTHER, format!("bad request JSON: {e}")))
}

/// Configured token, if any: env wins over the file. Empty after trim =
/// not configured.
fn configured_token(dir: &Path) -> Option<String> {
    if let Ok(t) = std::env::var("ORBITTY_CONTROL_TOKEN") {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    std::fs::read_to_string(dir.join("control.token"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

enum Acl {
    Full,
    Companion,
    Read,
    Custom(Vec<String>),
}

/// Missing control.json = full (spec default). Present but unreadable /
/// malformed = fail closed.
fn load_acl(dir: &Path) -> Result<Acl, String> {
    let f = dir.join("control.json");
    if !f.exists() {
        return Ok(Acl::Full);
    }
    let raw = std::fs::read_to_string(&f).map_err(|e| format!("read {}: {e}", f.display()))?;
    let v: Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", f.display()))?;
    if let Some(p) = v.get("profile").and_then(|x| x.as_str()) {
        return match p {
            "full" => Ok(Acl::Full),
            "companion" => Ok(Acl::Companion),
            "read" => Ok(Acl::Read),
            other => Err(format!("control.json: unknown profile {other:?}")),
        };
    }
    if let Some(arr) = v.get("allow").and_then(|x| x.as_array()) {
        return Ok(Acl::Custom(
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect(),
        ));
    }
    Err("control.json: need \"profile\" or \"allow\"".into())
}

// The write tools (kanban.add / kanban.move /
// needed.open / log.append) are deliberately NOT here and not companion.* —
// `read` and `companion` profiles deny them (4); only `full` or a named
// `custom` entry allows a write. project.add /
// project.rm / project.rename ride the same rule.
// kanban.notes too.
const READ_TOOLS: &[&str] = &[
    "app.status",
    "app.accessibility_status",
    "windows.list",
    "packs.list",
    "companion.agents",
    "state.get",
    // The list is the read face of the file.
    "action.list",
    // The roster is the read face; add / rm /
    // pin / pickup / backup / handoff / kanban.assign /
    // kanban.assign_window stay write-class.
    "agent.list",
    "shift.status",
    "relay.status",
    // Hang readout: armed while the companion window is focused.
    "gate.status",
    // Hang route names only. route.run stays write-class
    // (full / named custom). The companion profile's prefix is
    // companion.*, so it does not reach route.run.
    "route.table",
    "route.classify",
    // Plans folder and GO status are reads. Setting them, sealing,
    // and migrate --apply stay write-class (full / named custom).
    "settings.plans_dir",
    "settings.runner",
    "go.status",
    "go.run_status",
    "go.run_result",
    "go.runner_get",
    "plans.migrate",
    "rail.state",
    // history.checkpoint writes a file and a 426 line, so it stays off,
    // as do history.rewind / repair / keep.
    "history.list",
    "history.drift",
    // Local replay cursor. Flag off answers {"enabled":false}.
    "events.since",
    "tabbity.hello",
    "tabbity.planets",
    // The list is the read face. flags.set stays write-class (socket only).
    "flags.list",
    // Archive reads. companion.roll stays write-class (manual_test only).
    "companion.archive_tail",
    "companion.resets",
    "companion.recall",
    "companion.rule_list",
    "companion.get",
    "companion.links",
    "companion.wake",
    "companion.zoom",
    "herdr.status",
    "herdr.peek",
    "seat.outcomes",
    // 61b reads. The card edits (nest / unnest / title / planet / due / tag /
    // subtask / rating, needed later / skip) stay write-class.
    "links.approvals",
    "yard.status",
    "soul.get",
    "wake.list",
    "wake.inbox",
    "wake.status",
    "wake.resume",
    "brain.read",
];

// Stars reads join this list in `read_ok` via stars_ctl::is_read.
// Their writes (checkin.set, log.set, journal.append, …) stay off it.

pub(crate) fn read_ok(tool: &str) -> bool {
    READ_TOOLS.contains(&tool) || stars_ctl::is_read(tool)
}

/// Companion profile must not write a rule or drop a pin. Propose stays allowed.
fn companion_model_cannot_write(tool: &str) -> bool {
    matches!(
        tool,
        "companion.rule_set"
            | "companion.rule_rm"
            | "companion.rule_accept"
            | "companion.tags_unpin"
    )
}

/// Classify only. No NLP keyword door: a line is chat unless an explicit
/// `todo:` / `GO-` intercept or a named Action will answer locally.
fn route_classify_value(line: &str) -> Value {
    json!({
        "tool": Value::Null,
        "chat": true,
        "line": line,
    })
}

/// GO-ORBITTY-COMMAND-PARITY tier C. These stay off for an agent door, so one
/// agent cannot seal a GO, kill a planet, launch a Verify, or stop every cook.
/// The shape is the top-level `caller`: orbitty-mcp sends
/// `mcp:<client>:<pid>`; orbittyctl, the tray, and the UI never carry that
/// prefix, so Matt keeps every command. The refusal is the same whether or
/// not flag `mcp_parity` is on — it only removes footguns.
const AGENT_DENY_VERBS: &[&str] = &[
    "flags.auto",
    "gate.inject",
    "go.runner_set",
    "go.seal",
    "hold.resume",
    "hold.send",
    "plans.migrate_apply",
    "project.rm",
    "relay.off",
    "relay.on",
    "relay.replica",
    "settings.plans_dir_set",
    "settings.runner_set",
    "thread.pull",
    "verify.close",
];

/// Flags only Matt flips: the whole manual-only list plus the kill switches.
/// `mcp_parity` itself is here, so an agent cannot list its own new tools.
const AGENT_DENY_FLAGS: &[&str] = &[
    "ax_safe",
    "card_blockers",
    "go_start",
    "herdr_core",
    "mcp_parity",
    "net_guard",
    "tabbity_bridge",
    "thread_mirror",
];

/// True when the top-level `caller` is the MCP adapter's own stamp.
fn mcp_caller(raw: Option<&str>) -> bool {
    raw.unwrap_or("").trim().starts_with("mcp:")
}

fn off_for_agents(what: &str) -> String {
    format!("kept off for agents: {what}")
}

const NEEDED_ACTION_HUMAN_ONLY: &str =
    "Only the human in Orbitty can approve a Companion-proposed Action.";

fn needed_answer_denied_for_agent(from_agent: bool, needed_why: Option<&str>) -> bool {
    from_agent
        && needed_why
            .unwrap_or("")
            .starts_with("Companion-proposed Action")
}

/// The 61a flag. One reader, so the adapter's tool list and this socket agree.
fn parity_on(app: &tauri::AppHandle) -> bool {
    crate::flags::on(app, "mcp_parity")
}

/// `kanban.add` carries one optional argument that arrived with the parity
/// rows: `parent`. An MCP caller whose app has `mcp_parity` off does not see
/// it in the tool list, so a hand-built call drops it here instead of minting
/// a nested card the caller could not have asked for. Every other caller
/// (orbittyctl's `ctl:<pid>`, the tray, the UI) keeps it.
fn drop_parity_parent(
    tool: &str,
    args: &mut Value,
    caller: Option<&str>,
    parity: impl FnOnce() -> bool,
) {
    if tool != "kanban.add" || !mcp_caller(caller) {
        return;
    }
    if parity() {
        return;
    }
    if let Some(obj) = args.as_object_mut() {
        obj.remove("parent");
    }
}

/// `None` = the MCP caller may have it. `Some(reason)` = ERR_DENIED before
/// dispatch, so the verb writes nothing and the argument never reaches a
/// handler. orbittyctl reaches all of these unchanged.
fn agent_denied(tool: &str, args: &Value) -> Option<String> {
    if AGENT_DENY_VERBS.contains(&tool) {
        return Some(off_for_agents(tool));
    }
    let flag_id = || {
        args.get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    };
    match tool {
        // No spellings of our own: the deny asks the same normalizer that
        // agent_add stores, so `full_auto`, `FullAuto`, and a padded value
        // are the same row and the same refusal. Anything else normalizes to
        // read-only (or the preset it names) and passes.
        "agent.add" => {
            let raw = args.get("permissions").and_then(Value::as_str);
            (crate::agents::normalize_permissions(raw) == "full-auto")
                .then(|| off_for_agents("agent.add permissions full-auto"))
        }
        "herdr.jump" => matches!(args.get("observe").and_then(Value::as_bool), Some(false))
            .then(|| off_for_agents("herdr.jump observe false")),
        "flags.set" => {
            let id = flag_id();
            (crate::flags::MANUAL_ONLY.contains(&id.as_str())
                || AGENT_DENY_FLAGS.contains(&id.as_str()))
            .then(|| off_for_agents(&format!("flags.set {id}")))
        }
        "history.rewind" | "history.repair" | "history.keep" => matches!(
            args.get("confirm").and_then(Value::as_bool),
            Some(true)
        )
        .then(|| off_for_agents(&format!("{tool} confirm"))),
        _ => None,
    }
}

fn caller_seat_denied(
    seat: Option<&seats::Seat>,
    caller: Option<&str>,
    tool: &str,
    args: &Value,
) -> Option<String> {
    if !(seat.is_some() || mcp_caller(caller)) {
        return None;
    }
    if let Some(reason) = agent_denied(tool, args) {
        let elevated_history = seat.is_some_and(|s| {
            s.role == seats::SeatRole::Commander
                && s.elevated_access
                && matches!(tool, "history.rewind" | "history.repair" | "history.keep")
        });
        if !elevated_history {
            return Some(reason);
        }
    }
    if let Some(s) = seat {
        if let Some(reason) = seats::role_denied(s, tool, args, read_ok(tool)) {
            return Some(reason);
        }
    }
    None
}

fn allowed(acl: &Acl, tool: &str) -> bool {
    match acl {
        // Full = the whole v0 list; unknown names still bounce at dispatch.
        Acl::Full => true,
        Acl::Read => read_ok(tool),
        Acl::Companion => {
            // Spark lists and runs pre-existing named recipes
            // (action.list / action.run) — never a raw shell, never rm.
            // The model cannot silently mint shell actions (action.add).
            // Rule writes and unpin are user verbs (Full / orbittyctl).
            // The model may propose; it may not set, rm, accept, or unpin.
            !companion_model_cannot_write(tool)
                && (read_ok(tool)
                    || tool.starts_with("companion.")
                    || tool.starts_with("wake.")
                    || tool.starts_with("brain.")
                    || tool == "action.run")
        }
        // A custom entry names a tool exactly, or a whole prefix with a
        // trailing `*` (e.g. "action.*" reaches all four action tools).
        Acl::Custom(list) => list.iter().any(|t| match t.strip_suffix('*') {
            Some(prefix) => tool.starts_with(prefix),
            None => t == tool,
        }),
    }
}

fn dispatch(app: &tauri::AppHandle, req: Request) -> Value {
    let conn_store = CONN.with(|c| c.borrow().clone());
    let conn = &conn_store;
    let id = req.id.unwrap_or(Value::Null);
    if let Some(v) = req.v {
        if v != 1 {
            return reply_err(&id, ERR_OTHER, &format!("unsupported protocol v{v}"));
        }
    }
    let tool = req.tool.unwrap_or_default();
    if tool.is_empty() {
        return reply_err(&id, ERR_OTHER, "missing tool");
    }

    let dir = match control_dir(app) {
        Ok(d) => d,
        Err(e) => return reply_err(&id, ERR_OTHER, &e),
    };
    let got = req.token.as_deref().map(str::trim).unwrap_or("");
    let caller_mcp = mcp_caller(req.caller.as_deref());
    let seat_shaped = seats::is_seat_token(got);
    let pair_tool = tool == seats::PAIR_REQUEST || tool == seats::PAIR_STATUS;
    let mut seat = None;
    if caller_mcp || seat_shaped {
        if pair_tool {
            // Unpaired Path B handshake only.
        } else {
            let Some(found) = seats::authenticate(&dir, got) else {
                return reply_err(&id, ERR_AUTH, "auth failed: valid seat token required");
            };
            match seats::touch_and_bind(
                &dir,
                &found.seat_id,
                conn.peer_pid,
                conn.parent_app.as_deref(),
            ) {
                Ok((updated, Some(alert))) => {
                    let _ = crate::event_log::append_best(
                        app,
                        "seat-parent-mismatch",
                        None,
                        None,
                        Some("seat"),
                        true,
                        &json!({
                            "seatId": updated.seat_id,
                            "expectedParentApp": alert.expected_parent_app,
                            "actualParentApp": alert.actual_parent_app,
                            "pid": alert.pid,
                        }),
                    );
                    let _ = app.emit(
                        "seat:parent-mismatch",
                        json!({
                            "seatId": updated.seat_id,
                            "agentName": updated.agent_name,
                            "expectedParentApp": alert.expected_parent_app,
                            "actualParentApp": alert.actual_parent_app,
                            "pid": alert.pid,
                        }),
                    );
                    return reply_err(
                        &id,
                        ERR_AUTH,
                        &format!(
                            "parent-app mismatch: seat bound to {}, call came from {} (pid {}). Trust the new app or revoke the seat in Settings > Connected Agents",
                            alert.expected_parent_app,
                            alert.actual_parent_app,
                            alert.pid
                        ),
                    );
                }
                Ok((updated, None)) => seat = Some(updated),
                Err(e) => return reply_err(&id, ERR_OTHER, &e),
            }
        }
    } else if !pair_tool {
        if !control_token_ok(&dir, got) {
            return reply_err(&id, ERR_AUTH, "auth failed: valid token required");
        }
    }
    let acl = match load_acl(&dir) {
        Ok(a) => a,
        Err(e) => return reply_err(&id, ERR_DENIED, &e),
    };
    if !pair_tool && !allowed(&acl, &tool) {
        return reply_err(
            &id,
            ERR_DENIED,
            &format!("tool {tool:?} denied by control.json"),
        );
    }
    // go.seal is Matt-only: profile full, plus a confirm flag in the handler.
    if tool == "go.seal" && !matches!(acl, Acl::Full) {
        return reply_err(&id, ERR_DENIED, "go.seal requires profile full");
    }

    let caller = req.caller.clone();
    let mut args = req.args.unwrap_or(Value::Null);
    // Tier C + seat roles, before dispatch: a seat token without an mcp:
    // caller prefix still hits agent_denied and role_denied.
    if let Some(reason) = caller_seat_denied(seat.as_ref(), caller.as_deref(), &tool, &args) {
        return reply_err(&id, ERR_DENIED, &reason);
    }
    if pair_tool {
        return match run_seat_handshake(app, &dir, &tool, &args, conn) {
            Ok(data) => reply_ok(&id, data),
            Err((code, msg)) => reply_err(&id, code, &msg),
        };
    }
    if tool == seats::SEAT_LED {
        let Some(s) = seat.as_ref() else {
            return reply_err(&id, ERR_AUTH, "seat.led requires a bound seat token");
        };
        let state = match args.get("state").and_then(Value::as_str) {
            Some(v) => v,
            None => return reply_err(&id, ERR_OTHER, "missing arg \"state\""),
        };
        let line = args.get("line").and_then(Value::as_str);
        return match seats::set_led(&dir, &s.seat_id, state, line) {
            Ok(updated) => {
                let _ = app.emit("seat:changed", json!({ "seatId": updated.seat_id }));
                reply_ok(&id, seats::public_seat(&updated))
            }
            Err(e) => reply_err(&id, ERR_OTHER, &e),
        };
    }
    // 61b: `parent` on kanban.add is a parity row. The adapter only lists it
    // with the flag on, so a hand-built call from an MCP caller with the flag
    // off must not reach it either. orbittyctl (`ctl:<pid>`) always applies it.
    // The flag read is lazy: no other request touches the flags file here.
    drop_parity_parent(&tool, &mut args, caller.as_deref(), || parity_on(app));
    let origin = claim_origin_from(caller.as_deref());
    let from_agent = seat.is_some() || mcp_caller(caller.as_deref());
    match run_tool(app, &tool, &args, &origin, from_agent) {
        Ok(data) => {
            let data = if seat.as_ref().is_some_and(|s| s.role == seats::SeatRole::Crew) {
                let st = crate::state::load_state(app).ok();
                crew_privacy_redact(&tool, data, st.as_ref())
            } else {
                data
            };
            if seat.as_ref().is_some_and(|s| s.role == seats::SeatRole::Commander)
                && tool != "flags.list"
            {
                let _ = app.emit(
                    "seat:connected",
                    json!({
                        "seatId": seat.as_ref().map(|s| s.seat_id.clone()),
                        "agentName": seat.as_ref().map(|s| s.agent_name.clone()),
                        "role": "commander",
                    }),
                );
            }
            reply_ok(&id, data)
        }
        Err((code, msg)) => reply_err(&id, code, &msg),
    }
}

fn run_seat_handshake(
    app: &tauri::AppHandle,
    dir: &Path,
    tool: &str,
    args: &Value,
    conn: &ConnInfo,
) -> Result<Value, (i32, String)> {
    match tool {
        t if t == seats::PAIR_REQUEST => {
            let name = args
                .get("agentName")
                .or_else(|| args.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let req = seats::pair_request(
                dir,
                name,
                conn.peer_pid,
                conn.parent_app.clone(),
            )
            .map_err(tool_err)?;
            let listed = seats::list_public(dir).unwrap_or(json!({}));
            let payload = json!({
                "requestId": req.request_id,
                "agentName": req.agent_name,
                "parentApp": req.parent_app,
                "pid": req.pid,
                "createdAt": req.created_at,
                "expiresAt": req.expires_at,
                "currentCommander": listed.get("currentCommander").cloned().unwrap_or(Value::Null),
            });
            let still_pending = listed
                .get("pending")
                .and_then(|p| p.as_array())
                .map(|arr| {
                    arr.iter().any(|p| {
                        p.get("requestId").and_then(|v| v.as_str())
                            == Some(req.request_id.as_str())
                    })
                })
                .unwrap_or(false);
            if still_pending {
                let _ = app.emit("seat:pair-request", payload.clone());
                let _ = crate::panes::show_pair_surface(app);
            }
            Ok(payload)
        }
        t if t == seats::PAIR_STATUS => {
            let rid = arg_str(args, "requestId").or_else(|_| arg_str(args, "id"))?;
            let agent_name = arg_opt(args, "agentName");
            seats::pair_status(
                dir,
                &rid,
                conn.peer_pid,
                agent_name.as_deref(),
                conn.parent_app.as_deref(),
            )
            .map_err(tool_err)
        }
        _ => Err((ERR_OTHER, format!("unknown seat handshake {tool}"))),
    }
}

fn arg_str(args: &Value, key: &str) -> Result<String, (i32, String)> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| (ERR_OTHER, format!("missing arg {key:?}")))
}

fn arg_usize(args: &Value, key: &str, default: usize) -> usize {
    let Some(v) = args.get(key) else {
        return default;
    };
    if let Some(n) = v.as_u64() {
        return n as usize;
    }
    v.as_str()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(default)
}

/// Optional string arg: absent / non-string / blank-after-trim = None.
fn arg_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn tag_names(args: &Value) -> Result<Vec<String>, (i32, String)> {
    if let Some(arr) = args.get("names").and_then(Value::as_array) {
        let names: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect();
        if names.is_empty() {
            return Err((ERR_OTHER, "companion.tags_propose: need names".into()));
        }
        return Ok(names);
    }
    let raw = arg_str(args, "names")?;
    let names: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if names.is_empty() {
        return Err((ERR_OTHER, "companion.tags_propose: need names".into()));
    }
    Ok(names)
}

/// `kanban.add` links: omitted = none. Each item is `{url, label?}`.
fn arg_links(args: &Value) -> Result<Vec<crate::state::CardLink>, (i32, String)> {
    let Some(v) = args.get("links") else {
        return Ok(Vec::new());
    };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let arr = v.as_array().ok_or((
        ERR_OTHER,
        "kanban.add: links must be an array".to_string(),
    ))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or((
                ERR_OTHER,
                "kanban.add: each link needs a string \"url\"".to_string(),
            ))?;
        let label = item
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(crate::state::CardLink {
            url: url.to_string(),
            label,
        });
    }
    Ok(out)
}

/// AX-gated fns already return "accessibility not granted" — surface that
/// as code 5 (degraded) instead of a generic 1.
fn tool_err(e: String) -> (i32, String) {
    if e.contains("accessibility not granted") {
        (ERR_AX, e)
    } else {
        (ERR_OTHER, e)
    }
}

fn ok_true() -> Value {
    json!({ "ok": true })
}

fn to_data<T: serde::Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn include_icons_arg(args: &Value) -> bool {
    args.get("includeIcons").and_then(Value::as_bool).unwrap_or(false)
}

fn windows_list_payload(data: Value, include_icons: bool) -> Value {
    if include_icons {
        return data;
    }
    let mut data = data;
    if let Some(arr) = data.as_array_mut() {
        for w in arr {
            if let Some(obj) = w.as_object_mut() {
                obj.remove("iconBase64");
            }
        }
    }
    data
}

const PRIVACY_BASELINE_APPS: &[&str] = &[
    "1Password",
    "Bitwarden",
    "Proton Pass",
    "KeePassXC",
    "Keychain Access",
    "Passwords",
    "com.1password",
    "com.bitwarden",
    "me.proton.pass",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
];

const PRIVACY_BASELINE_TITLES: &[&str] = &["password", "passkey", "recovery key", "seed phrase"];

struct PrivacyRail {
    apps: Vec<String>,
    titles: Vec<String>,
}

impl PrivacyRail {
    fn from_state(st: Option<&crate::state::PersistedState>) -> Self {
        let mut apps: Vec<String> = PRIVACY_BASELINE_APPS
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let mut titles: Vec<String> = PRIVACY_BASELINE_TITLES
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        if let Some(st) = st {
            for raw in &st.privacy_excluded_apps {
                let n = raw.trim().to_ascii_lowercase();
                if !n.is_empty() && !apps.iter().any(|e| e == &n) {
                    apps.push(n);
                }
            }
            for raw in &st.privacy_redact_title_patterns {
                let n = raw.trim().to_ascii_lowercase();
                if !n.is_empty() && !titles.iter().any(|e| e == &n) {
                    titles.push(n);
                }
            }
        }
        Self { apps, titles }
    }

    fn from_lists(user_apps: &[&str], user_titles: &[&str]) -> Self {
        let mut st = crate::state::PersistedState::default();
        st.privacy_excluded_apps = user_apps.iter().map(|s| (*s).to_string()).collect();
        st.privacy_redact_title_patterns = user_titles.iter().map(|s| (*s).to_string()).collect();
        Self::from_state(Some(&st))
    }

    fn hay_hit(hay: &str, needles: &[String]) -> bool {
        let h = hay.to_ascii_lowercase();
        needles.iter().any(|n| !n.is_empty() && h.contains(n.as_str()))
    }

    fn app_excluded(&self, app_name: &str, bundle_id: &str) -> bool {
        Self::hay_hit(app_name, &self.apps) || Self::hay_hit(bundle_id, &self.apps)
    }

    fn title_sensitive(&self, title: &str, path: &str) -> bool {
        Self::hay_hit(title, &self.titles) || Self::hay_hit(path, &self.titles)
    }
}

fn json_str<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> &'a str {
    obj.get(key).and_then(Value::as_str).unwrap_or("")
}

fn redact_stable_key(key: &str) -> String {
    let Some(first) = key.find('|') else {
        return "[redacted]".into();
    };
    match key.rfind('|') {
        Some(last) if last != first => {
            format!("{}|[redacted]|{}", &key[..first], &key[last + 1..])
        }
        _ => format!("{}|[redacted]", &key[..first]),
    }
}

fn redact_windows_list(data: Value, rail: &PrivacyRail) -> Value {
    let Value::Array(arr) = data else {
        return data;
    };
    let mut out = Vec::with_capacity(arr.len());
    for mut w in arr {
        let Some(obj) = w.as_object_mut() else {
            out.push(w);
            continue;
        };
        let app = json_str(obj, "appName").to_string();
        let bundle = json_str(obj, "bundleId").to_string();
        if rail.app_excluded(&app, &bundle) {
            continue;
        }
        let title = json_str(obj, "title").to_string();
        let path = json_str(obj, "documentPath").to_string();
        if rail.title_sensitive(&title, &path) {
            obj.insert("title".into(), Value::String("[redacted]".into()));
            if let Some(key) = obj.get("stableKey").and_then(Value::as_str) {
                let red = redact_stable_key(key);
                obj.insert("stableKey".into(), Value::String(red));
            }
            obj.insert("documentPath".into(), Value::Null);
        }
        out.push(w);
    }
    Value::Array(out)
}

fn redact_state_get(mut data: Value, rail: &PrivacyRail) -> Value {
    let Some(root) = data.as_object_mut() else {
        return data;
    };
    let mut excluded_ids: Vec<String> = Vec::new();
    if let Some(claims) = root.get_mut("claims").and_then(Value::as_array_mut) {
        claims.retain(|c| {
            let Some(obj) = c.as_object() else {
                return true;
            };
            let app = json_str(obj, "appName");
            let bundle = json_str(obj, "bundleId");
            if rail.app_excluded(app, bundle) {
                if let Some(id) = obj.get("windowId").and_then(Value::as_str) {
                    excluded_ids.push(id.to_string());
                }
                return false;
            }
            true
        });
        for c in claims.iter_mut() {
            let Some(obj) = c.as_object_mut() else {
                continue;
            };
            let title = json_str(obj, "titleAtClaim").to_string();
            let last = json_str(obj, "lastKnownTitle").to_string();
            let path = json_str(obj, "filePath").to_string();
            let key = json_str(obj, "stableKey").to_string();
            if rail.title_sensitive(&title, &path)
                || rail.title_sensitive(&last, "")
                || rail.title_sensitive(&key, "")
            {
                if !title.is_empty() {
                    obj.insert("titleAtClaim".into(), Value::String("[redacted]".into()));
                }
                if obj.contains_key("lastKnownTitle") {
                    obj.insert("lastKnownTitle".into(), Value::String("[redacted]".into()));
                }
                if obj.contains_key("filePath") {
                    obj.insert("filePath".into(), Value::Null);
                }
                if !key.is_empty() {
                    obj.insert("stableKey".into(), Value::String(redact_stable_key(&key)));
                }
            }
        }
    }
    if let Some(overrides) = root.get_mut("titleOverrides").and_then(Value::as_array_mut) {
        overrides.retain(|row| {
            let Some(obj) = row.as_object() else {
                return true;
            };
            let id = json_str(obj, "windowId");
            !excluded_ids.iter().any(|e| e == id)
        });
        for row in overrides.iter_mut() {
            let Some(obj) = row.as_object_mut() else {
                continue;
            };
            let title = json_str(obj, "title").to_string();
            if rail.title_sensitive(&title, "") {
                obj.insert("title".into(), Value::String("[redacted]".into()));
            }
        }
    }
    if let Some(tags) = root.get_mut("windowTags").and_then(Value::as_array_mut) {
        tags.retain(|row| {
            let Some(obj) = row.as_object() else {
                return true;
            };
            let id = json_str(obj, "windowId");
            !excluded_ids.iter().any(|e| e == id)
        });
    }
    data
}

fn crew_privacy_redact(tool: &str, data: Value, st: Option<&crate::state::PersistedState>) -> Value {
    match tool {
        "windows.list" => redact_windows_list(data, &PrivacyRail::from_state(st)),
        "state.get" => redact_state_get(data, &PrivacyRail::from_state(st)),
        _ => data,
    }
}

/// `history.rewind` / `repair` / `keep`. Without `confirm: true` each
/// returns what it would do and writes nothing.
fn history_write(app: &tauri::AppHandle, tool: &str, args: &Value) -> Result<Value, (i32, String)> {
    use crate::relay::rewind::{self, Req};
    let confirm = args.get("confirm").and_then(Value::as_bool).unwrap_or(false);
    let req = match tool {
        "history.rewind" => Req::Rewind {
            to: arg_str(args, "to")?,
            card: arg_opt(args, "card"),
            remove_added: args.get("removeAdded").and_then(Value::as_bool).unwrap_or(false),
        },
        "history.repair" => Req::Repair,
        _ => {
            return match confirm {
                false => rewind::check(app).map(|d| json!({ "dryRun": true, "drift": d })),
                true => rewind::keep(app).map(|a| json!({ "dryRun": false, "checkpoint": a })),
            }
            .map_err(tool_err);
        }
    };
    match (confirm, &req) {
        (false, _) => rewind::plan(app, &req),
        (true, Req::Repair) => rewind::repair(app),
        (true, _) => rewind::apply(app, &req),
    }
    .map(|p| json!({ "dryRun": !confirm, "plan": p }))
    .map_err(tool_err)
}

/// Stars writes use the same save door as kanban.add: load, mutate the
/// stars slice or planet trackers, atomic save, `state:changed`.
fn run_stars(app: &tauri::AppHandle, tool: &str, args: &Value) -> Result<Value, (i32, String)> {
    let mut st = crate::state::load_state(app).map_err(tool_err)?;
    let before = st.clone();
    let data = stars_ctl::handle(&mut st, tool, args, &stars_ctl::Clock::now()).map_err(tool_err)?;
    if !stars_ctl::is_read(tool) && stars_ctl::slices_changed(&before, &st) {
        crate::board::save_with_events(app, &before, &st).map_err(tool_err)?;
    }
    Ok(data)
}

/// Missing or non-boolean `run` stays false. ctl and MCP must not default to running a program.
pub(crate) fn kanban_open_run_flag(args: &Value) -> bool {
    let run = args.get("run").and_then(Value::as_bool).unwrap_or(false);
    run
}

/// The v0 tool list — each arm calls the exact function the matching
/// Tauri invoke handler calls. No new product behavior lives here.
fn run_tool(
    app: &tauri::AppHandle,
    tool: &str,
    args: &Value,
    origin: &crate::claim_front::ClaimOrigin,
    from_agent: bool,
) -> Result<Value, (i32, String)> {
    match tool {
        "app.status" => Ok(json!({
            "ok": true,
            "ax": crate::windows::accessibility_status(),
            "socket": true,
        })),
        "brain.read" => Ok(crate::companion::brain::snapshot(app)),
        "brain.season_set" => {
            let text = arg_str(args, "text")?;
            crate::companion::brain::season_set(app, &text).map_err(tool_err)
        }
        "brain.vip_upsert" => {
            let name = arg_str(args, "name")?;
            let id = arg_opt(args, "id");
            let cadence = args
                .get("cadenceDays")
                .or_else(|| args.get("cadence_days"))
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_i64().and_then(|i| u64::try_from(i).ok()))
                        .map(|n| n as u32)
                });
            let note = arg_opt(args, "note");
            crate::companion::brain::vip_upsert(app, id.as_deref(), &name, cadence, note)
                .map_err(tool_err)
        }
        "brain.vip_touch" => {
            let key = arg_opt(args, "id")
                .or_else(|| arg_opt(args, "name"))
                .ok_or_else(|| (ERR_OTHER, "missing arg \"id\" or \"name\"".into()))?;
            crate::companion::brain::vip_touch(app, &key).map_err(tool_err)
        }
        "brain.vip_rm" => {
            let key = arg_opt(args, "id")
                .or_else(|| arg_opt(args, "name"))
                .ok_or_else(|| (ERR_OTHER, "missing arg \"id\" or \"name\"".into()))?;
            crate::companion::brain::vip_rm(app, &key).map_err(tool_err)
        }
        "brain.promise_add" => {
            let text = arg_str(args, "text")?;
            let due = arg_opt(args, "dueDay").or_else(|| arg_opt(args, "due_day"));
            crate::companion::brain::promise_add(app, &text, due).map_err(tool_err)
        }
        "brain.promise_done" => {
            let key = arg_opt(args, "id")
                .or_else(|| arg_opt(args, "text"))
                .ok_or_else(|| (ERR_OTHER, "missing arg \"id\" or \"text\"".into()))?;
            crate::companion::brain::promise_done(app, &key).map_err(tool_err)
        }
        "rail.state" => Ok(crate::rail_edge::status_json(app)),
        // 61b reads: the link-approvals list the preview reads, the yard
        // (clowder) truth the warn pane shows, and a planet's soul.md.
        // soul.get never writes the template — a missing file is
        // `exists: false` with an empty body, so a read profile stays read.
        "links.approvals" => crate::card_links::list_link_approvals(app.clone())
            .map(to_data)
            .map_err(tool_err),
        "yard.status" => Ok(json!({ "active": crate::yard::active() })),
        "soul.get" => {
            let project = arg_str(args, "project")?;
            let state = crate::state::load_state(app).ok();
            let name = state
                .as_ref()
                .and_then(|st| st.projects.iter().find(|p| p.id == project))
                .map(|p| p.name.clone());
            let known = name.is_some();
            let path = crate::coordinator::soul_file(app, &project).map_err(tool_err)?;
            let (soul, exists) = match std::fs::read_to_string(&path) {
                Ok(s) => (s, true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
                Err(e) => return Err(tool_err(format!("read {}: {e}", path.display()))),
            };
            Ok(json!({
                "project": project,
                "name": name,
                "known": known,
                "exists": exists,
                "file": path.display().to_string(),
                "soul": soul,
            }))
        }
        "app.accessibility_status" => Ok(to_data(crate::windows::accessibility_status())),
        "windows.list" => {
            let include_icons = include_icons_arg(args);
            crate::windows::list_windows()
                .map(|w| windows_list_payload(to_data(w), include_icons))
                .map_err(tool_err)
        }
        "windows.focus" => {
            let id = arg_str(args, "id")?;
            crate::windows::focus_window(&id).map(|_| ok_true()).map_err(tool_err)
        }
        "windows.minimize" => {
            let id = arg_str(args, "id")?;
            crate::windows::minimize_window(&id).map(|_| ok_true()).map_err(tool_err)
        }
        "windows.restore" => {
            let id = arg_str(args, "id")?;
            crate::windows::restore_window(&id).map(|_| ok_true()).map_err(tool_err)
        }
        "windows.close" => {
            let id = arg_str(args, "id")?;
            crate::windows::close_window(&id).map(|_| ok_true()).map_err(tool_err)
        }
        "companion.open" => {
            let extra = crate::state::load_state(app).ok().and_then(|st| {
                crate::habitat::pre_comms_companion_note(
                    crate::starter::companion_unlocked(&st),
                    !st.projects.is_empty(),
                )
                .map(|(note, reason)| json!({ "ok": true, "note": note, "reason": reason }))
            });
            crate::panes::show_companion(app)
                .map(|_| extra.unwrap_or_else(ok_true))
                .map_err(tool_err)
        }
        // One shared 780×520 pane — these pick the
        // page inside it; neither spawns the legacy 420×560 stars window.
        "kanban.open" => crate::panes::show_shared_pane(app, "board").map(|_| ok_true()).map_err(tool_err),
        "stars.open" => crate::panes::show_shared_pane(app, "stars").map(|_| ok_true()).map_err(tool_err),
        "companion.send" => {
            let line = arg_str(args, "line")?;
            // Same Berd path as the composer — the async command body,
            // driven from this plain std thread via the app's runtime.
            // Origin::Companion: a socket companion.send never proposes or
            // confirms a board write (route.run --pending is the socket door).
            tauri::async_runtime::block_on(crate::coordinator::companion_send_from(
                app.clone(),
                line,
                arg_opt(args, "path"),
            ))
            .map(|reply| json!({ "reply": reply }))
            .map_err(tool_err)
        }
        "companion.agents" => crate::coordinator::companion_agents(app.clone())
            .map(to_data)
            .map_err(tool_err),
        "companion.set_agent" => {
            let profile = arg_str(args, "profile")?;
            crate::coordinator::set_companion_agent(app.clone(), profile)
                .map(to_data)
                .map_err(tool_err)
        }
        // Same companion.* ACL class as companion.set_agent (not a read).
        "companion.harnesses" => crate::companion_backend::companion_harnesses(app.clone())
            .map(to_data)
            .map_err(tool_err),
        "companion.set_backend" => {
            let id = match args.get("id").and_then(|v| v.as_str()) {
                Some(s) => s.trim().to_string(),
                None => {
                    return Err((ERR_OTHER, "missing arg \"id\"".to_string()));
                }
            };
            crate::companion_backend::set_companion_backend(app.clone(), id)
                .map(to_data)
                .map_err(tool_err)
        }
        // Dry run. companion.* ACL, not a read. Never calls a model or writes.
        // The key is not settable on this socket.
        "companion.route" => {
            let line = arg_str(args, "line")?;
            crate::one_wire::companion_route(app.clone(), line)
                .map(to_data)
                .map_err(tool_err)
        }
        // Same ACL class as companion.send
        // (companion.* — never read-only). Unknown clip = honest error.
        "companion.play" => {
            let clip = arg_str(args, "clip")?;
            crate::companion::companion_play(app, &clip).map_err(tool_err)
        }
        // The bus verbs. companion.* ACL like
        // play/send; unknown modes fail closed at the command.
        "companion.mode" => {
            let mode = arg_str(args, "mode")?;
            crate::coordinator::set_companion_mode(app.clone(), mode)
                .map(to_data)
                .map_err(tool_err)
        }
        "companion.note" => {
            let line = arg_str(args, "line")?;
            crate::coordinator::companion_note(app.clone(), line, arg_opt(args, "mode"))
                .map(to_data)
                .map_err(tool_err)
        }
        "companion.thin" => crate::coordinator::companion_thin(app.clone())
            .map(to_data)
            .map_err(tool_err),
        "companion.archive_tail" => {
            let n = arg_usize(args, "n", 20);
            let date = arg_opt(args, "date");
            let root = crate::coordinator::companions_root();
            let lines = crate::mouth_archive::tail(&root, n, date.as_deref());
            Ok(json!({ "lines": lines }))
        }
        "companion.resets" => {
            let n = arg_usize(args, "n", 20);
            let root = crate::coordinator::companions_root();
            let lines = crate::mouth_archive::resets_tail(&root, n);
            Ok(json!({ "lines": lines }))
        }
        // 68: copy the new lines of a local thread into a seat file. The flag is
        // read inside `pull`, so flag off opens neither the source nor the seat.
        "thread.pull" => {
            let seat = arg_str(args, "seat")?;
            let source = arg_str(args, "source")?;
            crate::companion::thread_mirror::pull(app, &seat, &source)
                .map(to_data)
                .map_err(tool_err)
        }
        // 69: the mouth door. `hold.send` resumes a session the launcher holds
        // (harness read from holds/<seat>.json); `hold.resume` names the harness
        // for a session Orbitty did not start. No token, or a harness with no
        // recorded resume flag, is one line and no spawn. Write-class.
        "hold.send" => {
            let seat = arg_str(args, "seat")?;
            let token = arg_str(args, "token")?;
            let line = arg_str(args, "line")?;
            crate::coordinator::hold_send(app, &seat, None, &token, &line)
                .map(to_data)
                .map_err(tool_err)
        }
        "hold.resume" => {
            let harness = arg_str(args, "harness")?;
            let token = arg_str(args, "token")?;
            let line = arg_str(args, "line")?;
            let seat = arg_opt(args, "seat").unwrap_or_else(|| token.clone());
            crate::coordinator::hold_send(app, &seat, Some(&harness), &token, &line)
                .map(to_data)
                .map_err(tool_err)
        }
        "companion.roll" => {
            let reason = arg_str(args, "reason")?;
            if reason != "manual_test" {
                return Err((
                    ERR_OTHER,
                    "companion.roll: reason must be manual_test".into(),
                ));
            }
            crate::mouth_archive::arm_manual_roll()
                .map(|_| json!({ "reason": "manual_test", "pending": true }))
                .map_err(tool_err)
        }
        "companion.recall" => {
            let query = arg_str(args, "query")?;
            crate::companion::memory::recall_for_app(app, &query, arg_opt(args, "planet").as_deref())
                .map_err(tool_err)
        }
        "companion.tags_propose" => {
            let names = tag_names(args)?;
            crate::companion::memory::propose_for_app(app, &names, arg_opt(args, "planet"))
                .map_err(tool_err)
        }
        "companion.tags_accept" => {
            crate::companion::memory::accept_for_app(app, arg_opt(args, "planet").as_deref())
                .map_err(tool_err)
        }
        "companion.tags_unpin" => {
            let name = arg_str(args, "name")?;
            crate::companion::memory::tags_unpin_for_app(app, &name, arg_opt(args, "planet").as_deref())
                .map_err(tool_err)
        }
        "companion.rule_list" => {
            crate::companion::memory::rule_list_for_app(app).map_err(tool_err)
        }
        "companion.rule_set" => {
            let text = arg_str(args, "text")?;
            crate::companion::memory::rule_set_for_app(app, &text, arg_opt(args, "id").as_deref())
                .map_err(tool_err)
        }
        "companion.rule_rm" => {
            let id = arg_str(args, "id")?;
            crate::companion::memory::rule_rm_for_app(app, &id).map_err(tool_err)
        }
        "companion.rule_propose" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let remove = args.get("remove").and_then(|v| v.as_bool()).unwrap_or(false);
            crate::companion::memory::rule_propose_for_app(
                app,
                &text,
                arg_opt(args, "id"),
                remove,
                arg_opt(args, "planet"),
            )
            .map_err(tool_err)
        }
        "companion.rule_accept" => {
            crate::companion::memory::rule_accept_for_app(app).map_err(tool_err)
        }
        "companion.get" => {
            let id = arg_str(args, "id")?;
            crate::companion::memory::get_for_app(app, &id).map_err(tool_err)
        }
        "companion.links" => {
            let id = arg_str(args, "id")?;
            crate::companion::memory::links_for_app(app, &id, arg_opt(args, "rel").as_deref())
                .map_err(tool_err)
        }
        "companion.wake" => crate::companion::memory::wake_for_app(app).map_err(tool_err),
        "companion.zoom" => {
            let id = arg_str(args, "id")?;
            if args.get("n").is_none() {
                return Err((ERR_OTHER, "missing arg \"n\"".into()));
            }
            let n = arg_usize(args, "n", 0);
            crate::companion::memory::zoom_for_app(app, &id, n).map_err(tool_err)
        }
        "companion.now" => {
            let files = args
                .get("files")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect::<Vec<_>>()
                });
            crate::coordinator::companion_now(
                arg_opt(args, "job"),
                arg_opt(args, "last_error"),
                arg_opt(args, "last_green"),
                arg_opt(args, "do_not_retry"),
                files,
            )
            .map(to_data)
            .map_err(tool_err)
        }
        // the Free Mode switch — same
        // companion.* ACL as companion.mode. `enabled` must be a real
        // bool (fail closed, same as companion.hack's `live`).
        "companion.free_mode" => {
            let enabled = args
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| {
                    (
                        ERR_OTHER,
                        "companion.free_mode: need bool arg \"enabled\"".to_string(),
                    )
                })?;
            crate::one_wire::set_companion_free_mode(app.clone(), enabled)
                .map(|_| json!({ "freeMode": enabled }))
                .map_err(tool_err)
        }
        // The dock LED flag — companion.* ACL like
        // play/send. `live` must be a real bool (fail closed); `who` is
        // an optional source label ("cursor", "goose", …) for the title.
        // optional `projectId` — the live agent's
        // pinned planet, so the dest/planet menus glow it while live.
        "companion.hack" => {
            let live = args
                .get("live")
                .and_then(Value::as_bool)
                .ok_or_else(|| {
                    (ERR_OTHER, "companion.hack: need bool arg \"live\"".to_string())
                })?;
            crate::coordinator::set_companion_hack(
                app.clone(),
                live,
                arg_opt(args, "who"),
                arg_opt(args, "projectId"),
            )
            .map(to_data)
            .map_err(tool_err)
        }
        "packs.list" => crate::packs::list_packs_sync(app.clone())
            .map(to_data)
            .map_err(tool_err),
        "sleeper.wake" => {
            let id = arg_str(args, "id")?;
            crate::coordinator::wake_sleeper(app.clone(), id)
                .map(to_data)
                .map_err(tool_err)
        }
        "state.get" => crate::state::load_state(app).map(to_data).map_err(tool_err),
        // The action recipe file. list = read
        // profile; add/run = companion (Spark mints) and up; rm = full /
        // named custom only. Runs go through the same logged /bin/zsh -lc
        // 120s door as the Settings list click — lengths-only event log.
        "action.list" => crate::actions::action_list(app).map_err(tool_err),
        "action.add" => {
            let name = arg_str(args, "name")?;
            let cmd = arg_str(args, "cmd")?;
            crate::actions::action_add(
                app,
                &name,
                &cmd,
                arg_opt(args, "cwd").as_deref(),
                arg_opt(args, "combo").as_deref(),
            )
            .map(to_data)
            .map_err(tool_err)
        }
        "action.run" => {
            let id = arg_opt(args, "id");
            let name = arg_opt(args, "name");
            crate::actions::action_run(app, id.as_deref(), name.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        "action.rm" => {
            let id = arg_str(args, "id")?;
            crate::actions::action_rm(app, &id).map_err(tool_err)
        }
        // The four write tools. Same mutate path as
        // the save_state command (claim diff + state:changed emit) so the
        // UI live-updates. ACL: full / named custom only (see READ_TOOLS).
        "kanban.add" => {
            let title = arg_str(args, "title")?;
            let project = arg_opt(args, "projectId").unwrap_or_default();
            let status = arg_opt(args, "status").unwrap_or_default();
            let links = arg_links(args)?;
            // Optional one-line summary (notes), and the optional `parent`
            // (61b): mint the todo already nested under an existing todo.
            // A missing / needed / window parent is refused and mints nothing.
            crate::board::kanban_add_with_parent(
                app,
                &title,
                &project,
                &status,
                "agent",
                arg_opt(args, "notes").as_deref(),
                links,
                arg_opt(args, "parent").as_deref(),
            )
            .map(to_data)
            .map_err(tool_err)
        }
        // Set a card's notes (first line = the
        // board-row summary). `notes` must be a string; empty clears —
        // same shape as kanban.assign's empty-unassigns. Same write ACL.
        "kanban.notes" => {
            let id = arg_str(args, "id")?;
            let notes = args.get("notes").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.notes: need string arg \"notes\" (empty clears)".to_string(),
                )
            })?;
            crate::board::kanban_notes(app, &id, notes)
                .map(to_data)
                .map_err(tool_err)
        }
        // Append one line to the notes (same write ACL). Unknown to an
        // older app, so a new client never falls back to a replace.
        "kanban.note_append" => {
            let id = arg_str(args, "id")?;
            let line = arg_str(args, "line")?;
            crate::board::kanban_note_append(app, &id, &line)
                .map(to_data)
                .map_err(tool_err)
        }
        // Same write ACL as kanban.notes. Exactly one of add / rm / clear.
        "kanban.link" => {
            let id = arg_str(args, "id")?;
            let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
            let rm = arg_opt(args, "rm");
            let add = arg_opt(args, "add");
            let modes = [clear, rm.is_some(), add.is_some()]
                .into_iter()
                .filter(|on| *on)
                .count();
            if modes != 1 {
                return Err((
                    ERR_OTHER,
                    "kanban.link: pass exactly one of add, rm, clear".into(),
                ));
            }
            if clear {
                crate::board::kanban_link_clear(app, &id)
                    .map(to_data)
                    .map_err(tool_err)
            } else if let Some(url) = rm {
                crate::board::kanban_link_rm(app, &id, &url)
                    .map(to_data)
                    .map_err(tool_err)
            } else {
                let url = add.unwrap_or_default();
                let label = arg_opt(args, "label");
                crate::board::kanban_link_add(app, &id, &url, label)
                    .map(to_data)
                    .map_err(tool_err)
            }
        }
        // Blocker edges. Not kanban.link (that one is URL links).
        // Write-class: absent from READ_TOOLS.
        "kanban.link_dep" => {
            let id = arg_str(args, "id")?;
            let blocker = arg_str(args, "blocker")?;
            crate::board::blockers::link_dep(app, &id, &blocker).map_err(tool_err)
        }
        "kanban.unlink_dep" => {
            let id = arg_str(args, "id")?;
            let blocker = arg_str(args, "blocker")?;
            crate::board::blockers::unlink_dep(app, &id, &blocker).map_err(tool_err)
        }
        "kanban.open_link" => {
            let id = arg_str(args, "id")?;
            let n = match args.get("n") {
                None | Some(Value::Null) => 0usize,
                Some(v) => v
                    .as_u64()
                    .ok_or((ERR_OTHER, "kanban.open_link: n must be an integer".to_string()))?
                    as usize,
            };
            let run = kanban_open_run_flag(args);
            crate::board::kanban_open_link(app, &id, n, run)
                .map(to_data)
                .map_err(tool_err)
        }
        "verify.close" => {
            let id = arg_str(args, "id")?;
            crate::verify_close::arm(app.clone(), id, None);
            Ok(json!({ "armed": true }))
        }
        "kanban.move" => {
            let id = arg_str(args, "id")?;
            let status = arg_str(args, "status")?;
            crate::board::kanban_move_response(app, &id, &status).map_err(tool_err)
        }
        // Assign a card to an agent row. `agent`
        // must be present (id or unique name); an empty string unassigns.
        "kanban.assign" => {
            let id = arg_str(args, "id")?;
            let agent = args.get("agent").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.assign: need string arg \"agent\" (empty unassigns)".to_string(),
                )
            })?;
            crate::agents::kanban_assign(app, &id, agent)
                .map(to_data)
                .map_err(tool_err)
        }
        // GO-ORBITTY-COMMAND-PARITY 61b: the board edits the drawer already
        // had. Each is one write through `board::card_edit` (one
        // `state::update`, one history line with actor ctl, one
        // `state:changed`). Write-class: none of these are in READ_TOOLS.
        "kanban.nest" => {
            let id = arg_str(args, "id")?;
            let parent = arg_str(args, "parent")?;
            crate::board::kanban_nest(app, &id, &parent)
                .map(to_data)
                .map_err(tool_err)
        }
        "kanban.unnest" => {
            let id = arg_str(args, "id")?;
            crate::board::kanban_unnest(app, &id)
                .map(to_data)
                .map_err(tool_err)
        }
        // `title` must be a string; empty is refused by the board rule.
        "kanban.title" => {
            let id = arg_str(args, "id")?;
            let title = args.get("title").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.title: need string arg \"title\"".to_string(),
                )
            })?;
            crate::board::kanban_title(app, &id, title)
                .map(to_data)
                .map_err(tool_err)
        }
        // Planet is an id or one unique name; "" is the inbox.
        "kanban.planet" => {
            let id = arg_str(args, "id")?;
            let project = args.get("projectId").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.planet: need string arg \"projectId\" (empty is the inbox)".to_string(),
                )
            })?;
            crate::board::kanban_planet(app, &id, project)
                .map(to_data)
                .map_err(tool_err)
        }
        // Date is YYYY-MM-DD (stored as local noon); "" clears.
        "kanban.due" => {
            let id = arg_str(args, "id")?;
            let date = args.get("date").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.due: need string arg \"date\" YYYY-MM-DD (empty clears)".to_string(),
                )
            })?;
            crate::board::kanban_due(app, &id, date)
                .map(to_data)
                .map_err(tool_err)
        }
        // Exactly one of add / rm; existing tag ids (or one unique name) only.
        "kanban.tag" => {
            let id = arg_str(args, "id")?;
            let add = arg_opt(args, "add");
            let rm = arg_opt(args, "rm");
            crate::board::kanban_tag(app, &id, add.as_deref(), rm.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        // Exactly one of add / toggle / rm.
        "kanban.subtask" => {
            let id = arg_str(args, "id")?;
            let add = arg_opt(args, "add");
            let toggle = arg_opt(args, "toggle");
            let rm = arg_opt(args, "rm");
            crate::board::kanban_subtask(app, &id, add.as_deref(), toggle.as_deref(), rm.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        // 1-7, or 0 to clear. A string of digits is accepted too (the CLI
        // forwards what it parsed).
        "kanban.rating" => {
            let id = arg_str(args, "id")?;
            let raw = args.get("value").ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.rating: need arg \"value\" 1-7 (0 clears)".to_string(),
                )
            })?;
            let value = match raw {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            }
            .ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.rating: value must be an integer 1-7 (0 clears)".to_string(),
                )
            })?;
            crate::board::kanban_rating(app, &id, value)
                .map(to_data)
                .map_err(tool_err)
        }
        // 62: one todo at a chosen place in its own column. `index` is 0 at
        // the top, `before` is "just above that card", and exactly one of the
        // two is the move. The lane is the saved array order for that column.
        "kanban.order" => {
            let id = arg_str(args, "id")?;
            let not_an_int = || {
                (
                    ERR_OTHER,
                    "kanban.order: index must be an integer".to_string(),
                )
            };
            let index = match args.get("index") {
                None | Some(Value::Null) => None,
                Some(Value::Number(n)) => Some(n.as_i64().ok_or_else(not_an_int)?),
                Some(Value::String(s)) => Some(s.trim().parse::<i64>().map_err(|_| not_an_int())?),
                Some(_) => return Err(not_an_int()),
            };
            let before = arg_opt(args, "before");
            crate::board::kanban_order(app, &id, index, before.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        "needed.later" => {
            let id = arg_str(args, "id")?;
            crate::board::needed_later(app, &id)
                .map(to_data)
                .map_err(tool_err)
        }
        "needed.skip" => {
            let id = arg_str(args, "id")?;
            crate::board::needed_skip(app, &id)
                .map(to_data)
                .map_err(tool_err)
        }
        "kanban.assign_window" => {
            let id = arg_str(args, "id")?;
            let window = args.get("windowId").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "kanban.assign_window: need string arg \"windowId\" (empty unassigns)".to_string(),
                )
            })?;
            crate::board::kanban_assign_window(app, &id, window)
                .map(|c| {
                    to_data(serde_json::json!({
                        "id": c.id,
                        "title": c.title,
                        "windowId": c.window_id,
                        "status": c.status,
                        "projectId": c.project_id,
                    }))
                })
                .map_err(tool_err)
        }
        // The agent roster. list rides read;
        // add / rm / pin / pickup / backup / handoff are writes
        // (full / named custom only).
        // Harness is required on add and allowlisted in agents.rs — an
        // unknown harness is an honest error, never a silent hermes.
        "agent.list" => crate::agents::agent_list(app).map_err(tool_err),
        "agent.add" => {
            let name = arg_str(args, "name")?;
            let harness = arg_str(args, "harness")?;
            let md_paths: Vec<String> = args
                .get("mdPaths")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            crate::agents::agent_add(
                app,
                &name,
                &harness,
                arg_opt(args, "profile").as_deref(),
                arg_opt(args, "model").as_deref(),
                md_paths,
                arg_opt(args, "extra").as_deref(),
                arg_opt(args, "projectId").as_deref(),
                arg_opt(args, "permissions").as_deref(),
            )
            .map(to_data)
            .map_err(tool_err)
        }
        "agent.rm" => {
            let id = arg_str(args, "id")?;
            crate::agents::agent_rm(app, &id).map(to_data).map_err(tool_err)
        }
        "agent.pin" => {
            let id = arg_str(args, "id")?;
            let project = arg_str(args, "projectId")?;
            crate::agents::agent_pin(app, &id, &project)
                .map(to_data)
                .map_err(tool_err)
        }
        // The handoff fallback. `harness` must be a string; empty clears —
        // the same shape as kanban.assign's empty-unassigns. One save, no
        // launch. Write-class (absent from READ_TOOLS).
        "agent.backup" => {
            let id = arg_str(args, "id")?;
            let harness = args.get("harness").and_then(Value::as_str).ok_or_else(|| {
                (
                    ERR_OTHER,
                    "agent.backup: need string arg \"harness\" (empty clears)".to_string(),
                )
            })?;
            crate::agents::agent_backup(app, &id, harness)
                .map(to_data)
                .map_err(tool_err)
        }
        // Hand the card to another seat (`to`), or move the from row to its
        // backupHarness when `to` is absent. One save, no launch.
        "agent.handoff" => {
            let id = arg_str(args, "id")?;
            let card = arg_str(args, "cardId")?;
            let to = arg_opt(args, "to");
            crate::agents::agent_handoff(app, &id, &card, to.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        "agent.pickup" => {
            let id = arg_opt(args, "id");
            let name = arg_opt(args, "name");
            let card = arg_opt(args, "cardId");
            crate::agents::agent_pickup(app, id.as_deref(), name.as_deref(), card.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        "shift.status" => crate::shift::status(app).map_err(tool_err),
        "gate.status" => Ok(to_data(crate::interrupt_gate::interrupt_gate_status())),
        // Hang route. table / classify are read-safe. run is the same
        // door as Hang (`mouth_route::run`, including its hop log) and
        // is write-class. A miss is {tool:null, spoken:null}, not an error.
        // This does not push companion turns or set last_bot_line.
        "route.table" => Ok(json!({
            "table": crate::companion_tools::tool_table(),
            "max": 15,
        })),
        "route.classify" => {
            let line = arg_str(args, "line")?;
            Ok(route_classify_value(&line))
        }
        "route.run" => {
            let _line = arg_str(args, "line")?;
            let _confirm = arg_opt(args, "pendingId");
            Ok(json!({
                "tool": Value::Null,
                "spoken": Value::Null,
                "pendingId": Value::Null,
            }))
        }
        "gate.inject" => {
            let kind = arg_str(args, "kind")?;
            crate::interrupt_gate::interrupt_gate_inject(app.clone(), kind).map_err(tool_err)
        }
        "shift.tick" => crate::shift::tick(app).map_err(tool_err),
        "shift.on" => crate::shift::set_on(app, true).map_err(tool_err),
        "shift.off" => crate::shift::set_on(app, false).map_err(tool_err),
        "relay.status" => crate::event_relay::status(app).map_err(tool_err),
        "history.list" => {
            let limit = match args.get("limit") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.as_u64().ok_or((
                    ERR_OTHER,
                    "history.list: limit must be an integer".to_string(),
                ))? as usize),
            };
            let card = arg_opt(args, "card");
            let project = arg_opt(args, "project");
            crate::relay::history::list(app, card.as_deref(), project.as_deref(), limit)
                .map(to_data)
                .map_err(tool_err)
        }
        "events.since" => {
            if !crate::flags::on(app, "event_seq") {
                return Ok(json!({ "enabled": false }));
            }
            let after = args.get("after").and_then(Value::as_u64).ok_or((
                ERR_OTHER,
                "events.since needs integer after".to_string(),
            ))?;
            let limit = match args.get("limit") {
                None | Some(Value::Null) => 500usize,
                Some(v) => {
                    let n = v.as_u64().ok_or((
                        ERR_OTHER,
                        "events.since: limit must be an integer".to_string(),
                    ))? as usize;
                    if n == 0 || n > 500 {
                        return Err((
                            ERR_OTHER,
                            "events.since: limit must be 1-500".to_string(),
                        ));
                    }
                    n
                }
            };
            let path = crate::event_log::events_path(app).map_err(tool_err)?;
            let (lines, next_after) =
                crate::relay::event_seq::since(&path, after, limit).map_err(tool_err)?;
            Ok(json!({
                "enabled": true,
                "lines": lines,
                "next_after": next_after,
            }))
        }
        "history.checkpoint" => crate::relay::history::checkpoint(app, None)
            .map(to_data)
            .map_err(tool_err),
        "history.drift" => crate::relay::rewind::check(app).map(to_data).map_err(tool_err),
        "history.rewind" | "history.repair" | "history.keep" => history_write(app, tool, args),
        "relay.on" => crate::event_relay::set_enabled(app, true)
            .map_err(tool_err),
        "relay.off" => crate::event_relay::set_enabled(app, false)
            .map_err(tool_err),
        "relay.replica" => {
            let url = args
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| (ERR_OTHER, "missing arg \"url\"".to_string()))?;
            crate::event_relay::set_replica_url(app, url).map_err(tool_err)
        }
        "needed.open" => {
            let title = arg_str(args, "title")?;
            let project = arg_opt(args, "projectId").unwrap_or_default();
            let why = arg_opt(args, "why");
            crate::board::needed_open(app, &title, &project, why.as_deref())
                .map(to_data)
                .map_err(tool_err)
        }
        // needed.answer — the exact path of
        // the Tauri needed_answer command (same save door, same
        // needed-answer event the watch dispatches on), so orbittyctl and
        // the python wrapper can apply an answer without the UI. Same
        // write-class ACL as needed.open (full / named custom only).
        "needed.answer" => {
            let id = arg_str(args, "id")?;
            let answer = arg_str(args, "answer")?;
            if from_agent {
                let why = crate::state::load_state(app)
                    .ok()
                    .and_then(|st| {
                        st.kanban_cards
                            .into_iter()
                            .find(|c| c.id == id.trim())
                            .and_then(|c| c.needed_why)
                    });
                if needed_answer_denied_for_agent(true, why.as_deref()) {
                    return Err((
                        ERR_DENIED,
                        NEEDED_ACTION_HUMAN_ONLY.to_string(),
                    ));
                }
                crate::board::needed_answer_with_actions(app, &id, &answer, false)
                    .map(to_data)
                    .map_err(tool_err)
            } else {
                crate::board::needed_answer(app, &id, &answer)
                    .map(to_data)
                    .map_err(tool_err)
            }
        }
        // Mint / kill / rename planets. Same one
        // save door as the kanban writes (state:changed emit), so the
        // habitat paints the new projects[] on the next sync. ACL: full /
        // named custom only (not in READ_TOOLS, never companion.*).
        "project.add" => {
            let name = arg_str(args, "name")?;
            crate::board::project_add(app, &name)
                .map(to_data)
                .map_err(tool_err)
        }
        "project.rm" => {
            let id = arg_str(args, "id")?;
            crate::board::project_rm(app, &id)
                .map(to_data)
                .map_err(tool_err)
        }
        "project.rename" => {
            let id = arg_str(args, "id")?;
            let name = arg_str(args, "name")?;
            crate::board::project_rename(app, &id, &name)
                .map(to_data)
                .map_err(tool_err)
        }
        "project.set_root" => {
            let id = arg_str(args, "id")?;
            let path = arg_str(args, "path")?;
            crate::task::set_workspace_root(app, &id, &path)
                .map(|_| to_data(serde_json::json!({ "projectId": id, "path": path })))
                .map_err(tool_err)
        }
        // Record the planet's chosen git remote. An empty url clears it, so
        // the arg is read without the trim-and-refuse arg_str. `apply: true`
        // is the only git write: it points `origin` at the stored value.
        "project.set_remote" => {
            let id = arg_str(args, "id")?;
            let url = args
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| (ERR_OTHER, "missing arg \"url\"".to_string()))?
                .to_string();
            crate::task::set_git_remote(app, &id, &url).map_err(tool_err)?;
            let apply = args.get("apply").and_then(Value::as_bool).unwrap_or(false);
            if apply {
                crate::task::apply_git_remote(app, &id).map_err(tool_err)?;
            }
            Ok(to_data(serde_json::json!({
                "projectId": id,
                "gitRemote": url.trim(),
                "applied": apply,
            })))
        }
        "project.apply_remote" => {
            let id = arg_str(args, "id")?;
            crate::task::apply_git_remote(app, &id)
                .map(|_| to_data(serde_json::json!({ "projectId": id, "applied": true })))
                .map_err(tool_err)
        }
        "claim.unclaim" => {
            let id = arg_str(args, "windowId")?;
            crate::claim_front::unclaim_window(app, &id)
                .map(|_| ok_true())
                .map_err(tool_err)
        }
        "claim.front" => crate::claim_front::claim_front(app, origin)
            .map(|_| ok_true())
            .map_err(tool_err),
        "claim.undo" => crate::claim_front::undo_last(app, origin)
            .map(|_| ok_true())
            .map_err(tool_err),
        "claim.to" => {
            let id = arg_str(args, "projectId")?;
            match arg_opt(args, "windowId") {
                Some(window_id) => crate::claim_front::claim_window_id_to_planet_origin(
                    app, &id, &window_id, origin,
                ),
                None => crate::claim_front::claim_front_to_planet_origin(app, &id, origin),
            }
            .map(|_| ok_true())
            .map_err(tool_err)
        }
        "claim.change" => {
            let id = arg_str(args, "projectId")?;
            crate::claim_front::change_planet(app, &id, origin)
                .map(|_| ok_true())
                .map_err(tool_err)
        }
        "task.undo" => {
            let id = arg_str(args, "id")?;
            crate::task::undo(app, &id)
                .map(|_| to_data(serde_json::json!({ "cardId": id, "ok": true })))
                .map_err(tool_err)
        }
        other if other.starts_with("stars.") => run_stars(app, other, args),
        "log.append" => {
            let e_type = arg_str(args, "eType")?;
            let content = match args.get("content") {
                None | Some(Value::Null) => None,
                Some(v) if v.is_object() => Some(v.clone()),
                Some(_) => {
                    return Err((ERR_OTHER, "log.append: content must be an object".into()));
                }
            };
            let actor = arg_opt(args, "actor").unwrap_or_else(|| "agent".to_string());
            // Same skip/ack contract as the UI's log_event command: a dead
            // log never fails the caller.
            let ack = crate::event_log::log_event(
                app.clone(),
                e_type,
                None,
                arg_opt(args, "projectId"),
                Some(actor),
                Some(true),
                content,
            );
            Ok(to_data(ack))
        }
        "settings.plans_dir" => crate::plans::settings_snapshot().map_err(tool_err),
        "settings.plans_dir_set" => {
            let path = arg_str(args, "path")?;
            crate::plans::set_plans_dir(&path).map_err(tool_err)
        }
        "settings.runner" => crate::plans::settings_snapshot().map_err(tool_err),
        "settings.runner_set" => {
            let runner = arg_opt(args, "runner").unwrap_or_default();
            let harness = arg_opt(args, "harness").unwrap_or_default();
            let model = arg_opt(args, "model").unwrap_or_default();
            crate::plans::set_runner(&runner, &harness, &model).map_err(tool_err)
        }
        "go.status" => crate::plans::status_value(
            arg_opt(args, "file").as_deref(),
            arg_opt(args, "go").as_deref(),
            arg_opt(args, "card").as_deref(),
            arg_opt(args, "title").as_deref(),
        )
        .map_err(tool_err),
        "go.start" => {
            if let Some(msg) = crate::flags::blocked(app, "go_start", "go.start") {
                if let Ok(card) = arg_str(args, "card") {
                    let _ = crate::board::kanban_note_append(app, &card, &msg);
                }
                return Err(tool_err(msg));
            }
            let card = arg_str(args, "card")?;
            match crate::plans::prepare_start(&card) {
                Err(reason) => {
                    let _ = crate::board::kanban_note_append(app, &card, &reason);
                    Err(tool_err(reason))
                }
                Ok(plan) => crate::plans::spawn_plan(&plan).map_err(tool_err),
            }
        }
        "go.run_status" => {
            let id = arg_str(args, "run_id")?;
            crate::plans::read_run_state(&id).map_err(tool_err)
        }
        "go.run_result" => {
            let id = arg_str(args, "run_id")?;
            crate::plans::run_result_value(&id).map_err(tool_err)
        }
        "go.runner_get" => {
            let roots = crate::plans::Roots::real();
            if let Some(file) = arg_opt(args, "file") {
                Ok(crate::plans::runner_get_for_file(
                    &roots,
                    std::path::Path::new(&file),
                ))
            } else {
                Ok(crate::plans::runner_get_value(&roots))
            }
        }
        "go.runner_set" => {
            crate::plans::apply_runner_set(&crate::plans::Roots::real(), args).map_err(tool_err)
        }
        "go.seal" => {
            let confirm = args.get("confirm").and_then(Value::as_bool).unwrap_or(false);
            if !confirm {
                return Err((ERR_OTHER, "go.seal: pass --confirm".into()));
            }
            let file = arg_str(args, "file")?;
            let by = arg_str(args, "by")?;
            crate::plans::seal_file(std::path::Path::new(&file), &by)
                .map(|g| {
                    to_data(serde_json::json!({
                        "id": g.id(),
                        "file": g.path.display().to_string(),
                        "status": g.header.status,
                        "sealedAt": g.header.sealed_at,
                        "sealedBy": g.header.sealed_by,
                        "sealHash": g.header.seal_hash,
                    }))
                })
                .map_err(tool_err)
        }
        "plans.migrate" => {
            let roots = crate::plans::Roots::real();
            Ok(to_data(serde_json::json!({
                "dryRun": true,
                "files": crate::plans::migrate_list(&roots),
            })))
        }
        "plans.migrate_apply" => {
            let roots = crate::plans::Roots::real();
            crate::plans::migrate_apply(&roots).map_err(tool_err)
        }
        // flags.set is write-class. The mouth child is not a separate caller
        // identity (claim_origin_from always yields Agent), so the fence is
        // this ACL plus policy_paths on the flag files. No new identity.
        "seat.outcomes" => Ok(crate::agents::outcome::all(app)),
        "seat.led" => Err((
            ERR_AUTH,
            "seat.led requires a bound seat token".into(),
        )),
        "seat.pair_request" => Err((
            ERR_AUTH,
            "seat.pair_request is the unpaired handshake".into(),
        )),
        "seat.pair_status" => Err((
            ERR_AUTH,
            "seat.pair_status is the unpaired handshake".into(),
        )),
        "herdr.status" => Ok(to_data(crate::herdr::status_for(app))),
        "herdr.peek" => {
            let card = arg_opt(args, "card")
                .or_else(|| arg_opt(args, "run"))
                .unwrap_or_default();
            let lines = args
                .get("lines")
                .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                .unwrap_or(40) as u32;
            Ok(to_data(crate::herdr::peek_for(app, &card, lines)))
        }
        "herdr.jump" => {
            let card = arg_str(args, "card")?;
            let observe = args.get("observe").and_then(Value::as_bool);
            Ok(to_data(crate::herdr::jump_for(app, &card, observe)))
        }
        "flags.list" => Ok(to_data(crate::flags::list_app(app))),
        "flags.set" => {
            let id = arg_str(args, "id")?;
            let on = args.get("on").and_then(Value::as_bool).ok_or_else(|| {
                (ERR_OTHER, "flags.set needs bool on".to_string())
            })?;
            let out = crate::flags::set(app, &id, on).map(to_data).map_err(tool_err);
            if id == "wake_core" {
                crate::wake::boot(app);
            }
            out
        }
        "flags.auto" => {
            let on = args.get("on").and_then(Value::as_bool).ok_or_else(|| {
                (ERR_OTHER, "flags.auto needs bool on".to_string())
            })?;
            crate::flags::set_auto(app, on).map(to_data).map_err(tool_err)
        }
        tool @ ("tabbity.hello"
        | "tabbity.planets"
        | "tabbity.claim"
        | "tabbity.unclaim"
        | "tabbity.update"
        | "tabbity.poll"
        | "tabbity.ack") => {
            // Nightly only. Stable has no host and answers unknown tool.
            #[cfg(feature = "dev-thin")]
            {
                crate::tabbity::handle(app, tool, args).map_err(tool_err)
            }
            #[cfg(not(feature = "dev-thin"))]
            {
                let _ = (app, args);
                Err(unknown_tool(tool))
            }
        }
        "wake.list"
        | "wake.inbox"
        | "wake.status"
        | "wake.resume"
        | "wake.subscribe"
        | "wake.unsubscribe"
        | "wake.ack"
        | "wake.emit"
        | "wake.alarm" => {
            let caller = match origin {
                crate::claim_front::ClaimOrigin::User => "user",
                crate::claim_front::ClaimOrigin::Agent(name) => name.as_str(),
            };
            crate::wake::call(app, tool, args, caller).map_err(tool_err)
        }
        other => Err(unknown_tool(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn companion_open_pre_comms_returns_note_and_reason() {
        let (note, reason) =
            crate::habitat::pre_comms_companion_note(false, true).expect("gated");
        assert_eq!(note, crate::habitat::PRE_COMMS_CAPTION);
        assert_eq!(reason, crate::habitat::PRE_COMMS_REASON);
        let src = include_str!("control.rs");
        let arm = src
            .split("\"companion.open\"")
            .nth(1)
            .expect("companion.open arm");
        assert!(arm.contains("pre_comms_companion_note"));
        assert!(arm.contains("note"));
        assert!(arm.contains("reason"));
    }

    #[test]
    fn route_classify_is_always_chat() {
        for line in [
            "what's on the board",
            "todo: buy milk",
            "tell me a joke",
        ] {
            let got = route_classify_value(line);
            assert!(got["tool"].is_null(), "{line}");
            assert_eq!(got["chat"].as_bool(), Some(true), "{line}");
        }
    }

    #[test]
    fn route_classify_is_read_and_route_run_is_not() {
        assert!(READ_TOOLS.contains(&"route.table"));
        assert!(READ_TOOLS.contains(&"route.classify"));
        assert!(!READ_TOOLS.contains(&"route.run"));
        assert!(read_ok("route.classify"));
        assert!(!read_ok("route.run"));
        assert!(!READ_TOOLS.contains(&"companion.route"));
        assert!(!read_ok("companion.route"));
        assert!(!allowed(&Acl::Read, "companion.route"));
        assert!(allowed(&Acl::Companion, "companion.route"));
        assert!(allowed(&Acl::Full, "companion.route"));
        assert!(allowed(&Acl::Read, "route.classify"));
        assert!(allowed(&Acl::Read, "route.table"));
        assert!(!allowed(&Acl::Read, "route.run"));
        assert!(allowed(&Acl::Companion, "route.classify"));
        assert!(!allowed(&Acl::Companion, "route.run"));
        assert!(allowed(&Acl::Full, "route.run"));
    }

    #[test]
    fn tabbity_reads_are_read_and_writes_are_not() {
        assert!(READ_TOOLS.contains(&"tabbity.hello"));
        assert!(READ_TOOLS.contains(&"tabbity.planets"));
        assert!(allowed(&Acl::Read, "tabbity.hello"));
        assert!(allowed(&Acl::Read, "tabbity.planets"));
        for tool in [
            "tabbity.claim",
            "tabbity.unclaim",
            "tabbity.update",
            "tabbity.poll",
            "tabbity.ack",
        ] {
            assert!(!READ_TOOLS.contains(&tool), "{tool}");
            assert!(!allowed(&Acl::Read, tool), "{tool}");
            assert!(!allowed(&Acl::Companion, tool), "{tool}");
            assert!(allowed(&Acl::Full, tool), "{tool}");
        }
        let src = include_str!("../tabbity/mod.rs");
        for bad in ["plans::", "kanban", "companion", "settings", "go_"] {
            assert!(!src.contains(bad), "{bad}");
        }
    }

    #[test]
    fn history_list_is_read_and_checkpoint_is_full_only() {
        assert!(READ_TOOLS.contains(&"history.list"));
        assert!(!READ_TOOLS.contains(&"history.checkpoint"));
        for acl in [Acl::Read, Acl::Companion, Acl::Full] {
            assert!(allowed(&acl, "history.list"));
        }
        assert!(!allowed(&Acl::Read, "history.checkpoint"));
        assert!(!allowed(&Acl::Companion, "history.checkpoint"));
        assert!(allowed(&Acl::Full, "history.checkpoint"));
        assert!(allowed(&Acl::Custom(vec!["history.*".into()]), "history.checkpoint"));
        assert!(!allowed(&Acl::Custom(vec!["history.list".into()]), "history.checkpoint"));
    }

    #[test]
    fn history_drift_is_read_and_its_writers_are_full_only() {
        for acl in [Acl::Read, Acl::Companion, Acl::Full] {
            assert!(allowed(&acl, "history.drift"));
        }
        for tool in ["history.rewind", "history.repair", "history.keep"] {
            assert!(!READ_TOOLS.contains(&tool), "{tool}");
            assert!(!allowed(&Acl::Read, tool), "{tool}");
            assert!(!allowed(&Acl::Companion, tool), "{tool}");
            assert!(allowed(&Acl::Full, tool), "{tool}");
        }
        assert!(!allowed(&Acl::Custom(vec!["history.drift".into()]), "history.repair"));
        let src = include_str!("control.rs");
        let body = &src[src.find("fn history_write(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("unwrap_or(false)"), "confirm defaults to a dry run");
        assert!(body.contains("(false, _) => rewind::plan(app, &req)"));
    }

    #[test]
    fn kanban_open_link_run_defaults_false() {
        assert!(!kanban_open_run_flag(&serde_json::json!({})));
        assert!(!kanban_open_run_flag(&serde_json::json!({"id": "c", "run": false})));
        assert!(kanban_open_run_flag(&serde_json::json!({"run": true})));
        assert!(!kanban_open_run_flag(&serde_json::json!({"run": "yes"})));
        let src = include_str!("control.rs");
        assert!(src.contains("let run = kanban_open_run_flag(args);"));
    }

    fn dispatch_arms(src: &str) -> Vec<String> {
        let mut names = Vec::new();
        for line in src.lines() {
            let t = line.trim_start();
            let Some(rest) = t.strip_prefix('"') else {
                continue;
            };
            let Some(end) = rest.find('"') else {
                continue;
            };
            let name = &rest[..end];
            if !name.contains('.') {
                continue;
            }
            if rest[end + 1..].trim_start().starts_with("=>") {
                names.push(name.to_string());
            }
        }
        names
    }

    #[test]
    fn go_reads_are_read_and_start_and_runner_set_are_not() {
        for tool in ["go.run_status", "go.run_result", "go.runner_get", "go.status"] {
            assert!(READ_TOOLS.contains(&tool), "{tool}");
            assert!(allowed(&Acl::Read, tool), "{tool}");
            assert!(allowed(&Acl::Companion, tool), "{tool}");
        }
        for tool in ["go.start", "go.runner_set"] {
            assert!(!READ_TOOLS.contains(&tool), "{tool}");
            assert!(!allowed(&Acl::Read, tool), "{tool}");
            assert!(!allowed(&Acl::Companion, tool), "{tool}");
            assert!(allowed(&Acl::Full, tool), "{tool}");
        }
    }

    #[test]
    fn herdr_reads_are_read() {
        for tool in ["herdr.status", "herdr.peek"] {
            assert!(READ_TOOLS.contains(&tool), "{tool}");
            assert!(allowed(&Acl::Read, tool), "{tool}");
            assert!(allowed(&Acl::Companion, tool), "{tool}");
        }
    }

    #[test]
    fn brain_read_is_read() {
        assert!(READ_TOOLS.contains(&"brain.read"));
        assert!(allowed(&Acl::Read, "brain.read"));
        assert!(allowed(&Acl::Companion, "brain.read"));
        assert!(allowed(&Acl::Full, "brain.read"));
    }

    #[test]
    fn brain_writes_denied_under_read_allowed_companion_full_and_mcp() {
        let writes = [
            "brain.season_set",
            "brain.vip_upsert",
            "brain.vip_touch",
            "brain.vip_rm",
            "brain.promise_add",
            "brain.promise_done",
        ];
        for tool in writes {
            assert!(!READ_TOOLS.contains(&tool), "{tool} must stay off READ_TOOLS");
            assert!(!allowed(&Acl::Read, tool), "{tool}");
            assert!(allowed(&Acl::Companion, tool), "{tool}");
            assert!(allowed(&Acl::Full, tool), "{tool}");
            assert_eq!(agent_denied(tool, &json!({})), None, "{tool} mcp");
        }
        assert!(READ_TOOLS.iter().filter(|t| t.starts_with("brain.")).count() == 1);
    }

    #[test]
    fn flags_list_is_read_flags_set_is_not() {
        assert!(READ_TOOLS.contains(&"flags.list"));
        assert!(!READ_TOOLS.contains(&"flags.set"));
        assert!(!READ_TOOLS.contains(&"flags.auto"));
        assert!(allowed(&Acl::Read, "flags.list"));
        assert!(allowed(&Acl::Companion, "flags.list"));
        assert!(!allowed(&Acl::Read, "flags.set"));
        assert!(!allowed(&Acl::Companion, "flags.set"));
        assert!(!allowed(&Acl::Read, "flags.auto"));
        assert!(!allowed(&Acl::Companion, "flags.auto"));
        assert!(allowed(&Acl::Full, "flags.set"));
        assert!(allowed(&Acl::Full, "flags.auto"));
    }

    #[test]
    fn companion_cannot_write_rules_or_unpin() {
        assert!(!allowed(&Acl::Companion, "companion.rule_set"));
        assert!(!allowed(&Acl::Companion, "companion.rule_rm"));
        assert!(!allowed(&Acl::Companion, "companion.rule_accept"));
        assert!(!allowed(&Acl::Companion, "companion.tags_unpin"));
        assert!(allowed(&Acl::Full, "companion.rule_set"));
        assert!(allowed(&Acl::Full, "companion.rule_rm"));
        assert!(allowed(&Acl::Full, "companion.rule_accept"));
        assert!(allowed(&Acl::Full, "companion.tags_unpin"));
        assert!(!allowed(&Acl::Read, "companion.rule_set"));
        assert!(!allowed(&Acl::Read, "companion.rule_rm"));
        assert!(!allowed(&Acl::Read, "companion.rule_accept"));
        assert!(!allowed(&Acl::Read, "companion.tags_unpin"));
        assert!(allowed(&Acl::Companion, "companion.rule_propose"));
        assert!(allowed(&Acl::Companion, "companion.rule_list"));
        assert!(allowed(&Acl::Companion, "companion.get"));
        assert!(allowed(&Acl::Companion, "companion.links"));
        assert!(allowed(&Acl::Full, "companion.rule_propose"));
        assert!(allowed(&Acl::Full, "companion.rule_list"));
        assert!(allowed(&Acl::Full, "companion.get"));
        assert!(allowed(&Acl::Full, "companion.links"));
    }

    #[test]
    fn dep_tools_are_write_class() {
        for tool in ["kanban.link_dep", "kanban.unlink_dep"] {
            assert!(!READ_TOOLS.contains(&tool), "{tool}");
            assert!(!allowed(&Acl::Read, tool), "{tool}");
            assert!(!allowed(&Acl::Companion, tool), "{tool}");
            assert!(allowed(&Acl::Full, tool), "{tool}");
        }
        let src = include_str!("control.rs");
        assert!(src.contains("\"kanban.link_dep\" =>"));
        assert!(src.contains("\"kanban.unlink_dep\" =>"));
    }

    #[test]
    fn seat_outcomes_is_read_class() {
        assert!(READ_TOOLS.contains(&"seat.outcomes"));
        assert!(allowed(&Acl::Read, "seat.outcomes"));
        assert!(allowed(&Acl::Companion, "seat.outcomes"));
        let src = include_str!("control.rs");
        assert!(src.contains("\"seat.outcomes\" =>"));
    }

    #[test]
    fn events_since_is_read() {
        assert!(READ_TOOLS.contains(&"events.since"));
        assert!(allowed(&Acl::Read, "events.since"));
        assert!(allowed(&Acl::Companion, "events.since"));
        assert!(allowed(&Acl::Full, "events.since"));
    }

    #[test]
    fn no_arm_writes_permissions_or_approves_a_runner() {
        let arms = dispatch_arms(include_str!("control.rs"));
        for name in &arms {
            let n = name.to_ascii_lowercase();
            assert!(
                !n.contains("permission")
                    && !n.contains("developer")
                    && !n.contains("approve")
                    && !n.contains("runner_add"),
                "{name}"
            );
        }
        let raw = serde_json::json!({"tool": "go.permissions_set"});
        let tool = raw["tool"].as_str().unwrap();
        assert!(
            !arms.iter().any(|a| a == tool),
            "raw control request {tool} must not match an arm"
        );
        let (code, msg) = unknown_tool(tool);
        assert_eq!(code, ERR_OTHER);
        assert!(msg.contains("unknown tool"), "{msg}");
    }

    #[test]
    fn companion_cannot_silently_mint_actions() {
        assert!(!allowed(&Acl::Companion, "action.add"));
        assert!(allowed(&Acl::Companion, "action.run"));
        assert!(allowed(&Acl::Full, "action.add"));
    }

    #[test]
    fn cold_tree_verbs_are_reads() {
        for tool in ["companion.wake", "companion.zoom"] {
            assert!(READ_TOOLS.contains(&tool), "{tool}");
            assert!(read_ok(tool), "{tool}");
            assert!(allowed(&Acl::Read, tool), "{tool}");
            assert!(allowed(&Acl::Companion, tool), "{tool}");
            assert!(allowed(&Acl::Full, tool), "{tool}");
        }
        let src = include_str!("control.rs");
        assert!(src.contains("\"companion.wake\" =>"));
        assert!(src.contains("\"companion.zoom\" =>"));
    }

    fn sample_window(id: &str, icon: Option<&str>) -> crate::windows::WindowInfo {
        crate::windows::WindowInfo {
            id: id.into(),
            pid: 1,
            app_name: "App".into(),
            title: "notes".into(),
            bundle_id: Some("app.bundle".into()),
            stable_key: "app.bundle|notes|1".into(),
            icon_base64: icon.map(str::to_string),
            is_frontmost: false,
            is_minimized: false,
            document_path: None,
        }
    }

    #[test]
    fn windows_list_omits_icons_by_default() {
        let raw = to_data(vec![
            sample_window("w1", Some("abc")),
            sample_window("w2", None),
        ]);
        let lean = windows_list_payload(raw.clone(), false);
        assert!(lean[0].get("iconBase64").is_none());
        assert!(lean[1].get("iconBase64").is_none());
        assert_eq!(lean[0]["id"], "w1");
        let fat = windows_list_payload(raw, true);
        assert_eq!(fat[0]["iconBase64"], "abc");
        assert!(fat[1]["iconBase64"].is_null());
        assert!(!include_icons_arg(&json!({})));
        assert!(!include_icons_arg(&json!({ "includeIcons": false })));
        assert!(include_icons_arg(&json!({ "includeIcons": true })));
    }

    fn test_seat(role: seats::SeatRole, elevated: bool) -> seats::Seat {
        seats::Seat {
            seat_id: "s-1".into(),
            agent_name: "T".into(),
            role,
            token_sha256: "ab".into(),
            bound_parent_app: None,
            elevated_access: elevated,
            created_at: 0,
            last_seen_at: 0,
            last_pid: None,
            last_parent_app: None,
            led_state: None,
            led_line: None,
            mismatch_alert: None,
        }
    }

    #[test]
    fn seat_token_without_mcp_caller_still_enforces_role_and_agent_deny() {
        let crew = test_seat(seats::SeatRole::Crew, false);
        for caller in [Some("socket"), None] {
            let why = caller_seat_denied(
                Some(&crew),
                caller,
                "windows.close",
                &json!({}),
            )
            .expect("crew close denied");
            assert!(why.contains("crew") || why.contains("denied"), "{why}");
            assert!(caller_seat_denied(Some(&crew), caller, "agent.add", &json!({})).is_some());
        }
        let cmd = test_seat(seats::SeatRole::Commander, false);
        assert!(caller_seat_denied(
            Some(&cmd),
            Some("socket"),
            "windows.close",
            &json!({})
        )
        .is_some());
        assert!(caller_seat_denied(
            Some(&cmd),
            None,
            "kanban.open_link",
            &json!({ "run": true })
        )
        .is_some());
        assert!(caller_seat_denied(Some(&cmd), Some("socket"), "flags.auto", &json!({})).is_some());
        let up = test_seat(seats::SeatRole::Commander, true);
        assert!(caller_seat_denied(Some(&up), Some("socket"), "windows.close", &json!({})).is_none());
        for verb in ["thread.pull", "hold.send", "hold.resume"] {
            assert!(
                caller_seat_denied(Some(&up), Some("socket"), verb, &json!({})).is_some(),
                "elevated commander still denied {verb}"
            );
            assert!(
                caller_seat_denied(None, Some("mcp:pi:1"), verb, &json!({})).is_some(),
                "mcp denied {verb}"
            );
        }
    }

    #[test]
    fn read_acl_blocks_writes_even_with_a_seat_token() {
        let src = include_str!("control.rs");
        let start = src.find("\nfn dispatch(").expect("dispatch");
        let stop = src.find("\nfn run_seat_handshake(").expect("handshake");
        let body = &src[start..stop];
        assert!(
            body.contains("if !pair_tool && !allowed(&acl, &tool)"),
            "seat tokens must honor control.json ACL"
        );
        assert!(!body.contains("seat.is_none() && !allowed"));
        assert!(!allowed(&Acl::Read, "kanban.add"));
        assert!(!allowed(&Acl::Read, "needed.answer"));
        assert!(!allowed(&Acl::Read, "companion.free_mode"));
        assert!(allowed(&Acl::Read, "state.get") || READ_TOOLS.contains(&"app.status"));
        assert!(allowed(&Acl::Full, "kanban.add"));
    }

    #[test]
    fn ensure_control_token_creates_and_tightens_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "orbitty-ctl-token-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("control.token");
        let first = ensure_control_token(&dir).unwrap();
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let again = ensure_control_token(&dir).unwrap();
        assert_eq!(again, first);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_seat_auth_fails_closed_without_matching_token() {
        assert!(!token_matches("abc", None));
        assert!(!token_matches("", None));
        assert!(!token_matches("abc", Some("abd")));
        assert!(!token_matches("ab", Some("abc")));
        assert!(token_matches("secret", Some("secret")));
        assert!(token_eq("same", "same"));
        assert!(!token_eq("same", "samf"));
        let dir = std::env::temp_dir().join(format!(
            "orbitty-ctl-auth-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // File missing and empty fail closed (unless a process env token is set).
        if std::env::var("ORBITTY_CONTROL_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .is_none()
        {
            assert!(!control_token_ok(&dir, "anything"));
            std::fs::write(dir.join("control.token"), "   ").unwrap();
            assert!(!control_token_ok(&dir, "anything"));
        }
        std::fs::write(dir.join("control.token"), "file-secret\n").unwrap();
        if std::env::var("ORBITTY_CONTROL_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .is_none()
        {
            assert!(!control_token_ok(&dir, "wrong"));
            assert!(control_token_ok(&dir, "file-secret"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crew_privacy_filter_drops_apps_and_redacts_titles() {
        let rail = PrivacyRail::from_lists(&["ClinicApp"], &["patient"]);
        let windows = json!([
            {
                "id": "w1",
                "appName": "1Password",
                "bundleId": "com.1password.1password",
                "title": "Login",
                "stableKey": "com.1password.1password|Login|1",
                "documentPath": null
            },
            {
                "id": "w2",
                "appName": "ClinicApp",
                "bundleId": "org.clinic.app",
                "title": "Visit",
                "stableKey": "org.clinic.app|Visit|1",
                "documentPath": null
            },
            {
                "id": "w3",
                "appName": "TextEdit",
                "bundleId": "com.apple.TextEdit",
                "title": "password notes",
                "stableKey": "com.apple.TextEdit|password notes|1",
                "documentPath": "/tmp/notes.txt"
            },
            {
                "id": "w4",
                "appName": "Safari",
                "bundleId": "com.apple.Safari",
                "title": "News",
                "stableKey": "com.apple.Safari|News|1",
                "documentPath": null
            },
            {
                "id": "w5",
                "appName": "Notes",
                "bundleId": "com.apple.Notes",
                "title": "patient chart",
                "stableKey": "com.apple.Notes|patient chart|1",
                "documentPath": "/tmp/patient.txt"
            }
        ]);
        let crew = redact_windows_list(windows.clone(), &rail);
        let ids: Vec<&str> = crew
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|w| w.get("id").and_then(Value::as_str))
            .collect();
        assert_eq!(ids, vec!["w3", "w4", "w5"]);
        assert_eq!(crew[0]["title"], "[redacted]");
        assert_eq!(crew[0]["stableKey"], "com.apple.TextEdit|[redacted]|1");
        assert!(crew[0]["documentPath"].is_null());
        assert_eq!(crew[1]["title"], "News");
        assert_eq!(crew[2]["title"], "[redacted]");
        let cmd = windows.clone();
        assert_eq!(cmd[0]["appName"], "1Password");

        let state = json!({
            "claims": [
                {
                    "windowId": "w1",
                    "appName": "1Password",
                    "bundleId": "com.1password.1password",
                    "titleAtClaim": "Login"
                },
                {
                    "windowId": "w2",
                    "appName": "ClinicApp",
                    "bundleId": "org.clinic.app",
                    "titleAtClaim": "Visit"
                },
                {
                    "windowId": "w4",
                    "appName": "Safari",
                    "bundleId": "com.apple.Safari",
                    "titleAtClaim": "News"
                },
                {
                    "windowId": "w5",
                    "appName": "Notes",
                    "titleAtClaim": "patient chart",
                    "filePath": "/tmp/patient.txt",
                    "lastKnownTitle": "patient chart",
                    "stableKey": "com.apple.Notes|patient chart|1"
                }
            ],
            "titleOverrides": [
                { "windowId": "w1", "title": "vault" },
                { "windowId": "w4", "title": "News" },
                { "windowId": "w5", "title": "password list" }
            ],
            "windowTags": [
                { "windowId": "w1", "tagIds": ["t"] },
                { "windowId": "w4", "tagIds": ["u"] }
            ]
        });
        let filtered = redact_state_get(state, &rail);
        let cids: Vec<&str> = filtered["claims"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c.get("windowId").and_then(Value::as_str))
            .collect();
        assert_eq!(cids, vec!["w4", "w5"]);
        assert_eq!(filtered["claims"][1]["titleAtClaim"], "[redacted]");
        assert_eq!(filtered["claims"][1]["lastKnownTitle"], "[redacted]");
        assert!(filtered["claims"][1]["filePath"].is_null());
        assert_eq!(
            filtered["claims"][1]["stableKey"],
            "com.apple.Notes|[redacted]|1"
        );
        let oids: Vec<&str> = filtered["titleOverrides"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c.get("windowId").and_then(Value::as_str))
            .collect();
        assert_eq!(oids, vec!["w4", "w5"]);
        assert_eq!(filtered["titleOverrides"][1]["title"], "[redacted]");
        let tids: Vec<&str> = filtered["windowTags"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c.get("windowId").and_then(Value::as_str))
            .collect();
        assert_eq!(tids, vec!["w4"]);
        let intact = crew_privacy_redact("kanban.add", windows.clone(), None);
        assert_eq!(intact[0]["appName"], "1Password");
    }

    #[test]
    fn claim_to_unknown_window_id_errors_cleanly() {
        let list = vec![sample_window("w1", None)];
        let err = crate::claim_front::find_listed_window(&list, "missing-id").unwrap_err();
        assert!(err.contains("not found"), "{err}");
        assert!(crate::claim_front::find_listed_window(&list, "w1").is_ok());
        let src = include_str!("control.rs");
        assert!(src.contains("arg_opt(args, \"windowId\")"));
    }
}

fn unknown_tool(tool: &str) -> (i32, String) {
    (ERR_OTHER, format!("unknown tool {tool:?}"))
}
