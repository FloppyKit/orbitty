#!/bin/zsh
# Orbitty kitchen add-ons for an already-installed Stable app.
#
# Matt's local setup, opt-in, FOSS and local-only: PATH CLIs, the relay
# LaunchAgent, the mouth sidecar, and the Goose seat. Not part of the
# product install. Nothing under a home buzz directory.
#
# No flags: print usage and write nothing.
# Copies binaries from ~/Applications/Orbitty.app as-is (already signed).
# Re-signing would make warn_stale_path_ctl's cmp always differ.
set -euo pipefail

cd "$(dirname "$0")/.."
source "$PWD/scripts/install_lib.sh"

usage() {
  cat <<'EOF'
usage: scripts/install-kitchen.sh [--cli] [--relay] [--mouth] [--goose] [--all] [--dry-run] [--help]

  --cli      copy orbittyctl, orbitty-mcp, and orbitty-relay into ~/.local/bin
  --relay    relay LaunchAgent (implies --cli)
  --mouth    retired (1-wire HTTP; sidecar is gone)
  --goose    Goose orbitty seat (implies --cli)
  --all      all of the above
  --dry-run  print the plan and write nothing
  --help     this text

No flags: print this usage and write nothing.
EOF
}

if [[ $# -eq 0 ]]; then
  usage
  exit 0
fi

do_cli=0
do_relay=0
do_mouth=0
do_goose=0
dry=0
help=0

while [[ $# -gt 0 ]]; do
  case $1 in
    --cli) do_cli=1 ;;
    --relay) do_relay=1; do_cli=1 ;;
    --mouth) do_mouth=1 ;;
    --goose) do_goose=1; do_cli=1 ;;
    --all) do_cli=1; do_relay=1; do_mouth=1; do_goose=1 ;;
    --dry-run) dry=1 ;;
    --help|-h) help=1 ;;
    *)
      echo "unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

if [[ $help == 1 ]]; then
  usage
  exit 0
fi

APP="$HOME/Applications/Orbitty.app"
MACOS="$APP/Contents/MacOS"
CTL_DIR="$HOME/.local/bin"

if [[ $dry == 1 ]]; then
  echo "dry-run: write nothing"
  if [[ $do_cli == 1 ]]; then
    echo "dry-run: --cli copy orbittyctl, orbitty-mcp, orbitty-relay from $APP into ~/.local/bin"
  fi
  if [[ $do_relay == 1 ]]; then
    echo "dry-run: --relay LaunchAgent space.orbitty.relay"
  fi
  if [[ $do_mouth == 1 ]]; then
    echo "dry-run: --mouth retired"
  fi
  if [[ $do_goose == 1 ]]; then
    echo "dry-run: --goose seat"
  fi
  exit 0
fi

if [[ ! -d $APP ]]; then
  echo "error: installed app not found at $APP" >&2
  exit 1
fi

if [[ $do_cli == 1 ]]; then
  b=""
  for b in orbittyctl orbitty-mcp orbitty-relay; do
    if [[ ! -x $MACOS/$b ]]; then
      echo "error: expected executable $MACOS/$b" >&2
      exit 1
    fi
  done
  mkdir -p -- "$CTL_DIR"
  for b in orbittyctl orbitty-mcp orbitty-relay; do
    cp -p -- "$MACOS/$b" "$CTL_DIR/$b"
  done
  echo "==> Installed orbittyctl, orbitty-mcp, orbitty-relay to $CTL_DIR"
fi

if [[ $do_relay == 1 ]]; then
  RELAY_PLIST="$HOME/Library/LaunchAgents/space.orbitty.relay.plist"
  RELAY_LOG="$HOME/Library/Application Support/space.orbitty.mac/relay"
  mkdir -p "$RELAY_LOG"
  cat > "$RELAY_PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>space.orbitty.relay</string>
  <key>ProgramArguments</key>
  <array>
    <string>$CTL_DIR/orbitty-relay</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>$RELAY_LOG/relay.log</string>
  <key>StandardErrorPath</key>
  <string>$RELAY_LOG/relay.err</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>HOME</key>
    <string>$HOME</string>
    <key>PATH</key>
    <string>$CTL_DIR:/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin</string>
  </dict>
</dict>
</plist>
PLIST
  UID_NUM="$(id -u)"
  launchctl bootout "gui/${UID_NUM}/space.orbitty.relay" >/dev/null 2>&1 || true
  if ! launchctl bootstrap "gui/${UID_NUM}" "$RELAY_PLIST"; then
    echo "WARNING: launchctl bootstrap space.orbitty.relay failed — binary is installed" >&2
  fi
fi

if [[ $do_mouth == 1 ]]; then
  echo "--mouth is retired: companion chat is 1-wire HTTP (Ollama / LM Studio / OpenRouter)."
fi

if [[ $do_goose == 1 ]]; then
  echo "==> Writing Goose orbitty seat (idempotent merge)"
  "$PWD/scripts/write-goose-orbitty-seat.sh" || echo "WARNING: Goose seat write failed — MCP binary is still installed" >&2
fi
