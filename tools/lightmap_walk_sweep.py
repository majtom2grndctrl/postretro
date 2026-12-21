#!/usr/bin/env python3
"""Sweep one lever of the lightmap residency walk and tabulate its spread.

The walk measurement (`lightmap_residency_walks_from_prl`, an ignored test in
the engine binary) repeats exactly in completed-reads mode, but its outcome is
chaotic in its levers: nearby slice counts differ several-fold in late
block-frames, so one run per hypothesis proves little. (The brief's plan.md,
"Slices on the walk", in
context/plans/in-progress/streaming-frame-bounds--lightmap-and-probes/plan.md,
holds the figures.) This script judges a hypothesis on a
spread of runs instead: it runs the walk once per value of one named lever,
saves each run's log, reads back every `walk-result {json}` line and prints,
per value, the late block-frames outside the stream wait, the holds and each
walk's figure, then the median and range across the values.

"Late outside the stream wait" sums a run's `lm_late_<cause>` keys, leaving
out the `_spawn` twins and `lm_late_waiting_on_stream`, as the brief's
measurements count them. A value's total is the sum over its runs (two walk
kinds times the run configurations the walk makes).

See: crates/postretro/src/session/lightmap_residency/walk_measurement/mod.rs
(the levers and the result line) and the streaming-frame-bounds brief's
plan.md, "Slices on the walk".

Standard library only. Paths are relative to the current directory; cargo
runs in the workspace root. From the workspace root, e.g.:

    python3 -I tools/lightmap_walk_sweep.py \\
        --lever POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT --values 192,224,256,288,320 \\
        --prl content/dev/maps/stress-pool-compaction.prl \\
        --env POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=lifted \\
        --out target/measure/runs/sweep

Measurement mode is judged as a median over price scales:

    python3 -I tools/lightmap_walk_sweep.py \\
        --lever POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE --values 0.9,0.95,1,1.05,1.1 \\
        --prl content/dev/maps/stress-pool-compaction.prl \\
        --env POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=measure \\
        --out target/measure/runs/measure

`--cargo-prefix` wraps the cargo command (split like a shell line), and
`--summarize-only` re-reads the logs already under `--out` without running.
"""

import argparse
import json
import os
import re
import shlex
import statistics
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]

PRL_ENV = "POSTRETRO_LIGHTMAP_WALK_PRL"
READS_ENV = "POSTRETRO_LIGHTMAP_WALK_READS"
RESULT_PREFIX = "walk-result "
STREAM_WAIT_KEY = "lm_late_waiting_on_stream"

WALK_COMMAND = [
    "cargo", "test", "--release", "-p", "postretro-engine", "--bin", "postretro-engine",
    "lightmap_residency_walks_from_prl", "--", "--ignored", "--nocapture",
]

# The result-line key each lever's value reads back as, where the line has one.
LEVER_KEYS = {
    "POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT": "slice_count",
    "POSTRETRO_LIGHTMAP_WALK_IN_HAND_CAP": "in_hand_cap_mib",
    "POSTRETRO_LIGHTMAP_WALK_DRAIN_CAP": "drain_cap_mib",
    "POSTRETRO_LIGHTMAP_WALK_BUDGET_US": "drain_budget_us",
    "POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE": "price_scale",
}


def late_outside_stream_wait(result):
    """A run's late block-frames outside the stream wait, after the spawn step."""
    return sum(
        value
        for key, value in result.items()
        if key.startswith("lm_late_")
        and not key.endswith("_spawn")
        and key != STREAM_WAIT_KEY
        and isinstance(value, int)
        and not isinstance(value, bool)
    )


def parse_results(lines):
    """Every `walk-result {json}` line's object, in order."""
    return [
        json.loads(line[len(RESULT_PREFIX):])
        for line in lines
        if line.startswith(RESULT_PREFIX)
    ]


def walk_label(result):
    """Names a run within one invocation: its walk kind and its levers."""
    return f"{result['walk']} L{result['lead_m']:g} {result['pools']}"


def summarize_value(results):
    """One value's figures over its runs."""
    walks = {}
    for result in results:
        label = walk_label(result)
        if label in walks:
            raise ValueError(f"two runs labelled {label!r} in one log")
        walks[label] = late_outside_stream_wait(result)
    holds = [result.get("lm_holds") for result in results]
    longest = [result.get("lm_longest_hold_frames") for result in results]
    return {
        "runs": len(results),
        "late": sum(walks.values()),
        "stream_wait": sum(result.get(STREAM_WAIT_KEY) or 0 for result in results),
        "holds": sum(holds) if holds and None not in holds else None,
        "longest_hold": max(longest) if longest and None not in longest else None,
        "walks": walks,
    }


def lever_mismatches(lever, value, results):
    """Runs whose result line reads back a different lever value than asked."""
    key = LEVER_KEYS.get(lever)
    if key is None:
        return []
    want = float(value)
    return [
        walk_label(result)
        for result in results
        if result.get(key) is None or float(result[key]) != want
    ]


def spread(figures):
    """Median and range of `figures`, or None when there are none."""
    if not figures:
        return None
    return {
        "median": statistics.median(figures),
        "min": min(figures),
        "max": max(figures),
    }


def format_table(lever, summaries):
    """The printed report: per value, then per walk, then the spread.

    `summaries` maps each value, in sweep order, to `summarize_value`'s dict,
    or to an error string when its run failed or its log is unreadable.
    """
    out = [f"lever {lever}", ""]
    out.append(f"{'value':>10} {'runs':>5} {'late':>7} {'holds':>7} {'longest':>8} {'stream':>8}")
    for value, summary in summaries.items():
        if isinstance(summary, str):
            out.append(f"{value:>10}  {summary}")
            continue
        holds = "-" if summary["holds"] is None else summary["holds"]
        longest = "-" if summary["longest_hold"] is None else summary["longest_hold"]
        out.append(
            f"{value:>10} {summary['runs']:>5} {summary['late']:>7} {holds:>7} "
            f"{longest:>8} {summary['stream_wait']:>8}"
        )
    good = {value: s for value, s in summaries.items() if not isinstance(s, str)}
    labels = []
    for summary in good.values():
        labels.extend(label for label in summary["walks"] if label not in labels)
    if labels:
        out.append("")
        width = max(len(label) for label in labels)
        out.append(f"{'late by walk':<{width}} " + " ".join(f"{v:>7}" for v in good))
        for label in labels:
            cells = " ".join(
                f"{good[v]['walks'].get(label, '-'):>7}" for v in good
            )
            out.append(f"{label:<{width}} {cells}")
    late = spread([s["late"] for s in good.values()])
    out.append("")
    if late is None:
        out.append("no value produced a result")
    else:
        out.append(
            f"late outside stream wait over {len(good)} values: median {late['median']:g}, "
            f"range {late['min']}-{late['max']}"
        )
        holds = spread([s["holds"] for s in good.values() if s["holds"] is not None])
        if holds is not None:
            out.append(
                f"holds: median {holds['median']:g}, range {holds['min']}-{holds['max']}"
            )
    failed = [value for value, s in summaries.items() if isinstance(s, str)]
    if failed:
        out.append(f"failed: {', '.join(failed)}")
    return "\n".join(out)


def log_path(out, value):
    """A value such as `34/15` must not become a nested path."""
    return out / (re.sub(r"[^A-Za-z0-9._=+,-]", "_", value) + ".log")


def summarize_log(lever, value, path):
    """`summarize_value` over one log, or an error string."""
    try:
        results = parse_results(path.read_text().splitlines())
    except (OSError, json.JSONDecodeError) as why:
        return f"unreadable log {path}: {why}"
    if not results:
        return f"no walk-result line in {path}"
    try:
        mismatched = lever_mismatches(lever, value, results)
        if mismatched:
            return f"result lines do not read back {lever}={value}: {', '.join(mismatched)}"
        return summarize_value(results)
    except ValueError as why:
        return str(why)


def parse_env_pairs(pairs, reserved):
    """`K=V` strings as a dict; refuses a malformed pair or a reserved key."""
    env = {}
    for pair in pairs:
        key, sep, value = pair.partition("=")
        if not sep or not key:
            raise ValueError(f"--env {pair!r} is not KEY=VALUE")
        if key in reserved:
            raise ValueError(f"--env {key} is set by the sweep itself")
        env[key] = value
    return env


def parse_values(text):
    values = [value.strip() for value in text.split(",")]
    if not values or any(not value for value in values):
        raise ValueError(f"--values {text!r} holds an empty value")
    if len(set(values)) != len(values):
        raise ValueError(f"--values {text!r} repeats a value")
    return values


def run_value(command, env, path):
    """Runs the walk once into `path`; its exit code."""
    with path.open("w") as log:
        return subprocess.run(
            command, cwd=REPO, env=env, stdout=log, stderr=subprocess.STDOUT
        ).returncode


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--lever", required=True, help="the lever's environment variable")
    parser.add_argument("--values", required=True, help="comma-separated values to sweep")
    parser.add_argument("--prl", help="the level to walk (required unless --summarize-only)")
    parser.add_argument("--reads", default="completed", choices=["completed", "realtime"])
    parser.add_argument(
        "--env", action="append", default=[], metavar="K=V",
        help="fixed environment for every run; repeatable",
    )
    parser.add_argument("--out", required=True, help="directory for each value's log")
    parser.add_argument(
        "--cargo-prefix", default="",
        help="command words placed before cargo, split like a shell line",
    )
    parser.add_argument(
        "--summarize-only", action="store_true",
        help="read the logs already under --out; run nothing",
    )
    args = parser.parse_args(argv)

    try:
        values = parse_values(args.values)
        fixed = parse_env_pairs(args.env, {args.lever, PRL_ENV, READS_ENV})
    except ValueError as why:
        parser.error(str(why))
    out = Path(args.out).resolve()

    if not args.summarize_only:
        if not args.prl:
            parser.error("--prl is required to run the walk")
        prl = Path(args.prl).resolve()
        if not prl.is_file():
            parser.error(f"--prl {prl} is not a file")
        out.mkdir(parents=True, exist_ok=True)
        command = shlex.split(args.cargo_prefix) + WALK_COMMAND
        exits = {}
        for value in values:
            env = dict(os.environ)
            env.update(fixed)
            env.update({PRL_ENV: str(prl), READS_ENV: args.reads, args.lever: value})
            path = log_path(out, value)
            print(f"{args.lever}={value}: running, log {path}", file=sys.stderr, flush=True)
            exits[value] = run_value(command, env, path)

    summaries = {}
    for value in values:
        path = log_path(out, value)
        code = 0 if args.summarize_only else exits[value]
        # A walk that panicked may have printed some result lines first; its
        # value is failed, not a partial total.
        summaries[value] = (
            f"exit {code}; see {path}" if code != 0 else summarize_log(args.lever, value, path)
        )
    print(format_table(args.lever, summaries))
    return 1 if any(isinstance(s, str) for s in summaries.values()) else 0


if __name__ == "__main__":
    sys.exit(main())
