//! Zero-JSON Path B wiring for Mac agent apps. std + serde_json only.
#![allow(dead_code)]

use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_MCP: &str = "/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp";
const BAK_SUFFIX: &str = ".bak-orbitty";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Json,
    Yaml,
    Cli,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Json => "json",
            Kind::Yaml => "yaml",
            Kind::Cli => "cli",
        }
    }
}

struct Spec {
    id: &'static str,
    label: &'static str,
    kind: Kind,
}

const SPECS: &[Spec] = &[
    Spec { id: "claude-desktop", label: "Claude Desktop", kind: Kind::Json },
    Spec { id: "cursor", label: "Cursor", kind: Kind::Json },
    Spec { id: "windsurf", label: "Windsurf", kind: Kind::Json },
    Spec { id: "goose", label: "Goose", kind: Kind::Yaml },
    Spec { id: "claude-code", label: "Claude Code", kind: Kind::Cli },
    Spec { id: "codex", label: "Codex", kind: Kind::Cli },
];

fn spec(id: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.id == id)
}

pub fn known_targets() -> Vec<&'static str> {
    SPECS.iter().map(|s| s.id).collect()
}

pub fn resolve_mcp_path(explicit: Option<&str>) -> String {
    if let Some(p) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return p.to_string();
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sib = dir.join("orbitty-mcp");
            if sib.is_file() {
                return sib.to_string_lossy().into_owned();
            }
        }
    }
    DEFAULT_MCP.to_string()
}

fn json_config_rel(id: &str) -> Option<&'static str> {
    match id {
        "claude-desktop" => Some("Library/Application Support/Claude/claude_desktop_config.json"),
        "cursor" => Some(".cursor/mcp.json"),
        "windsurf" => Some(".codeium/windsurf/mcp_config.json"),
        _ => None,
    }
}

fn yaml_config_rel(id: &str) -> Option<&'static str> {
    match id {
        "goose" => Some(".config/goose/config.yaml"),
        _ => None,
    }
}

fn app_bundle_names(id: &str) -> &'static [&'static str] {
    match id {
        "claude-desktop" => &["Claude.app"],
        "cursor" => &["Cursor.app"],
        "windsurf" => &["Windsurf.app"],
        "goose" => &["Goose.app"],
        _ => &[],
    }
}

fn config_path(home: &Path, id: &str) -> Option<PathBuf> {
    if let Some(rel) = json_config_rel(id) {
        return Some(home.join(rel));
    }
    yaml_config_rel(id).map(|rel| home.join(rel))
}

fn app_installed(home: &Path, id: &str) -> bool {
    for name in app_bundle_names(id) {
        if Path::new("/Applications").join(name).is_dir() {
            return true;
        }
        if home.join("Applications").join(name).is_dir() {
            return true;
        }
    }
    if let Some(p) = config_path(home, id) {
        if let Some(dir) = p.parent() {
            if dir.is_dir() {
                return true;
            }
        }
    }
    false
}

fn split_path(raw: &str) -> Vec<PathBuf> {
    raw.split(':')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn is_exe(p: &Path) -> bool {
    p.is_file()
}

/// `path_override` None = process PATH plus common prefixes. Tests pass a closed path.
pub fn find_bin(name: &str, home: &Path, path_override: Option<&str>) -> Option<PathBuf> {
    let local = home.join(".local/bin").join(name);
    if is_exe(&local) {
        return Some(local);
    }
    let dirs = match path_override {
        Some(raw) => split_path(raw),
        None => {
            let mut d = std::env::var("PATH")
                .ok()
                .map(|p| split_path(&p))
                .unwrap_or_default();
            d.push(PathBuf::from("/opt/homebrew/bin"));
            d.push(PathBuf::from("/usr/local/bin"));
            d
        }
    };
    for dir in dirs {
        let p = dir.join(name);
        if is_exe(&p) {
            return Some(p);
        }
    }
    None
}

fn cli_bin_name(id: &str) -> Option<&'static str> {
    match id {
        "claude-code" => Some("claude"),
        "codex" => Some("codex"),
        _ => None,
    }
}

pub fn cli_command(id: &str, mcp_path: &str) -> Option<String> {
    match id {
        "claude-code" => Some(format!(
            "claude mcp add --transport stdio orbitty -- {mcp_path}"
        )),
        "codex" => Some(format!("codex mcp add orbitty -- {mcp_path}")),
        _ => None,
    }
}

fn cli_argv(id: &str, mcp_path: &str) -> Option<Vec<String>> {
    match id {
        "claude-code" => Some(vec![
            "mcp".into(),
            "add".into(),
            "--transport".into(),
            "stdio".into(),
            "orbitty".into(),
            "--".into(),
            mcp_path.into(),
        ]),
        "codex" => Some(vec![
            "mcp".into(),
            "add".into(),
            "orbitty".into(),
            "--".into(),
            mcp_path.into(),
        ]),
        _ => None,
    }
}

fn json_orbitty_command(v: &Value) -> Option<&str> {
    v.get("mcpServers")
        .and_then(|m| m.get("orbitty"))
        .and_then(|o| o.get("command"))
        .and_then(|c| c.as_str())
}

fn yaml_orbitty_cmd(text: &str) -> Option<String> {
    let mut in_orbitty = false;
    for line in text.lines() {
        if line == "  orbitty:" {
            in_orbitty = true;
            continue;
        }
        if in_orbitty {
            if let Some(rest) = line.strip_prefix("    cmd:") {
                return Some(unquote(rest.trim()));
            }
            if !line.starts_with("    ") && !line.is_empty() {
                break;
            }
        }
    }
    None
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn yaml_scalar(s: &str) -> String {
    if s.is_empty() {
        return "\"\"".into();
    }
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn goose_block(mcp_path: &str) -> String {
    let cmd = yaml_scalar(mcp_path);
    format!(
        "  orbitty:\n    enabled: true\n    type: stdio\n    name: orbitty\n    description: Drive a running Orbitty over its local control socket (windows, companion, packs, state)\n    cmd: {cmd}\n    args: []\n    envs: {{}}\n    env_keys: []\n    timeout: 360\n    cwd: null\n    bundled: null\n"
    )
}

fn restart_hint(id: &str) -> Option<&'static str> {
    match id {
        "claude-desktop" => Some("Restart Claude Desktop to pick up Orbitty."),
        "cursor" => Some("Reload Cursor MCP servers, or restart Cursor."),
        "windsurf" => Some("Restart Windsurf to pick up Orbitty."),
        "goose" => Some("Restart Goose to pick up Orbitty."),
        _ => None,
    }
}

fn atomic_write(path: &Path, data: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("connect: bad config path")?;
    fs::create_dir_all(parent).map_err(|e| format!("connect: mkdir: {e}"))?;
    let tmp = parent.join(format!(
        ".{}.orbitty-tmp",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config")
    ));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("connect: temp: {e}"))?;
        f.write_all(data.as_bytes())
            .map_err(|e| format!("connect: write: {e}"))?;
        f.sync_all().map_err(|e| format!("connect: sync: {e}"))?;
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("connect: rename: {e}")
    })
}

fn backup_before_edit(path: &Path) -> Result<Option<PathBuf>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("connect: bad config name")?;
    let bak = path.with_file_name(format!("{name}{BAK_SUFFIX}"));
    fs::copy(path, &bak).map_err(|e| format!("connect: backup: {e}"))?;
    Ok(Some(bak))
}

fn merge_mcp_json(existing: Option<&str>, mcp_path: &str) -> Result<(String, bool), String> {
    let mut root: Value = match existing {
        None => json!({}),
        Some(s) => serde_json::from_str(s)
            .map_err(|_| "connect: refusing malformed JSON (original left untouched)".to_string())?,
    };
    if !root.is_object() {
        return Err("connect: refusing malformed JSON (root is not an object)".into());
    }
    let obj = root.as_object_mut().unwrap();
    if !obj.contains_key("mcpServers") || !obj["mcpServers"].is_object() {
        obj.insert("mcpServers".into(), json!({}));
    }
    let servers = obj.get_mut("mcpServers").unwrap().as_object_mut().unwrap();
    let mut orbitty = match servers.get("orbitty") {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    let already = orbitty.get("command").and_then(|v| v.as_str()) == Some(mcp_path)
        && orbitty.get("args").and_then(|v| v.as_array()).is_some_and(|a| a.is_empty());
    if already {
        let text = serde_json::to_string_pretty(&root).unwrap_or_else(|_| "{}".into());
        return Ok((text, false));
    }
    orbitty.insert("command".into(), Value::String(mcp_path.to_string()));
    orbitty.insert("args".into(), json!([]));
    servers.insert("orbitty".into(), Value::Object(orbitty));
    let text = serde_json::to_string_pretty(&root).unwrap_or_else(|_| "{}".into());
    Ok((text, true))
}

fn merge_goose_yaml(existing: Option<&str>, mcp_path: &str) -> Result<(String, bool), String> {
    let block = goose_block(mcp_path);
    let Some(text) = existing else {
        return Ok((format!("extensions:\n{block}"), true));
    };
    if text.contains('\0') {
        return Err("connect: refusing malformed YAML (original left untouched)".into());
    }
    if let Some(cmd) = yaml_orbitty_cmd(text) {
        if cmd == mcp_path {
            return Ok((text.to_string(), false));
        }
    }
    if let Some(updated) = replace_orbitty_yaml_block(text, &block) {
        return Ok((updated, true));
    }
    if text.lines().any(|l| l == "extensions:") {
        let mut out = String::new();
        let mut done = false;
        for line in text.lines() {
            out.push_str(line);
            out.push('\n');
            if !done && line == "extensions:" {
                out.push_str(&block);
                done = true;
            }
        }
        return Ok((out, true));
    }
    let mut out = text.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\nextensions:\n");
    out.push_str(&block);
    Ok((out, true))
}

fn replace_orbitty_yaml_block(text: &str, block: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut start = None;
    for (i, line) in lines.iter().enumerate() {
        if *line == "  orbitty:" {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    let mut end = start + 1;
    while end < lines.len() {
        let l = lines[end];
        if l.starts_with("    ") || l.is_empty() {
            end += 1;
            continue;
        }
        break;
    }
    let mut out = String::new();
    for line in lines.iter().take(start) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(block);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    for line in lines.iter().skip(end) {
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

fn configured_path(home: &Path, id: &str, path_override: Option<&str>) -> Option<String> {
    match spec(id).map(|s| s.kind) {
        Some(Kind::Json) => {
            let p = config_path(home, id)?;
            let text = fs::read_to_string(p).ok()?;
            let v: Value = serde_json::from_str(&text).ok()?;
            json_orbitty_command(&v).map(|s| s.to_string())
        }
        Some(Kind::Yaml) => {
            let p = config_path(home, id)?;
            let text = fs::read_to_string(p).ok()?;
            yaml_orbitty_cmd(&text)
        }
        Some(Kind::Cli) => {
            let _ = path_override;
            // Best-effort: Claude Code json, Codex toml text scan under home.
            if id == "claude-code" {
                let p = home.join(".claude.json");
                if let Ok(text) = fs::read_to_string(p) {
                    if let Ok(v) = serde_json::from_str::<Value>(&text) {
                        return json_orbitty_command(&v).map(|s| s.to_string());
                    }
                }
            }
            if id == "codex" {
                let p = home.join(".codex/config.toml");
                if let Ok(text) = fs::read_to_string(p) {
                    for line in text.lines() {
                        let t = line.trim();
                        if t.contains("orbitty-mcp") {
                            if let Some(q) = t.split('"').nth(1) {
                                return Some(q.to_string());
                            }
                        }
                    }
                }
            }
            None
        }
        None => None,
    }
}

pub fn detect_targets(home: &Path, mcp_path: &str) -> Vec<Value> {
    detect_targets_with(home, mcp_path, None)
}

pub fn detect_targets_with(home: &Path, mcp_path: &str, path_override: Option<&str>) -> Vec<Value> {
    SPECS
        .iter()
        .map(|s| {
            let installed = match s.kind {
                Kind::Cli => cli_bin_name(s.id)
                    .and_then(|n| find_bin(n, home, path_override))
                    .is_some(),
                _ => app_installed(home, s.id),
            };
            let got = configured_path(home, s.id, path_override);
            let configured = got.is_some();
            let matches = got.as_deref() == Some(mcp_path);
            json!({
                "id": s.id,
                "label": s.label,
                "installed": installed,
                "configured": configured,
                "matchesCurrentPath": matches,
                "kind": s.kind.as_str(),
                "cliCommand": cli_command(s.id, mcp_path),
            })
        })
        .collect()
}

pub fn detect_report(home: &Path, mcp_path: &str, path_override: Option<&str>) -> Value {
    json!({
        "mcpPath": mcp_path,
        "targets": detect_targets_with(home, mcp_path, path_override),
    })
}

fn outcome(
    id: &str,
    status: &str,
    backup: Option<PathBuf>,
    message: &str,
    command: Option<String>,
) -> Value {
    json!({
        "id": id,
        "status": status,
        "backupPath": backup.map(|p| p.to_string_lossy().into_owned()),
        "restartHint": restart_hint(id),
        "message": message,
        "cliCommand": command,
    })
}

fn apply_json(home: &Path, mcp_path: &str, id: &str, dry_run: bool) -> Result<Value, String> {
    let path = config_path(home, id).ok_or("connect: not a JSON target")?;
    let existing = match fs::read_to_string(&path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("connect: read: {e}")),
    };
    let (text, changed) = merge_mcp_json(existing.as_deref(), mcp_path)?;
    if !changed {
        return Ok(outcome(
            id,
            "already",
            None,
            "already wired to this orbitty-mcp path",
            None,
        ));
    }
    if dry_run {
        return Ok(outcome(
            id,
            "dry-run",
            None,
            &format!("would write {}", path.display()),
            None,
        ));
    }
    let bak = backup_before_edit(&path)?;
    atomic_write(&path, &text)?;
    let status = if existing.is_some() { "updated" } else { "connected" };
    Ok(outcome(
        id,
        status,
        bak,
        &format!("wired {id} → {mcp_path}"),
        None,
    ))
}

fn apply_yaml(home: &Path, mcp_path: &str, id: &str, dry_run: bool) -> Result<Value, String> {
    let path = config_path(home, id).ok_or("connect: not a YAML target")?;
    let existing = match fs::read_to_string(&path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("connect: read: {e}")),
    };
    let (text, changed) = merge_goose_yaml(existing.as_deref(), mcp_path)?;
    if !changed {
        return Ok(outcome(
            id,
            "already",
            None,
            "already wired to this orbitty-mcp path",
            None,
        ));
    }
    if dry_run {
        return Ok(outcome(
            id,
            "dry-run",
            None,
            &format!("would write {}", path.display()),
            None,
        ));
    }
    let bak = backup_before_edit(&path)?;
    atomic_write(&path, &text)?;
    let status = if existing.is_some() { "updated" } else { "connected" };
    Ok(outcome(
        id,
        status,
        bak,
        &format!("wired {id} → {mcp_path}"),
        None,
    ))
}

fn apply_cli(
    home: &Path,
    mcp_path: &str,
    id: &str,
    dry_run: bool,
    path_override: Option<&str>,
) -> Result<Value, String> {
    let cmd = cli_command(id, mcp_path).ok_or("connect: not a CLI target")?;
    let bin_name = cli_bin_name(id).unwrap_or(id);
    let bin = find_bin(bin_name, home, path_override);
    if dry_run {
        return Ok(outcome(id, "dry-run", None, &format!("would run: {cmd}"), Some(cmd)));
    }
    let Some(bin) = bin else {
        return Ok(outcome(
            id,
            "unavailable",
            None,
            &format!("{bin_name} not found; run: {cmd}"),
            Some(cmd),
        ));
    };
    let args = cli_argv(id, mcp_path).unwrap_or_default();
    let out = Command::new(&bin)
        .args(&args)
        .output()
        .map_err(|e| format!("connect: {bin_name}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "connect: {bin_name} failed: {}",
            err.trim()
        ));
    }
    Ok(outcome(
        id,
        "connected",
        None,
        &format!("ran: {cmd}"),
        Some(cmd),
    ))
}

pub fn apply_target(home: &Path, mcp_path: &str, target: &str, dry_run: bool) -> Result<Value, String> {
    apply_target_with(home, mcp_path, target, dry_run, None)
}

pub fn apply_target_with(
    home: &Path,
    mcp_path: &str,
    target: &str,
    dry_run: bool,
    path_override: Option<&str>,
) -> Result<Value, String> {
    let id = target.trim();
    if id == "all" {
        let mut rows = Vec::new();
        for s in SPECS {
            rows.push(apply_target_with(home, mcp_path, s.id, dry_run, path_override)?);
        }
        return Ok(json!({ "targets": rows }));
    }
    let s = spec(id).ok_or_else(|| {
        format!(
            "unknown connect target {id} — claude-desktop, cursor, windsurf, goose, claude-code, codex, all"
        )
    })?;
    match s.kind {
        Kind::Json => apply_json(home, mcp_path, s.id, dry_run),
        Kind::Yaml => apply_yaml(home, mcp_path, s.id, dry_run),
        Kind::Cli => apply_cli(home, mcp_path, s.id, dry_run, path_override),
    }
}

pub fn format_detect(report: &Value) -> String {
    let mcp = report.get("mcpPath").and_then(|v| v.as_str()).unwrap_or("");
    let mut out = format!("orbitty-mcp: {mcp}\n");
    if let Some(rows) = report.get("targets").and_then(|v| v.as_array()) {
        for row in rows {
            let id = row.get("id").and_then(|v| v.as_str()).unwrap_or("?");
            let inst = if row.get("installed").and_then(|v| v.as_bool()) == Some(true) {
                "installed"
            } else {
                "not installed"
            };
            let cfg = match (
                row.get("configured").and_then(|v| v.as_bool()) == Some(true),
                row.get("matchesCurrentPath").and_then(|v| v.as_bool()) == Some(true),
            ) {
                (false, _) => "not configured",
                (true, true) => "connected",
                (true, false) => "stale path",
            };
            out.push_str(&format!("  {id:16} {inst:14} {cfg}\n"));
        }
    }
    out
}

pub fn format_apply(v: &Value) -> String {
    if let Some(rows) = v.get("targets").and_then(|t| t.as_array()) {
        let mut out = String::new();
        for row in rows {
            out.push_str(&format_apply(row));
        }
        return out;
    }
    let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("?");
    let status = v.get("status").and_then(|x| x.as_str()).unwrap_or("?");
    let msg = v.get("message").and_then(|x| x.as_str()).unwrap_or("");
    let mut out = format!("{id}: {status} — {msg}\n");
    if let Some(bak) = v.get("backupPath").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        out.push_str(&format!("  backup: {bak}\n"));
    }
    if let Some(h) = v.get("restartHint").and_then(|x| x.as_str()) {
        out.push_str(&format!("  {h}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    fn tmp() -> PathBuf {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "orbitty-connect-{}-{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn wipe(p: &Path) {
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn json_merge_backup_corrupt_idempotent_dry_run() {
        let home = tmp();
        let mcp = "/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp";
        let cfg = home.join("Library/Application Support/Claude/claude_desktop_config.json");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(&cfg, "{\n  \"mcpServers\": { \"other\": { \"command\": \"keep-me\" } }\n}\n")
            .unwrap();
        let dry = apply_target_with(&home, mcp, "claude-desktop", true, Some("")).unwrap();
        assert_eq!(dry["status"], "dry-run");
        let original = fs::read_to_string(&cfg).unwrap();
        assert!(original.contains("keep-me"));
        assert!(!original.contains("orbitty-mcp"));

        let first = apply_target_with(&home, mcp, "claude-desktop", false, Some("")).unwrap();
        assert_eq!(first["status"], "updated");
        let bak = first["backupPath"].as_str().unwrap();
        assert!(bak.ends_with(".bak-orbitty"));
        assert!(fs::read_to_string(bak).unwrap().contains("keep-me"));
        let wired = fs::read_to_string(&cfg).unwrap();
        assert!(wired.contains("keep-me"));
        assert!(wired.contains(mcp));
        assert!(!wired.contains("ORBITTY_SEAT_TOKEN"));
        let v: Value = serde_json::from_str(&wired).unwrap();
        assert_eq!(v["mcpServers"]["orbitty"]["args"], json!([]));

        let second = apply_target_with(&home, mcp, "claude-desktop", false, Some("")).unwrap();
        assert_eq!(second["status"], "already");

        fs::write(&cfg, "{ nope").unwrap();
        let err = apply_target_with(&home, mcp, "claude-desktop", false, Some("")).unwrap_err();
        assert!(err.contains("malformed JSON"));
        assert_eq!(fs::read_to_string(&cfg).unwrap(), "{ nope");
        wipe(&home);
    }

    #[test]
    fn yaml_goose_merge_and_detect() {
        let home = tmp();
        let mcp = "/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp";
        let cfg = home.join(".config/goose/config.yaml");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(&cfg, "extensions:\n  other:\n    enabled: true\n").unwrap();
        let first = apply_target_with(&home, mcp, "goose", false, Some("")).unwrap();
        assert_eq!(first["status"], "updated");
        let text = fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("  other:"));
        assert!(text.contains("  orbitty:"));
        assert!(text.contains(mcp));
        assert!(text.contains("args: []"));
        let second = apply_target_with(&home, mcp, "goose", false, Some("")).unwrap();
        assert_eq!(second["status"], "already");
        let rows = detect_targets_with(&home, mcp, Some(""));
        let goose = rows.iter().find(|r| r["id"] == "goose").unwrap();
        assert_eq!(goose["configured"], true);
        assert_eq!(goose["matchesCurrentPath"], true);
        assert_eq!(goose["kind"], "yaml");
        wipe(&home);
    }

    #[test]
    fn detect_json_and_cli_dry_run() {
        let home = tmp();
        let mcp = "/tmp/orbitty-mcp-test";
        fs::create_dir_all(home.join("Library/Application Support/Claude")).unwrap();
        let rows = detect_targets_with(&home, mcp, Some(""));
        let claude = rows.iter().find(|r| r["id"] == "claude-desktop").unwrap();
        assert_eq!(claude["installed"], true);
        assert_eq!(claude["configured"], false);
        let code = rows.iter().find(|r| r["id"] == "claude-code").unwrap();
        assert_eq!(code["installed"], false);
        assert!(code["cliCommand"].as_str().unwrap().contains("claude mcp add"));
        let dry = apply_target_with(&home, mcp, "claude-code", true, Some("")).unwrap();
        assert_eq!(dry["status"], "dry-run");
        let miss = apply_target_with(&home, mcp, "claude-code", false, Some("")).unwrap();
        assert_eq!(miss["status"], "unavailable");
        let bad = apply_target_with(&home, mcp, "nope", false, Some("")).unwrap_err();
        assert!(bad.contains("unknown connect target"));
        wipe(&home);
    }

    #[test]
    fn stale_path_and_cursor_new_file() {
        let home = tmp();
        let mcp = "/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp";
        let cfg = home.join(".cursor/mcp.json");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(
            &cfg,
            r#"{"mcpServers":{"orbitty":{"command":"/old/orbitty-mcp","args":[]}}}"#,
        )
        .unwrap();
        let rows = detect_targets_with(&home, mcp, Some(""));
        let cursor = rows.iter().find(|r| r["id"] == "cursor").unwrap();
        assert_eq!(cursor["configured"], true);
        assert_eq!(cursor["matchesCurrentPath"], false);
        let upd = apply_target_with(&home, mcp, "cursor", false, Some("")).unwrap();
        assert_eq!(upd["status"], "updated");
        let v: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["orbitty"]["command"], mcp);
        wipe(&home);
    }
}
