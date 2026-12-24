# Orbitty

A Mac app for the work that is actually on your screen. You claim a window onto a project. A small walker stands there until you are done.

This copy is for friends trying the alpha. The Alpha disk image is signed with Apple Developer ID Application and notarized by Apple, so it opens normally on macOS 15+ (Apple silicon M1 or newer) with no Gatekeeper block. The only promise is that the whole program is local files on your Mac: the app in `/Applications` or `~/Applications`, and your board in `~/Library/Application Support/space.orbitty.alpha`. A model you connect gets what you send it.

Apple silicon Macs (M1 or newer) only. If `BUILD_INFO.txt` says `architectures: x86_64 arm64`, that disk image is universal and also runs on Intel Macs.

Site: [orbitty.space](https://orbitty.space)

![Orbitty habitat with Stars at the top of the rail, planets, and walkers on one planet](https://orbitty.space/img/shot-hero.png)

macOS 15+ · Apple silicon (M1+) · 15.5 MB native app · Local-first · 0 AI required · Apache-2.0

## What Orbitty does

- **Spatial window control:** Claim app windows and browser tabs (**Tabbity**) onto project planets as little walkers — single-click a walker to focus that window or tab, double-click to stow/restore it or reopen a closed sleeper.
- **Project Kanban right on the rail:** Click a planet to open its board next to the windows it belongs to, stored as plain local files with local **History Rewind** (`Settings > History`).
- **Stars for the human:** Five-spoke daily check-in dial, Positives, **Season / North Star**, **VIP check-ins**, **Soft promises**, optional read-only **Apple Calendar**, **Journal**, and zero-guilt **Trackers** with muteable nudges.
- **A visual home and safety boundary for AI agents:** Works 100% with **0 AI**, auto-detects local **Ollama** or **LM Studio**, or pairs **Claude, Cursor, Codex, or any MCP agent** with zero hand-edited JSON via bundled `orbitty-mcp` behind **Needed** confirm cards and a macOS **Seatbelt** sandbox.
- **Make it yours:** Create custom shortcut Actions (`Settings > Actions`, where AI can only propose new ones via confirm cards) and import custom walker sprite packs from a folder, `.zip`, or image (`Settings > Packs`).

## Install

1. Download the disk image from [orbitty.space](https://orbitty.space) (or the GitHub Release), open it, and drag **Orbitty** into **Applications** (or `~/Applications` if `/Applications` asks for an admin password). Eject the disk image before launching.
2. Double-click **Orbitty** in Applications to open normally. If you are running an un-notarized local build, see `docs/TESTER_OPEN_ANYWAY.md`.
3. Grant window-focus permission when prompted: **System Settings → Privacy & Security → Accessibility** on macOS 15–16, or **Privacy & Security → Device Control and Data Access** on macOS 26/27+ (not the top-level Vision/Hearing Accessibility sidebar item), then click **Retry**. macOS shows a single scary warning mentioning email, keyboard, or screen recording for any app that uses window-focus permissions; Orbitty only reads local window titles/focus and never reads email, monitors keystrokes, or sends screen data off your Mac.

## The first ten minutes

You start with an empty board. Two opening paths:

### Path 1 — Set up using your preferred AI agent (Agent-First / BYO Commander)

1. If you already use an AI assistant (Claude Desktop, Cursor, OpenClaw, Codex, Pi, or another MCP client), open **Settings > Connected Agents** and click **Copy setup prompt** (or use the 1-paste prompt on [orbitty.space](https://orbitty.space)) and paste it into your assistant.
2. Orbitty bundles `orbitty-mcp` and `orbittyctl` inside the app — no hand-edited JSON and no secrets pasted into chat. Click **Allow** once on Orbitty's pairing card to connect your assistant as **Commander** and let it walk you through setting up your first planet together.

### Path 2 — Start right on your desktop (Manual)

1. After granting Accessibility, a large floating **grass planet** appears on your desktop with a glowing stone showing up to 3 of your open windows, plus **+ Name an empty planet** and a quiet **Tuck to edge** option.
2. Click a window chip and name the planet. Your walker appears on it and the **Comms** plot lights up (zero dummy tutorial cards).
3. Build **Comms** to wake the companion spirit (spirit form only in this alpha; hidden until Comms is built). It greets you in two short lines, mentions `⌘⇧O`, and offers **Model Setup** with a clear **Skip for now** option if you want to stay at 0 models.
4. Answer its opening question (or type what you want to move forward today) to plant your first real card in your own words. That lights up the **Stars** plot.
5. Open **STARS** (from the Stars plot or by left-clicking the Spark icon; click the pop-out icon in the corner anytime for a full window) for your five-spoke check-in, Positives, **Season / North Star**, optional read-only **Calendar**, **VIP check-ins**, **Soft promises**, optional zero-guilt **Trackers**, and **Journal**. Right-clicking Spark toggles gentle nudges on or off.

## Models

The alpha starts at **No model**. Nothing of anyone else's setup is in this copy.

**Set up a model** looks for Ollama or LM Studio on your Mac. If neither is running, it links the Ollama download. Any local, API-key, or signed-in model works once you attach it.

Keys and seat credentials stay in your Mac's Keychain under names that start with `space.orbitty.alpha.` (seat tokens are stored hash-only on disk). They are not written into the app folder. Never paste keys into chat. If you do, make a new one: the app will not send that message on, and it will tell you to roll the key.

## Agents & Safety

**Settings > Actions** lets you create, edit, or delete your own shortcut actions. An AI or companion may only propose a new Action as a confirm card for you to approve (never silently add or run arbitrary shell commands). There is strictly one **Commander** seat; Crew, **Needed** confirm cards, and a macOS **Seatbelt** sandbox keep the rest gated until you say yes.

<details>
<summary>Technical details: Commander vs. Crew, Seatbelt sandbox, and Keychain boundaries</summary>

There is strictly one **Commander** seat. Crew seats can read, edit board cards, and open Needed cards. Shell actions, rule writes, and deletes stay gated behind Needed confirm cards unless you enable **Higher Access** in **Settings > Connected Agents**. Orbitty-launched Crew harnesses run inside a macOS **Seatbelt** sandbox scoped to the planet's Workspace folder (refusing blank, home, or drive-root workspaces). Keys and seat credentials stay in Keychain (`space.orbitty.alpha.` / `space.orbitty.seat.`, seat tokens stored hash-only on disk), with chat key-paste blocking and private-app / window-title redaction in **Settings**.

</details>

## What stays on this Mac

The whole program is local files on your Mac.

- App: `/Applications/Orbitty.app`
- Board and other app files: `~/Library/Application Support/space.orbitty.alpha`

A model you connect gets what you send it. That is the model's own path, not a promise about this app.

<details>
<summary>Power-user local features: History Rewind, Sprite Packs, and optional private Tailscale replica</summary>

- **History Rewind (`Settings > History`):** Browse local board history and rewind the board (or bring back a card) without touching live work, with undo.
- **Custom Sprite Packs (`Settings > Packs`):** Import a folder of PNG frames, a `.zip`, or a single image (`PNG/GIF/WebP/JPEG`), plus right-click walkers to assign packs.
- **Edge rail & `⌘⇧O` (`Settings > Appearance`):** Tuck the habitat to any screen edge, auto-hide on blur, and summon the spirit launcher with `⌘⇧O`.
- **Optional local signing & private Tailscale replica (`Settings > Appearance`):** Sign board log lines locally and optionally mirror proofs to your own private one-user Tailscale/SSH box (`orbitty-relay` binds loopback or Tailscale `100.64/10` only and refuses `0.0.0.0`).

</details>

## Uninstall

1. Quit Orbitty.
2. Drag Orbitty from Applications to the Trash.
3. Remove `~/Library/Application Support/space.orbitty.alpha`.
4. In Keychain Access, delete items whose name starts with `space.orbitty.alpha.` or `space.orbitty.seat.`.
5. Remove `~/.config/orbitty` if present.
6. Remove any Orbitty entry added to MCP client configs (Claude Desktop, Cursor, Goose).

## Known issues

- Accessibility / Device Control and Data Access is a separate grant for this copy (`space.orbitty.alpha`).
- The companion is spirit-only, and it stays hidden until you build the Comms outpost.
- Apple silicon Macs (M1 or newer) only, unless `BUILD_INFO.txt` says `architectures: x86_64 arm64`.

## Build from source

You do not need this to try the app. Friends can grab the notarized DMG from [orbitty.space](https://orbitty.space). The source is at <https://github.com/FloppyKit/orbitty> (Apache-2.0).

```
npm ci
npm run tauri build
```
