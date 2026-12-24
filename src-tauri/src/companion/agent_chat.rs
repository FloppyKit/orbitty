//! GO-ORBITTY-AGENT-CHAT (23). One thread per seat in
//! `<app data>/chats/<seat>.jsonl` — the same file GO 68's mirror appends
//! its `role:"mirror"` rows to (`:` in the seat id folds to `_`, the one
//! file-name rule 68 already ships). Sends go only where a send path
//! exists: herdr seats via `hc send` (primary), the seat's wake inbox as
//! the fallback when herdr is missing or down, remote/watch seats never
//! (read-only; a mirror is a copy, not a door). One idempotency key per
//! send means a crash never double-sends. Every send row is also archived
//! via F1 with src `agent-chat:<seat>`. Nothing here touches
//! the main transcript — that thread is untouchable (AC5).
//!
//! No runner, flag or mode knob lives here; the module only reads state
//! for labels and delivers text.

use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tauri::Manager;

pub const FLAG: &str = "agent_chat";

/// Rows shown per seat, same window as the primary transcript (AC5).
const SHOW: usize = 40;

/// The emit source wake subscribers match for chat lines.
pub const EMIT_SOURCE: &str = "agent-chat";

/// Read-only seats: a mirrored thread, no send path (AC4 + amend 2026-11-17).
pub const READONLY_PREFIXES: &[&str] = &["remote:", "watch:"];

/// The main Orbitty agent. Its thread is the primary transcript, never here.
pub const MAIN_SEAT: &str = "orbitty";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SendStep {
    /// A row with this key already landed: never deliver twice.
    Already(String),
    /// herdr seat with hc up: `hc send` is the primary path.
    Herdr,
    /// No herdr path: the seat's wake inbox (read on its next run).
    Inbox,
}

/// Pure routing table, mirrored on the TS side (`sendRoute`).
pub(crate) fn send_step(seen_via: Option<&str>, herdr_seat: bool, herdr_up: bool) -> SendStep {
    match seen_via {
        Some(v) => SendStep::Already(v.to_string()),
        None if herdr_seat && herdr_up => SendStep::Herdr,
        None => SendStep::Inbox,
    }
}

/// "agent:c-1" → "agent_c-1" (the file-name rule 68's `seat_ok` ships).
pub(crate) fn seat_key(seat: &str) -> Result<String, String> {
    let s = seat.trim();
    if s.is_empty() {
        return Err("chat needs a seat".to_string());
    }
    if s.len() > 64 {
        return Err("seat refused: longer than 64 characters".to_string());
    }
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if c == ':' {
            out.push('_');
        } else {
            return Err(format!(
                "seat refused: {s:?} — letters, digits, :, _ and - only"
            ));
        }
    }
    Ok(out)
}

fn seat_file(chats: &Path, seat: &str) -> Result<PathBuf, String> {
    Ok(chats.join(format!("{}.jsonl", seat_key(seat)?)))
}

/// AC4 route for a seat, mirrored on the TS side.
pub(crate) fn route_for(seat: &str) -> &'static str {
    let s = seat.trim();
    if READONLY_PREFIXES.iter().any(|p| s.starts_with(p)) {
        "readonly"
    } else if s == MAIN_SEAT {
        "companion"
    } else {
        "inbox"
    }
}

/// The rows a chat shows: mirror rows (68) always, chat rows deduped by
/// key (a fallback rewrite wins), oldest first, last SHOW kept (AC5).
pub(crate) fn rows_for_display(file: &Path) -> Vec<Value> {
    let Ok(f) = fs::File::open(file) else {
        return Vec::new();
    };
    // (first line no, key, row): the position of the first write, the
    // content of the last (the inbox rewrite after a herdr miss).
    let mut keyed: Vec<(usize, String, Value)> = Vec::new();
    let mut out: Vec<(usize, Value)> = Vec::new();
    let mut line_no = 0usize;
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        line_no += 1;
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if v.get("text").and_then(Value::as_str).is_none() {
            continue;
        }
        let row = display_row_of(&v);
        match v.get("key").and_then(Value::as_str).map(str::to_string) {
            Some(k) => match keyed.iter().position(|(_, ek, _)| *ek == k) {
                Some(pos) => keyed[pos].2 = row,
                None => keyed.push((line_no, k, row)),
            },
            None => out.push((line_no, row)),
        }
    }
    for (ln, _, row) in keyed {
        out.push((ln, row));
    }
    out.sort_by_key(|(ln, _)| *ln);
    let rows: Vec<Value> = out.into_iter().map(|(_, r)| r).collect();
    let start = rows.len().saturating_sub(SHOW);
    rows[start..].to_vec()
}

fn display_row_of(v: &Value) -> Value {
    json!({
        "role": v.get("role").and_then(Value::as_str).unwrap_or("them"),
        "text": v.get("text").and_then(Value::as_str).unwrap_or(""),
        "via": v.get("via").and_then(Value::as_str),
    })
}

/// Last `via` already recorded for this key (the no-double-send check).
fn seen_via(file: &Path, key: &str) -> Option<String> {
    let Ok(f) = fs::File::open(file) else {
        return None;
    };
    let mut found: Option<String> = None;
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if v.get("key").and_then(Value::as_str) == Some(key) {
            found = v.get("via").and_then(Value::as_str).map(str::to_string);
        }
    }
    found
}

fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Append one JSON row. 0600, append-only, same law as 68's seat files.
fn append_row(file: &Path, row: &Value) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        ensure_dir(dir)?;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(file)
        .map_err(|e| format!("open {}: {e}", file.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(file, fs::Permissions::from_mode(0o600));
    }
    let text = serde_json::to_string(row).map_err(|e| format!("row: {e}"))?;
    writeln!(f, "{text}").map_err(|e| format!("write {}: {e}", file.display()))?;
    f.sync_all()
        .map_err(|e| format!("sync {}: {e}", file.display()))?;
    Ok(())
}

/// AC5: one archive line per send, src `agent-chat:<seat>` (F1 sink).
fn archive_turn(seat: &str, text: &str) {
    let Some(root) = crate::companion::mouth_archive::archive_root() else {
        return;
    };
    let (_, ts) = crate::companion::mouth_archive::ct_stamp(chrono::Utc::now());
    let line = crate::companion::mouth_archive::ArchiveLine {
        v: 1,
        id: crate::event_log::uuid_v4_hex(),
        ts,
        role: "you".into(),
        mode: "agent-chat".into(),
        lane: "agent-chat".into(),
        model: "orbitty-chat".into(),
        session: None,
        text: text.to_string(),
        src: format!("{EMIT_SOURCE}:{seat}"),
    };
    if let Err(e) = crate::companion::mouth_archive::append(&root, &line) {
        eprintln!("orbitty: agent-chat archive: {e}");
    }
}

#[derive(Debug)]
pub(crate) struct SendOut {
    pub via: String,
    pub note: String,
    pub rows_written: usize,
}

/// The whole send, file-first, with the two doors injected so a test needs
/// no app handle. The row lands BEFORE the delivery: a crash after the
/// write leaves the key recorded, and a retry answers "already" instead
/// of sending twice. A herdr miss rewrites the row through the inbox.
#[allow(clippy::too_many_arguments)]
pub(crate) fn send_at(
    chats: &Path,
    seat: &str,
    text: &str,
    key: &str,
    herdr_seat: bool,
    herdr_up: bool,
    deliver: &dyn Fn(&str, &str) -> Result<(), String>,
    inbox: &dyn Fn(&str, &str, &str) -> Result<(), String>,
    archiver: &dyn Fn(&str, &str),
) -> Result<SendOut, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("nothing to send".to_string());
    }
    if route_for(seat) == "readonly" {
        return Err("read-only seat: a mirror is a copy, not a send path".to_string());
    }
    if seat.trim() == MAIN_SEAT {
        return Err("the main thread keeps its own composer".to_string());
    }
    if key.trim().is_empty() {
        return Err("send needs a key".to_string());
    }
    let file = seat_file(chats, seat)?;
    let step = send_step(seen_via(&file, key).as_deref(), herdr_seat, herdr_up);
    match step {
        SendStep::Already(via) => Ok(SendOut {
            via,
            note: "already delivered — not sent twice".into(),
            rows_written: 0,
        }),
        SendStep::Herdr => {
            // Record first (crash = at-most-once), then hc send.
            append_row(&file, &json!({"role": "you", "text": t, "key": key, "via": "herdr"}))?;
            archiver(seat, t);
            match deliver(seat, t) {
                Ok(()) => Ok(SendOut {
                    via: "herdr".into(),
                    note: "sent via herdr".into(),
                    rows_written: 1,
                }),
                Err(e) => {
                    // Herdr missing/down: the inbox is the fallback; the
                    // rewrite row wins the display and the record.
                    append_row(
                        &file,
                        &json!({"role": "you", "text": t, "key": key, "via": "inbox"}),
                    )?;
                    inbox(seat, key, t)?;
                    Ok(SendOut {
                        via: "inbox".into(),
                        note: format!("herdr down ({e}) — delivered to inbox"),
                        rows_written: 2,
                    })
                }
            }
        }
        SendStep::Inbox => {
            append_row(&file, &json!({"role": "you", "text": t, "key": key, "via": "inbox"}))?;
            archiver(seat, t);
            inbox(seat, key, t)?;
            Ok(SendOut {
                via: "inbox".into(),
                note: "delivered to inbox — read on this seat's next run".into(),
                rows_written: 1,
            })
        }
    }
}

fn herdr_seat_run(app: &AppHandle, seat: &str) -> Option<crate::state::AgentRunHerdr> {
    let card = seat.trim().strip_prefix("agent:")?;
    let st = crate::state::load_state(app).ok()?;
    st.agent_runs
        .iter()
        .find(|r| r.card_id == card)
        .and_then(|r| r.herdr.clone())
}

fn label_for(app: &AppHandle, seat: &str) -> String {
    let s = seat.trim();
    if let Some(card) = s.strip_prefix("agent:") {
        if let Ok(st) = crate::state::load_state(app) {
            if let Some(c) = st.kanban_cards.iter().find(|c| c.id == card) {
                if !c.title.is_empty() {
                    return c.title.clone();
                }
            }
        }
        return format!("agent {card}");
    }
    s.to_string()
}

/// Through wake's public API only: a seat subscribes to agent-chat emits
/// once (fixed id, replace-on-write), then the line lands in its inbox.
fn inbox_emit(app: &AppHandle, seat: &str, key: &str, text: &str) -> Result<(), String> {
    let sub = json!({
        "seat": seat,
        "source": "emit",
        "e_types": [EMIT_SOURCE],
        "id": format!("{EMIT_SOURCE}:{seat}"),
        "dedupe_s": 0,
        "max_per_hour": 3600,
    });
    if let Err(e) = crate::wake::call(app, "wake.subscribe", &sub, "user") {
        // Off (wake_core) or seq not armed: the caller reports the miss.
        return Err(format!("wake inbox: {e}"));
    }
    let emit = json!({
        "source": EMIT_SOURCE,
        "key": key,
        "summary": text,
        "seat": seat,
    });
    crate::wake::call(app, "wake.emit", &emit, "user")
        .map(|_| ())
        .map_err(|e| format!("wake inbox: {e}"))
}

#[tauri::command]
pub fn agent_chat_load(app: AppHandle, seat: String) -> Result<Value, String> {
    if !crate::flags::on(&app, FLAG) {
        return Err(crate::flags::refusal("the seat chat", FLAG));
    }
    let chats = crate::companion::thread_mirror::chats_dir(&app)?;
    let file = seat_file(&chats, &seat)?;
    let route = route_for(&seat);
    let note = if route == "readonly" {
        "read-only: this seat's thread is a mirrored copy — no send path"
    } else {
        ""
    };
    Ok(json!({
        "seat": seat.trim(),
        "label": label_for(&app, &seat),
        "route": route,
        "rows": rows_for_display(&file),
        "note": note,
    }))
}

#[tauri::command]
pub fn agent_chat_send(
    app: AppHandle,
    seat: String,
    text: String,
    key: String,
) -> Result<Value, String> {
    if !crate::flags::on(&app, FLAG) {
        return Err(crate::flags::refusal("the seat chat", FLAG));
    }
    let chats = crate::companion::thread_mirror::chats_dir(&app)?;
    let herdr_seat = herdr_seat_run(&app, &seat).is_some();
    let herdr_up = crate::herdr::core::locate().is_some();
    let inbox_app = app.clone();
    let inbox = move |s: &str, k: &str, t: &str| inbox_emit(&inbox_app, s, k, t);
    let out = send_at(
        &chats,
        &seat,
        &text,
        &key,
        herdr_seat,
        herdr_up,
        &|s, t| crate::herdr::client::deliver_wake(s, t),
        &inbox,
        &|s, t| archive_turn(s, t),
    )?;
    Ok(json!({ "via": out.via, "note": out.note, "rows": out.rows_written }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("orbitty-achat-{label}-{n}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rows(file: &Path) -> Vec<Value> {
        fs::read_to_string(file)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    #[test]
    fn seat_key_folds_the_colon() {
        assert_eq!(seat_key("agent:c-1").unwrap(), "agent_c-1");
        assert!(seat_key("agent:c-1 x").is_err());
        assert!(seat_key("").is_err());
        assert!(seat_key(&"a".repeat(65)).is_err());
    }

    #[test]
    fn route_table() {
        assert_eq!(route_for("agent:c-1"), "inbox");
        assert_eq!(route_for("remote:x"), "readonly");
        assert_eq!(route_for("watch:x"), "readonly");
        assert_eq!(route_for("orbitty"), "companion");
        assert_eq!(route_for("window:abc"), "inbox");
    }

    #[test]
    fn send_step_table() {
        assert!(matches!(send_step(None, true, true), SendStep::Herdr));
        assert!(matches!(send_step(None, true, false), SendStep::Inbox));
        assert!(matches!(send_step(None, false, true), SendStep::Inbox));
        assert!(matches!(send_step(Some("herdr"), true, true), SendStep::Already(_)));
        assert!(matches!(send_step(Some("inbox"), false, false), SendStep::Already(_)));
    }

    #[test]
    fn seat_thread_0600_append() {
        let dir = scratch("0600");
        let file = seat_file(&dir, "agent:c-1").unwrap();
        let hits = std::cell::Cell::new(0);
        let out = send_at(
            &dir, "agent:c-1", "hi there", "k1", false, false,
            &|_, _| Ok(()), &|_, _, _| { hits.set(hits.get() + 1); Ok(()) }, &|_, _| {},
        )
        .unwrap();
        assert_eq!(out.via, "inbox");
        assert_eq!(hits.get(), 1);
        assert_eq!(rows(&file).len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "seat file is 0600");
        }
        let shown = rows_for_display(&file);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0]["role"], "you");
        assert_eq!(shown[0]["text"], "hi there");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_non_herdr_seat_uses_inbox() {
        let dir = scratch("nonherdr");
        let hc = std::cell::Cell::new(0);
        let inbox = std::cell::Cell::new(0);
        // herdr_seat=false: the hc door must never open.
        let out = send_at(
            &dir, "agent:c-2", "plain", "k2", false, true,
            &|_, _| { hc.set(hc.get() + 1); Ok(()) },
            &|_, _, _| { inbox.set(inbox.get() + 1); Ok(()) }, &|_, _| {},
        )
        .unwrap();
        assert_eq!((hc.get(), inbox.get()), (0, 1));
        assert_eq!(out.via, "inbox");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_to_herdr_seat_uses_hc_send() {
        let dir = scratch("herdr");
        let hc = std::cell::Cell::new(0);
        let inbox = std::cell::Cell::new(0);
        let out = send_at(
            &dir, "agent:c-3", "via hc", "k3", true, true,
            &|seat, text| {
                assert_eq!((seat, text), ("agent:c-3", "via hc"));
                hc.set(hc.get() + 1);
                Ok(())
            },
            &|_, _, _| { inbox.set(inbox.get() + 1); Ok(()) },
            &|_, _| {},
        )
        .unwrap();
        assert_eq!((hc.get(), inbox.get()), (1, 0));
        assert_eq!(out.via, "herdr");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_herdr_missing_uses_inbox_with_notice() {
        let dir = scratch("hcmissing");
        let inbox = std::cell::Cell::new(0);
        let out = send_at(
            &dir, "agent:c-4", "still there?", "k4", true, false,
            &|_, _| Err("hc missing".into()),
            &|_, _, _| { inbox.set(inbox.get() + 1); Ok(()) },
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(inbox.get(), 1);
        assert_eq!(out.via, "inbox");
        assert!(
            out.note.contains("delivered to inbox"),
            "notice says the path: {}",
            out.note
        );
        // The rewrite row wins the display; the thread shows one line.
        let shown = rows_for_display(&seat_file(&dir, "agent:c-4").unwrap());
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0]["via"], "inbox");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_herdr_crash_no_double_send() {
        // Crash after the row landed: the retry answers already, and no
        // door opens a second time.
        let dir = scratch("crash");
        let file = seat_file(&dir, "agent:c-5").unwrap();
        append_row(&file, &json!({"role": "you", "text": "half", "key": "k5", "via": "herdr"}))
            .unwrap();
        let hc = std::cell::Cell::new(0);
        let inbox = std::cell::Cell::new(0);
        let out = send_at(
            &dir, "agent:c-5", "half", "k5", true, true,
            &|_, _| { hc.set(hc.get() + 1); Ok(()) },
            &|_, _, _| { inbox.set(inbox.get() + 1); Ok(()) }, &|_, _| {},
        )
        .unwrap();
        assert_eq!((hc.get(), inbox.get()), (0, 0));
        assert_eq!(out.rows_written, 0);
        assert!(out.note.contains("already delivered"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remote_seat_is_read_only() {
        let dir = scratch("ro");
        let err = send_at(
            &dir, "remote:x", "nope", "k6", false, false,
            &|_, _| Ok(()), &|_, _, _| Ok(()), &|_, _| {},
        )
        .unwrap_err();
        assert!(err.contains("read-only"));
        // And no file was created for a read-only seat.
        assert!(!seat_file(&dir, "remote:x").unwrap().exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn main_thread_refused() {
        let dir = scratch("main");
        let err = send_at(
            &dir, "orbitty", "nope", "k7", false, false,
            &|_, _| Ok(()), &|_, _, _| Ok(()), &|_, _| {},
        )
        .unwrap_err();
        assert!(err.contains("main thread"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn archive_src_agent_chat() {
        // The archiver injection is the same fn the command wires; with a
        // test root installed the line lands with src `agent-chat:<seat>`.
        let dir = scratch("arch");
        let root = dir.join("companions");
        crate::companion::mouth_archive::install_root(Some(root.clone()));
        send_at(
            &dir, "agent:c-6", "log me #bug", "k8", false, false,
            &|_, _| Ok(()), &|_, _, _| Ok(()),
            &|seat, text| archive_turn(seat, text),
        )
        .unwrap();
        let arch = root.join("archive");
        let mut files: Vec<PathBuf> = fs::read_dir(&arch)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        let text = fs::read_to_string(&files[0]).unwrap();
        let line: Value =
            serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(line["src"], "agent-chat:agent:c-6");
        assert_eq!(line["role"], "you");
        assert_eq!(line["text"], "log me #bug");
        crate::companion::mouth_archive::install_root(None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_hc_send_spawns_hc() {
        // The real door: the same deliver_wake the command injects, against
        // the fake hc — proving herdr seats ride `hc send --json <seat>`.
        let _g = crate::herdr::client::TEST_GATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = scratch("realhc");
        let hlog = dir.join("hc.log");
        let hc = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_hc/hc");
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&hc).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&hc, perms).unwrap();
        }
        crate::herdr::core::set_bin_override(Some(hc));
        crate::herdr::client::force_flag(Some(true));
        crate::herdr::client::set_child_env(vec![
            ("FAKE_HC_MODE".into(), "live".into()),
            ("FAKE_HC_LOG".into(), hlog.display().to_string()),
        ]);
        let out = send_at(
            &dir, "agent:c-9", "hello hc", "k9", true, true,
            &|s, t| crate::herdr::client::deliver_wake(s, t),
            &|_, _, _| Err("inbox must not run".into()),
            &|_, _| {},
        )
        .unwrap();
        crate::herdr::client::reset_overrides();
        assert_eq!(out.via, "herdr");
        let log = fs::read_to_string(&hlog).unwrap();
        assert!(
            log.contains("send --json agent:c-9"),
            "hc log: {log}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_keeps_last_show_rows() {
        let dir = scratch("window");
        let file = seat_file(&dir, "agent:c-7").unwrap();
        for i in 0..(SHOW + 10) {
            append_row(
                &file,
                &json!({"role": if i % 2 == 0 { "you" } else { "them" }, "text": format!("m{i}"), "key": format!("k{i}")}),
            )
            .unwrap();
        }
        let shown = rows_for_display(&file);
        assert_eq!(shown.len(), SHOW);
        assert_eq!(shown[0]["text"], "m10");
        assert_eq!(shown[SHOW - 1]["text"], format!("m{}", SHOW + 9));
        let _ = fs::remove_dir_all(&dir);
    }
}
