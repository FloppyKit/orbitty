# Orbitty.space — 1-paste install + first tour (drop-in for GO E)

Copy-ready website copy and a minimal HTML section for `orbitty.space`. Do not deploy from this repo. Swap `ALPHA_DMG_URL` when GO E cuts the Alpha DMG.

## Tone

Warm, unhurried, plain English. Orbitty is a Mac habitat, not a cloud dashboard. Zero JSON editing. Zero secrets in the prompt.

## Headline copy

**Orbitty is your Mac habitat.** Named planets, claimed windows, a Kanban board, Stars, and a Companion that lives on your machine.

**One paste. One Allow. Then a real first walk.** Download Orbitty, let your agent install and connect with zero JSON, click Allow on the pairing card, and take a short first tour of a window that is actually open.

## 1-paste agent install prompt

```
You are helping me set up Orbitty, a local-first Mac habitat (named planets, claimed windows, a Kanban board, Stars, Companion). Never ask me to edit or copy-paste JSON.

1. Download the Orbitty DMG from https://orbitty.space (Alpha DMG URL lands with GO E) and install Orbitty.app into /Applications.
2. Open it with `open -a Orbitty` and wait until it is running. If macOS shows Open Anyway (on unnotarized local builds) or Device Control & Data Access / Accessibility, tell the human instead of hanging on `open -a Orbitty`.
3. Connect yourself with zero JSON: run `/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect <claude-desktop|cursor|windsurf|goose|claude-code|codex>` for your host, or register `/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp` with empty args.
4. Ask me to click Allow on Orbitty's pairing card (Allow as Commander).
5. Then run the warm first tour: welcome me into my Mac habitat; read app.status, windows.list, and state.get first; help me claim one real open window onto a named planet (project.add + claim.to) so my walker lands on the grass; ask for one real thing I want to move forward or protect today and plant that sapling with kanban.add (never mint a dummy tutorial card); briefly point out Stars (stars.open) and Settings > Connected Agents & Actions; then hand control back.
```

## Warm first-tour narrative (in-app)

Welcome the human into their Mac habitat. Read `app.status`, `windows.list`, and `state.get` first. Help them claim one real open window onto a named planet (`project.add` + `claim.to`) so their walker lands on the grass. Ask for one real thing they want to move forward or protect today and plant that sapling with `kanban.add` — never mint a dummy tutorial card. Briefly point out Stars (`stars.open`) and Settings > Connected Agents & Actions, then hand control back.

## Drop-in HTML section

Dark theme variables match Orbitty (`--bg` `#14161c`, `--ink` `#f4f5f7`, `--dim` `#8a8f98`, `--edge` `#2a2e36`, `--accent` `#6ea8ff`). One Copy button. No fonts, analytics, or other network calls. Replace `href="#ALPHA_DMG_URL"` with the GO E Alpha DMG URL.

```html
<section class="orbitty-install" aria-labelledby="orbitty-install-title">
  <style>
    .orbitty-install {
      --bg: #14161c;
      --ink: #f4f5f7;
      --dim: #8a8f98;
      --edge: #2a2e36;
      --accent: #6ea8ff;
      background: var(--bg);
      color: var(--ink);
      border: 1px solid var(--edge);
      border-radius: 12px;
      padding: 1.25rem 1.5rem;
      max-width: 44rem;
      font: 15px/1.45 system-ui, sans-serif;
    }
    .orbitty-install h2 { margin: 0 0 0.4rem; font-size: 1.15rem; }
    .orbitty-install p { margin: 0 0 0.75rem; color: var(--dim); }
    .orbitty-install a { color: var(--accent); }
    .orbitty-install pre {
      margin: 0 0 0.75rem;
      padding: 0.85rem 1rem;
      background: #0f1116;
      border: 1px solid var(--edge);
      border-radius: 8px;
      color: var(--ink);
      white-space: pre-wrap;
      font: 12px/1.4 ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    .orbitty-install .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
    .orbitty-install button, .orbitty-install .dmg {
      background: #0f1116;
      color: var(--ink);
      border: 1px solid var(--edge);
      border-radius: 6px;
      padding: 6px 10px;
      cursor: pointer;
      text-decoration: none;
      font: inherit;
    }
  </style>
  <h2 id="orbitty-install-title">One paste. One Allow. A real first walk.</h2>
  <p>Download Orbitty, paste the prompt into Claude, Cursor, Goose, Codex, or Pi. Your agent installs, connects with zero JSON, and asks you to click Allow. Then it welcomes you into your Mac habitat — no dummy tutorial cards.</p>
  <pre id="orbitty-install-prompt">You are helping me set up Orbitty, a local-first Mac habitat (named planets, claimed windows, a Kanban board, Stars, Companion). Never ask me to edit or copy-paste JSON.

1. Download the Orbitty DMG from https://orbitty.space (Alpha DMG URL lands with GO E) and install Orbitty.app into /Applications.
2. Open it with `open -a Orbitty` and wait until it is running. If macOS shows Open Anyway (on unnotarized local builds) or Device Control & Data Access / Accessibility, tell the human instead of hanging on `open -a Orbitty`.
3. Connect yourself with zero JSON: run `/Applications/Orbitty.app/Contents/MacOS/orbittyctl connect &lt;claude-desktop|cursor|windsurf|goose|claude-code|codex&gt;` for your host, or register `/Applications/Orbitty.app/Contents/MacOS/orbitty-mcp` with empty args.
4. Ask me to click Allow on Orbitty's pairing card (Allow as Commander).
5. Then run the warm first tour: welcome me into my Mac habitat; read app.status, windows.list, and state.get first; help me claim one real open window onto a named planet (project.add + claim.to) so my walker lands on the grass; ask for one real thing I want to move forward or protect today and plant that sapling with kanban.add (never mint a dummy tutorial card); briefly point out Stars (stars.open) and Settings &gt; Connected Agents &amp; Actions; then hand control back.</pre>
  <div class="row">
    <button type="button" id="orbitty-copy-prompt">Copy prompt</button>
    <!-- GO E: set href to the Alpha DMG URL -->
    <a class="dmg" href="#ALPHA_DMG_URL">Download Orbitty (Alpha DMG)</a>
  </div>
  <script>
    (function () {
      var btn = document.getElementById("orbitty-copy-prompt");
      var pre = document.getElementById("orbitty-install-prompt");
      if (!btn || !pre) return;
      btn.addEventListener("click", function () {
        var text = pre.textContent || "";
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(text).then(function () { btn.textContent = "Copied"; });
        }
      });
    })();
  </script>
</section>
```
