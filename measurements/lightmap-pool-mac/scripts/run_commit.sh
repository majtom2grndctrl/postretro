#!/bin/zsh
# usage: run_commit.sh <label> <commit> <run>...   run = far-point | smoothed | wall-smoothed
S=<scratch>
W=<checkouts>/postretro-lightmap-pool
L=~/.cache/postretro-heavy
label=$1 commit=$2; shift 2
cd $W || exit 1
git checkout -q --detach $commit || exit 1
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=6
$L/run-heavy.sh $L/with-timeout.sh 3000 nice -n 10 zsh -c 'set -e
cargo build -q --release -p postretro-script-compiler --bin scripts-build
cargo build -q --release -p postretro-engine --bin postretro-engine --features dev-tools' > $S/runs/$label.build.log 2>&1 || { echo "BUILD FAILED $label"; tail -20 $S/runs/$label.build.log; exit 1; }
target/release/scripts-build --in content/dev/start-script.ts --out content/dev/start-script.js || { echo "SCRIPT COMPILE FAILED $label"; exit 1; }
echo "built $label $(git rev-parse --short HEAD)"
for r in "$@"; do
  name=$label-$r; extra=()
  route=$r
  [[ $r == wall-smoothed ]] && { route=smoothed; extra=(--camera-route-pacing wall-clock); }
  while $L/guest-active.sh; do sleep 30; done
  sleep 45
  env=$S/runs/$name.env.txt
  { date; echo "commit $(git rev-parse HEAD)"; echo "procs:"; pgrep -fl 'postretro|prl-build|cargo|rustc|ScreenSaver'
    echo "locked:"; ioreg -n Root -d1 -a | grep -A1 CGSSessionScreenIsLocked
    uptime; ioreg -c IOHIDSystem | grep -o '"HIDIdleTime" = [0-9]*'; pmset -g therm; } > $env 2>&1
  if grep -q CGSSessionScreenIsLocked $env; then echo "SCREEN LOCKED, abort $name"; exit 2; fi
  POSTRETRO_CPU_TIMING=1 POSTRETRO_GPU_TIMING=1 RUST_LOG=info $L/run-heavy.sh $L/with-timeout.sh 900 cargo run -q -p xtask -- run --release --features dev-tools -- \
    content/dev/maps/stress-pool-compaction.prl --camera-route $S/routes/$route.txt --camera-route-hold 60 \
    --camera-route-report $S/runs/$name.playback.json --present-mode no-vsync --lightmap-first-generation 2,2 $extra > $S/runs/$name.log 2>&1
  rc=$?
  { echo "after: rc=$rc"; date; pgrep -fl 'postretro-engine|ScreenSaver|rustc'; ioreg -c IOHIDSystem | grep -o '"HIDIdleTime" = [0-9]*'; } >> $env
  echo "ran $name rc=$rc $(date +%T)"
  [ $rc = 0 ] || { tail -20 $S/runs/$name.log; exit $rc; }
done
