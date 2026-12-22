#!/bin/zsh
# One measured playback run. Usage: run.sh <bin dir> <label> <prl> <route> [engine args...]
# Refuses a busy or locked machine; records the machine's state beside the run.
set -u
bin=$1; label=$2; prl=$3; route=$4; shift 4
M=${0:A:h}; out=$M/runs/$label; mkdir -p ${out:h}
if ~/.cache/postretro-heavy/is-busy.sh; then print "refused: heavy work running"; exit 3; fi
if pgrep -x cargo rustc prl-build postretro-engine >/dev/null; then print "refused: a build, bake or engine runs"; exit 3; fi
if ioreg -n Root -d1 | grep -q '"CGSSessionScreenIsLocked"=Yes'; then print "refused: screen locked"; exit 3; fi
# A project outside the checkout runs from its own root; dev maps from ours.
case $prl in
  $M/showcase/*) cd $M/showcase; roots=(--core-root ${M:h:h}/core --baked-root $M/showcase/baked --mod base --app-name postretro-measure) ;;
  *) cd ${M:h:h}; roots=(--core-root $PWD/core --baked-root $PWD/baked --app-name postretro-measure) ;;
esac
{ date; uptime; git -C ${M:h:h} rev-parse --short HEAD; shasum $bin/postretro-engine; print -r -- "$prl $route $*"; pmset -g therm; ps -Ao pcpu,comm -r | head -6; } > $out.env.txt
POSTRETRO_CPU_TIMING=1 RUST_LOG=${RUST_LOG:-info} ~/.cache/postretro-heavy/with-timeout.sh 1500 \
  ~/.cache/postretro-heavy/run-heavy.sh $bin/postretro-engine $prl $roots --present-mode no-vsync \
  --camera-route $route --camera-route-hold 60 --camera-route-report $out.playback.json "$@" > $out.log 2>&1
code=$?
{ date; uptime; pmset -g therm; } >> $out.env.txt
print "$label exit $code"; [[ $code == 0 ]] || { tail -5 $out.log; exit $code }
python3 ${M:h:h}/tools/playback_trace_reduce.py stages --record $out.playback.json > $out.stages.txt
python3 ${M:h:h}/tools/playback_trace_reduce.py stages --record $out.playback.json --json > $out.stages.json
grep -E 'WARN|ERROR' $out.log | cut -c1-200 | sort | uniq -c | sort -rn | head -5
