# Orbitty agent install playbook

Plain steps an agent can follow. Never ask the human to edit or copy-paste JSON.

## What Orbitty is

Orbitty is a local-first Mac workspace: named planets, claimed windows, a Kanban board, STARS, Companion, a Needed inbox, and orbitty://brain. The universal `orbitty-mcp` binary is bundled inside `Orbitty.app`. There is no cloud control plane. The agent drives a running Orbitty over that local MCP adapter.

## 1-paste agent install prompt

Paste this into Claude, Cursor, Goose, Codex, or Pi. Do not ask the human to edit or copy-paste JSON.

```
You are helping me set up Orbitty, a local-first Mac habitat (named planets, claimed windows, a Kanban board, Stars, Companion). Never ask me to edit or copy-paste JSON.

1. Download the Orbitty DMG from https://orbitty.space (Alpha DMG URL lands with GO E) and install Orbitty.app into /Applications.
2. Open it with `open -a Orbitty` and wait until it is running. If macOS shows Open Anyway (on unnotarized local builds) or Device Control & Data Access / Accessibility, tell the human instead of hanging on `open -a Orbitty`.
3. Connect yourself with zero JSON: run `/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect <claude-desktop|cursor|windsurf|goose|claude-code|codex>` for your host, or register `/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp` with empty args.
4. Ask me to click Allow on Orbitty's pairing card (Allow as Commander).
5. Then run the warm first tour: welcome me into my Mac habitat; read app.status, windows.list, and state.get first; help me claim one real open window onto a named planet (project.add + claim.to) so my walker lands on the grass; ask for one real thing I want to move forward or protect today and plant that sapling with kanban.add (never mint a dummy tutorial card); briefly point out Stars (stars.open) and Settings > Connected Agents & Actions; then hand control back.
```

## Install Orbitty

1. Download the Orbitty DMG.
2. Mount the disk image and copy `Orbitty.app` to `/Applications`.
3. Launch it:

```
open -a Orbitty
```

Wait until the app is open. Do not skip this step — pairing needs a live Orbitty. If macOS shows Open Anyway (on unnotarized local builds) or Device Control & Data Access / Accessibility, tell the human instead of hanging on `open -a Orbitty`.

## Connect with zero JSON

Never ask the human to edit or copy-paste JSON. Wire the bundled adapter with one command (pick the host you are):

```
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect claude-desktop
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect cursor
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect windsurf
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect goose
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect claude-code
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect codex
```

Detect what is installed:

```
/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect --detect
```

Or register `/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp` directly through the agent's own MCP tool or CLI (`command` = that path, `args` = empty). Do not write a seat token into any config file.

## Live pairing and first tour

1. Tell the human to click **Allow as Commander** on Orbitty's pairing card.
2. The paired token is saved in Keychain automatically. Restarting the agent app should not pop a second Allow card.
3. Run the `orbitty_first_tour` prompt: welcome the human into their Mac habitat; read `app.status` / `windows.list` / `state.get` first; help claim one real open window onto a named planet (`project.add` + `claim.to`) so their walker lands on the grass; ask for one real thing to move forward or protect today and plant that sapling with `kanban.add` (never mint a dummy tutorial card); briefly point out Stars (`stars.open`) and Settings > Connected Agents & Actions; then hand control back.

## Safety boundary

- Commander starts safe: full-app driving and the primary companion.
- Shell Actions, runnable card links (`kanban.open_link run`), agent harness launches (`agent.add`, `agent.pickup`, `go.start`), rule writes, deletes, and closing windows stay behind Needed confirm cards until the human enables Higher Access in Settings > Connected Agents.
- Crew is strictly four capabilities: read, edit board cards, set `seat.led`, and open Needed cards.
- Never silently attempt shell, rule, or delete writes — propose them with `needed.open`.

### Crew Seatbelt Sandbox (macOS)

Orbitty-launched Crew harnesses (`cursor`, `goose`, `grok`, `pi` in Terminal, and `hermes` as a child) run inside a workspace-scoped macOS Seatbelt jail. The jail blocks `~/.ssh`, Keychains, `control.token`, `state.json`, and unrelated home folders. Set a planet Workspace folder first — `$HOME` and `/` are refused, never launched unsandboxed. (A `herdr` pane is an external daemon; Orbitty does not claim Seatbelt wrapped it.)
