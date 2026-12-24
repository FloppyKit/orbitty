use super::parse::{
    Opts, need_flag, need_id, need_int, on_off, opt, opt_pos_int, payload, put_opt, put_raw,
};
use super::usage::USAGE;
use serde_json::{json, Value};

#[path = "../../../companion/memory/score.rs"]
mod gate_score;

/// Words → (tool, args). Only the v0 tool list exists.
pub(crate) fn tool_call(o: &Opts) -> Result<(&'static str, Value), String> {
    let w: Vec<&str> = o.words.iter().map(String::as_str).collect();
    match w.as_slice() {
        ["status"] => Ok(("app.status", json!({}))),
        ["brain"] => Ok(("brain.read", json!({}))),
        ["brain", "season"] => {
            let text = opt(&o.text).or_else(|| {
                if o.tail.is_empty() {
                    None
                } else {
                    Some(o.tail.join(" "))
                }
            }).ok_or_else(|| "missing season text — orbittyctl brain season -- \"text\"".to_string())?;
            Ok(("brain.season_set", json!({ "text": text })))
        }
        ["brain", "vip", "add"] => {
            let name = need_flag(&o.name, "--name")?;
            let mut a = json!({ "name": name });
            put_opt(&mut a, "id", &o.id);
            put_opt(&mut a, "note", &o.notes);
            if let Some(d) = opt_pos_int(&o.n, "--days")? {
                a["cadenceDays"] = json!(d);
            }
            Ok(("brain.vip_upsert", a))
        }
        ["brain", "vip", "touch"] => {
            let mut a = json!({});
            match (opt(&o.id), opt(&o.name)) {
                (Some(id), _) => a["id"] = json!(id),
                (None, Some(name)) => a["name"] = json!(name),
                (None, None) => {
                    return Err("brain vip touch needs --id or --name".into());
                }
            }
            Ok(("brain.vip_touch", a))
        }
        ["brain", "vip", "rm"] => {
            let mut a = json!({});
            match (opt(&o.id), opt(&o.name)) {
                (Some(id), _) => a["id"] = json!(id),
                (None, Some(name)) => a["name"] = json!(name),
                (None, None) => {
                    return Err("brain vip rm needs --id or --name".into());
                }
            }
            Ok(("brain.vip_rm", a))
        }
        ["brain", "promise", "add"] => {
            let text = opt(&o.text).or_else(|| {
                if o.tail.is_empty() {
                    None
                } else {
                    Some(o.tail.join(" "))
                }
            }).ok_or_else(|| "missing promise text — orbittyctl brain promise add -- \"text\"".to_string())?;
            let mut a = json!({ "text": text });
            put_opt(&mut a, "dueDay", &o.date);
            Ok(("brain.promise_add", a))
        }
        ["brain", "promise", "done"] => {
            let mut a = json!({});
            match (opt(&o.id), opt(&o.text)) {
                (Some(id), _) => a["id"] = json!(id),
                (None, Some(text)) => a["text"] = json!(text),
                (None, None) => {
                    return Err("brain promise done needs --id or --text".into());
                }
            }
            Ok(("brain.promise_done", a))
        }
        ["rail", "state"] => Ok(("rail.state", json!({}))),
        ["windows", "list"] => Ok(("windows.list", json!({}))),
        ["windows", "focus"] => Ok(("windows.focus", json!({ "id": need_id(o)? }))),
        ["windows", "minimize"] => Ok(("windows.minimize", json!({ "id": need_id(o)? }))),
        ["windows", "restore"] => Ok(("windows.restore", json!({ "id": need_id(o)? }))),
        ["windows", "close"] => Ok(("windows.close", json!({ "id": need_id(o)? }))),
        ["companion", "open"] => Ok(("companion.open", json!({}))),
        ["companion", "send"] => {
            let mut a = json!({ "line": payload(o)? });
            if let Some(p) = opt(&o.file) {
                a["path"] = json!(p);
            }
            Ok(("companion.send", a))
        }
        ["companion", "agents"] => Ok(("companion.agents", json!({}))),
        ["companion", "set-agent"] => {
            Ok(("companion.set_agent", json!({ "profile": payload(o)? })))
        }
        ["companion", "harnesses"] => Ok(("companion.harnesses", json!({}))),
        ["companion", "set-backend"] => {
            Ok(("companion.set_backend", json!({ "id": payload(o)? })))
        }
        ["companion", "route"] => {
            Ok(("companion.route", json!({ "line": payload(o)? })))
        }
        // `companion play nod` and `companion play -- nod` both land here.
        ["companion", "play", ..] => Ok(("companion.play", json!({ "clip": payload(o)? }))),
        // The bus verbs. Fail CLOSED on an unknown
        // mode client-side — a typo never reaches the app as a silent
        // spark. The server re-validates anyway.
        ["companion", "mode"] => {
            let m = payload(o)?;
            match m.as_str() {
                "spark" | "chat" | "work" | "hold" => {
                    Ok(("companion.mode", json!({ "mode": m })))
                }
                other => Err(format!(
                    "unknown mode {other:?} — spark | chat | work | hold"
                )),
            }
        }
        // the Free Mode switch — same
        // companion.* ACL as companion.mode. Fail CLOSED on an unknown
        // verb — a typo never flips the lane router.
        ["companion", "free-mode"] => {
            let v = payload(o)?;
            match v.as_str() {
                "on" => Ok(("companion.free_mode", json!({ "enabled": true }))),
                "off" => Ok(("companion.free_mode", json!({ "enabled": false }))),
                other => Err(format!("unknown free-mode state {other:?} — on | off")),
            }
        }
        ["companion", "note"] => {
            let mut a = json!({ "line": payload(o)? });
            if let Some(m) = opt(&o.mode) {
                match m.as_str() {
                    "spark" | "chat" | "work" | "hold" => a["mode"] = json!(m),
                    other => {
                        return Err(format!(
                            "unknown mode {other:?} — spark | chat | work | hold"
                        ))
                    }
                }
            }
            Ok(("companion.note", a))
        }
        ["companion", "thin"] => Ok(("companion.thin", json!({}))),
        ["companion", "archive-tail"] => {
            let n = o
                .n
                .as_deref()
                .unwrap_or("20")
                .parse::<u64>()
                .map_err(|_| "companion archive-tail: -n must be an integer".to_string())?;
            let mut a = json!({ "n": n });
            if let Some(d) = opt(&o.date) {
                a["date"] = json!(d);
            }
            Ok(("companion.archive_tail", a))
        }
        ["companion", "resets"] => {
            let n = o
                .n
                .as_deref()
                .unwrap_or("20")
                .parse::<u64>()
                .map_err(|_| "companion resets: -n must be an integer".to_string())?;
            Ok(("companion.resets", json!({ "n": n })))
        }
        ["companion", "roll"] => {
            let reason = opt(&o.reason).unwrap_or_default();
            if reason != "manual_test" {
                return Err(
                    "companion roll: --reason must be manual_test".into(),
                );
            }
            Ok(("companion.roll", json!({ "reason": "manual_test" })))
        }
        ["companion", "recall"] => {
            let mut a = json!({ "query": payload(o)? });
            if let Some(p) = opt(&o.planet) {
                a["planet"] = json!(p);
            }
            Ok(("companion.recall", a))
        }
        ["companion", "wake"] => Ok(("companion.wake", json!({}))),
        ["companion", "zoom", id, n] => {
            let n: u64 = n
                .parse()
                .map_err(|_| "companion zoom: n must be an integer".to_string())?;
            Ok(("companion.zoom", json!({ "id": id, "n": n })))
        }
        ["companion", "tags-propose"] => {
            let mut a = json!({ "names": payload(o)? });
            if let Some(p) = opt(&o.planet) {
                a["planet"] = json!(p);
            }
            Ok(("companion.tags_propose", a))
        }
        ["companion", "tags-accept"] => {
            let mut a = json!({});
            if let Some(p) = opt(&o.planet) {
                a["planet"] = json!(p);
            }
            Ok(("companion.tags_accept", a))
        }
        ["companion", "tags-unpin"] => {
            let name = opt(&o.name).ok_or("companion tags-unpin: need --name")?;
            let mut a = json!({ "name": name });
            if let Some(p) = opt(&o.planet) {
                a["planet"] = json!(p);
            }
            Ok(("companion.tags_unpin", a))
        }
        ["companion", "rule-set"] | ["companion", "rule_set"] => {
            let text = opt(&o.text).ok_or("companion rule-set: need --text")?;
            let mut a = json!({ "text": text });
            if let Some(id) = opt(&o.id) {
                a["id"] = json!(id);
            }
            Ok(("companion.rule_set", a))
        }
        ["companion", "rule-rm"] | ["companion", "rule_rm"] => {
            Ok(("companion.rule_rm", json!({ "id": need_id(o)? })))
        }
        ["companion", "rule-list"] | ["companion", "rule_list"] => {
            Ok(("companion.rule_list", json!({})))
        }
        ["companion", "rule-propose"] | ["companion", "rule_propose"] => {
            let mut a = json!({ "remove": o.remove });
            if let Some(text) = opt(&o.text) {
                a["text"] = json!(text);
            }
            if let Some(id) = opt(&o.id) {
                a["id"] = json!(id);
            }
            if let Some(p) = opt(&o.planet) {
                a["planet"] = json!(p);
            }
            Ok(("companion.rule_propose", a))
        }
        ["companion", "rule-accept"] | ["companion", "rule_accept"] => {
            Ok(("companion.rule_accept", json!({})))
        }
        ["companion", "get"] => Ok(("companion.get", json!({ "id": need_id(o)? }))),
        ["companion", "links"] => {
            let mut a = json!({ "id": need_id(o)? });
            if let Some(rel) = opt(&o.rel) {
                a["rel"] = json!(rel);
            }
            Ok(("companion.links", a))
        }
        ["companion", "now"] => {
            let p = payload(o).unwrap_or_default();
            if p.trim().is_empty() {
                Ok(("companion.now", json!({})))
            } else if p.trim().starts_with('{') {
                let v: Value = serde_json::from_str(&p)
                    .map_err(|e| format!("companion now JSON: {e}"))?;
                Ok(("companion.now", v))
            } else {
                Ok(("companion.now", json!({ "job": p })))
            }
        }
        // The dock LED flag. Fail CLOSED on an
        // unknown verb — a typo never leaves a stuck light. `--who` may
        // ride either side of `--` (after it, it's tail text we parse).
        // `--project` rides the same way — the
        // live agent's pinned planet, for the dest/planet menu glow.
        ["companion", "hack", ..] => {
            let p = payload(o)?;
            let mut toks = p.split_whitespace();
            let live = match toks.next().unwrap_or("") {
                "on" => true,
                "off" => false,
                other => return Err(format!("unknown hack state {other:?} — on | off")),
            };
            let mut who = opt(&o.who);
            let mut project = opt(&o.project);
            let mut rest = toks;
            while let Some(t) = rest.next() {
                if t == "--who" {
                    who = rest
                        .next()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                } else if let Some(v) = t.strip_prefix("--who=") {
                    who = Some(v.trim().to_string()).filter(|s| !s.is_empty());
                } else if t == "--project" {
                    project = rest
                        .next()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                } else if let Some(v) = t.strip_prefix("--project=") {
                    project = Some(v.trim().to_string()).filter(|s| !s.is_empty());
                }
            }
            let mut a = json!({ "live": live });
            if let Some(w) = who {
                a["who"] = json!(w);
            }
            if let Some(p) = project {
                a["projectId"] = json!(p);
            }
            Ok(("companion.hack", a))
        }
        ["kanban", "open"] => Ok(("kanban.open", json!({}))),
        // Write verbs. The server validates values
        // (status enums, unknown ids) and owns the honest errors.
        ["kanban", "add"] => {
            let mut a = json!({ "title": need_flag(&o.title, "--title")? });
            if let Some(p) = opt(&o.project) {
                a["projectId"] = json!(p);
            }
            if let Some(s) = opt(&o.status) {
                a["status"] = json!(s);
            }
            // Blank --notes = absent (none minted).
            if let Some(n) = opt(&o.notes) {
                a["notes"] = json!(n);
            }
            // 61b: mint the new todo already nested under another todo.
            if let Some(p) = opt(&o.on) {
                a["parent"] = json!(p);
            }
            if !o.links.is_empty() {
                let arr: Vec<Value> = o
                    .links
                    .iter()
                    .map(|(url, label)| {
                        let mut v = json!({ "url": url });
                        if let Some(l) = label {
                            v["label"] = json!(l);
                        }
                        v
                    })
                    .collect();
                a["links"] = json!(arr);
            }
            Ok(("kanban.add", a))
        }
        ["kanban", "link"] => {
            let id = need_id(o)?;
            let modes = [o.clear, o.rm.is_some(), o.add.is_some()]
                .into_iter()
                .filter(|on| *on)
                .count();
            if modes != 1 {
                return Err(
                    "kanban link: pass exactly one of --add URL, --rm URL, or --clear".into(),
                );
            }
            if o.clear {
                Ok(("kanban.link", json!({ "id": id, "clear": true })))
            } else if let Some(url) = o.rm.clone() {
                Ok(("kanban.link", json!({ "id": id, "rm": url })))
            } else {
                let mut a = json!({ "id": id, "add": o.add.clone().unwrap_or_default() });
                if let Some(l) = opt(&o.label) {
                    a["label"] = json!(l);
                }
                Ok(("kanban.link", a))
            }
        }
        ["kanban", "link-dep"] => Ok((
            "kanban.link_dep",
            json!({ "id": need_id(o)?, "blocker": need_flag(&o.on, "--on")? }),
        )),
        ["kanban", "unlink-dep"] => Ok((
            "kanban.unlink_dep",
            json!({ "id": need_id(o)?, "blocker": need_flag(&o.on, "--on")? }),
        )),
        ["kanban", "open-link"] => {
            let id = need_id(o)?;
            let mut a = json!({ "id": id });
            if let Some(n) = opt(&o.n) {
                let n: u64 = n
                    .parse()
                    .map_err(|_| format!("kanban open-link: --n must be an integer, got {n:?}"))?;
                a["n"] = json!(n);
            }
            if o.run {
                a["run"] = json!(true);
            }
            Ok(("kanban.open_link", a))
        }
        // Set/clear a card's one-line summary. The
        // text is the `--` payload; `-- ""` clears (payload keeps Some("")),
        // so the clear always reaches the server as an empty string.
        ["kanban", "notes"] if o.append => Ok((
            "kanban.note_append",
            json!({ "id": need_id(o)?, "line": payload(o)? }),
        )),
        ["kanban", "notes"] => Ok((
            "kanban.notes",
            json!({ "id": need_id(o)?, "notes": payload(o)? }),
        )),
        ["kanban", "move"] => Ok((
            "kanban.move",
            json!({ "id": need_id(o)?, "status": need_flag(&o.status, "--status")? }),
        )),
        ["verify", "close"] => Ok(("verify.close", json!({ "id": need_id(o)? }))),
        // Assign a card to an agent row (id or
        // name server-side). `--agent ""` unassigns — the flag itself is
        // required so a bare `kanban assign --id` never silently clears.
        ["kanban", "assign"] => {
            let id = need_id(o)?;
            match (o.agent.clone(), o.window.clone()) {
                (Some(agent), None) => Ok(("kanban.assign", json!({ "id": id, "agent": agent }))),
                (None, Some(window)) => Ok((
                    "kanban.assign_window",
                    json!({ "id": id, "windowId": window }),
                )),
                (Some(_), Some(_)) => Err(
                    "kanban assign: pass --agent or --window, not both".into(),
                ),
                (None, None) => Err(
                    "kanban assign: need --agent <agent> or --window <windowId> (pass empty \"\" to clear)".into(),
                ),
            }
        }
        // 61b: the board edits the drawer already had, on the same write
        // ACL as kanban.add. The other card is `--on`, the flag link-dep
        // already uses for "the other card"; parse.rs owns the flag table
        // and is not part of this unit, so no new flag is invented here.
        ["kanban", "nest"] => Ok((
            "kanban.nest",
            json!({ "id": need_id(o)?, "parent": need_flag(&o.on, "--on")? }),
        )),
        ["kanban", "unnest"] => Ok(("kanban.unnest", json!({ "id": need_id(o)? }))),
        // The new title is the `--` payload, like kanban notes.
        ["kanban", "title"] => Ok((
            "kanban.title",
            json!({ "id": need_id(o)?, "title": payload(o)? }),
        )),
        // An explicit empty --project is the inbox, so the raw value is kept.
        ["kanban", "planet"] => {
            let project = o.project.clone().ok_or_else(|| {
                "missing --project <planet> (pass empty \"\" for the inbox)".to_string()
            })?;
            Ok(("kanban.planet", json!({ "id": need_id(o)?, "projectId": project })))
        }
        // An explicit empty --date clears, so the raw value is kept.
        ["kanban", "due"] => {
            let date = o
                .date
                .clone()
                .ok_or_else(|| "missing --date YYYY-MM-DD (pass empty \"\" to clear)".to_string())?;
            Ok(("kanban.due", json!({ "id": need_id(o)?, "date": date })))
        }
        ["kanban", "tag"] => {
            let id = need_id(o)?;
            match (opt(&o.add), opt(&o.rm)) {
                (Some(tag), None) => Ok(("kanban.tag", json!({ "id": id, "add": tag }))),
                (None, Some(tag)) => Ok(("kanban.tag", json!({ "id": id, "rm": tag }))),
                _ => Err("kanban tag: pass exactly one of --add <tag> or --rm <tag>".into()),
            }
        }
        // A toggle is `kanban subtask toggle --id C --on <subtask id>`.
        ["kanban", "subtask", "toggle"] => Ok((
            "kanban.subtask",
            json!({ "id": need_id(o)?, "toggle": need_flag(&o.on, "--on")? }),
        )),
        ["kanban", "subtask"] => {
            let id = need_id(o)?;
            match (opt(&o.add), opt(&o.rm)) {
                (Some(title), None) => Ok(("kanban.subtask", json!({ "id": id, "add": title }))),
                (None, Some(sub)) => Ok(("kanban.subtask", json!({ "id": id, "rm": sub }))),
                _ => Err("kanban subtask: pass --add <title>, --rm <subtask id>, or `kanban subtask toggle --id C --on <subtask id>`".into()),
            }
        }
        // 62: one todo at a chosen place in its own column. --index N is 0 at
        // the top, --before CARD is just above that card, and exactly one of
        // the two is the move. The board's lane is the saved array order.
        ["kanban", "order"] => {
            let id = need_id(o)?;
            match (opt(&o.index), opt(&o.before)) {
                (Some(_), None) => Ok((
                    "kanban.order",
                    json!({ "id": id, "index": need_int(&o.index, "--index")? }),
                )),
                (None, Some(before)) => {
                    Ok(("kanban.order", json!({ "id": id, "before": before })))
                }
                _ => Err(
                    "kanban order: pass exactly one of --index N or --before <card>".into(),
                ),
            }
        }
        ["kanban", "rating"] => Ok((
            "kanban.rating",
            json!({ "id": need_id(o)?, "value": need_int(&o.value, "--value")? }),
        )),
        ["needed", "later"] => Ok(("needed.later", json!({ "id": need_id(o)? }))),
        ["needed", "skip"] => Ok(("needed.skip", json!({ "id": need_id(o)? }))),
        // 61b reads.
        ["links", "approvals"] => Ok(("links.approvals", json!({}))),
        ["yard", "status"] => Ok(("yard.status", json!({}))),
        ["soul", "get"] => Ok((
            "soul.get",
            json!({ "project": need_flag(&o.project, "--project")? }),
        )),
        // The agent roster. The harness is
        // required on add and fails CLOSED here — a typo never reaches
        // the app (the server re-validates anyway).
        ["agent", "list"] => Ok(("agent.list", json!({}))),
        ["agent", "add"] => {
            let h = need_flag(&o.harness, "--harness")?.to_ascii_lowercase();
            match h.as_str() {
                "cursor" | "goose" | "grok" | "hermes" | "pi" => {}
                other => {
                    return Err(format!(
                        "unknown harness {other:?} — cursor | goose | grok | hermes | pi"
                    ))
                }
            }
            let mut a = json!({
                "name": need_flag(&o.name, "--name")?,
                "harness": h,
            });
            if let Some(p) = opt(&o.profile) {
                a["profile"] = json!(p);
            }
            if let Some(m) = opt(&o.model) {
                a["model"] = json!(m);
            }
            if let Some(p) = opt(&o.permissions) {
                a["permissions"] = json!(p);
            }
            let mds: Vec<String> = o
                .md
                .iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            if !mds.is_empty() {
                a["mdPaths"] = json!(mds);
            }
            if let Some(x) = opt(&o.extra) {
                a["extra"] = json!(x);
            }
            if let Some(p) = opt(&o.project) {
                a["projectId"] = json!(p);
            }
            Ok(("agent.add", a))
        }
        ["agent", "rm"] => Ok(("agent.rm", json!({ "id": need_id(o)? }))),
        ["agent", "pin"] => Ok((
            "agent.pin",
            json!({ "id": need_id(o)?, "projectId": need_flag(&o.project, "--project")? }),
        )),
        // The handoff fallback. `--harness ""` clears, so the flag is
        // required but the value is kept raw (never trimmed to absent).
        // A non-empty name fails closed here, like agent add — a typo never
        // reaches the app (the server re-validates anyway).
        ["agent", "backup"] => {
            let harness = o.harness.clone().ok_or_else(|| {
                "agent backup: missing --harness <name> (pass empty \"\" to clear)".to_string()
            })?;
            let h = harness.trim().to_ascii_lowercase();
            match h.as_str() {
                "" | "cursor" | "goose" | "grok" | "hermes" | "pi" => {}
                other => {
                    return Err(format!(
                        "unknown harness {other:?} — cursor | goose | grok | hermes | pi (empty clears)"
                    ))
                }
            }
            Ok(("agent.backup", json!({ "id": need_id(o)?, "harness": h })))
        }
        // Move the card to another seat, or the row to its backupHarness.
        // No --to is the backup arm; an explicit empty --to is refused
        // here, because an empty agent would only unassign.
        ["agent", "handoff"] => {
            let mut a = json!({
                "id": need_id(o)?,
                "cardId": need_flag(&o.card, "--card")?,
            });
            if let Some(to) = o.to.clone() {
                if to.trim().is_empty() {
                    return Err(
                        "agent handoff: empty --to — pass an agent id/name, or drop --to to use the backupHarness"
                            .to_string(),
                    );
                }
                a["to"] = json!(to.trim());
            }
            Ok(("agent.handoff", a))
        }
        ["agent", "pickup"] => {
            let mut a = json!({});
            if let Some(id) = opt(&o.id) {
                a["id"] = json!(id);
            } else if let Some(n) = opt(&o.name) {
                a["name"] = json!(n);
            } else {
                return Err("missing --id <id> or --name <name>".to_string());
            }
            if let Some(c) = opt(&o.card) {
                a["cardId"] = json!(c);
            }
            Ok(("agent.pickup", a))
        }
        ["shift", "status"] => Ok(("shift.status", json!({}))),
        ["gate", "status"] => Ok(("gate.status", json!({}))),
        ["route", "table"] => Ok(("route.table", json!({}))),
        ["route", "classify"] => Ok(("route.classify", json!({ "line": payload(o)? }))),
        ["route", "run"] => {
            let mut a = json!({ "line": payload(o)? });
            if let Some(p) = opt(&o.pending) {
                a["pendingId"] = json!(p);
            }
            Ok(("route.run", a))
        }
        ["gate", "inject", kind] => Ok(("gate.inject", json!({ "kind": *kind }))),
        ["shift", "tick"] => Ok(("shift.tick", json!({}))),
        ["shift", "on"] => Ok(("shift.on", json!({}))),
        ["shift", "off"] => Ok(("shift.off", json!({}))),
        ["relay", "status"] => Ok(("relay.status", json!({}))),
        ["history", "list"] => {
            let mut a = json!({});
            put_opt(&mut a, "card", &o.card);
            put_opt(&mut a, "project", &o.project);
            if let Some(n) = opt_pos_int(&o.limit, "--limit")? {
                if n > 500 {
                    return Err("--limit must be 1-500".into());
                }
                a["limit"] = json!(n);
            }
            Ok(("history.list", a))
        }
        ["history", "checkpoint"] => Ok(("history.checkpoint", json!({}))),
        ["history", "drift"] => Ok(("history.drift", json!({}))),
        ["history", "rewind"] => {
            let to = opt(&o.to).ok_or("history rewind needs --to ID")?;
            let mut a = json!({ "to": to });
            put_opt(&mut a, "card", &o.card);
            if o.remove_added {
                a["removeAdded"] = json!(true);
            }
            if o.confirm {
                a["confirm"] = json!(true);
            }
            Ok(("history.rewind", a))
        }
        ["history", "repair"] => Ok(("history.repair", json!({ "confirm": o.confirm }))),
        ["history", "keep"] => Ok(("history.keep", json!({ "confirm": o.confirm }))),
        ["events", "since", n] => {
            let after: u64 = n
                .parse()
                .map_err(|_| format!("events since needs an integer, got {n:?}"))?;
            let mut a = json!({ "after": after });
            if let Some(k) = opt_pos_int(&o.limit, "--limit")? {
                if k > 500 {
                    return Err("--limit must be 1-500".into());
                }
                a["limit"] = json!(k);
            }
            Ok(("events.since", a))
        }
        ["events", "since"] => Err(format!("events since needs <n>\n\n{USAGE}")),
        ["relay", "on"] => Ok(("relay.on", json!({}))),
        ["relay", "off"] => Ok(("relay.off", json!({}))),
        ["relay", "replica"] => {
            let url = o
                .url
                .clone()
                .ok_or("missing --url (pass --url \"\" to clear)".to_string())?;
            Ok(("relay.replica", json!({ "url": url })))
        }
        // Planet control plane. need_flag trims and
        // refuses an empty --name; the server owns unknown-id errors.
        ["claim", "front"] => Ok(("claim.front", json!({}))),
        ["claim", "unclaim"] => Ok(("claim.unclaim", json!({ "windowId": need_id(o)? }))),
        ["claim", "undo"] => Ok(("claim.undo", json!({}))),
        ["claim", "to"] => Ok((
            "claim.to",
            json!({ "projectId": need_flag(&o.project, "--project")? }),
        )),
        ["claim", "change"] => Ok((
            "claim.change",
            json!({ "projectId": need_flag(&o.project, "--project")? }),
        )),
        ["project", "add"] => Ok((
            "project.add",
            json!({ "name": need_flag(&o.name, "--name")? }),
        )),
        ["project", "rm"] => Ok(("project.rm", json!({ "id": need_id(o)? }))),
        ["project", "rename"] => Ok((
            "project.rename",
            json!({ "id": need_id(o)?, "name": need_flag(&o.name, "--name")? }),
        )),
        ["project", "set-root"] => Ok((
            "project.set_root",
            json!({
                "id": need_id(o)?,
                "path": need_flag(&o.cwd, "--cwd")?,
            }),
        )),
        // An empty --url clears the stored remote, so it is read raw (not
        // through need_flag, which trims a blank away). --apply is the only
        // git write: `git remote set-url|add origin`, never fetch or push.
        ["project", "set-remote"] => Ok((
            "project.set_remote",
            json!({
                "id": need_id(o)?,
                "url": o
                    .url
                    .clone()
                    .ok_or_else(|| "missing --url <value>".to_string())?,
                "apply": o.apply,
            }),
        )),
        ["project", "apply-remote"] => Ok((
            "project.apply_remote",
            json!({ "id": need_id(o)? }),
        )),
        ["task", "undo"] => Ok(("task.undo", json!({ "id": need_id(o)? }))),
        // The action recipe file. The server owns
        // validation (parse, reserved chords, unknown ids) and the ACL.
        ["action", "list"] => Ok(("action.list", json!({}))),
        ["action", "add"] => {
            let mut a = json!({
                "name": need_flag(&o.name, "--name")?,
                "cmd": need_flag(&o.cmd, "--cmd")?,
            });
            if let Some(d) = opt(&o.cwd) {
                a["cwd"] = json!(d);
            }
            if let Some(k) = opt(&o.combo) {
                a["combo"] = json!(k);
            }
            Ok(("action.add", a))
        }
        ["action", "run"] => {
            if let Some(id) = opt(&o.id) {
                Ok(("action.run", json!({ "id": id })))
            } else if let Some(n) = opt(&o.name) {
                Ok(("action.run", json!({ "name": n })))
            } else {
                Err("missing --id <id> or --name <name>".to_string())
            }
        }
        ["action", "rm"] => Ok(("action.rm", json!({ "id": need_id(o)? }))),
        ["needed", "open"] => {
            let mut a = json!({ "title": need_flag(&o.title, "--title")? });
            if let Some(p) = opt(&o.project) {
                a["projectId"] = json!(p);
            }
            if let Some(w) = opt(&o.why) {
                a["why"] = json!(w);
            }
            Ok(("needed.open", a))
        }
        // Answer a Needed from the CLI —
        // the same needed-answer event path as the composer, so the watch
        // dispatches on it. The answer text is the `--` payload.
        ["needed", "answer"] => Ok((
            "needed.answer",
            json!({ "id": need_id(o)?, "answer": payload(o)? }),
        )),
        ["log", "append"] => {
            let mut a = json!({ "eType": need_flag(&o.etype, "--type")? });
            if let Some(p) = opt(&o.project) {
                a["projectId"] = json!(p);
            }
            if let Some(ac) = opt(&o.actor) {
                a["actor"] = json!(ac);
            }
            if !o.tail.is_empty() {
                let raw = o.tail.join(" ");
                let c: Value = serde_json::from_str(&raw)
                    .map_err(|e| format!("content JSON: {e}"))?;
                if !c.is_object() {
                    return Err("content must be a JSON object".to_string());
                }
                a["content"] = c;
            }
            Ok(("log.append", a))
        }
        ["stars", "open"] => Ok(("stars.open", json!({}))),
        ["stars", "checkin", "get"] => {
            let mut a = json!({});
            put_opt(&mut a, "date", &o.date);
            Ok(("stars.checkin.get", a))
        }
        ["stars", "checkin", "set"] => {
            let mut a = json!({
                "axis": need_flag(&o.axis, "--axis")?,
                "value": need_int(&o.value, "--value")?,
            });
            put_opt(&mut a, "date", &o.date);
            Ok(("stars.checkin.set", a))
        }
        ["stars", "log", "get"] => {
            let mut a = json!({});
            put_opt(&mut a, "date", &o.date);
            Ok(("stars.log.get", a))
        }
        ["stars", "log", "set"] => {
            if o.win1.is_none() && o.win2.is_none() && o.grateful.is_none() {
                return Err("need --win1, --win2, or --grateful".into());
            }
            let mut a = json!({});
            put_raw(&mut a, "win1", &o.win1);
            put_raw(&mut a, "win2", &o.win2);
            put_raw(&mut a, "grateful", &o.grateful);
            put_opt(&mut a, "date", &o.date);
            Ok(("stars.log.set", a))
        }
        ["stars", "log", "save"] => {
            let mut a = json!({});
            put_opt(&mut a, "date", &o.date);
            Ok(("stars.log.save", a))
        }
        ["stars", "journal", "list"] => {
            let mut a = json!({});
            put_opt(&mut a, "from", &o.from);
            put_opt(&mut a, "to", &o.to);
            put_opt(&mut a, "planet", &o.planet);
            Ok(("stars.journal.list", a))
        }
        ["stars", "journal", "read"] => {
            Ok(("stars.journal.read", json!({ "date": need_flag(&o.date, "--date")? })))
        }
        ["stars", "journal", "append"] => {
            let mut a = json!({ "text": payload(o)? });
            put_opt(&mut a, "date", &o.date);
            put_opt(&mut a, "planet", &o.planet);
            Ok(("stars.journal.append", a))
        }
        ["stars", "reflect", "templates"] => Ok(("stars.reflect.templates", json!({}))),
        ["stars", "reflect", "write"] => {
            let mut answers = if let Some(raw) = opt(&o.answers) {
                let v: Value = serde_json::from_str(&raw)
                    .map_err(|e| format!("answers JSON: {e}"))?;
                if !v.is_object() {
                    return Err("answers must be a JSON object".into());
                }
                v
            } else {
                json!({})
            };
            if let Some(v) = opt(&o.spokes) {
                answers["spokes"] = json!(on_off(&v, "--spokes")?);
            }
            if let Some(v) = opt(&o.wins) {
                answers["wins"] = json!(on_off(&v, "--wins")?);
            }
            if let Some(v) = opt(&o.grateful) {
                answers["grateful"] = json!(on_off(&v, "--grateful")?);
            }
            if let Some(v) = opt(&o.trackers) {
                answers["trackers"] = json!(on_off(&v, "--trackers")?);
            }
            if let Some(v) = opt(&o.cloud) {
                answers["cloud"] = json!(on_off(&v, "--cloud")?);
            }
            if let Some(p) = opt(&o.planet) {
                answers["planet"] = json!(p);
            }
            let mut a = json!({
                "template": opt(&o.template).unwrap_or_else(|| "ledger".into()),
                "answers": answers,
            });
            put_opt(&mut a, "date", &o.date);
            put_opt(&mut a, "planet", &o.planet);
            Ok(("stars.reflect.write", a))
        }
        ["stars", "tracker", "list"] => {
            let mut a = json!({});
            put_opt(&mut a, "planet", &o.planet);
            Ok(("stars.tracker.list", a))
        }
        ["stars", "tracker", "inc"] | ["stars", "tracker", "dec"] => {
            let verb = w[2];
            let mut a = json!({ "id": need_id(o)? });
            if let Some(n) = opt_pos_int(&o.by, "--by")? {
                a["by"] = json!(n);
            }
            Ok((
                if verb == "inc" {
                    "stars.tracker.inc"
                } else {
                    "stars.tracker.dec"
                },
                a,
            ))
        }
        ["stars", "tracker", "set"] => Ok((
            "stars.tracker.set",
            json!({
                "id": need_id(o)?,
                "value": need_int(&o.value, "--value")?,
            }),
        )),
        ["stars", "timer", "start"] => Ok(("stars.timer.start", json!({ "id": need_id(o)? }))),
        ["stars", "timer", "stop"] => Ok(("stars.timer.stop", json!({ "id": need_id(o)? }))),
        ["stars", "timer", "status"] => Ok(("stars.timer.status", json!({}))),
        ["stars", "cloud", "words"] => {
            let mut a = json!({});
            put_opt(&mut a, "range", &o.range);
            Ok(("stars.cloud.words", a))
        }
        ["packs", "list"] => Ok(("packs.list", json!({}))),
        ["sleeper", "wake"] => Ok(("sleeper.wake", json!({ "id": need_id(o)? }))),
        ["state", "get"] => Ok(("state.get", json!({}))),
        [] => Err(format!("no command\n\n{USAGE}")),
        ["settings", "plans-dir"] => {
            if let Some(p) = opt(&o.set) {
                Ok(("settings.plans_dir_set", json!({ "path": p })))
            } else {
                Ok(("settings.plans_dir", json!({})))
            }
        }
        ["settings", "runner"] => {
            if o.name.is_some() || o.harness.is_some() || o.model.is_some() {
                let mut a = json!({});
                put_opt(&mut a, "runner", &o.name);
                put_opt(&mut a, "harness", &o.harness);
                put_opt(&mut a, "model", &o.model);
                Ok(("settings.runner_set", a))
            } else {
                Ok(("settings.runner", json!({})))
            }
        }
        ["go", "status"] => {
            let mut a = json!({});
            put_opt(&mut a, "file", &o.file);
            put_opt(&mut a, "go", &o.go_id);
            put_opt(&mut a, "card", &o.card);
            put_opt(&mut a, "title", &o.title);
            Ok(("go.status", a))
        }
        ["go", "start"] => {
            let card = opt(&o.card).ok_or("go start needs --card")?;
            Ok(("go.start", json!({ "card": card })))
        }
        ["go", "run-status"] => Ok(("go.run_status", json!({ "run_id": need_id(o)? }))),
        ["go", "run-result"] => Ok(("go.run_result", json!({ "run_id": need_id(o)? }))),
        ["go", "runner"] => {
            if o.set.is_some() && o.reset {
                return Err("go runner: pass only one of --set or --reset".into());
            }
            if o.file.is_some() && (o.set.is_some() || o.reset) {
                return Err("go runner: --file is only for a read".into());
            }
            if o.reset {
                Ok(("go.runner_set", json!({ "reset": true })))
            } else if let Some(id) = opt(&o.set) {
                Ok(("go.runner_set", json!({ "runner": id })))
            } else {
                let mut a = json!({});
                put_opt(&mut a, "file", &o.file);
                Ok(("go.runner_get", a))
            }
        }
        ["go", "seal"] => {
            let file = opt(&o.file).ok_or("go seal needs --file")?;
            let by = opt(&o.by).ok_or("go seal needs --by")?;
            if !o.confirm {
                return Err("go seal needs --confirm".into());
            }
            Ok(("go.seal", json!({ "file": file, "by": by, "confirm": true })))
        }
        ["flags", "list"] => Ok(("flags.list", json!({}))),
        ["flags", "set", id, bit] => {
            let on = on_off(bit, "flags set")?;
            Ok(("flags.set", json!({ "id": id, "on": on })))
        }
        ["flags", "auto", bit] => {
            let on = on_off(bit, "flags auto")?;
            Ok(("flags.auto", json!({ "on": on })))
        }
        ["wake", "list"] => Ok(("wake.list", json!({}))),
        ["wake", "inbox"] => {
            let seat = opt(&o.seat).ok_or("wake inbox needs --seat")?;
            let mut a = json!({ "seat": seat });
            if let Some(n) = opt(&o.upto) {
                let after: u64 = n.parse().map_err(|_| "wake inbox --upto needs an integer")?;
                a["after_seq"] = json!(after);
            }
            if let Some(n) = opt(&o.limit) {
                let n: u64 = n.parse().map_err(|_| "wake inbox --limit needs an integer")?;
                a["n"] = json!(n);
            }
            Ok(("wake.inbox", a))
        }
        ["wake", "status"] => {
            let seat = opt(&o.seat).ok_or("wake status needs --seat")?;
            Ok(("wake.status", json!({ "seat": seat })))
        }
        ["wake", "resume"] => {
            let seat = opt(&o.seat).ok_or("wake resume needs --seat")?;
            let mut a = json!({ "seat": seat });
            if let Some(n) = opt(&o.limit) {
                let n: u64 = n.parse().map_err(|_| "wake resume --limit needs an integer")?;
                a["n"] = json!(n);
            }
            Ok(("wake.resume", a))
        }
        ["wake", "sub"] => {
            let seat = opt(&o.seat).ok_or("wake sub needs --seat")?;
            let mut a = json!({ "seat": seat, "source": opt(&o.source).unwrap_or_else(|| "events".into()) });
            if let Some(t) = opt(&o.etype) {
                a["e_types"] = json!([t]);
            }
            if let Some(k) = opt(&o.kind) {
                let kind: u64 = k.parse().map_err(|_| "wake sub --kind needs an integer")?;
                a["kinds"] = json!([kind]);
            }
            put_opt(&mut a, "project", &o.project);
            put_opt(&mut a, "card", &o.card);
            put_opt(&mut a, "key_prefix", &o.key_prefix);
            if let Some(d) = opt(&o.dedupe) {
                let n: u64 = d.parse().map_err(|_| "wake sub --dedupe needs seconds")?;
                a["dedupe_s"] = json!(n);
            }
            Ok(("wake.subscribe", a))
        }
        ["wake", "unsub"] => {
            let id = need_id(o).or_else(|_| opt(&o.id).ok_or("wake unsub needs --id"))?;
            Ok(("wake.unsubscribe", json!({ "id": id })))
        }
        ["wake", "ack"] => {
            let seat = opt(&o.seat).ok_or("wake ack needs --seat")?;
            let upto = opt(&o.upto).ok_or("wake ack needs --upto")?;
            let n: u64 = upto.parse().map_err(|_| "wake ack --upto needs an integer")?;
            Ok(("wake.ack", json!({ "seat": seat, "upto_seq": n })))
        }
        ["wake", "emit"] => {
            let source = opt(&o.source).ok_or("wake emit needs --source")?;
            let key = opt(&o.name).or_else(|| opt(&o.id)).unwrap_or_default();
            let summary = if o.tail.is_empty() {
                opt(&o.text).unwrap_or_default()
            } else {
                o.tail.join(" ")
            };
            let mut a = json!({ "source": source, "key": key, "summary": summary });
            put_opt(&mut a, "seat", &o.seat);
            Ok(("wake.emit", a))
        }
        ["wake", "alarm"] => {
            let seat = opt(&o.seat).ok_or("wake alarm needs --seat")?;
            let at = opt(&o.at).ok_or("wake alarm needs --at")?;
            Ok(("wake.alarm", json!({ "seat": seat, "at": at })))
        }
        ["seat", "outcomes"] => Ok(("seat.outcomes", json!({}))),
        // 68: the seat file is the whole contract. Flag off answers one line
        // from the app and reads nothing.
        ["thread", "pull"] => {
            let seat = opt(&o.seat).ok_or("thread pull needs --seat <id>")?;
            let source = opt(&o.source).ok_or("thread pull needs --source <value>")?;
            Ok(("thread.pull", json!({ "seat": seat, "source": source })))
        }
        // 69: the mouth door. A seat the launcher holds resumes through its own
        // record; `hold resume` names the harness for a session Orbitty did not
        // start. No --token is refused here, client-side: one line, no socket
        // call, so nothing can spawn.
        ["hold", "send"] => {
            let seat = opt(&o.seat).ok_or("hold send needs --seat <id>")?;
            let token = opt(&o.token).ok_or("hold send needs --token <id>")?;
            Ok((
                "hold.send",
                json!({ "seat": seat, "token": token, "line": payload(o)? }),
            ))
        }
        ["hold", "resume"] => {
            let harness = opt(&o.harness).ok_or("hold resume needs --harness <name>")?;
            let token = opt(&o.token).ok_or("hold resume needs --token <id>")?;
            let mut a = json!({ "harness": harness, "token": token, "line": payload(o)? });
            put_opt(&mut a, "seat", &o.seat);
            Ok(("hold.resume", a))
        }
        ["herdr", "status"] => Ok(("herdr.status", json!({}))),
        ["herdr", "peek", card] => {
            let mut a = json!({ "card": card });
            if let Some(n) = opt(&o.limit) {
                let lines: u64 = n.parse().unwrap_or(40);
                a["lines"] = json!(lines);
            }
            Ok(("herdr.peek", a))
        }
        ["herdr", "jump", card] => {
            if o.observe && o.full {
                return Err("herdr jump: pass only one of --observe or --full".into());
            }
            let mut a = json!({ "card": card });
            if o.full {
                a["observe"] = json!(false);
            } else if o.observe {
                a["observe"] = json!(true);
            }
            Ok(("herdr.jump", a))
        }
        ["plans", "migrate"] => {
            if o.apply && o.dry_run {
                return Err("plans migrate: pass only one of --dry-run or --apply".into());
            }
            if o.apply {
                Ok(("plans.migrate_apply", json!({})))
            } else {
                Ok(("plans.migrate", json!({ "dryRun": true })))
            }
        }
        other => Err(format!("unknown command: {}\n\n{USAGE}", other.join(" "))),
    }
}

/// Local scorer. No control socket and no model. `memory score` is dispatched
/// before `tool_call`; this builds the counts the verb prints.
pub(crate) fn run_memory(opts: &Opts) -> Result<String, String> {
    let words: Vec<&str> = opts.words.iter().map(String::as_str).collect();
    let rest: &[&str] = match words.as_slice() {
        ["memory", "score", rest @ ..] => rest,
        ["memory", other, ..] => {
            return Err(format!("unknown memory command {other} — score"));
        }
        _ => {
            return Err(
                "usage: orbittyctl memory score [--fixture PATH] [LABELS]".into(),
            );
        }
    };
    let labels = match rest {
        [] => None,
        [one] => Some(*one),
        _ => return Err("memory score: one labels path only".into()),
    };
    let counts = if let Some(labels) = labels {
        let gate = opt(&opts.fixture)
            .ok_or("memory score: a labels path needs --fixture <gate.jsonl>")?;
        gate_score::score_gate(std::path::Path::new(&gate), std::path::Path::new(labels))?
    } else if let Some(path) = opt(&opts.fixture) {
        gate_score::score_fixture(std::path::Path::new(&path))?
    } else {
        gate_score::score_fixture_text(gate_score::DEFAULT_FIXTURE)?
    };
    Ok(gate_score::format_counts(&counts))
}
