use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::super::ram::{self, RamCtx};
use super::{wake, zoom};
use crate::mouth_archive::{append, ArchiveLine};

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "orbitty-tree-{label}-{}-{}",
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

fn hold(label: &str) -> Tmp {
    Tmp(scratch(label))
}

fn line(id: &str, text: &str) -> ArchiveLine {
    ArchiveLine {
        v: 1,
        id: id.into(),
        ts: "2026-11-25T22:00:00-06:00".into(),
        role: "them".into(),
        mode: "spark".into(),
        lane: "grok".into(),
        model: "m".into(),
        session: None,
        text: text.into(),
        src: "live".into(),
    }
}

fn leaves_file(app: &Path) -> PathBuf {
    app.join("memory").join("tree").join("leaves.jsonl")
}

fn nodes_file(app: &Path) -> PathBuf {
    app.join("memory").join("tree").join("nodes.jsonl")
}

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn rows(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn fn_body<'a>(src: &'a str, sig: &str) -> &'a str {
    let start = src.find(sig).unwrap_or_else(|| panic!("missing {sig}"));
    let rest = &src[start..];
    let end = rest[sig.len()..]
        .find("\npub(crate) fn ")
        .map(|i| sig.len() + i)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn empty_ctx() -> RamCtx {
    RamCtx {
        rules: String::new(),
        user_rules: String::new(),
        soul: String::new(),
        now: String::new(),
        model: String::new(),
        planet_line: None,
        notes: None,
        cards: Vec::new(),
        card_id: None,
        pinned_tags: Vec::new(),
        open_asks: Vec::new(),
        answered: Vec::new(),
        turns: Vec::new(),
        now_secs: 0.0,
    }
}

fn seed(arch: &Path, lines: &[(&str, &str)]) {
    for (id, text) in lines {
        append(arch, &line(id, text)).unwrap();
    }
}

fn descendant_count(app: &Path, id: &str) -> usize {
    let parents = rows(&nodes_file(app));
    let mut kids: Vec<(String, Vec<String>)> = Vec::new();
    for row in parents {
        let pid = row["id"].as_str().unwrap().to_string();
        let ch = row["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        kids.push((pid, ch));
    }
    let mut n = 0usize;
    let mut q = Vec::new();
    if let Some((_, ch)) = kids.iter().find(|(i, _)| i == id) {
        q.extend(ch.clone());
    }
    let mut seen = Vec::new();
    while let Some(c) = q.pop() {
        if seen.iter().any(|s| s == &c) {
            continue;
        }
        seen.push(c.clone());
        n += 1;
        if let Some((_, ch)) = kids.iter().find(|(i, _)| i == &c) {
            q.extend(ch.clone());
        }
    }
    n
}

#[test]
fn cold_tree_flag_is_off() {
    let def = crate::flags::def_by_id("cold_tree").expect("row");
    assert!(!def.default);
    assert!(!def.auto_on_verify);
    assert_eq!(def.go, "GO-ORBITTY-COLD-LEAVES");
    assert_eq!(def.added, "2026-11-25");
    assert_eq!(def.remove_after, "2027-01-24");
    assert!(crate::flags::MANUAL_ONLY.contains(&"cold_tree"));
    let (on, source) = crate::flags::resolve(def, None, &crate::flags::FileFlags::empty());
    assert!(!on);
    assert_eq!(source, crate::flags::Source::Default);
}

#[test]
fn flag_off_wake_writes_nothing() {
    let app = hold("off-app");
    let arch = hold("off-arch");
    let long = "x".repeat(2000);
    seed(&arch.0, &[("src-1", long.as_str())]);
    let v = wake(&app.0, &arch.0, false).unwrap();
    assert_eq!(v, json!({ "enabled": false }));
    assert!(!app.0.join("memory").exists());
    let z = zoom(&app.0, "p-1", 1, false).unwrap();
    assert_eq!(z, json!({ "enabled": false }));
    assert!(!app.0.join("memory").exists());
}

#[test]
fn long_line_leaf_is_a_prefix_and_keeps_the_source_id() {
    let app = hold("long-app");
    let arch = hold("long-arch");
    let raw = "B".repeat(2000);
    seed(&arch.0, &[("src-long", &raw)]);
    wake(&app.0, &arch.0, true).unwrap();
    let body = fs::read_to_string(leaves_file(&app.0)).unwrap();
    assert!(body.contains("src-long"));
    let leaf: Value = serde_json::from_str(body.lines().next().unwrap()).unwrap();
    let text = leaf["text"].as_str().unwrap();
    assert!(text.len() <= 512, "{}", text.len());
    assert!(raw.starts_with(text));
    assert_eq!(leaf["src_ref"], "src-long");
    assert_eq!(leaf["kind"], "clip");
    assert_eq!(leaf["id"], "lf-src-long");
    assert_eq!(mode_of(&leaves_file(&app.0)), 0o600);
    assert!(!nodes_file(&app.0).exists());

    let wide_app = hold("wide-app");
    let wide_arch = hold("wide-arch");
    let wide = "é".repeat(2000);
    assert_eq!(wide.chars().count(), 2000);
    seed(&wide_arch.0, &[("src-wide", &wide)]);
    wake(&wide_app.0, &wide_arch.0, true).unwrap();
    let row = &rows(&leaves_file(&wide_app.0))[0];
    let got = row["text"].as_str().unwrap();
    assert!(wide.starts_with(got));
    assert!(got.len() <= 512);
    assert!(got.len() + "é".len() > 512, "clip split a char or stopped early");
    assert_eq!(row["src_ref"], "src-wide");
}

#[test]
fn parent_of_planned_and_did_is_a_clip_not_a_third_sentence() {
    let app = hold("pair-app");
    let arch = hold("pair-arch");
    let mut lines = vec![
        ("src-planned", "planned X"),
        ("src-did", "did Y"),
    ];
    let pads = [
        "pad-2", "pad-3", "pad-4", "pad-5", "pad-6", "pad-7",
    ];
    let mut owned = Vec::new();
    for (i, pad) in pads.iter().enumerate() {
        owned.push((format!("src-{i}"), (*pad).to_string()));
    }
    for (id, text) in &owned {
        lines.push((id.as_str(), text.as_str()));
    }
    seed(&arch.0, &lines);
    wake(&app.0, &arch.0, true).unwrap();
    let leaves = rows(&leaves_file(&app.0));
    assert_eq!(leaves.len(), 8);
    let parents = rows(&nodes_file(&app.0));
    assert_eq!(parents.len(), 4, "eight leaves pair once and stop");
    let parent = parents
        .iter()
        .find(|p| p["text"] == "planned X\ndid Y")
        .expect("first pair");
    assert_eq!(parent["kind"], "clip");
    assert_eq!(parent["children"][0], "lf-src-planned");
    assert_eq!(parent["children"][1], "lf-src-did");
    let text = parent["text"].as_str().unwrap();
    assert!(text.contains("planned X") || "planned X".starts_with(text));
    assert!(text.contains("did Y") || "did Y".starts_with(text));
    assert_eq!(text, "planned X\ndid Y");
    assert!(!text.contains("pad-2"));
    assert_eq!(mode_of(&nodes_file(&app.0)), 0o600);
}

#[test]
fn ingest_twice_does_not_duplicate_a_leaf() {
    let app = hold("twice-app");
    let arch = hold("twice-arch");
    seed(&arch.0, &[("src-long", &"B".repeat(2000))]);
    wake(&app.0, &arch.0, true).unwrap();
    let once = fs::read(leaves_file(&app.0)).unwrap();
    assert_eq!(once.iter().filter(|b| **b == b'\n').count(), 1);
    wake(&app.0, &arch.0, true).unwrap();
    assert_eq!(fs::read(leaves_file(&app.0)).unwrap(), once);

    let app8 = hold("twice8-app");
    let arch8 = hold("twice8-arch");
    let specs: Vec<(String, String)> = (0..8)
        .map(|i| (format!("s{i}"), format!("line-{i}")))
        .collect();
    let refs: Vec<(&str, &str)> = specs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    seed(&arch8.0, &refs);
    wake(&app8.0, &arch8.0, true).unwrap();
    let leaves = fs::read(leaves_file(&app8.0)).unwrap();
    let nodes = fs::read(nodes_file(&app8.0)).unwrap();
    assert_eq!(leaves.iter().filter(|b| **b == b'\n').count(), 8);
    wake(&app8.0, &arch8.0, true).unwrap();
    assert_eq!(fs::read(leaves_file(&app8.0)).unwrap(), leaves);
    assert_eq!(fs::read(nodes_file(&app8.0)).unwrap(), nodes);
}

#[test]
fn wake_stays_under_1200_and_prompt_block_does_not_contain_it() {
    let app = hold("wake-app");
    let arch = hold("wake-arch");
    let specs: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("w{i}"),
                format!("COLDLEAF73{i}{}", "Q".repeat(400)),
            )
        })
        .collect();
    let refs: Vec<(&str, &str)> = specs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    seed(&arch.0, &refs);
    let v = wake(&app.0, &arch.0, true).unwrap();
    let raw = serde_json::to_string(&v).unwrap();
    assert!(raw.chars().count() <= 1_200, "{}", raw.chars().count());
    let outline = v["outline"].as_str().unwrap();
    assert!(outline.chars().count() <= 1_200);
    assert!(outline.starts_with("COLDLEAF73"));
    let newest = rows(&nodes_file(&app.0))
        .last()
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(v["nodes"][0]["id"], newest);
    let block = ram::render(&ram::build(&empty_ctx()));
    assert!(!block.contains(outline), "prompt render contains the wake outline");
    assert!(!block.contains("COLDLEAF73"));
    let src = include_str!("../mod.rs");
    for sig in [
        "pub(crate) fn prompt_block",
        "pub(crate) fn wrap_line",
        "pub(crate) fn settle",
    ] {
        let body = fn_body(src, sig);
        assert!(!body.contains("cold_tree"), "{sig}");
        assert!(!body.contains("tree::"), "{sig}");
        assert!(!body.contains("memory/tree"), "{sig}");
    }
}

#[test]
fn zoom_returns_two_children_and_stops_at_the_caps() {
    let app = hold("zoom-app");
    let arch = hold("zoom-arch");
    let mut owned = vec![
        ("src-planned".into(), "planned X".into()),
        ("src-did".into(), "did Y".into()),
    ];
    for i in 2..8 {
        owned.push((format!("src-{i}"), format!("pad-{i}")));
    }
    let refs: Vec<(&str, &str)> = owned.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    seed(&arch.0, &refs);
    wake(&app.0, &arch.0, true).unwrap();
    let before = fs::read(leaves_file(&app.0)).unwrap();
    let nodes_before = fs::read(nodes_file(&app.0)).unwrap();
    let parent = rows(&nodes_file(&app.0))
        .into_iter()
        .find(|p| p["text"] == "planned X\ndid Y")
        .unwrap();
    let id = parent["id"].as_str().unwrap();
    let z = zoom(&app.0, id, 1, true).unwrap();
    assert_eq!(z["found"], true);
    assert_eq!(z["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(z["nodes"][0]["id"], "lf-src-planned");
    assert_eq!(z["nodes"][0]["text"], "planned X");
    assert_eq!(z["nodes"][1]["id"], "lf-src-did");
    assert_eq!(z["nodes"][1]["text"], "did Y");
    let deep = zoom(&app.0, id, 4, true).unwrap();
    assert_eq!(deep["nodes"].as_array().unwrap().len(), 2);
    append(&arch.0, &line("src-later", "not-yet-a-leaf")).unwrap();
    let again = zoom(&app.0, id, 1, true).unwrap();
    assert_eq!(again["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read(leaves_file(&app.0)).unwrap(), before);
    assert_eq!(fs::read(nodes_file(&app.0)).unwrap(), nodes_before);

    let tiny_app = hold("tiny-app");
    let tiny_arch = hold("tiny-arch");
    let tiny: Vec<(String, String)> = (0..64).map(|i| (format!("t{i}"), "a".into())).collect();
    let tiny_refs: Vec<(&str, &str)> = tiny.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    seed(&tiny_arch.0, &tiny_refs);
    wake(&tiny_app.0, &tiny_arch.0, true).unwrap();
    let top = rows(&nodes_file(&tiny_app.0))
        .last()
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let all = descendant_count(&tiny_app.0, &top);
    assert!(all > 16, "descendants {all}");
    let capped = zoom(&tiny_app.0, &top, 8, true).unwrap();
    let got = capped["nodes"].as_array().unwrap();
    assert_eq!(got.len(), 16, "node cap");
    let chars: usize = got
        .iter()
        .map(|n| n["text"].as_str().unwrap().chars().count())
        .sum();
    assert!(chars <= 4_000);
    assert!(serde_json::to_string(&capped).unwrap().chars().count() <= 4_000);

    let fat_app = hold("fat-app");
    let fat_arch = hold("fat-arch");
    let fat: Vec<(String, String)> = (0..64)
        .map(|i| (format!("f{i}"), "R".repeat(400)))
        .collect();
    let fat_refs: Vec<(&str, &str)> = fat.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    seed(&fat_arch.0, &fat_refs);
    wake(&fat_app.0, &fat_arch.0, true).unwrap();
    let fat_top = rows(&nodes_file(&fat_app.0))
        .last()
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let fat_all = descendant_count(&fat_app.0, &fat_top);
    let fat_zoom = zoom(&fat_app.0, &fat_top, 8, true).unwrap();
    let fat_nodes = fat_zoom["nodes"].as_array().unwrap();
    let fat_chars: usize = fat_nodes
        .iter()
        .map(|n| n["text"].as_str().unwrap().chars().count())
        .sum();
    assert!(fat_nodes.len() <= 16);
    assert!(fat_nodes.len() < 16, "char cap should bind before 16 nodes");
    assert!(fat_nodes.len() >= 2);
    assert!(fat_chars <= 4_000);
    assert!(fat_all > fat_nodes.len());
    assert!(serde_json::to_string(&fat_zoom).unwrap().chars().count() <= 4_000);
}
