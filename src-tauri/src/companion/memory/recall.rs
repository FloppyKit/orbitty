//! Search archive + planet notes + tabs. Never writes the archive.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::Serialize;

use super::gate::opens_clip;
use super::planet_dir;
use crate::mouth_archive::{tail, ArchiveLine};

pub(crate) const RECALL_MAX: usize = 8;
const EXCERPT: usize = 240;

/// True when the turn being built came from a user line that asks for the rest
/// of a page, per archive root. Written once per prompt build and read by
/// `recall` in that same turn. A clip by itself is not an ask and the mode name
/// is not an ask; both leave this false.
static ASKS: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
const ASK_ROOTS: usize = 64;

/// The person's own line for this turn. Called where the prompt is built.
pub(crate) fn note_ask(root: &Path, line: &str) {
    let root = root.to_string_lossy().to_string();
    let opens = opens_clip(line);
    let mut asks = ASKS.lock().unwrap_or_else(|p| p.into_inner());
    asks.retain(|(r, _)| *r != root);
    asks.push((root, opens));
    while asks.len() > ASK_ROOTS {
        asks.remove(0);
    }
}

fn ask_open(root: &Path) -> bool {
    let root = root.to_string_lossy();
    let asks = ASKS.lock().unwrap_or_else(|p| p.into_inner());
    asks.iter()
        .rev()
        .find(|(r, _)| *r == root)
        .is_some_and(|(_, opens)| *opens)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Hit {
    pub date: String,
    pub source: String,
    pub text: String,
    /// Archive line id (graph id). Empty for notes and tabs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
}

static CITE: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn recall(
    archive_root: &Path,
    app_data: &Path,
    query: &str,
    planet: Option<&str>,
) -> Vec<Hit> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let archived = tail(archive_root, usize::MAX, None);
    if let Some(row) = archived.iter().find(|row| row.id == query) {
        // The id is the page. One hit: the stored line, or the clip when this
        // turn's own line did not ask for the rest.
        return vec![Hit {
            date: date_of_ts(&row.ts),
            source: "archive".into(),
            text: clipped_page(archive_root, row, &row.text),
            id: row.id.clone(),
        }];
    }
    let needle = query.to_ascii_lowercase();
    let mut hits = Vec::new();
    for row in &archived {
        if let Some(hit) = hit_line(row, &needle) {
            hits.push(hit);
        }
    }
    let planets: Vec<std::path::PathBuf> = if let Some(id) = planet {
        planet_dir(app_data, id).into_iter().collect()
    } else if let Ok(rd) = fs::read_dir(app_data.join("planets")) {
        rd.filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect()
    } else {
        Vec::new()
    };
    for dir in planets {
        let notes = dir.join("notes.md");
        if let Some(hit) = hit_file(&notes, "notes", &needle) {
            hits.push(hit);
        }
        collect_tabs(&dir.join("tabs"), &needle, &mut hits, 0);
    }
    hits.sort_by(|a, b| b.date.cmp(&a.date).then(a.source.cmp(&b.source)));
    if hits.len() > RECALL_MAX {
        hits.truncate(RECALL_MAX);
    }
    hits
}

fn hit_line(row: &ArchiveLine, needle: &str) -> Option<Hit> {
    if !row.text.to_ascii_lowercase().contains(needle) {
        return None;
    }
    Some(Hit {
        date: date_of_ts(&row.ts),
        source: "archive".into(),
        text: excerpt(&row.text),
        id: row.id.clone(),
    })
}

fn hit_file(path: &Path, source: &str, needle: &str) -> Option<Hit> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 256 * 1024 {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    if !text.to_ascii_lowercase().contains(needle) {
        return None;
    }
    Some(Hit {
        date: date_of_mtime(path),
        source: source.into(),
        text: excerpt(&text),
        id: String::new(),
    })
}

fn collect_tabs(dir: &Path, needle: &str, hits: &mut Vec<Hit>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        if path.is_dir() {
            collect_tabs(&path, needle, hits, depth + 1);
            continue;
        }
        if let Some(hit) = hit_file(&path, "tabs", needle) {
            hits.push(hit);
        }
    }
}

pub(crate) fn excerpt(text: &str) -> String {
    let one = text.trim().replace('\n', " ");
    if one.chars().count() <= EXCERPT {
        one
    } else {
        one.chars().take(EXCERPT).collect()
    }
}

/// A page the gate clipped stays clipped until the person asks for the rest:
/// the answer is the pointer header plus the same 240-char excerpt the prompt
/// carries. A row the gate never clipped (short line, key line, flags off) is
/// not a clip and comes back whole.
fn clipped_page(root: &Path, row: &ArchiveLine, stored: &str) -> String {
    if row.src != "pointer_gate" || ask_open(root) {
        return stored.to_string();
    }
    super::gate::mask_of(row, stored)
}

pub(crate) fn date_of_ts(ts: &str) -> String {
    let t = ts.trim();
    if t.len() >= 10 && t.as_bytes().get(4) == Some(&b'-') && t.as_bytes().get(7) == Some(&b'-') {
        t[..10].to_string()
    } else if t.is_empty() {
        "1970-01-01".into()
    } else {
        t.to_string()
    }
}

fn date_of_mtime(path: &Path) -> String {
    let Ok(modified) = fs::metadata(path).and_then(|m| m.modified()) else {
        return "1970-01-01".into();
    };
    let dt: chrono::DateTime<chrono::Utc> = modified.into();
    dt.format("%Y-%m-%d").to_string()
}

pub(crate) fn mark_recalled(query: &str, hits: &[Hit]) {
    let dates: Vec<&str> = hits.iter().map(|h| h.date.as_str()).collect();
    let line = format!("{query} | {} | {}", dates.join(","), hits.len());
    *CITE.lock().unwrap_or_else(|p| p.into_inner()) = Some(line);
}

fn take_cite() -> Option<String> {
    CITE.lock().unwrap_or_else(|p| p.into_inner()).take()
}

#[cfg(test)]
pub(crate) fn clear_cite() {
    *CITE.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

pub(crate) fn claims_decision(text: &str) -> bool {
    let l = text.to_ascii_lowercase();
    const NEEDLES: &[&str] = &[
        "we decided",
        "we decide",
        "did we decide",
        "decided to",
        "the decision",
        "decision was",
        "we agreed",
        "we chose",
        "we choose",
        "our decision",
    ];
    NEEDLES.iter().any(|n| l.contains(n))
}

fn has_checked(text: &str) -> bool {
    text.to_ascii_lowercase().contains("checked:")
}

pub(crate) fn needs_checked_line(reply: &str, recalled: bool) -> bool {
    claims_decision(reply) && !recalled && !has_checked(reply)
}

pub(crate) fn apply_checked(reply: &str, recalled: bool) -> String {
    if !needs_checked_line(reply, recalled) {
        return reply.to_string();
    }
    format!("{}\nChecked: none", reply.trim_end())
}

pub(crate) trait ReplyGate {
    fn memory_on(&self) -> bool;
}

impl ReplyGate for bool {
    fn memory_on(&self) -> bool {
        *self
    }
}

impl ReplyGate for tauri::AppHandle {
    fn memory_on(&self) -> bool {
        super::enabled(self)
    }
}

pub(crate) fn finish_reply(gate: &impl ReplyGate, reply: &str) -> String {
    if !gate.memory_on() {
        return reply.to_string();
    }
    let cite = take_cite();
    if has_checked(reply) || !claims_decision(reply) {
        return reply.to_string();
    }
    match cite.as_deref() {
        Some(c) if !c.is_empty() => format!("{}\nChecked: {c}", reply.trim_end()),
        _ => apply_checked(reply, false),
    }
}
