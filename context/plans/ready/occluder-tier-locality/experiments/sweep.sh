#!/bin/bash
# One variant over a list of maps: sweep.sh <label> <map>...
# Variant switches (PR_EXP_*) come from the caller's environment; see README.md.
# R = records directory outside the repo; PRL_BIN = a prl-build built from this branch.
set -u
R=${R:?set R to a records directory outside the repo}
BIN=${PRL_BIN:-target/profiling/prl-build}
label=$1; shift
mkdir -p "$R/res" "$R/poses" "$R/samples" "$R/logs"
run_one() {
  m=$1; name=$(basename "$m" .map)
  PR_EXP_SWEEP=$R/res PR_EXP_POSES=$R/poses/$name.poses PR_EXP_SAMPLES=$R/samples/$name.samples \
  PR_EXP_LABEL=$label PR_EXP_RAYS=1 RUST_LOG=info \
    "$BIN" "$m" -o "$R/tmp_$name.prl" --no-cache --no-tui > "$R/logs/$name.$label.log" 2>&1
  echo "$name $label rc=$? $(grep -h "\[EXP\] $name" "$R/logs/$name.$label.log" | cut -c1-200)"
}
export -f run_one; export R BIN label
printf "%s\n" "$@" | xargs -P "${JOBS:-4}" -I{} bash -c 'run_one {}'
