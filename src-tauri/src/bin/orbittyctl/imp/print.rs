use super::parse::Opts;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[path = "../../../agents/seat_phrase.rs"]
mod seat_phrase;

pub(crate) fn default_bundle_support_id_for_exe(exe: &Path) -> String {
    const FALLBACK: &str = "space.orbitty.mac";
    let Some(parent) = exe.parent() else {
        return FALLBACK.to_string();
    };
    let plist = parent.join("..").join("Info.plist");
    let Ok(body) = std::fs::read_to_string(plist) else {
        return FALLBACK.to_string();
    };
    let Some(id) = cf_bundle_identifier(&body) else {
        return FALLBACK.to_string();
    };
    support_id_from_bundle_id(&id)
}

fn cf_bundle_identifier(plist: &str) -> Option<String> {
    let key = "<key>CFBundleIdentifier</key>";
    let at = plist.find(key)?;
    let after = plist[at + key.len()..].trim_start();
    let after = after.strip_prefix("<string>")?;
    let end = after.find("</string>")?;
    let id = after[..end].trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

fn support_id_from_bundle_id(id: &str) -> String {
    const FALLBACK: &str = "space.orbitty.mac";
    if id.is_empty() || id.contains('/') || id.contains("..") {
        return FALLBACK.to_string();
    }
    match id {
        "space.orbitty.alpha" => id.to_string(),
        "space.orbitty.mac.nightly" | "space.orbitty.mac" => FALLBACK.to_string(),
        other if other.starts_with("space.orbitty.") => other.to_string(),
        _ => FALLBACK.to_string(),
    }
}

pub(crate) fn default_sock() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    let id = std::env::current_exe()
        .ok()
        .map(|p| default_bundle_support_id_for_exe(&p))
        .unwrap_or_else(|| "space.orbitty.mac".into());
    PathBuf::from(home)
        .join("Library/Application Support")
        .join(id)
        .join("control.sock")
}

pub(crate) fn sock_path(o: &Opts) -> PathBuf {
    if let Some(p) = &o.sock {
        return p.clone();
    }
    if let Ok(p) = std::env::var("ORBITTY_CONTROL_SOCK") {
        let p = p.trim().to_string();
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    default_sock()
}

/// Token precedence: --token flag, then env, then control.token next to
/// the socket in use.
pub(crate) fn token(o: &Opts, sock: &Path) -> Option<String> {
    if let Some(t) = &o.token {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    if let Ok(t) = std::env::var("ORBITTY_CONTROL_TOKEN") {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    sock.parent().and_then(|dir| {
        std::fs::read_to_string(dir.join("control.token"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    })
}

/// Local calendar day for a stored due stamp (seconds) — ctl-local, no
/// network, same noon the board stores.
fn local_day(at: f64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(at as i64, 0)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "?".to_string())
}

pub(crate) fn print_gate(data: &Value) {
    let armed = data["armed"].as_bool().unwrap_or(false);
    let frozen = data["frozen"].as_bool().unwrap_or(false);
    println!(
        "gate {} · freeze {} · chatter {} · stop {}",
        if armed { "armed" } else { "disarmed" },
        if frozen { "on" } else { "off" },
        data["chatterHeld"].as_u64().unwrap_or(0),
        data["stopHonored"].as_u64().unwrap_or(0)
    );
}

fn format_synced_calendars(calendars: &[Value]) -> String {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for c in calendars {
        let title = c["title"].as_str().unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let source = c["source"].as_str().unwrap_or("").trim();
        let source = if source.is_empty() {
            "Other".to_string()
        } else {
            source.to_string()
        };
        if let Some((_, titles)) = groups.iter_mut().find(|(s, _)| s == &source) {
            titles.push(title.to_string());
        } else {
            groups.push((source, vec![title.to_string()]));
        }
    }
    groups
        .into_iter()
        .map(|(src, titles)| format!("{src}: {}", titles.join(", ")))
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(crate) fn format_brain(data: &Value) -> String {
    let mut lines = Vec::new();
    let season = data["season"].as_str().unwrap_or("").trim();
    lines.push("Season:".to_string());
    if season.is_empty() {
        lines.push("  (no season)".into());
    } else {
        for line in season.lines() {
            lines.push(format!("  {line}"));
        }
    }
    let cal_st = data["calendar"]["status"].as_str().unwrap_or("unavailable");
    if cal_st == "authorized" {
        let n = data["calendar"]["calendarCount"]
            .as_u64()
            .or_else(|| {
                data["calendar"]["calendarCount"]
                    .as_i64()
                    .and_then(|i| u64::try_from(i).ok())
            });
        let m = data["calendar"]["sourceCount"].as_u64().or_else(|| {
            data["calendar"]["sourceCount"]
                .as_i64()
                .and_then(|i| u64::try_from(i).ok())
        });
        if let (Some(n), Some(m)) = (n, m) {
            lines.push(format!("Calendar: authorized ({n} calendars, {m} sources)"));
        } else {
            lines.push("Calendar: authorized".into());
        }
        if let Some(arr) = data["calendar"]["calendars"].as_array() {
            if !arr.is_empty() {
                let synced = format_synced_calendars(arr);
                if !synced.is_empty() {
                    lines.push(format!("  Synced: {synced}"));
                }
            }
        }
        if let Some(arr) = data["calendar"]["events"].as_array() {
            if arr.is_empty() {
                lines.push("  (no upcoming events)".into());
            }
            for ev in arr.iter().take(8) {
                let title = ev["title"].as_str().unwrap_or("event");
                lines.push(format!("  - {title}"));
            }
        }
    } else if cal_st == "not_determined" || cal_st == "denied" {
        lines.push("Calendar: not connected".into());
    } else {
        lines.push(format!("Calendar: {cal_st}"));
    }
    lines.push("VIP check-ins:".into());
    let vips = data
        .pointer("/runway/vips")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let due: Vec<_> = vips
        .iter()
        .filter(|v| {
            matches!(v["status"].as_str(), Some("overdue") | Some("due-soon"))
        })
        .collect();
    if due.is_empty() {
        lines.push("  (none due)".into());
    } else {
        for v in due {
            let name = v["name"].as_str().unwrap_or("VIP");
            let st = v["status"].as_str().unwrap_or("");
            lines.push(format!("  - {name} ({st})"));
        }
    }
    lines.push("Promises:".into());
    let promises = data
        .pointer("/runway/promises")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if promises.is_empty() {
        lines.push("  (none open)".into());
    } else {
        for p in promises {
            let text = p["text"].as_str().unwrap_or("");
            lines.push(format!("  - {text}"));
        }
    }
    let active = data["board"]["activeCards"].as_u64().unwrap_or(0);
    let needed = data["board"]["openNeeded"].as_u64().unwrap_or(0);
    lines.push(format!("Board: {active} active · {needed} Needed"));
    lines.push("Mirror-vs-Drift:".into());
    if let Some(notes) = data["mirrorVsDrift"]["notes"].as_array() {
        if notes.is_empty() {
            lines.push("  (quiet)".into());
        }
        for n in notes {
            if let Some(s) = n.as_str() {
                lines.push(format!("  {s}"));
            }
        }
    } else {
        lines.push("  (quiet)".into());
    }
    lines.join("\n")
}

fn print_brain(data: &Value) {
    println!("{}", format_brain(data));
}

pub(crate) fn print_human(tool: &str, data: &Value) {
    match tool {
        "brain.read" => print_brain(data),
        "app.status" => {
            let trusted = data["ax"]["trusted"].as_bool().unwrap_or(false);
            println!(
                "Orbitty up · socket ok · AX {}",
                if trusted { "trusted" } else { "NOT trusted" }
            );
            if !trusted {
                println!("  grant: System Settings → Privacy & Security → Accessibility");
            }
        }
        "app.accessibility_status" => {
            println!("trusted:  {}", data["trusted"].as_bool().unwrap_or(false));
            println!("bundle:   {}", data["bundlePath"].as_str().unwrap_or(""));
            let s = data["signingLine"].as_str().unwrap_or("");
            if !s.is_empty() {
                println!("signing:  {s}");
            }
        }
        "windows.list" => {
            let Some(arr) = data.as_array() else {
                return;
            };
            if arr.is_empty() {
                println!("(no windows)");
            }
            for w in arr {
                let id = w["id"].as_str().unwrap_or("?");
                let app = w["appName"].as_str().unwrap_or("?");
                let title = w["title"].as_str().unwrap_or("");
                let mut marks = String::new();
                if w["isFrontmost"].as_bool().unwrap_or(false) {
                    marks.push_str(" [frontmost]");
                }
                if w["isMinimized"].as_bool().unwrap_or(false) {
                    marks.push_str(" [minimized]");
                }
                if title.is_empty() {
                    println!("{id}  {app}{marks}");
                } else {
                    println!("{id}  {app} — {title}{marks}");
                }
            }
        }
        "windows.focus" => println!("focused"),
        "windows.minimize" => println!("minimized"),
        "windows.restore" => println!("restored"),
        "windows.close" => println!("close pressed"),
        "companion.open" => println!("companion open"),
        "kanban.open" => println!("kanban open"),
        "stars.open" => println!("stars open"),
        "companion.send" => println!("{}", data["reply"].as_str().unwrap_or("")),
        "companion.agents" => {
            let sel = data["selected"].as_str().unwrap_or("");
            if let Some(arr) = data["agents"].as_array() {
                for a in arr {
                    let n = a.as_str().unwrap_or("");
                    println!("{} {}", if n == sel { "*" } else { " " }, n);
                }
            }
        }
        "companion.set_agent" => println!("agent: {}", data.as_str().unwrap_or("")),
        "companion.harnesses" => {
            let id = data["id"].as_str().unwrap_or("");
            let source = data["source"].as_str().unwrap_or("");
            if id.is_empty() {
                println!("harness: (unset)");
            } else {
                println!("harness: {id} ({source})");
            }
            if data["envOverride"].as_bool() == Some(true) {
                println!("set by ORBITTY_COMPANION_BACKEND");
            }
            if let Some(arr) = data["choices"].as_array() {
                for c in arr {
                    let cid = c["id"].as_str().unwrap_or("");
                    let mark = if c["present"].as_bool().unwrap_or(false) {
                        "present"
                    } else {
                        "absent"
                    };
                    println!("  {cid}  {mark}");
                }
            }
        }
        "companion.set_backend" => {
            let msg = data["message"].as_str().unwrap_or("");
            if msg.is_empty() {
                println!("harness: {}", data["backend"].as_str().unwrap_or(""));
            } else {
                println!("{msg}");
            }
        }
        "companion.route" => {
            println!("route: {}", data["route"].as_str().unwrap_or(""));
            println!(
                "backend: {} ({})",
                data["backend"].as_str().unwrap_or(""),
                data["source"].as_str().unwrap_or("")
            );
            if let Some(arr) = data["lanes"].as_array() {
                let lanes: Vec<&str> = arr.iter().filter_map(|v| v.as_str()).collect();
                println!("lanes: {}", lanes.join(", "));
            }
        }
        "companion.play" => println!("playing: {}", data["played"].as_str().unwrap_or("")),
        "companion.mode" => println!("mode: {}", data.as_str().unwrap_or("")),
        "companion.free_mode" => println!(
            "free mode: {}",
            if data["freeMode"].as_bool() == Some(true) {
                "on"
            } else {
                "off"
            }
        ),
        "companion.note" => println!("noted ({})", data.as_str().unwrap_or("")),
        "companion.thin" => println!("{}", data.as_str().unwrap_or("thin")),
        "companion.now" => {
            if data.is_string() {
                println!("{}", data.as_str().unwrap_or(""));
            } else {
                println!("{}", serde_json::to_string_pretty(&data).unwrap_or_default());
            }
        }
        "companion.hack" => {
            let live = data["live"].as_bool().unwrap_or(false);
            let who = data["who"].as_str().unwrap_or("");
            match (live, who.is_empty()) {
                (true, false) => println!("hack: on ({who})"),
                (true, true) => println!("hack: on"),
                _ => println!("hack: off"),
            }
        }
        "packs.list" => {
            let Some(arr) = data.as_array() else {
                return;
            };
            if arr.is_empty() {
                println!("(no packs)");
            }
            for p in arr {
                let id = p["id"].as_str().unwrap_or("?");
                let name = p["name"].as_str().unwrap_or("");
                let frames = p["frameCount"].as_u64().unwrap_or(0);
                let warn = if p["warnLicense"].as_bool().unwrap_or(false) {
                    "  [no license]"
                } else {
                    ""
                };
                println!("{id}  {name} ({frames} frames){warn}");
            }
        }
        "sleeper.wake" => println!("{}", data.as_str().unwrap_or("")),
        "kanban.add" => println!(
            "added {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["title"].as_str().unwrap_or("")
        ),
        "kanban.move" => {
            println!(
                "{} → {}",
                data["id"].as_str().unwrap_or("?"),
                data["status"].as_str().unwrap_or("?")
            );
            if let Some(ids) = data.get("readyIds").and_then(|v| v.as_array()) {
                let list: Vec<&str> = ids.iter().filter_map(|v| v.as_str()).collect();
                println!("readyIds: {}", list.join(" "));
            }
        }
        // The reply is the card; notes
        // absent = cleared back to title-only.
        "kanban.notes" | "kanban.note_append" => {
            let id = data["id"].as_str().unwrap_or("?");
            match data["notes"].as_str().filter(|n| !n.is_empty()) {
                Some(n) => println!("notes {id} — {}", n.lines().next().unwrap_or("")),
                None => println!("notes cleared {id}"),
            }
        }
        "kanban.link" => {
            let id = data["id"].as_str().unwrap_or("?");
            let n = data["links"].as_array().map(|a| a.len()).unwrap_or(0);
            println!("links {id} — {n}");
        }
        "kanban.open_link" => {
            println!(
                "opened {} n={} {}",
                data["id"].as_str().unwrap_or("?"),
                data["n"].as_u64().unwrap_or(0),
                data["url"].as_str().unwrap_or("")
            );
        }
        // 61b board edits — one line, the field that moved.
        "kanban.nest" => println!(
            "nested {} under {}",
            data["id"].as_str().unwrap_or("?"),
            data["parentId"].as_str().unwrap_or("?")
        ),
        "kanban.unnest" => println!("unnested {}", data["id"].as_str().unwrap_or("?")),
        "kanban.title" => println!(
            "renamed {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["title"].as_str().unwrap_or("")
        ),
        "kanban.planet" => println!(
            "planet {} → {}",
            data["id"].as_str().unwrap_or("?"),
            match data["projectId"].as_str().unwrap_or("") {
                "" => "inbox".to_string(),
                p => p.to_string(),
            }
        ),
        "kanban.due" => {
            let id = data["id"].as_str().unwrap_or("?");
            match data["dueAt"].as_f64() {
                Some(at) => println!("due {id} — {}", local_day(at)),
                None => println!("due cleared {id}"),
            }
        }
        "kanban.tag" => {
            let ids: Vec<&str> = data["tagIds"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            println!(
                "tags {} — {}",
                data["id"].as_str().unwrap_or("?"),
                if ids.is_empty() { "none".to_string() } else { ids.join(" ") }
            );
        }
        "kanban.subtask" => {
            let subs = data["subtasks"].as_array().cloned().unwrap_or_default();
            let open = subs
                .iter()
                .filter(|s| s["done"].as_bool() != Some(true))
                .count();
            println!(
                "subtasks {} — {} ({} open)",
                data["id"].as_str().unwrap_or("?"),
                subs.len(),
                open
            );
        }
        "kanban.rating" => {
            let id = data["id"].as_str().unwrap_or("?");
            match data["rating"].as_u64() {
                Some(n) => println!("rated {id} — {n}/7"),
                None => println!("rating cleared {id}"),
            }
        }
        "needed.later" => println!("later {}", data["id"].as_str().unwrap_or("?")),
        "needed.skip" => println!("skipped {}", data["id"].as_str().unwrap_or("?")),
        "links.approvals" => {
            let arr = data.as_array().cloned().unwrap_or_default();
            if arr.is_empty() {
                println!("(no link approvals)");
            }
            for a in arr {
                println!(
                    "{}  {}",
                    a["kind"].as_str().unwrap_or("?"),
                    a["target"].as_str().unwrap_or("?")
                );
            }
        }
        "yard.status" => println!(
            "yard {}",
            if data["active"].as_bool().unwrap_or(false) {
                "out"
            } else {
                "in"
            }
        ),
        "soul.get" => {
            let body = data["soul"].as_str().unwrap_or("");
            if !data["exists"].as_bool().unwrap_or(false) {
                println!(
                    "(no soul.md yet for {})",
                    data["project"].as_str().unwrap_or("?")
                );
            } else if body.is_empty() {
                println!("soul {} — empty", data["project"].as_str().unwrap_or("?"));
            } else {
                print!("{body}");
                if !body.ends_with('\n') {
                    println!();
                }
            }
        }
        // Agent roster printers.
        "kanban.assign" => {
            let id = data["id"].as_str().unwrap_or("?");
            let title = data["title"].as_str().unwrap_or("");
            match data["agent"].as_str() {
                Some(a) => println!("assigned {id} — {title} → {a}"),
                None => println!("unassigned {id} — {title}"),
            }
        }
        "agent.list" => {
            let Some(arr) = data.as_array() else {
                return;
            };
            if arr.is_empty() {
                println!("(no agents)");
            }
            for a in arr {
                let id = a["id"].as_str().unwrap_or("?");
                let name = a["name"].as_str().unwrap_or("?");
                let harness = a["harness"].as_str().unwrap_or("?");
                let profile = a["profile"].as_str().unwrap_or("");
                let project = a["project"]
                    .as_str()
                    .or_else(|| a["projectId"].as_str())
                    .unwrap_or("—");
                let mut marks = String::new();
                if let Some(m) = a["model"].as_str().filter(|m| !m.is_empty()) {
                    marks.push_str(&format!(" model={m}"));
                }
                let md_n = a["mdPaths"].as_array().map(|x| x.len()).unwrap_or(0);
                if md_n > 0 {
                    marks.push_str(&format!(" md={md_n}"));
                }
                if a["extra"].as_str().is_some_and(|x| !x.is_empty()) {
                    marks.push_str(" +extra");
                }
                let prof = if profile.is_empty() {
                    String::new()
                } else {
                    format!("  {profile}")
                };
                println!("{id}  {name}  {harness}{prof}  → {project}{marks}");
            }
        }
        "agent.add" => {
            let id = data["id"].as_str().unwrap_or("?");
            let name = data["name"].as_str().unwrap_or("");
            match data["project"].as_str() {
                Some(p) => println!("added {id} — {name} on {p}"),
                None => println!("added {id} — {name}"),
            }
        }
        "agent.rm" => println!(
            "removed {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["name"].as_str().unwrap_or("")
        ),
        "agent.pin" => println!(
            "pinned {} — {} → {}",
            data["id"].as_str().unwrap_or("?"),
            data["name"].as_str().unwrap_or(""),
            data["project"].as_str().unwrap_or("?")
        ),
        "agent.pickup" => {
            if data["picked"].as_bool() == Some(true) {
                println!(
                    "picked {} — {} → doing",
                    data["cardId"].as_str().unwrap_or("?"),
                    data["title"].as_str().unwrap_or("")
                );
                if let Some(l) = data["launch"].as_str() {
                    println!("{l}");
                }
            } else {
                println!(
                    "nothing assigned to {} — no spawn",
                    data["agent"].as_str().unwrap_or("?")
                );
            }
        }
        "gate.status" => print_gate(data),
        "gate.inject" => {
            let kind = data["kind"].as_str().unwrap_or("?");
            let verdict = data["verdict"].as_str().unwrap_or("?");
            println!("{kind} → {verdict}");
            print_gate(&data["status"]);
        }
        "shift.status" => {
            let on = data["on"].as_bool().unwrap_or(false);
            let mode = data["mode"].as_str().unwrap_or("?");
            let live = data["runners"]["live"].as_u64().unwrap_or(0);
            let cap = data["runners"]["cap"].as_u64().unwrap_or(0);
            let ax = data["axTrusted"].as_bool().unwrap_or(false);
            println!(
                "shift {} · mode {mode} · runners {live}/{cap} · AX {}",
                if on { "on" } else { "off" },
                if ax { "trusted" } else { "NOT trusted" }
            );
            if let Some(runs) = data["runs"].as_array() {
                for r in runs {
                    let ghost = if r["ghost"].as_bool().unwrap_or(false) {
                        " ghost"
                    } else {
                        ""
                    };
                    println!(
                        "  {}  {}  {}{ghost}",
                        r["state"].as_str().unwrap_or("?"),
                        r["cardId"].as_str().unwrap_or("?"),
                        r["title"].as_str().unwrap_or("")
                    );
                }
            }
            if let Some(next) = data["next"].as_array() {
                for n in next {
                    println!(
                        "  next {} — {} ({})",
                        n["agent"].as_str().unwrap_or("?"),
                        n["title"].as_str().unwrap_or(""),
                        n["cardId"].as_str().unwrap_or("?")
                    );
                }
            }
        }
        "shift.tick" => {
            let parked = data["parked"].as_array().map(|a| a.len()).unwrap_or(0);
            let escalated = data["escalated"].as_array().map(|a| a.len()).unwrap_or(0);
            let picked = data["picked"].as_array().map(|a| a.len()).unwrap_or(0);
            println!("tick · parked {parked} · stuck {escalated} · picked {picked}");
            if let Some(notes) = data["notes"].as_array() {
                for n in notes {
                    if let Some(s) = n.as_str() {
                        println!("  {s}");
                    }
                }
            }
        }
        "shift.on" => println!(
            "shift on{}",
            if data["tick"].is_object() {
                " · ticked"
            } else {
                ""
            }
        ),
        "shift.off" => println!("shift off"),
        "relay.status" => {
            let on = data["on"].as_bool().unwrap_or(false);
            let url = data["url"].as_str().unwrap_or("").trim();
            let replica = if url.is_empty() {
                "local only"
            } else {
                url
            };
            println!(
                "private relay {} · replica {replica}",
                if on { "on" } else { "off" }
            );
        }
        "relay.replica" => {
            let url = data["url"].as_str().unwrap_or("").trim();
            if url.is_empty() {
                println!("replica cleared — local only");
            } else {
                println!("replica {url}");
            }
        }
        "project.add" => println!(
            "added {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["name"].as_str().unwrap_or("")
        ),
        "project.rm" => println!(
            "removed {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["name"].as_str().unwrap_or("")
        ),
        "project.rename" => println!(
            "renamed {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["name"].as_str().unwrap_or("")
        ),
        "action.list" => {
            let Some(arr) = data.as_array() else {
                return;
            };
            if arr.is_empty() {
                println!("(no actions)");
            }
            for a in arr {
                let id = a["id"].as_str().unwrap_or("?");
                let name = a["name"].as_str().unwrap_or("?");
                let combo = a["combo"].as_str().unwrap_or("—");
                let cmd = a["command"].as_str().unwrap_or("");
                let mark = if a["status"].as_str() == Some("conflict") {
                    "  [conflict]"
                } else {
                    ""
                };
                println!("{id}  {name}  {combo}  {cmd}{mark}");
            }
        }
        "action.add" => println!(
            "added {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["name"].as_str().unwrap_or("")
        ),
        "action.rm" => println!("removed {}", data["id"].as_str().unwrap_or("?")),
        "action.run" => {
            let ok = data["ok"].as_bool().unwrap_or(false);
            let head = if ok {
                "done".to_string()
            } else {
                format!(
                    "exit {}",
                    data["code"]
                        .as_i64()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "?".into())
                )
            };
            println!("{head}");
            for s in ["stdout", "stderr"]
                .into_iter()
                .filter_map(|k| data[k].as_str())
                .filter(|s| !s.is_empty())
            {
                println!("{s}");
            }
        }
        "needed.open" => println!(
            "needed {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["title"].as_str().unwrap_or("")
        ),
        "needed.answer" => println!(
            "answered {} — {}",
            data["id"].as_str().unwrap_or("?"),
            data["title"].as_str().unwrap_or("")
        ),
        "log.append" => {
            if data["skipped"].as_bool() == Some(true) {
                println!("log append skipped (local log unavailable — not an error)");
            } else {
                println!("logged {}", data["id"].as_str().unwrap_or("?"));
            }
        }
        "flags.list" => {
            let Some(arr) = data.as_array() else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(data).unwrap_or_else(|_| "null".into())
                );
                return;
            };
            for row in arr {
                let id = row["id"].as_str().unwrap_or("?");
                let on = if row["on"].as_bool().unwrap_or(false) {
                    "on"
                } else {
                    "off"
                };
                let source = row["source"].as_str().unwrap_or("");
                let stale = if row["stale"].as_bool().unwrap_or(false) {
                    " stale"
                } else {
                    ""
                };
                println!("{id}  {on}  {source}{stale}");
            }
        }
        "flags.set" => {
            let id = data["id"].as_str().unwrap_or("?");
            let on = if data["on"].as_bool().unwrap_or(false) {
                "on"
            } else {
                "off"
            };
            let source = data["source"].as_str().unwrap_or("");
            println!("{id}  {on}  {source}");
        }
        "flags.auto" => {
            let on = if data["auto"].as_bool().unwrap_or(false) {
                "on"
            } else {
                "off"
            };
            println!("flags auto {on}");
        }
        "wake.list" | "wake.inbox" | "wake.resume" => {
            let lines = data.get("lines").or_else(|| data.get("subs")).and_then(|v| v.as_array());
            let n = lines.map(|a| a.len()).unwrap_or(0);
            println!("{n}");
        }
        "wake.status" | "wake.alarm" => {
            let active = data["active"].as_bool().unwrap_or(false);
            let at = data["at"].as_str().unwrap_or("null");
            let unacked = data["unacked"].as_u64().unwrap_or(0);
            println!("active={active} at={at} unacked={unacked}");
            if data["seq_ok"].as_bool() == Some(false) {
                if let Some(w) = data["seq_warn"].as_str().filter(|s| !s.is_empty()) {
                    println!("{w}");
                }
            }
        }
        "wake.subscribe" => {
            println!(
                "subscribed {} {}",
                data["id"].as_str().unwrap_or("?"),
                data["seat"].as_str().unwrap_or("")
            );
        }
        "wake.ack" | "wake.unsubscribe" | "wake.emit" => {
            println!("{}", serde_json::to_string(data).unwrap_or_else(|_| "ok".into()));
        }
        "seat.outcomes" => {
            if data.get("enabled").and_then(Value::as_bool) != Some(true) {
                println!("off");
                return;
            }
            let Some(seats) = data.get("seats").and_then(Value::as_array) else {
                return;
            };
            for seat in seats {
                let raw = seat.get("seat").and_then(Value::as_str).unwrap_or("");
                let card = raw.strip_prefix("agent:").unwrap_or(raw);
                let state = seat.get("state").and_then(Value::as_str).unwrap_or("");
                let line = seat.get("line").and_then(Value::as_str).unwrap_or("");
                println!("{card} {}", seat_phrase::phrase_from_state(state, line));
            }
        }
        "herdr.status" => {
            if let Some(line) = data["line"].as_str().filter(|s| !s.is_empty()) {
                println!("{line}");
            } else {
                let source = data["source"].as_str().unwrap_or("fallback");
                let version = data["version"].as_str().unwrap_or("");
                if data["up"].as_bool() == Some(true) {
                    println!("up/source={source} {version}");
                } else {
                    println!("unknown/source={source} {version}");
                }
            }
        }
        "herdr.peek" => {
            let status = data["status"].as_str().unwrap_or("unknown");
            let text = data["text"].as_str().unwrap_or("");
            println!("{status}");
            if !text.is_empty() {
                println!("{text}");
            }
        }
        "herdr.jump" => {
            if data["ok"].as_bool() == Some(true) {
                println!("Opened the terminal.");
            } else {
                println!(
                    "{}",
                    data["reason"].as_str().unwrap_or("Couldn't open the terminal.")
                );
            }
        }
        // state.get and anything else: pretty JSON is the honest human view.
        _ => println!(
            "{}",
            serde_json::to_string_pretty(data).unwrap_or_else(|_| "null".into())
        ),
    }
}

#[cfg(test)]
mod bundle_id_tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fake_bundle_exe(root: &Path, bin: &str, bundle_id: &str) -> PathBuf {
        let macos = root.join("Orbitty.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        let exe = macos.join(bin);
        fs::write(&exe, b"").unwrap();
        fs::write(
            root.join("Orbitty.app/Contents/Info.plist"),
            format!(
                "<?xml version=\"1.0\"?>\n<plist><dict>\n<key>CFBundleIdentifier</key>\n<string>{bundle_id}</string>\n</dict></plist>\n"
            ),
        )
        .unwrap();
        exe
    }

    #[test]
    fn bundle_plist_maps_alpha_nightly_and_bare_exe() {
        let root = std::env::temp_dir().join(format!(
            "orbittyctl-bundle-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&root).unwrap();
        let home = Path::new("/x");
        let alpha = fake_bundle_exe(&root, "orbittyctl", "space.orbitty.alpha");
        let id = default_bundle_support_id_for_exe(&alpha);
        assert_eq!(id, "space.orbitty.alpha");
        let sock = home
            .join("Library/Application Support")
            .join(&id)
            .join("control.sock");
        assert_eq!(
            sock,
            Path::new("/x/Library/Application Support/space.orbitty.alpha/control.sock")
        );
        for bundle in ["space.orbitty.mac.nightly", "space.orbitty.mac"] {
            let exe = fake_bundle_exe(&root, "orbittyctl", bundle);
            let id = default_bundle_support_id_for_exe(&exe);
            assert_eq!(id, "space.orbitty.mac", "{bundle}");
            let sock = home
                .join("Library/Application Support")
                .join(&id)
                .join("control.sock");
            assert_eq!(
                sock,
                Path::new("/x/Library/Application Support/space.orbitty.mac/control.sock")
            );
        }
        let bare = root.join("orbittyctl");
        fs::write(&bare, b"").unwrap();
        assert_eq!(
            default_bundle_support_id_for_exe(&bare),
            "space.orbitty.mac"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
