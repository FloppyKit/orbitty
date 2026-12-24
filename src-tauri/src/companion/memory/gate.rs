//! Long or repeated companion lines are stored whole. The prompt gets an id.
//! `pointer_gate` off, or `memory_ram` off: the caller never reaches `apply`.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use super::recall::{date_of_ts, excerpt};
use crate::mouth_archive::{tail, ArchiveLine};

/// Pointer gate character cutoff. Not a second number.
pub(crate) const LINE_CAP: usize = 800;

/// A person asking for the rest of a page. A clip by itself is not an ask,
/// and neither is the mode name. Lowercase compare, substring match.
pub(crate) const CLIP_ASKS: &[&str] = &["show the rest", "read the whole page", "open that clip"];

/// One pointered line. The archive and the on-screen you-row keep the whole
/// page; `header` plus the 240-char excerpt is all the prompt gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pointer {
    pub id: String,
    pub date: String,
    pub chars: usize,
}

impl Pointer {
    /// The `[pointer …]` line the mouth sees. Id and date are the recall terms.
    pub(crate) fn header(&self) -> String {
        format!(
            "[pointer id={} date={} chars={}]",
            self.id, self.date, self.chars
        )
    }
}

/// True when this user line asks for the rest of a clipped page.
pub(crate) fn opens_clip(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    CLIP_ASKS.iter().any(|ask| l.contains(ask))
}

#[derive(Serialize)]
struct GateLog {
    ts: String,
    decision: String,
    chars: usize,
    sha256: String,
    archive_id: String,
    reason: String,
}

pub(crate) fn apply(root: &Path, line: &str, memory_ram: bool, pointer_gate: bool) -> String {
    if !memory_ram || !pointer_gate {
        return line.to_string();
    }
    if blocked(line) {
        return line.to_string();
    }
    let chars = line.chars().count();
    let hash = sha256_hex(line.as_bytes());
    let existing = find_hashed(root, &hash);
    if chars <= LINE_CAP && existing.is_none() {
        write_log(root, "pass", chars, &hash, "", "short");
        return line.to_string();
    }
    let (id, ts, reason) = if let Some(row) = existing {
        (row.id, row.ts, "hash")
    } else {
        let (_, ts) = crate::mouth_archive::ct_stamp(chrono::Utc::now());
        let id = new_id();
        let archived = ArchiveLine {
            v: 1,
            id: id.clone(),
            ts: ts.clone(),
            role: "user".into(),
            mode: String::new(),
            lane: String::new(),
            model: String::new(),
            session: None,
            text: line.to_string(),
            src: "pointer_gate".into(),
        };
        if let Err(e) = crate::mouth_archive::append(root, &archived) {
            eprintln!("orbitty: pointer gate: {e}");
            write_log(root, "pointer", chars, &hash, "", "append_failed");
            return line.to_string();
        }
        (id, ts, "length")
    };
    write_log(root, "pointer", chars, &hash, &id, reason);
    let pointer = Pointer {
        id,
        date: date_of_ts(&ts),
        chars,
    };
    pointer_line(&pointer, line)
}

fn pointer_line(pointer: &Pointer, text: &str) -> String {
    format!("{}\n{}", pointer.header(), excerpt(text))
}

/// Every page the gate clipped, keyed by sha256 of the whole line. One
/// archive read: a prompt build masks all its turns without rescanning.
pub(crate) fn clipped_by_hash(root: &Path) -> HashMap<String, ArchiveLine> {
    let mut map = HashMap::new();
    for row in tail(root, usize::MAX, None) {
        if row.src != "pointer_gate" {
            continue;
        }
        map.insert(sha256_hex(row.text.as_bytes()), row);
    }
    map
}

/// The prompt text for one turn: its pointer header plus the 240-char excerpt
/// when the gate archived that whole page, `None` when it did not. The archive
/// keeps the page. The on-screen you-row is not this.
pub(crate) fn mask_text(clipped: &HashMap<String, ArchiveLine>, text: &str) -> Option<String> {
    let row = clipped.get(&sha256_hex(text.as_bytes()))?;
    Some(mask_of(row, text))
}

/// Pointer plus excerpt for an archived clip. The archive row keeps the page.
pub(crate) fn mask_of(row: &ArchiveLine, line: &str) -> String {
    let pointer = Pointer {
        chars: line.chars().count(),
        date: date_of_ts(&row.ts),
        id: row.id.clone(),
    };
    format!("{}\n{}", pointer.header(), excerpt(line))
}

fn blocked(line: &str) -> bool {
    !crate::companion::key_redact::find_keys(line, &live_secrets()).is_empty()
}

fn live_secrets() -> Vec<String> {
    #[cfg(test)]
    {
        Vec::new()
    }
    #[cfg(not(test))]
    {
        crate::companion::keystore::stored_secrets()
    }
}

fn find_hashed(root: &Path, hash: &str) -> Option<ArchiveLine> {
    tail(root, usize::MAX, None)
        .into_iter()
        .find(|row| sha256_hex(row.text.as_bytes()) == hash)
}

fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(1);
    let ms = chrono::Utc::now().timestamp_millis();
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("t-{ms}-{}", 1_000_000 + n)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let dig = Sha256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(dig.len() * 2);
    for b in dig {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

fn write_log(
    root: &Path,
    decision: &str,
    chars: usize,
    hash: &str,
    archive_id: &str,
    reason: &str,
) {
    let (_, ts) = crate::mouth_archive::ct_stamp(chrono::Utc::now());
    let row = GateLog {
        ts,
        decision: decision.into(),
        chars,
        sha256: hash.into(),
        archive_id: archive_id.into(),
        reason: reason.into(),
    };
    if let Err(e) = append_log(root, &row) {
        eprintln!("orbitty: pointer gate: {e}");
    }
}

fn append_log(root: &Path, row: &GateLog) -> io::Result<()> {
    let dir = root.join("gate");
    super::ensure_dir(&dir)?;
    let body =
        serde_json::to_string(row).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    append_0600(&dir.join("gate.jsonl"), &body)
}

fn append_0600(path: &Path, body: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        super::ensure_dir(parent)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut p = std::fs::metadata(path)?.permissions();
        p.set_mode(0o600);
        let _ = std::fs::set_permissions(path, p);
    }
    f.write_all(body.as_bytes())?;
    if !body.ends_with('\n') {
        f.write_all(b"\n")?;
    }
    f.flush()?;
    f.sync_all()?;
    Ok(())
}
