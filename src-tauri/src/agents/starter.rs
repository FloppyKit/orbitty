//! Alpha mini story. Rust-owned `starterStory` plus a pure planner.
//!
//! Executors re-check their flag inside `state::update` (the write lock is
//! not reentrant, so they never run on the save path or the AppKit thread).
//! Habitat reads outpost bits from an atomic; it does no state I/O.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use tauri::Emitter;

use crate::state::{PersistedState, StarterStory};

pub const ID_COMMS: &str = "c-starter-comms";
pub const ID_STARS: &str = "c-starter-stars";
pub const ID_BOARD: &str = "c-starter-board";
pub const ID_CLAIM: &str = "c-starter-claim";

const STARTER_IDS: [&str; 4] = [ID_COMMS, ID_STARS, ID_BOARD, ID_CLAIM];

const INTRO_LINES: [&str; 2] = [
    "Hi, I'm your companion. Comms is up — press ⌘⇧O anytime to call your wheel and planets.",
    "What is one thing you want to move forward or protect today?",
];

const PLANTED_LINE: &str =
    "Planted on your planet. When you pause, the Stars plot is ready to build.";

/// Low 2 bits = Comms, next 2 bits = Stars. 0 Hidden, 1 Plot, 2 Built.
static OUTPOSTS: AtomicU8 = AtomicU8::new(0);

/// Ms since process start of the last act. Memory only — never state.json.
static LAST_ACT_MS: AtomicU64 = AtomicU64::new(0);

pub fn boot(app: &tauri::AppHandle) {
    note_act();
    let _ = crate::state::update(app, |st| {
        arm(st);
        let _ = view(st);
        Ok(())
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outpost {
    Comms,
    Stars,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutpostVisual {
    Hidden = 0,
    Plot = 1,
    Built = 2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Seed(String),
    MarkBuilt(Outpost),
    Complete(String),
    Intro,
}

#[derive(Clone, Debug)]
pub struct StarterView {
    pub story: StarterStory,
    pub claim_project_id: Option<String>,
    pub comms_status: Option<String>,
    pub stars_status: Option<String>,
    pub starter_id_present: bool,
}

/// Boot arm. `v == 0` becomes 1. Any claim, project, or card is a veteran
/// (story off, both outposts built). A fresh profile hides the companion
/// so beat 4 is its first appearance.
pub fn arm(state: &mut PersistedState) {
    if state.starter_story.v != 0 {
        return;
    }
    state.starter_story.v = 1;
    let veteran = !state.claims.is_empty()
        || !state.projects.is_empty()
        || !state.kanban_cards.is_empty();
    if veteran {
        state.starter_story.skipped = true;
        state.starter_story.coach_done = true;
        state.starter_story.comms_built = true;
        state.starter_story.stars_built = true;
        state.starter_story.intro_done = true;
        state.starter_story.first_sapling_done = true;
        state.starter_story.stars_plot_ready = true;
    } else {
        state.companion.visible = false;
    }
}

/// Fresh profiles stay quiet until Comms is built. Veterans always pass.
pub fn companion_unlocked(state: &PersistedState) -> bool {
    state.starter_story.skipped
        || state.starter_story.comms_built
        || state.starter_story.v == 0
}

static COACH_HOLD: AtomicBool = AtomicBool::new(false);

/// Fresh profile, no claim yet: the coach line stays until the user acts.
pub fn coach_holds(v: u8, coach_done: bool, skipped: bool, claims_empty: bool) -> bool {
    v == 1 && !coach_done && !skipped && claims_empty
}

fn note_coach_hold(state: &PersistedState) {
    COACH_HOLD.store(
        coach_holds(
            state.starter_story.v,
            state.starter_story.coach_done,
            state.starter_story.skipped,
            state.claims.is_empty(),
        ),
        Ordering::Relaxed,
    );
}

pub fn coach_hold() -> bool {
    COACH_HOLD.load(Ordering::Relaxed)
}

pub fn view(state: &PersistedState) -> StarterView {
    note_coach_hold(state);
    refresh_outposts(state);
    StarterView {
        story: state.starter_story.clone(),
        claim_project_id: claim_project_id(state),
        comms_status: card_status(state, ID_COMMS),
        stars_status: card_status(state, ID_STARS),
        starter_id_present: starter_id_present(state),
    }
}

/// Pure. `skipped` or never-evaluated yields nothing. Applying the acts
/// and planning again reaches a fixed point (Intro follows MarkBuilt on
/// the next plan, then stops).
pub fn plan(v: &StarterView) -> Vec<Act> {
    if v.story.skipped || v.story.v == 0 {
        return Vec::new();
    }
    let mut acts = Vec::new();
    if v.story.seeded_project_id.is_none() {
        if let Some(pid) = &v.claim_project_id {
            if !v.starter_id_present {
                acts.push(Act::Seed(pid.clone()));
            }
        }
    }
    push_build_act(
        &mut acts,
        Outpost::Comms,
        ID_COMMS,
        v.comms_status.as_deref(),
        v.story.comms_built,
    );
    push_build_act(
        &mut acts,
        Outpost::Stars,
        ID_STARS,
        v.stars_status.as_deref(),
        v.story.stars_built,
    );
    if v.story.comms_built && !v.story.intro_done {
        acts.push(Act::Intro);
    }
    acts
}

fn push_build_act(
    acts: &mut Vec<Act>,
    kind: Outpost,
    card_id: &str,
    status: Option<&str>,
    built: bool,
) {
    let Some(status) = status else {
        return;
    };
    if status == "done" && !built {
        acts.push(Act::MarkBuilt(kind));
    } else if built && status != "done" {
        acts.push(Act::Complete(card_id.to_string()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOrigin {
    User,
    Background,
}

/// Rail persists tag themselves `"rail"` (the 30s touch save included).
/// Board and Yard automatic saves tag themselves `"background"`.
/// A missing tag, or any other tag, is a user save. Unknown tags stay User.
pub fn save_origin(tag: Option<&str>) -> SaveOrigin {
    match tag {
        Some("rail") | Some("background") => SaveOrigin::Background,
        _ => SaveOrigin::User,
    }
}

/// User saves move the idle clock to `now_ms`. Background saves leave it.
pub fn last_act_after_save(prev_ms: u64, now_ms: u64, origin: SaveOrigin) -> u64 {
    match origin {
        SaveOrigin::User => now_ms,
        SaveOrigin::Background => prev_ms,
    }
}

pub fn after_save(app: &tauri::AppHandle, view: StarterView, origin: SaveOrigin) {
    LAST_ACT_MS.store(
        last_act_after_save(
            LAST_ACT_MS.load(Ordering::Relaxed),
            glow_clock_ms(),
            origin,
        ),
        Ordering::Relaxed,
    );
    if view.story.comms_built
        && !view.story.skipped
        && !view.story.stars_built
        && !view.story.stars_plot_ready
        && !view.story.first_sapling_done
        && idle_ms(glow_clock_ms(), LAST_ACT_MS.load(Ordering::Relaxed)) >= NUDGE_DELAY_MS
    {
        let app = app.clone();
        std::thread::spawn(move || {
            let _ = mark_stars_ready(&app);
        });
    }
    let acts = plan(&view);
    if acts.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || run_acts(&app, &acts));
}

fn run_acts(app: &tauri::AppHandle, acts: &[Act]) {
    for act in acts {
        match act {
            Act::Seed(pid) => exec_seed(app, pid),
            Act::MarkBuilt(kind) => {
                if mark_built(app, *kind) {
                    open_follow_on(app, *kind);
                }
            }
            Act::Complete(id) => {
                let _ = crate::board::kanban_move(app, id, "done");
            }
            Act::Intro => {
                exec_intro(app);
            }
        }
    }
}

/// Check-and-set. Does not insert the old 4 dummy tutorial cards.
/// A second call, or a starter id already in cards or tombstones, is a no-op.
pub fn apply_seed(state: &mut PersistedState, project_id: &str) -> bool {
    if state.starter_story.skipped || state.starter_story.v == 0 {
        return false;
    }
    if state.starter_story.seeded_project_id.is_some() || starter_id_present(state) {
        return false;
    }
    state.starter_story.seeded_project_id = Some(project_id.to_string());
    state.starter_story.coach_done = true;
    crate::todo_trees::reconcile(state);
    true
}

fn exec_seed(app: &tauri::AppHandle, project_id: &str) {
    let did = match crate::state::update(app, |st| {
        let did = apply_seed(st, project_id);
        if did {
            let _ = view(st);
        }
        Ok(did)
    }) {
        Ok(v) => v,
        _ => return,
    };
    if did {
        let _ = app.emit("state:changed", ());
    }
}

pub fn apply_mark_built(state: &mut PersistedState, kind: Outpost) -> bool {
    let flag = match kind {
        Outpost::Comms => &mut state.starter_story.comms_built,
        Outpost::Stars => &mut state.starter_story.stars_built,
    };
    if *flag {
        return false;
    }
    *flag = true;
    true
}

pub fn mark_built(app: &tauri::AppHandle, kind: Outpost) -> bool {
    let newly = match crate::state::update(app, |st| {
        let newly = apply_mark_built(st, kind);
        let _ = view(st);
        Ok(newly)
    }) {
        Ok(v) => v,
        Err(_) => false,
    };
    if newly {
        let _ = app.emit("state:changed", ());
    }
    newly
}

/// Plot arrival, or a build card completed with no walker. `newly` opens
/// the matching window once. The card goes Done through `kanban_move`
/// when it still exists.
pub fn outpost_built(app: &tauri::AppHandle, kind: Outpost) {
    let newly = mark_built(app, kind);
    let id = match kind {
        Outpost::Comms => ID_COMMS,
        Outpost::Stars => ID_STARS,
    };
    let _ = crate::board::kanban_move(app, id, "done");
    if newly {
        open_follow_on(app, kind);
    }
}

fn open_follow_on(app: &tauri::AppHandle, kind: Outpost) {
    match kind {
        Outpost::Comms => {
            exec_intro(app);
            let _ = crate::panes::show_companion(app);
            let _ = app.emit("starter:comms-ready", ());
        }
        Outpost::Stars => {
            let _ = crate::panes::show_shared_pane(app, "stars");
        }
    }
}

pub fn apply_intro(state: &mut PersistedState) -> bool {
    if state.starter_story.intro_done || !state.starter_story.comms_built {
        return false;
    }
    state.starter_story.intro_done = true;
    for line in INTRO_LINES {
        state.companion.push_turn("them", line);
    }
    if let Some(last) = INTRO_LINES.last() {
        state.companion.last_bot_line = (*last).to_string();
    }
    true
}

fn exec_intro(app: &tauri::AppHandle) {
    let did = crate::state::update(app, |st| {
        let did = apply_intro(st);
        if did {
            let _ = view(st);
        }
        Ok(did)
    })
    .unwrap_or(false);
    if did {
        let _ = app.emit("state:changed", ());
    }
}

#[cfg(test)]
pub fn apply_complete(state: &mut PersistedState, id: &str) {
    let Some(card) = state.kanban_cards.iter_mut().find(|c| c.id == id) else {
        return;
    };
    if card.status == "done" {
        return;
    }
    card.status = "done".into();
}

#[cfg(test)]
pub fn apply_act(state: &mut PersistedState, act: &Act) {
    match act {
        Act::Seed(pid) => {
            apply_seed(state, pid);
        }
        Act::MarkBuilt(kind) => {
            apply_mark_built(state, *kind);
        }
        Act::Complete(id) => apply_complete(state, id),
        Act::Intro => {
            apply_intro(state);
        }
    }
}

pub fn set_coach_done(app: &tauri::AppHandle) -> Result<(), String> {
    crate::state::update(app, |st| {
        st.starter_story.coach_done = true;
        let _ = view(st);
        Ok(())
    })
}

pub fn apply_mark_stars_ready(state: &mut PersistedState) -> bool {
    if state.starter_story.skipped || state.starter_story.stars_plot_ready {
        return false;
    }
    if !state.starter_story.comms_built {
        return false;
    }
    state.starter_story.stars_plot_ready = true;
    true
}

pub fn mark_stars_ready(app: &tauri::AppHandle) -> Result<(), String> {
    let newly = crate::state::update(app, |st| {
        let newly = apply_mark_stars_ready(st);
        if newly {
            let _ = view(st);
        }
        Ok(newly)
    })?;
    if newly {
        let _ = app.emit("state:changed", ());
    }
    Ok(())
}

pub fn land_empty_planet(
    app: &tauri::AppHandle,
    project_id: Option<String>,
) -> Result<(), String> {
    crate::state::update(app, |st| {
        st.starter_story.coach_done = true;
        if let Some(pid) = project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if st.starter_story.seeded_project_id.is_none() {
                st.starter_story.seeded_project_id = Some(pid.to_string());
            }
        }
        let _ = view(st);
        Ok(())
    })?;
    let _ = app.emit("state:changed", ());
    Ok(())
}

pub fn apply_plant_first_sapling(state: &mut PersistedState, title: &str) -> Result<bool, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("need a sapling title".into());
    }
    if state.starter_story.skipped || state.starter_story.first_sapling_done {
        return Ok(false);
    }
    let pid = state
        .starter_story
        .seeded_project_id
        .clone()
        .or_else(|| state.projects.first().map(|p| p.id.clone()))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "no planet yet".to_string())?;
    let now = now_secs();
    state.kanban_cards.push(crate::board::todo_card(
        crate::board::new_id("c"),
        title,
        &pid,
        "todo",
        "user",
        None,
        now,
    ));
    state.starter_story.first_sapling_done = true;
    state.starter_story.stars_plot_ready = true;
    crate::todo_trees::reconcile(state);
    state.companion.push_turn("them", PLANTED_LINE);
    state.companion.last_bot_line = PLANTED_LINE.to_string();
    Ok(true)
}

pub fn plant_first_sapling(app: &tauri::AppHandle, title: String) -> Result<(), String> {
    let did = crate::state::update(app, |st| {
        let did = apply_plant_first_sapling(st, &title)?;
        if did {
            let _ = view(st);
        }
        Ok(did)
    })?;
    if did {
        let _ = app.emit("state:changed", ());
    }
    Ok(())
}

/// Habitat chore key. Never the card id: enqueue dedups on `card_id`, and
/// the build card's Plant chore would swallow a build keyed the same way.
pub fn build_chore_key(kind: Outpost) -> String {
    match kind {
        Outpost::Comms => "outpost:comms".into(),
        Outpost::Stars => "outpost:stars".into(),
    }
}

pub fn outpost_visual(story: &StarterStory, kind: Outpost) -> OutpostVisual {
    if story.skipped || built_flag(story, kind) {
        return OutpostVisual::Built;
    }
    match kind {
        Outpost::Comms => {
            if story.seeded_project_id.is_some() {
                OutpostVisual::Plot
            } else {
                OutpostVisual::Hidden
            }
        }
        Outpost::Stars => {
            if story.comms_built && (story.stars_plot_ready || story.first_sapling_done) {
                OutpostVisual::Plot
            } else {
                OutpostVisual::Hidden
            }
        }
    }
}

pub fn outpost_visual_now(kind: Outpost) -> OutpostVisual {
    let bits = OUTPOSTS.load(Ordering::Relaxed);
    let raw = match kind {
        Outpost::Comms => bits & 0b11,
        Outpost::Stars => (bits >> 2) & 0b11,
    };
    match raw {
        1 => OutpostVisual::Plot,
        2 => OutpostVisual::Built,
        _ => OutpostVisual::Hidden,
    }
}

fn built_flag(story: &StarterStory, kind: Outpost) -> bool {
    match kind {
        Outpost::Comms => story.comms_built,
        Outpost::Stars => story.stars_built,
    }
}

fn refresh_outposts(state: &PersistedState) {
    let comms = outpost_visual(&state.starter_story, Outpost::Comms) as u8;
    let stars = outpost_visual(&state.starter_story, Outpost::Stars) as u8;
    OUTPOSTS.store(comms | (stars << 2), Ordering::Relaxed);
}

fn starter_id_present(state: &PersistedState) -> bool {
    let hit = |id: &str| STARTER_IDS.contains(&id);
    state.kanban_cards.iter().any(|c| hit(&c.id))
        || state.card_tombstones.iter().any(|t| hit(&t.id))
}

fn card_status(state: &PersistedState, id: &str) -> Option<String> {
    state
        .kanban_cards
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.status.clone())
}

fn claim_project_id(state: &PersistedState) -> Option<String> {
    let pid = state.claims.first()?.project_id.clone();
    if pid.is_empty() {
        return None;
    }
    if state.projects.iter().any(|p| p.id == pid) {
        Some(pid)
    } else {
        None
    }
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Arbitrary pick, Matt 2026-10-06. Committed value stays 45s.
pub const NUDGE_DELAY_MS: u64 = 45_000;

fn mono_start() -> &'static Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now)
}

pub fn glow_clock_ms() -> u64 {
    mono_start().elapsed().as_millis() as u64
}

pub fn note_act() {
    LAST_ACT_MS.store(glow_clock_ms(), Ordering::Relaxed);
}

pub fn idle_ms(now_ms: u64, last_act_ms: u64) -> u64 {
    now_ms.saturating_sub(last_act_ms)
}

pub fn nudge_target(comms: OutpostVisual, stars: OutpostVisual, idle_ms: u64) -> Option<Outpost> {
    if idle_ms < NUDGE_DELAY_MS {
        return None;
    }
    if comms == OutpostVisual::Plot {
        return Some(Outpost::Comms);
    }
    if stars == OutpostVisual::Plot {
        return Some(Outpost::Stars);
    }
    None
}

pub fn glow_now() -> Option<Outpost> {
    nudge_target(
        outpost_visual_now(Outpost::Comms),
        outpost_visual_now(Outpost::Stars),
        idle_ms(glow_clock_ms(), LAST_ACT_MS.load(Ordering::Relaxed)),
    )
}

pub fn glow_alpha(t_ms: u64, reduce: bool) -> f64 {
    if reduce {
        return 0.9;
    }
    let t = t_ms as f64;
    0.55 + 0.35 * (0.5 - 0.5 * (std::f64::consts::TAU * t / 1600.0).cos())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{CardTombstone, Claim, Project};

    fn project(id: &str) -> Project {
        serde_json::from_value(serde_json::json!({ "id": id, "name": id })).unwrap()
    }

    fn claim(window: &str, project_id: &str) -> Claim {
        serde_json::from_value(serde_json::json!({
            "windowId": window,
            "projectId": project_id,
        }))
        .unwrap()
    }

    fn fresh_claimed(pid: &str) -> PersistedState {
        let mut s = PersistedState::default();
        arm(&mut s);
        s.projects.push(project(pid));
        s.claims.push(claim("w", pid));
        s
    }

    fn assert_veteran(s: &PersistedState) {
        assert_eq!(s.starter_story.v, 1);
        assert!(s.starter_story.skipped);
        assert!(s.starter_story.coach_done);
        assert!(s.starter_story.comms_built);
        assert!(s.starter_story.stars_built);
        assert!(s.starter_story.intro_done);
        assert!(s.starter_story.first_sapling_done);
        assert!(s.starter_story.stars_plot_ready);
        assert!(s.companion.visible);
        assert!(companion_unlocked(s));
    }

    #[test]
    fn s1_boot_arm_fresh_flags_and_veteran_skip() {
        let mut fresh = PersistedState::default();
        assert!(fresh.companion.visible);
        assert_eq!(fresh.starter_story.v, 0);
        arm(&mut fresh);
        assert_eq!(fresh.starter_story.v, 1);
        assert!(!fresh.starter_story.skipped);
        assert!(!fresh.starter_story.coach_done);
        assert!(fresh.starter_story.seeded_project_id.is_none());
        assert!(!fresh.starter_story.comms_built);
        assert!(!fresh.starter_story.stars_built);
        assert!(!fresh.starter_story.intro_done);
        assert!(!fresh.starter_story.first_sapling_done);
        assert!(!fresh.starter_story.stars_plot_ready);
        assert!(!fresh.companion.visible);
        assert!(!companion_unlocked(&fresh));
        assert!(coach_holds(fresh.starter_story.v, false, false, true));
        assert!(!coach_holds(fresh.starter_story.v, false, false, false));

        let mut with_claim = PersistedState::default();
        with_claim.claims.push(claim("w", "p"));
        arm(&mut with_claim);
        assert_veteran(&with_claim);

        let mut with_project = PersistedState::default();
        with_project.projects.push(project("p"));
        arm(&mut with_project);
        assert_veteran(&with_project);

        let mut with_card = PersistedState::default();
        with_card.kanban_cards.push(crate::board::todo_card(
            "c-old".into(),
            "Old",
            "p",
            "todo",
            "user",
            None,
            1.0,
        ));
        arm(&mut with_card);
        assert_veteran(&with_card);
    }

    #[test]
    fn s2_first_claim_plans_seed_and_apply_writes_no_dummy_cards() {
        let mut s = fresh_claimed("planet-a");
        s.projects.push(project("other"));
        s.claims.push(claim("w2", "other"));
        let acts = plan(&view(&s));
        assert_eq!(acts, vec![Act::Seed("planet-a".into())]);
        apply_act(&mut s, &acts[0]);
        assert!(s.kanban_cards.is_empty());
        assert_eq!(s.starter_story.seeded_project_id.as_deref(), Some("planet-a"));
        assert!(s.starter_story.coach_done);
        assert_eq!(outpost_visual(&s.starter_story, Outpost::Comms), OutpostVisual::Plot);
        assert_eq!(outpost_visual(&s.starter_story, Outpost::Stars), OutpostVisual::Hidden);
        assert!(!apply_seed(&mut s, "planet-a"));
        assert!(s.kanban_cards.is_empty());
    }

    #[test]
    fn s2a_seeded_flag_alone_blocks_seed() {
        let mut s = fresh_claimed("planet-a");
        s.starter_story.seeded_project_id = Some("planet-a".into());
        assert!(s.kanban_cards.is_empty());
        assert!(s.card_tombstones.is_empty());
        let n = s.kanban_cards.len();
        assert!(!apply_seed(&mut s, "planet-a"));
        assert_eq!(s.kanban_cards.len(), n);
        assert!(plan(&view(&s))
            .iter()
            .all(|a| !matches!(a, Act::Seed(_))));
    }

    #[test]
    fn s2b_id_or_tombstone_alone_blocks_apply_seed() {
        let mut tomb = fresh_claimed("p");
        assert!(tomb.starter_story.seeded_project_id.is_none());
        tomb.card_tombstones.push(CardTombstone {
            id: ID_BOARD.into(),
            last_touched_at: 1.0,
        });
        assert!(!apply_seed(&mut tomb, "p"));
        assert!(tomb.kanban_cards.is_empty());
        assert!(tomb.starter_story.seeded_project_id.is_none());

        let mut card = fresh_claimed("p");
        assert!(card.starter_story.seeded_project_id.is_none());
        card.kanban_cards.push(crate::board::todo_card(
            ID_COMMS.into(),
            "x",
            "p",
            "todo",
            "user",
            None,
            1.0,
        ));
        assert!(!apply_seed(&mut card, "p"));
        assert_eq!(card.kanban_cards.len(), 1);
        assert_eq!(card.kanban_cards[0].id, ID_COMMS);
        assert!(card.starter_story.seeded_project_id.is_none());
    }

    #[test]
    fn s3_seed_is_idempotent() {
        let mut s = fresh_claimed("p");
        assert!(apply_seed(&mut s, "p"));
        assert!(!apply_seed(&mut s, "p"));
        assert!(s.kanban_cards.is_empty());
        assert!(plan(&view(&s)).is_empty());
    }

    #[test]
    fn s4_starter_id_in_cards_or_tombstones_blocks_seed() {
        let mut tomb = fresh_claimed("p");
        tomb.card_tombstones.push(CardTombstone {
            id: ID_BOARD.into(),
            last_touched_at: 1.0,
        });
        assert!(plan(&view(&tomb))
            .iter()
            .all(|a| !matches!(a, Act::Seed(_))));

        let mut card = fresh_claimed("p");
        card.kanban_cards.push(crate::board::todo_card(
            ID_COMMS.into(),
            "x",
            "p",
            "todo",
            "user",
            None,
            1.0,
        ));
        assert!(plan(&view(&card))
            .iter()
            .all(|a| !matches!(a, Act::Seed(_))));
    }

    #[test]
    fn s5_no_seed_when_skipped_unevaluated_or_unclaimed() {
        let mut skipped = fresh_claimed("p");
        skipped.starter_story.skipped = true;
        assert!(plan(&view(&skipped)).is_empty());

        let mut unevaluated = fresh_claimed("p");
        unevaluated.starter_story.v = 0;
        assert!(plan(&view(&unevaluated)).is_empty());

        let mut bare = PersistedState::default();
        arm(&mut bare);
        bare.projects.push(project("p"));
        assert!(plan(&view(&bare))
            .iter()
            .all(|a| !matches!(a, Act::Seed(_))));
    }

    #[test]
    fn s6_legacy_build_cards_still_reconcile() {
        let mut done_unbuilt = fresh_claimed("p");
        apply_seed(&mut done_unbuilt, "p");
        done_unbuilt.starter_story.intro_done = true;
        done_unbuilt.kanban_cards.push(crate::board::todo_card(
            ID_COMMS.into(),
            "Build Comms",
            "p",
            "done",
            "starter",
            None,
            1.0,
        ));
        let acts = plan(&view(&done_unbuilt));
        assert_eq!(acts, vec![Act::MarkBuilt(Outpost::Comms)]);
        for act in &acts {
            apply_act(&mut done_unbuilt, act);
        }
        assert!(done_unbuilt.starter_story.comms_built);
        assert!(plan(&view(&done_unbuilt)).is_empty());

        let mut built_todo = fresh_claimed("p");
        apply_seed(&mut built_todo, "p");
        built_todo.starter_story.intro_done = true;
        built_todo.starter_story.comms_built = true;
        built_todo.kanban_cards.push(crate::board::todo_card(
            ID_COMMS.into(),
            "Build Comms",
            "p",
            "todo",
            "starter",
            None,
            1.0,
        ));
        let acts = plan(&view(&built_todo));
        assert_eq!(acts, vec![Act::Complete(ID_COMMS.into())]);
        for act in &acts {
            apply_act(&mut built_todo, act);
        }
        assert_eq!(
            built_todo
                .kanban_cards
                .iter()
                .find(|c| c.id == ID_COMMS)
                .unwrap()
                .status,
            "done"
        );
        assert!(plan(&view(&built_todo)).is_empty());

        let mut both = fresh_claimed("p");
        apply_seed(&mut both, "p");
        both.starter_story.comms_built = true;
        both.starter_story.stars_built = true;
        both.starter_story.intro_done = true;
        both.kanban_cards.push(crate::board::todo_card(
            ID_COMMS.into(),
            "Build Comms",
            "p",
            "done",
            "starter",
            None,
            1.0,
        ));
        both.kanban_cards.push(crate::board::todo_card(
            ID_STARS.into(),
            "Build Stars",
            "p",
            "done",
            "starter",
            None,
            2.0,
        ));
        assert!(plan(&view(&both)).is_empty());
    }

    #[test]
    fn s7_intro_once_two_them_lines() {
        let mut s = fresh_claimed("p");
        s.starter_story.seeded_project_id = Some("p".into());
        s.starter_story.comms_built = true;
        s.companion.image_pack_id = Some("keep".into());
        let acts = plan(&view(&s));
        assert_eq!(acts, vec![Act::Intro]);
        apply_act(&mut s, &acts[0]);
        assert!(s.starter_story.intro_done);
        assert_eq!(s.companion.turns.len(), 2);
        assert!(s.companion.turns.iter().all(|t| t.role == "them"));
        assert!(s.companion.turns.iter().all(|t| t.role != "you"));
        assert_eq!(s.companion.image_pack_id.as_deref(), Some("keep"));
        assert_eq!(s.companion.last_bot_line, INTRO_LINES[1]);
        assert_eq!(s.companion.turns[0].text, INTRO_LINES[0]);
        assert_eq!(s.companion.turns[1].text, INTRO_LINES[1]);
        assert!(INTRO_LINES[0].contains("⌘⇧O"));
        assert!(INTRO_LINES[1].contains("move forward or protect"));
        assert!(plan(&view(&s)).is_empty());
        apply_intro(&mut s);
        assert_eq!(s.companion.turns.len(), 2);
    }

    #[test]
    fn s8_outpost_visual_hidden_plot_built() {
        let mut skipped = StarterStory::default();
        skipped.v = 1;
        skipped.skipped = true;
        assert_eq!(outpost_visual(&skipped, Outpost::Comms), OutpostVisual::Built);
        assert_eq!(outpost_visual(&skipped, Outpost::Stars), OutpostVisual::Built);

        let armed = StarterStory {
            v: 1,
            ..StarterStory::default()
        };
        assert_eq!(outpost_visual(&armed, Outpost::Comms), OutpostVisual::Hidden);
        assert_eq!(outpost_visual(&armed, Outpost::Stars), OutpostVisual::Hidden);

        let mut seeded = armed.clone();
        seeded.seeded_project_id = Some("p".into());
        assert_eq!(outpost_visual(&seeded, Outpost::Comms), OutpostVisual::Plot);
        assert_eq!(outpost_visual(&seeded, Outpost::Stars), OutpostVisual::Hidden);

        seeded.comms_built = true;
        assert_eq!(outpost_visual(&seeded, Outpost::Comms), OutpostVisual::Built);
        assert_eq!(outpost_visual(&seeded, Outpost::Stars), OutpostVisual::Hidden);
        seeded.first_sapling_done = true;
        assert_eq!(outpost_visual(&seeded, Outpost::Stars), OutpostVisual::Plot);
        seeded.stars_built = true;
        assert_eq!(outpost_visual(&seeded, Outpost::Stars), OutpostVisual::Built);
    }

    #[test]
    fn plant_first_sapling_arms_stars_plot() {
        let mut s = fresh_claimed("p");
        assert!(apply_seed(&mut s, "p"));
        s.starter_story.comms_built = true;
        assert!(!companion_unlocked(&{
            let mut f = PersistedState::default();
            arm(&mut f);
            f
        }));
        assert!(companion_unlocked(&s));
        assert!(apply_plant_first_sapling(&mut s, "  keep evenings  ").unwrap());
        assert!(s.starter_story.first_sapling_done);
        assert!(s.starter_story.stars_plot_ready);
        assert_eq!(s.kanban_cards.len(), 1);
        assert_eq!(s.kanban_cards[0].title, "keep evenings");
        assert_eq!(s.kanban_cards[0].actor.as_deref(), Some("user"));
        assert_eq!(s.kanban_cards[0].status, "todo");
        assert_eq!(s.kanban_cards[0].project_id, "p");
        assert_eq!(s.companion.last_bot_line, PLANTED_LINE);
        assert_eq!(outpost_visual(&s.starter_story, Outpost::Stars), OutpostVisual::Plot);
        assert!(!apply_plant_first_sapling(&mut s, "again").unwrap());
        assert_eq!(s.kanban_cards.len(), 1);
    }

    #[test]
    fn s10_arm_once_guard_leaves_mid_story_unskipped() {
        let mut s = fresh_claimed("p");
        assert!(apply_seed(&mut s, "p"));
        assert_eq!(s.starter_story.v, 1);
        assert!(s.starter_story.seeded_project_id.is_some());
        assert_eq!(s.claims.len(), 1);
        assert!(s.kanban_cards.is_empty());
        assert!(!s.starter_story.skipped);
        let before = serde_json::to_value(&s.starter_story).unwrap();
        arm(&mut s);
        assert!(!s.starter_story.skipped);
        assert_eq!(serde_json::to_value(&s.starter_story).unwrap(), before);
    }

    #[test]
    fn glow_s12_nudge_waits_then_targets_comms_then_stars() {
        assert_eq!(NUDGE_DELAY_MS, 45_000);
        assert_eq!(
            nudge_target(OutpostVisual::Plot, OutpostVisual::Plot, 44_999),
            None
        );
        assert_eq!(
            nudge_target(OutpostVisual::Plot, OutpostVisual::Plot, 45_000),
            Some(Outpost::Comms)
        );
        assert_eq!(
            nudge_target(OutpostVisual::Built, OutpostVisual::Plot, 45_000),
            Some(Outpost::Stars)
        );
        assert_eq!(
            nudge_target(OutpostVisual::Plot, OutpostVisual::Plot, 90_000),
            Some(Outpost::Comms)
        );
        assert_eq!(
            nudge_target(OutpostVisual::Built, OutpostVisual::Built, 45_000),
            None
        );
        assert_eq!(
            nudge_target(OutpostVisual::Hidden, OutpostVisual::Hidden, 45_000),
            None
        );
    }

    #[test]
    fn glow_s15_only_user_saves_reset_idle() {
        let mut last = 0_u64;
        last = last_act_after_save(last, 30_000, save_origin(Some("rail")));
        last = last_act_after_save(last, 60_000, save_origin(Some("rail")));
        last = last_act_after_save(last, 45_000, save_origin(Some("background")));
        last = last_act_after_save(last, 60_000, SaveOrigin::Background);
        assert_eq!(last, 0);
        assert_eq!(
            nudge_target(
                OutpostVisual::Plot,
                OutpostVisual::Plot,
                idle_ms(60_000, last)
            ),
            Some(Outpost::Comms)
        );
        last = last_act_after_save(last, 60_000, save_origin(None));
        assert_eq!(last, 60_000);
        assert_eq!(
            nudge_target(
                OutpostVisual::Plot,
                OutpostVisual::Plot,
                idle_ms(60_000, last)
            ),
            None
        );
        assert_eq!(save_origin(Some("rail")), SaveOrigin::Background);
        assert_eq!(save_origin(None), SaveOrigin::User);
    }

    #[test]
    fn save_origin_background_tag() {
        assert_eq!(save_origin(Some("background")), SaveOrigin::Background);
        assert_eq!(save_origin(Some("rail")), SaveOrigin::Background);
        assert_eq!(save_origin(None), SaveOrigin::User);
        assert_eq!(save_origin(Some("x")), SaveOrigin::User);
        assert_eq!(save_origin(Some("")), SaveOrigin::User);
    }

    #[test]
    fn idle_clock_kept_on_background_save() {
        let mut last = 0_u64;
        last = last_act_after_save(last, 30_000, save_origin(Some("rail")));
        last = last_act_after_save(last, 60_000, save_origin(Some("rail")));
        last = last_act_after_save(last, 60_000, SaveOrigin::Background);
        assert_eq!(last, 0);
        last = last_act_after_save(last, 75_000, save_origin(Some("background")));
        assert_eq!(last, 0);
        last = last_act_after_save(last, 90_000, save_origin(Some("x")));
        assert_eq!(last, 90_000);
        last = last_act_after_save(last, 120_000, save_origin(None));
        assert_eq!(last, 120_000);
    }

    #[test]
    fn glow_s13_act_resets_idle() {
        assert_eq!(idle_ms(100_000, 100_000), 0);
        assert_eq!(
            nudge_target(OutpostVisual::Plot, OutpostVisual::Plot, idle_ms(100_000, 100_000)),
            None
        );
        assert_eq!(idle_ms(145_000, 100_000), 45_000);
        assert_eq!(
            nudge_target(OutpostVisual::Plot, OutpostVisual::Plot, idle_ms(145_000, 100_000)),
            Some(Outpost::Comms)
        );
        assert_eq!(idle_ms(5, 10), 0);
    }

    #[test]
    fn glow_s14_alpha_pulse_and_reduce() {
        for t in [0_u64, 1, 800, 1599, 1600, 3200, 10_000] {
            assert!((glow_alpha(t, true) - 0.9).abs() < 1e-9);
        }
        let mut t = 0_u64;
        while t <= 3200 {
            let a = glow_alpha(t, false);
            assert!(a >= 0.55 - 1e-9 && a <= 0.90 + 1e-9, "{a} at {t}");
            t += 50;
        }
        assert!(glow_alpha(800, false) > glow_alpha(0, false));
        assert!((glow_alpha(0, false) - glow_alpha(1600, false)).abs() < 1e-9);
        assert!((glow_alpha(800, false) - glow_alpha(2400, false)).abs() < 1e-9);
    }
}
