#!/bin/zsh
# GO-ORBITTY-LOCAL-GATE: one local gate both install scripts run.
#   cargo test --lib
#   rustc warning ceilings (lib test from that run; plain release lib from cargo check)
#   npm run check vs scripts/gate_baseline.json
#   node --test qa/*.test.ts (any failure fails the gate)
#   no new /Users or .buzz literals under src-tauri/src and src
# --quick runs only the literal scan.
# --rust-warn-fixture FILE checks one saved cargo log and exits.
#   (case-insensitive: /users/, ~/.BUZZ and a bare "/Users" count too)
# The personal-marker scan covers the whole public tree for the home prefix
# (/Users/ plus the account name in ND_USER), the lab relay address in
# ND_RELAY, and the photo folder in ND_PHOTO. Those needles are built in
# pieces so this file does not hit its own scan.
# .buzz stays in the narrower src-tauri/src and src scan only.
# Exit 0 ok, 1 a check failed, 2 a tool or input is missing.
# Never installs and never uses the network. --quick and --compare-errors write nothing; the full gate's cargo test writes src-tauri/target and npm run check may write .svelte-kit.
# A stale TEMP entry is reported only when there are no new hits; it still exits 1.
# TEMP is case-sensitive and is read from the reason field only (everything after the second tab).
# A reason may contain max=N. That entry may cover at most N matching lines; more exits 1 (over cap).
set -euo pipefail

cd "$(dirname "$0")/.."
unset CARGO_TARGET_DIR

root=$PWD
allowlist="$root/scripts/gate_allowlist.txt"
baseline="$root/scripts/gate_baseline.json"

quick=0
compare=""
warn_fixture=""

# Personal-marker needles for the whole-tree scan. Each is split into two
# quoted pieces so the needle never appears as a literal in this file
# (the scan reads this file too). zsh joins adjacent quotes at parse time.
ND_USER='du''de'
ND_RELAY='100.70.'"$(print -r -- '23')"'.74'
ND_PHOTO='ma''tt-bible'

# GO-ORBITTY-CODE-HYGIENE-32c. Plain `cargo check --release --lib` and
# `cargo test --lib`. A missing "generated N warnings" line counts as 0.
# Any higher count fails.
RUST_WARN_LIB_MAX=121
RUST_WARN_LIB_TEST_MAX=38

while [[ $# -gt 0 ]]; do
  case "$1" in
    --quick)
      quick=1
      shift
      ;;
    --rust-warn-fixture)
      if [[ $# -lt 2 ]]; then
        echo "rust warn ceiling: --rust-warn-fixture needs a file" >&2
        exit 2
      fi
      warn_fixture="$2"
      shift 2
      ;;
    --compare-errors)
      if [[ $# -lt 2 ]]; then
        echo "error-count compare: --compare-errors needs a count" >&2
        exit 2
      fi
      compare="$2"
      shift 2
      ;;
    *)
      echo "gate: unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

# Literal substring. Quoted needle so *, ?, and [ in source text stay literal.
literal_contains() {
  [[ "${1#*"$2"}" != "$1" ]]
}

baseline_errors() {
  if [[ ! -f "$baseline" ]]; then
    echo "gate: missing $baseline" >&2
    exit 2
  fi
  if ! command -v python3 >/dev/null 2>&1; then
    echo "gate: missing python3" >&2
    exit 2
  fi
  local n
  if ! n=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1], encoding="utf-8"))["svelte_check_errors"])' "$baseline"); then
    echo "gate: cannot parse svelte_check_errors in $baseline" >&2
    exit 2
  fi
  if [[ ! "$n" =~ ^[0-9]+$ ]]; then
    echo "gate: bad svelte_check_errors in $baseline: $n" >&2
    exit 2
  fi
  print -r -- "$n"
}

run_compare() {
  local n="$1" base
  if [[ ! "$n" =~ ^[0-9]+$ ]]; then
    echo "error-count compare: bad count '$n'" >&2
    exit 2
  fi
  base=$(baseline_errors)
  if (( n > base )); then
    echo "error-count compare: FAIL ($n > baseline $base)"
    exit 1
  fi
  echo "error-count compare: ok ($n <= baseline $base)"
  exit 0
}

load_allowlist() {
  typeset -g -a ALLOW_PATH ALLOW_SUB ALLOW_TEMP ALLOW_USED ALLOW_LINE ALLOW_MAX ALLOW_COUNT
  ALLOW_PATH=()
  ALLOW_SUB=()
  ALLOW_TEMP=()
  ALLOW_USED=()
  ALLOW_LINE=()
  ALLOW_MAX=()
  ALLOW_COUNT=()
  if [[ ! -f "$allowlist" ]]; then
    echo "literal scan: missing $allowlist" >&2
    exit 2
  fi
  local line path substr rest max token after
  # Split on tab without collapsing an empty field (IFS would turn
  # path<TAB><TAB>reason into a non-empty substring).
  while IFS= read -r line || [[ -n "${line:-}" ]]; do
    [[ -z "${line:-}" ]] && continue
    path="${line%%$'\t'*}"
    if [[ "$line" != *$'\t'* ]]; then
      substr=""
      rest=""
    else
      after="${line#*$'\t'}"
      substr="${after%%$'\t'*}"
      if [[ "$after" == "$substr" ]]; then
        rest=""
      else
        rest="${after#*$'\t'}"
      fi
    fi
    [[ "$path" == \#* ]] && continue
    if [[ -z "${substr:-}" ]]; then
      echo "literal scan: allowlist entry missing substring: $path" >&2
      exit 2
    fi
    ALLOW_PATH+=("$path")
    ALLOW_SUB+=("$substr")
    # A reason containing TEMP marks an entry that must be removed once
    # its line is gone (a stale TEMP entry fails the scan).
    if literal_contains "${rest:-}" "TEMP"; then
      ALLOW_TEMP+=(1)
    else
      ALLOW_TEMP+=(0)
    fi
    ALLOW_USED+=(0)
    ALLOW_LINE+=("$path	$substr")
    # max=N comes from the reason only, never the substring
    # (orbittyctl/imp/usage.rs's substring contains "(max 8)").
    # No max= means uncapped (0). max=0 or a non-number exits 2.
    max=0
    if [[ "${rest:-}" =~ 'max=([^[:space:]]*)' ]]; then
      token="${match[1]}"
      if [[ ! "$token" =~ '^[0-9]+$' ]] || (( 10#$token == 0 )); then
        echo "literal scan: bad max= in allowlist entry: $path" >&2
        exit 2
      fi
      max="$token"
    fi
    ALLOW_MAX+=("$max")
    ALLOW_COUNT+=(0)
  done < "$allowlist"
}

run_literal_scan() {
  if ! command -v git >/dev/null 2>&1; then
    echo "literal scan: missing git" >&2
    exit 2
  fi
  load_allowlist
  local hits rc=0 personal prc=0
  # Personal markers, whole public tree. A personal hit is never allowlisted.
  local prefix="/Users/${ND_USER}"
  local relay="${ND_RELAY//./\\.}"
  personal=$(git --no-pager -c color.ui=never grep -n -I -i -E \
    -e "${prefix}([^a-z0-9_]|$)" \
    -e "$relay" \
    -e "${ND_PHOTO}" \
    -- .) || prc=$?
  if (( prc > 1 )); then
    echo "literal scan: git grep failed (exit $prc)" >&2
    exit 2
  fi
  # color.ui=never so allowlist substrings match source text, not ANSI codes.
  # Case-insensitive: /users/, ~/.BUZZ, and "/Users" with no trailing slash.
  # The /users match stops at a word character, so /usersettings is not a hit.
  hits=$(git --no-pager -c color.ui=never grep -n -I -i -E -e '/users([^a-z0-9_]|$)' -e '\.buzz' -- src-tauri/src src) || rc=$?
  if (( rc > 1 )); then
    echo "literal scan: git grep failed (exit $rc)" >&2
    exit 2
  fi

  local -a bad
  bad=()
  # Personal markers are reported as new hits before any allowlist look, so
  # an allowlist row can never cover one.
  if [[ -n "$personal" ]]; then
    local phit
    while IFS= read -r phit; do
      [[ -n "$phit" ]] && bad+=("$phit")
    done <<< "$personal"
  fi
  local allow_n=0
  local hit path rest content matched i

  if [[ -n "$hits" ]]; then
    while IFS= read -r hit; do
      [[ -z "$hit" ]] && continue
      path=${hit%%:*}
      rest=${hit#*:}
      content=${rest#*:}
      matched=0
      # Every matching entry counts as used (for the stale check below).
      # Substrings compare case-insensitively, like the grep.
      for ((i = 1; i <= ${#ALLOW_PATH}; i++)); do
        if [[ ${ALLOW_PATH[i]} == "$path" ]] && literal_contains "${content:l}" "${ALLOW_SUB[i]:l}"; then
          matched=1
          ALLOW_USED[i]=1
          ALLOW_COUNT[i]=$((ALLOW_COUNT[i] + 1))
        fi
      done
      if (( matched )); then
        allow_n=$((allow_n + 1))
      else
        bad+=("$hit")
      fi
    done <<< "$hits"
  fi

  local -a stale_temp stale_plain
  stale_temp=()
  stale_plain=()
  for ((i = 1; i <= ${#ALLOW_PATH}; i++)); do
    (( ALLOW_USED[i] )) && continue
    if (( ALLOW_TEMP[i] )); then
      stale_temp+=("${ALLOW_LINE[i]}")
    else
      stale_plain+=("${ALLOW_LINE[i]}")
    fi
  done
  # Other entries may be for lines another branch carries; warn only.
  if (( ${#stale_plain} > 0 )); then
    echo "literal scan: note: ${#stale_plain} allowlist entries match nothing in this tree" >&2
    local entry
    for entry in "${stale_plain[@]}"; do
      print -r -- "  unmatched: $entry" >&2
    done
  fi

  local -a over
  over=()
  for ((i = 1; i <= ${#ALLOW_PATH}; i++)); do
    if (( 10#${ALLOW_MAX[i]} > 0 && 10#${ALLOW_COUNT[i]} > 10#${ALLOW_MAX[i]} )); then
      over+=("over cap: ${ALLOW_PATH[i]}"$'\t'"${ALLOW_SUB[i]} (${ALLOW_COUNT[i]} > max=${ALLOW_MAX[i]})")
    fi
  done

  if (( ${#bad} > 0 || ${#over} > 0 )); then
    if (( ${#bad} > 0 )); then
      for hit in "${bad[@]}"; do
        print -r -- "$hit"
      done
    fi
    if (( ${#over} > 0 )); then
      local line
      for line in "${over[@]}"; do
        print -r -- "$line"
      done
    fi
    if (( ${#bad} > 0 && ${#over} > 0 )); then
      echo "literal scan: FAIL (${#bad} new, ${#over} over cap)"
      exit 1
    fi
    if (( ${#over} > 0 )); then
      echo "literal scan: FAIL (${#over} over cap)"
      exit 1
    fi
    echo "literal scan: FAIL (${#bad} new)"
    exit 1
  fi
  if (( ${#stale_temp} > 0 )); then
    for hit in "${stale_temp[@]}"; do
      print -r -- "stale TEMP entry: $hit"
    done
    echo "literal scan: FAIL (${#stale_temp} stale TEMP allowlist entries; remove them)"
    exit 1
  fi
  local caps=""
  for ((i = 1; i <= ${#ALLOW_PATH}; i++)); do
    if (( 10#${ALLOW_MAX[i]} > 0 )); then
      caps+=" ${ALLOW_COUNT[i]}/${ALLOW_MAX[i]}"
    fi
  done
  if [[ -n "$caps" ]]; then
    echo "literal scan: ok ($allow_n allowlisted, 0 new; caps${caps})"
  else
    echo "literal scan: ok ($allow_n allowlisted, 0 new)"
  fi
}

# kind is "lib", "lib test", or empty (both). Missing summary line counts as 0.
rust_warn_ceiling_file() {
  local f="$1" kind="${2:-}"
  if [[ ! -f "$f" ]]; then
    echo "rust warn ceiling: missing $f" >&2
    return 2
  fi
  if ! command -v python3 >/dev/null 2>&1; then
    echo "rust warn ceiling: missing python3" >&2
    return 2
  fi
  python3 - "$f" "$kind" "$RUST_WARN_LIB_MAX" "$RUST_WARN_LIB_TEST_MAX" <<'PY'
import re, sys
path, only, lib_max, test_max = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
text = open(path, encoding="utf-8", errors="replace").read()
pat = re.compile(r"^warning: `([^`]+)` \(([^)]+)\) generated (\d+) warnings?", re.M)
found = {}
for m in pat.finditer(text):
    pkg, kind, n = m.group(1), m.group(2), int(m.group(3))
    if pkg == "orbitty":
        found[kind] = n
if only == "":
    checks = (("lib", lib_max), ("lib test", test_max))
elif only in ("lib", "lib test"):
    checks = ((only, lib_max if only == "lib" else test_max),)
else:
    print(f"rust warn ceiling: bad kind {only}", file=sys.stderr)
    sys.exit(2)
fail = False
for kind, ceiling in checks:
    n = found.get(kind, 0)
    if n > ceiling:
        print(f"rust warn ceiling: FAIL ({kind} {n} > {ceiling})")
        fail = True
    else:
        print(f"rust warn ceiling: ok ({kind} {n} <= {ceiling})")
sys.exit(1 if fail else 0)
PY
}

run_cargo() {
  if ! command -v cargo >/dev/null 2>&1; then
    echo "cargo test --lib: missing cargo" >&2
    exit 2
  fi
  unset CARGO_TARGET_DIR
  local tmp rc=0
  tmp=$(mktemp)
  cargo test --manifest-path src-tauri/Cargo.toml --lib >"$tmp" 2>&1 || rc=$?
  cat "$tmp"
  if (( rc != 0 )); then
    rm -f "$tmp"
    echo "cargo test --lib: FAIL"
    exit 1
  fi
  echo "cargo test --lib: ok"
  if ! rust_warn_ceiling_file "$tmp" "lib test"; then
    rm -f "$tmp"
    exit 1
  fi
  rm -f "$tmp"
  local rtmp rc2=0
  rtmp=$(mktemp)
  cargo check --release --manifest-path src-tauri/Cargo.toml --lib >"$rtmp" 2>&1 || rc2=$?
  cat "$rtmp"
  if (( rc2 != 0 )); then
    rm -f "$rtmp"
    echo "cargo check --release --lib: FAIL"
    exit 1
  fi
  if ! rust_warn_ceiling_file "$rtmp" "lib"; then
    rm -f "$rtmp"
    exit 1
  fi
  rm -f "$rtmp"
}

run_npm_check() {
  if [[ ! -d "$root/node_modules" ]]; then
    echo "run npm ci" >&2
    exit 2
  fi
  if ! command -v npm >/dev/null 2>&1; then
    echo "npm run check: missing npm" >&2
    exit 2
  fi
  local out rc=0 n base
  out=$(npm run check 2>&1) || rc=$?
  n=$(print -r -- "$out" | python3 -c 'import re,sys; ms=re.findall(r"svelte-check found (\d+) errors?", sys.stdin.read()); print(ms[-1] if ms else "")') || {
    echo "npm run check: could not parse error count (exit $rc)" >&2
    exit 2
  }
  if [[ -z "$n" ]]; then
    echo "npm run check: could not parse error count (exit $rc)" >&2
    print -r -- "$out" | tail -30 >&2
    exit 2
  fi
  base=$(baseline_errors)
  if (( n > base )); then
    echo "npm run check: FAIL ($n errors > baseline $base)"
    print -r -- "$out" | tail -40 >&2
    exit 1
  fi
  echo "npm run check: ok ($n errors, baseline $base)"
}

run_qa() {
  if ! command -v node >/dev/null 2>&1; then
    echo "node --test qa: missing node" >&2
    exit 2
  fi
  local -a tests
  tests=(qa/*.test.ts(N))
  if (( ${#tests} == 0 )); then
    echo "node --test qa: no qa/*.test.ts" >&2
    exit 2
  fi
  if ! node --test "${tests[@]}"; then
    echo "node --test qa: FAIL"
    exit 1
  fi
  echo "node --test qa: ok (${#tests} files)"
}

if [[ -n "$compare" ]]; then
  run_compare "$compare"
fi

if [[ -n "$warn_fixture" ]]; then
  rust_warn_ceiling_file "$warn_fixture" ""
  exit 0
fi

if (( ! quick )); then
  run_cargo
  run_npm_check
  run_qa
fi
# Flag remove_after dates. A NOTE only — never fails the gate.
note_stale_flags() {
  local today f
  today=$(TZ=America/Chicago date +%Y-%m-%d 2>/dev/null || date +%Y-%m-%d)
  f="$root/src-tauri/src/flags.rs"
  [[ -f "$f" ]] || return 0
  awk -v today="$today" '
    {
      if (match($0, /id: "[a-z0-9_]+"/)) {
        id = substr($0, RSTART + 5, RLENGTH - 5)
      }
      if (match($0, /remove_after: "[0-9-]+"/)) {
        after = substr($0, RSTART + 15, RLENGTH - 15)
        if (id != "" && after < today) {
          print "NOTE stale flag " id
        }
        id = ""
      }
    }
  ' "$f" || true
  return 0
}

# Shim rows that are at least 14 days old with no fires in the last 14 CT
# days. A NOTE only — never fails the gate. Missing counts count as zero.
note_shim_candidates() {
  local today
  today=$(TZ=America/Chicago date +%Y-%m-%d 2>/dev/null || date +%Y-%m-%d)
  if ! command -v python3 >/dev/null 2>&1; then
    return 0
  fi
  python3 - "$root" "$today" <<'PY' || true
import datetime, json, os, sys

root, today = sys.argv[1], sys.argv[2]
path = os.path.join(root, "src-tauri", "src", "shims.rs")
try:
    src = open(path, encoding="utf-8").read()
except OSError:
    sys.exit(0)
start = src.find("pub const SHIMS:")
end = src.find("\n];", start)
if start < 0 or end < 0:
    sys.exit(0)
body = src[start:end]
rows = []
for block in body.split("ShimDef {")[1:]:
    def field(key):
        pat = key + ': "'
        i = block.find(pat)
        if i < 0:
            return ""
        rest = block[i + len(pat):]
        j = rest.find('"')
        return rest[:j] if j >= 0 else ""
    ident, since = field("id"), field("since")
    if ident and since:
        rows.append((ident, since))

def day(s):
    return datetime.date.fromisoformat(s)

try:
    t = day(today)
except ValueError:
    sys.exit(0)
old_cut = t - datetime.timedelta(days=14)
win = t - datetime.timedelta(days=13)

fires = {}
home = os.environ.get("HOME", "")
if home:
    base = os.path.join(home, "Library", "Application Support")
    names = ("space.orbitty.mac", "space.orbitty.mac.nightly", "space.orbitty.alpha")
    for name in names:
        cpath = os.path.join(base, name, "ledger", "shims", "counts.json")
        try:
            counts = json.load(open(cpath, encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if not isinstance(counts, dict):
            continue
        for ident, row in counts.items():
            by = row.get("by_day") if isinstance(row, dict) else None
            if not isinstance(by, dict):
                continue
            bucket = fires.setdefault(ident, 0)
            for d, n in by.items():
                try:
                    when = day(d)
                    n = int(n)
                except (ValueError, TypeError):
                    continue
                if win <= when <= t:
                    fires[ident] = bucket = bucket + n

for ident, since in sorted(rows):
    try:
        born = day(since)
    except ValueError:
        continue
    if born <= old_cut and fires.get(ident, 0) == 0:
        print(f"NOTE delete-candidate shim {ident}")
PY
  return 0
}

run_literal_scan
note_stale_flags
note_shim_candidates
