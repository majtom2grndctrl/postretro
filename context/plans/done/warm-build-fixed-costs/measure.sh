#!/usr/bin/env bash
# Measurement harness for warm-build-fixed-costs (AC M1 and M3). Runs prebuilt
# prl-build binaries; compiles nothing; never writes the repo's maps or .prl.
#
#   measure.sh [--exact] [--no-dumps] <label> <bin-dir> [map ...]
#       M1. Per map: cold base build into private cache A (the cold figure),
#       then warm no-op, one-light and one-brush builds, each from a fresh
#       copy of A in cache B. Chart-hash dumps (base, light, brush; warm from
#       a copy of A, not timed) give layers changed against layers missed.
#       --exact also builds each edited map with --no-cache and cmps it with
#       the warm PRL. The no-op PRL is always cmp'd with the cold one.
#       Default maps: e24-environment-test campaign-test stress-warren-crates
#       stress-street.
#   measure.sh --m3 <label> <bin-dir> [map ...]
#       M3. Cold build into an empty private cache with --verbose, sampling the
#       build's CPU once a second; the parser reports Lightmap Bake wall time
#       and average busy cores. Default maps: stress-warren-hallway-inspection
#       stress-warren-crates.
#   measure.sh --summary <label>
#       Re-run the parser (measure_summary.py) over an existing label.
#
# <bin-dir> holds prl-build and scripts-build: run one label per profile (e.g.
# baseline-dev with bin/dev, baseline-release with bin/release). Output goes to
# $ROOT/<label>/; <label>/summary.md holds the tables, harness.log the run log.
#
# Edits (scratch copies only; each asserts its changed-line count):
#   map                    light edit                     brush edit
#   e24-environment-test   entity 14 "light" 300 -> 310   worldspawn brush 34 +8 x (pool-rim ledge)
#   campaign-test          entity 30 "light" 150 -> 160   worldspawn brush 72 +8 x (crate)
#   stress-warren-crates   entity 3  "light" 150 -> 160   worldspawn brush 557 +8 x (crate)
#   stress-street          entity 3  "light" 220 -> 230   entity 2 brush 1 +1 z (the arm, as warm-harness.sh)
# Entity and brush indices count `{` blocks from 0 (worldspawn is entity 0, its
# first brush is brush 0) and are checked against the maps' `// entity N` /
# `// brush N` comments where a map has them (e24 has none). A brush move shifts
# its three plane points per side; texture offsets stay. Pinned here because
# the record did not pin them: research.md says "+8 u" with no axis, so x is
# chosen; local-edit-warm-builds Task 16 does not name stress-street's light,
# so entity 3 is chosen, the lamp beside the arm (origin 2205 1087 171).
#
# Every build: prl-build <map> -o <out> --no-tui --baked-root <repo>/baked with
# --cache-dir <private> (or --no-cache), default -j, no nice, default 4 GiB
# cache budget, RUST_LOG=info plus debug for the lightmap layer memo (one
# hit/miss line per layer) and the shadowmask cut groups (one line per layer,
# naming layers re-baked with their cut group). Wrapped as run-heavy.sh with-timeout.sh <secs>
# /usr/bin/time -l, which gives wall time and max RSS (reported as peak RSS).
# A timed build (and M3) is sampled once a second for CPU time and RSS, which
# gives per-stage peaks against telemetry's stage spans. Before cache A (or the
# M3 cache) goes, <map>/cache-A.inventory lists each entry's stored and raw
# bytes and write time, which sizes a stage's entries.
# A cache copy is an APFS clone (cp -c), falling back to cp -R; contents are
# identical. Before each timed build the harness waits while a guest job runs
# (guest-active.sh) and logs the wait; before each map it stops if free disk is
# under 15 GB. The whole run also holds the heavy-work lock, so no guest item
# starts between builds.
#
# Environment:
#   JOBS=N / NICE=N   throttled run (-j N, nice -n N): the label is marked
#                     THROTTLED and its tables say it is not a timing measurement
#   TIMEOUT=secs      per-build limit (default 1800; M3 default 7200)
#   KEEP=1            keep cache A and the PRLs (cache B always goes after its run)
#   ROOT=dir          output root (default: the session scratchpad's wbfc-measure/)
#   REPO=dir          repository (default: this file's checkout)
#   EXTRA_MAPS_CONF=file
#                     maps from outside the repository, named on the command
#                     line by label. One map per line, whitespace-separated,
#                     `#` comments:
#                       label map-path content-root baked-root
#                       light-entity light-delta
#                       brush-entity brush-index brush-axis brush-delta brush-lines
#                     The map is copied to <label>.map in a scratch content root
#                     that links every other entry of content-root. baked-root
#                     is cloned into the map's output folder and the builds use
#                     the clone, so the compiler's material writes stay in
#                     scratch; nothing is written under any conf path.
# The body is one brace group, parsed whole before it runs, so editing this
# file mid-run cannot change a running batch.
{
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
HEAVY=$HOME/.cache/postretro-heavy

# Hold the heavy-work lock for the whole run (each build also takes it).
case " $* " in
*" --summary "* | *" -h "* | *" --help "*) ;;
*)
  if [ -z "${MEASURE_LOCKED:-}" ] && [ $# -gt 0 ]; then
    export MEASURE_LOCKED=1
    exec "$HEAVY/run-heavy.sh" "$HERE/$(basename "$0")" "$@"
  fi
  ;;
esac

REPO=${REPO:-$(git -C "$HERE" rev-parse --show-toplevel)}
ROOT=${ROOT:-/private/tmp/claude-501/s/731747656565/scratchpad/wbfc-measure}
PARSER=$HERE/measure_summary.py
MIN_FREE_GB=15
JOBS=${JOBS:-}
NICE=${NICE:-}
KEEP=${KEEP:-0}
EXTRA_MAPS_CONF=${EXTRA_MAPS_CONF:-}
LOGSPEC="info,prl_build::pipeline::lightmap_stage::layer_memo=debug,prl_build::shadowmask_bake::cut_groups=debug"

usage() { sed -n 2,24p "$0"; exit 2; }

MODE=m1 EXACT=0 DUMPS=1
while [ $# -gt 0 ]; do
  case "$1" in
  --exact) EXACT=1 ;;
  --no-dumps) DUMPS=0 ;;
  --m3) MODE=m3 ;;
  --summary) MODE=summary ;;
  -h | --help) usage ;;
  --*) echo "unknown option $1" >&2; usage ;;
  *) break ;;
  esac
  shift
done
[ $# -ge 1 ] || usage
LABEL=$1
OUT=$ROOT/$LABEL
if [ "$MODE" = summary ]; then
  exec python3 -I "$PARSER" "$OUT"
fi
[ $# -ge 2 ] || usage
BIN=$(cd "$2" && pwd)
shift 2
if [ ! -x "$BIN/prl-build" ] || [ ! -x "$BIN/scripts-build" ]; then
  echo "no prl-build and scripts-build in $BIN" >&2
  exit 2
fi
if [ $# -gt 0 ]; then
  MAPS=("$@")
elif [ "$MODE" = m3 ]; then
  MAPS=(stress-warren-hallway-inspection stress-warren-crates)
else
  MAPS=(e24-environment-test campaign-test stress-warren-crates stress-street)
fi
if [ "$MODE" = m3 ]; then TIMEOUT=${TIMEOUT:-7200}; else TIMEOUT=${TIMEOUT:-1800}; fi

CONTENT=$OUT/content
VARIANTS=$OUT/variants
mkdir -p "$OUT" "$CONTENT/maps" "$VARIANTS"

log() { echo "$(date '+%F %T') $*" | tee -a "$OUT/harness.log"; }

die() {
  log "ABORT: $*"
  exit 1
}

# Free GB on the output volume; stop under the floor.
check_disk() {
  local free
  free=$(df -g "$OUT" | awk 'NR==2 {print $4}')
  log "disk: ${free} GB free ($(df -h "$OUT" | awk 'NR==2 {print $4}'))"
  if [ "$free" -lt "$MIN_FREE_GB" ]; then
    die "free disk ${free} GB is under ${MIN_FREE_GB} GB"
  fi
}

# A timed build waits while a guest job runs.
wait_guest() {
  local waited=0
  while "$HEAVY/guest-active.sh" >/dev/null 2>&1; do
    if [ "$waited" -eq 0 ]; then
      log "guest job running ($("$HEAVY/guest-active.sh" 2>/dev/null | tr '\n' ' ')); waiting"
    fi
    sleep 30
    waited=$((waited + 30))
  done
  if [ "$waited" -gt 0 ]; then
    log "guest idle after about ${waited} s of waiting"
  fi
}

# Copy cache $1 to $2 as a fresh copy.
copy_cache() {
  rm -rf "$2"
  if ! cp -cR "$1" "$2" 2>/dev/null; then
    rm -rf "$2"
    cp -R "$1" "$2"
  fi
}

write_meta() {
  {
    echo "label: $LABEL"
    echo "mode: $MODE (exact=$EXACT dumps=$DUMPS)"
    echo "date: $(date '+%F %T %Z')"
    echo "bin: $BIN"
    echo "prl-build sha256: $(shasum -a 256 "$BIN/prl-build" | cut -d' ' -f1)"
    echo "repo HEAD: $(git -C "$REPO" rev-parse --short HEAD)"
    echo "machine: $(sysctl -n machdep.cpu.brand_string), $(sysctl -n hw.ncpu) logical CPUs, $(($(sysctl -n hw.memsize) / 1073741824)) GiB"
    echo "jobs: ${JOBS:-default}  nice: ${NICE:-none}  cache budget: default (4 GiB)  timeout: ${TIMEOUT}s"
    echo "load at start: $(uptime | sed 's/.*load averages*: //')"
    if [ -n "$EXTRA_MAPS_CONF" ]; then echo "extra maps conf: $EXTRA_MAPS_CONF"; fi
  } >"$OUT/meta.txt"
  rm -f "$OUT/THROTTLED"
  if [ -n "$JOBS" ] || [ -n "$NICE" ]; then
    echo "jobs=${JOBS:-default} nice=${NICE:-none}: not a timing measurement" >"$OUT/THROTTLED"
    log "THROTTLED run (JOBS=${JOBS:-} NICE=${NICE:-}): not a timing measurement"
  fi
}

# Scratch content root: the repo's content/dev by symlink, a real maps/.
setup_content() {
  local entry name
  for entry in "$REPO"/content/dev/*; do
    name=$(basename "$entry")
    [ "$name" = maps ] && continue
    ln -sfn "$entry" "$CONTENT/$name"
  done
}

# extra_map <name>: a map from EXTRA_MAPS_CONF -> XM=(fields after the label).
extra_map() {
  local line
  [ -n "$EXTRA_MAPS_CONF" ] || return 1
  line=$(awk -v n="$1" '!/^[[:space:]]*(#|$)/ && $1 == n {$1 = ""; print; exit}' "$EXTRA_MAPS_CONF")
  [ -n "$line" ] || return 1
  read -r -a XM <<<"$line"
  [ "${#XM[@]}" -eq 10 ] || die "$1: EXTRA_MAPS_CONF line needs 11 fields"
}

# map_roots <map>: the content root and baked root its builds read. A repo map
# uses the shared scratch content root and the repo's baked/; an extra map gets
# its own content root and a clone of its baked root in its output folder.
map_roots() {
  local entry name
  if ! extra_map "$1"; then
    MAP_CONTENT=$CONTENT MAP_BAKED=$REPO/baked
    return 0
  fi
  MAP_CONTENT=$OUT/content-$1
  MAP_BAKED=$OUT/$1/baked
  mkdir -p "$MAP_CONTENT/maps"
  for entry in "${XM[1]}"/*; do
    name=$(basename "$entry")
    [ "$name" = maps ] && continue
    ln -sfn "$entry" "$MAP_CONTENT/$name"
  done
  rm -rf "$MAP_BAKED"
  mkdir -p "$(dirname "$MAP_BAKED")"   # M3 writes under m3-<map>, so <map>/ may not exist yet
  copy_cache "${XM[2]}" "$MAP_BAKED"
}

# Per-map edit table (see header), or the map's EXTRA_MAPS_CONF line.
edits_for() {
  if extra_map "$1"; then
    L_ENT=${XM[3]} L_DELTA=${XM[4]} B_ENT=${XM[5]} B_IDX=${XM[6]} B_AXIS=${XM[7]} B_DELTA=${XM[8]} B_LINES=${XM[9]}
    return 0
  fi
  case "$1" in
  e24-environment-test) L_ENT=14 B_ENT=0 B_IDX=34 B_AXIS=x B_DELTA=8 ;;
  campaign-test) L_ENT=30 B_ENT=0 B_IDX=72 B_AXIS=x B_DELTA=8 ;;
  stress-warren-crates) L_ENT=3 B_ENT=0 B_IDX=557 B_AXIS=x B_DELTA=8 ;;
  stress-street) L_ENT=3 B_ENT=2 B_IDX=1 B_AXIS=z B_DELTA=1 ;;
  *) die "no edits defined for $1" ;;
  esac
  B_LINES=6
  L_DELTA=10
}

# edit_map <src> <dst> light <entity> <delta>
# edit_map <src> <dst> brush <entity> <brush> <axis> <delta> <expected lines>
edit_map() {
  python3 -I - "$@" <<'EOF'
import re, sys
src, dst, kind = sys.argv[1:4]
args = sys.argv[4:]
lines = open(src).read().split('\n')
depth, ent, br = 0, -1, -1
cent = cbr = None
changed = []
point = re.compile(r'\( (\S+) (\S+) (\S+) \)')

def num(text, delta):
    if re.fullmatch(r'-?\d+', text):
        return str(int(text) + delta)
    return repr(float(text) + delta)

def check_comments(e, b):
    if cent is not None and cent != e:
        sys.exit(f'entity comment {cent} disagrees with block count {e}')
    if b is not None and cbr is not None and cbr != b:
        sys.exit(f'brush comment {cbr} disagrees with block count {b}')

out = []
for line in lines:
    s = line.strip()
    if s.startswith('// entity '):
        cent, cbr = int(s.split()[2]), None
    elif s.startswith('// brush '):
        cbr = int(s.split()[2])
    elif s == '{':
        if depth == 0:
            ent, br = ent + 1, -1
        elif depth == 1:
            br += 1
        depth += 1
    elif s == '}':
        depth -= 1
    elif kind == 'light' and depth == 1 and ent == int(args[0]):
        m = re.fullmatch(r'"light" "([^"]+)"', s)
        if m:
            check_comments(ent, None)
            line = f'"light" "{num(m.group(1), int(args[1]))}"'
            changed.append(line)
    elif kind == 'brush' and depth == 2 and ent == int(args[0]) and br == int(args[1]) and s.startswith('('):
        check_comments(ent, br)
        axis, delta = 'xyz'.index(args[2]), int(args[3])
        def move(m):
            xyz = [m.group(1), m.group(2), m.group(3)]
            xyz[axis] = num(xyz[axis], delta)
            return '( ' + ' '.join(xyz) + ' )'
        new = point.sub(move, line)
        if new != line:
            changed.append(new)
        line = new
    out.append(line)
expected = 1 if kind == 'light' else int(args[4])
if len(changed) != expected:
    sys.exit(f'{kind} edit changed {len(changed)} lines, expected {expected}')
open(dst, 'w').write('\n'.join(out))
EOF
}

make_variants() {
  local map=$1 src=$REPO/content/dev/maps/$1.map
  if extra_map "$map"; then src=${XM[0]}; fi
  [ -f "$src" ] || die "no map $src"
  cp "$src" "$VARIANTS/$map.base.map"
  if [ -f "${src%.map}.generated.ts" ]; then
    ln -sfn "${src%.map}.generated.ts" "$MAP_CONTENT/maps/$map.generated.ts"
  fi
  [ "$MODE" = m3 ] && return 0
  edits_for "$map"
  edit_map "$src" "$VARIANTS/$map.light.map" light "$L_ENT" "$L_DELTA" ||
    die "$map light edit failed"
  edit_map "$src" "$VARIANTS/$map.brush.map" brush "$B_ENT" "$B_IDX" "$B_AXIS" "$B_DELTA" "$B_LINES" ||
    die "$map brush edit failed"
  {
    echo "light: entity $L_ENT \"light\" +$L_DELTA"
    diff "$src" "$VARIANTS/$map.light.map" || true
    echo "brush: entity $B_ENT brush $B_IDX +$B_DELTA $B_AXIS"
    diff "$src" "$VARIANTS/$map.brush.map" || true
  } >"$VARIANTS/$map.edits.txt"
}

# Put variant $2 of map $1 at the map's one scratch path (cache records key
# on the input path, so every build of a map uses the same path).
place() { cp "$VARIANTS/$1.$2.map" "$MAP_CONTENT/maps/$1.map"; }

# build_cmd <map> <run path stem> <extra prl-build args...> -> CMD array
build_cmd() {
  local map=$1 stem=$2
  shift 2
  rm -f "$stem.jsonl" # the telemetry sink appends
  CMD=("$HEAVY/run-heavy.sh" "$HEAVY/with-timeout.sh" "$TIMEOUT")
  if [ -n "$NICE" ]; then CMD+=(nice -n "$NICE"); fi
  CMD+=(/usr/bin/time -l -o "$stem.time" env "PATH=$BIN:$PATH" "RUST_LOG=$LOGSPEC" "POSTRETRO_TELEMETRY=$stem.jsonl"
    "$BIN/prl-build" "$MAP_CONTENT/maps/$map.map" -o "$stem.prl" --no-tui
    --baked-root "$MAP_BAKED")
  if [ -n "$JOBS" ]; then CMD+=(-j "$JOBS"); fi
  CMD+=("$@")
  printf '%q ' "${CMD[@]}" >"$stem.cmd"
  echo >>"$stem.cmd"
}

finish_build() {
  local stem=$1 rc=$2 started=$3
  echo "$rc" >"$stem.rc"
  if [ "$rc" -ne 0 ]; then
    tail -20 "$stem.err" | sed 's/^/    /' | tee -a "$OUT/harness.log"
    die "$(basename "$stem") failed with exit $rc (124 = timeout)"
  fi
  log "  $(basename "$stem"): $(awk '/ real /{print $1 " s wall"}' "$stem.time"), max RSS $(awk '/maximum resident set size/{printf "%.0f MiB", $1/1048576}' "$stem.time") (wrapper $(($(date +%s) - started)) s)"
}

# run_build <map> <run name> <timed 0|1> <extra prl-build args...>
run_build() {
  local map=$1 run=$2 timed=$3 stem rc=0 started
  shift 3
  stem=$OUT/$map/runs/$run
  [ "$timed" = 1 ] && wait_guest
  build_cmd "$map" "$stem" "$@"
  log "  $run: building"
  started=$(date +%s)
  if [ "$timed" = 1 ]; then
    # Sampled once a second (CPU and RSS), as M3 does, for per-stage peaks.
    local t0 pid
    t0=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
    "${CMD[@]}" >"$stem.out" 2>"$stem.err" </dev/null &
    pid=$!
    sample_cpu "$pid" "$stem.samples" "$t0"
    wait "$pid" || rc=$?
  else
    "${CMD[@]}" >"$stem.out" 2>"$stem.err" </dev/null || rc=$?
  fi
  finish_build "$stem" "$rc" "$started"
}

# cache_inventory <cache dir> <file>: one line per entry file (path, stored
# bytes, raw payload bytes from the entry header or -, mtime in ns), so the
# parser can size a stage's entries by when the build wrote them.
cache_inventory() {
  [ -d "$1" ] || return 0
  python3 -I - "$1" >"$2" <<'PY'
import os, struct, sys
root = sys.argv[1]
for base, _, files in os.walk(root):
    for name in files:
        path = os.path.join(base, name)
        st = os.stat(path)
        raw = "-"
        with open(path, "rb") as f:
            head = f.read(12)
        if len(head) == 12 and head[:4] in (b"PRC3", b"PRZ3"):
            raw = str(struct.unpack("<Q", head[4:12])[0])
        print(os.path.relpath(path, root), st.st_size, raw, st.st_mtime_ns)
PY
}

# cmp two PRLs; record the verdict.
compare() {
  local map=$1 a=$2 b=$3 verdict
  if cmp -s "$OUT/$map/runs/$a.prl" "$OUT/$map/runs/$b.prl"; then
    verdict="identical"
  else
    verdict="DIFFER"
  fi
  echo "$a vs $b: $verdict ($(stat -f %z "$OUT/$map/runs/$a.prl") / $(stat -f %z "$OUT/$map/runs/$b.prl") bytes)" >>"$OUT/$map/exact.txt"
  log "  cmp $a $b: $verdict"
}

m1_map() {
  local map=$1 dir=$OUT/$1 A=$OUT/$1/cache-A B=$OUT/$1/cache-B run
  log "== $map (M1)"
  check_disk
  rm -rf "$dir"
  mkdir -p "$dir/runs" "$dir/dumps"
  map_roots "$map"
  make_variants "$map"
  cp "$VARIANTS/$map.edits.txt" "$dir/edits.txt"

  place "$map" base
  run_build "$map" cold 1 --cache-dir "$A"
  place "$map" base
  copy_cache "$A" "$B"
  run_build "$map" noop 1 --cache-dir "$B"
  rm -rf "$B"
  compare "$map" noop cold
  for run in light brush; do
    place "$map" "$run"
    copy_cache "$A" "$B"
    run_build "$map" "$run" 1 --cache-dir "$B"
    rm -rf "$B"
  done

  if [ "$DUMPS" = 1 ]; then
    for run in base light brush; do
      place "$map" "$run"
      copy_cache "$A" "$B"
      run_build "$map" "dump-$run" 0 --cache-dir "$B" --dump-chart-hashes "$dir/dumps/$run"
      rm -rf "$B"
      compare "$map" "dump-$run" "$([ "$run" = base ] && echo cold || echo "$run")"
    done
  fi
  if [ "$EXACT" = 1 ]; then
    for run in light brush; do
      place "$map" "$run"
      run_build "$map" "nocache-$run" 0 --no-cache
      compare "$map" "$run" "nocache-$run"
    done
  fi

  place "$map" base
  cache_inventory "$A" "$dir/cache-A.inventory"
  if [ "$KEEP" != 1 ]; then
    rm -rf "$A"
    rm -f "$dir"/runs/*.prl
  fi
  if [ "$MAP_BAKED" != "$REPO/baked" ] && [ "$KEEP" != 1 ]; then rm -rf "$MAP_BAKED"; fi
  python3 -I "$PARSER" "$OUT" >/dev/null || log "parser failed for $OUT"
}

# One sample a second of every process under the build: pid, %cpu, cputime,
# RSS (KiB).
sample_cpu() {
  local root=$1 file=$2 t0=$3 now pids
  while kill -0 "$root" 2>/dev/null; do
    pids=$(descendants "$root" | tr '\n' ',' | sed 's/,$//')
    now=$(perl -MTime::HiRes=time -e "printf '%.3f', time - $t0")
    if [ -n "$pids" ]; then
      ps -o pid=,%cpu=,time=,rss=,comm= -p "$pids" 2>/dev/null | awk -v t="$now" '{print t, $0}' >>"$file" || true
    fi
    sleep 1
  done
}

descendants() {
  local child
  for child in $(pgrep -P "$1" 2>/dev/null); do
    echo "$child"
    descendants "$child"
  done
}

m3_map() {
  local map=$1 dir=$OUT/m3-$1 stem rc=0 t0 pid started
  log "== $map (M3)"
  check_disk
  rm -rf "$dir"
  mkdir -p "$dir/runs"
  map_roots "$map"
  make_variants "$map"
  place "$map" base
  stem=$dir/runs/m3-cold
  wait_guest
  build_cmd "$map" "$stem" --cache-dir "$dir/cache-m3" --verbose
  log "  m3-cold: building, sampling CPU"
  started=$(date +%s)
  t0=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
  "${CMD[@]}" >"$stem.out" 2>"$stem.err" </dev/null &
  pid=$!
  sample_cpu "$pid" "$stem.samples" "$t0"
  wait "$pid" || rc=$?
  finish_build "$stem" "$rc" "$started"
  cache_inventory "$dir/cache-m3" "$dir/cache-m3.inventory"
  if [ "$KEEP" != 1 ]; then
    rm -rf "$dir/cache-m3"
    rm -f "$stem.prl"
  fi
  if [ "$MAP_BAKED" != "$REPO/baked" ] && [ "$KEEP" != 1 ]; then rm -rf "$MAP_BAKED"; fi
  python3 -I "$PARSER" "$OUT" >/dev/null || log "parser failed for $OUT"
}

write_meta
setup_content
log "start: $LABEL mode=$MODE maps=${MAPS[*]} bin=$BIN"
for map in "${MAPS[@]}"; do
  if [ "$MODE" = m3 ]; then m3_map "$map"; else m1_map "$map"; fi
done
python3 -I "$PARSER" "$OUT"
log "done: $OUT/summary.md"
exit 0
}
