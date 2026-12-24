# Orbitty command parity

Every reasonable Orbitty command should be reachable by an agent, through the
same ACL and the same history door as `kanban.add`. A short list stays off, so
one agent cannot break the system, seal a GO, or stop every cook.

This file is the inventory. The machine block near the end is read by a test in
`src-tauri/src/bin/orbitty_mcp.rs`, so the tables and the code cannot drift
apart without a red gate.

## The four doors

| door | what it is | who sets the caller |
|---|---|---|
| socket | `control.sock`, one JSON line per call, `agents/control.rs` | the client's top-level `caller` |
| CLI | `orbittyctl`, one word per socket verb | none (no `mcp:` stamp, so no tier-C refusal) |
| MCP | `orbitty-mcp` over stdio; forwards to the socket with `caller = mcp:<client>:<pid>` | the adapter |
| ACP | none. Orbitty has no agent client protocol surface, and this GO adds none | — |

MCP is the agent door. Every MCP call is a socket call, so the ACL in
`control.json` and the one save door (`state::update`) apply the same way.

## Tiers

- **A** — read-safe. Listed for agents.
- **B** — a write, but through the same save door as `kanban.add`: one
  `crate::state::update` closure, one history line with actor `ctl`, one
  `state:changed` so the board repaints without a reload.
- **C** — kept off for agents. Not listed, and a call is refused with
  `kept off for agents: <reason>`. Matt keeps every C verb on `orbittyctl`, the
  tray, and the UI.

## Counts (after 61b)

| | count |
|---|---|
| socket verbs in scope (`control.rs` arms, without the seven Nightly `tabbity.*` verbs) | 155 |
| on `orbittyctl` | 154 (`app.accessibility_status` rides `status`) |
| listed by `orbitty-mcp` with `mcp_parity` on | 143 |
| listed by `orbitty-mcp` with `mcp_parity` off | 113 (the list the adapter served before this GO) |
| on ACP | 0 |
| reachable over the socket and CLI but not over MCP | 12 tier-C verbs, plus 4 tier-C arguments on listed verbs |
| gated by the flag (the 61a + 61b + 62 additions) | 30 (16 + 13 + 1) |
| UI-only actions with no verb | the tier-C list below, and layout/look |

## The flag

`mcp_parity` — one row, default **off**, `auto_on_verify` true, not
manual-only.

- Off: `tools/list` is exactly the list the adapter served before this GO. A
  call to a parity verb is `unknown tool … (flag mcp_parity is off)`.
- On: the 61a, 61b, and 62 rows below appear (30 verbs).
- Nightly flips it after a PASS. Stable never flips it.
- Kill switch: `orbittyctl flags set mcp_parity off`, then restart the client's
  MCP session.
- The tier-C refusal is **not** behind the flag. It only removes footguns, so
  it is on whether the flag is on or off.

The adapter reads the flag over the socket (`flags.list`) with a short timeout,
so there is one flag reader and no channel guess. No app running answers off.

## 1. Already on MCP before 61a

These are the 113 listed rows. Same names, same schemas, same replies as
before. Six rows that used to be listed are now tier C and are gone from the
list: `go.seal`, `project.rm`, `settings.plans_dir_set`, `settings.runner_set`,
`go.runner_set`, `plans.migrate_apply`.

| family | tier | note |
|---|---|---|
| `app.*`, `windows.list`, `state.get`, `packs.list`, `rail.state`, `relay.status`, `gate.status`, `herdr.status`, `herdr.peek`, `seat.outcomes` | A | reads |
| `stars.*` (8 reads) | A | reads; the 9 stars writes are B |
| `history.list`, `history.drift`, `events.since`, `flags.list`, `wake.list/inbox/status/resume`, `companion.get/links/recall/rule_list/agents/harnesses/archive_tail/resets`, `action.list`, `agent.list`, `route.table/classify`, `settings.plans_dir/runner`, `go.status/run_status/run_result/runner_get`, `plans.migrate`, `shift.status`, `sleeper.wake` | A | reads |
| `kanban.add/move/notes/note_append/link/link_dep/unlink_dep/open_link/open/assign`, `needed.open`, `log.append`, `project.add/rename`, `claim.*`, `action.add/run/rm`, `agent.add/rm/pin/pickup`, `windows.focus/minimize/restore/close`, `companion.open/send/play/route/roll/set_agent/set_backend/tags_*/rule_*`, `shift.tick/on/off`, `route.run`, `stars.open` + the 9 stars writes, `wake.subscribe/unsubscribe/ack/emit/alarm`, `history.checkpoint`, `go.start`, `herdr.jump` (observe only), `seat.led` | B | writes through the one save door |
| `history.rewind` / `repair` / `keep` **without** `confirm` | A | returns the plan, writes nothing |
| `agent.add` with `permissions: full-auto` | C | the argument is refused over MCP; read-only and workspace-write pass |
| `herdr.jump` with `observe: false` (typing into a seat) | C | the argument is refused over MCP; watch-only passes |
| `flags.set` on a manual-only row or a kill switch | C | the flag id is refused over MCP; ordinary flags pass |
| `history.rewind` / `repair` / `keep` with `confirm: true` | C | the argument is refused over MCP |

## 2. Added by 61a (16 rows, behind `mcp_parity`)

These verbs already existed on the socket and the CLI. 61a adds no backend
logic: only a ToolDef, a schema, and the flag.

| verb | tier | args | what it does |
|---|---|---|---|
| `seat.outcomes` | A | none | plain-language status for every agent seat |
| `herdr.status` | A | none | herdr seat snapshot |
| `herdr.peek` | A | `card`/`run`, `lines` | tail a seat; never types |
| `gate.status` | A | none | Hang interrupt gate state |
| `rail.state` | A | none | rail edge and habitat state |
| `relay.status` | A | none | relay enabled / replica / subscribers |
| `companion.now` | A read, B write | `job`, `last_error`, `last_green`, `do_not_retry`, `files` | no `job` = read now.json; with `job` = write it |
| `needed.answer` | B | `id`, `answer` | answer a Needed card; same event path as the composer |
| `kanban.assign_window` | B | `id`, `windowId` | tie one window to a card (empty unassigns) |
| `task.undo` | B | `id` | undo the last task step |
| `project.set_root` | B | `id`, `path` | the workspace root a planet's tasks open at |
| `companion.mode` | B | `mode` (spark\|chat\|work\|hold) | companion mode |
| `companion.note` | B | `line`, `mode` | one line on the live transcript, no model call |
| `companion.thin` | B | none | the one thin nod (debug / dev-thin builds) |
| `companion.free_mode` | B | `enabled` (bool) | Free Mode on or off |
| `companion.hack` | B | `live` (bool), `who`, `projectId` | dock LED while an agent is live |

## 3. Tier C — kept off for agents

Not listed. A call is answered `kept off for agents: <reason>` without touching
the socket, and a direct socket call stamped `mcp:` is `ERR_DENIED` (4) before
dispatch. `orbittyctl` reaches every one of these.

| verb | why an agent does not get it |
|---|---|
| `go.seal` | the seal is Matt's alone |
| `project.rm` | kills a planet and its walkers |
| `settings.plans_dir_set` | moves where GOs live |
| `settings.runner_set` | picks which harness cooks |
| `go.runner_set` | picks which runner cooks |
| `plans.migrate_apply` | rewrites the GO papers folder |
| `gate.inject` | STOP aborts live runs and freezes pickup |
| `flags.auto` | one switch for the after-Verify sweep on every flag |
| `relay.on` | publishes to the network |
| `relay.off` | stops the network publish for everyone |
| `relay.replica` | points the relay at a remote URL |
| `verify.close` | launches a Verify bot; agents do not verify |
| `hold.resume` | spawns an unsandboxed harness |
| `hold.send` | resumes a held session |
| `thread.pull` | reads arbitrary local files |

The refusal keys on the top-level `caller` the adapter stamps
(`mcp:<client>:<pid>`). It is not a per-seat token; a seat that runs
`orbittyctl` directly is still Full. A later GO can close that with a per-seat
token and a `control.json` profile.

## 3b. Added by 61b (13 rows, behind `mcp_parity`)

These were UI-only before. Each write is one `crate::state::update` (one
atomic save, one history line with actor `ctl`, one `state:changed`), so the
board repaints without a reload and `history list` shows the change. A step
that would land the same value saves nothing and writes no line.

| verb | tier | args | what it does |
|---|---|---|---|
| `kanban.nest` | B | `id`, `parent` | nest one todo under another (the board's attachChild). Todo only; refuses a self-parent, a cycle, and a missing parent. Nesting under a done card is allowed; the planet does not move |
| `kanban.unnest` | B | `id` | back to the top level (detachChild). A top-level card is a no-op |
| `kanban.add` | B | `parent` (optional) | mint the new todo already nested under an existing todo |
| `kanban.title` | B | `id`, `title` | rename (saveTitle). Empty refused; the same title is a no-op |
| `kanban.planet` | B | `id`, `projectId` | move the card to a planet (setPlanet). Id or one unique name; empty is the inbox; unknown or ambiguous refused. Also logs the board's `board-planet` line |
| `kanban.due` | B | `id`, `date` | set or clear the due date (setDue). `YYYY-MM-DD` stored as local noon; empty clears |
| `kanban.tag` | B | `id`, `add` or `rm` | wear or drop one existing tag (toggleCardTag). Existing tag ids or one unique name; never mints a tag; the last tag removed leaves no list |
| `kanban.subtask` | B | `id`, `add` / `toggle` / `rm` | one checklist line: add, flip done, or remove. An unknown subtask id is refused |
| `kanban.rating` | B | `id`, `value` 1-7 or 0 | rate or clear (setRating). Metadata only, never points |
| `needed.later` | B | `id` | snooze a Needed card (laterNeededCard). Needed cards only; also logs `needed-later` |
| `needed.skip` | B | `id` | skip a Needed card (skipNeededCard). Needed cards only; also logs `needed-skip` |
| `links.approvals` | A | none | the link approvals list `kanban.open_link` consults. Read-only, never writes it |
| `yard.status` | A | none | is the clowder (yard) out |
| `soul.get` | A | `project` | a planet's `soul.md`. Never writes the template: a planet with no file answers `exists: false` and an empty body |

CLI words are the board's own vocabulary. The parent is `--on`, the flag
`kanban link-dep` already uses for "the other card"; `parse.rs` owns the flag
table and is not in 61b's file list, so no new flag was added for this unit.
A subtask flip is spelled `kanban subtask toggle --id C --on S`.

## 3c. Added by 62 (1 row, behind `mcp_parity`)

The board's in-column lane had no command. The board paints the saved
`kanbanCards` array order for a column, and until 62 only the UI grab
(`persistColumnOrder` in `pageGrab.svelte.ts`) wrote it.

| verb | tier | args | what it does |
|---|---|---|---|
| `kanban.order` | B | `id`, and exactly one of `index` / `before` | put one top-level todo at a chosen place in its own column. `index` 0 is the top; `before` is just above that card. Same column and same planet only: a Needed card, a window card, a nested card, another column, another planet, and an index past the lane are refused and nothing is written. The lane is that column's saved array order, so only the lane's slots move and every other card keeps its array place. A move that lands the same place saves nothing |

The move is not a card field: it is one `crate::state::update` with the lane
rewritten on the live state (the writer delta copies cards by id), and it logs
one `board-order` line — the board's own vocabulary, the same shape as
`board-planet`. Rewind restores fields, never the lane, so there is no extra
field in `state.json`. CLI: `orbittyctl kanban order --id C --index N` or
`orbittyctl kanban order --id C --before <card>` (62 owns those two flags).

## 4. Not linked

**Kept off by design, no verb built**: `kanban.delete` (cards are marked, never
deleted), `needed.rule_add` (a standing rule pre-approves future Needed asks),
approvals remove/clear, history undo, secrets and endpoint setters, raw script
run / process launch / pack download, OS permission prompts.

**Not linked at all**: layout and look (window frames, pane drag, peek capsule,
claim prompt, glass, companion view/sprite/speak/captions, rail stage,
column/planet order). No agent value.

## Machine block

Read by `doc_inventory_matches_the_tables` in `orbitty_mcp.rs`. One line per
family: a tag (`mcp` = listed, `off` = tier C) then the verb names. Edit this
block and the tables together; the test fails on any difference, and it also
checks that `mcp` here equals `TOOLS` + `PARITY_TOOLS` and `off` here equals
`OFF_FOR_AGENTS` in the adapter and `AGENT_DENY_VERBS` in `control.rs`.

<!-- parity-verbs:begin -->
mcp app.status app.accessibility_status
mcp windows.list windows.focus windows.minimize windows.restore windows.close
mcp companion.open companion.send companion.archive_tail companion.resets companion.roll companion.recall companion.tags_propose companion.tags_accept companion.tags_unpin companion.rule_list companion.rule_set companion.rule_rm companion.rule_propose companion.rule_accept companion.get companion.links companion.wake companion.zoom companion.agents companion.set_agent companion.harnesses companion.set_backend companion.route companion.play brain.read brain.season_set brain.vip_upsert brain.vip_touch brain.vip_rm brain.promise_add brain.promise_done
mcp kanban.open kanban.add kanban.move kanban.notes kanban.note_append kanban.link kanban.link_dep kanban.unlink_dep kanban.open_link kanban.assign
mcp stars.open stars.checkin.get stars.checkin.set stars.log.get stars.log.set stars.log.save stars.journal.list stars.journal.read stars.journal.append stars.reflect.templates stars.reflect.write stars.tracker.list stars.tracker.inc stars.tracker.dec stars.tracker.set stars.timer.start stars.timer.stop stars.timer.status stars.cloud.words
mcp packs.list
mcp sleeper.wake
mcp state.get
mcp needed.open
mcp log.append
mcp project.add project.rename
mcp claim.front claim.to claim.change claim.undo claim.unclaim
mcp action.list action.add action.run action.rm
mcp agent.list agent.add agent.rm agent.pin agent.pickup
mcp settings.plans_dir settings.runner
mcp go.status go.start go.run_status go.run_result go.runner_get
mcp plans.migrate
mcp shift.status shift.tick shift.on shift.off
mcp route.table route.classify route.run
mcp history.list history.checkpoint history.drift history.rewind history.repair history.keep
mcp events.since
mcp flags.list flags.set
mcp wake.list wake.inbox wake.status wake.resume wake.subscribe wake.unsubscribe wake.ack wake.emit wake.alarm
mcp herdr.jump seat.led
mcp seat.outcomes herdr.status herdr.peek gate.status rail.state relay.status
mcp companion.now needed.answer kanban.assign_window task.undo project.set_root companion.mode
mcp companion.note companion.thin companion.free_mode companion.hack
mcp kanban.nest kanban.unnest kanban.title kanban.planet kanban.due
mcp kanban.tag kanban.subtask kanban.rating needed.later needed.skip
mcp kanban.order
mcp links.approvals yard.status soul.get
off flags.auto gate.inject go.runner_set go.seal
off plans.migrate_apply project.rm relay.off relay.on
off relay.replica settings.plans_dir_set settings.runner_set verify.close
off hold.resume hold.send thread.pull
<!-- parity-verbs:end -->

`orbittyctl connect` is a local subcommand (like `ledger`, `net`, and `memory`): it wires Path B zero-JSON `orbitty-mcp` into host agent apps and does not add a socket verb, so the counts above stay as they are.

## Checks

```
cd src-tauri && cargo test --lib                     # the socket half, flags, the deny list
cd src-tauri && cargo test --bin orbitty-mcp          # the adapter tables, the doc drift test
orbittyctl flags list                                 # mcp_parity off, source default
orbittyctl flags set mcp_parity on && <restart the MCP client>
orbittyctl flags set mcp_parity off
```
