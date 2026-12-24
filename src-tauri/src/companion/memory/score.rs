//! Score the pointer gate. No model, no archive write.
//! `decide` is the pure form of the rule in `gate::apply`: a line at or
//! under 800 chars whose sha256 is not in `known` passes; a longer line
//! or a known hash pointers. A line that matches a key prefix is not
//! pointered (72 sends it unchanged and writes no log row), so it scores
//! as `pass`. Stored keystore secrets are not read.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Same character cutoff as `gate::LINE_CAP`.
pub(crate) const LINE_CAP: usize = 800;

/// The committed fixture. `orbittyctl memory score` with no path uses this.
pub(crate) const DEFAULT_FIXTURE: &str = include_str!("fixtures/gate_score.jsonl");

const KEY_PREFIXES: &[&str] = &[
    "sk-or-v1-",
    "sk-ant-",
    "sk-proj-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "xai-",
    "AIza",
    "sk-",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) pass: u64,
    pub(crate) pointer: u64,
    pub(crate) false_pointer: u64,
    pub(crate) missed_pointer: u64,
    pub(crate) total: u64,
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let dig = Sha256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(dig.len() * 2);
    for b in dig {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

/// `known` holds sha256 hex of lines already in the archive.
pub(crate) fn decide(line: &str, known: &HashSet<String>) -> &'static str {
    if refuses_key(line) {
        return "pass";
    }
    let chars = line.chars().count();
    if chars <= LINE_CAP && !known.contains(&sha256_hex(line.as_bytes())) {
        "pass"
    } else {
        "pointer"
    }
}

pub(crate) fn format_counts(c: &Counts) -> String {
    format!(
        "pass {} pointer {} false_pointer {} missed_pointer {} total {}\n",
        c.pass, c.pointer, c.false_pointer, c.missed_pointer, c.total
    )
}

pub(crate) fn score_fixture(path: &Path) -> Result<Counts, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("memory score: read {}: {e}", path.display()))?;
    score_fixture_text(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn score_fixture_text(text: &str) -> Result<Counts, String> {
    let mut counts = Counts::default();
    for (n, row) in jsonl(text)? {
        let line = row
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("line {n}: need text (a gate.jsonl needs a labels path)"))?;
        let known_hash = row
            .get("known_hash")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("line {n}: known_hash must be true or false"))?;
        let expect = expect_of(&row, n)?;
        let mut known = HashSet::new();
        if known_hash {
            known.insert(sha256_hex(line.as_bytes()));
        }
        tally(decide(line, &known), expect, &mut counts)?;
    }
    Ok(counts)
}

/// Score a copy of `gate.jsonl` against a labels file. Labels join on
/// `sha256`, or on the sha256 of `text` when the label carries the line.
/// This does not re-read a live log; both paths are the ones passed in.
pub(crate) fn score_gate(gate: &Path, labels: &Path) -> Result<Counts, String> {
    let label_text = fs::read_to_string(labels)
        .map_err(|e| format!("memory score: read {}: {e}", labels.display()))?;
    let mut expect_by_hash: HashMap<String, String> = HashMap::new();
    let parsed_labels = jsonl(&label_text).map_err(|e| format!("{}: {e}", labels.display()))?;
    for (n, row) in &parsed_labels {
        let expect = expect_of(row, *n)
            .map_err(|e| format!("{}: {e}", labels.display()))?
            .to_string();
        let hash = if let Some(h) = row.get("sha256").and_then(Value::as_str) {
            hex64(h).map_err(|e| format!("{}: line {n}: {e}", labels.display()))?
        } else if let Some(text) = row.get("text").and_then(Value::as_str) {
            sha256_hex(text.as_bytes())
        } else {
            return Err(format!(
                "{}: line {n}: need sha256 or text",
                labels.display()
            ));
        };
        if expect_by_hash.insert(hash, expect).is_some() {
            return Err(format!("{}: line {n}: duplicate sha256", labels.display()));
        }
    }
    let gate_text = fs::read_to_string(gate)
        .map_err(|e| format!("memory score: read {}: {e}", gate.display()))?;
    let mut counts = Counts::default();
    let mut seen = HashSet::new();
    for (n, row) in jsonl(&gate_text).map_err(|e| format!("{}: {e}", gate.display()))? {
        let decision = row
            .get("decision")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{}: line {n}: need decision", gate.display()))?;
        let hash = row
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{}: line {n}: need sha256", gate.display()))?;
        let hash = hex64(hash).map_err(|e| format!("{}: line {n}: {e}", gate.display()))?;
        let expect = expect_by_hash
            .get(&hash)
            .ok_or_else(|| format!("{}: line {n}: no label for sha256 {hash}", gate.display()))?;
        seen.insert(hash.clone());
        tally(decision, expect, &mut counts).map_err(|e| format!("{}: {e}", gate.display()))?;
    }
    if seen.len() != expect_by_hash.len() {
        return Err("memory score: a label matched no gate row".into());
    }
    Ok(counts)
}

fn hex64(h: &str) -> Result<String, String> {
    if h.len() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 hex chars".into());
    }
    Ok(h.to_ascii_lowercase())
}

fn expect_of(row: &Value, n: usize) -> Result<&str, String> {
    match row.get("expect").and_then(Value::as_str) {
        Some(e @ ("pass" | "pointer")) => Ok(e),
        Some(other) => Err(format!(
            "line {n}: expect must be pass or pointer, got {other}"
        )),
        None => Err(format!("line {n}: need expect")),
    }
}

fn tally(decision: &str, expect: &str, counts: &mut Counts) -> Result<(), String> {
    match (decision, expect) {
        ("pass", "pass") => counts.pass += 1,
        ("pointer", "pointer") => counts.pointer += 1,
        ("pointer", "pass") => counts.false_pointer += 1,
        ("pass", "pointer") => counts.missed_pointer += 1,
        _ => {
            return Err(format!(
                "decision {decision:?} against expect {expect:?} is not pass or pointer"
            ))
        }
    }
    counts.total += 1;
    Ok(())
}

fn jsonl(text: &str) -> Result<Vec<(usize, Value)>, String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(line).map_err(|e| format!("line {}: {e}", i + 1))?;
        if !row.is_object() {
            return Err(format!("line {}: expected an object", i + 1));
        }
        out.push((i + 1, row));
    }
    if out.is_empty() {
        return Err("no rows".into());
    }
    Ok(out)
}

fn refuses_key(line: &str) -> bool {
    let bytes = line.as_bytes();
    for prefix in KEY_PREFIXES {
        let pb = prefix.as_bytes();
        let mut i = 0;
        while i + pb.len() <= bytes.len() {
            if bytes[i..].starts_with(pb) {
                let mut n = 0;
                while i + pb.len() + n < bytes.len() {
                    let b = bytes[i + pb.len() + n];
                    if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                        n += 1;
                    } else {
                        break;
                    }
                }
                if n >= 4 {
                    return true;
                }
            }
            i += 1;
        }
    }
    false
}
