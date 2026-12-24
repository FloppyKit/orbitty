//! GO-ORBITTY-COMMAND-PARITY 61b. Board edits the UI already had — nest,
//! unnest, title, planet, due, tags, subtasks, rating — plus the Needed
//! later / skip pair, as socket verbs so `orbittyctl` and `orbitty-mcp`
//! reach the same fields the board drawer writes.
//!
//! Every verb is one `super::save_with_events` (the same door as
//! `kanban.add`): one atomic save through `crate::state::update`, one
//! history line carrying the actor the socket stamps (`ctl`), one
//! `state:changed` so the board repaints without a reload. A verb that
//! would land the same value saves nothing and writes no line.
//!
//! The rule half of each verb is a pure function on [`PersistedState`], so
//! the board rules (todo-only, no cycle, no self-parent, existing tag ids
//! only) are tested without an app handle.
//!
//! GO-ORBITTY-KANBAN-ORDER 62: `kanban.order` is the one verb here whose
//! change is not a card field. The board paints the saved `kanbanCards`
//! array order, so the lane rewrite happens on the live state inside the
//! same `state::update` (the writer delta copies cards by id and would
//! keep the old lane) and the move logs one `board-order` line.

use std::collections::HashSet;

use crate::state::{KanbanCard, PersistedState, Subtask};

/// A todo card. `kind` missing reads as a todo, exactly as the board's
/// `childrenOf` reads it; Needed and window cards never nest.
fn is_todo(card: &KanbanCard) -> bool {
    !matches!(card.kind.as_deref(), Some("needed") | Some("window"))
}

fn index_of(state: &PersistedState, id: &str, who: &str) -> Result<usize, String> {
    state
        .kanban_cards
        .iter()
        .position(|c| c.id == id.trim())
        .ok_or_else(|| format!("{who}: unknown card id {id:?}"))
}

/// The UI's `wouldCycle`: walk up from `parent_id`; reaching `child_id` (or
/// re-visiting a node, which is an older saved loop) means the nest would
/// make a cycle.
fn would_cycle(state: &PersistedState, parent_id: &str, child_id: &str) -> bool {
    let mut at = Some(parent_id.to_string());
    let mut seen = HashSet::new();
    while let Some(id) = at {
        if id == child_id || !seen.insert(id.clone()) {
            return true;
        }
        at = state
            .kanban_cards
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.parent_id.clone());
    }
    false
}

fn stamp(state: &mut PersistedState, idx: usize) {
    state.kanban_cards[idx].last_touched_at = super::now_secs();
}

/// `kanban.nest` — nest one todo under another (the board's attachChild).
/// Todo-only, no self-parent, no cycle. Nesting under a done card is
/// allowed, same as the board. The card keeps its planet.
pub(crate) fn nest_card(
    state: &mut PersistedState,
    id: &str,
    parent_id: &str,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.nest";
    let idx = index_of(state, id, WHO)?;
    let child = state.kanban_cards[idx].id.clone();
    let parent = parent_id.trim();
    if parent.is_empty() {
        return Err(format!("{WHO}: need a parent card id"));
    }
    if parent == child {
        return Err(format!("{WHO}: a card cannot be its own parent"));
    }
    let parent_idx = index_of(state, parent, WHO)
        .map_err(|_| format!("{WHO}: unknown parent card id {parent:?}"))?;
    for (side, at) in [("card", idx), ("parent card", parent_idx)] {
        if !is_todo(&state.kanban_cards[at]) {
            return Err(format!(
                "{WHO}: {side} {:?} is not a todo (needed and window cards do not nest)",
                state.kanban_cards[at].id
            ));
        }
    }
    if would_cycle(state, &state.kanban_cards[parent_idx].id, &child) {
        return Err(format!(
            "{WHO}: {parent:?} is already above {child:?} — that would make a cycle"
        ));
    }
    if state.kanban_cards[idx].parent_id.as_deref() == Some(parent) {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].parent_id = Some(parent.to_string());
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// `kanban.unnest` — back to top level (the board's detachChild). A card
/// that is already top level is the board's no-op: no save, no line.
pub(crate) fn unnest_card(
    state: &mut PersistedState,
    id: &str,
) -> Result<(KanbanCard, bool), String> {
    let idx = index_of(state, id, "kanban.unnest")?;
    if state.kanban_cards[idx].parent_id.is_none() {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].parent_id = None;
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// `kanban.title` — rename (the drawer's saveTitle). Empty is refused; the
/// same title is the drawer's early return.
pub(crate) fn set_title(
    state: &mut PersistedState,
    id: &str,
    raw: &str,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.title";
    let idx = index_of(state, id, WHO)?;
    let title = raw.trim();
    if title.is_empty() {
        return Err(format!("{WHO}: empty title"));
    }
    if state.kanban_cards[idx].title == title {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].title = title.to_string();
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// `kanban.planet` — move the card to another planet (the drawer's
/// setPlanet). The planet is resolved the same way `kanban.add` resolves it
/// (id or one unique name); "" is the inbox. Unknown or ambiguous is an
/// honest error and moves nothing.
pub(crate) fn set_planet(
    state: &mut PersistedState,
    id: &str,
    project_id: &str,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.planet";
    let idx = index_of(state, id, WHO)?;
    let project_id = super::resolve_project(state, project_id, WHO)?;
    if state.kanban_cards[idx].project_id == project_id {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].project_id = project_id;
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// Local noon on that day, in seconds — the same stamp the board's setDue
/// stores (`new Date("YYYY-MM-DDT12:00:00")`). Noon sidesteps the DST flip.
fn local_noon(raw: &str) -> Result<f64, String> {
    use chrono::{NaiveDate, TimeZone};
    let day = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map_err(|_| format!("kanban.due: date must be YYYY-MM-DD, got {raw:?}"))?;
    let at = day
        .and_hms_opt(12, 0, 0)
        .ok_or_else(|| format!("kanban.due: {raw:?} has no noon"))?;
    chrono::Local
        .from_local_datetime(&at)
        .single()
        .map(|t| t.timestamp() as f64)
        .ok_or_else(|| format!("kanban.due: {raw:?} has no local noon"))
}

/// `kanban.due` — set or clear the due date (the drawer's setDue). The
/// date is `YYYY-MM-DD` (stored as local noon); "" clears it.
pub(crate) fn set_due(
    state: &mut PersistedState,
    id: &str,
    date: &str,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.due";
    let idx = index_of(state, id, WHO)?;
    let raw = date.trim();
    let due_at = if raw.is_empty() { None } else { Some(local_noon(raw)?) };
    if state.kanban_cards[idx].due_at == due_at {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].due_at = due_at;
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// A tag id, or one unique case-insensitive tag name. Never mints a tag —
/// `kanban.tag` only wears tags that exist.
fn resolve_tag(state: &PersistedState, raw: &str, who: &str) -> Result<String, String> {
    let want = raw.trim();
    if want.is_empty() {
        return Err(format!("{who}: empty tag"));
    }
    if state.tags.iter().any(|t| t.id == want) {
        return Ok(want.to_string());
    }
    let named: Vec<&crate::state::Tag> = state
        .tags
        .iter()
        .filter(|t| t.name.trim().eq_ignore_ascii_case(want))
        .collect();
    match named.len() {
        0 => Err(format!(
            "{who}: unknown tag {want:?} (need an existing tag id or name)"
        )),
        1 => Ok(named[0].id.clone()),
        n => Err(format!(
            "{who}: ambiguous tag name {want:?} — {n} tags match; use the id"
        )),
    }
}

/// `kanban.tag` — add or remove one existing tag (the drawer's
/// toggleCardTag). Exactly one of add / rm. A tag the card already wears
/// (add) or does not wear (rm) changes nothing and writes no line; the last
/// tag removed leaves no empty list behind.
pub(crate) fn set_tag(
    state: &mut PersistedState,
    id: &str,
    add: Option<&str>,
    rm: Option<&str>,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.tag";
    let idx = index_of(state, id, WHO)?;
    let (tag_id, adding) = match (add, rm) {
        (Some(tag), None) => (resolve_tag(state, tag, WHO)?, true),
        (None, Some(tag)) => (resolve_tag(state, tag, WHO)?, false),
        _ => return Err(format!("{WHO}: pass exactly one of add or rm")),
    };
    let worn = state.kanban_cards[idx].tag_ids.clone().unwrap_or_default();
    let has = worn.iter().any(|t| *t == tag_id);
    if adding == has {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    let mut next = worn;
    if adding {
        next.push(tag_id);
    } else {
        next.retain(|t| *t != tag_id);
    }
    state.kanban_cards[idx].tag_ids = if next.is_empty() { None } else { Some(next) };
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// `kanban.subtask` — add, toggle, or remove one checklist line (the
/// drawer's add / toggleSubtask / deleteSubtask). Exactly one of add,
/// toggle, rm; an unknown subtask id is an honest error. The last line
/// removed leaves no empty list behind.
pub(crate) fn set_subtask(
    state: &mut PersistedState,
    id: &str,
    add: Option<&str>,
    toggle: Option<&str>,
    rm: Option<&str>,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.subtask";
    let idx = index_of(state, id, WHO)?;
    let modes = [add.is_some(), toggle.is_some(), rm.is_some()]
        .into_iter()
        .filter(|on| *on)
        .count();
    if modes != 1 {
        return Err(format!(
            "{WHO}: pass exactly one of add, toggle, rm"
        ));
    }
    let mut subs = state.kanban_cards[idx].subtasks.clone().unwrap_or_default();
    if let Some(title) = add {
        let title = title.trim();
        if title.is_empty() {
            return Err(format!("{WHO}: empty subtask"));
        }
        subs.push(Subtask {
            id: super::new_id("s"),
            title: title.to_string(),
            done: false,
        });
    } else if let Some(sub_id) = toggle {
        let sub_id = sub_id.trim();
        let at = subs
            .iter()
            .position(|s| s.id == sub_id)
            .ok_or_else(|| format!("{WHO}: unknown subtask id {sub_id:?}"))?;
        subs[at].done = !subs[at].done;
    } else {
        let sub_id = rm.unwrap_or_default().trim();
        let at = subs
            .iter()
            .position(|s| s.id == sub_id)
            .ok_or_else(|| format!("{WHO}: unknown subtask id {sub_id:?}"))?;
        subs.remove(at);
    }
    state.kanban_cards[idx].subtasks = if subs.is_empty() { None } else { Some(subs) };
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// `kanban.rating` — 1–7, or 0 to clear (the drawer's setRating). Metadata
/// only; never points.
pub(crate) fn set_rating(
    state: &mut PersistedState,
    id: &str,
    value: i64,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.rating";
    let idx = index_of(state, id, WHO)?;
    let rating = match value {
        0 => None,
        n @ 1..=7 => Some(n as u8),
        other => {
            return Err(format!(
                "{WHO}: value must be 1-7, or 0 to clear, got {other}"
            ))
        }
    };
    if state.kanban_cards[idx].rating == rating {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].rating = rating;
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// `needed.later` / `needed.skip` — the Needed inbox's snooze and skip (the
/// UI's laterNeededCard / skipNeededCard). Needed cards only; a card already
/// in that state writes nothing.
pub(crate) fn set_needed_state(
    state: &mut PersistedState,
    id: &str,
    needed_state: &str,
    who: &str,
) -> Result<(KanbanCard, bool), String> {
    let idx = index_of(state, id, who)?;
    if !matches!(needed_state, "later" | "skipped") {
        return Err(format!("{who}: state must be later or skipped"));
    }
    if state.kanban_cards[idx].kind.as_deref() != Some("needed") {
        return Err(format!(
            "{who}: card {:?} is not a Needed card",
            state.kanban_cards[idx].id
        ));
    }
    if state.kanban_cards[idx].needed_state.as_deref() == Some(needed_state) {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].needed_state = Some(needed_state.to_string());
    if needed_state == "later" {
        state.kanban_cards[idx].due_at = Some(super::now_secs() + 86400.0);
    }
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

/// The board's lane for one card — `persistColumnOrder`'s `match` in
/// `pageGrab.svelte.ts`: same column, same planet, a top-level todo. Needed
/// and window cards have no lane, and a nested card rides its parent's row.
fn in_lane(card: &KanbanCard, status: &str, project_id: &str) -> bool {
    card.status == status && card.project_id == project_id && is_todo(card) && card.parent_id.is_none()
}

/// Why a card cannot be the `before` mark of `kanban.order` in this lane, or
/// `None` when it can.
fn outside_lane(why: &KanbanCard, status: &str, project_id: &str, held: &str) -> Option<String> {
    const WHO: &str = "kanban.order";
    if !is_todo(why) {
        return Some(format!(
            "{WHO}: {:?} is not a todo (needed and window cards have no lane)",
            why.id
        ));
    }
    if why.parent_id.is_some() {
        return Some(format!(
            "{WHO}: {:?} is nested — a nested card rides its parent's row",
            why.id
        ));
    }
    if why.status != status {
        return Some(format!(
            "{WHO}: {:?} is {why_status}, {held:?} is {status} — order moves inside one column",
            why.id,
            why_status = why.status
        ));
    }
    if why.project_id != project_id {
        return Some(format!(
            "{WHO}: {:?} is on another planet — order moves inside one planet's lane",
            why.id
        ));
    }
    None
}

/// `kanban.order` — the board's drag inside one column, as the saved array
/// order. `index` is 0 at the top; `before` is "just above that card".
/// Exactly one of the two. Only the lane's slots are rewritten, so every
/// other card keeps its place in the array, exactly like the UI grab.
/// A move that would leave the lane as it was saves nothing.
pub(crate) fn order_card(
    state: &mut PersistedState,
    id: &str,
    index: Option<i64>,
    before: Option<&str>,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "kanban.order";
    let idx = index_of(state, id, WHO)?;
    let before = before.map(str::trim).filter(|b| !b.is_empty());
    if index.is_some() == before.is_some() {
        return Err(format!("{WHO}: pass exactly one of index or before"));
    }
    let held = &state.kanban_cards[idx];
    if !is_todo(held) {
        return Err(format!(
            "{WHO}: card {:?} is not a todo (needed and window cards have no lane)",
            held.id
        ));
    }
    if held.parent_id.is_some() {
        return Err(format!(
            "{WHO}: card {:?} is nested — a nested card rides its parent's row",
            held.id
        ));
    }
    let held_id = held.id.clone();
    let status = held.status.clone();
    let project_id = held.project_id.clone();
    let lane: Vec<String> = state
        .kanban_cards
        .iter()
        .filter(|c| in_lane(c, &status, &project_id))
        .map(|c| c.id.clone())
        .collect();
    let from = lane
        .iter()
        .position(|c| *c == held_id)
        .ok_or_else(|| format!("{WHO}: {held_id:?} is not in its own lane"))?;
    let mut order = lane.clone();
    order.remove(from);
    let to = match (index, before) {
        (Some(n), _) => {
            if n < 0 || n as usize >= lane.len() {
                return Err(format!(
                    "{WHO}: index {n} is outside this lane (0..={})",
                    lane.len().saturating_sub(1)
                ));
            }
            n as usize
        }
        (None, Some(mark)) => {
            let at = index_of(state, mark, WHO)?;
            if let Some(why) = outside_lane(&state.kanban_cards[at], &status, &project_id, &held_id) {
                return Err(why);
            }
            if state.kanban_cards[at].id == held_id {
                return Err(format!("{WHO}: a card cannot go before itself"));
            }
            order
                .iter()
                .position(|c| c == mark)
                .ok_or_else(|| format!("{WHO}: {mark:?} is not in {held_id:?}'s lane"))?
        }
        (None, None) => return Err(format!("{WHO}: pass exactly one of index or before")),
    };
    order.insert(to, held_id.clone());
    let was: Vec<&str> = lane.iter().map(String::as_str).collect();
    let now: Vec<&str> = order.iter().map(String::as_str).collect();
    let card = state.kanban_cards[idx].clone();
    if was == now {
        return Ok((card, false));
    }
    // Rewrite the lane's slots only: the cards that are not in this lane keep
    // their array positions, exactly like `persistColumnOrder`.
    let cards = std::mem::take(&mut state.kanban_cards);
    let mut next = order.into_iter();
    let mut out = Vec::with_capacity(cards.len());
    for c in cards.iter() {
        if in_lane(c, &status, &project_id) {
            let want = next.next().ok_or_else(|| format!("{WHO}: lane slot without a card"))?;
            let card = cards
                .iter()
                .find(|x| x.id == want)
                .expect("every lane id came from this array");
            out.push(card.clone());
        } else {
            out.push(c.clone());
        }
    }
    state.kanban_cards = out;
    Ok((card, true))
}

/// Load, run one rule, save once. `changed == false` is the board's early
/// return: no save, no `state:changed`, no history line.
fn edit(
    app: &tauri::AppHandle,
    f: impl FnOnce(&mut PersistedState) -> Result<(KanbanCard, bool), String>,
) -> Result<(KanbanCard, bool), String> {
    let before = crate::state::load_state(app)?;
    let mut after = before.clone();
    let (card, changed) = f(&mut after)?;
    if !changed {
        return Ok((card, false));
    }
    super::save_with_events(app, &before, &after)?;
    Ok((card, true))
}

pub fn kanban_nest(app: &tauri::AppHandle, id: &str, parent: &str) -> Result<KanbanCard, String> {
    edit(app, |st| nest_card(st, id, parent)).map(|(card, _)| card)
}

pub fn kanban_unnest(app: &tauri::AppHandle, id: &str) -> Result<KanbanCard, String> {
    edit(app, |st| unnest_card(st, id)).map(|(card, _)| card)
}

pub fn kanban_title(app: &tauri::AppHandle, id: &str, title: &str) -> Result<KanbanCard, String> {
    edit(app, |st| set_title(st, id, title)).map(|(card, _)| card)
}

/// The board's setPlanet also logs `board-planet`; this is that line.
pub fn kanban_planet(
    app: &tauri::AppHandle,
    id: &str,
    project_id: &str,
) -> Result<KanbanCard, String> {
    let (card, changed) = edit(app, |st| set_planet(st, id, project_id))?;
    if changed {
        crate::event_log::append_best(
            app,
            "board-planet",
            None,
            Some(&card.project_id),
            Some("agent"),
            true,
            &serde_json::json!({ "cardId": card.id, "projectId": card.project_id }),
        );
    }
    Ok(card)
}

pub fn kanban_due(app: &tauri::AppHandle, id: &str, date: &str) -> Result<KanbanCard, String> {
    edit(app, |st| set_due(st, id, date)).map(|(card, _)| card)
}

pub fn kanban_tag(
    app: &tauri::AppHandle,
    id: &str,
    add: Option<&str>,
    rm: Option<&str>,
) -> Result<KanbanCard, String> {
    edit(app, |st| set_tag(st, id, add, rm)).map(|(card, _)| card)
}

pub fn kanban_subtask(
    app: &tauri::AppHandle,
    id: &str,
    add: Option<&str>,
    toggle: Option<&str>,
    rm: Option<&str>,
) -> Result<KanbanCard, String> {
    edit(app, |st| set_subtask(st, id, add, toggle, rm)).map(|(card, _)| card)
}

pub fn kanban_rating(app: &tauri::AppHandle, id: &str, value: i64) -> Result<KanbanCard, String> {
    edit(app, |st| set_rating(st, id, value)).map(|(card, _)| card)
}

/// `kanban.order` — one `state::update` with the lane rewritten on the live
/// state, because the array order is not a card field: `apply_card_delta`
/// copies changed cards by id and would hand back the old lane. A rewind
/// restores card fields, never the lane, so the move logs one `board-order`
/// line (the board's own vocabulary, the same shape as `board-planet`).
pub fn kanban_order(
    app: &tauri::AppHandle,
    id: &str,
    index: Option<i64>,
    before: Option<&str>,
) -> Result<KanbanCard, String> {
    let (card, changed) = crate::state::update(app, |live| order_card(live, id, index, before))?;
    if changed {
        crate::event_log::append_best(
            app,
            "board-order",
            None,
            Some(&card.project_id),
            Some("agent"),
            true,
            &serde_json::json!({ "cardId": card.id, "status": card.status }),
        );
        let _ = tauri::Emitter::emit(app, "state:changed", ());
    }
    Ok(card)
}

/// The Needed inbox's later / skip, plus the line the UI logs for each.
pub fn needed_later(app: &tauri::AppHandle, id: &str) -> Result<KanbanCard, String> {
    needed_state(app, id, "later", "needed.later", "needed-later")
}

pub fn needed_skip(app: &tauri::AppHandle, id: &str) -> Result<KanbanCard, String> {
    needed_state(app, id, "skipped", "needed.skip", "needed-skip")
}

/// Restore a snoozed Needed: `needed_state = open`, `due_at` cleared.
pub(crate) fn reopen_needed(
    state: &mut PersistedState,
    id: &str,
) -> Result<(KanbanCard, bool), String> {
    const WHO: &str = "needed.reopen";
    let idx = index_of(state, id, WHO)?;
    if state.kanban_cards[idx].kind.as_deref() != Some("needed") {
        return Err(format!(
            "{WHO}: card {:?} is not a Needed card",
            state.kanban_cards[idx].id
        ));
    }
    if state.kanban_cards[idx].needed_state.as_deref() == Some("open")
        && state.kanban_cards[idx].due_at.is_none()
    {
        return Ok((state.kanban_cards[idx].clone(), false));
    }
    state.kanban_cards[idx].needed_state = Some("open".to_string());
    state.kanban_cards[idx].due_at = None;
    stamp(state, idx);
    Ok((state.kanban_cards[idx].clone(), true))
}

pub fn needed_reopen(app: &tauri::AppHandle, id: &str) -> Result<KanbanCard, String> {
    let (card, changed) = edit(app, |st| reopen_needed(st, id))?;
    if changed {
        crate::event_log::append_best(
            app,
            "needed-reopen",
            None,
            Some(&card.project_id),
            Some("agent"),
            true,
            &serde_json::json!({ "cardId": card.id }),
        );
    }
    Ok(card)
}

fn needed_state(
    app: &tauri::AppHandle,
    id: &str,
    state_name: &str,
    who: &str,
    event: &str,
) -> Result<KanbanCard, String> {
    let (card, changed) = edit(app, |st| set_needed_state(st, id, state_name, who))?;
    if changed {
        crate::event_log::append_best(
            app,
            event,
            None,
            Some(&card.project_id),
            Some("agent"),
            true,
            &serde_json::json!({ "cardId": card.id }),
        );
    }
    Ok(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::history::{parse_line, HistoryLine, KIND_CARD};
    use crate::state::{save_path, Project, Tag};

    fn card(id: &str, kind: &str, project: &str) -> KanbanCard {
        KanbanCard {
            id: id.into(),
            title: format!("Card {id}"),
            project_id: project.into(),
            window_id: None,
            kind: Some(kind.into()),
            status: "todo".into(),
            created_at: 1.0,
            last_touched_at: 1.0,
            completed_at: None,
            goal_aligned: true,
            clinical_or_master: false,
            points_awarded: 0,
            starred: false,
            notes: None,
            difficulty: None,
            subtasks: None,
            due_at: None,
            tag_ids: None,
            needed_state: None,
            needed_why: None,
            needed_answer: None,
            actor: None,
            assigned_agent_id: None,
            parent_id: None,
            rating: None,
            trackers: None,
            task_id: None,
            task_reason: None,
            links: None,
        }
    }

    fn planet(id: &str, name: &str) -> Project {
        Project {
            id: id.into(),
            name: name.into(),
            trackers: None,
            workspace_root: None,
            git_remote: None,
        }
    }

    fn board() -> PersistedState {
        let mut st = PersistedState::default();
        st.projects.push(planet("p-1", "Home"));
        st.projects.push(planet("p-2", "Mars"));
        st.tags.push(Tag {
            id: "t-1".into(),
            name: "Focus".into(),
            color: None,
        });
        st.tags.push(Tag {
            id: "t-2".into(),
            name: "Later".into(),
            color: None,
        });
        st.kanban_cards.push(card("c-a", "todo", "p-1"));
        st.kanban_cards.push(card("c-b", "todo", "p-1"));
        st.kanban_cards.push(card("c-c", "todo", "p-1"));
        st.kanban_cards.push(card("n-1", "needed", "p-1"));
        st.kanban_cards.push(card("c-win", "window", "p-1"));
        st
    }

    fn dir(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "orbitty-card-edit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// One step through the real save door and the real history writer, with
    /// the actor the socket stamps (`with_actor("ctl")` in `handle_conn`).
    fn run(
        tag: &str,
        f: impl FnOnce(&mut PersistedState) -> Result<(KanbanCard, bool), String>,
    ) -> (PersistedState, Vec<HistoryLine>) {
        let d = dir(tag);
        let state = d.join("state.json");
        let events = d.join("events.jsonl");
        save_path(&state, &board()).unwrap();
        crate::state::with_actor("ctl", || {
            crate::state::update_at_logged(&state, &events, |st| {
                f(st).map(|(card, _)| card)
            })
        })
        .unwrap();
        let after = crate::state::load_path(&state).unwrap();
        let raw = std::fs::read_to_string(&events).unwrap_or_default();
        let lines: Vec<_> = raw.lines().filter_map(parse_line).collect();
        let _ = std::fs::remove_dir_all(&d);
        (after, lines)
    }

    fn field(lines: &[HistoryLine], id: &str, key: &str) -> bool {
        lines
            .iter()
            .any(|l| l.kind == KIND_CARD && l.d == id && l.content["fields"].get(key).is_some())
    }

    #[test]
    fn nest_moves_the_child_and_writes_one_line() {
        let (st, lines) = run("nest", |st| nest_card(st, "c-a", "c-b"));
        assert_eq!(st_card(&st, "c-a").parent_id.as_deref(), Some("c-b"));
        assert_eq!(lines.len(), 1, "one history line");
        assert_eq!(lines[0].actor, "ctl");
        assert_eq!(lines[0].kind, KIND_CARD);
        assert_eq!(lines[0].content["fields"]["parentId"], "c-b");
        // The planet does not move when a card nests.
        assert_eq!(st_card(&st, "c-a").project_id, "p-1");
    }

    fn st_card<'a>(st: &'a PersistedState, id: &str) -> &'a KanbanCard {
        st.kanban_cards.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn nest_refuses_self_cycle_non_todo_and_missing_parent() {
        let mut st = board();
        assert!(nest_card(&mut st, "c-a", "c-a").is_err(), "self");
        assert!(nest_card(&mut st, "c-a", "ghost").is_err(), "missing parent");
        assert!(nest_card(&mut st, "c-a", "n-1").is_err(), "needed parent");
        assert!(nest_card(&mut st, "n-1", "c-a").is_err(), "needed child");
        assert!(nest_card(&mut st, "c-a", "c-win").is_err(), "window parent");
        // c-b under c-a, then c-a under c-b is a cycle.
        nest_card(&mut st, "c-b", "c-a").unwrap();
        assert!(nest_card(&mut st, "c-a", "c-b").is_err(), "cycle");
        // A deeper chain: c-c under c-b, so c-a under c-c is still a cycle.
        nest_card(&mut st, "c-c", "c-b").unwrap();
        assert!(nest_card(&mut st, "c-a", "c-c").is_err(), "deep cycle");
        // Nothing above the child moved on a refusal.
        assert_eq!(st_card(&st, "c-a").parent_id, None);
    }

    #[test]
    fn an_older_saved_loop_is_not_walked_forever() {
        let mut st = board();
        // A loop already on disk (an old client): c-a → c-b → c-a.
        st.kanban_cards[0].parent_id = Some("c-b".into());
        st.kanban_cards[1].parent_id = Some("c-a".into());
        assert!(nest_card(&mut st, "c-c", "c-a").is_err(), "cycle");
    }

    #[test]
    fn nest_is_allowed_under_a_done_card() {
        let mut st = board();
        st.kanban_cards[1].status = "done".into();
        let (card, changed) = nest_card(&mut st, "c-a", "c-b").unwrap();
        assert!(changed);
        assert_eq!(card.parent_id.as_deref(), Some("c-b"));
    }

    #[test]
    fn nest_again_and_unnest_top_level_write_nothing() {
        let mut st = board();
        nest_card(&mut st, "c-a", "c-b").unwrap();
        assert!(!nest_card(&mut st, "c-a", "c-b").unwrap().1, "same parent");
        let (card, changed) = unnest_card(&mut st, "c-a").unwrap();
        assert!(changed);
        assert_eq!(card.parent_id, None);
        assert!(!unnest_card(&mut st, "c-a").unwrap().1, "already top level");
    }

    #[test]
    fn title_planet_due_rating_change_one_field_each() {
        let mut st = board();
        assert_eq!(set_title(&mut st, "c-a", "  New name  ").unwrap().0.title, "New name");
        assert!(!set_title(&mut st, "c-a", "New name").unwrap().1, "same title");
        assert!(set_title(&mut st, "c-a", "   ").is_err(), "empty refused");
        // Planet by name, then by id; unknown and ambiguous refused.
        assert_eq!(set_planet(&mut st, "c-a", "mars").unwrap().0.project_id, "p-2");
        assert_eq!(set_planet(&mut st, "c-a", "p-1").unwrap().0.project_id, "p-1");
        assert!(set_planet(&mut st, "c-a", "ghost").is_err());
        st.projects.push(planet("p-3", "Mars"));
        assert!(set_planet(&mut st, "c-a", "Mars").is_err(), "ambiguous");
        assert_eq!(set_planet(&mut st, "c-a", "").unwrap().0.project_id, "");
        // Due is local noon; empty clears.
        let (card, changed) = set_due(&mut st, "c-a", "2099-12-31").unwrap();
        assert!(changed);
        let at = card.due_at.expect("due");
        use chrono::{Datelike, TimeZone, Timelike};
        let local = chrono::Local.timestamp_opt(at as i64, 0).unwrap();
        assert_eq!((local.year(), local.month(), local.day()), (2099, 12, 31));
        assert_eq!((local.hour(), local.minute()), (12, 0));
        assert!(set_due(&mut st, "c-a", "2099-13-01").is_err(), "bad date");
        assert!(set_due(&mut st, "c-a", "tomorrow").is_err(), "bad date");
        assert_eq!(set_due(&mut st, "c-a", "").unwrap().0.due_at, None);
        // Rating 1-7, 0 clears, anything else refused.
        assert_eq!(set_rating(&mut st, "c-a", 1).unwrap().0.rating, Some(1));
        assert_eq!(set_rating(&mut st, "c-a", 7).unwrap().0.rating, Some(7));
        assert_eq!(set_rating(&mut st, "c-a", 0).unwrap().0.rating, None);
        for bad in [8, -1, 99] {
            assert!(set_rating(&mut st, "c-a", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tag_add_and_rm_use_existing_tags_only() {
        let mut st = board();
        assert_eq!(
            set_tag(&mut st, "c-a", Some("t-1"), None).unwrap().0.tag_ids,
            Some(vec!["t-1".to_string()])
        );
        // By name, case-insensitive.
        assert_eq!(
            set_tag(&mut st, "c-a", Some("later"), None).unwrap().0.tag_ids,
            Some(vec!["t-1".to_string(), "t-2".to_string()])
        );
        assert!(!set_tag(&mut st, "c-a", Some("t-1"), None).unwrap().1, "already worn");
        assert!(set_tag(&mut st, "c-a", Some("ghost"), None).is_err(), "no new tag");
        assert!(set_tag(&mut st, "c-a", None, Some("t-2")).unwrap().1);
        assert!(!set_tag(&mut st, "c-a", None, Some("t-2")).unwrap().1, "not worn");
        // Last tag removed leaves no empty list.
        assert_eq!(set_tag(&mut st, "c-a", None, Some("t-1")).unwrap().0.tag_ids, None);
        // Exactly one of add / rm.
        assert!(set_tag(&mut st, "c-a", Some("t-1"), Some("t-2")).is_err());
        assert!(set_tag(&mut st, "c-a", None, None).is_err());
    }

    #[test]
    fn subtask_add_toggle_rm() {
        let mut st = board();
        let (card, changed) = set_subtask(&mut st, "c-a", Some("  First  "), None, None).unwrap();
        assert!(changed);
        let subs = card.subtasks.expect("subtasks");
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].title, "First");
        assert!(!subs[0].done);
        let sub_id = subs[0].id.clone();
        let checked = set_subtask(&mut st, "c-a", None, Some(&sub_id), None).unwrap().0;
        assert!(checked.subtasks.unwrap()[0].done, "toggles done");
        let toggled = set_subtask(&mut st, "c-a", None, Some(&sub_id), None).unwrap().0;
        assert!(!toggled.subtasks.unwrap()[0].done, "toggles back");
        assert!(set_subtask(&mut st, "c-a", None, Some("ghost"), None).is_err());
        assert!(set_subtask(&mut st, "c-a", Some(""), None, None).is_err(), "empty");
        // A second line, then the first goes: one line is left, not an empty list.
        assert!(set_subtask(&mut st, "c-a", Some("second"), None, None).unwrap().1);
        set_subtask(&mut st, "c-a", None, None, Some(&sub_id)).unwrap();
        assert_eq!(
            st_card(&st, "c-a").subtasks.as_ref().map(|s| s.len()),
            Some(1),
            "one line left"
        );
        let last = st_card(&st, "c-a").subtasks.clone().unwrap()[0].id.clone();
        set_subtask(&mut st, "c-a", None, None, Some(&last)).unwrap();
        assert!(st_card(&st, "c-a").subtasks.is_none(), "last line removed");
        assert!(set_subtask(&mut st, "c-a", None, None, Some("ghost")).is_err());
        assert!(set_subtask(&mut st, "c-a", Some("a"), Some(&sub_id), None).is_err(), "one mode");
        assert!(set_subtask(&mut st, "c-a", None, None, None).is_err(), "one mode");
    }

    #[test]
    fn needed_later_and_skip_are_needed_only() {
        let mut st = board();
        assert_eq!(
            set_needed_state(&mut st, "n-1", "later", "needed.later").unwrap().0.needed_state,
            Some("later".to_string())
        );
        assert!(!set_needed_state(&mut st, "n-1", "later", "needed.later").unwrap().1);
        assert_eq!(
            set_needed_state(&mut st, "n-1", "skipped", "needed.skip").unwrap().0.needed_state,
            Some("skipped".to_string())
        );
        assert!(set_needed_state(&mut st, "c-a", "later", "needed.later").is_err(), "todo");
        assert!(set_needed_state(&mut st, "n-1", "open", "needed.later").is_err(), "bad state");
    }

    #[test]
    fn needed_reopen_restores_snoozed_card_and_rejects_todo() {
        let mut st = board();
        let later = set_needed_state(&mut st, "n-1", "later", "needed.later").unwrap().0;
        assert_eq!(later.needed_state.as_deref(), Some("later"));
        assert!(later.due_at.is_some());
        let (open, changed) = reopen_needed(&mut st, "n-1").unwrap();
        assert!(changed);
        assert_eq!(open.needed_state.as_deref(), Some("open"));
        assert_eq!(open.due_at, None);
        assert!(reopen_needed(&mut st, "c-a").is_err(), "todo");
    }

    #[test]
    fn a_no_op_step_writes_no_history_line() {
        let (_, lines) = run("noop-unnest", |st| unnest_card(st, "c-a"));
        assert!(lines.is_empty(), "a no-op writes no line");
        let (_, lines) = run("noop-title", |st| set_title(st, "c-a", "Card c-a"));
        assert!(lines.is_empty(), "the same title is no line");
        let (_, lines) = run("noop-rating", |st| set_rating(st, "c-a", 0));
        assert!(lines.is_empty(), "clearing an absent rating is no line");
    }

    fn lane_ids(st: &PersistedState, status: &str, project: &str) -> Vec<String> {
        st.kanban_cards
            .iter()
            .filter(|c| in_lane(c, status, project))
            .map(|c| c.id.clone())
            .collect()
    }

    /// A refusal through the real save door: the honest error, and the saved
    /// array exactly as it was seeded (no save happened).
    fn refused(
        tag: &str,
        f: impl FnOnce(&mut PersistedState) -> Result<(KanbanCard, bool), String>,
    ) -> String {
        let d = dir(tag);
        let state = d.join("state.json");
        let events = d.join("events.jsonl");
        let seeded = board();
        save_path(&state, &seeded).unwrap();
        let err = crate::state::with_actor("ctl", || {
            crate::state::update_at_logged(&state, &events, |st| f(st).map(|(card, _)| card))
        })
        .expect_err("refused");
        let after = crate::state::load_path(&state).unwrap();
        let want: Vec<&str> = seeded.kanban_cards.iter().map(|c| c.id.as_str()).collect();
        let got: Vec<&str> = after.kanban_cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(got, want, "{tag}: a refusal writes nothing");
        let _ = std::fs::remove_dir_all(&d);
        err
    }

    #[test]
    fn order_to_index_zero_puts_the_card_first() {
        let (st, lines) = run("order-top", |st| order_card(st, "c-c", Some(0), None));
        assert_eq!(
            lane_ids(&st, "todo", "p-1"),
            vec!["c-c".to_string(), "c-a".to_string(), "c-b".to_string()],
            "the moved card is first in its column's lane"
        );
        // The order is not a card field, so no rewind line: the move is the
        // array itself (one save).
        assert!(lines.is_empty(), "no card field changed");
        // Every card outside the lane kept its array slot.
        assert_eq!(st.kanban_cards[3].id, "n-1");
        assert_eq!(st.kanban_cards[4].id, "c-win");
    }

    #[test]
    fn order_before_swaps_two_todos_on_one_planet() {
        let mut st = board();
        let (card, changed) = order_card(&mut st, "c-c", None, Some("c-b")).unwrap();
        assert!(changed);
        assert_eq!(card.id, "c-c");
        assert_eq!(
            lane_ids(&st, "todo", "p-1"),
            vec!["c-a".to_string(), "c-c".to_string(), "c-b".to_string()],
            "c-c sits just above c-b"
        );
        // Before the top card is index 0.
        order_card(&mut st, "c-b", None, Some("c-a")).unwrap();
        assert_eq!(
            lane_ids(&st, "todo", "p-1"),
            vec!["c-b".to_string(), "c-a".to_string(), "c-c".to_string()]
        );
        // The bottom slot is the last index, and the same place is a no-op.
        assert!(order_card(&mut st, "c-a", Some(2), None).unwrap().1);
        assert_eq!(
            lane_ids(&st, "todo", "p-1"),
            vec!["c-b".to_string(), "c-c".to_string(), "c-a".to_string()]
        );
        assert!(!order_card(&mut st, "c-a", Some(2), None).unwrap().1, "already there");
    }

    #[test]
    fn order_refuses_a_needed_card_and_the_array_is_unchanged() {
        let why = refused("order-needed", |st| order_card(st, "n-1", Some(0), None));
        assert!(why.contains("not a todo"), "{why}");
        let why = refused("order-needed-mark", |st| order_card(st, "c-a", None, Some("n-1")));
        assert!(why.contains("not a todo"), "{why}");
        // The window card is not in a lane either.
        let why = refused("order-window", |st| order_card(st, "c-win", Some(0), None));
        assert!(why.contains("not a todo"), "{why}");
        let why = refused("order-window-mark", |st| order_card(st, "c-a", None, Some("c-win")));
        assert!(why.contains("not a todo"), "{why}");
    }

    #[test]
    fn order_refuses_a_card_on_another_planet() {
        let mut st = board();
        st.kanban_cards.push(card("c-mars", "todo", "p-2"));
        let why = order_card(&mut st, "c-a", None, Some("c-mars")).unwrap_err();
        assert!(why.contains("another planet"), "{why}");
        let why = refused("order-planet", |st| {
            st.kanban_cards.push(card("c-mars", "todo", "p-2"));
            order_card(st, "c-a", None, Some("c-mars"))
        });
        assert!(why.contains("another planet"), "{why}");
    }

    #[test]
    fn order_refuses_a_nested_card_a_other_column_and_a_bad_index() {
        let mut st = board();
        // A nested card rides its parent's row.
        nest_card(&mut st, "c-c", "c-a").unwrap();
        let why = order_card(&mut st, "c-c", Some(0), None).unwrap_err();
        assert!(why.contains("nested"), "{why}");
        let why = order_card(&mut st, "c-a", None, Some("c-c")).unwrap_err();
        assert!(why.contains("nested"), "{why}");
        // Different column, same planet.
        st.kanban_cards[1].status = "doing".into();
        let why = order_card(&mut st, "c-a", None, Some("c-b")).unwrap_err();
        assert!(why.contains("one column"), "{why}");
        // A doing card moves in the doing lane only.
        assert_eq!(order_card(&mut st, "c-b", Some(0), None).unwrap().0.status, "doing");
        // Bad index, both modes, and neither.
        for bad in [-1, 3, 99] {
            let why = order_card(&mut st, "c-a", Some(bad), None).unwrap_err();
            assert!(why.contains("outside this lane"), "{bad}: {why}");
        }
        let why = order_card(&mut st, "c-a", Some(0), Some("c-b")).unwrap_err();
        assert!(why.contains("exactly one"), "{why}");
        let why = order_card(&mut st, "c-a", None, None).unwrap_err();
        assert!(why.contains("exactly one"), "{why}");
        let why = order_card(&mut st, "c-a", None, Some("ghost")).unwrap_err();
        assert!(why.contains("unknown card id"), "{why}");
        let why = order_card(&mut st, "c-a", None, Some("c-a")).unwrap_err();
        assert!(why.contains("before itself"), "{why}");
        let why = order_card(&mut st, "ghost", Some(0), None).unwrap_err();
        assert!(why.contains("unknown card id"), "{why}");
    }

    #[test]
    fn each_edit_writes_the_field_it_names() {
        // One line, one field, actor ctl — the door every B verb rides.
        type Step = Box<dyn Fn(&mut PersistedState) -> Result<(KanbanCard, bool), String>>;
        let cases: Vec<(&str, Step, &str)> = vec![
            ("nest", Box::new(|st| nest_card(st, "c-a", "c-b")), "parentId"),
            ("title", Box::new(|st| set_title(st, "c-a", "Renamed")), "title"),
            ("planet", Box::new(|st| set_planet(st, "c-a", "p-2")), "projectId"),
            ("due", Box::new(|st| set_due(st, "c-a", "2099-01-02")), "dueAt"),
            ("tag", Box::new(|st| set_tag(st, "c-a", Some("t-1"), None)), "tagIds"),
            (
                "subtask",
                Box::new(|st| set_subtask(st, "c-a", Some("one"), None, None)),
                "subtasks",
            ),
            ("rating", Box::new(|st| set_rating(st, "c-a", 5)), "rating"),
            (
                "needed-later",
                Box::new(|st| set_needed_state(st, "n-1", "later", "needed.later")),
                "neededState",
            ),
        ];
        for (tag, step, key) in cases {
            let (_, lines) = run(tag, step);
            assert!(
                field(&lines, if tag == "needed-later" { "n-1" } else { "c-a" }, key),
                "{tag} writes a {key} line"
            );
        }
    }
}
