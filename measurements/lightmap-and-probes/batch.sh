#!/bin/zsh
# Every playback route, three interleaved repeats. Usage: batch.sh <bin dir> <label prefix> [repeats]
# Stops at the first run that fails or is not a valid measurement.
M=${0:A:h}; R=${M:h:h}; bin=$1; tag=$2; n=${3:-3}
D=$R/content/dev/maps; S=$M/showcase/content/base/maps/showcase.prl
one() { # label prl route args...
  local l=$1; shift
  $M/run.sh $bin $tag/$l "$@" | head -1 || exit 1
  python3 $M/valid.py $M/runs/$tag/$l.playback.json || { print "INVALID $l: stopping"; exit 1 }
}
for i in {1..$n}; do
  one stress-far-$i $D/stress-pool-compaction.prl $M/routes/stress-far-point.txt --lightmap-first-generation 2,2
  one stress-smooth-$i $D/stress-pool-compaction.prl $M/routes/stress-smoothed.txt --lightmap-first-generation 2,2
  one stress-teleport-$i $D/stress-pool-compaction.prl $M/routes/stress-teleport.txt --lightmap-first-generation 2,2
  one burst-$i $S $M/routes/showcase-burst.txt
  one glossy512-$i $D/stress-warren-mini-glossy-512.prl $M/routes/glossy512-teleport.txt
  one showcase-far-$i $S $M/routes/showcase-far-point.txt
done
print "batch $tag done"
