#!/bin/zsh
# GO-ORBITTY-GOOSE-SEAT-BACKUP: the seat writer keeps ONE backup
# (config.yaml.bak-orbitty), not a new timestamped file per run.
# Temp dirs under TMPDIR only. ~/.config/goose is never read or written:
# both HOME and GOOSE_CONFIG point inside the temp dir for every case.
# Exit 0 when every case passes.
set -euo pipefail
umask 022

here=${0:A:h}
writer=$here/write-goose-orbitty-seat.sh

if [[ ! -f $writer ]]; then
  print -r -- "FAIL writer-missing $writer"
  exit 1
fi

# The writer needs a python3 with pyyaml. Pick one that imports yaml and put it
# on PATH as plain `python3`, so the test does not depend on the caller's PATH.
py=""
for cand in ${(s.:.)PATH}; do
  if [[ -x $cand/python3 ]] && "$cand/python3" -c 'import yaml' >/dev/null 2>&1; then
    py=$cand/python3
    break
  fi
done
if [[ -z $py ]]; then
  for cand in /opt/homebrew/bin/python3.14 /opt/homebrew/bin/python3 /usr/local/bin/python3; do
    if [[ -x $cand ]] && "$cand" -c 'import yaml' >/dev/null 2>&1; then
      py=$cand
      break
    fi
  done
fi
if [[ -z $py ]]; then
  print -r -- "FAIL setup: no python3 that can import yaml (writer needs pyyaml)"
  exit 1
fi

typeset -a temps
cleanup() {
  if (( ${#temps} )) ; then
    rm -rf -- "${temps[@]}"
  fi
}
trap cleanup EXIT

mk() {
  local base=${TMPDIR:-/tmp}
  local d
  d=$(mktemp -d "$base/orbitty-seat-backup.XXXXXX")
  temps+=("$d")
  REPLY=$d
}

fail=0
pass() { print -r -- "PASS $1"; }
bad() { print -r -- "FAIL $1"; fail=1; }

# Count files whose name is the target path plus a .bak-orbitty* suffix.
# Prints "<count> <names...>".
backups() {
  local dir=$1
  local -a found
  found=( "$dir"/config.yaml.bak-orbitty*(N:t) )
  print -r -- "${#found} ${found[*]}"
}

# Run the writer with HOME and GOOSE_CONFIG inside $1. Never the real config.
run_writer() {
  local home=$1
  local cfg=${2-}
  local shim=$home/shim
  mkdir -p "$shim"
  ln -sf "$py" "$shim/python3"
  if [[ -n $cfg ]]; then
    HOME=$home GOOSE_CONFIG=$cfg PATH="$shim:$PATH" zsh "$writer"
  else
    HOME=$home PATH="$shim:$PATH" zsh "$writer"
  fi
}

base_cfg=$(cat <<'EOF'
# goose config, hand written
extensions:
  developer:
    enabled: true
    type: builtin
    name: developer
    timeout: 300
EOF
)

# --- static: no per-run timestamp in the backup name ---
if grep -q 'bak-orbitty-\${STAMP}' "$writer" || grep -q 'STAMP=' "$writer"; then
  bad "no-timestamp-stamp-in-writer"
else
  pass "no-timestamp-stamp-in-writer"
fi
if grep -q 'BACKUP="\${TARGET}\.bak-orbitty"' "$writer"; then
  pass "writer-uses-one-backup-name"
else
  bad "writer-uses-one-backup-name"
fi

# --- 1. two runs against a temp config leave one backup, not two ---
mk
home=$REPLY
cfg=$home/config.yaml
print -r -- "$base_cfg" > "$cfg"
if run_writer "$home" "$cfg" > "$home/run1.log" 2>&1; then
  pass "run1-ok"
else
  bad "run1-ok"
  print -r -- "  log: $(<"$home/run1.log")"
fi
cp "$cfg" "$home/after-run1.yaml"
# Separate the runs by a whole second, so a timestamp-named backup from run 1
# cannot be mistaken for run 2's file sharing the same second.
sleep 1
if run_writer "$home" "$cfg" > "$home/run2.log" 2>&1; then
  pass "run2-ok"
else
  bad "run2-ok"
  print -r -- "  log: $(<"$home/run2.log")"
fi

got=$(backups "$home")
count=${got%% *}
names=${got#* }
if [[ $count == 1 ]]; then
  pass "two-runs-one-backup (count=$count)"
else
  bad "two-runs-one-backup (count=$count names=${names:-none})"
fi
if [[ " $names " == *" config.yaml.bak-orbitty "* ]]; then
  pass "backup-has-stable-name"
else
  bad "backup-has-stable-name (names=${names:-none})"
fi
tshit=0
for n in ${=names}; do
  if [[ $n == config.yaml.bak-orbitty-<->* ]]; then
    tshit=1
  fi
done
if (( tshit )); then
  bad "no-timestamped-backup-name (names=${names:-none})"
else
  pass "no-timestamped-backup-name"
fi
# The one backup is the state before the most recent run, not the first ever run.
if cmp -s "$home/config.yaml.bak-orbitty" "$home/after-run1.yaml"; then
  pass "backup-is-pre-last-run-state"
else
  bad "backup-is-pre-last-run-state"
fi
# The merge itself still landed.
if grep -q '^  orbitty:$' "$cfg" && grep -q 'name: orbitty' "$cfg"; then
  pass "merge-landed-orbitty-block"
else
  bad "merge-landed-orbitty-block"
fi
if grep -q 'orbitty seat: already present (no rewrite)' "$home/run2.log"; then
  pass "run2-no-rewrite"
else
  bad "run2-no-rewrite"
fi
# Hand-written comment in the original config survives a rewrite run.
mk
home=$REPLY
cfg=$home/config.yaml
print -r -- "$base_cfg" > "$cfg"
run_writer "$home" "$cfg" > /dev/null 2>&1 || true
if grep -q '^# goose config, hand written$' "$cfg"; then
  pass "comments-preserved"
else
  bad "comments-preserved"
fi

# --- 2. a failed merge still restores that one backup ---
mk
home=$REPLY
cfg=$home/config.yaml
# Unclosed flow sequence: yaml.safe_load raises, so the writer must restore.
broken='extensions:
  orbitty: [unclosed
'
print -r -- "$broken" > "$cfg"
if [[ -f "$cfg" ]]; then cp "$cfg" "$home/before.yaml"; fi
set +e
run_writer "$home" "$cfg" > "$home/fail.log" 2>&1
rc=$?
set -e
if [[ $rc != 0 ]]; then
  pass "failed-merge-exits-nonzero (rc=$rc)"
else
  bad "failed-merge-exits-nonzero (rc=$rc)"
fi
if cmp -s "$cfg" "$home/before.yaml"; then
  pass "failed-merge-restored-target"
else
  bad "failed-merge-restored-target"
fi
if grep -q 'restored' "$home/fail.log"; then
  pass "failed-merge-says-restored"
else
  bad "failed-merge-says-restored (log=$(<"$home/fail.log"))"
fi
got=$(backups "$home")
count=${got%% *}
if [[ $count == 1 ]]; then
  pass "failed-merge-one-backup (count=$count)"
else
  bad "failed-merge-one-backup (count=$count names=${got#* })"
fi
if cmp -s "$home/config.yaml.bak-orbitty" "$home/before.yaml"; then
  pass "failed-merge-backup-is-pre-run-state"
else
  bad "failed-merge-backup-is-pre-run-state"
fi

# --- 3. a stale orbitty block is updated, and the one backup holds the old text ---
mk
home=$REPLY
cfg=$home/config.yaml
stale=$(cat <<'EOF'
extensions:
  orbitty:
    enabled: true
    name: orbitty
    cmd: /old/bin/orbitty-mcp
  developer:
    enabled: true
    type: builtin
EOF
)
print -r -- "$stale" > "$cfg"
run_writer "$home" "$cfg" > "$home/stale.log" 2>&1 || true
if grep -q 'orbitty seat: updated' "$home/stale.log"; then
  pass "stale-block-updated"
else
  bad "stale-block-updated (log=$(<"$home/stale.log"))"
fi
if grep -q 'cmd: ' "$cfg" && ! grep -q '/old/bin/orbitty-mcp' "$cfg"; then
  pass "stale-block-new-cmd"
else
  bad "stale-block-new-cmd"
fi
got=$(backups "$home")
count=${got%% *}
if [[ $count == 1 ]]; then
  pass "stale-block-one-backup (count=$count)"
else
  bad "stale-block-one-backup (count=$count names=${got#* })"
fi
if cmp -s "$home/config.yaml.bak-orbitty" <(print -r -- "$stale"); then
  pass "stale-block-backup-is-original"
else
  bad "stale-block-backup-is-original"
fi

# --- 4. no config at all: create it, mint no backup ---
mk
home=$REPLY
cfg=$home/fresh/config.yaml
mkdir -p "$home/fresh"
if run_writer "$home" "$cfg" > "$home/fresh.log" 2>&1; then
  pass "create-ok"
else
  bad "create-ok"
fi
if [[ -f $cfg ]] && grep -q '^  orbitty:$' "$cfg"; then
  pass "create-wrote-orbitty-block"
else
  bad "create-wrote-orbitty-block"
fi
got=$(backups "$home/fresh")
count=${got%% *}
if [[ $count == 0 ]]; then
  pass "create-no-backup (count=$count)"
else
  bad "create-no-backup (count=$count names=${got#* })"
fi

# --- 5. isolation: the real Goose config was never in play ---
# HOME was a temp dir in every case, so the writer's default target could not
# resolve outside the temp tree. Prove nothing appeared there.
if [[ -e $home/.config/goose/config.yaml ]]; then
  bad "temp-home-goose-config-untouched (temp HOME grew a goose config)"
else
  pass "temp-home-goose-config-untouched"
fi
if [[ $cfg == "${TMPDIR:-/tmp}"* || $cfg == /tmp/* || $cfg == /var/folders/* ]]; then
  pass "target-stayed-in-temp"
else
  bad "target-stayed-in-temp ($cfg)"
fi

if (( fail )); then
  print -r -- "FAILED"
  exit 1
fi
print -r -- "ALL PASS"
