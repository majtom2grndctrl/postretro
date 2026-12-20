"""Stages mode's command line and text summary."""

import argparse
import json
import sys
from pathlib import Path

from .common import ReduceError, table
from .stages_budget import render_waiting_budget
from .stages_growth import render_growth
from .stages_lightmap import render_streaming_steps
from .stages_sh import (render_phase_summary, render_sh_worst_phases, render_stream,
                        sh_facts_text)
from .stages_summed import render_summed
from .stages_summary import POOLS, WINDOW_ROWS, summarize_stages

# The charged frame's columns the worst-rows table shows; the JSON carries its
# whole split.
ROW_STAGES = ("total", "work", "lightmap_drain", "lightmap_residency", "probe_drain",
              "render_sh_drain")
# Aggregates and the vsync wait never name a frame's largest stage.
NOT_A_STAGE = frozenset({"total", "work", "wait", "wait_acquire", "wait_present",
                         "unattributed"})


def reduce_stages(record_path):
    with Path(record_path).open(encoding="utf-8") as handle:
        record = json.load(handle)
    return summarize_stages(record, record_path)


def us_ms(value):
    return "-" if value is None else f"{value / 1000:.3f}"


def ns_ms(value):
    return "-" if value is None else f"{value / 1e6:.3f}"


def size_text(value):
    if value is None:
        return "?"
    if value < 1024:
        return f"{value} B"
    if value < 1 << 20:
        return f"{value / 1024:.1f} KiB"
    return f"{value / (1 << 20):.1f} MiB"


def pool_text(pool, facts):
    """One pool's repack and growth, or None when it did neither.

    A repack kind of `none` with copies is a later slice of a spread repack,
    whose kind shows on the frame its plan took effect: it reads `slice` with
    its copies. A field the record lacks, as one from before it existed, reads
    `?`: the whole pool when it lacks both the repack kind and the growth flag,
    `repack ?` when it lacks the kind, and `zeroed ?` beside a growth when it
    lacks the zeroed layers."""
    if facts["repack"] is None and facts["grew"] is None:
        return f"{pool} pool ?"
    parts = ["compaction failed"] if facts["compaction_failed"] else []
    if facts["repack"] is None:
        parts.append("repack ?")
    elif facts["repack"] != "none":
        parts.append(f"{facts['repack']} x{facts['repack_copies']}")
    elif facts["repack_copies"]:
        parts.append(f"slice x{facts['repack_copies']}")
    # A spread growth copies and zeroes layers on the frames before its swap,
    # so a frame shows them whether or not it grew.
    layers = facts["growth_layers_copied"]
    zeroed = facts.get("growth_layers_zeroed")
    growth = [f"{layers} layers copied"] if layers else []
    if zeroed is None and (layers or facts["grew"]):
        growth.append("zeroed ?")
    elif zeroed:
        growth.append(f"{zeroed} zeroed")
    if facts["grew"]:
        parts.append("grew" + (f" ({', '.join(growth)})" if growth else ""))
    elif growth:
        parts.append("growing (" + ", ".join(growth) + ")")
    return f"{pool} pool " + ", ".join(parts) if parts else None


# Each hold field: its name when the record lacks it, and its text when set.
HOLD_FIELDS = (
    ("held", "held", lambda value: "held"),
    ("plan_in_flight", "plan in flight", lambda value: "plan in flight"),
    # `lightmap_plan_frames` counts lightmap drains, not frames.
    ("plan_frames", "plan drains", lambda value: f"plan landed after {value} drains"),
    ("post_hold_delta", "post-hold delta", lambda value: f"post-hold delta {value}"),
    ("uncharged_bytes", "uncharged", lambda value: f"uncharged {size_text(value)}"),
)


def hold_text(hold):
    """The lightmap pools' hold on one frame, or None when nothing held. A
    field the record lacks reads `?`: `lm hold ?` when it lacks them all, as a
    record from before the hold fields does."""
    if hold is None or all(value is None for value in hold.values()):
        return "lm hold ?"
    parts = []
    for key, name, text in HOLD_FIELDS:
        value = hold.get(key)
        if value is None:
            parts.append(f"{name} ?")
        elif value:
            parts.append(text(value))
    return "lm " + ", ".join(parts) if parts else None


def probe_text(probe):
    """The probe lane's counts, or None when the record has none or all are 0."""
    if not probe or all(value is None for value in probe.values()):
        return None
    if not any(probe.values()):
        return None
    items, size = probe["probe_admitted_items"], probe["probe_admitted_bytes"]
    return (f"probe {items if items is not None else '?'}/{size_text(size)}, "
            f"installed {probe['probe_installed'] or 0}, evicted {probe['probe_evicted'] or 0}")


def facts_text(facts):
    """A frame's drain facts on one line; `?` is a field the record lacks."""
    if facts is None:
        return "-"
    items, sizes = facts["admitted_items"], facts["admitted_bytes"]
    admitted = [f"{name} {items[resource] if items[resource] is not None else '?'}"
                f"/{size_text(sizes[resource])}"
                for resource, name in (("lightmap", "lm"), ("sh", "sh"))]
    parts = [", ".join(admitted)]
    parts += [text for text in (pool_text(pool, facts["pools"][pool]) for pool in POOLS) if text]
    hold = hold_text(facts.get("hold"))
    if hold:
        parts.append(hold)
    sh = sh_facts_text(facts["sh"], size_text) if "sh" in facts else None
    if sh:
        parts.append(sh)
    probe = probe_text(facts.get("probe"))
    if probe:
        parts.append(probe)
    cold = [resource for resource, flag in facts["cold"].items() if flag]
    if cold:
        parts.append("cold " + "+".join(cold))
    return "; ".join(parts)


def close_text(flag):
    return "close" if flag else ""


def interval_cell(entry):
    if entry["interval_us"] is None:
        return f"- ({entry['interval_note']})"
    flags = entry["interval_row_marks"] + (
        [] if entry["interval_row_phase"] in (None, "route") else [entry["interval_row_phase"]])
    return us_ms(entry["interval_us"]) + (f" ({', '.join(flags)})" if flags else "")


def largest_stage(cpu):
    stages = [(value, label) for label, value in (cpu or {}).items()
              if value is not None and label not in NOT_A_STAGE]
    if not stages:
        return "-"
    value, label = max(stages)
    return f"{label} {ns_ms(value)}"


def worst_rows_table(rows):
    body = []
    for entry in rows:
        cpu = entry["cpu_ns"] or {}
        charged = str(entry["charged_frame"])
        if entry["charged_phase"] not in (None, "route"):
            charged += f" ({entry['charged_phase']})"
        if entry["charged_marks"]:
            charged += f" [{', '.join(entry['charged_marks'])}]"
        body.append([entry["row"], us_ms(entry["interval_us"]), close_text(entry["window_close"]),
                     charged] + [ns_ms(cpu.get(label)) for label in ROW_STAGES]
                    + [largest_stage(cpu), facts_text(entry["drain"])])
    return table(["row", "interval ms", "close", "charged frame"]
                 + [f"{label} ms" for label in ROW_STAGES]
                 + ["largest stage ms", "charged frame's drains"], body)


def render_stages_text(s):
    out = []
    record = s["record"]
    out.append(f"Camera-route playback stages: {record['path']}")
    outcome = record["outcome"] or "unwritten"
    if record["abort_reason"]:
        outcome += f" ({record['abort_reason']})"
    out.append(f"  record: {outcome}, {record['pacing']}, {record['rows']} rows, "
               f"{record['unmarked_route_rows']} unmarked route rows, "
               f"CPU timing {record['cpu_timing']}")
    out.append("  Row k's interval runs from frame k-1's start to frame k's: it is frame k-1's "
               "time. A row's CPU split and drain facts are its own frame's.")
    out.append(f"  Window-close rows (frame a multiple of {WINDOW_ROWS}) carry the playback "
               "window's log lines, telemetry and memory snapshot in their interval, unmarked: "
               f"{record['window_close_rows']} of the unmarked route rows.")
    out.append("")

    out.append("Intervals over unmarked route rows (ms)")
    body = [[name, f["n"], us_ms(f["median_us"]), us_ms(f["p99_us"]), us_ms(f["max_us"])]
            for name, f in (("all", s["intervals"]["all"]),
                            ("without window-close rows", s["intervals"]["without_window_close"]))]
    out += table(["rows", "n", "median", "p99", "max"], body)
    out.append("")

    out.append("Worst unmarked route frame per CPU stage")
    if s["stages_unavailable"]:
        out.append(f"  unavailable: {s['stages_unavailable']}")
    else:
        body, moved = [], []
        for stage in s["stages"]:
            worst = stage["worst"]
            if worst is None:
                body.append([stage["stage"], 0, "-", "-", "-", "-", "", stage["absent"]])
                continue
            body.append([stage["stage"], stage["ran"], worst["frame"], ns_ms(worst["stage_ns"]),
                         worst["interval_row"], interval_cell(worst),
                         close_text(worst["window_close"]), facts_text(worst["drain"])])
            kept = stage["worst_without_window_close"]
            if worst["window_close"]:
                moved.append([stage["stage"]] + (
                    ["-", "-", "-", "-", "every frame it ran has a window-close interval row"]
                    if kept is None else
                    [kept["frame"], ns_ms(kept["stage_ns"]), kept["interval_row"],
                     interval_cell(kept), facts_text(kept["drain"])]))
        out += table(["stage", "ran", "frame", "stage ms", "interval row", "interval ms",
                      "close", "frame's drains"], body)
        if moved:
            out.append("")
            out.append("  Stages whose worst frame has a window-close interval row, worst "
                       "without them:")
            out += table(["stage", "frame", "stage ms", "interval row", "interval ms",
                          "frame's drains"], moved, indent="    ")
        out.append("")
        sh_stage = next((stage for stage in s["stages"] if stage["stage"] == "render_sh_drain"),
                        None)
        out += render_sh_worst_phases(sh_stage, ns_ms, table)
    out.append("")

    out += render_summed(s["summed_worst"], ns_ms, us_ms, interval_cell, facts_text, size_text,
                         table)
    out.append("")
    out += render_streaming_steps(s["streaming_steps"], ns_ms, table)
    out.append("")
    if not s["stages_unavailable"]:
        out += render_phase_summary(s["sh_phases"], ns_ms, table)
        out.append("")
    out += render_stream(s["sh_stream"], ns_ms, size_text, table)
    out.append("")
    out += render_waiting_budget(s["sh_waiting_budget"], ns_ms, us_ms, size_text)
    out.append("")
    out += render_growth(s["sh_growth"], ns_ms, us_ms, size_text)
    out.append("")

    out.append(f"{len(s['worst_rows'])} worst intervals, each charged to the frame before")
    out += worst_rows_table(s["worst_rows"])
    if s["worst_rows"] != s["worst_rows_without_window_close"]:
        out.append("")
        out.append(f"{len(s['worst_rows_without_window_close'])} worst intervals, "
                   "window-close rows left out")
        out += worst_rows_table(s["worst_rows_without_window_close"])
    return "\n".join(out) + "\n"


def stages_main(argv):
    parser = argparse.ArgumentParser(
        prog="playback_trace_reduce.py stages",
        description="Each CPU stage's worst unmarked route frame and what its drains did, "
                    "and the run's worst frame intervals, from a camera-route playback "
                    "record alone.")
    parser.add_argument("--record", type=Path, required=True, help="playback record JSON")
    parser.add_argument("--json", action="store_true", help="print the summary as JSON")
    args = parser.parse_args(argv)
    try:
        summary = reduce_stages(args.record)
    except (ReduceError, OSError, ValueError) as err:
        print(f"playback_trace_reduce stages: error: {err}", file=sys.stderr)
        return 2
    if args.json:
        json.dump(summary, sys.stdout, indent=2)
        sys.stdout.write("\n")
    else:
        sys.stdout.write(render_stages_text(summary))
    return 0
