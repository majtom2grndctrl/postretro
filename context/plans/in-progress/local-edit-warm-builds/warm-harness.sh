#!/usr/bin/env bash
# Warm-cache scratch harness for local-edit-warm-builds (stress-street arm edit); superseded by tests/default_budget_fit.rs and tests/warm_equals_cold_heavy.rs.
#
#   harness.sh setup     copy binaries, lay out a scratch content root, base map in place
#   harness.sh base      cold base build with --cache-dir A (writes the SH ray records)
#   harness.sh edit      apply the arm edit to the scratch map (original untouched)
#   harness.sh warm      copy A to B, warm build of the edited map against B
#   harness.sh cold      cold --no-cache build of the edited map
#   harness.sh compare   cmp the warm and cold PRLs
#
# The warm build's `[cache] sh_ray_records` line (RUST_LOG=info) reports the SH
# re-trace set, re-evaluated rays and chunks written; the prototype's
# POSTRETRO_RAY_RECORD_PROBE side channel is gone (Task 9).
#
# Every build: dev-profile prl-build, -j 6 under nice -n 10, private cache dir.
set -euo pipefail

REPO="${REPO:-$(git -C "$(dirname "$0")" rev-parse --show-toplevel)}"
SCR="${SCR:-${TMPDIR:-/tmp}/postretro-warm-harness}"
BIN=$SCR/bin
CONTENT=$SCR/content
MAP=$CONTENT/maps/stress-street.map
JOBS=${JOBS:-6}

build() {
  local out=$1 log=$2
  shift 2
  /usr/bin/time -p nice -n 10 env PATH="$BIN:$PATH" RUST_LOG="${RUST_LOG:-warn}" "$@" \
    "$BIN/prl-build" "$MAP" -o "$out" -j "$JOBS" --baked-root "$REPO/baked" "${EXTRA[@]}" \
    >"$log.out" 2>"$log.err"
}

case "${1:-}" in
setup)
  mkdir -p "$BIN" "$CONTENT/maps"
  cp "$REPO/target/debug/prl-build" "$REPO/target/debug/scripts-build" "$BIN/"
  for entry in "$REPO"/content/dev/*; do
    name=$(basename "$entry")
    [ "$name" = maps ] && continue
    ln -sfn "$entry" "$CONTENT/$name"
  done
  cp "$REPO/content/dev/maps/stress-street.map" "$MAP"
  ln -sfn "$REPO/content/dev/maps/stress-street.generated.ts" "$CONTENT/maps/stress-street.generated.ts"
  ;;
base)
  cp "$REPO/content/dev/maps/stress-street.map" "$MAP"
  rm -rf "$SCR/cache-A"
  EXTRA=(--cache-dir "$SCR/cache-A")
  build "$SCR/base.prl" "$SCR/base" env
  ;;
edit)
  python3 - "$REPO/content/dev/maps/stress-street.map" "$MAP" <<'EOF'
import re, sys
src, dst = sys.argv[1], sys.argv[2]
lines = open(src).read().split('\n')
out, entity, brush, edited = [], None, None, 0
point = re.compile(r'\( (\S+) (\S+) (\S+) \)')
for line in lines:
    if line.startswith('// entity '):
        entity, brush = int(line.split()[2]), None
    elif line.startswith('// brush '):
        brush = int(line.split()[2])
    elif entity == 2 and brush == 1 and line.startswith('('):
        line = point.sub(lambda m: f'( {m.group(1)} {m.group(2)} {int(m.group(3)) + 1} )', line)
        edited += 1
    out.append(line)
assert edited == 6, edited
open(dst, 'w').write('\n'.join(out))
EOF
  diff "$REPO/content/dev/maps/stress-street.map" "$MAP" || true
  ;;
warm)
  rm -rf "$SCR/cache-B"
  cp -R "$SCR/cache-A" "$SCR/cache-B"
  EXTRA=(--cache-dir "$SCR/cache-B")
  build "$SCR/warm.prl" "$SCR/warm" env
  ;;
cold)
  EXTRA=(--no-cache)
  build "$SCR/cold.prl" "$SCR/cold" env
  ;;
compare)
  ls -l "$SCR/warm.prl" "$SCR/cold.prl"
  if cmp "$SCR/warm.prl" "$SCR/cold.prl"; then echo "warm == cold: PRLs byte-identical"; fi
  ;;
*)
  sed -n 2,15p "$0"
  exit 2
  ;;
esac
