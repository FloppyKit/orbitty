    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn brain_parses_and_formats() {
        let o = parse(&argv(&["brain"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.read");
        assert_eq!(args, serde_json::json!({}));
        assert!(USAGE.contains("brain [--json]"));
        let o = parse(&argv(&["--json", "brain"])).unwrap();
        assert!(o.json);
        let (tool, _) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.read");
        let empty = format_brain(&serde_json::json!({}));
        assert!(empty.contains("(no season)"));
        assert!(empty.contains("not connected") || empty.contains("Calendar:"));
        let filled = format_brain(&serde_json::json!({
            "season": "Keep evenings quiet.\n",
            "calendar": { "status": "authorized", "events": [{ "title": "Standup" }] },
            "runway": {
                "vips": [{ "name": "Sam", "status": "overdue" }],
                "promises": [{ "text": "Call Sam" }]
            },
            "board": { "activeCards": 3, "openNeeded": 1 },
            "mirrorVsDrift": { "notes": ["Season words overlap active planet names."] }
        }));
        assert!(filled.contains("Keep evenings quiet."));
        assert!(filled.contains("Standup"));
        assert!(filled.contains("Calendar: authorized"));
        assert!(!filled.contains("calendars"));
        assert!(filled.contains("Sam"));
        assert!(filled.contains("Call Sam"));
        assert!(filled.contains("3 active"));
        let counted = format_brain(&serde_json::json!({
            "calendar": {
                "status": "authorized",
                "calendarCount": 3,
                "sourceCount": 2,
                "events": [{ "title": "Standup" }]
            }
        }));
        assert!(counted.contains("Calendar: authorized (3 calendars, 2 sources)"));
        assert!(counted.contains("Standup"));
        let named = format_brain(&serde_json::json!({
            "calendar": {
                "status": "authorized",
                "calendarCount": 4,
                "sourceCount": 2,
                "calendars": [
                    { "title": "Home", "source": "iCloud" },
                    { "title": "Work", "source": "iCloud" },
                    { "title": "Birthdays", "source": "" },
                    { "title": "US Holidays", "source": "Other" }
                ],
                "events": []
            }
        }));
        assert!(named.contains("Calendar: authorized (4 calendars, 2 sources)"));
        assert!(named.contains("  Synced: iCloud: Home, Work · Other: Birthdays, US Holidays"));
    }

    #[test]
    fn brain_write_verbs_parse() {
        let o = parse(&argv(&["brain", "season", "--text", "Ship Alpha"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.season_set");
        assert_eq!(args["text"], "Ship Alpha");
        let o = parse(&argv(&[
            "brain", "vip", "add", "--name", "Sam", "--days", "7", "--notes", "tea",
        ]))
        .unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.vip_upsert");
        assert_eq!(args["name"], "Sam");
        assert_eq!(args["cadenceDays"], 7);
        assert_eq!(args["note"], "tea");
        let o = parse(&argv(&["brain", "vip", "touch", "--name", "Sam"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.vip_touch");
        assert_eq!(args["name"], "Sam");
        let o = parse(&argv(&["brain", "vip", "rm", "--id", "vip-a"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.vip_rm");
        assert_eq!(args["id"], "vip-a");
        let o = parse(&argv(&[
            "brain", "promise", "add", "--due", "2026-12-19", "--", "Call Sam",
        ]))
        .unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.promise_add");
        assert_eq!(args["text"], "Call Sam");
        assert_eq!(args["dueDay"], "2026-12-19");
        let o = parse(&argv(&["brain", "promise", "done", "--text", "Call Sam"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "brain.promise_done");
        assert_eq!(args["text"], "Call Sam");
        assert!(USAGE.contains("brain season"));
        assert!(USAGE.contains("brain vip add"));
        assert!(USAGE.contains("brain promise done"));
    }

    #[test]
    fn stars_checkin_set_parses() {
        let o = parse(&argv(&[
            "--json",
            "stars",
            "checkin",
            "set",
            "--axis",
            "sleep",
            "--value",
            "4",
            "--date",
            "2099-12-31",
        ]))
        .unwrap();
        assert!(o.json);
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "stars.checkin.set");
        assert_eq!(args["axis"], "sleep");
        assert_eq!(args["value"], 4);
        assert_eq!(args["date"], "2099-12-31");
    }

    #[test]
    fn history_verbs_parse() {
        let o = parse(&argv(&[
            "--json", "history", "list", "--card", "c-1", "--project", "p-1", "--limit", "12",
        ]))
        .unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "history.list");
        assert_eq!(args, serde_json::json!({ "card": "c-1", "project": "p-1", "limit": 12 }));
        let (tool, args) = tool_call(&parse(&argv(&["history", "list"])).unwrap()).unwrap();
        assert_eq!(tool, "history.list");
        assert_eq!(args, serde_json::json!({}));
        for bad in ["0", "501", "x"] {
            let o = parse(&argv(&["history", "list", "--limit", bad])).unwrap();
            assert!(tool_call(&o).is_err(), "{bad}");
        }
        let (tool, args) = tool_call(&parse(&argv(&["history", "checkpoint"])).unwrap()).unwrap();
        assert_eq!(tool, "history.checkpoint");
        assert_eq!(args, serde_json::json!({}));
        assert!(USAGE.contains("history list [--card ID] [--project ID] [--limit N]"));
        assert!(USAGE.contains("history checkpoint"));
    }

    #[test]
    fn history_rewind_verbs_parse() {
        let call = |a: &[&str]| tool_call(&parse(&argv(a)).unwrap());
        assert_eq!(call(&["history", "drift"]).unwrap(), ("history.drift", serde_json::json!({})));
        let (tool, args) = call(&["history", "rewind", "--to", "h-1"]).unwrap();
        assert_eq!((tool, args), ("history.rewind", serde_json::json!({ "to": "h-1" })));
        let (_, args) = call(&[
            "history", "rewind", "--to", "h-1", "--card", "c-1", "--remove-added", "--confirm",
        ])
        .unwrap();
        assert_eq!(
            args,
            serde_json::json!({ "to": "h-1", "card": "c-1", "removeAdded": true, "confirm": true })
        );
        assert!(call(&["history", "rewind"]).is_err(), "needs --to");
        for verb in ["repair", "keep"] {
            let (tool, args) = call(&["history", verb]).unwrap();
            assert_eq!(tool, format!("history.{verb}"));
            assert_eq!(args, serde_json::json!({ "confirm": false }));
            let (_, args) = call(&["history", verb, "--confirm"]).unwrap();
            assert_eq!(args, serde_json::json!({ "confirm": true }));
        }
        for line in [
            "history drift",
            "history rewind --to ID [--card C] [--remove-added] [--confirm]",
            "history repair [--confirm]",
            "history keep [--confirm]",
        ] {
            assert!(USAGE.contains(line), "{line}");
        }
    }

    #[test]
    fn stars_log_set_keeps_an_empty_clear() {
        let o = parse(&argv(&[
            "stars", "log", "set", "--win1", "", "--date", "2099-12-31",
        ]))
        .unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "stars.log.set");
        assert_eq!(args["win1"], "");
        assert!(args.get("win2").is_none());
    }

    #[test]
    fn stars_journal_append_and_reflect_flags() {
        let o = parse(&argv(&[
            "stars",
            "journal",
            "append",
            "--date",
            "2099-12-31",
            "--planet",
            "orbitty",
            "--",
            "a note",
        ]))
        .unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "stars.journal.append");
        assert_eq!(args["text"], "a note");
        assert_eq!(args["planet"], "orbitty");

        let o = parse(&argv(&[
            "stars",
            "reflect",
            "write",
            "--date",
            "2099-12-31",
            "--cloud",
            "off",
            "--answers",
            "{\"spokes\":true}",
        ]))
        .unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "stars.reflect.write");
        assert_eq!(args["template"], "ledger");
        assert_eq!(args["answers"]["cloud"], false);
        assert_eq!(args["answers"]["spokes"], true);
    }

    #[test]
    fn companion_harness_verbs_parse() {
        let o = parse(&argv(&["companion", "harnesses"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "companion.harnesses");
        assert!(args.as_object().unwrap().is_empty());

        let o = parse(&argv(&["companion", "set-backend", "--", "hermes"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "companion.set_backend");
        assert_eq!(args["id"], "hermes");

        let o = parse(&argv(&["companion", "set-backend", "--", ""])).unwrap();
        let (_, args) = tool_call(&o).unwrap();
        assert_eq!(args["id"], "");
    }

    #[test]
    fn companion_route_request_matches_mcp() {
        let o = parse(&argv(&["companion", "route", "--", "board"])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        assert_eq!(tool, "companion.route");
        let req = json!({ "v": 1, "id": "1", "tool": tool, "args": args });
        assert_eq!(
            serde_json::to_string(&req).unwrap(),
            r#"{"args":{"line":"board"},"id":"1","tool":"companion.route","v":1}"#
        );
        let o = parse(&argv(&["companion", "route", "--", "say \"hi\""])).unwrap();
        let (tool, args) = tool_call(&o).unwrap();
        let req = json!({ "v": 1, "id": "1", "tool": tool, "args": args });
        assert_eq!(
            serde_json::to_string(&req).unwrap(),
            "{\"args\":{\"line\":\"say \\\"hi\\\"\"},\"id\":\"1\",\"tool\":\"companion.route\",\"v\":1}"
        );
    }

    #[test]
    fn go_runner_verbs_parse_and_refuse_permission_flags() {
        let (tool, args) = tool_call(&parse(&argv(&["go", "runner"])).unwrap()).unwrap();
        assert_eq!(tool, "go.runner_get");
        assert_eq!(args, serde_json::json!({}));
        let (tool, args) =
            tool_call(&parse(&argv(&["go", "runner", "--file", "/tmp/GO.md"])).unwrap()).unwrap();
        assert_eq!(tool, "go.runner_get");
        assert_eq!(args["file"], "/tmp/GO.md");
        assert!(tool_call(
            &parse(&argv(&["go", "runner", "--file", "/tmp/GO.md", "--reset"])).unwrap()
        )
        .is_err());
        let (tool, args) =
            tool_call(&parse(&argv(&["go", "runner", "--set", "pi-grok"])).unwrap()).unwrap();
        assert_eq!(tool, "go.runner_set");
        assert_eq!(args, serde_json::json!({"runner": "pi-grok"}));
        let (tool, args) = tool_call(&parse(&argv(&["go", "runner", "--reset"])).unwrap()).unwrap();
        assert_eq!(tool, "go.runner_set");
        assert_eq!(args, serde_json::json!({"reset": true}));
        assert!(tool_call(
            &parse(&argv(&["go", "runner", "--set", "pi-grok", "--reset"])).unwrap()
        )
        .is_err());
        let (tool, args) =
            tool_call(&parse(&argv(&["go", "start", "--card", "c-1"])).unwrap()).unwrap();
        assert_eq!(tool, "go.start");
        assert_eq!(args, serde_json::json!({"card": "c-1"}));
        let (_, args) =
            tool_call(&parse(&argv(&["go", "run-status", "--id", "r-1"])).unwrap()).unwrap();
        assert_eq!(args["run_id"], "r-1");
        let (tool, args) =
            tool_call(&parse(&argv(&["go", "run-result", "--id", "r-1"])).unwrap()).unwrap();
        assert_eq!(tool, "go.run_result");
        assert_eq!(args["run_id"], "r-1");
        let (tool, args) = tool_call(&parse(&argv(&["flags", "list"])).unwrap()).unwrap();
        assert_eq!(tool, "flags.list");
        assert_eq!(args, serde_json::json!({}));
        let (tool, args) =
            tool_call(&parse(&argv(&["flags", "set", "go_start", "off"])).unwrap()).unwrap();
        assert_eq!(tool, "flags.set");
        assert_eq!(args, serde_json::json!({"id": "go_start", "on": false}));
        let (tool, args) =
            tool_call(&parse(&argv(&["flags", "set", "tabbity_bridge", "on"])).unwrap()).unwrap();
        assert_eq!(tool, "flags.set");
        assert_eq!(args["on"], true);
        assert!(tool_call(&parse(&argv(&["flags", "set", "go_start", "maybe"])).unwrap()).is_err());
        let (tool, args) = tool_call(&parse(&argv(&["flags", "auto", "off"])).unwrap()).unwrap();
        assert_eq!(tool, "flags.auto");
        assert_eq!(args, serde_json::json!({"on": false}));
        let (tool, args) = tool_call(&parse(&argv(&["herdr", "status"])).unwrap()).unwrap();
        assert_eq!(tool, "herdr.status");
        assert_eq!(args, serde_json::json!({}));
        let (tool, args) =
            tool_call(&parse(&argv(&["herdr", "peek", "c-1", "--limit", "40"])).unwrap()).unwrap();
        assert_eq!(tool, "herdr.peek");
        assert_eq!(args["card"], "c-1");
        assert_eq!(args["lines"], 40);
        for flag in ["--cook", "--allow-push"] {
            let err = match parse(&argv(&["go", "runner", flag])) {
                Err(e) => e,
                Ok(_) => panic!("{flag} should be a usage error"),
            };
            assert!(err.contains("unknown flag"), "{flag}: {err}");
        }
        assert!(USAGE.contains("go runner [--set ID | --reset | --file PATH]"));
        assert!(!USAGE.contains("--allow-push"));
        assert!(!USAGE.contains("--cook"));
    }

    #[test]
    fn events_since_parses() {
        let (tool, args) = tool_call(&parse(&argv(&["events", "since", "0"])).unwrap()).unwrap();
        assert_eq!(tool, "events.since");
        assert_eq!(args, serde_json::json!({ "after": 0 }));
        let (_, args) =
            tool_call(&parse(&argv(&["events", "since", "4", "--limit", "2"])).unwrap()).unwrap();
        assert_eq!(args, serde_json::json!({ "after": 4, "limit": 2 }));
        assert!(tool_call(&parse(&argv(&["events", "since"])).unwrap()).is_err());
        assert!(parse(&argv(&["events", "since", "-1"])).is_err());
        assert!(
            tool_call(&parse(&argv(&["events", "since", "0", "--limit", "501"])).unwrap()).is_err()
        );
        assert!(
            tool_call(&parse(&argv(&["events", "since", "0", "--limit", "0"])).unwrap()).is_err()
        );
        assert!(USAGE.contains("events since <n> [--limit N]"));
    }

    #[test]
    fn archive_verbs_parse() {
        let (tool, args) =
            tool_call(&parse(&argv(&["companion", "archive-tail", "-n", "5"])).unwrap()).unwrap();
        assert_eq!(tool, "companion.archive_tail");
        assert_eq!(args["n"], 5);
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "resets", "--n", "3", "--date", "2026-10-30"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.resets");
        assert_eq!(args["n"], 3);
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "roll", "--reason", "manual_test"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.roll");
        assert_eq!(args["reason"], "manual_test");
        assert!(
            tool_call(&parse(&argv(&["companion", "roll", "--reason", "budget"])).unwrap())
                .is_err()
        );
        assert!(USAGE.contains("companion archive-tail"));
        assert!(USAGE.contains("companion roll --reason manual_test"));
    }

    #[test]
    fn memory_verbs_parse() {
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "recall", "--planet", "p1", "--", "decided"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.recall");
        assert_eq!(args["query"], "decided");
        assert_eq!(args["planet"], "p1");
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "tags-propose", "--", "Hello, World"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.tags_propose");
        assert_eq!(args["names"], "Hello, World");
        let (tool, args) =
            tool_call(&parse(&argv(&["companion", "tags-accept", "--planet", "p1"])).unwrap())
                .unwrap();
        assert_eq!(tool, "companion.tags_accept");
        assert_eq!(args["planet"], "p1");
        assert!(USAGE.contains("companion recall"));
        assert!(USAGE.contains("companion tags-accept"));
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "rule_set", "--text", "Always answer in CT times"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.rule_set");
        assert_eq!(args["text"], "Always answer in CT times");
        let (tool, args) =
            tool_call(&parse(&argv(&["companion", "rule_rm", "--id", "ur-1"])).unwrap()).unwrap();
        assert_eq!(tool, "companion.rule_rm");
        assert_eq!(args["id"], "ur-1");
        let (tool, _) =
            tool_call(&parse(&argv(&["companion", "rule_list"])).unwrap()).unwrap();
        assert_eq!(tool, "companion.rule_list");
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "get", "--id", "t-1"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.get");
        assert_eq!(args["id"], "t-1");
        let (tool, args) = tool_call(
            &parse(&argv(&["companion", "tags-unpin", "--name", "pinned", "--planet", "p1"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "companion.tags_unpin");
        assert_eq!(args["name"], "pinned");
        assert!(USAGE.contains("companion rule_set"));
        assert!(USAGE.contains("companion get --id"));
    }

    #[test]
    fn cold_tree_verbs_parse() {
        let (tool, args) = tool_call(&parse(&argv(&["companion", "wake"])).unwrap()).unwrap();
        assert_eq!(tool, "companion.wake");
        assert_eq!(args, serde_json::json!({}));
        let (tool, args) =
            tool_call(&parse(&argv(&["companion", "zoom", "p-1", "2"])).unwrap()).unwrap();
        assert_eq!(tool, "companion.zoom");
        assert_eq!(args["id"], "p-1");
        assert_eq!(args["n"], 2);
        assert!(tool_call(&parse(&argv(&["companion", "zoom", "p-1", "nope"])).unwrap()).is_err());
        assert!(USAGE.contains("companion wake"));
        assert!(USAGE.contains("companion zoom <id> <n>"));
    }

    #[test]
    fn export_out_outside_home_refused() {
        let home = std::env::temp_dir().join(format!(
            "orbitty-ctl-home-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let err = super::ledger::export_with(
            &home,
            &home,
            Some("/tmp/orbitty-shim-ledger-out.tsv"),
            "2026-10-30",
        )
        .unwrap_err();
        assert!(err.contains("HOME"), "{err}");
        let body = super::ledger::export_with(&home, &home, Some("~/ok.tsv"), "2026-10-30").unwrap();
        assert!(body.starts_with("shim_id\t"));
        assert!(std::fs::read_to_string(home.join("ok.tsv")).unwrap().starts_with("shim_id\t"));
        let o = parse(&argv(&["ledger", "export", "--out", "~/ok.tsv"])).unwrap();
        assert_eq!(o.out.as_deref(), Some("~/ok.tsv"));
        assert!(super::ledger::run(&parse(&argv(&["ledger", "nope"])).unwrap()).is_err());
        assert!(USAGE.contains("ledger export [--out PATH]"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn wake_verbs_parse() {
        let (tool, args) = tool_call(
            &parse(&argv(&[
                "wake", "sub", "--seat", "primary", "--e-type", "board-move", "--dedupe", "60",
            ]))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "wake.subscribe");
        assert_eq!(args["seat"], "primary");
        assert_eq!(args["e_types"][0], "board-move");
        assert_eq!(args["dedupe_s"], 60);
        let (tool, args) = tool_call(
            &parse(&argv(&["wake", "ack", "--seat", "primary", "--upto", "9"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "wake.ack");
        assert_eq!(args["upto_seq"], 9);
        let (tool, args) = tool_call(
            &parse(&argv(&["wake", "alarm", "--seat", "primary", "--at", "+2m"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "wake.alarm");
        assert_eq!(args["at"], "+2m");
        let (tool, _) = tool_call(&parse(&argv(&["wake", "status", "--seat", "primary"])).unwrap()).unwrap();
        assert_eq!(tool, "wake.status");
        let (tool, _) = tool_call(&parse(&argv(&["wake", "resume", "--seat", "primary"])).unwrap()).unwrap();
        assert_eq!(tool, "wake.resume");
        assert!(parse(&argv(&["wake", "sub"])).is_ok());
        assert!(tool_call(&parse(&argv(&["wake", "sub"])).unwrap()).is_err());
        assert!(USAGE.contains("wake sub --seat"));
        assert!(USAGE.contains("wake alarm --seat"));
    }

    #[test]
    fn kanban_link_dep_parses() {
        let (tool, args) = tool_call(
            &parse(&argv(&["kanban", "link-dep", "--id", "c", "--on", "b"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "kanban.link_dep");
        assert_eq!(args["id"], "c");
        assert_eq!(args["blocker"], "b");
        let (tool, args) = tool_call(
            &parse(&argv(&["kanban", "unlink-dep", "--id", "c", "--on=b"])).unwrap(),
        )
        .unwrap();
        assert_eq!(tool, "kanban.unlink_dep");
        assert_eq!(args["blocker"], "b");
        assert!(tool_call(&parse(&argv(&["kanban", "link-dep", "--id", "c"])).unwrap()).is_err());
        assert!(USAGE.contains("kanban link-dep"));
        assert!(USAGE.contains("kanban unlink-dep"));
    }

    #[test]
    fn herdr_jump_parses_card_and_observe() {
        let (tool, args) = tool_call(&parse(&argv(&["herdr", "jump", "c-1"])).unwrap()).unwrap();
        assert_eq!(tool, "herdr.jump");
        assert_eq!(args["card"], "c-1");
        assert!(args.get("observe").is_none());
        let (_, args) =
            tool_call(&parse(&argv(&["herdr", "jump", "c-1", "--observe"])).unwrap()).unwrap();
        assert_eq!(args["observe"], true);
        let (_, args) =
            tool_call(&parse(&argv(&["herdr", "jump", "c-9", "--full"])).unwrap()).unwrap();
        assert_eq!(args["card"], "c-9");
        assert_eq!(args["observe"], false);
        assert!(
            tool_call(&parse(&argv(&["herdr", "jump", "c-1", "--observe", "--full"])).unwrap())
                .is_err()
        );
        assert!(tool_call(&parse(&argv(&["herdr", "jump"])).unwrap()).is_err());
        assert!(USAGE.contains("herdr jump <card> [--observe | --full]"));
    }

    #[test]
    fn seat_outcomes_parses() {
        let (tool, args) = tool_call(&parse(&argv(&["seat", "outcomes"])).unwrap()).unwrap();
        assert_eq!(tool, "seat.outcomes");
        assert_eq!(args, serde_json::json!({}));
        assert!(USAGE.contains("seat outcomes"));
    }

    /// 61b: the board drawer's edits as commands. No new flag is invented —
    /// the other card is `--on`, the toggle is the `toggle` word.
    #[test]
    fn parity_61b_board_edits_parse() {
        let call = |a: &[&str]| tool_call(&parse(&argv(a)).unwrap());
        let (tool, args) = call(&["kanban", "nest", "--id", "c-1", "--on", "c-2"]).unwrap();
        assert_eq!((tool, args), ("kanban.nest", serde_json::json!({ "id": "c-1", "parent": "c-2" })));
        assert!(call(&["kanban", "nest", "--id", "c-1"]).is_err(), "needs --on");
        let (tool, args) = call(&["kanban", "add", "--title", "t", "--on", "c-2"]).unwrap();
        assert_eq!(tool, "kanban.add");
        assert_eq!(args["parent"], "c-2");
        let (tool, args) = call(&["kanban", "unnest", "--id", "c-1"]).unwrap();
        assert_eq!((tool, args), ("kanban.unnest", serde_json::json!({ "id": "c-1" })));
        let (tool, args) = call(&["kanban", "title", "--id", "c-1", "--", "New name"]).unwrap();
        assert_eq!(tool, "kanban.title");
        assert_eq!(args["title"], "New name");
        assert!(call(&["kanban", "title", "--id", "c-1"]).is_err(), "needs payload");
        // An explicit empty --project is the inbox, not a missing flag.
        let (tool, args) = call(&["kanban", "planet", "--id", "c-1", "--project", ""]).unwrap();
        assert_eq!((tool, args), ("kanban.planet", serde_json::json!({ "id": "c-1", "projectId": "" })));
        assert!(call(&["kanban", "planet", "--id", "c-1"]).is_err(), "needs --project");
        let (tool, args) = call(&["kanban", "due", "--id", "c-1", "--date", "2099-01-02"]).unwrap();
        assert_eq!(tool, "kanban.due");
        assert_eq!(args["date"], "2099-01-02");
        let (_, args) = call(&["kanban", "due", "--id", "c-1", "--date", ""]).unwrap();
        assert_eq!(args["date"], "", "empty clears");
        assert!(call(&["kanban", "due", "--id", "c-1"]).is_err());
        let (tool, args) = call(&["kanban", "tag", "--id", "c-1", "--add", "t-1"]).unwrap();
        assert_eq!((tool, args), ("kanban.tag", serde_json::json!({ "id": "c-1", "add": "t-1" })));
        let (_, args) = call(&["kanban", "tag", "--id", "c-1", "--rm", "t-1"]).unwrap();
        assert_eq!(args, serde_json::json!({ "id": "c-1", "rm": "t-1" }));
        assert!(call(&["kanban", "tag", "--id", "c-1"]).is_err(), "one mode");
        assert!(
            call(&["kanban", "tag", "--id", "c-1", "--add", "t-1", "--rm", "t-2"]).is_err(),
            "one mode"
        );
        let (tool, args) = call(&["kanban", "subtask", "--id", "c-1", "--add", "one"]).unwrap();
        assert_eq!((tool, args), ("kanban.subtask", serde_json::json!({ "id": "c-1", "add": "one" })));
        let (_, args) = call(&["kanban", "subtask", "--id", "c-1", "--rm", "s-1"]).unwrap();
        assert_eq!(args, serde_json::json!({ "id": "c-1", "rm": "s-1" }));
        let (_, args) = call(&["kanban", "subtask", "toggle", "--id", "c-1", "--on", "s-1"]).unwrap();
        assert_eq!(args, serde_json::json!({ "id": "c-1", "toggle": "s-1" }));
        assert!(call(&["kanban", "subtask", "--id", "c-1"]).is_err(), "one mode");
        let (tool, args) = call(&["kanban", "rating", "--id", "c-1", "--value", "7"]).unwrap();
        assert_eq!((tool, args), ("kanban.rating", serde_json::json!({ "id": "c-1", "value": 7 })));
        assert!(call(&["kanban", "rating", "--id", "c-1"]).is_err(), "needs --value");
        assert!(call(&["kanban", "rating", "--id", "c-1", "--value", "high"]).is_err());
        // 62: the in-column lane move, one mode at a time.
        let (tool, args) = call(&["kanban", "order", "--id", "c-1", "--index", "0"]).unwrap();
        assert_eq!((tool, args), ("kanban.order", serde_json::json!({ "id": "c-1", "index": 0 })));
        let (_, args) = call(&["kanban", "order", "--id", "c-1", "--index=2"]).unwrap();
        assert_eq!(args, serde_json::json!({ "id": "c-1", "index": 2 }));
        let (tool, args) = call(&["kanban", "order", "--id", "c-1", "--before", "c-2"]).unwrap();
        assert_eq!((tool, args), ("kanban.order", serde_json::json!({ "id": "c-1", "before": "c-2" })));
        assert!(call(&["kanban", "order", "--id", "c-1"]).is_err(), "one mode");
        assert!(
            call(&["kanban", "order", "--id", "c-1", "--index", "0", "--before", "c-2"])
                .is_err(),
            "one mode"
        );
        assert!(call(&["kanban", "order", "--before", "c-2"]).is_err(), "needs --id");
        assert!(
            call(&["kanban", "order", "--id", "c-1", "--index", "top"]).is_err(),
            "--index is a number"
        );
        let (tool, args) = call(&["needed", "later", "--id", "n-1"]).unwrap();
        assert_eq!((tool, args), ("needed.later", serde_json::json!({ "id": "n-1" })));
        let (tool, args) = call(&["needed", "skip", "--id", "n-1"]).unwrap();
        assert_eq!((tool, args), ("needed.skip", serde_json::json!({ "id": "n-1" })));
        let (tool, args) = call(&["links", "approvals"]).unwrap();
        assert_eq!((tool, args), ("links.approvals", serde_json::json!({})));
        let (tool, args) = call(&["yard", "status"]).unwrap();
        assert_eq!((tool, args), ("yard.status", serde_json::json!({})));
        let (tool, args) = call(&["soul", "get", "--project", "p-1"]).unwrap();
        assert_eq!((tool, args), ("soul.get", serde_json::json!({ "project": "p-1" })));
        assert!(call(&["soul", "get"]).is_err(), "needs --project");
        for line in [
            "kanban nest --id <card> --on <parent>",
            "kanban unnest --id <card>",
            "kanban rating --id <card> --value 1-7",
            "kanban order --id <card> --index N",
            "kanban order --id <card> --before <card>",
            "needed later --id <id>",
            "needed skip --id <id>",
            "links approvals",
            "yard status",
            "soul get --project P",
        ] {
            assert!(USAGE.contains(line), "{line}");
        }
    }

    #[test]
    fn connect_parses_detect_and_flags() {
        let o = parse(&argv(&[
            "--json",
            "connect",
            "--detect",
            "--home",
            "/tmp/orbitty-home",
            "--mcp-path",
            "/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp",
        ]))
        .unwrap();
        assert!(o.json);
        assert!(o.detect);
        assert_eq!(o.words, vec!["connect".to_string()]);
        assert_eq!(o.home.as_deref(), Some("/tmp/orbitty-home"));
        assert_eq!(
            o.mcp_path.as_deref(),
            Some("/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp")
        );
        let o = parse(&argv(&["connect", "claude-desktop", "--dry-run", "--list"])).unwrap();
        assert!(o.dry_run);
        assert!(o.list);
        assert_eq!(o.words, vec!["connect".to_string(), "claude-desktop".to_string()]);
        assert!(USAGE.contains("connect --detect"));
        assert!(USAGE.contains("connect <target|all>"));
    }

    #[test]
    fn connect_engine_tempdir_json_yaml_and_dry_run() {
        let home = std::env::temp_dir().join(format!(
            "orbitty-ctl-connect-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("Library/Application Support/Claude")).unwrap();
        let mcp = "/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp";
        let o = parse(&argv(&[
            "--json",
            "connect",
            "--detect",
            "--home",
            home.to_str().unwrap(),
            "--mcp-path",
            mcp,
        ]))
        .unwrap();
        let text = super::connect::run(&o).unwrap();
        assert!(text.contains("claude-desktop"));
        assert!(text.contains(mcp));
        let o = parse(&argv(&[
            "connect",
            "claude-desktop",
            "--dry-run",
            "--home",
            home.to_str().unwrap(),
            "--mcp-path",
            mcp,
        ]))
        .unwrap();
        let dry = super::connect::run(&o).unwrap();
        assert!(dry.contains("dry-run") || dry.contains("would write"));
        let cfg = home.join("Library/Application Support/Claude/claude_desktop_config.json");
        assert!(!cfg.exists());
        let o = parse(&argv(&[
            "--json",
            "connect",
            "claude-desktop",
            "--home",
            home.to_str().unwrap(),
            "--mcp-path",
            mcp,
        ]))
        .unwrap();
        let applied = super::connect::run(&o).unwrap();
        assert!(applied.contains("connected") || applied.contains("updated"));
        let body = std::fs::read_to_string(&cfg).unwrap();
        assert!(body.contains(mcp));
        assert!(!body.contains("ORBITTY_SEAT_TOKEN"));
        std::fs::write(&cfg, "{ nope").unwrap();
        let o = parse(&argv(&[
            "connect",
            "claude-desktop",
            "--home",
            home.to_str().unwrap(),
            "--mcp-path",
            mcp,
        ]))
        .unwrap();
        assert!(super::connect::run(&o).unwrap_err().contains("malformed JSON"));
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "{ nope");
        let _ = std::fs::remove_dir_all(&home);
    }
