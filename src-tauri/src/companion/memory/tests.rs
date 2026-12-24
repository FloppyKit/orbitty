use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::ram::{self, AnsweredAsk, CardIn, RamCtx};
use super::tags::{accept_into, propose_into, AcceptBatch, TagV0};
use super::{
    build, read_notes_head, recall, render, write_notes, NOTES_FILE_BYTES, NOTES_RAM_CHARS,
};
use crate::mouth_archive::{append, ArchiveLine};
use crate::one_wire::assemble_hop_messages;
use crate::mouth_roll::{handoff_from_turns, ResetReason};
use crate::state::{CompanionTurn, Tag};

fn fn_body<'a>(src: &'a str, sig: &str) -> &'a str {
    let start = src.find(sig).unwrap_or_else(|| panic!("missing {sig}"));
    let rest = &src[start..];
    let end = rest[sig.len()..]
        .find("\npub(crate) fn ")
        .map(|i| sig.len() + i)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn turn(role: &str, text: impl AsRef<str>) -> CompanionTurn {
    CompanionTurn {
        role: role.into(),
        text: text.as_ref().into(),
    }
}

fn ctx(rules: &str, soul: &str) -> RamCtx {
    RamCtx {
        rules: rules.into(),
        user_rules: String::new(),
        soul: soul.into(),
        now: "job: desk".into(),
        model: String::new(),
        planet_line: Some("planet-orbitty Orbitty".into()),
        notes: None,
        cards: vec![CardIn {
            id: "card-1".into(),
            title: "OPEN-CARD".into(),
            open: true,
            active: true,
            touched: 10.0,
        }],
        card_id: Some("card-1".into()),
        pinned_tags: vec!["pinned-tag".into()],
        open_asks: vec![("n1".into(), "ASK-KEEP".into())],
        answered: Vec::new(),
        turns: vec![turn("you", "TURN-VOL")],
        now_secs: 1_000_000.0,
    }
}

fn answered(
    id: &str,
    ask: &str,
    turns_since: usize,
    answer_id: &str,
    answer: &str,
    at: f64,
) -> AnsweredAsk {
    AnsweredAsk {
        id: id.into(),
        ask: ask.into(),
        at,
        turns_since,
        answer_id: answer_id.into(),
        answer: answer.into(),
    }
}

#[test]
fn ram_cap_6000_truncation_order() {
    let mut big = ctx("RULES-NEVER-CUT", "SOUL-NEVER-CUT");
    big.open_asks = vec![("a1".into(), "A".repeat(20_000))];
    big.pinned_tags = vec!["tag-keep".into()];
    big.turns = vec![
        turn("you", format!("TURN-OLD-{}", "x".repeat(20_000))),
        turn("them", "TURN-NEW"),
    ];
    let text = render(&build(&big));
    assert!(text.contains("RULES-NEVER-CUT"));
    assert!(text.contains("SOUL-NEVER-CUT"));
    assert!(
        !text.contains("TURN-OLD-"),
        "oldest turn drops first\n{text}"
    );
    assert!(
        text.contains("tag-keep"),
        "pins are outside the budget\n{text}"
    );
    assert!(
        !text.contains(&"A".repeat(100)),
        "asks drop after turns\n{text}"
    );
    assert!(
        text.contains("more asks: a1"),
        "trimmed ask id stays\n{text}"
    );

    let mut rules = "RULE-START-".to_string();
    rules.push_str(&"R".repeat(7_000));
    rules.push_str("-RULE-END");
    let mut soul = "SOUL-START-".to_string();
    soul.push_str(&"S".repeat(5_000));
    soul.push_str("-SOUL-END");
    let mut over = ctx(&rules, &soul);
    over.turns = vec![turn("you", "Z".repeat(20_000))];
    over.open_asks = vec![("a1".into(), "A".repeat(20_000))];
    let text = render(&build(&over));
    assert!(text.contains("RULE-START-"));
    assert!(text.contains("-RULE-END"));
    assert!(text.contains("SOUL-START-"));
    assert!(text.contains("-SOUL-END"));
    assert!(!text.contains(&"Z".repeat(100)));
    assert!(!text.contains(&"A".repeat(100)));
    assert!(text.chars().count() > 6_000);
}

#[test]
fn ram_stable_prefix() {
    let core = build(&ctx("RULE-KEEP", "SOUL-KEEP"));
    let a = render(&core);
    let b = render(&core);
    assert_eq!(a, b);
    assert!(a.starts_with("[rules]\nRULE-KEEP\n[soul]\nSOUL-KEEP\n"));
    let rules_at = a.find("RULE-KEEP").unwrap();
    let soul_at = a.find("SOUL-KEEP").unwrap();
    let turn_at = a.find("TURN-VOL").unwrap();
    assert!(rules_at < soul_at && soul_at < turn_at);
}

#[test]
fn keep_rules_always_in() {
    let mut c = ctx("MODE-LAW-RULE", "soul");
    c.pinned_tags = (1..=15).map(|n| format!("tag-{n:02}")).collect();
    c.turns = vec![turn("you", "x".repeat(4_000)), turn("them", "kept-turn")];
    let text = render(&build(&c));
    assert!(text.contains("MODE-LAW-RULE"));
    assert!(text.contains("n1 ASK-KEEP"));
    assert!(text.contains("tag-01"));
    assert!(text.contains("tag-12"));
    assert!(!text.contains("tag-13"));
    assert!(text.contains("OPEN-CARD"));
}

#[test]
fn forget_closed_and_old() {
    let mut c = ctx("rules", "soul");
    c.cards.push(CardIn {
        id: "closed".into(),
        title: "CLOSED-SECRET".into(),
        open: false,
        active: true,
        touched: 99.0,
    });
    c.answered = vec![
        answered(
            "old",
            "STALE-SECRET",
            7,
            "ans-old",
            "STALE-BODY",
            1_000_000.0,
        ),
        answered(
            "fresh",
            "FRESH-ASK",
            2,
            "ans-fresh",
            "",
            1_000_000.0 - (25.0 * 3600.0),
        ),
    ];
    c.turns = (0..8).map(|i| turn("you", format!("turn-{i}"))).collect();
    let text = render(&build(&c));
    assert!(text.contains("OPEN-CARD"));
    assert!(!text.contains("CLOSED-SECRET"));
    assert!(!text.contains("STALE-SECRET"));
    assert!(text.contains("FRESH-ASK"));
    assert!(text.contains("n1 ASK-KEEP"));
    assert!(!text.contains("turn-0"));
    assert!(!text.contains("turn-1"));
    assert!(text.contains("turn-2"));
    assert!(text.contains("turn-7"));

    let core = super::fit(&build(&c));
    let state_turns = c.turns.clone();
    let handoff = super::handoff_from_core(
        ResetReason::ManualTest,
        "spark",
        &core,
        &state_turns,
        "USER:\nping",
    );
    assert!(!handoff.contains("turn-0"), "{handoff}");
    assert!(!handoff.contains("turn-1"), "{handoff}");
    assert!(handoff.contains("turn-2"), "{handoff}");
    assert!(handoff.contains("turn-7"), "{handoff}");
    // handoff_from_turns keeps only the last 6, so this prefix is what makes
    // an 8-turn re-inject visible. If it disappears, the lock above goes blind.
    let raw = super::handoff_visible(
        ResetReason::ManualTest,
        "spark",
        &state_turns,
        "USER:\nping",
    );
    assert!(
        raw.contains("turn-0"),
        "8-turn slice must show turn-0 or the handoff lock cannot see a re-inject\n{raw}"
    );

    let src = include_str!("mod.rs");
    let line_fn = fn_body(src, "pub(crate) fn handoff_line(");
    assert!(
        line_fn.contains("handoff_from_core"),
        "handoff_line must go through handoff_from_core"
    );
    assert!(
        !line_fn.contains("handoff_from_turns"),
        "handoff_line must not pass turns straight to handoff_from_turns"
    );
    let core_fn = fn_body(src, "pub(crate) fn handoff_from_core(");
    assert!(
        core_fn.contains("let turns = &core.turns;"),
        "handoff must speak RAM turns, not the saved transcript"
    );
    assert!(
        core_fn.contains("handoff_visible(reason, mode, turns,"),
        "handoff_visible must receive the RAM slice"
    );
    assert!(
        !core_fn.contains("state_turns,"),
        "state_turns must not be passed into the handoff body"
    );
}

#[test]
fn planet_notes_only_when_active_1200() {
    let dir = std::env::temp_dir().join(format!("orbitty-ram-notes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut notes = String::from("HEAD-MARKER\n");
    while notes.chars().count() < 1_300 {
        notes.push('n');
    }
    notes.push_str("TAIL-MARKER");
    write_notes(&dir, "planet-a", &notes).unwrap();
    let file = dir.join("planets").join("planet-a").join("notes.md");
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let folder = fs::metadata(dir.join("planets").join("planet-a"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(folder, 0o700);
    let tabs = fs::metadata(dir.join("planets").join("planet-a").join("tabs"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(tabs, 0o700);
    assert!(fs::metadata(&file).unwrap().len() <= NOTES_FILE_BYTES as u64);

    let head = read_notes_head(&dir, "planet-a");
    assert!(head.contains("HEAD-MARKER"));
    assert!(!head.contains("TAIL-MARKER"));
    assert!(head.chars().count() <= NOTES_RAM_CHARS);

    let mut active = ctx("rules", "soul");
    active.planet_line = Some("planet-a Alpha".into());
    active.notes = Some(head);
    let on = render(&build(&active));
    assert!(on.contains("HEAD-MARKER"));
    assert!(!on.contains("TAIL-MARKER"));

    let mut other = ctx("rules", "soul");
    other.planet_line = Some("planet-b Beta".into());
    other.notes = None;
    let off = render(&build(&other));
    assert!(!off.contains("HEAD-MARKER"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn recall_hits_dated_max8() {
    let root = std::env::temp_dir().join(format!("orbitty-ram-recall-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let agents = root.join("agents");
    let app = root.join("app");
    fs::create_dir_all(&agents).unwrap();
    for i in 0..10 {
        append(
            &agents,
            &ArchiveLine {
                v: 1,
                id: format!("t-{i}"),
                ts: format!("2026-10-0{}T12:00:00-05:00", (i % 9) + 1),
                role: "them".into(),
                mode: "spark".into(),
                lane: "grok".into(),
                model: "m".into(),
                session: None,
                text: format!("decided-widget number {i}"),
                src: "live".into(),
            },
        )
        .unwrap();
    }
    append(
        &agents,
        &ArchiveLine {
            v: 1,
            id: "t-miss".into(),
            ts: "2026-10-01T12:00:00-05:00".into(),
            role: "you".into(),
            mode: "spark".into(),
            lane: "grok".into(),
            model: "m".into(),
            session: None,
            text: "unrelated picnic".into(),
            src: "live".into(),
        },
    )
    .unwrap();
    write_notes(&app, "p1", "decided-widget in notes").unwrap();
    let tabs = app.join("planets").join("p1").join("tabs");
    fs::write(tabs.join("page.md"), "decided-widget in tabs\n").unwrap();
    let hits = recall(&agents, &app, "decided-widget", Some("p1"));
    assert_eq!(hits.len(), 8);
    assert!(hits.iter().all(|h| !h.date.is_empty()));
    assert!(hits.iter().all(|h| h.text.contains("decided-widget")));
    assert!(hits.iter().all(|h| !h.text.contains("picnic")));
    assert!(hits.iter().any(|h| h.source == "archive"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn checked_line_added_when_claim_without_recall() {
    use super::recall::{apply_checked, clear_cite, needs_checked_line};
    let claim = "We decided to ship the flag.";
    assert!(needs_checked_line(claim, false));
    assert!(!needs_checked_line(claim, true));
    assert!(!needs_checked_line("hello there", false));
    assert!(!needs_checked_line(
        "We decided.\nChecked: terms | 2026-10-01 | 1",
        false
    ));
    let stamped = apply_checked(claim, false);
    assert!(stamped.ends_with("\nChecked: none"));
    assert_eq!(apply_checked(claim, true), claim);
    assert_eq!(apply_checked("hello there", false), "hello there");

    clear_cite();
    let stamped = super::finish_reply(&true, claim);
    assert!(
        stamped.ends_with("\nChecked: none"),
        "finish_reply must stamp a claim with no recall\n{stamped}"
    );
    clear_cite();
    assert_eq!(super::finish_reply(&false, claim), claim);
}

#[test]
fn tag_v0_roundtrips_tag_struct() {
    let tag = Tag {
        id: "t1".into(),
        name: "bug-fix".into(),
        color: Some("blue".into()),
    };
    let v0 = TagV0::from_tag(&tag, "planet:p1", "user").unwrap();
    assert_eq!(v0.name, "bug-fix");
    assert_eq!(v0.scope, "planet:p1");
    assert_eq!(v0.source, "user");
    let back = v0.to_tag();
    assert_eq!(back.id, tag.id);
    assert_eq!(back.name, tag.name);
    assert_eq!(back.color, tag.color);
    let json = serde_json::to_value(&back).unwrap();
    assert!(json.get("scope").is_none());
    assert!(json.get("source").is_none());
    assert_eq!(json["name"], "bug-fix");
    assert!(TagV0::from_tag(
        &Tag {
            id: "t2".into(),
            name: "???".into(),
            color: None,
        },
        "global",
        "user"
    )
    .is_none());
}

#[test]
fn proposals_write_nothing_until_accept() {
    let dir = std::env::temp_dir().join(format!("orbitty-ram-tags-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    fs::write(&state, b"{\"tags\":[{\"id\":\"t1\",\"name\":\"old\"}]}").unwrap();
    let before = fs::read(&state).unwrap();
    let mut queue = Vec::new();
    let names: Vec<String> = (0..7).map(|i| format!("Hello Tag {i}")).collect();
    let draft = propose_into(&mut queue, &dir, &names, Some("p1".into())).unwrap();
    assert_eq!(draft.kind, "Approve");
    assert!(draft.title.starts_with("Approve:"));
    assert_eq!(draft.names.len(), 5);
    assert!(!draft.names.iter().any(|n| n.contains(' ')));
    assert!(queue.len() == 1);
    assert!(!dir.join("planets").join("p1").join("tags.json").exists());
    assert_eq!(fs::read(&state).unwrap(), before);
    let tags_src = include_str!("tags.rs");
    for sig in ["pub(crate) fn propose_live(", "pub(crate) fn propose_into("] {
        let body = fn_body(tags_src, sig);
        assert!(!body.contains("write_0600"), "{sig} must not write");
        assert!(!body.contains("std::fs::write"), "{sig} must not write");
        assert!(!body.contains("fs::write"), "{sig} must not write");
    }

    let wrote = accept_into(&mut queue, &dir, Some("p1")).unwrap();
    assert_eq!(wrote.len(), 5);
    assert!(wrote.iter().all(|t| t.source == "accepted_proposal"));
    assert!(wrote.iter().all(|t| t.scope == "planet:p1"));
    let tags_path = dir.join("planets").join("p1").join("tags.json");
    assert!(tags_path.is_file());
    let mode = fs::metadata(&tags_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(fs::read(&state).unwrap(), before);
    assert!(!fs::read_to_string(&state)
        .unwrap()
        .contains("accepted_proposal"));
    assert!(queue.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn state_json_untouched() {
    let dir = std::env::temp_dir().join(format!("orbitty-ram-state-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let bytes = br#"{"tags":[{"id":"t9","name":"kept","color":"red"}]}"#;
    fs::write(&state, bytes).unwrap();
    let mut queue = vec![AcceptBatch {
        names: vec!["kept-name".into()],
        planet: None,
    }];
    accept_into(&mut queue, &dir, None).unwrap();
    assert_eq!(fs::read(&state).unwrap(), bytes);
    let global = fs::read_to_string(dir.join("tags").join("global.json")).unwrap();
    assert!(global.contains("accepted_proposal"));
    assert!(!global.contains("state.json"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rule_and_ask_survive_3_resets() {
    let mut turns = vec![turn("you", "session-turn")];
    for _ in 0..3 {
        turns.clear();
        let mut c = ctx("RULE-KEEP", "soul");
        c.open_asks = vec![("n1".into(), "ASK-KEEP".into())];
        c.turns = turns.clone();
        let text = render(&build(&c));
        assert!(text.contains("RULE-KEEP"), "{text}");
        assert!(text.contains("ASK-KEEP"), "{text}");
        assert!(!text.contains("session-turn"), "{text}");
    }
}

#[test]
fn flag_off_prompt_goldens_identical() {
    let plug = include_str!("../../coordinator/plug.rs");
    assert!(include_str!("gate.rs").contains("const LINE_CAP: usize = 800;"));
    assert!(plug.contains("const SOUL_CAP: usize = 4096;"));
    let hop = include_str!("../one_wire.rs");
    assert!(hop.contains("const HOP_TURNS: usize = 6;"));
    let wrap = include_str!("../../coordinator/intercept.rs");
    assert!(wrap.contains("pub(crate) fn wrap_with_pocket"));
    assert!(wrap.contains("USER:\\n{line}"));
    let roll = include_str!("../mouth_roll.rs");
    assert!(roll.contains("pub fn handoff_prompt("));
    let arm = roll.find("memory::enabled").expect("flag-on handoff arm");
    let flag_arm = &roll[arm..];
    let end = flag_arm.find("let (mode, turns)").expect("flag-off load");
    let flag_arm = &flag_arm[..end];
    assert!(flag_arm.contains("handoff_line"));
    assert!(!flag_arm.contains("companion.turns"));
    let hop_arm = hop.find("memory::enabled").expect("flag-on hop arm");
    let hop_body = &hop[hop_arm..];
    let end = hop_body.find("let turns =").expect("flag-off turns");
    let hop_body = &hop_body[..end];
    assert!(hop_body.contains("prompt_block"));
    assert!(!hop_body.contains("load_state"));

    let turns = vec![turn("you", "hello"), turn("them", "hi there")];
    let got = handoff_from_turns(ResetReason::ManualTest, "spark", &turns, "USER:\nping");
    let expect = "\
[handoff — fresh backend session (manual_test); this is the same desk thread (mode: spark) on a fresh session. The transcript so far is below. Answer the USER line at the end; do not greet, do not summarize.]
you: hello
them: hi there

USER:
ping";
    assert_eq!(got, expect);
    let msgs = assemble_hop_messages("SOUL", "prompt-line", "prompt-line", false, &turns, true);
    let text = serde_json::to_string(&msgs).unwrap();
    assert_eq!(
        text,
        r#"[{"content":"SOUL","role":"system"},{"content":"hello","role":"user"},{"content":"hi there","role":"assistant"},{"content":"prompt-line","role":"user"}]"#
    );
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "orbitty-ram-{label}-{}-{}",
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

struct ArchiveReset;
impl Drop for ArchiveReset {
    fn drop(&mut self) {
        crate::mouth_archive::install_root(None);
        crate::mouth_archive::force_flag(None);
    }
}

#[test]
fn rules_never_trimmed_even_over_budget() {
    let mut c = ctx("law", "soul");
    c.user_rules = format!("USER-RULE-{}", "u".repeat(40_000));
    c.turns = vec![turn("you", "t".repeat(40_000))];
    let text = render(&build(&c));
    assert!(text.contains("USER-RULE-"));
    assert!(text.contains(&"u".repeat(100)));
    assert!(!text.contains(&"t".repeat(100)));
}

#[test]
fn pins_never_trimmed() {
    let mut c = ctx("rules", "soul");
    c.pinned_tags = vec![format!("PIN-ALWAYS-{}", "p".repeat(8_000))];
    c.turns = vec![turn("you", "t".repeat(40_000))];
    c.open_asks = vec![("a".into(), "q".repeat(40_000))];
    let text = render(&build(&c));
    assert!(text.contains("PIN-ALWAYS-"));
    assert!(text.contains(&"p".repeat(100)));
}

#[test]
fn rule_set_replace_rm_roundtrip() {
    let dir = temp_dir("rules");
    let state = dir.join("state.json");
    fs::write(&state, b"{\"tags\":[]}").unwrap();
    let before = fs::read(&state).unwrap();
    let row = super::rules::set(&dir, None, "Always answer in CT times", "user").unwrap();
    assert!(row.id.starts_with("ur-"));
    assert_eq!(row.source, "user");
    let path = super::rules::rules_path(&dir);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let folder = fs::metadata(dir.join("companion"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(folder, 0o700);
    let replaced = super::rules::set(&dir, Some(&row.id), "Always answer in CT", "user").unwrap();
    assert_eq!(replaced.id, row.id);
    assert_eq!(replaced.text, "Always answer in CT");
    assert_eq!(super::rules::list(&dir).len(), 1);
    assert!(super::rules::rm(&dir, &row.id).unwrap());
    assert!(super::rules::list(&dir).is_empty());
    assert_eq!(fs::read(&state).unwrap(), before);
    assert!(
        !fs::read_to_string(dir.join("companion").join("rules.json"))
            .unwrap()
            .contains("state.json")
    );
    let mut queue = Vec::new();
    let draft = super::rules::propose_into(&mut queue, "Propose CT", None, false).unwrap();
    assert_eq!(draft.kind, "Approve");
    assert!(draft.title.starts_with("Approve:"));
    assert_eq!(super::rules::list(&dir).len(), 0);
    let wrote = super::rules::accept_into(&mut queue, &dir).unwrap();
    assert_eq!(wrote["source"], "accepted_proposal");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rule_survives_restart() {
    let dir = temp_dir("restart");
    let row = super::rules::set(&dir, None, "SURVIVE-RESTART", "user").unwrap();
    let again = super::rules::list(&dir);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, row.id);
    assert_eq!(again[0].text, "SURVIVE-RESTART");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rule_survives_3_real_rolls() {
    let app = temp_dir("rolls-app");
    let agents = temp_dir("rolls-agents");
    super::rules::set(&app, None, "RULE-ROLL-KEEP", "user").unwrap();
    crate::mouth_archive::install_root(Some(agents.clone()));
    crate::mouth_archive::force_flag(Some(true));
    let _reset = ArchiveReset;
    let plug_path = crate::coordinator::plug_path();
    let saved = fs::read(&plug_path).ok();
    let run = std::panic::catch_unwind(|| {
        for i in 0..3 {
            {
                let mut plug = crate::coordinator::load_plug();
                plug.reset_pending = None;
                crate::coordinator::save_plug(&plug);
            }
            crate::mouth_archive::arm_manual_roll().unwrap();
            let plug = crate::coordinator::load_plug();
            assert_eq!(
                plug.reset_pending.as_deref(),
                Some("manual_test"),
                "arm_manual_roll must set the pending reason the send path reads"
            );
            let armed = crate::mouth_roll::consume_armed_reason(
                plug.reset_pending.as_deref(),
                plug.grok_chars,
                crate::mouth_archive::session_budget(),
            )
            .expect("send path must consume the armed roll");
            assert_eq!(armed.reason(), ResetReason::ManualTest);
            // Do not assign user_rules. The seam reads rules.json the same
            // way core_for_app does, and it only accepts ArmedRoll.
            let handoff = super::handoff_after_armed_roll(&app, armed, "spark", "USER:\nnext");
            assert!(handoff.contains("RULE-ROLL-KEEP"), "{handoff}");
            assert!(
                handoff.contains("manual_test"),
                "handoff must carry the consumed roll reason\n{handoff}"
            );
            let send = include_str!("../../coordinator/send.rs");
            assert!(send.contains("consume_armed_reason"));
            assert!(send.contains("armed.reason()"));
            assert!(send.contains("handoff_prompt"));
            let ram = include_str!("ram.rs");
            let core_fn = fn_body(ram, "pub(crate) fn core_for_app(");
            assert!(
                core_fn.contains("user_rules_for_handoff"),
                "core_for_app must load rules through the handoff seam"
            );
            let seam = fn_body(
                include_str!("mod.rs"),
                "pub(crate) fn handoff_after_armed_roll(",
            );
            assert!(seam.contains("user_rules_for_handoff"));
            assert!(seam.contains("handoff_from_core"));
            let mut st = crate::state::CompanionState::default();
            st.push_turn("you", &format!("roll-turn-{i}"));
        }
    });
    match saved {
        Some(bytes) => fs::write(&plug_path, bytes).unwrap(),
        None => {
            let _ = fs::remove_file(&plug_path);
        }
    }
    if let Err(payload) = run {
        std::panic::resume_unwind(payload);
    }
    let _ = fs::remove_dir_all(&app);
    let _ = fs::remove_dir_all(&agents);
}

#[test]
fn budget_respects_tokens() {
    assert_eq!(ram::budget_for_window(8_000), 1_500);
    assert_eq!(ram::budget_for_window(32_000), 2_560);
    assert_eq!(ram::budget_for_window(200_000), 12_000);
    assert_eq!(ram::budget_for_window(2_000_000), 12_000);
    assert_eq!(ram::budget_tokens(""), 2_560);
    assert_eq!(ram::budget_tokens("?"), 2_560);
    assert_eq!(ram::budget_tokens("grok-4.7-high"), 12_000);
    assert_eq!(ram::budget_tokens("claude-sonnet-4"), 12_000);
    assert_eq!(ram::budget_tokens("google/gemma-4-e4b"), 1_500);
    assert_eq!(ram::est_tokens("abcd"), 1);
    assert_eq!(ram::est_tokens("abcde"), 2);
    for (window, budget) in [
        (8_000usize, 1_500usize),
        (32_000, 2_560),
        (200_000, 12_000),
        (2_000_000, 12_000),
    ] {
        let mut c = ctx(&"R".repeat(20_000), "soul");
        c.user_rules = "USER-RULE-ALWAYS".into();
        c.pinned_tags = vec!["PIN-ALWAYS".into()];
        c.turns = vec![turn("you", "T".repeat(80_000))];
        c.open_asks = vec![("ax".into(), "Q".repeat(80_000))];
        let core = build(&c);
        let fitted = ram::fit_to(&core, budget);
        let text = ram::render_with_budget(&core, budget);
        assert!(
            ram::est_tokens(&ram::trimmable_text(&fitted)) <= budget,
            "window {window}"
        );
        assert!(text.contains("USER-RULE-ALWAYS"), "{window}");
        assert!(text.contains("PIN-ALWAYS"), "{window}");
        assert!(text.contains(&"R".repeat(100)), "{window}");
    }
    let mut c = ctx("rules", "soul");
    c.open_asks.clear();
    c.turns = vec![turn("you", format!("KEEP-TOKENS-{}", "k".repeat(5_000)))];
    let text = ram::render_with_budget(&build(&c), 1_500);
    assert!(
        text.contains("KEEP-TOKENS-"),
        "5000 chars is 1250 tokens and must stay under a 1500 token budget\n{text}"
    );
}

#[test]
fn answered_ask_ages_after_6_turns_not_hours() {
    let mut c = ctx("rules", "soul");
    c.answered = vec![answered("a", "KEEP-SIX", 6, "ans", "BODY-SIX", 1.0)];
    let text = render(&build(&c));
    assert!(text.contains("BODY-SIX"), "{text}");
    c.answered = vec![answered("a", "DROP-SEVEN", 7, "ans", "BODY-SEVEN", 1.0)];
    let text = render(&build(&c));
    assert!(!text.contains("BODY-SEVEN"), "{text}");
    assert!(text.contains("aged: a -> ans"), "{text}");
    c.answered = vec![answered(
        "a",
        "HOURS-STILL",
        2,
        "ans",
        "BODY-HOURS",
        1_000_000.0 - (25.0 * 3600.0),
    )];
    c.now_secs = 1_000_000.0;
    let text = render(&build(&c));
    assert!(text.contains("BODY-HOURS"), "{text}");
}

#[test]
fn aged_answer_exact_after_7_turns() {
    let app = temp_dir("exact-app");
    let agents = temp_dir("exact-agents");
    crate::mouth_archive::install_root(Some(agents.clone()));
    crate::mouth_archive::force_flag(Some(true));
    let _reset = ArchiveReset;
    let mut st = crate::state::CompanionState::default();
    st.push_turn("them", "EXACT-ANSWER-TEXT");
    let answer_id = crate::mouth_archive::last_archive_id(&agents);
    assert!(!answer_id.is_empty(), "push_archived must mint an id");
    let mut c = ctx("rules", "soul");
    // Carry the answer id. Binding must not fall back to the archive tip.
    c.answered = vec![answered("ask-1", "did we decide", 0, &answer_id, "", 1.0)];
    let first = super::settle(&app, &agents, &c);
    let text = render(&first);
    assert!(text.contains("EXACT-ANSWER-TEXT"), "{text}");
    for i in 0..7 {
        st.push_turn("you", &format!("later-{i}"));
    }
    let fitted = super::settle(&app, &agents, &c);
    let text = render(&fitted);
    assert!(!text.contains("EXACT-ANSWER-TEXT"), "{text}");
    let (node, arch) = super::graph::get(&app, &agents, &answer_id).expect("graph node");
    assert_eq!(arch.expect("archive text").text, "EXACT-ANSWER-TEXT");
    assert!(
        node.links
            .iter()
            .any(|l| l.rel == "answers" && l.to == "ask-1"),
        "{node:?}"
    );
    let neighbors = super::graph::links(&app, "ask-1", Some("answers"));
    assert!(neighbors.iter().any(|l| l.to == answer_id), "{neighbors:?}");
    let lines = super::graph::line_count(&app);
    let _ = super::settle(&app, &agents, &c);
    assert_eq!(
        super::graph::line_count(&app),
        lines,
        "graph writes are idempotent"
    );
    let _ = fs::remove_dir_all(&app);
    let _ = fs::remove_dir_all(&agents);
}

#[test]
fn graph_write_idempotent() {
    let app = temp_dir("graph");
    let node = super::graph::Node {
        id: "t-1".into(),
        kind: "turn".into(),
        ts: "2026-10-31T00:00:00Z".into(),
        archive_id: Some("t-1".into()),
        planet: None,
        card: None,
        links: vec![super::graph::Link {
            rel: "next_turn".into(),
            to: "t-2".into(),
        }],
    };
    super::graph::note_aged(&app, &node).unwrap();
    super::graph::note_aged(&app, &node).unwrap();
    assert_eq!(super::graph::line_count(&app), 1);
    let mode = fs::metadata(super::graph::graph_path(&app))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    let _ = fs::remove_dir_all(&app);
}

#[test]
fn graph_links_answer_to_ask() {
    let app = temp_dir("links");
    super::graph::note_aged(
        &app,
        &super::graph::Node {
            id: "ans-9".into(),
            kind: "answer".into(),
            ts: "2026-10-31T00:00:00Z".into(),
            archive_id: Some("ans-9".into()),
            planet: None,
            card: None,
            links: vec![
                super::graph::Link {
                    rel: "answers".into(),
                    to: "ask-9".into(),
                },
                super::graph::Link {
                    rel: "asked_in".into(),
                    to: "ans-9".into(),
                },
            ],
        },
    )
    .unwrap();
    let links = super::graph::links(&app, "ask-9", Some("answers"));
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].to, "ans-9");
    let _ = fs::remove_dir_all(&app);
}

#[test]
fn open_ask_trimmed_leaves_id_stub() {
    let mut c = ctx("rules", "soul");
    c.open_asks = vec![
        ("ask-old".into(), "Q".repeat(40_000)),
        ("ask-new".into(), "short ask".into()),
    ];
    c.turns.clear();
    let text = render(&build(&c));
    assert!(!text.contains(&"Q".repeat(100)), "{text}");
    assert!(text.contains("more asks: ask-old"), "{text}");
    assert!(text.contains("ask-new"), "{text}");
}

#[test]
fn recall_archive_hit_carries_id() {
    let root = temp_dir("recall-id");
    let agents = root.join("agents");
    let app = root.join("app");
    fs::create_dir_all(&agents).unwrap();
    append(
        &agents,
        &ArchiveLine {
            v: 1,
            id: "arc-keep".into(),
            ts: "2026-10-31T12:00:00-05:00".into(),
            role: "them".into(),
            mode: "spark".into(),
            lane: "grok".into(),
            model: "grok-4.7".into(),
            session: None,
            text: "decided-widget exact".into(),
            src: "live".into(),
        },
    )
    .unwrap();
    let hits = recall(&agents, &app, "decided-widget", None);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "arc-keep");
    let _ = fs::remove_dir_all(&root);
}

fn stamp(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .unwrap()
        .with_timezone(&chrono::FixedOffset::west_opt(6 * 3600).unwrap())
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string()
}

fn arch_line(id: &str, unix: i64, text: &str) -> ArchiveLine {
    ArchiveLine {
        v: 1,
        id: id.into(),
        ts: stamp(unix),
        role: "them".into(),
        mode: "spark".into(),
        lane: "grok".into(),
        model: "grok-cli-default".into(),
        session: None,
        text: text.into(),
        src: "live".into(),
    }
}

#[test]
fn answered_asks_not_bound_to_tip() {
    let app = temp_dir("bind-many");
    let agents = temp_dir("bind-many-arch");
    let base = 1_793_400_000i64;
    for i in 0..150 {
        let id = format!("t-ask-{i}");
        append(&agents, &arch_line(&id, base + i * 60, "turn")).unwrap();
    }
    let tip_at = base + 150 * 60 + 7200;
    append(&agents, &arch_line("t-tip", tip_at, "TIP-ONLY")).unwrap();
    let mut asks = Vec::new();
    for i in 0..150 {
        asks.push(answered(
            &format!("ask-{i}"),
            "q",
            0,
            "",
            "",
            (base + i * 60) as f64,
        ));
    }
    // A fresh answer just before the tip still binds to that turn.
    asks.push(answered("ask-fresh", "q", 0, "", "", (tip_at - 20) as f64));
    let mut c = ctx("rules", "soul");
    c.answered = asks;
    let _ = super::settle(&app, &agents, &c);
    let mut on_tip = 0usize;
    let mut distinct = std::collections::HashSet::new();
    for i in 0..150 {
        let links = super::graph::links(&app, &format!("ask-{i}"), Some("asked_in"));
        assert_eq!(links.len(), 1, "ask-{i}: {links:?}");
        assert_ne!(links[0].to, "t-tip", "old ask bound to tip");
        assert_eq!(links[0].to, format!("t-ask-{i}"));
        distinct.insert(links[0].to.clone());
        if links[0].to == "t-tip" {
            on_tip += 1;
        }
    }
    assert_eq!(distinct.len(), 150);
    assert_eq!(on_tip, 0);
    let fresh = super::graph::links(&app, "ask-fresh", Some("asked_in"));
    assert_eq!(fresh[0].to, "t-tip");
    let _ = fs::remove_dir_all(&app);
    let _ = fs::remove_dir_all(&agents);
}

#[test]
fn legacy_answered_ask_ages_out_without_tip_binding() {
    let app = temp_dir("legacy-app");
    let agents = temp_dir("legacy-arch");
    let tip_at = 1_793_462_000i64;
    append(&agents, &arch_line("t-tip", tip_at, "TIP-BODY")).unwrap();
    let mut c = ctx("rules", "soul");
    c.answered = vec![answered(
        "ask-old",
        "OLD-ASK",
        0,
        "",
        "OLD-ANSWER",
        (tip_at - 86_400) as f64,
    )];
    // Bad first-sight binding, the 21q shape. Repair must append, not rewrite.
    super::graph::note_aged(
        &app,
        &super::graph::Node {
            id: "ask-old".into(),
            kind: "ask".into(),
            ts: "2026-10-31T00:00:00Z".into(),
            archive_id: Some("t-tip".into()),
            planet: None,
            card: None,
            links: vec![super::graph::Link {
                rel: "asked_in".into(),
                to: "t-tip".into(),
            }],
        },
    )
    .unwrap();
    let before = fs::read(super::graph::graph_path(&app)).unwrap();
    let fitted = super::settle(&app, &agents, &c);
    let text = render(&fitted);
    assert!(!text.contains("OLD-ANSWER"), "{text}");
    assert!(!text.contains("t-tip"), "{text}");
    let links = super::graph::links(&app, "ask-old", Some("asked_in"));
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!(links[0].to, "legacy");
    assert_ne!(links[0].to, "t-tip");
    let after = fs::read(super::graph::graph_path(&app)).unwrap();
    assert!(after.starts_with(&before), "repair rewrote graph.jsonl");
    assert!(after.len() > before.len(), "repair must append");
    let lines = super::graph::line_count(&app);
    let _ = super::settle(&app, &agents, &c);
    assert_eq!(super::graph::line_count(&app), lines, "repair is one-time");
    let _ = fs::remove_dir_all(&app);
    let _ = fs::remove_dir_all(&agents);
}

#[test]
fn graph_newest_node_wins_on_rebind() {
    let app = temp_dir("newest");
    super::graph::note_aged(
        &app,
        &super::graph::Node {
            id: "ask-1".into(),
            kind: "ask".into(),
            ts: "2026-10-31T00:00:00Z".into(),
            archive_id: Some("t-old".into()),
            planet: None,
            card: None,
            links: vec![super::graph::Link {
                rel: "asked_in".into(),
                to: "t-old".into(),
            }],
        },
    )
    .unwrap();
    super::graph::note_aged(
        &app,
        &super::graph::Node {
            id: "ask-1".into(),
            kind: "ask".into(),
            ts: "2026-10-31T01:00:00Z".into(),
            archive_id: Some("t-new".into()),
            planet: None,
            card: None,
            links: vec![super::graph::Link {
                rel: "asked_in".into(),
                to: "t-new".into(),
            }],
        },
    )
    .unwrap();
    assert_eq!(super::graph::line_count(&app), 2, "append-only");
    let links = super::graph::links(&app, "ask-1", Some("asked_in"));
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!(links[0].to, "t-new");
    let (node, _) = super::graph::get(&app, &app, "ask-1").unwrap();
    let asked: Vec<_> = node
        .links
        .iter()
        .filter(|l| l.rel == "asked_in")
        .map(|l| l.to.as_str())
        .collect();
    assert_eq!(asked, vec!["t-new"]);
    let _ = fs::remove_dir_all(&app);
}

fn gate_log(root: &std::path::Path) -> Vec<serde_json::Value> {
    let path = root.join("gate").join("gate.jsonl");
    let text = fs::read_to_string(&path).unwrap_or_default();
    text.lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn assert_log_has_no_text(row: &serde_json::Value, secret: &str) {
    let raw = serde_json::to_string(row).unwrap();
    assert!(!raw.contains(secret), "{raw}");
    let obj = row.as_object().unwrap();
    let mut keys: Vec<_> = obj.keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        vec!["archive_id", "chars", "decision", "reason", "sha256", "ts",]
    );
}

fn assert_no_gate_file(root: &std::path::Path) {
    assert!(
        !root.join("gate").join("gate.jsonl").exists(),
        "gate.jsonl must not exist"
    );
}

#[test]
fn pointer_gate_flag_row_is_off() {
    let def = crate::flags::def_by_id("pointer_gate").expect("row");
    assert!(!def.default);
    assert!(!def.auto_on_verify);
    assert_eq!(def.go, "GO-ORBITTY-POINTER-GATE");
    assert_eq!(def.added, "2026-11-25");
    assert_eq!(def.remove_after, "2027-01-24");
    let (on, source) = crate::flags::resolve(def, None, &crate::flags::FileFlags::empty());
    assert!(!on);
    assert_eq!(source, crate::flags::Source::Default);
    let src = include_str!("mod.rs");
    let body = fn_body(src, "pub(crate) fn wrap_line");
    assert!(body.contains("prompt_block_for"));
    assert!(body.contains("!enabled(app) || !crate::flags::on(app, \"pointer_gate\")"));
    assert!(body.contains("gate::apply"));
    assert!(body.contains("USER:\\n{user}"));
    assert!(include_str!("gate.rs").contains("const LINE_CAP: usize = 800;"));
    assert_eq!(super::gate::LINE_CAP, 800);
}

#[test]
fn pointer_gate_off_leaves_line_and_writes_nothing() {
    for (ram, gate_on) in [(false, false), (false, true), (true, false)] {
        let root = temp_dir(&format!("gate-off-{ram}-{gate_on}"));
        let line = "z".repeat(2000);
        let out = super::gate::apply(&root, &line, ram, gate_on);
        assert_eq!(out, line, "ram={ram} gate={gate_on}");
        assert_no_gate_file(&root);
        assert!(crate::mouth_archive::tail(&root, usize::MAX, None).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn pointer_gate_short_new_line_passes() {
    let root = temp_dir("gate-short");
    let line = format!("short-line-{}", "q".repeat(100 - "short-line-".len()));
    assert_eq!(line.chars().count(), 100);
    let out = super::gate::apply(&root, &line, true, true);
    assert_eq!(out, line);
    let rows = gate_log(&root);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["decision"], "pass");
    assert_eq!(rows[0]["reason"], "short");
    assert_eq!(rows[0]["chars"], 100);
    assert_eq!(rows[0]["archive_id"], "");
    assert_eq!(rows[0]["sha256"], crate::plans::sha256_hex(line.as_bytes()));
    assert_log_has_no_text(&rows[0], "short-line-");
    assert!(crate::mouth_archive::tail(&root, usize::MAX, None).is_empty());
    let mode = fs::metadata(root.join("gate").join("gate.jsonl"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    let edge = "b".repeat(800);
    let edge_root = temp_dir("gate-800");
    let edge_out = super::gate::apply(&edge_root, &edge, true, true);
    assert_eq!(edge_out, edge);
    assert_eq!(gate_log(&edge_root)[0]["reason"], "short");
    assert_eq!(gate_log(&edge_root)[0]["chars"], 800);
    let wide = "é".repeat(800);
    assert_eq!(wide.len(), 1600);
    assert_eq!(wide.chars().count(), 800);
    let wide_root = temp_dir("gate-chars");
    assert_eq!(super::gate::apply(&wide_root, &wide, true, true), wide);
    assert_eq!(gate_log(&wide_root)[0]["reason"], "short");
    assert_eq!(gate_log(&wide_root)[0]["chars"], 800);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&edge_root);
    let _ = fs::remove_dir_all(&wide_root);
}

#[test]
fn pointer_gate_long_line_stores_and_repeat_is_hash() {
    let root = temp_dir("gate-long");
    let line = format!(
        "{}POINTER-SENTINEL",
        "p".repeat(801 - "POINTER-SENTINEL".len())
    );
    assert_eq!(line.chars().count(), 801);
    let out = super::gate::apply(&root, &line, true, true);
    let stored = crate::mouth_archive::tail(&root, usize::MAX, None);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].text, line);
    assert_eq!(stored[0].role, "user");
    assert_eq!(stored[0].src, "pointer_gate");
    assert!(!serde_json::to_string(&stored[0])
        .unwrap()
        .contains("sha256"));
    let date = super::recall::date_of_ts(&stored[0].ts);
    let expect = format!(
        "[pointer id={} date={date} chars=801]\n{}",
        stored[0].id,
        "p".repeat(240)
    );
    assert_eq!(out, expect);
    assert!(!out.contains("POINTER-SENTINEL"));
    assert_eq!(out.split_once('\n').unwrap().1.chars().count(), 240);
    assert_eq!(super::recall::excerpt(&line), "p".repeat(240));
    let rows = gate_log(&root);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["decision"], "pointer");
    assert_eq!(rows[0]["reason"], "length");
    assert_eq!(rows[0]["chars"], 801);
    assert_eq!(rows[0]["archive_id"], stored[0].id);
    assert_eq!(rows[0]["sha256"], crate::plans::sha256_hex(line.as_bytes()));
    assert_log_has_no_text(&rows[0], "POINTER-SENTINEL");
    let mode = fs::metadata(root.join("gate").join("gate.jsonl"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    let again = super::gate::apply(&root, &line, true, true);
    assert_eq!(again, expect);
    assert_eq!(crate::mouth_archive::tail(&root, usize::MAX, None).len(), 1);
    let rows = gate_log(&root);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["reason"], "hash");
    assert_eq!(rows[1]["decision"], "pointer");
    assert_eq!(rows[1]["archive_id"], stored[0].id);
    assert_log_has_no_text(&rows[1], "POINTER-SENTINEL");

    let app = temp_dir("gate-long-app");
    // A clip stays clipped: the id answers with the pointer and the same
    // excerpt, not the page. Asking for the rest is what opens it.
    let hits = recall(&root, &app, &stored[0].id, None);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, stored[0].id);
    assert_eq!(hits[0].date, date);
    assert_ne!(hits[0].text, line, "the page did not ride out unasked");
    assert!(!hits[0].text.contains("POINTER-SENTINEL"), "{}", hits[0].text);
    assert!(hits[0].text.starts_with("[pointer id="), "{}", hits[0].text);
    assert_eq!(hits[0].text, expect);
    super::recall::note_ask(&root, "show the rest");
    let opened = recall(&root, &app, &stored[0].id, None);
    assert_eq!(opened[0].text, line, "the ask opens the page");
    super::recall::note_ask(&root, "");
    let broken = "ab\n".repeat(300);
    assert_eq!(broken.chars().count(), 900);
    let clipped = super::gate::apply(&root, &broken, true, true);
    let body = clipped.split_once('\n').unwrap().1;
    assert_eq!(body, super::recall::excerpt(&broken));
    assert!(!body.contains('\n'));
    assert!(body.chars().count() <= 240);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&app);
}

#[test]
fn pointer_gate_repeated_archive_line_points_once() {
    let root = temp_dir("gate-repeat-short");
    let line = "r".repeat(40);
    append(&root, &arch_line("already", 1_763_000_000, &line)).unwrap();
    let stored = crate::mouth_archive::tail(&root, usize::MAX, None);
    let date = super::recall::date_of_ts(&stored[0].ts);
    let out = super::gate::apply(&root, &line, true, true);
    assert_eq!(
        out,
        format!("[pointer id=already date={date} chars=40]\n{line}")
    );
    assert_eq!(crate::mouth_archive::tail(&root, usize::MAX, None).len(), 1);
    let rows = gate_log(&root);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["reason"], "hash");
    assert_eq!(rows[0]["decision"], "pointer");
    assert_eq!(rows[0]["archive_id"], "already");
    assert_eq!(rows[0]["chars"], 40);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn pointer_gate_recall_id_is_one_row_and_text_caps_at_8() {
    let root = temp_dir("gate-recall");
    let app = temp_dir("gate-recall-app");
    append(&root, &arch_line("cap-0", 1_763_100_000, "THE-PAGE")).unwrap();
    for i in 1..=9 {
        append(
            &root,
            &arch_line(
                &format!("other-{i}"),
                1_763_100_000 + i,
                &format!("noise cap-0 noise {i}"),
            ),
        )
        .unwrap();
    }
    write_notes(&app, "p1", "cap-0 in notes").unwrap();
    let by_id = recall(&root, &app, "cap-0", None);
    assert_eq!(by_id.len(), 1);
    assert_eq!(by_id[0].id, "cap-0");
    assert_eq!(by_id[0].text, "THE-PAGE");
    assert_eq!(by_id[0].source, "archive");
    let by_text = recall(&root, &app, "noise", None);
    assert_eq!(by_text.len(), 8);
    assert!(by_text.iter().all(|h| h.text.contains("noise")));
    assert!(by_text.iter().all(|h| h.id != "cap-0"));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&app);
}

#[test]
fn pointer_gate_refuses_key_line() {
    let root = temp_dir("gate-key");
    let line = format!("sk-{}", "k".repeat(900));
    assert!(!crate::companion::key_redact::find_keys(&line, &[]).is_empty());
    let out = super::gate::apply(&root, &line, true, true);
    assert_eq!(out, line);
    assert_no_gate_file(&root);
    assert!(crate::mouth_archive::tail(&root, usize::MAX, None).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn pointer_gate_append_failure_sends_original() {
    let root = temp_dir("gate-append-fail");
    fs::write(root.join("archive"), b"blocked").unwrap();
    let line = format!("{}ENDMARK", "m".repeat(801 - "ENDMARK".len()));
    assert_eq!(line.chars().count(), 801);
    let out = super::gate::apply(&root, &line, true, true);
    assert_eq!(out, line);
    assert!(root.join("archive").is_file());
    let rows = gate_log(&root);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["decision"], "pointer");
    assert_eq!(rows[0]["reason"], "append_failed");
    assert_eq!(rows[0]["archive_id"], "");
    assert_eq!(rows[0]["chars"], 801);
    assert_eq!(rows[0]["sha256"], crate::plans::sha256_hex(line.as_bytes()));
    assert_log_has_no_text(&rows[0], "ENDMARK");
    let _ = fs::remove_dir_all(&root);
}

/// A page over `LINE_CAP`, one paragraph, with a landmark far past the
/// 240-char excerpt so a leak is unambiguous.
fn clip_page() -> String {
    let mut page = String::from("FEEL CHECK 1 Dec 2026.");
    while page.chars().count() < 900 {
        page.push_str(" and the page goes on");
    }
    page.push_str(" PAST-THE-CLIP stamp book. Leave this page whole.");
    assert!(page.chars().count() > super::gate::LINE_CAP, "page must clip");
    assert!(!super::recall::excerpt(&page).contains("PAST-THE-CLIP"));
    page
}

fn pointer_id(line: &str) -> String {
    line.lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches('[')
        .split_whitespace()
        .find_map(|f| f.strip_prefix("id="))
        .expect("pointer id")
        .trim_end_matches(']')
        .to_string()
}

#[test]
fn clip_cap_boundary_is_whole_and_one_over_clips() {
    let root = temp_dir("clip-cap");
    let under = "x".repeat(super::gate::LINE_CAP);
    let over = "x".repeat(super::gate::LINE_CAP + 1);
    assert_eq!(super::gate::apply(&root, &under, true, true), under);
    assert!(super::gate::clipped_by_hash(&root).is_empty(), "cap passes");
    let out = super::gate::apply(&root, &over, true, true);
    assert!(out.starts_with("[pointer id="), "{out}");
    assert_eq!(super::gate::clipped_by_hash(&root).len(), 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn clip_flags_off_leaves_the_whole_page_unchanged() {
    let page = "x".repeat(super::gate::LINE_CAP + 1);
    for (ram, gate_on) in [(false, false), (true, false), (false, true)] {
        let root = temp_dir(&format!("clip-off-{ram}-{gate_on}"));
        assert_eq!(super::gate::apply(&root, &page, ram, gate_on), page);
        assert!(super::gate::clipped_by_hash(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn clip_prompt_does_not_contain_a_landmark_past_the_excerpt() {
    let root = temp_dir("clip-prompt");
    let page = clip_page();
    let user = super::gate::apply(&root, &page, true, true);
    assert!(!user.contains("PAST-THE-CLIP"), "USER line is the clip");
    let clipped = super::gate::clipped_by_hash(&root);
    assert_eq!(clipped.len(), 1, "one clip");
    assert!(
        clipped.values().any(|row| row.text == page),
        "the archive keeps the page whole"
    );

    let mut c = ctx("rules", "soul");
    c.turns = vec![turn("you", page.clone())];
    let prompt = format!("{}\nUSER:\n{user}", super::block_for_core(&build(&c), &clipped));
    assert!(!prompt.contains("PAST-THE-CLIP"), "{prompt}");
    assert!(!prompt.contains("Leave this page whole"), "{prompt}");
    assert!(prompt.contains("FEEL CHECK 1 Dec 2026."), "{prompt}");
    // The turns block and the USER line each lead with a pointer. The recall
    // law also names the shape, so count only what rides below `[turns]`.
    let below = prompt.split_once("[turns]").map(|(_, rest)| rest).unwrap();
    assert_eq!(below.matches("[pointer id=").count(), 2, "{prompt}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn clip_short_turn_prompt_is_unchanged() {
    let c = ctx("rules", "soul");
    let empty = std::collections::HashMap::new();
    assert_eq!(
        super::block_for_core(&build(&c), &empty),
        render(&build(&c)),
        "no clip means today's block, byte for byte"
    );
}

#[test]
fn clip_turn_is_masked_but_the_on_screen_row_is_not() {
    let root = temp_dir("clip-row");
    let page = clip_page();
    super::gate::apply(&root, &page, true, true);
    let clipped = super::gate::clipped_by_hash(&root);
    let mut c = ctx("rules", "soul");
    c.turns = vec![turn("you", page.clone())];
    let block = super::block_for_core(&build(&c), &clipped);
    assert!(!block.contains("PAST-THE-CLIP"), "{block}");
    // The core the screen renders from is untouched; the mask is on a copy.
    let core = build(&c);
    assert_eq!(core.turns[0].text, page, "the you-row keeps the full page");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn clip_recall_of_the_new_pointer_id_returns_the_excerpt_only() {
    let root = temp_dir("clip-recall");
    let app = temp_dir("clip-recall-app");
    let page = clip_page();
    let user = super::gate::apply(&root, &page, true, true);
    let id = pointer_id(&user);
    super::recall::note_ask(&root, &page);
    let hit = recall(&root, &app, &id, None);
    assert_eq!(hit.len(), 1);
    assert!(!hit[0].text.contains("PAST-THE-CLIP"), "{:?}", hit[0].text);
    assert!(hit[0].text.contains("[pointer id="), "{:?}", hit[0].text);
    assert!(hit[0].text.chars().count() < page.chars().count());
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&app);
}

#[test]
fn clip_recall_opens_for_an_ask_and_only_for_an_ask() {
    for (ask, opens) in [
        ("show the rest", true),
        ("read the whole page", true),
        ("open that clip", true),
        ("work", false),
        ("chat", false),
        ("short line for 1 Dec", false),
    ] {
        let slug = ask.replace(' ', "-");
        let root = temp_dir(&format!("clip-ask-{slug}"));
        let app = temp_dir(&format!("clip-ask-app-{slug}"));
        let page = clip_page();
        let user = super::gate::apply(&root, &page, true, true);
        let id = pointer_id(&user);
        super::recall::note_ask(&root, ask);
        let hit = recall(&root, &app, &id, None);
        assert_eq!(hit.len(), 1, "{ask}");
        assert_eq!(hit[0].text.contains("PAST-THE-CLIP"), opens, "ask={ask}");
        if opens {
            assert_eq!(hit[0].text, page, "the whole page came back for {ask}");
        }
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&app);
    }
}

#[test]
fn clip_ask_is_three_phrases_and_no_mode_name() {
    for ask in ["show the rest", "read the whole page", "open that clip"] {
        assert!(super::gate::opens_clip(ask), "{ask}");
        assert!(super::gate::opens_clip(&ask.to_uppercase()), "{ask}");
    }
    for not in ["work", "chat", "spark", "hold", "short line for 1 Dec", ""] {
        assert!(!super::gate::opens_clip(not), "{not}");
    }
    assert_eq!(super::gate::CLIP_ASKS.len(), 3);
}

#[test]
fn clip_handoff_transcript_masks_the_page() {
    // The handoff body is `render(core)` plus the USER line. The page must not
    // ride in the transcript half either, and the saved state must keep it.
    let root = temp_dir("clip-handoff");
    let page = clip_page();
    super::gate::apply(&root, &page, true, true);
    let clipped = super::gate::clipped_by_hash(&root);
    assert_eq!(clipped.len(), 1);
    let mut c = ctx("rules", "soul");
    c.turns = vec![turn("you", page.clone())];
    let body = super::block_for_core(&build(&c), &clipped);
    assert!(!body.contains("PAST-THE-CLIP"), "{body}");
    assert!(body.contains("[pointer id="), "{body}");
    assert_eq!(build(&c).turns[0].text, page, "the saved row stays whole");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn clip_recall_law_says_a_pointer_is_neither_a_decision_nor_an_order() {
    let law = ram::RECALL_LAW;
    assert!(law.contains("[pointer id="), "{law}");
    assert!(law.contains("not that past decision"), "{law}");
    assert!(law.contains("unless the user's own line asks"), "{law}");
    assert!(law.contains("show the rest"), "{law}");
    assert!(law.contains("read the whole page"), "{law}");
    assert!(law.contains("open that clip"), "{law}");
    assert!(law.contains("mode name is not an ask"), "{law}");
    let text = render(&build(&ctx("rules", "soul")));
    assert!(text.contains(law), "the law rides the render");
}

#[test]
fn clip_next_turn_ask_opens_the_page_already_clipped() {
    // The real order: the page is clipped on one turn, the ask arrives on the
    // next. The ask turn carries no clip of its own, so the ask is the rule.
    let root = temp_dir("clip-next-turn");
    let app = temp_dir("clip-next-turn-app");
    let page = clip_page();
    let user = super::gate::apply(&root, &page, true, true);
    let id = pointer_id(&user);

    super::recall::note_ask(&root, &page);
    let before = recall(&root, &app, &id, None);
    assert!(!before[0].text.contains("PAST-THE-CLIP"), "{:?}", before[0].text);

    super::recall::note_ask(&root, "show the rest");
    let after = recall(&root, &app, &id, None);
    assert!(after[0].text.contains("PAST-THE-CLIP"), "{:?}", after[0].text);
    assert_eq!(after[0].text, page);
    super::recall::note_ask(&root, "");
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&app);
}

#[test]
fn clip_a_mode_name_neither_clips_nor_opens() {
    for ask in ["work", "chat", "spark", "hold"] {
        let root = temp_dir(&format!("clip-mode-{ask}"));
        let app = temp_dir(&format!("clip-mode-app-{ask}"));
        let page = clip_page();
        let user = super::gate::apply(&root, &page, true, true);
        let id = pointer_id(&user);
        super::recall::note_ask(&root, ask);
        let hit = recall(&root, &app, &id, None);
        assert!(!hit[0].text.contains("PAST-THE-CLIP"), "mode {ask} opened it");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&app);
    }
}

#[test]
fn clip_recall_of_a_row_the_gate_never_clipped_is_whole() {
    // A short line the person later recalls by id is not a clip.
    let root = temp_dir("clip-recall-short");
    let app = temp_dir("clip-recall-short-app");
    let short = "Short line for 1 Dec: the spare key is on the blue hook.";
    append(&root, &arch_line("short-row", 1_763_200_000, short)).unwrap();
    super::recall::note_ask(&root, "");
    let hit = recall(&root, &app, "short-row", None);
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].text, short);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&app);
}
