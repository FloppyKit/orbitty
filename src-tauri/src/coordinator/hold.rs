//! GO-ORBITTY-HOLD-OR-RESUME (69). Orbitty is the mouth only for a session
//! it holds. A launch records a resume token; a later `hold send` resumes that
//! token instead of starting a second harness. No adapter per app: the door is
//! `orbittyctl hold send` (and `hold resume` for a session Orbitty did not
//! start), which is the same `hold.send` / `hold.resume` control verb.
//!
//! Two files, both under app data:
//! - `holds/<seat>.json` — what the launch door already passed (harness,
//!   workspace, session name). Written once per successful launch while the
//!   `hold_mouth` flag is on. Off: nothing is written at all.
//! - `chats/<seat>.jsonl` — the seat file. A hold appends
//!   `{"role":"hold","text":"…"}`, mode 0600. Never `companion.turns`, never a
//!   `state.json` field.
//!
//! A hold in flight is `holds/<token>` (no `.json`, so it can never be
//! mistaken for a launch record). The claim is an exclusive create (`O_EXCL`),
//! so two `hold send` of one token cannot both spawn; while that file is
//! younger than 30 minutes a second hold refuses — two holders of one token are
//! out of scope. The file is removed when the run finishes.
//!
//! S0: the resume flags below were read from the harnesses' own `--help` on
//! 2026-11-17, in this worktree. Nothing is invented and no window is scraped.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use tauri::Manager;

/// The one flag. Off means `launch_agent` is unchanged: no hold file, and the
/// launch script is the same script it wrote before this GO.
pub const FLAG: &str = "hold_mouth";

/// App-data folder the launch records live in.
pub const HOLDS_DIR: &str = "holds";

/// `role` on every row this module appends to a seat file.
pub const ROLE: &str = "hold";

/// A hold file this young still holds its token. 30 minutes.
pub const YOUNG_SECS: u64 = 30 * 60;

/// A resume that runs longer than this is killed and says so. The control
/// socket's own read guard is 360s, so this stays under it.
pub const RUN_TIMEOUT_SECS: u64 = 300;

/// No token, or a harness with no recorded resume flag: one error string, no
/// spawn. Both cases are this exact line.
pub const NO_TOKEN: &str = "no resume token";

/// S0. The resume flag each harness already has, from its own `--help`:
/// - `pi` — `--session <path|id>` opens a session by file path or full/partial
///   id (`--resume` is an interactive picker, so it is not the headless one;
///   `--name` is the settle name a door may have passed). `-p` (`--print`) is
///   what makes pi "process prompt and exit" — without it a hold sits in the
///   TUI and never answers the mouth.
/// - `goose` — `--resume` together with `--session-id <ID>` (goose run's own
///   help: `--session-id` "Requires --resume").
/// - `cursor` / `cursor-agent` — `--resume [chatId]`.
/// - `grok` — `--resume [<SESSION_ID_OR_TITLE>]` (the companion door already
///   calls it this way in `grok_args`).
///
/// `None` = no recorded resume flag, so that harness refuses: the GO says a
/// missing binary/flag refuses resume rather than inventing a flag. `hermes`
/// and `opencode` have none recorded.
pub fn resume_flag(harness: &str) -> Option<&'static str> {
    match harness.trim().to_ascii_lowercase().as_str() {
        "pi" => Some("--session"),
        "goose" => Some("--resume"),
        "cursor" | "cursor-agent" => Some("--resume"),
        "grok" => Some("--resume"),
        _ => None,
    }
}

/// The argv that resumes `token` with `line`, using only the flags recorded in
/// S0. A missing token and a harness with no recorded flag are the same one
/// error ([`NO_TOKEN`]) — nothing is spawned, no picker, no URL, no `open`.
pub fn resume_argv(harness: &str, token: &str, line: &str) -> Result<Vec<String>, String> {
    let token = token.trim();
    let line = line.trim();
    if token.is_empty() {
        return Err(NO_TOKEN.to_string());
    }
    if line.is_empty() {
        return Err("hold send needs a line — hold send --seat S --token T -- \"text\"".to_string());
    }
    if resume_flag(harness).is_none() {
        return Err(NO_TOKEN.to_string());
    }
    let argv: Vec<String> = match harness.trim().to_ascii_lowercase().as_str() {
        "pi" => vec![
            "pi".into(),
            // `--session` takes a path or an id.
            "--session".into(),
            token.into(),
            // `-p` (`--print`): non-interactive, process the prompt and exit.
            // pi's own help puts it in the options, so it goes before `--`.
            "-p".into(),
            // `--` ends the options so a line that starts with `-` is still
            // the message.
            "--".into(),
            line.into(),
        ],
        "goose" => vec![
            "goose".into(),
            "run".into(),
            "-q".into(),
            "--resume".into(),
            "--session-id".into(),
            token.into(),
            // Equals form, one argv: clap takes everything after `=`
            // literally, even a line that starts with `-`.
            format!("--text={line}"),
        ],
        "cursor" | "cursor-agent" => vec![
            "cursor-agent".into(),
            "--resume".into(),
            token.into(),
            // `-p`: print, not the interactive TUI. `--`: the prompt.
            "-p".into(),
            "--".into(),
            line.into(),
        ],
        "grok" => vec![
            "grok".into(),
            "--resume".into(),
            token.into(),
            // The one-shot prompt flag the companion door already uses.
            format!("--single={line}"),
        ],
        other => {
            let _ = other;
            return Err(NO_TOKEN.to_string());
        }
    };
    Ok(argv)
}

/// What a launch door already passed, written to `holds/<seat>.json`. Three
/// named fields plus the herdr pane when the launcher already held one (that
/// seat answers through `hc send`, never a second process).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub harness: String,
    pub workspace: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub herdr: String,
}

/// The session name the door already has. No door passes `--name` today: pi
/// hands the query file as its first message, so the query file's name is the
/// name the door has. Pure.
pub fn session_name(query: &Path) -> String {
    query
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// The hold line for one launch — and the flag argument is the whole contract.
/// `on == false` is `None`: nothing is written, the launch is unchanged.
pub fn hold_line(
    on: bool,
    harness: &str,
    workspace: &str,
    query: &Path,
    herdr: Option<&str>,
) -> Option<Hold> {
    if !on {
        return None;
    }
    Some(Hold {
        harness: harness.trim().to_ascii_lowercase(),
        workspace: workspace.trim().to_string(),
        session: session_name(query),
        herdr: herdr.unwrap_or("").trim().to_string(),
    })
}

/// `<app data>/holds` — the launch records and the in-flight hold files.
pub fn holds_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| d.join(HOLDS_DIR))
        .map_err(|e| format!("app data dir: {e}"))
}

/// `<app data>/chats` — where the seat files live (thread_mirror owns the
/// folder name; this module only appends to it).
fn chats_dir(appdata: &Path) -> PathBuf {
    appdata.join(crate::companion::thread_mirror::CHATS_DIR)
}

/// Write `holds/<seat>.json` for a launch that happened. `None` (flag off)
/// writes nothing at all — not even the folder. Never fails a launch: the
/// caller ignores the error.
pub fn record_launch(
    app: &tauri::AppHandle,
    seat: &str,
    hold: Option<Hold>,
) -> Result<Option<PathBuf>, String> {
    let Some(hold) = hold else { return Ok(None) };
    let seat = id_ok(seat, "seat")?;
    let dir = holds_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join(format!("{seat}.json"));
    let text = serde_json::to_string_pretty(&hold).map_err(|e| format!("hold row: {e}"))? + "\n";
    write_0600(&path, text.as_bytes())?;
    Ok(Some(path))
}

/// The launch record for one seat, if a launch wrote one.
pub fn read_hold(appdata: &Path, seat: &str) -> Result<Option<Hold>, String> {
    let seat = id_ok(seat, "seat")?;
    let path = appdata.join(HOLDS_DIR).join(format!("{seat}.json"));
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    serde_json::from_str::<Hold>(&raw)
        .map(Some)
        .map_err(|e| format!("{} is not a hold record: {e}", path.display()))
}

/// What one hold did. Serialized straight into the control reply.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Sent {
    pub seat: String,
    pub token: String,
    /// The door that answered: `argv` (the resume argv ran) or `hc send` (a
    /// herdr pane the launcher already held answered in place).
    pub via: String,
    /// The seat file this hold appended to.
    pub file: String,
    /// Rows appended to the seat file (0 = the reply stayed in the pane).
    pub lines: usize,
    /// The stdout that landed, trimmed. Empty when `via` is `hc send`.
    pub text: String,
}

/// `hold send`: resume a session Orbitty holds. `harness` is the door to resume
/// (None = read it from `holds/<seat>.json`, which is what the launcher wrote).
pub fn hold_send(
    app: &tauri::AppHandle,
    seat: &str,
    harness: Option<&str>,
    token: &str,
    line: &str,
) -> Result<Sent, String> {
    let seat = id_ok(seat, "seat")?;
    let token = id_ok(token, "token")?;
    let line = line.trim();
    if line.is_empty() {
        return Err("hold send needs a line — hold send --seat S --token T -- \"text\"".to_string());
    }
    let data = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("app data dir: {e}"))?;
    let record = read_hold(&data, &seat)?;
    let harness = match harness.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => h.to_ascii_lowercase(),
        None => match record.as_ref() {
            Some(r) => r.harness.clone(),
            None => {
                return Err(format!(
                    "hold send: no hold for seat {seat} — pass --harness"
                ))
            }
        },
    };
    // A herdr pane the launcher already held answers through the existing
    // `hc send` path (`client::prompt_with`, the same one the launcher's own
    // query submit uses — core `hc send`, or the TUI `agent prompt`). No
    // second pi, no argv. The pane decides only when the caller's door is the
    // record's own harness (`pane_for`).
    if let Some(agent) = pane_for(record.as_ref(), &harness) {
        let alive = crate::herdr::agent_alive(&agent);
        // The run row is only needed for a pane the probe says is up.
        let seat_run = if matches!(alive, Some(true)) {
            herdr_seat(app, &agent)
        } else {
            None
        };
        match herdr_gate(alive, seat_run.is_some()) {
            // Gone is the only answer that may spawn: `None` is maybe-alive (no
            // CLI, a timeout, core down, bad JSON) and a live pane without a
            // run row is still a live pane. A second process there is the bug
            // this GO exists to stop, so both refuse in one line.
            Gate::Argv => {}
            Gate::Pane => {
                let (bin, run) = seat_run.expect("Pane means the run row is there");
                return send_held(&data, &seat, &token, line, SystemTime::now(), &|held| {
                    crate::herdr::client::prompt_with(&bin, &run, held).map(|_| String::new())
                });
            }
            Gate::PaneWithoutRun => {
                return Err(format!(
                    "hold send: herdr pane {agent} is up but has no run row — not spawning a second harness"
                ))
            }
            Gate::MaybeAlive => {
                return Err(format!(
                    "hold send: herdr pane {agent} did not answer the probe — not spawning a second harness"
                ))
            }
        }
    }
    let argv = resume_argv(&harness, &token, line)?;
    let cwd = record
        .as_ref()
        .map(|r| PathBuf::from(r.workspace.trim()))
        .filter(|p| p.is_dir());
    send_at(&data, &seat, &token, &argv, cwd.as_deref(), SystemTime::now())
}

/// The pane a seat's hold record names, when the caller's door is the record's
/// own harness. `None` = no pane, or a pane of a harness the caller did not ask
/// for: a `--harness` the caller named never loses to a different pane.
pub fn pane_for(record: Option<&Hold>, harness: &str) -> Option<String> {
    let record = record?;
    if !record.harness.trim().eq_ignore_ascii_case(harness.trim()) {
        return None;
    }
    let agent = record.herdr.trim();
    if agent.is_empty() {
        None
    } else {
        Some(agent.to_string())
    }
}

/// What the herdr gate decides for one seat. Pure, so the rule is testable.
/// Only `Some(false)` — the probe says the harness is gone — lets the resume
/// argv spawn. `Some(true)` answers in place through `hc send`, and refuses if
/// the pane has no run row; `None` is maybe-alive and refuses too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// No pane on this seat, or its harness is gone: the resume argv may run.
    Argv,
    /// A live pane the launcher already held: `hc send`, no spawn.
    Pane,
    /// A live pane with no run row: refuse, do not spawn.
    PaneWithoutRun,
    /// The probe could not answer: refuse, do not spawn.
    MaybeAlive,
}

pub fn herdr_gate(alive: Option<bool>, has_run: bool) -> Gate {
    match alive {
        Some(false) => Gate::Argv,
        Some(true) if has_run => Gate::Pane,
        Some(true) => Gate::PaneWithoutRun,
        None => Gate::MaybeAlive,
    }
}

/// The herdr pen for one agent name: the hc binary this app talks to, and the
/// run row's own pen (so `prompt_with` picks core or TUI from `backend`).
fn herdr_seat(
    app: &tauri::AppHandle,
    agent: &str,
) -> Option<(PathBuf, crate::state::AgentRunHerdr)> {
    let bin = crate::herdr::locate()?;
    let st = crate::state::load_state(app).ok()?;
    let run = st
        .agent_runs
        .iter()
        .find_map(|r| {
            r.herdr
                .as_ref()
                .filter(|h| h.agent_name.trim() == agent)
                .cloned()
        })?;
    Some((bin, run))
}

/// The file dance around one answer. `run` is handed the line and returns the
/// text to append (empty = nothing to append, e.g. a pane reply).
fn send_held(
    appdata: &Path,
    seat: &str,
    token: &str,
    line: &str,
    now: SystemTime,
    run: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Sent, String> {
    let holds = appdata.join(HOLDS_DIR);
    let mark = holds.join(token);
    take_token(&mark, token, now)?;
    let out = run(line);
    let _ = fs::remove_file(&mark);
    let text = out?;
    Ok(Sent {
        seat: seat.to_string(),
        token: token.to_string(),
        via: "hc send".to_string(),
        file: chats_dir(appdata).join(format!("{seat}.jsonl")).display().to_string(),
        lines: 0,
        text,
    })
}

/// The same dance for the resume argv: take the token, run the argv, append its
/// stdout to `chats/<seat>.jsonl` as `{"role":"hold","text":"…"}`, then drop the
/// token. Nothing else is written — not `companion.turns`, not `state.json`.
pub(crate) fn send_at(
    appdata: &Path,
    seat: &str,
    token: &str,
    argv: &[String],
    cwd: Option<&Path>,
    now: SystemTime,
) -> Result<Sent, String> {
    let seat = id_ok(seat, "seat")?;
    let token = id_ok(token, "token")?;
    let holds = appdata.join(HOLDS_DIR);
    let mark = holds.join(&token);
    take_token(&mark, &token, now)?;
    let ran = run_argv(argv, cwd);
    // The token is free again whether the run worked or not.
    let _ = fs::remove_file(&mark);
    let text = ran?;
    let file = chats_dir(appdata).join(format!("{seat}.jsonl"));
    let mut lines = 0;
    if !text.is_empty() {
        append_row(&file, &text)?;
        lines = 1;
    }
    Ok(Sent {
        seat,
        token,
        via: "argv".to_string(),
        file: file.display().to_string(),
        lines,
        text,
    })
}

/// Take `holds/<token>`. The claim is an exclusive create (`O_EXCL`), not a
/// read-then-write: the control socket is one thread per connection, so two
/// `hold send` of one token can both find no file, and only one can create it.
/// A file that is already there refuses while it is young (two holders of one
/// token are out of scope). A stale one is taken over one racer at a time: the
/// takeover itself is an exclusive create on `<token>.takeover`, so only that
/// holder may clear the stale mark, and the create below is what decides a
/// racer that slips in after the clear. Always leaves the mark behind for the
/// caller to remove.
fn take_token(mark: &Path, token: &str, now: SystemTime) -> Result<(), String> {
    if let Some(dir) = mark.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let body = format!("{token}\n");
    match create_new_0600(mark, body.as_bytes()) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("open {}: {e}", mark.display())),
    }
    if held_young(mark, now) {
        return Err(held_err(token));
    }
    let Some(_claim) = takeover(mark, now)? else {
        return Err(held_err(token));
    };
    // Read the mark again under the claim. A racer that decided "stale" just
    // before this claim existed must not clear a mark that a takeover winner
    // created in between: a fresh mark is young, so it refuses here.
    if held_young(mark, now) {
        return Err(held_err(token));
    }
    // The claim is ours and the mark under it is stale, so it is ours to clear.
    // Another racer can only create the mark while it is absent — after this
    // unlink — and the create below is the one that decides that race.
    let _ = fs::remove_file(mark);
    match create_new_0600(mark, body.as_bytes()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(held_err(token)),
        Err(e) => Err(format!("open {}: {e}", mark.display())),
    }
}

fn held_err(token: &str) -> String {
    format!("hold {token} is already held — a second hold inside 30 minutes refuses")
}

/// One racer's claim on a stale mark, removed when the takeover ends.
struct Claim(PathBuf);

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// `<token>.takeover` — the one-racer-at-a-time right to clear a stale mark.
/// Contains `.`, so it can never be mistaken for a token or for a
/// `<seat>.json` launch record.
fn takeover_path(mark: &Path) -> PathBuf {
    let stem = mark
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    mark.with_file_name(format!("{stem}.takeover"))
}

/// `Some(claim)` when this caller may take a stale mark over; `None` when
/// another racer is already doing it. A claim file left behind by a dead
/// takeover is stale on the same 30 minutes as a mark.
fn takeover(mark: &Path, now: SystemTime) -> Result<Option<Claim>, String> {
    let path = takeover_path(mark);
    for _ in 0..2 {
        match create_new_0600(&path, b"takeover\n") {
            Ok(()) => return Ok(Some(Claim(path))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("open {}: {e}", path.display())),
        }
        if held_young(&path, now) {
            return Ok(None);
        }
        // A dead takeover's claim is litter; clear it and try once more.
        let _ = fs::remove_file(&path);
    }
    Ok(None)
}

/// Create `path` only when it is not there (`O_EXCL`), mode 0600. This is the
/// token lock: two callers cannot both win it.
fn create_new_0600(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    restrict_0600(path);
    f.write_all(bytes)?;
    f.sync_all()
}

/// True while a hold file is younger than [`YOUNG_SECS`]. A file whose age
/// cannot be read (or whose mtime is in the future) counts as held: refusing
/// twice is the safe side of two holders.
fn held_young(mark: &Path, now: SystemTime) -> bool {
    let Ok(meta) = fs::metadata(mark) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return true;
    };
    match now.duration_since(mtime) {
        Ok(age) => age < Duration::from_secs(YOUNG_SECS),
        Err(_) => true,
    }
}

/// One argv, stdout only, no stdin, killed on the deadline. A non-zero exit is
/// one honest line (its last stderr line), never the whole dump.
fn run_argv(argv: &[String], cwd: Option<&Path>) -> Result<String, String> {
    let Some(bin) = argv.first() else {
        return Err("hold: empty argv".to_string());
    };
    let mut cmd = Command::new(bin);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = cmd.spawn().map_err(|e| format!("hold: {bin}: {e}"))?;
    // stderr is drained off-thread: a chatty harness must not fill the pipe
    // and wedge the wait.
    let stderr_h = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            use std::io::Read as _;
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            buf
        })
    });
    let deadline = Instant::now() + Duration::from_secs(RUN_TIMEOUT_SECS);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = child
                    .wait_with_output()
                    .map_err(|e| format!("hold: collect {bin} output: {e}"))?;
                if !status.success() {
                    let raw = stderr_h.and_then(|h| h.join().ok()).unwrap_or_default();
                    let text = String::from_utf8_lossy(&raw);
                    let last = text
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .map(|l| l.trim().to_string())
                        .unwrap_or_default();
                    return Err(if last.is_empty() {
                        format!("hold: {bin} exited {}", status.code().unwrap_or(-1))
                    } else {
                        format!("hold: {last}")
                    });
                }
                return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "hold: {bin} took longer than {RUN_TIMEOUT_SECS}s — killed"
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("hold: wait on {bin}: {e}")),
        }
    }
}

/// Append one `{"role":"hold","text":"…"}` row. The seat dir is 0700, the file
/// 0600 — same discipline as the mirror rows in the same file.
fn append_row(file: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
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
    restrict_0600(file);
    let row = serde_json::json!({ "role": ROLE, "text": text });
    let line = serde_json::to_string(&row).map_err(|e| format!("hold row: {e}"))?;
    writeln!(f, "{line}").map_err(|e| format!("write {}: {e}", file.display()))?;
    f.sync_all()
        .map_err(|e| format!("sync {}: {e}", file.display()))?;
    Ok(())
}

fn write_0600(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    restrict_0600(path);
    f.write_all(bytes)
        .map_err(|e| format!("write {}: {e}", path.display()))?;
    f.sync_all()
        .map_err(|e| format!("sync {}: {e}", path.display()))
}

fn restrict_0600(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// A seat, a token, a herdr pane: all three are file stems and argv words, so
/// letters, digits, `_` and `-` only, bounded. Empty is an honest error.
fn id_ok(id: &str, what: &str) -> Result<String, String> {
    let s = id.trim();
    if s.is_empty() {
        return Err(format!("hold send needs a {what}"));
    }
    if s.len() > 64 {
        return Err(format!("hold {what} refused: longer than 64 characters"));
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "hold {what} refused: {s:?} — letters, digits, _ and - only (it is a file name)"
        ));
    }
    Ok(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn body_of<'a>(src: &'a str, sig: &str) -> &'a str {
        let at = src.find(sig).unwrap_or_else(|| panic!("missing {sig}"));
        let rest = &src[at..];
        &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orbitty-hold-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files_under(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.display().to_string());
                }
            }
        }
        out.sort();
        out
    }

    // --- 7a: flag off, no hold line ------------------------------------

    #[test]
    fn flag_off_leaves_the_launch_script_without_a_hold_line() {
        // The `.command` builder is not touched by this GO: a flag-off launch
        // writes the same script it wrote before, so there is no hold line in
        // it to find.
        let builder = body_of(include_str!("cursor_perm.rs"), "fn agent_command_body(");
        assert!(!builder.to_ascii_lowercase().contains("hold"), "{builder}");
        // And this GO's own line, with the flag argument false, is nothing.
        let query = Path::new("/tmp/context/agent-a1.md");
        assert!(hold_line(false, "pi", "/tmp/ws", query, None).is_none());
        let on = hold_line(true, "pi", "/tmp/ws", query, None).expect("on is a line");
        assert_eq!(on.harness, "pi");
        assert_eq!(on.workspace, "/tmp/ws");
        assert_eq!(on.session, "agent-a1.md");
        assert_eq!(on.herdr, "");
        // Off is also nothing on disk: no holds folder, no file.
        let dir = scratch("off");
        assert!(record_launch_at(dir.as_path(), "seat-a", None).is_none());
        assert!(files_under(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    /// `record_launch` without an app handle, for the flag-off test.
    fn record_launch_at(appdata: &Path, seat: &str, hold: Option<Hold>) -> Option<PathBuf> {
        let hold = hold?;
        let dir = appdata.join(HOLDS_DIR);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{seat}.json"));
        write_0600(&path, serde_json::to_string_pretty(&hold).unwrap().as_bytes()).unwrap();
        Some(path)
    }

    // --- 7b: a harness with no recorded flag refuses, one line ---------

    #[test]
    fn no_resume_flag_refuses_and_names_no_window() {
        for harness in ["hermes", "opencode", "manual", "", "browser"] {
            let err = resume_argv(harness, "tok-1", "hello").unwrap_err();
            assert_eq!(err, NO_TOKEN, "{harness}");
            for banned in ["open", "://", "http", "osascript", "URL"] {
                assert!(!err.contains(banned), "{harness}: {err}");
            }
        }
        assert_eq!(resume_argv("pi", "  ", "hello").unwrap_err(), NO_TOKEN);
    }

    #[test]
    fn resume_argv_uses_only_the_s0_flags() {
        let pi = resume_argv("pi", "sess-1", "hello").unwrap();
        assert_eq!(pi[0], "pi");
        assert_eq!(pi[1], "--session");
        assert_eq!(pi[2], "sess-1");
        // `pi --help`: `-p, --print  Non-interactive mode: process prompt and
        // exit`. Without it the hold sits in the TUI and never answers.
        let p_at = pi
            .iter()
            .position(|a| a == "-p")
            .unwrap_or_else(|| panic!("pi argv needs -p: {pi:?}"));
        // An option, not the message: before the `--`.
        let dash = pi.iter().position(|a| a == "--").expect("-- ends options");
        assert!(p_at < dash, "-p before --: {pi:?}");
        assert_eq!(pi[dash + 1], "hello");
        assert_eq!(pi.len(), dash + 2, "nothing after the line: {pi:?}");

        let goose = resume_argv("goose", "20261117_1", "-dash line").unwrap();
        assert_eq!(goose[0], "goose");
        assert!(goose.contains(&"--resume".to_string()), "{goose:?}");
        assert!(goose.contains(&"--session-id".to_string()), "{goose:?}");
        assert!(goose.contains(&"--text=-dash line".to_string()), "{goose:?}");

        let cursor = resume_argv("cursor", "chat-9", "hello").unwrap();
        assert_eq!(cursor[0], "cursor-agent");
        assert!(cursor.contains(&"--resume".to_string()), "{cursor:?}");
        assert!(cursor.contains(&"-p".to_string()), "{cursor:?}");
        // The S0 flag is `--resume`; the door's own flag name is not invented.
        assert_eq!(resume_flag("cursor"), resume_flag("cursor-agent"));

        let grok = resume_argv("grok", "abc", "hello").unwrap();
        assert_eq!(grok[1], "--resume");
        assert!(grok.contains(&"--single=hello".to_string()), "{grok:?}");

        // Every argv is a harness binary: never `open`, never a URL.
        for argv in [pi, goose, cursor, grok] {
            assert!(!argv.iter().any(|a| a == "open"), "{argv:?}");
            assert!(!argv.iter().any(|a| a.contains("://")), "{argv:?}");
        }
    }

    // --- 7c: a second hold of one token refuses ------------------------

    /// The lock is the create, not a check: N racers on one token, one winner.
    fn race(times: usize, mark: PathBuf, token: &'static str, now: SystemTime) -> usize {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(times));
        let mut handles = Vec::new();
        for _ in 0..times {
            let mark = mark.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                take_token(&mark, token, now)
            }));
        }
        let results: Vec<Result<(), String>> =
            handles.into_iter().map(|h| h.join().unwrap()).collect();
        let won = results.iter().filter(|r| r.is_ok()).count();
        assert_eq!(won, 1, "exactly one holder: {results:?}");
        for r in results.iter().filter(|r| r.is_err()) {
            let err = r.as_ref().unwrap_err();
            assert!(err.contains("already held"), "{err}");
            assert!(!err.contains('\n'), "one line: {err}");
        }
        won
    }

    #[test]
    fn one_token_one_holder_under_a_race() {
        let dir = scratch("race");
        let mark = dir.join(HOLDS_DIR).join("tok-race");
        fs::create_dir_all(mark.parent().unwrap()).unwrap();
        race(8, mark.clone(), "tok-race", SystemTime::now());
        assert!(mark.exists(), "the winner left its mark");
        // No litter beside it: a takeover leaves nothing behind either.
        assert_eq!(files_under(&dir), vec![format!("{HOLDS_DIR}/tok-race")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_token_is_taken_over_by_exactly_one_racer() {
        let dir = scratch("race-stale");
        let mark = dir.join(HOLDS_DIR).join("tok-old");
        fs::create_dir_all(mark.parent().unwrap()).unwrap();
        // A real mtime 31 minutes back: stale against the real `now` the
        // racers pass, so a fresh mark they create is young and refuses.
        let f = fs::File::create(&mark).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(YOUNG_SECS + 60))
            .unwrap();
        drop(f);
        race(8, mark.clone(), "tok-old", SystemTime::now());
        assert_eq!(files_under(&dir), vec![format!("{HOLDS_DIR}/tok-old")]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A second `hold send` of one token while the first is still running: one
    /// refusal line, no second process, one row in the seat file.
    #[test]
    fn a_second_send_while_the_first_runs_refuses() {
        let dir = scratch("in-flight");
        let started = dir.join("started");
        let argv: Vec<String> = vec![
            "/bin/sh".into(),
            "-c".into(),
            format!("touch {}; sleep 0.4; echo one", started.display()),
        ];
        let first_dir = dir.clone();
        let first = std::thread::spawn(move || {
            send_at(&first_dir, "seat-a", "tok-live", &argv, None, SystemTime::now())
        });
        // Wait for the run itself, so the mark is certainly there.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !started.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(started.exists(), "the first run started");
        let echo: Vec<String> = vec!["/bin/echo".into(), "two".into()];
        let err = send_at(&dir, "seat-a", "tok-live", &echo, None, SystemTime::now())
            .expect_err("a second holder refuses");
        assert!(err.contains("already held"), "{err}");
        assert!(!err.contains('\n'), "one line: {err}");
        let one = first.join().unwrap().unwrap();
        assert_eq!(one.text, "one");
        let seat = dir.join("chats").join("seat-a.jsonl");
        let raw = fs::read_to_string(&seat).unwrap();
        assert_eq!(raw.lines().count(), 1, "only the first run wrote: {raw}");
        assert!(raw.contains("one") && !raw.contains("two"), "{raw}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn second_hold_of_one_token_refuses() {
        let dir = scratch("twice");
        let now = SystemTime::now();
        let argv: Vec<String> = vec!["/bin/echo".into(), "one".into()];
        let first = send_at(&dir, "seat-a", "tok", &argv, None, now).unwrap();
        assert_eq!(first.lines, 1);
        // The token was released: the same token runs again after the first.
        assert!(!dir.join(HOLDS_DIR).join("tok").exists(), "token released");
        // A hold file that is still there (a run in flight) refuses.
        fs::create_dir_all(dir.join(HOLDS_DIR)).unwrap();
        fs::write(dir.join(HOLDS_DIR).join("tok2"), "tok2\n").unwrap();
        let err = send_at(&dir, "seat-a", "tok2", &argv, None, now).unwrap_err();
        assert!(err.contains("already held"), "{err}");
        assert!(!err.contains('\n'), "one line: {err}");
        // Younger than 30 minutes refuses; older is taken over.
        let young = send_at(&dir, "seat-a", "tok2", &argv, None, now).is_err();
        assert!(young);
        let later = now + Duration::from_secs(YOUNG_SECS + 60);
        let took = send_at(&dir, "seat-a", "tok2", &argv, None, later).unwrap();
        assert_eq!(took.lines, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    // --- 7d: /bin/echo as the test double writes the seat file only ----

    #[test]
    fn echo_writes_the_seat_file_only() {
        let dir = scratch("echo");
        let now = SystemTime::now();
        let argv: Vec<String> = vec!["/bin/echo".into(), "resumed line".into()];
        let sent = send_at(&dir, "seat-a", "tok-a", &argv, None, now).unwrap();
        assert_eq!(sent.via, "argv");
        assert_eq!(sent.text, "resumed line");
        assert_eq!(sent.lines, 1);
        assert_eq!(files_under(&dir), vec!["chats/seat-a.jsonl".to_string()]);
        let seat = dir.join("chats").join("seat-a.jsonl");
        let raw = fs::read_to_string(&seat).unwrap();
        assert_eq!(
            raw,
            "{\"role\":\"hold\",\"text\":\"resumed line\"}\n".to_string()
        );
        // Nothing on the seat file but that row: no turn log, no state.
        assert_eq!(raw.lines().count(), 1);
        assert!(!raw.contains("companion"));
        let file_mode = fs::metadata(&seat).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600, "seat file is 0600");
        let dir_mode = fs::metadata(dir.join("chats")).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "chats dir is 0700");
        // The hold file is gone: one token, one holder, released.
        assert!(!dir.join(HOLDS_DIR).join("tok-a").exists());
        // A second run appends a second row, never overwrites.
        let again = send_at(&dir, "seat-a", "tok-a", &argv, None, now).unwrap();
        assert_eq!(again.lines, 1);
        assert_eq!(fs::read_to_string(&seat).unwrap().lines().count(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_argv_releases_the_token_and_writes_nothing() {
        let dir = scratch("fail");
        let now = SystemTime::now();
        let argv: Vec<String> = vec!["/bin/sh".into(), "-c".into(), "echo nope >&2; exit 3".into()];
        let err = send_at(&dir, "seat-a", "tok-f", &argv, None, now).unwrap_err();
        assert!(err.contains("nope"), "{err}");
        assert!(!dir.join(HOLDS_DIR).join("tok-f").exists(), "token released");
        assert!(!dir.join("chats").join("seat-a.jsonl").exists(), "no row");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ids_are_file_stems() {
        assert!(id_ok("seat-a_1", "seat").is_ok());
        assert!(id_ok("", "seat").is_err());
        assert!(id_ok("../seat", "seat").is_err());
        assert!(id_ok("a.json", "token").is_err(), "a token is never a hold record");
        assert!(id_ok(&"a".repeat(65), "token").is_err());
    }

    // --- 6: a herdr pane is only skipped when the probe says it is gone --

    #[test]
    fn only_a_dead_pane_lets_the_resume_argv_spawn() {
        use Gate::*;
        // `Some(false)` is the only exited answer (verify_close::herdr_exited).
        assert_eq!(herdr_gate(Some(false), false), Argv);
        assert_eq!(herdr_gate(Some(false), true), Argv);
        // A live pane answers through `hc send`, never a second process.
        assert_eq!(herdr_gate(Some(true), true), Pane);
        // Live but no run row: still a live pane, so refuse.
        assert_eq!(herdr_gate(Some(true), false), PaneWithoutRun);
        // `None` is maybe-alive: no CLI, a timeout, core down, bad JSON.
        assert_eq!(herdr_gate(None, false), MaybeAlive);
        assert_eq!(herdr_gate(None, true), MaybeAlive);
        for g in [PaneWithoutRun, MaybeAlive] {
            assert_ne!(g, Argv, "neither may fall through to the resume argv");
        }
    }

    #[test]
    fn hold_send_asks_the_gate_before_it_builds_an_argv() {
        let body = body_of(include_str!("hold.rs"), "pub fn hold_send(");
        let gate = body.find("herdr_gate(").expect("the gate is asked");
        let argv = body.find("resume_argv(").expect("the argv is built");
        assert!(gate < argv, "gate first, argv after: {body}");
        assert!(
            !body.contains("== Some(true)"),
            "maybe-alive must not read as held-or-dead: {body}"
        );
    }

    #[test]
    fn a_pane_only_answers_for_the_door_the_caller_named() {
        let pi = Hold {
            harness: "pi".into(),
            workspace: "/tmp/ws".into(),
            session: "agent-a1.md".into(),
            herdr: "t7".into(),
        };
        assert_eq!(pane_for(Some(&pi), "pi"), Some("t7".to_string()));
        assert_eq!(pane_for(Some(&pi), "PI "), Some("t7".to_string()));
        // `hold resume --harness hermes` must not lose to the pi pane.
        assert_eq!(pane_for(Some(&pi), "hermes"), None);
        assert_eq!(pane_for(None, "pi"), None);
        let bare = Hold {
            herdr: String::new(),
            ..pi
        };
        assert_eq!(pane_for(Some(&bare), "pi"), None, "no pane recorded");
    }

    #[test]
    fn a_hold_record_round_trips() {
        let dir = scratch("record");
        let hold = Hold {
            harness: "pi".into(),
            workspace: "/tmp/ws".into(),
            session: "agent-a1.md".into(),
            herdr: "t7".into(),
        };
        let path = record_launch_at(&dir, "seat-a", Some(hold.clone())).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(read_hold(&dir, "seat-a").unwrap(), Some(hold));
        assert_eq!(read_hold(&dir, "seat-b").unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
