use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::score::{
    decide, format_counts, score_fixture, score_fixture_text, score_gate, sha256_hex, Counts,
    DEFAULT_FIXTURE, LINE_CAP,
};
use crate::mouth_archive::{append, ArchiveLine};

const HAND: &str = "pass 4 pointer 4 false_pointer 0 missed_pointer 0 total 8\n";

struct Row {
    text: String,
    known: bool,
    expect: String,
}

fn parse_fixture(text: &str) -> Vec<Row> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            Row {
                text: v["text"].as_str().unwrap().to_string(),
                known: v["known_hash"].as_bool().unwrap(),
                expect: v["expect"].as_str().unwrap().to_string(),
            }
        })
        .collect()
}

fn known_set(text: &str, known: bool) -> HashSet<String> {
    let mut set = HashSet::new();
    if known {
        set.insert(sha256_hex(text.as_bytes()));
    }
    set
}

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "orbitty-score-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn arch(text: &str) -> ArchiveLine {
    ArchiveLine {
        v: 1,
        id: "seed".into(),
        ts: "2026-11-25T22:00:00-06:00".into(),
        role: "user".into(),
        mode: String::new(),
        lane: String::new(),
        model: String::new(),
        session: None,
        text: text.into(),
        src: "score".into(),
    }
}

fn logged(root: &Path) -> String {
    let path = root.join("gate").join("gate.jsonl");
    let text = fs::read_to_string(&path).unwrap();
    let row: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    row["decision"].as_str().unwrap().to_string()
}

#[test]
fn fixture_counts_match_the_hand_line() {
    let disk = include_str!("fixtures/gate_score.jsonl");
    assert_eq!(disk, DEFAULT_FIXTURE);
    let rows = parse_fixture(disk);
    assert_eq!(rows.len(), 8);
    let mut under_unknown = 0;
    let mut under_known = 0;
    let mut over_unknown = 0;
    for row in &rows {
        let n = row.text.chars().count();
        assert!(n > 0);
        assert!(
            !row.text.contains("sk-"),
            "fixture must not carry a key prefix"
        );
        match (n <= 800, row.known) {
            (true, false) => under_unknown += 1,
            (true, true) => under_known += 1,
            (false, false) => over_unknown += 1,
            (false, true) => panic!("a long row must not be marked known"),
        }
        let got = decide(&row.text, &known_set(&row.text, row.known));
        assert_eq!(got, row.expect, "row chars={n}");
    }
    assert_eq!((under_unknown, under_known, over_unknown), (4, 2, 2));
    let counts = score_fixture_text(disk).unwrap();
    let from_disk = score_fixture(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src/companion/memory/fixtures/gate_score.jsonl"),
    )
    .unwrap();
    assert_eq!(from_disk, counts);
    assert_eq!(
        counts,
        Counts {
            pass: 4,
            pointer: 4,
            false_pointer: 0,
            missed_pointer: 0,
            total: 8,
        }
    );
    assert_eq!(format_counts(&counts), HAND);
    assert_eq!(LINE_CAP, super::gate::LINE_CAP);
    assert_eq!(sha256_hex(b"row"), crate::plans::sha256_hex(b"row"));
}

#[test]
fn decide_matches_gate_apply_on_each_fixture_row() {
    for (i, row) in parse_fixture(DEFAULT_FIXTURE).into_iter().enumerate() {
        let tmp = Tmp(scratch(&format!("row-{i}")));
        if row.known {
            append(&tmp.0, &arch(&row.text)).unwrap();
        }
        let _out = super::gate::apply(&tmp.0, &row.text, true, true);
        let logged = logged(&tmp.0);
        let got = decide(&row.text, &known_set(&row.text, row.known));
        assert_eq!(got, logged, "row {i}");
        assert_eq!(got, row.expect, "row {i}");
    }
}

#[test]
fn cap_edge_matches_gate() {
    let edge = "b".repeat(800);
    let over = "c".repeat(801);
    assert_eq!(edge.chars().count(), 800);
    assert_eq!(over.chars().count(), 801);
    for (label, line, expect) in [("edge", edge, "pass"), ("over", over, "pointer")] {
        let tmp = Tmp(scratch(label));
        let _out = super::gate::apply(&tmp.0, &line, true, true);
        assert_eq!(decide(&line, &HashSet::new()), expect);
        assert_eq!(logged(&tmp.0), expect);
    }
}

#[test]
fn mislabeled_short_line_is_a_missed_pointer() {
    let body = r#"{"text":"short and unknown","known_hash":false,"expect":"pointer"}"#;
    let counts = score_fixture_text(body).unwrap();
    assert_eq!(
        counts,
        Counts {
            pass: 0,
            pointer: 0,
            false_pointer: 0,
            missed_pointer: 1,
            total: 1,
        }
    );
}

#[test]
fn mislabeled_long_line_is_a_false_pointer() {
    let text = "d".repeat(801);
    let body = format!(r#"{{"text":{text:?},"known_hash":false,"expect":"pass"}}"#);
    let counts = score_fixture_text(&body).unwrap();
    assert_eq!(
        counts,
        Counts {
            pass: 0,
            pointer: 0,
            false_pointer: 1,
            missed_pointer: 0,
            total: 1,
        }
    );
}

#[test]
fn long_key_line_is_not_pointered() {
    let line = format!("sk-{}", "k".repeat(900));
    assert!(line.chars().count() > 800);
    assert_eq!(decide(&line, &HashSet::new()), "pass");
    let tmp = Tmp(scratch("key"));
    let out = super::gate::apply(&tmp.0, &line, true, true);
    assert_eq!(out, line);
    assert!(!tmp.0.join("gate").join("gate.jsonl").exists());
    assert!(crate::mouth_archive::tail(&tmp.0, usize::MAX, None).is_empty());
}

#[test]
fn gate_log_plus_labels_scores_recorded_decisions() {
    let short = "label-short";
    let long = "e".repeat(801);
    let short_hash = sha256_hex(short.as_bytes());
    let long_hash = sha256_hex(long.as_bytes());
    let tmp = Tmp(scratch("log"));
    let gate = tmp.0.join("gate.jsonl");
    let labels = tmp.0.join("labels.jsonl");
    fs::write(
        &gate,
        format!(
            "{}\n{}\n",
            serde_json::json!({
                "ts": "t",
                "decision": "pass",
                "chars": short.chars().count(),
                "sha256": short_hash,
                "archive_id": "",
                "reason": "short",
            }),
            serde_json::json!({
                "ts": "t",
                "decision": "pointer",
                "chars": long.chars().count(),
                "sha256": long_hash,
                "archive_id": "id",
                "reason": "length",
            }),
        ),
    )
    .unwrap();
    fs::write(
        &labels,
        format!(
            "{}\n{}\n",
            serde_json::json!({"text": short, "expect": "pass"}),
            serde_json::json!({"sha256": long_hash, "expect": "pointer"}),
        ),
    )
    .unwrap();
    let counts = score_gate(&gate, &labels).unwrap();
    assert_eq!(
        counts,
        Counts {
            pass: 1,
            pointer: 1,
            false_pointer: 0,
            missed_pointer: 0,
            total: 2,
        }
    );
    fs::write(
        &labels,
        format!(
            "{}\n",
            serde_json::json!({"text": short, "expect": "pointer"})
        ),
    )
    .unwrap();
    fs::write(
        &gate,
        format!(
            "{}\n",
            serde_json::json!({
                "decision": "pass",
                "sha256": short_hash,
            }),
        ),
    )
    .unwrap();
    let missed = score_gate(&gate, &labels).unwrap();
    assert_eq!(missed.missed_pointer, 1);
    assert_eq!(missed.total, 1);
}
