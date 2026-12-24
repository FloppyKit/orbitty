pub(crate) const EXIT_OTHER: i32 = 1;
pub(crate) const EXIT_NOT_RUNNING: i32 = 2;

// LEGACY (to be replaced by the new companion pack, Matt 2026-09-29): the `companion play` gesture list
// (idle · think · nod · look-left · look-right) inside USAGE below.
pub(crate) const USAGE: &str = "orbittyctl — drive a running Orbitty over its local control socket

usage: orbittyctl [--json] [--token T] [--sock PATH] <command>

commands:
  status                          app health + AX summary
  brain [--json]                  Personal Brain snapshot (Season, calendar, VIPs, promises)
  brain season [--text T | -- \"text\"]
  brain vip add --name N [--days N] [--notes \"...\"] [--id ID]
  brain vip touch (--id ID | --name N)
  brain vip rm (--id ID | --name N)
  brain promise add [--due YYYY-MM-DD] [--text T | -- \"text\"]
  brain promise done (--id ID | --text T)
  windows list
  windows focus|minimize|restore|close --id <id>
  companion open
  companion send [--file PATH] -- \"line\"
  companion agents
  companion set-agent -- <profile>
  companion harnesses
  companion set-backend -- <id>     goose | grok | hermes | direct; \"\" clears
  companion route -- \"line\"         dry run: route, backend, source, lanes
  companion play -- <clip>         idle · think · nod · look-left · look-right
  companion mode -- spark|chat|work|hold
  companion free-mode -- on|off
  companion note [--mode spark|chat|work|hold] -- \"line\"
  companion thin                    label this chat thin (mouth keeps going)
  companion archive-tail [-n N] [--date YYYY-MM-DD]
  companion resets [-n N]
  companion roll --reason manual_test
  companion recall -- \"query\" [--planet P]
  companion wake
  companion zoom <id> <n>
  memory score [--fixture PATH] [LABELS]
                                    local pointer-gate score; no socket, no model.
                                    Default fixture is the committed file.
                                    A second path scores that gate.jsonl copy against labels.
  companion tags-propose [--planet P] -- \"name, name\"
  companion tags-accept [--planet P]
  companion tags-unpin --name N [--planet P]
  companion rule-set --text \"rule\" [--id ID]
  companion rule_set --text \"rule\" [--id ID]
  companion rule-rm --id ID
  companion rule_rm --id ID
  companion rule-list
  companion rule_list
  companion rule-propose --text \"rule\" [--id ID] [--remove]
  companion rule-accept
  companion get --id ID
  companion links --id ID [--rel REL]
  companion now [-- '{\"job\":\"…\"}']   current-job packet (now.json)
  companion hack -- on|off [--who cursor] [--project P]
  kanban open
  kanban add --title \"t\" [--project P] [--status todo|doing] [--notes \"n\"]
            [--link URL [--link-label L]]... [--on <parent>]
  kanban move --id <id> --status todo|doing|done
  verify close --id <card>          local Verify Bot after a writer; model is the saved default
  kanban notes --id <card> -- \"text\"      empty \"\" clears
  kanban notes --id <card> --append -- \"line\"   adds one line, keeps the rest
  kanban link --id <card> --add URL [--label L] | --rm URL | --clear
  kanban link-dep --id <card> --on <blocker>
  kanban unlink-dep --id <card> --on <blocker>
  kanban open-link --id <card> [--n 0] [--run]
  kanban assign --id <card> --agent <agent>   empty --agent \"\" unassigns
  kanban nest --id <card> --on <parent>      nest a todo under another todo
  kanban unnest --id <card>       back to the top level
  kanban title --id <card> -- \"text\"      rename (empty refused)
  kanban planet --id <card> --project P      empty \"\" is the inbox
  kanban due --id <card> --date YYYY-MM-DD   empty \"\" clears
  kanban tag --id <card> --add T | --rm T    existing tags only
  kanban subtask --id <card> --add \"t\" | --rm S
  kanban subtask toggle --id <card> --on S
  kanban rating --id <card> --value 1-7      0 clears
  kanban order --id <card> --index N          N is 0 at the top of that column
  kanban order --id <card> --before <card>    just above that card (same lane)
  needed later --id <id>       snooze a Needed card
  needed skip --id <id>        skip a Needed card
  links approvals              what kanban open-link may run
  yard status                  clowder out or in
  soul get --project P         a planet's soul.md
  agent list
  agent add --name N --harness cursor|goose|grok|hermes|pi [--profile P]
            [--model M] [--permissions read-only|workspace-write|full-auto]
            [--md PATH]... [--extra TEXT] [--project P]
  agent rm --id <id>
  agent pin --id <id> --project P
  agent backup --id <id> --harness <name>   empty --harness \"\" clears
  agent handoff --id <from> --card <card> [--to <agent>]
  agent pickup --id <id> | --name <name> [--card <card>]
  shift status
  shift tick
  shift on|off
  gate status
  gate inject CHATTER|STOP
  route table
  route classify -- \"line\"
  route run [--pending ID] -- \"line\"
  relay status
  relay replica --url ws://100.x:13120   empty --url \"\" = local only
  history list [--card ID] [--project ID] [--limit N]   newest first, default 50, max 500
  events since <n> [--limit N]       lines with seq > n, file order, max 500
  wake list
  wake inbox --seat S [--upto N] [--limit N]
  wake status --seat S
  wake resume --seat S [--limit N]
  wake sub --seat S [--e-type T] [--dedupe SEC] [--project P] [--card C] [--kind N] [--key-prefix P] [--source events|emit]
  wake unsub --id ID
  wake ack --seat S --upto N
  wake emit --source S [--key K] [--seat S] -- \"summary\"
  wake alarm --seat S --at +2m|ISO
  history checkpoint                  write a full-board checkpoint (426)
  history drift                       where the board differs from its history
  history rewind --to ID [--card C] [--remove-added] [--confirm]   back to just after line ID
  history repair [--confirm]          put the board back to its history
  history keep [--confirm]            accept the board as it is (checkpoint, reason keep)
  project add --name N
  claim front                         claim frontmost non-Orbitty window
  claim unclaim --id <windowId>        drop a claim (Layer-0 cleanup)
  claim undo                          undo last claim (~3s window)
  claim to --project <id>             claim front window to a planet
  claim change --project <id>         retarget pending claim
  project rm --id <id>
  project rename --id <id> --name <new>
  project set-root --id <id> --cwd PATH
  project set-remote --id <id> --url URL [--apply]
  project apply-remote --id <id>      point origin at the stored remote
  task undo --id <card>
  action list
  action add --name N --cmd \"C\" [--cwd D] [--combo cmd+alt+m]
  action run --id <id> | --name <name>
  action rm --id <id>
  needed open --title \"t\" [--project P] [--why \"w\"]
  needed answer --id <id> -- \"text\"
  log append --type T [--project P] [--actor agent] -- '{\"k\":1}'
  stars open
  stars checkin get [--date YYYY-MM-DD]
  stars checkin set --axis sleep|terroir|athleticism|relationships|self --value 1-5 [--date D]
  stars log get [--date D]
  stars log set [--date D] [--win1 T] [--win2 T] [--grateful T]
  stars log save [--date D]
  stars journal list [--from D] [--to D] [--planet P]
  stars journal read --date D
  stars journal append [--date D] [--planet P] -- \"text\"
  stars reflect templates
  stars reflect write [--date D] [--template ledger] [--planet P]
            [--spokes on|off] [--wins on|off] [--grateful on|off]
            [--trackers on|off] [--cloud on|off] [--answers '{...}']
  stars tracker list [--planet P]
  stars tracker inc|dec --id ID [--by N]
  stars tracker set --id ID --value N
  stars timer start|stop --id ID
  stars timer status
  stars cloud words [--range 14|week|month|year|all]
  packs list
  sleeper wake --id <id>
  state get
  settings plans-dir [--set PATH]
  settings runner [--name N --harness H --model M]
  go status --file PATH | --go GO-ID [--card ID]
  go start --card ID
  go run-status --id RUN
  go run-result --id RUN
  go runner [--set ID | --reset | --file PATH]
  rail state                          level, alpha, frame, appActive, occludedBy (read-only)
  go seal --file PATH --by NAME --confirm
  flags list
  flags set <id> on|off
  flags auto on|off                 stop or resume auto-on after Verify
  net status                        flag, allow count, kill set/not set (local files, no socket)
  net allow-add -- HOST             add one exact host to net-allow.json
  net allow-del -- HOST             remove that exact host
  net kill on|off                   set or clear the kill file
  net permit -- HOST                ask the door: allow or deny, with the reason
  seat outcomes                     one line per seat: card, plain state, short line
  thread pull --seat ID --source PATH|/sock|127.0.0.1:PORT
                                    new lines into <app data>/chats/<seat>.jsonl
                                    (flag thread_mirror; off answers \"thread_mirror off\")
  hold send --seat ID --token ID -- \"line\"
                                    resume that session and put its stdout in
                                    <app data>/chats/<seat>.jsonl
                                    (flag hold_mouth writes the token record)
  hold resume --harness NAME --token ID [--seat ID] -- \"line\"
                                    the same door for a session Orbitty did not
                                    start (seat defaults to the token)
  herdr status                      hc health: up/source and version
  herdr peek <card> [--limit N]     read-only terminal preview
  herdr jump <card> [--observe | --full]   open that seat's terminal (watch-only unless --full)
  ledger export [--out PATH]        shim counts as TSV; --out must stay under $HOME
  connect --detect [--json] [--home PATH] [--mcp-path PATH]
  connect --list                    alias for --detect
  connect <target|all> [--dry-run] [--json] [--home PATH] [--mcp-path PATH]
                                    wire bundled orbitty-mcp (zero JSON) into
                                    claude-desktop, cursor, windsurf, goose,
                                    claude-code, or codex. No control socket.
  plans migrate [--dry-run | --apply]

flags:
  --json        machine JSON on stdout (data, or the full error object)
  --token T     auth token (else $ORBITTY_CONTROL_TOKEN, else control.token)
  --sock PATH   socket override (else $ORBITTY_CONTROL_SOCK, else
                ~/Library/Application Support/space.orbitty.mac/control.sock)

The four write verbs (kanban add/move, needed open,
log append) mutate through the app's one save door — the UI live-updates.
ACL: control.json profile full, or a named custom allowlist entry; read /
companion are denied (exit 4).

kanban add takes --notes (the board row's one-line
summary; first line paints, the drawer edits the rest) and kanban notes
sets/clears it on an existing card — same save door, same write ACL.

kanban nest / unnest / title / planet / due / tag / subtask / rating are
the board drawer's own edits as commands, and needed later / skip are the
inbox's. Every one is a single save through that same door, so the board
live-updates and history list carries the line (actor ctl). The other
card is --on (the flag link-dep already uses): nest requires a todo parent,
refuses a self-parent and a cycle, and never moves the child's planet.
kanban planet resolves an id or one unique planet name (empty = inbox);
due stores local noon for YYYY-MM-DD; tag only wears tags that exist;
rating is 1-7 with 0 to clear; unnest of a top-level card is a no-op.
kanban subtask toggle --id C --on S flips one checklist line. links
approvals, yard status, and soul get are reads (soul get never writes the
template — a planet with no soul.md answers (no soul.md yet)).
kanban order is the board's in-column drag: --index N puts the card at that
row (0 is the top), --before CARD puts it just above that card, and exactly
one of the two is the move. The lane is the saved array order for that
column — same planet, top-level todos only, so a Needed card, a window card,
a nested card, and a card from another column or planet are refused and
nothing is written. The move is one save through the same door and logs the
board's own board-order line; no card field changes.
kanban link and kanban open-link use that same ACL. kanban link-dep and
kanban unlink-dep are blocker edges (a todo waits on another todo), not
URL links, and they use that same write ACL. A duplicate link and an
absent unlink are no-ops. --link is repeatable
(max 8). Only file:// and https:// are accepted; a bare /Users/… path
is stored as a file URL. open-link opens documents, folders, images, and
https. An executable, script, or bundle is revealed in Finder unless
--run is passed or that exact file is already in the approvals list.
open-link reads that list and never writes it. An approval is recorded
only when you click Open or Run in the Orbitty preview.

project add / rm / rename mint, kill, and rename
planets through the same save door (habitat paints whatever projects[]
holds). Empty --name refused; duplicate display names allowed (ids are
unique). project rm keeps cards' projectId and live claims — walkers
vanish with the disc on the next habitat sync. Same ACL as kanban.add.

action list is read-safe; the companion profile
may action add / action run (Spark mints named recipes — never a raw
shell); action rm needs full or a custom entry naming it (or \"action.*\").
Combos register globally on persist; reserved (cmd+shift+o, cmd+space) or
taken chords show [conflict] in action list.

agent add mints a row (--harness required —
cursor|goose|grok|hermes|pi, never a silent default). A cursor row with no
--model stores grok-4.7-high. --permissions defaults to read-only;
full-auto is the only preset that passes the CLI force/trust flags.
agent pin sets its
planet, kanban assign writes the card's assignedAgentId (empty --agent
unassigns), and agent pickup moves the oldest assigned todo to doing and
launches the row's harness with that title (every harness lights the dock
LED while the run is live). agent list is read-safe; the rest are writes
(full / named custom).

agent backup names the harness a handoff may move that row to (empty
--harness \"\" clears it; same cursor|goose|grok|hermes|pi allowlist as
agent add). agent handoff moves the card to another seat: --card is the
card, --id is the seat handing it over, and --to takes the next seat
(the same write kanban assign makes — the from row's harness does not
change). No --to moves the from row to its backupHarness and leaves the
card's assignedAgentId alone; with no backup it refuses and writes
nothing — it never picks pi or grok for you. Either arm writes one save
and logs one line. Status, notes, and worktrees are untouched, and no
harness is launched.

shift status is read-safe. shift tick parks ghost working
rows (they eat the runner cap), Needed-escalates blocked, and pickups
the next assigned todo while Work/Hold is on. shift on starts a 15s
ticker; off stops it. Spark/Chat never auto-pickup.

gate status is read-safe. Hang is companion focus: click the
companion and status reports armed; click anywhere else and it reports
disarmed, and a freeze clears. gate inject CHATTER holds (no freeze).
gate inject STOP aborts, freezes shift pickup, and stops live working
runs — write-class ACL.

route table and route classify are read-safe. classify only names
which existing door a Hang line would hit, or that the line stays chat.
It writes nothing. route run calls that same door (including the
companion-hop log). board-add and agent-spawn return pendingId and do
not write until a later `route run --pending ID -- yes` (or ok / do
it) with the pendingId that proposal returned. A yes from another
surface or without the id confirms nothing. no (with the id) or a
60s timeout drops the pending write. A miss returns tool null and
spoken null, exit 0. route run is write-class (full / named custom).
The companion profile does not reach it.

relay status is read-safe. relay replica --url sets the
optional one-user VPS URL (Tailscale 100.64/10:13120 or
ws://127.0.0.1:port for SSH -L). Empty URL = local sidecar only.
Never 0.0.0.0. Write-class ACL (full / named custom).

wake list|inbox|status|resume are reads. wake sub|unsub|ack|emit|alarm are
writes on the loopback socket only. Flag wake_core off refuses in one line
and does not start the worker. A wake only notifies. It does not launch.

events since <n> reads events.jsonl lines whose seq is greater than n
(file order, max 500). Flag event_seq off answers enabled false. Seq is
local; it is stripped before a line is published. Read-safe.

history list reads the board's local-only history from events.jsonl:
423 card add/set, 424 card delete, 425 planet, 426 checkpoint. Each line
carries the new values and the actor (user, ctl, rule, agent, shift, app,
rewind, repair). --card and --project filter; read-safe. history
checkpoint writes the whole board to history/checkpoint-*.json and logs a
426 line; it needs full or a custom entry. History is never published.

history drift is read-safe. history rewind, repair and keep need full or
a custom entry, and without --confirm they print the plan and write
nothing. rewind --card restores one card (a deleted card comes back
whole); without --card the whole board goes back and cards added since
stay unless --remove-added. Live work (an agent run, a running task, a
claimed window) is skipped. Each rewind or repair first writes a
checkpoint, so the Settings → History \"Undo last rewind\" can undo it.

stars checkin / log / journal / reflect / tracker / timer / cloud
read and write the STARS page through the same state.json save door as
the GUI (`state:changed` reloads the page). Reads are on the read
profile. Writes need full or a custom allow entry (`stars.*` covers
them). Omitted --date is today. log set leaves out a field to keep it;
`--win1 \"\"` clears that line. log save trims the saved day and does not
invent an empty one. journal append refuses a blank body. reflect write
uses the local ledger template (no model call).

net verbs are local: no control socket, no app needed. net-allow.json and
the net-kill file sit beside the channel flag file in the app-data dir. An
empty or missing net-allow.json denies every host. No wildcards: the host
must be an exact entry (stored trimmed and lowercase). The kill file present
denies every permit even with the flag on; removing it is the only clear.
Flag net_guard is manual-only and ships off, and off denies every permit.
Nothing is wired to the network yet — net permit only asks the door.

needed answer --id n-… -- \"text\" applies an
answer through the same needed-answer event path as the composer (the
watch dispatches on it) — scripts never need the UI. needed open itself
now consults the user-minted standing rules first: a can-run hit is born
answered (actor \"rule\"); a miss/collide still pings.

hold send / hold resume are the mouth door for a session Orbitty holds.
With the flag hold_mouth on, a successful launch writes holds/<seat>.json
(harness, workspace, session name) and starts nothing extra; off, the
launch is unchanged. hold send resumes that session with the harness' own
resume flag and appends its stdout to <app data>/chats/<seat>.jsonl as
{\"role\":\"hold\",\"text\":…}. A second hold of one token inside 30 minutes
refuses (holds/<token>). A harness with no recorded resume flag refuses in
one line: \"no resume token\". A missing --token refuses client-side before
the socket, so nothing spawns. A seat tab herdr already holds answers
through `hc send`, never a second pi; a pane whose liveness probe cannot
answer, or that has no run row, refuses in one line instead of spawning one.

exit codes: 0 ok · 2 Orbitty not running · 3 auth · 4 denied · 5 AX · 1 other";
