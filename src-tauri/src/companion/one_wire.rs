//! Unified OpenAI-compatible 1-wire HTTP client.
//! Zero new Cargo deps: `/usr/bin/curl -sS -N` SSE. One connected model
//! or the honest 0-model line. CLI mouths (grok/goose/hermes) stay in
//! `coordinator/send.rs`.

use serde::Serialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::{AppHandle, Emitter};

pub const NO_MODEL_LINE: &str = "I don't have a model yet. Click Set up a model to connect one.";
pub const OLLAMA_BASE: &str = "http://127.0.0.1:11434";
pub const LMSTUDIO_BASE: &str = "http://127.0.0.1:1234";
pub const OPENROUTER_BASE: &str = "https://openrouter.ai/api/v1";
pub const OPENROUTER_FREE_MODEL: &str = "openrouter/free";
pub const HANDOFF_TOKEN: &str = "[[handoff]]";
pub(crate) const HOP_TURNS: usize = 6;
const HOP_HISTORY_CAP: usize = 1200;
const TOOL_HISTORY_TURNS: usize = 4;
const TOOL_EXCERPT_CHARS: usize = 140;
const TOOL_HISTORY_CAP: usize = 600;
const LIVE_TOOLS_RULES: &str = concat!(
    "Never invent or guess live state (board cards, open/focused windows, Needed cards, or Actions), ",
    "and never treat [now], [pocket], or recent chat as the current Kanban board. Always call the matching tool first.\n",
    "Call planets_and_board for board, planet, or task questions (not needed_list, unless asked specifically for Needed cards).\n",
    "To focus an app or window, call windows_list to find its id and then ALWAYS call windows_focus(id) — never stop after windows_list or ask for confirmation. ",
    "Never call claim_window unless the user explicitly asks to claim/attach a window onto a planet.\n",
    "When the user asks to create or add a shell Action / shortcut, ALWAYS call propose_action(name, command, ...). ",
    "Never claim the Action was already created or added; tell the user a Needed confirm card was opened for their approval.\n",
    "Keep replies concise and strictly grounded in tool results.\n",
    "Do not open or close replies with repeated time-of-day greetings like 'Good evening!' or 'Good morning!'.\n",
    "Never claim you closed, quit, deleted, launched, ran, or changed anything unless a tool you actually called returned \"ok\": true for that exact action. ",
    "windows_focus ONLY brings a window to the front and NEVER closes or quits an app. You do not have a tool to close/quit windows or apps, delete cards/planets, run shell commands, or launch agents. ",
    "When asked for an action you lack a tool for (such as closing an app or window), say plainly that you cannot do it directly (offer to focus it or let the user/Commander handle it) — never call windows_focus as a substitute and claim it closed.",
);

pub(crate) fn tool_blip_line(name: &str) -> &'static str {
    match name {
        "planets_and_board" => "Checking your board…",
        "needed_list" => "Checking Needed cards…",
        "windows_list" => "Checking open windows…",
        "windows_focus" => "Focusing window…",
        "claim_window" => "Claiming window…",
        "propose_action" => "Opening Action confirm card…",
        "action_list" => "Checking Actions…",
        "stars_read" | "stars_log" => "Checking Stars…",
        "tabbity_list" => "Checking tabs…",
        "state_summary" => "Checking Orbitty…",
        _ => "Working…",
    }
}

// --- SSE ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallFrag {
    pub index: usize,
    pub id: Option<String>,
    pub name: Option<String>,
    pub arguments: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SseEvent {
    Ignore,
    Done,
    Delta(String),
    ToolCalls(Vec<ToolCallFrag>),
}

/// One `data:` line. Unit-tested; no curl.
pub fn parse_sse_line(line: &str) -> SseEvent {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some(data) = line.strip_prefix("data:") else {
        return SseEvent::Ignore;
    };
    let data = data.trim();
    if data.is_empty() {
        return SseEvent::Ignore;
    }
    if data == "[DONE]" {
        return SseEvent::Done;
    }
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return SseEvent::Ignore;
    };
    let content = v
        .pointer("/choices/0/delta/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !content.is_empty() {
        return SseEvent::Delta(content.to_string());
    }
    let Some(arr) = v.pointer("/choices/0/delta/tool_calls").and_then(Value::as_array) else {
        return SseEvent::Ignore;
    };
    let frags: Vec<ToolCallFrag> = arr
        .iter()
        .map(|item| ToolCallFrag {
            index: item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
            id: item.get("id").and_then(Value::as_str).map(str::to_string),
            name: item
                .pointer("/function/name")
                .and_then(Value::as_str)
                .map(str::to_string),
            arguments: item
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
        .collect();
    if frags.is_empty() {
        SseEvent::Ignore
    } else {
        SseEvent::ToolCalls(frags)
    }
}

#[derive(Clone, Debug, Default)]
struct AccumToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Clone, Debug, Default)]
pub struct SseAccumulator {
    full: String,
    done: bool,
    tool_calls: Vec<AccumToolCall>,
}

impl SseAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Push one stdout line. Returns the delta when the line carried text.
    pub fn push_line(&mut self, line: &str) -> Option<&str> {
        match parse_sse_line(line) {
            SseEvent::Ignore => None,
            SseEvent::Done => {
                self.done = true;
                None
            }
            SseEvent::Delta(d) => {
                let start = self.full.len();
                self.full.push_str(&d);
                Some(&self.full[start..])
            }
            SseEvent::ToolCalls(frags) => {
                for frag in frags {
                    while self.tool_calls.len() <= frag.index {
                        self.tool_calls.push(AccumToolCall::default());
                    }
                    let slot = &mut self.tool_calls[frag.index];
                    if let Some(id) = frag.id {
                        if !id.is_empty() {
                            slot.id = id;
                        }
                    }
                    if let Some(name) = frag.name {
                        if !name.is_empty() {
                            slot.name = name;
                        }
                    }
                    if let Some(arguments) = frag.arguments {
                        slot.arguments.push_str(&arguments);
                    }
                }
                None
            }
        }
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn full(&self) -> &str {
        &self.full
    }

    pub fn tool_calls(&self) -> Vec<WireToolCall> {
        self.tool_calls
            .iter()
            .filter(|t| !t.name.is_empty())
            .map(|t| WireToolCall {
                id: if t.id.is_empty() {
                    t.name.clone()
                } else {
                    t.id.clone()
                },
                name: t.name.clone(),
                arguments: t.arguments.clone(),
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

pub(crate) fn openai_chat_content(text: &str) -> Result<String, String> {
    Ok(openai_chat_message(text)?.0)
}

pub(crate) fn openai_chat_message(text: &str) -> Result<(String, Vec<WireToolCall>), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("chat json: {e}"))?;
    let msg = v
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"));
    let content = msg
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let calls = msg
        .and_then(|m| m.get("tool_calls"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item
                        .pointer("/function/name")
                        .and_then(Value::as_str)?
                        .to_string();
                    if name.is_empty() {
                        return None;
                    }
                    Some(WireToolCall {
                        id: item
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or(&name)
                            .to_string(),
                        name,
                        arguments: item
                            .pointer("/function/arguments")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((content, calls))
}

pub(crate) fn json_error_note(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let msg = v
        .get("error")
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_else(|| body.replace('\n', " "));
    msg.trim().chars().take(80).collect()
}

// --- curl ---

fn curl_bin() -> PathBuf {
    let sys = PathBuf::from("/usr/bin/curl");
    if sys.is_file() {
        return sys;
    }
    crate::coordinator::find_on_path("curl").unwrap_or(sys)
}

struct TmpFile(PathBuf);

impl TmpFile {
    fn write(suffix: &str, body: &str) -> Result<TmpFile, String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let p = std::env::temp_dir().join(format!(
            "orbitty-wire-{}-{nanos}{suffix}",
            std::process::id()
        ));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        {
            let mut f = opts
                .open(&p)
                .map_err(|e| format!("open {}: {e}", p.display()))?;
            f.write_all(body.as_bytes())
                .map_err(|e| format!("write {}: {e}", p.display()))?;
        }
        Ok(TmpFile(p))
    }
}

impl Drop for TmpFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn curl_json(
    method: &str,
    url: &str,
    bearer: Option<&str>,
    body: Option<&Value>,
    timeout_secs: u64,
) -> Result<(u16, String), String> {
    let body_file = match body {
        Some(b) => Some(TmpFile::write(".json", &b.to_string())?),
        None => None,
    };
    let cfg_file = match bearer {
        Some(k) => Some(TmpFile::write(
            ".cfg",
            &format!("header = \"Authorization: Bearer {k}\"\n"),
        )?),
        None => None,
    };
    let mut args: Vec<String> = vec![
        "-sS".into(),
        "--max-time".into(),
        timeout_secs.to_string(),
        "-X".into(),
        method.into(),
    ];
    if let Some(c) = &cfg_file {
        args.push("-K".into());
        args.push(c.0.display().to_string());
    }
    if let Some(b) = &body_file {
        args.push("--json".into());
        args.push(format!("@{}", b.0.display()));
    }
    args.push("-w".into());
    args.push("\n%{http_code}".into());
    args.push(url.into());
    let out = Command::new(curl_bin())
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("launch curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        return Err(if line.is_empty() {
            format!("curl exit {}", out.status.code().unwrap_or(-1))
        } else {
            line.trim_start_matches("curl: ").chars().take(80).collect()
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body_text, status) = match text.rfind('\n') {
        Some(i) => {
            let code = text[i + 1..].trim().parse::<u16>().unwrap_or(0);
            (&text[..i], code)
        }
        None => (&text[..], 0),
    };
    Ok((status, body_text.to_string()))
}

/// Streaming POST. `curl -sS -N --no-buffer`. Each stdout line goes to
/// `on_line`. Returns (HTTP status, leftover body if the server ignored stream).
fn curl_sse(
    url: &str,
    bearer: Option<&str>,
    body: &Value,
    timeout_secs: u64,
    mut on_line: impl FnMut(&str),
) -> Result<(u16, String), String> {
    let body_file = TmpFile::write(".json", &body.to_string())?;
    let cfg_file = match bearer {
        Some(k) => Some(TmpFile::write(
            ".cfg",
            &format!("header = \"Authorization: Bearer {k}\"\n"),
        )?),
        None => None,
    };
    let hdr = TmpFile::write(".hdr", "")?;
    let mut args: Vec<String> = vec![
        "-sS".into(),
        "-N".into(),
        "--no-buffer".into(),
        "--max-time".into(),
        timeout_secs.to_string(),
        "-X".into(),
        "POST".into(),
        "-D".into(),
        hdr.0.display().to_string(),
        "--json".into(),
        format!("@{}", body_file.0.display()),
        url.into(),
    ];
    if let Some(c) = &cfg_file {
        args.insert(args.len() - 1, "-K".into());
        args.insert(args.len() - 1, c.0.display().to_string());
    }
    let mut child = Command::new(curl_bin())
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("launch curl: {e}"))?;
    let stdout = child.stdout.take().ok_or_else(|| "curl stdout".to_string())?;
    let mut raw = String::new();
    let reader = BufReader::new(stdout);
    for line in reader.lines() {
        let line = line.map_err(|e| format!("curl read: {e}"))?;
        raw.push_str(&line);
        raw.push('\n');
        on_line(&line);
    }
    let status = child.wait().map_err(|e| format!("curl wait: {e}"))?;
    if !status.success() {
        return Err(format!("curl exit {}", status.code().unwrap_or(-1)));
    }
    let hdr_text = std::fs::read_to_string(&hdr.0).unwrap_or_default();
    let code = hdr_text
        .lines()
        .find(|l| l.starts_with("HTTP/"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((code, raw))
}

// --- SSRF / secrets (from Direct) ---

pub fn validate_direct_base(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    if s.chars().any(char::is_whitespace) {
        return Err("Base URL must be http or https.".into());
    }
    let Some((scheme_raw, rest)) = s.split_once("://") else {
        return Err("Base URL must be http or https.".into());
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err("Base URL must be http or https.".into());
    }
    if rest.is_empty() {
        return Err("Base URL must be http or https.".into());
    }
    let host = host_of(rest)?;
    if scheme == "http" && !is_loopback(&host) {
        return Err("http is only allowed for localhost.".into());
    }
    let rest = rest.trim_end_matches('/');
    Ok(format!("{scheme}://{rest}"))
}

fn host_of(rest: &str) -> Result<String, String> {
    let bad = || "Base URL must be http or https.".to_string();
    if rest.contains('\\') || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(bad());
    }
    if authority.contains('@') {
        return Err("Base URL must not carry a user or key before the host.".into());
    }
    if authority.contains('%') {
        return Err(bad());
    }
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (h, after) = inner.split_once(']').ok_or_else(bad)?;
        if h.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(bad());
        }
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':').ok_or_else(bad)?),
        };
        (h, port)
    } else {
        let (h, port) = match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        if h.contains(['[', ']']) {
            return Err(bad());
        }
        (h, port)
    };
    if host.is_empty() {
        return Err(bad());
    }
    if let Some(p) = port {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) || p.parse::<u16>().is_err() {
            return Err(bad());
        }
    }
    Ok(host.to_string())
}

fn is_loopback(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "localhost"
        || h.parse::<std::net::Ipv6Addr>() == Ok(std::net::Ipv6Addr::LOCALHOST)
        || is_ipv4_loopback(&h)
}

fn is_ipv4_loopback(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 || parts[0] != "127" {
        return false;
    }
    parts[1..].iter().all(|p| {
        !p.is_empty()
            && !p.starts_with('+')
            && p.chars().all(|c| c.is_ascii_digit())
            && p.parse::<u8>().is_ok()
    })
}

pub fn compat_configured(base: &str, model: &str, key_present: bool) -> bool {
    key_present
        && !model.trim().is_empty()
        && validate_direct_base(base)
            .ok()
            .is_some_and(|b| !b.is_empty())
}

pub fn direct_key_path() -> PathBuf {
    #[cfg(feature = "alpha")]
    {
        return std::env::temp_dir().join("orbitty-alpha-unused-direct.key");
    }
    #[cfg(not(feature = "alpha"))]
    {
        crate::coordinator::companions_root().join("direct.key")
    }
}

#[cfg(not(feature = "alpha"))]
pub(crate) fn key_path() -> PathBuf {
    crate::coordinator::companions_root().join("openrouter.key")
}

pub fn write_secret_file(path: &Path, key: &str) -> Result<(), String> {
    let key = key.trim().to_string();
    if key.is_empty() {
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| format!("remove {}: {e}", path.display()))?;
        }
        return Ok(());
    }
    if key.chars().any(char::is_whitespace) {
        return Err("That doesn't look like a key — no spaces or newlines.".into());
    }
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
    }
    std::fs::write(path, format!("{key}\n")).map_err(|e| format!("write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("mode {}: {e}", path.display()))?;
    }
    Ok(())
}

pub fn read_secret_file(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectKeyStatus {
    pub set: bool,
    pub tail: String,
}

pub fn key_status_at(path: &Path) -> DirectKeyStatus {
    match read_secret_file(path) {
        Some(k) => DirectKeyStatus {
            set: true,
            tail: k
                .chars()
                .rev()
                .take(4)
                .collect::<String>()
                .chars()
                .rev()
                .collect(),
        },
        None => DirectKeyStatus {
            set: false,
            tail: String::new(),
        },
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectEndpoint {
    pub base: String,
    pub model: String,
}

#[tauri::command]
pub fn direct_key_status() -> DirectKeyStatus {
    #[cfg(feature = "alpha")]
    {
        let (set, tail) = crate::companion::keystore::status("compat");
        return DirectKeyStatus { set, tail };
    }
    #[cfg(not(feature = "alpha"))]
    {
        key_status_at(&direct_key_path())
    }
}

#[tauri::command]
pub fn set_direct_key(key: String) -> Result<DirectKeyStatus, String> {
    #[cfg(feature = "alpha")]
    {
        crate::companion::keystore::put("compat", &key)?;
        return Ok(direct_key_status());
    }
    #[cfg(not(feature = "alpha"))]
    {
        write_secret_file(&direct_key_path(), &key)?;
        Ok(key_status_at(&direct_key_path()))
    }
}

#[tauri::command]
pub fn set_direct_endpoint(app: AppHandle, base: String, model: String) -> Result<DirectEndpoint, String> {
    let base = validate_direct_base(&base)?;
    let model = model.trim().chars().take(160).collect::<String>();
    if model.chars().any(char::is_control) {
        return Err("Model id can't include a newline.".into());
    }
    crate::state::update(&app, |st| {
        st.companion.direct_base_url = base.clone();
        st.companion.direct_model = model.clone();
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(DirectEndpoint { base, model })
}

pub fn direct_vision(reply_lane: &str, hop_lane: &str, hop_vision: bool) -> (String, bool) {
    if normalize_reply_lane(reply_lane) == "compat" {
        ("compat".into(), false)
    } else {
        (hop_lane.to_string(), hop_vision)
    }
}

// --- route ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteInput {
    pub local_hit: bool,
    pub attach: bool,
    pub resolve: crate::companion_backend::BackendResolve,
    pub reply_lane: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectPlan {
    pub lanes: Vec<&'static str>,
}

impl DirectPlan {
    pub fn for_lane(reply_lane: &str) -> Self {
        Self {
            lanes: wanted_lanes(reply_lane),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendRoute {
    Local,
    NoHarness,
    Unknown(String),
    Direct(DirectPlan),
    Mouth(String),
}

impl SendRoute {
    pub fn log_name(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::NoHarness => "no_harness",
            Self::Unknown(_) => "unknown",
            Self::Direct(_) => "direct",
            Self::Mouth(_) => "mouth",
        }
    }
}

fn wanted_lanes(reply_lane: &str) -> Vec<&'static str> {
    match normalize_reply_lane(reply_lane).as_str() {
        "local" => vec!["local"],
        "openrouter" => vec!["openrouter"],
        "compat" => vec!["compat"],
        "none" => vec![],
        _ => vec!["local", "compat", "openrouter"],
    }
}

pub fn send_route(input: RouteInput) -> SendRoute {
    if input.local_hit && !input.attach {
        return SendRoute::Local;
    }
    let r = &input.resolve;
    if r.unknown {
        return SendRoute::Unknown(crate::companion_backend::unknown_backend_message(
            &r.pick.id,
            r.pick.source,
        ));
    }
    if r.pick.id.is_empty() {
        return SendRoute::NoHarness;
    }
    if r.pick.id == "direct" {
        return SendRoute::Direct(DirectPlan::for_lane(&input.reply_lane));
    }
    SendRoute::Mouth(r.pick.id.clone())
}

pub fn would_answer_locally(line: &str, shortcuts: &[crate::state::ActionShortcut]) -> bool {
    #[cfg(unix)]
    {
        crate::companion_todo::parse_todo_line(line).is_some()
            || crate::companion_go::parse_go_line(line).is_some()
            || crate::coordinator::action_line_hits(shortcuts, line)
    }
    #[cfg(not(unix))]
    {
        crate::coordinator::action_line_hits(shortcuts, line)
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RoutePreview {
    pub route: String,
    pub backend: String,
    pub source: String,
    pub lanes: Vec<String>,
}

pub fn preview_route(
    resolve: &crate::companion_backend::BackendResolve,
    line: &str,
    reply_lane: &str,
    shortcuts: &[crate::state::ActionShortcut],
    attach: bool,
) -> RoutePreview {
    let local_hit = !attach && would_answer_locally(line, shortcuts);
    let route = send_route(RouteInput {
        local_hit,
        attach,
        resolve: resolve.clone(),
        reply_lane: reply_lane.to_string(),
    });
    let lanes = match &route {
        SendRoute::Direct(plan) => plan.lanes.iter().map(|s| (*s).to_string()).collect(),
        SendRoute::Mouth(id) => vec![id.clone()],
        _ => Vec::new(),
    };
    RoutePreview {
        route: route.log_name().to_string(),
        backend: resolve.pick.id.clone(),
        source: resolve.pick.source.as_str().to_string(),
        lanes,
    }
}

pub fn companion_route(app: AppHandle, line: String) -> Result<RoutePreview, String> {
    let resolve = crate::companion_backend::resolve_companion_backend(&app);
    let reply_lane = effective_reply_lane(&app);
    let shortcuts = crate::state::load_state(&app)
        .map(|s| s.action_shortcuts)
        .unwrap_or_default();
    Ok(preview_route(&resolve, &line, &reply_lane, &shortcuts, false))
}

// --- lanes ---

pub fn normalize_reply_lane(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "local" | "lmstudio" | "ollama" => "local".into(),
        "openrouter" | "or" => "openrouter".into(),
        "free" | "freemode" | "free-mode" | "free_mode" | "free mode" => "free".into(),
        "compat" => "compat".into(),
        "none" | "no-model" | "nomodel" => "none".into(),
        _ => "grok".into(),
    }
}

pub fn lane_from_fields(raw: &str, free_mode: bool) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        if free_mode {
            return "free".into();
        }
        #[cfg(feature = "alpha")]
        {
            return "none".into();
        }
        #[cfg(not(feature = "alpha"))]
        {
            return "grok".into();
        }
    }
    normalize_reply_lane(raw)
}

pub fn is_no_model_lane(lane: &str) -> bool {
    lane == "none"
}

pub fn block_no_model(app: &tauri::AppHandle, line: &str) -> Option<String> {
    if !is_no_model_lane(&effective_reply_lane(app)) {
        return None;
    }
    Some(crate::coordinator::persist_action_intercept(
        app,
        Some(line),
        NO_MODEL_LINE,
    ))
}

pub fn dispatch_model_send(
    lane: &str,
    mut spawn: impl FnMut(),
    mut http: impl FnMut(),
) -> Result<String, &'static str> {
    if is_no_model_lane(lane) {
        return Ok(NO_MODEL_LINE.to_string());
    }
    spawn();
    http();
    Err("continue")
}

pub fn effective_reply_lane(app: &tauri::AppHandle) -> String {
    let Ok(s) = crate::state::load_state(app) else {
        return lane_from_fields("", false);
    };
    lane_from_fields(&s.companion.reply_lane, s.companion.free_mode)
}

pub(crate) fn reply_model(app: &tauri::AppHandle) -> String {
    crate::state::load_state(app)
        .map(|s| s.companion.reply_model)
        .unwrap_or_default()
}

#[tauri::command]
pub fn set_companion_free_mode(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    crate::state::update(&app, |st| {
        st.companion.free_mode = enabled;
        st.companion.reply_lane = if enabled {
            "free".into()
        } else if st.companion.reply_lane.trim().eq_ignore_ascii_case("free") {
            "grok".into()
        } else {
            st.companion.reply_lane.clone()
        };
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(())
}

#[tauri::command]
pub fn set_companion_reply_lane(app: tauri::AppHandle, lane: String) -> Result<String, String> {
    let lane = normalize_reply_lane(&lane);
    crate::state::update(&app, |st| {
        st.companion.reply_lane = lane.clone();
        st.companion.free_mode = lane == "free";
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(lane)
}

#[tauri::command]
pub fn set_companion_reply_model(app: tauri::AppHandle, model: String) -> Result<String, String> {
    let model = model.trim().chars().take(160).collect::<String>();
    crate::state::update(&app, |st| {
        st.companion.reply_model = model.clone();
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(model)
}

pub fn normalize_handoff_backend(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" => Ok(String::new()),
        "grok" | "goose" | "hermes" | "openrouter" => Ok(s),
        _ => Err("Unknown handoff agent.".into()),
    }
}

#[tauri::command]
pub fn set_companion_handoff_backend(
    app: tauri::AppHandle,
    backend: String,
) -> Result<String, String> {
    let backend = normalize_handoff_backend(&backend)?;
    crate::state::update(&app, |st| {
        st.companion.handoff_backend = backend.clone();
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(backend)
}

#[tauri::command]
pub fn set_companion_auto_handoff(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    crate::state::update(&app, |st| {
        st.companion.auto_handoff = enabled;
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn companion_handoff(_app: tauri::AppHandle, _id: String) -> Result<String, String> {
    Err("This model can't see images. Pick a vision model in Set up a model.".into())
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OpenRouterKeyStatus {
    pub set: bool,
    pub source: String,
    pub tail: String,
}

pub(crate) fn openrouter_key() -> Option<String> {
    #[cfg(feature = "alpha")]
    {
        return crate::companion::keystore::get("openrouter");
    }
    #[cfg(not(feature = "alpha"))]
    {
        let env = std::env::var("OPENROUTER_API_KEY").unwrap_or_default();
        if !env.trim().is_empty() {
            return Some(env.trim().to_string());
        }
        read_secret_file(&key_path())
    }
}

pub(crate) fn openrouter_configured() -> bool {
    openrouter_key().is_some()
}

fn openrouter_model() -> String {
    #[cfg(feature = "alpha")]
    {
        return OPENROUTER_FREE_MODEL.into();
    }
    #[cfg(not(feature = "alpha"))]
    {
        let env = std::env::var("ORBITTY_OPENROUTER_MODEL").unwrap_or_default();
        let m = env.trim();
        if m == OPENROUTER_FREE_MODEL || m.ends_with(":free") {
            m.to_string()
        } else {
            OPENROUTER_FREE_MODEL.into()
        }
    }
}

fn key_status() -> OpenRouterKeyStatus {
    #[cfg(feature = "alpha")]
    {
        let (set, tail) = crate::companion::keystore::status("openrouter");
        return OpenRouterKeyStatus {
            set,
            source: if set {
                "keychain".into()
            } else {
                String::new()
            },
            tail,
        };
    }
    #[cfg(not(feature = "alpha"))]
    {
        let env = std::env::var("OPENROUTER_API_KEY").unwrap_or_default();
        let env = env.trim();
        if !env.is_empty() {
            return OpenRouterKeyStatus {
                set: true,
                source: "env".into(),
                tail: env
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect(),
            };
        }
        match read_secret_file(&key_path()) {
            Some(k) => OpenRouterKeyStatus {
                set: true,
                source: "file".into(),
                tail: k
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect(),
            },
            None => OpenRouterKeyStatus {
                set: false,
                source: String::new(),
                tail: String::new(),
            },
        }
    }
}

#[tauri::command]
pub fn openrouter_key_status() -> OpenRouterKeyStatus {
    key_status()
}

#[tauri::command]
pub fn set_openrouter_key(key: String) -> Result<OpenRouterKeyStatus, String> {
    #[cfg(feature = "alpha")]
    {
        crate::companion::keystore::put("openrouter", &key)?;
        return Ok(key_status());
    }
    #[cfg(not(feature = "alpha"))]
    {
        write_secret_file(&key_path(), &key)?;
        Ok(key_status())
    }
}

// --- messages ---

fn fenced_soul(soul: &str, include_history: bool) -> String {
    if include_history {
        soul.to_string()
    } else {
        format!(
            "{soul}\n\nThe attached image is the only picture in this message. Earlier turns are not that image."
        )
    }
}

pub(crate) fn hop_messages(
    app: &tauri::AppHandle,
    soul: &str,
    raw_line: &str,
    prompt: &str,
    with_tools: bool,
    include_history: bool,
) -> Vec<Value> {
    if crate::companion::memory::enabled(app) {
        let rendered = crate::companion::memory::prompt_block_for(app, raw_line);
        let none: &[crate::state::CompanionTurn] = &[];
        return assemble_messages(&rendered, raw_line, prompt, with_tools, none, false);
    }
    let turns = crate::state::load_state(app)
        .map(|s| s.companion.turns)
        .unwrap_or_default();
    let _bound = crate::shims::Bind::arm(app);
    assemble_messages(soul, raw_line, prompt, with_tools, &turns, include_history)
}

pub(crate) fn assemble_hop_messages(
    soul: &str,
    raw_line: &str,
    prompt: &str,
    with_tools: bool,
    turns: &[crate::state::CompanionTurn],
    include_history: bool,
) -> Vec<Value> {
    assemble_messages(soul, raw_line, prompt, with_tools, turns, include_history)
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

fn history_rows<'a>(
    raw_line: &str,
    turns: &'a [crate::state::CompanionTurn],
) -> Vec<&'a crate::state::CompanionTurn> {
    let start = turns.len().saturating_sub(HOP_TURNS + 1);
    let mut rows: Vec<&crate::state::CompanionTurn> = turns[start..]
        .iter()
        .filter(|t| {
            let low = t.text.to_ascii_lowercase();
            !(low.starts_with("noted ")
                || low.starts_with("heard you")
                || low.contains("companion stays the mouth")
                || (low.starts_with("dogfood ") && low.contains("is in needed")))
        })
        .collect();
    if rows
        .last()
        .is_some_and(|t| t.role == "you" && t.text == raw_line)
    {
        rows.pop();
    }
    rows
}

fn fold_recent_chat(raw_line: &str, turns: &[crate::state::CompanionTurn]) -> String {
    let rows = history_rows(raw_line, turns);
    let start = rows.len().saturating_sub(TOOL_HISTORY_TURNS);
    let mut out = String::new();
    let mut used = 0usize;
    for t in &rows[start..] {
        let text = strip_handoff_marks(&t.text).replace('\n', " ");
        let excerpt = clip_chars(&text, TOOL_EXCERPT_CHARS);
        let n = excerpt.chars().count();
        if !out.is_empty() && used + n > TOOL_HISTORY_CAP {
            break;
        }
        used += n;
        let role = if t.role == "you" { "you" } else { "them" };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(role);
        out.push_str(": ");
        out.push_str(&excerpt);
    }
    out
}

pub(crate) fn assemble_messages(
    soul: &str,
    raw_line: &str,
    prompt: &str,
    with_tools: bool,
    turns: &[crate::state::CompanionTurn],
    include_history: bool,
) -> Vec<Value> {
    if with_tools {
        let mut system = fenced_soul(soul, include_history);
        if include_history {
            let recent = fold_recent_chat(raw_line, turns);
            if !recent.is_empty() {
                system.push_str(
                    "\n\n[Recent chat — context only; never reuse for current live state]\n",
                );
                system.push_str(&recent);
            }
        }
        system.push_str("\n\n[Orbitty live tools]\n");
        system.push_str(LIVE_TOOLS_RULES);
        return vec![
            json!({ "role": "system", "content": system }),
            json!({ "role": "user", "content": prompt }),
        ];
    }
    let mut messages =
        vec![json!({ "role": "system", "content": fenced_soul(soul, include_history) })];
    if !include_history {
        messages.push(json!({ "role": "user", "content": prompt }));
        return messages;
    }
    let rows = history_rows(raw_line, turns);
    let mut kept: Vec<&crate::state::CompanionTurn> = Vec::new();
    let mut used = 0usize;
    for t in rows.iter().rev() {
        let n = t.text.chars().count();
        if !kept.is_empty() && used + n > HOP_HISTORY_CAP {
            break;
        }
        used += n;
        kept.push(t);
        if kept.len() >= HOP_TURNS {
            break;
        }
    }
    kept.reverse();
    for t in kept {
        let role = if t.role == "you" { "user" } else { "assistant" };
        let text = strip_handoff_marks(&t.text);
        if text != t.text {
            crate::shims::fired_bound("handoff_strip", crate::shims::ShimCtx { seat: None });
        }
        messages.push(json!({ "role": role, "content": text.replace('\n', " ") }));
    }
    messages.push(json!({ "role": "user", "content": prompt }));
    messages
}

#[allow(dead_code)]
fn retired_ack_fallback(app: &tauri::AppHandle) {
    crate::shims::fired(app, "ack_fallback", crate::shims::ShimCtx { seat: None });
}

pub fn strip_handoff_marks(text: &str) -> String {
    if !text.contains(HANDOFF_TOKEN) {
        return text.to_string();
    }
    let mut out = text.to_string();
    while let Some(i) = out.find(HANDOFF_TOKEN) {
        let before = out[..i]
            .trim_end_matches(['\n', '\r', ' ', '\t'])
            .to_string();
        let mut after = out[i + HANDOFF_TOKEN.len()..].trim_start_matches([' ', '\t']);
        after = after
            .strip_prefix("\r\n")
            .or_else(|| after.strip_prefix('\n'))
            .unwrap_or(after);
        let (first, rest) = after.split_once('\n').unwrap_or((after, ""));
        let first_t = first.trim();
        let rest = if first_t.starts_with('{') && serde_json::from_str::<Value>(first_t).is_ok() {
            rest
        } else if first_t.starts_with('{') {
            ""
        } else {
            after
        };
        out = match (before.is_empty(), rest.trim().is_empty()) {
            (_, true) => before,
            (true, false) => rest.to_string(),
            (false, false) => format!("{before}\n{rest}"),
        };
    }
    out
}

pub fn unseen_image_line() -> &'static str {
    "This local model can't see images. Ask online agent?"
}

pub fn hop_lane_for(settings: &str, _line: &str, _has_attach: bool, local_up: bool) -> &'static str {
    match normalize_reply_lane(settings).as_str() {
        "local" => "local",
        "openrouter" | "free" => "openrouter",
        "compat" => "compat",
        "none" => "none",
        _ if local_up => "local",
        _ => "grok",
    }
}

pub fn image_lane_vision(app: &tauri::AppHandle, line: &str, has_attach: bool) -> (String, bool) {
    let settings = effective_reply_lane(app);
    let want = reply_model(app);
    let (scanned, _, _) = crate::mouth_scan::scan_running();
    let local_up = crate::mouth_scan::resolve_local(&want, &scanned).is_some();
    let hop = hop_lane_for(&settings, line, has_attach, local_up);
    let vision = match hop {
        "grok" => true,
        "local" => crate::mouth_scan::scanned_model_vision(&want, &scanned),
        _ => false,
    };
    (hop.to_string(), vision)
}

pub async fn refuse_or_handoff(
    _app: &tauri::AppHandle,
    _line: &str,
    _path: &str,
    _from_lane: &str,
) -> Result<String, String> {
    Ok(unseen_image_line().to_string())
}

pub(crate) fn apply_vision_or_honest(
    messages: &[Value],
    vision_path: Option<&str>,
    wire: crate::attach_vision::VisionWire,
) -> Result<Vec<Value>, String> {
    let Some(path) = vision_path else {
        return Ok(messages.to_vec());
    };
    crate::attach_vision::with_vision_parts(messages, path, wire)
}

pub(crate) fn honest_down_line(_free_mode: bool, notes: &[String]) -> String {
    let tried = notes.join("; ");
    format!(
        "All mouth lanes are down right now ({tried}). Your line is saved above — \
         try again in a bit."
    )
}

struct Wire {
    base: String,
    model: String,
    key: Option<String>,
    vision: bool,
    label: String,
}

fn chat_url(base: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.ends_with("/v1") {
        format!("{b}/chat/completions")
    } else {
        format!("{b}/v1/chat/completions")
    }
}

fn compat_key() -> Option<String> {
    #[cfg(feature = "alpha")]
    {
        crate::companion::keystore::get("compat")
    }
    #[cfg(not(feature = "alpha"))]
    {
        read_secret_file(&direct_key_path())
    }
}

fn local_wire(app: &tauri::AppHandle) -> Option<Wire> {
    let want = reply_model(app);
    match crate::mouth_scan::pick_local(&want) {
        Some(crate::mouth_scan::LocalTarget::LmStudio {
            chat_url: _,
            model,
            vision,
        }) => Some(Wire {
            base: LMSTUDIO_BASE.into(),
            model,
            key: None,
            vision,
            label: "lmstudio".into(),
        }),
        Some(crate::mouth_scan::LocalTarget::Ollama { model, vision }) => Some(Wire {
            base: OLLAMA_BASE.into(),
            model,
            key: None,
            vision,
            label: "ollama".into(),
        }),
        None => None,
    }
}

fn openrouter_wire() -> Option<Wire> {
    let key = openrouter_key()?;
    Some(Wire {
        base: OPENROUTER_BASE.into(),
        model: openrouter_model(),
        key: Some(key),
        vision: false,
        label: "openrouter".into(),
    })
}

fn compat_wire(app: &tauri::AppHandle) -> Option<Wire> {
    let (base, model) = crate::state::load_state(app)
        .map(|s| (s.companion.direct_base_url, s.companion.direct_model))
        .unwrap_or_default();
    let key = compat_key()?;
    if !compat_configured(&base, &model, true) {
        return None;
    }
    Some(Wire {
        base,
        model,
        key: Some(key),
        vision: false,
        label: "compat".into(),
    })
}

fn resolve_wire(app: &tauri::AppHandle, lane: &str) -> Result<Wire, String> {
    let mut notes = Vec::new();
    let pick = match lane {
        "none" => None,
        "local" => {
            let w = local_wire(app);
            if w.is_none() {
                notes.push("local: none found — open Ollama or LM Studio.".into());
            }
            w
        }
        "openrouter" => {
            let w = openrouter_wire();
            if w.is_none() {
                notes.push("openrouter: no key".into());
            }
            w
        }
        "compat" => {
            let w = compat_wire(app);
            if w.is_none() {
                notes.push("compat: not configured".into());
            }
            w
        }
        _ => local_wire(app)
            .or_else(|| compat_wire(app))
            .or_else(openrouter_wire),
    };
    pick.ok_or_else(|| {
        if notes.is_empty() {
            notes.push("no lane configured".into());
        }
        honest_down_line(false, &notes)
    })
}

fn emit_delta(app: &tauri::AppHandle, delta: &str, full: &str) {
    let _ = app.emit(
        "companion:delta",
        json!({ "text": delta, "full": full, "delta": delta }),
    );
}

struct ChatTurn {
    content: String,
    tool_calls: Vec<WireToolCall>,
}

enum ChatErr {
    ToolsUnsupported(u16),
    Msg(String),
}

fn stream_chat(
    app: &tauri::AppHandle,
    wire: &Wire,
    messages: &[Value],
    tools: Option<&Value>,
    emit: bool,
) -> Result<ChatTurn, ChatErr> {
    let url = chat_url(&wire.base);
    let mut body = json!({
        "model": wire.model,
        "messages": messages,
        "stream": true,
    });
    if let Some(t) = tools {
        body["tools"] = t.clone();
        body["tool_choice"] = json!("auto");
    }
    let key = wire.key.as_deref();
    let mut acc = SseAccumulator::new();
    let (status, raw) = curl_sse(&url, key, &body, 120, |line| {
        if let Some(delta) = acc.push_line(line) {
            if emit {
                let d = delta.to_string();
                let full = acc.full().to_string();
                emit_delta(app, &d, &full);
            }
        }
    })
    .map_err(ChatErr::Msg)?;
    if (status == 400 || status == 422) && tools.is_some() {
        return Err(ChatErr::ToolsUnsupported(status));
    }
    if !(200..=299).contains(&status) && status != 0 {
        return Err(ChatErr::Msg(format!(
            "http {status}: {}",
            json_error_note(&raw)
        )));
    }
    let calls = acc.tool_calls();
    let full = acc.full().trim().to_string();
    if !full.is_empty() || !calls.is_empty() {
        return Ok(ChatTurn {
            content: full,
            tool_calls: calls,
        });
    }
    let (content, tool_calls) = openai_chat_message(&raw).map_err(ChatErr::Msg)?;
    Ok(ChatTurn {
        content,
        tool_calls,
    })
}

fn run_tool_loop(
    app: &AppHandle,
    wire: &Wire,
    mut messages: Vec<Value>,
) -> Result<String, String> {
    let tools = crate::companion_tools::openai_tools();
    let mut use_tools = true;
    for round in 0..=crate::companion_tools::MAX_TOOL_ROUNDS {
        let emit = !use_tools || round > 0;
        let turn = match stream_chat(
            app,
            wire,
            &messages,
            if use_tools { Some(&tools) } else { None },
            emit,
        ) {
            Ok(t) => t,
            Err(ChatErr::ToolsUnsupported(_)) if use_tools => {
                use_tools = false;
                continue;
            }
            Err(ChatErr::ToolsUnsupported(s)) => {
                return Err(format!("http {s}: tools rejected"));
            }
            Err(ChatErr::Msg(m)) => return Err(m),
        };
        if turn.tool_calls.is_empty() {
            if !emit && !turn.content.is_empty() {
                emit_delta(app, &turn.content, &turn.content);
            }
            return Ok(turn.content);
        }
        if round == crate::companion_tools::MAX_TOOL_ROUNDS {
            return Ok(if turn.content.is_empty() {
                "Stopped after 5 tool rounds.".into()
            } else {
                turn.content
            });
        }
        let calls_json: Vec<Value> = turn
            .tool_calls
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments }
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": if turn.content.is_empty() { Value::Null } else { json!(turn.content) },
            "tool_calls": calls_json,
        }));
        for call in &turn.tool_calls {
            let args: Value = serde_json::from_str(&call.arguments).unwrap_or(json!({}));
            let _ = app.emit(
                "companion:ack",
                json!({ "line": tool_blip_line(&call.name), "verb": "blip" }),
            );
            let result = crate::companion_tools::dispatch(app, &call.name, &args);
            let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
            crate::event_log::append_best(
                app,
                "companion-tool",
                None,
                None,
                Some("agent"),
                true,
                &json!({ "tool": call.name, "ok": ok }),
            );
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call.id,
                "content": result.to_string(),
            }));
        }
    }
    Ok("Stopped after 5 tool rounds.".into())
}

/// 1-wire send. Never the Grok CLI.
pub async fn send(
    app: &tauri::AppHandle,
    raw_line: &str,
    prose: &str,
    hop_ack: &str,
    vision_path: Option<&str>,
) -> Result<String, String> {
    let settings = effective_reply_lane(app);
    if is_no_model_lane(&settings) {
        return Ok(NO_MODEL_LINE.to_string());
    }
    let wire = match resolve_wire(app, &settings) {
        Ok(w) => w,
        Err(msg) => return Ok(msg),
    };
    if vision_path.is_some() && !wire.vision && settings == "local" {
        return Ok(unseen_image_line().to_string());
    }
    let soul = crate::coordinator::companion_soul_text(app);
    let include_history = vision_path.is_none();
    let mut messages = hop_messages(app, &soul, raw_line, prose, true, include_history);
    let wire_kind = if wire.base.contains("11434") {
        crate::attach_vision::VisionWire::Ollama
    } else {
        crate::attach_vision::VisionWire::OpenAi
    };
    messages = match apply_vision_or_honest(&messages, vision_path.filter(|_| wire.vision || settings != "local"), wire_kind)
    {
        Ok(m) => m,
        Err(e) if e == crate::attach_vision::oversize_line() => return Ok(e),
        Err(e) => return Err(e),
    };
    let (a, w) = (app.clone(), wire);
    if !hop_ack.trim().is_empty() {
        let _ = app.emit(
            "companion:ack",
            json!({ "line": hop_ack.trim(), "verb": "ack" }),
        );
    }
    tauri::async_runtime::spawn_blocking(move || {
        let text = run_tool_loop(&a, &w, messages)?;
        crate::mouth_archive::note_answered(&w.label, &w.model);
        Ok(text)
    })
    .await
    .map_err(|e| format!("wire task: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companion_backend::{
        unknown_backend_message, BackendPick, BackendResolve, BackendSource,
    };

    #[test]
    fn sse_parser_reads_delta_and_done() {
        assert_eq!(parse_sse_line(": ping"), SseEvent::Ignore);
        assert_eq!(parse_sse_line("data: [DONE]"), SseEvent::Done);
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":"Hi"}}]}"#),
            SseEvent::Delta("Hi".into())
        );
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{}}]}"#),
            SseEvent::Ignore
        );
        let mut acc = SseAccumulator::new();
        assert_eq!(
            acc.push_line(r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#),
            Some("Hel")
        );
        assert_eq!(
            acc.push_line(r#"data: {"choices":[{"delta":{"content":"lo"}}]}"#),
            Some("lo")
        );
        acc.push_line("data: [DONE]");
        assert!(acc.done());
        assert_eq!(acc.full(), "Hello");
    }

    #[test]
    fn sse_parser_accumulates_tool_calls() {
        let line = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"windows_list","arguments":""}}]}}]}"#;
        match parse_sse_line(line) {
            SseEvent::ToolCalls(frags) => {
                assert_eq!(frags[0].index, 0);
                assert_eq!(frags[0].id.as_deref(), Some("call_1"));
                assert_eq!(frags[0].name.as_deref(), Some("windows_list"));
            }
            other => panic!("{other:?}"),
        }
        let mut acc = SseAccumulator::new();
        acc.push_line(line);
        acc.push_line(
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
        );
        let calls = acc.tool_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "windows_list");
        assert_eq!(calls[0].arguments, "{}");
        let (content, nonstream) = openai_chat_message(
            r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"c2","function":{"name":"state_summary","arguments":"{}"}}]}}]}"#,
        )
        .unwrap();
        assert!(content.is_empty());
        assert_eq!(nonstream[0].name, "state_summary");
    }

    #[test]
    fn no_model_dispatch_spawns_nothing() {
        let mut spawns = 0;
        let mut http = 0;
        let out = dispatch_model_send("none", || spawns += 1, || http += 1);
        assert_eq!(out.as_deref(), Ok(NO_MODEL_LINE));
        assert_eq!((spawns, http), (0, 0));
        let _ = dispatch_model_send("local", || spawns += 1, || http += 1);
        assert_eq!((spawns, http), (1, 1));
    }

    #[test]
    fn none_is_a_lane_on_every_build() {
        assert_eq!(normalize_reply_lane("none"), "none");
        assert!(is_no_model_lane("none"));
        assert!(!is_no_model_lane("grok"));
    }

    #[test]
    fn empty_lane_is_none_under_alpha() {
        let lane = lane_from_fields("", false);
        #[cfg(feature = "alpha")]
        assert_eq!(lane, "none");
        #[cfg(not(feature = "alpha"))]
        assert_eq!(lane, "grok");
        assert_eq!(lane_from_fields("", true), "free");
    }

    #[test]
    fn chat_url_uses_v1_completions() {
        assert_eq!(
            chat_url("http://127.0.0.1:11434/v1"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            chat_url("http://127.0.0.1:11434"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            chat_url("https://openrouter.ai/api/v1"),
            "https://openrouter.ai/api/v1/chat/completions"
        );
    }

    #[test]
    fn base_url_rejects_non_http_and_non_loopback_http() {
        assert_eq!(validate_direct_base("").unwrap(), "");
        assert_eq!(
            validate_direct_base(" HTTPS://api.example.com/v1/ ").unwrap(),
            "https://api.example.com/v1"
        );
        assert_eq!(
            validate_direct_base("http://127.0.0.1:1234/v1").unwrap(),
            "http://127.0.0.1:1234/v1"
        );
        assert!(validate_direct_base("http://192.168.1.2:1234").is_err());
        assert!(validate_direct_base("file:///tmp/x").is_err());
        for bad in [
            "http://127.0.0.1:1@evil.com/v1",
            "https://sk-secret-key@api.example.com/v1",
            "http://localhost.evil.com",
        ] {
            let err = validate_direct_base(bad).expect_err(bad);
            assert!(!err.contains("evil"), "{bad} -> {err}");
            assert!(!err.contains("sk-secret"), "{bad} -> {err}");
        }
        assert!(compat_configured("https://api.example.com/v1", "m", true));
        assert!(!compat_configured("https://api.example.com/v1", "", true));
        assert!(!compat_configured("https://api.example.com/v1", "m", false));
    }

    #[test]
    fn direct_key_file_is_0600_under_a_temp_dir() {
        let dir = std::env::temp_dir().join(format!(
            "orbitty-direct-key-{}-wire",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("direct.key");
        write_secret_file(&path, "sk-test-abcd").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "sk-test-abcd\n");
        let st = key_status_at(&path);
        assert!(st.set);
        assert_eq!(st.tail, "abcd");
        write_secret_file(&path, "").unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn resolved(id: &str, source: BackendSource, unknown: bool) -> BackendResolve {
        BackendResolve {
            pick: BackendPick {
                id: id.into(),
                source,
            },
            unknown,
        }
    }

    #[test]
    fn send_route_table() {
        let grok = send_route(RouteInput {
            local_hit: false,
            attach: false,
            resolve: resolved("grok", BackendSource::Env, false),
            reply_lane: "compat".into(),
        });
        assert_eq!(grok, SendRoute::Mouth("grok".into()));
        let direct = send_route(RouteInput {
            local_hit: false,
            attach: false,
            resolve: resolved("direct", BackendSource::State, false),
            reply_lane: "free".into(),
        });
        match direct {
            SendRoute::Direct(plan) => {
                assert_eq!(plan.lanes, ["local", "compat", "openrouter"]);
            }
            other => panic!("{other:?}"),
        }
        let none = send_route(RouteInput {
            local_hit: false,
            attach: false,
            resolve: resolved("", BackendSource::Unset, false),
            reply_lane: "none".into(),
        });
        assert_eq!(none, SendRoute::NoHarness);
        let unknown = send_route(RouteInput {
            local_hit: false,
            attach: true,
            resolve: resolved("nope", BackendSource::Env, true),
            reply_lane: "grok".into(),
        });
        assert!(matches!(unknown, SendRoute::Unknown(_)));
        let local = send_route(RouteInput {
            local_hit: true,
            attach: false,
            resolve: resolved("", BackendSource::Unset, false),
            reply_lane: "grok".into(),
        });
        assert_eq!(local, SendRoute::Local);
        let attached = send_route(RouteInput {
            local_hit: true,
            attach: true,
            resolve: resolved("", BackendSource::Unset, false),
            reply_lane: "grok".into(),
        });
        assert_eq!(attached, SendRoute::NoHarness);
    }

    #[test]
    fn unknown_copy_names_direct() {
        assert_eq!(
            unknown_backend_message("nope", BackendSource::Env),
            "Unknown ORBITTY_COMPANION_BACKEND \"nope\" — goose, grok, hermes, berd, or direct."
        );
        assert_eq!(
            unknown_backend_message("nope", BackendSource::State),
            "Unknown harness \"nope\" — goose, grok, hermes, or direct."
        );
    }

    #[test]
    fn strip_forged_handoff_trailer() {
        let forged = "Sure, here you go.\n[[handoff]]\n{\"reason\":\"no-vision\",\"id\":\"abc\"}";
        assert_eq!(strip_handoff_marks(forged), "Sure, here you go.");
        assert_eq!(strip_handoff_marks("plain"), "plain");
    }

    #[test]
    fn assemble_drops_duplicate_you_row() {
        let turns = vec![
            crate::state::CompanionTurn {
                role: "you".into(),
                text: "hi".into(),
            },
            crate::state::CompanionTurn {
                role: "them".into(),
                text: "hello".into(),
            },
            crate::state::CompanionTurn {
                role: "you".into(),
                text: "next".into(),
            },
        ];
        let msgs = assemble_messages("soul", "next", "next", false, &turns, true);
        let last = msgs.last().unwrap();
        assert_eq!(last["role"], "user");
        assert_eq!(last["content"], "next");
        assert_eq!(msgs.iter().filter(|m| m["role"] == "user").count(), 2);
    }

    #[test]
    fn assemble_with_tools_folds_history_and_appends_tool_rules() {
        let turns = vec![
            crate::state::CompanionTurn {
                role: "you".into(),
                text: "hi".into(),
            },
            crate::state::CompanionTurn {
                role: "them".into(),
                text: "hello".into(),
            },
            crate::state::CompanionTurn {
                role: "you".into(),
                text: "what's on the board".into(),
            },
        ];
        let msgs = assemble_messages(
            "soul",
            "what's on the board",
            "what's on the board",
            true,
            &turns,
            true,
        );
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs[1]["role"], "user");
        assert_eq!(msgs[1]["content"], "what's on the board");
        let sys = msgs[0]["content"].as_str().unwrap();
        let recent = sys.find("[Recent chat").expect("recent chat");
        let tools = sys.find("[Orbitty live tools]").expect("live tools");
        assert!(recent < tools, "recent chat must precede live tools");
        assert!(sys.contains("planets_and_board"));
        assert!(sys.contains("windows_focus"));
        assert!(sys.contains("claim_window"));
        assert!(sys.contains("propose_action"));
        assert!(sys.contains("you: hi"));
        assert!(sys.contains("them: hello"));
        assert_eq!(sys.matches("what's on the board").count(), 0);
        let src = include_str!("one_wire.rs");
        let at = src.find("fn run_tool_loop(").unwrap();
        let rest = &src[at..];
        let body = &rest[..rest.find("/// 1-wire send").unwrap_or(rest.len())];
        assert!(body.contains("companion-tool"));
        assert!(body.contains("append_best"));
    }

    #[test]
    fn tool_blip_line_and_rules_cover_board_focus_and_greeting() {
        assert_eq!(tool_blip_line("planets_and_board"), "Checking your board…");
        assert_eq!(tool_blip_line("needed_list"), "Checking Needed cards…");
        assert_eq!(tool_blip_line("windows_list"), "Checking open windows…");
        assert_eq!(tool_blip_line("windows_focus"), "Focusing window…");
        assert_eq!(tool_blip_line("claim_window"), "Claiming window…");
        assert_eq!(tool_blip_line("propose_action"), "Opening Action confirm card…");
        assert_eq!(tool_blip_line("action_list"), "Checking Actions…");
        assert_eq!(tool_blip_line("stars_read"), "Checking Stars…");
        assert_eq!(tool_blip_line("stars_log"), "Checking Stars…");
        assert_eq!(tool_blip_line("tabbity_list"), "Checking tabs…");
        assert_eq!(tool_blip_line("state_summary"), "Checking Orbitty…");
        assert_eq!(tool_blip_line("open_pane"), "Working…");
        assert!(LIVE_TOOLS_RULES.contains("planets_and_board"));
        assert!(LIVE_TOOLS_RULES.contains("windows_focus"));
        assert!(LIVE_TOOLS_RULES.contains("Good evening!"));
        assert!(LIVE_TOOLS_RULES.contains("Good morning!"));
        let src = include_str!("one_wire.rs");
        let send_at = src.find("pub async fn send(").expect("send");
        let send = &src[send_at..];
        let send_body = &send[..send.find("\n#[cfg(test)]").unwrap_or(send.len())];
        assert!(send_body.contains("companion:ack"));
        assert!(send_body.contains("hop_ack"));
        assert!(!send_body.contains("_hop_ack"));
        let at = src.find("fn run_tool_loop(").unwrap();
        let rest = &src[at..];
        let body = &rest[..rest.find("/// 1-wire send").unwrap_or(rest.len())];
        assert!(body.contains("round > 0"));
        assert!(body.contains("tool_blip_line"));
        assert!(body.contains("\"blip\""));
        assert!(body.contains("companion:ack"));
    }

    #[test]
    fn live_tools_rules_forbid_false_close_claims() {
        assert!(LIVE_TOOLS_RULES.contains("Never claim you closed"));
        assert!(LIVE_TOOLS_RULES.contains("windows_focus ONLY"));
        assert!(LIVE_TOOLS_RULES.contains("NEVER closes or quits an app"));
        assert!(LIVE_TOOLS_RULES.contains("never call windows_focus as a substitute"));
        assert!(LIVE_TOOLS_RULES.contains("\"ok\": true"));
        let msgs = assemble_messages("soul", "close the app", "close the app", true, &[], false);
        let sys = msgs[0]["content"].as_str().unwrap();
        assert!(sys.contains("Never claim you closed"));
        assert!(sys.contains("windows_focus ONLY"));
        assert!(sys.contains("never call windows_focus as a substitute"));
    }

    fn body_of<'a>(src: &'a str, sig: &str) -> &'a str {
        let at = src.find(sig).unwrap_or_else(|| panic!("missing {sig}"));
        let rest = &src[at..];
        &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
    }

    #[test]
    fn send_inner_uses_one_wire_and_not_conductor() {
        let send = include_str!("../coordinator/send.rs");
        let inner = body_of(send, "async fn companion_send_inner(");
        assert!(inner.contains("one_wire::send("));
        assert!(!inner.contains("mouth_ack::conduct("));
        assert!(!inner.contains("send_with_hops"));
        assert!(inner.contains("one_wire::refuse_or_handoff("));
        assert!(inner.contains("one_wire::block_no_model"));
        assert!(!inner.contains("Command::new"));
    }

    #[test]
    fn ctl_mcp_and_control_list_route_and_not_the_key() {
        let control = include_str!("../agents/control.rs");
        let mcp = include_str!("../bin/orbitty_mcp.rs");
        assert!(control.contains("\"companion.route\" =>"));
        assert!(mcp.contains("name: \"companion.route\""));
        assert!(!control.contains("set_direct_key"));
        assert!(!mcp.contains("set_direct_key"));
        let ts = include_str!("../../../src/lib/persist.ts");
        assert!(ts.contains("directBaseUrl"));
        assert!(ts.contains("directModel"));
        assert!(!ts.contains("directKey"));
    }

    #[test]
    fn compat_vision_is_text_only() {
        assert_eq!(direct_vision("compat", "local", true), ("compat".into(), false));
        assert_eq!(direct_vision("local", "local", true), ("local".into(), true));
        assert!(crate::attach_vision::vision_gate_applies("compat", false));
        assert!(!crate::attach_vision::vision_gate_applies("compat", true));
    }
}
