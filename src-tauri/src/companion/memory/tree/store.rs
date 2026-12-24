//! Append-only clips. Leaves are archive lines cut at 512 bytes on a char
//! boundary. A parent is that same cut of `left`, a newline, and `right`.
//! Rows are never rewritten.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::super::ensure_dir;

const CLIP_BYTES: usize = 512;
const PAIR_AT: usize = 8;
const WAKE_CHARS: usize = 1_200;
const ZOOM_CHARS: usize = 4_000;
const ZOOM_NODES: usize = 16;

#[derive(Clone, Serialize, Deserialize)]
struct LeafLine {
    id: String,
    t0: String,
    t1: String,
    src_ref: String,
    kind: String,
    text: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct ParentLine {
    id: String,
    t0: String,
    t1: String,
    kind: String,
    text: String,
    children: [String; 2],
}

#[derive(Clone)]
struct Piece {
    text: String,
    t0: String,
    t1: String,
}

#[derive(Clone)]
struct Rec {
    id: String,
    text: String,
    level: u32,
    seq: u64,
    children: Vec<String>,
}

#[derive(Clone)]
struct View {
    id: String,
    text: String,
}

fn tree_dir(app_data: &Path) -> PathBuf {
    app_data.join("memory").join("tree")
}

fn leaves_path(app_data: &Path) -> PathBuf {
    tree_dir(app_data).join("leaves.jsonl")
}

fn nodes_path(app_data: &Path) -> PathBuf {
    tree_dir(app_data).join("nodes.jsonl")
}

fn clip_bytes(text: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    out
}

fn clip_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn json_chars(v: &Value) -> usize {
    serde_json::to_string(v)
        .map(|s| s.chars().count())
        .unwrap_or(usize::MAX)
}

fn off() -> Value {
    json!({ "enabled": false })
}

fn append_line(path: &Path, body: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    let mut opts = OpenOptions::new();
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
        let mut p = fs::metadata(path)?.permissions();
        p.set_mode(0o600);
        let _ = fs::set_permissions(path, p);
    }
    f.write_all(body.as_bytes())?;
    if !body.ends_with('\n') {
        f.write_all(b"\n")?;
    }
    f.flush()?;
    Ok(())
}

fn read_jsonl<T: DeserializeOwned>(path: &Path) -> io::Result<Vec<T>> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(row) = serde_json::from_str::<T>(line) {
            out.push(row);
        }
    }
    Ok(out)
}

fn read_leaves(path: &Path) -> Result<Vec<LeafLine>, String> {
    read_jsonl(path).map_err(|e| format!("read {}: {e}", path.display()))
}

fn read_parents(path: &Path) -> Result<Vec<ParentLine>, String> {
    read_jsonl(path).map_err(|e| format!("read {}: {e}", path.display()))
}

fn pieces_of(leaves: &[LeafLine], parents: &[ParentLine]) -> HashMap<String, Piece> {
    let mut m = HashMap::new();
    for leaf in leaves {
        m.insert(
            leaf.id.clone(),
            Piece {
                text: leaf.text.clone(),
                t0: leaf.t0.clone(),
                t1: leaf.t1.clone(),
            },
        );
    }
    for parent in parents {
        m.insert(
            parent.id.clone(),
            Piece {
                text: parent.text.clone(),
                t0: parent.t0.clone(),
                t1: parent.t1.clone(),
            },
        );
    }
    m
}

fn levels_of(leaves: &[LeafLine], parents: &[ParentLine]) -> HashMap<String, u32> {
    let mut lv = HashMap::new();
    for leaf in leaves {
        lv.insert(leaf.id.clone(), 0);
    }
    for parent in parents {
        let a = lv.get(&parent.children[0]).copied().unwrap_or(0);
        let b = lv.get(&parent.children[1]).copied().unwrap_or(0);
        lv.insert(parent.id.clone(), 1 + a.max(b));
    }
    lv
}

fn load(app_data: &Path) -> Result<Vec<Rec>, String> {
    let leaves = read_leaves(&leaves_path(app_data))?;
    let parents = read_parents(&nodes_path(app_data))?;
    let lv = levels_of(&leaves, &parents);
    let mut rows = Vec::new();
    for (seq, leaf) in leaves.iter().enumerate() {
        rows.push(Rec {
            id: leaf.id.clone(),
            text: leaf.text.clone(),
            level: 0,
            seq: seq as u64,
            children: Vec::new(),
        });
    }
    let base = rows.len() as u64;
    for (i, parent) in parents.iter().enumerate() {
        rows.push(Rec {
            id: parent.id.clone(),
            text: parent.text.clone(),
            level: lv.get(&parent.id).copied().unwrap_or(1),
            seq: base + i as u64,
            children: parent.children.to_vec(),
        });
    }
    Ok(rows)
}

/// New archive lines become leaves. Eight or more unpaired rows at one
/// level become adjacent pairs. A second call appends nothing when every
/// source id is already a leaf.
fn ingest(app_data: &Path, archive: &Path) -> Result<(), String> {
    let leaf_file = leaves_path(app_data);
    let node_file = nodes_path(app_data);
    let mut leaves = read_leaves(&leaf_file)?;
    let mut parents = read_parents(&node_file)?;
    let mut seen: HashSet<String> = leaves.iter().map(|l| l.src_ref.clone()).collect();
    for line in crate::mouth_archive::tail(archive, usize::MAX, None) {
        let src = line.id.trim();
        if src.is_empty() || !seen.insert(src.to_string()) {
            continue;
        }
        let leaf = LeafLine {
            id: format!("lf-{src}"),
            t0: line.ts.clone(),
            t1: line.ts,
            src_ref: src.to_string(),
            kind: "clip".into(),
            text: clip_bytes(&line.text, CLIP_BYTES),
        };
        let body = serde_json::to_string(&leaf).map_err(|e| e.to_string())?;
        append_line(&leaf_file, &body).map_err(|e| format!("append leaf: {e}"))?;
        leaves.push(leaf);
    }
    for _ in 0..64 {
        let lv = levels_of(&leaves, &parents);
        let pieces = pieces_of(&leaves, &parents);
        let mut paired = HashSet::new();
        for parent in &parents {
            paired.insert(parent.children[0].clone());
            paired.insert(parent.children[1].clone());
        }
        let mut by_level: HashMap<u32, Vec<String>> = HashMap::new();
        for leaf in &leaves {
            if paired.contains(&leaf.id) {
                continue;
            }
            by_level.entry(0).or_default().push(leaf.id.clone());
        }
        for parent in &parents {
            if paired.contains(&parent.id) {
                continue;
            }
            let level = lv.get(&parent.id).copied().unwrap_or(0);
            by_level.entry(level).or_default().push(parent.id.clone());
        }
        let mut levels: Vec<u32> = by_level.keys().copied().collect();
        levels.sort_unstable();
        let mut progressed = false;
        for level in levels {
            let group = by_level.get(&level).map(Vec::as_slice).unwrap_or(&[]);
            if group.len() < PAIR_AT {
                continue;
            }
            let pairs = group.len() / 2;
            for i in 0..pairs {
                let left_id = &group[i * 2];
                let right_id = &group[i * 2 + 1];
                let left = pieces
                    .get(left_id)
                    .ok_or_else(|| format!("missing {left_id}"))?;
                let right = pieces
                    .get(right_id)
                    .ok_or_else(|| format!("missing {right_id}"))?;
                let joined = format!("{}\n{}", left.text, right.text);
                let parent = ParentLine {
                    id: format!("p-{}", parents.len() + 1),
                    t0: left.t0.clone(),
                    t1: right.t1.clone(),
                    kind: "clip".into(),
                    text: clip_bytes(&joined, CLIP_BYTES),
                    children: [left_id.clone(), right_id.clone()],
                };
                let body = serde_json::to_string(&parent).map_err(|e| e.to_string())?;
                append_line(&node_file, &body).map_err(|e| format!("append parent: {e}"))?;
                parents.push(parent);
            }
            progressed = true;
            break;
        }
        if !progressed {
            break;
        }
    }
    Ok(())
}

fn wake_value(nodes: &[View]) -> Value {
    let outline = nodes
        .iter()
        .map(|n| n.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let rows: Vec<Value> = nodes
        .iter()
        .map(|n| json!({ "id": n.id, "text": n.text }))
        .collect();
    json!({ "enabled": true, "outline": outline, "nodes": rows })
}

fn fit_wake(nodes: &[View]) -> Value {
    let mut kept = nodes.to_vec();
    loop {
        let v = wake_value(&kept);
        if json_chars(&v) <= WAKE_CHARS {
            return v;
        }
        if kept.len() > 1 {
            kept.pop();
            continue;
        }
        if kept.is_empty() {
            return wake_value(&[]);
        }
        let n = kept[0].text.chars().count();
        if n == 0 {
            kept.pop();
            continue;
        }
        kept[0].text = clip_chars(&kept[0].text, n - 1);
    }
}

fn top_views(rows: &[Rec]) -> Vec<View> {
    let Some(max) = rows.iter().map(|r| r.level).max() else {
        return Vec::new();
    };
    let mut top: Vec<&Rec> = rows.iter().filter(|r| r.level == max).collect();
    top.sort_by(|a, b| b.seq.cmp(&a.seq));
    top.into_iter()
        .map(|r| View {
            id: r.id.clone(),
            text: r.text.clone(),
        })
        .collect()
}

fn zoom_value(id: &str, found: bool, nodes: &[View]) -> Value {
    let rows: Vec<Value> = nodes
        .iter()
        .map(|n| json!({ "id": n.id, "text": n.text }))
        .collect();
    json!({ "enabled": true, "found": found, "id": id, "nodes": rows })
}

fn fit_zoom(id: &str, found: bool, mut nodes: Vec<View>) -> Value {
    loop {
        let v = zoom_value(id, found, &nodes);
        if json_chars(&v) <= ZOOM_CHARS {
            return v;
        }
        if nodes.len() > 1 {
            nodes.pop();
            continue;
        }
        if nodes.is_empty() {
            return zoom_value(id, found, &[]);
        }
        let n = nodes[0].text.chars().count();
        if n == 0 {
            nodes.pop();
            continue;
        }
        nodes[0].text = clip_chars(&nodes[0].text, n - 1);
    }
}

fn walk(rows: &[Rec], id: &str, n: usize) -> (bool, Vec<View>) {
    let Some(start) = rows.iter().find(|r| r.id == id) else {
        return (false, Vec::new());
    };
    if n == 0 {
        return (true, Vec::new());
    }
    let mut by_id: HashMap<&str, &Rec> = HashMap::new();
    for row in rows {
        by_id.insert(row.id.as_str(), row);
    }
    let mut q = VecDeque::new();
    for child in &start.children {
        q.push_back((child.clone(), 1usize));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut chars = 0usize;
    while let Some((cid, depth)) = q.pop_front() {
        if depth > n || !seen.insert(cid.clone()) {
            continue;
        }
        let Some(node) = by_id.get(cid.as_str()) else {
            continue;
        };
        if out.len() >= ZOOM_NODES {
            break;
        }
        let add = node.text.chars().count();
        if !out.is_empty() && chars + add > ZOOM_CHARS {
            break;
        }
        let text = if add > ZOOM_CHARS {
            clip_chars(&node.text, ZOOM_CHARS)
        } else {
            node.text.clone()
        };
        chars += text.chars().count();
        if depth < n {
            for child in &node.children {
                q.push_back((child.clone(), depth + 1));
            }
        }
        out.push(View {
            id: node.id.clone(),
            text,
        });
    }
    (true, out)
}

pub(crate) fn wake(app_data: &Path, archive: &Path, enabled: bool) -> Result<Value, String> {
    if !enabled {
        return Ok(off());
    }
    ingest(app_data, archive)?;
    let rows = load(app_data)?;
    Ok(fit_wake(&top_views(&rows)))
}

pub(crate) fn zoom(app_data: &Path, id: &str, n: usize, enabled: bool) -> Result<Value, String> {
    if !enabled {
        return Ok(off());
    }
    let rows = load(app_data)?;
    let (found, nodes) = walk(&rows, id, n);
    Ok(fit_zoom(id, found, nodes))
}
