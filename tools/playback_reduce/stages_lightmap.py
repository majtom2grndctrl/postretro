"""Stages mode's streaming-steps view: what each drain's bounded steps took
and how often a count, not a clock, stopped one; the lightmap drain's and the
probe drain's work outside those steps; what the budgets cut and a reset
cleared; each resource's stream wait and batches out; the pairs and probes
installed; and late block-frames."""

from .common import is_int, nearest_rank
from .stages_sh import cpu_value

# The lightmap drain's frame-thread share, less what the probes' share takes
# (`rendering_pipeline.md` §4, Streaming frame bounds: Shares).
LIGHTMAP_CPU_SHARE_NS = 1_700_000
# `ceiling_stops` for a record whose field is present and null.
NOT_STREAMED = "not_streamed"
# Per-frame integers, `drain.<name>`: what the time budgets cut, what a reset
# cleared, the block table's write runs (every merged write, installs
# included), the target units applied, and each resource's stream wait and
# batches out after the frame's drain. The lightmap counts are plain integers (0, never null); the
# probe fields are null where probes do not stream. `probe_plan_steps_ns` is a
# time in nanoseconds, not a count; it sits here because it is validated the
# same way.
COUNTS = ("lightmap_cut_pairs", "lightmap_band_cuts", "lightmap_entries_cleared",
          "lightmap_table_write_runs", "lightmap_stream_wait", "lightmap_batches_out",
          "lightmap_target_units",
          "probe_stream_wait", "probe_batches_out", "probe_plan_steps_ns", "probe_plan_cut")
# Per-label times, null where the lightmap does not stream.
TIMES = ("lightmap_steps_ns", "lightmap_phases_ns")
# Worst frames by fixed work shown with their phases.
WORST_FIXED = 5
# Per-step flag objects: a count stopped the step with work left.
CEILING_FLAGS = ("lightmap_steps_at_ceiling", "probe_plan_steps_at_ceiling")


def drain_value(row, name):
    return (row.get("drain") or {}).get(name)


def validate_lightmap(row, where, error):
    """The step and phase times are null or an object of integers; the
    ceiling flags are null or an object of booleans."""
    drain = row.get("drain") or {}
    for name in TIMES:
        times = drain.get(name)
        if times is None:
            continue
        if not isinstance(times, dict):
            raise error(f"{where}: `drain.{name}` is not an object")
        for label, value in times.items():
            if not is_int(value):
                raise error(f"{where}: `drain.{name}.{label}` is not an integer")
    for name in CEILING_FLAGS:
        stops = drain.get(name)
        if stops is None:
            continue
        if not isinstance(stops, dict):
            raise error(f"{where}: `drain.{name}` is not an object")
        for label, value in stops.items():
            if not isinstance(value, bool):
                raise error(f"{where}: `drain.{name}.{label}` is not a boolean")
    for name in COUNTS:
        value = drain.get(name)
        if value is not None and not is_int(value):
            raise error(f"{where}: `drain.{name}` is not an integer")


def figures(entries):
    """Median, p99 and worst of `(frame, value)` pairs, earliest frame on a
    tie; None when there are none."""
    if not entries:
        return None
    values = sorted(value for _, value in entries)
    frame, worst = max(entries, key=lambda entry: (entry[1], -entry[0]))
    return {"n": len(values), "median": nearest_rank(values, 50), "p99": nearest_rank(values, 99),
            "max": worst, "max_frame": frame}


def over_frames(route, value):
    entries = [(row["frame"], value(row)) for row in route]
    return [(frame, figure) for frame, figure in entries if figure is not None]


def labels(route, name):
    """The labels `drain.<name>` carries, in the record's order."""
    seen = {}
    for row in route:
        for label in drain_value(row, name) or {}:
            seen.setdefault(label, None)
    return list(seen)


def ceiling_stops(route, name):
    """Per step, the drains a count stopped it in with work left; None for a
    record without the field, NOT_STREAMED when the field is present and null
    on every row (the level's drain does not stream)."""
    steps = labels(route, name)
    if not steps:
        present = any(name in (row.get("drain") or {}) for row in route)
        return NOT_STREAMED if present else None
    return {step: sum(1 for row in route if (drain_value(row, name) or {}).get(step) is True)
            for step in steps}


def budgeted(row):
    steps = drain_value(row, "lightmap_steps_ns")
    return None if steps is None else sum(steps.values())


def fixed(row):
    """The lightmap drain's time outside its bounded steps."""
    drain, steps = cpu_value(row, "lightmap_drain"), budgeted(row)
    return None if drain is None or steps is None else drain - steps


def worst_fixed(route):
    """The frames with the most fixed work, each with its phases and the
    target units it applied; `unphased` is the fixed work no phase timed: the
    drain's own entry and exit, and the steps of a drain the device refused,
    which the record leaves out. None for a record without phases."""
    entries = []
    for row in route:
        phases, outside = drain_value(row, "lightmap_phases_ns"), fixed(row)
        if phases is not None and outside is not None:
            entries.append({"frame": row["frame"], "fixed_ns": outside, "phases_ns": phases,
                            "unphased_ns": outside - sum(phases.values()),
                            "target_units": drain_value(row, "lightmap_target_units")})
    entries.sort(key=lambda entry: (-entry["fixed_ns"], entry["frame"]))
    return entries[:WORST_FIXED] or None


def probe_fixed(row):
    """The probe drain's time outside its plan's budgeted steps."""
    drain, steps = cpu_value(row, "probe_drain"), drain_value(row, "probe_plan_steps_ns")
    return None if drain is None or steps is None else drain - steps


def stream_wait(route, items, batches):
    """A resource's stream wait after each drain: the most items waiting and
    the most batches out, each with its frame, and the frames that ended with
    a batch out; `batches` names a count, or a flag (SH's). None when no row
    carries `items`."""
    waits = figures(over_frames(route, lambda row: drain_value(row, items)))
    if waits is None:
        return None
    values = over_frames(route, lambda row: drain_value(row, batches))
    flag = any(isinstance(value, bool) for _, value in values)
    peak = None if flag else figures(values)
    return {"max": waits["max"], "max_frame": waits["max_frame"],
            "batches_max": None if peak is None else peak["max"],
            "batches_max_frame": None if peak is None else peak["max_frame"],
            "frames_with_batch_out": sum(1 for _, value in values if value)}


def count_peak(route, name):
    entries = over_frames(route, lambda row: drain_value(row, name))
    peak = figures(entries)
    if peak is None:
        return None
    return {"total": sum(value for _, value in entries), "max": peak["max"],
            "max_frame": peak["max_frame"]}


def streaming_steps(route, cpu_on):
    """The view over unmarked route rows. Times need CPU timing for the fixed
    work alone: a step is timed whether or not it is on. A step's time counts
    the drains it ran in."""
    steps = {step: figures(over_frames(
                 route, lambda row, step=step:
                 (drain_value(row, "lightmap_steps_ns") or {}).get(step) or None))
             for step in labels(route, "lightmap_steps_ns")}
    phases = {phase: figures(over_frames(
                  route, lambda row, phase=phase:
                  (drain_value(row, "lightmap_phases_ns") or {}).get(phase) or None))
              for phase in labels(route, "lightmap_phases_ns")}
    share = over_frames(route, lambda row: cpu_value(row, "lightmap_drain"))
    return {
        "lightmap_steps_ns": steps or None,
        "lightmap_budgeted_ns": figures(over_frames(route, budgeted)),
        "lightmap_fixed_ns": figures(over_frames(route, fixed)) if cpu_on else None,
        "lightmap_phases_ns": phases or None,
        "lightmap_worst_fixed": worst_fixed(route) if cpu_on else None,
        # Over the drains that applied any; None where none did, which
        # `lightmap_target_units_recorded` tells from a record without them.
        "lightmap_target_units": figures(over_frames(
            route, lambda row: drain_value(row, "lightmap_target_units") or None)),
        "lightmap_target_units_recorded": any(
            drain_value(row, "lightmap_target_units") is not None for row in route),
        "lightmap_over_share": {"share": LIGHTMAP_CPU_SHARE_NS, "timed": len(share),
                                "over": sum(1 for _, ns in share if ns > LIGHTMAP_CPU_SHARE_NS)}
        if share else None,
        "probe_drain_ns": figures(over_frames(route, lambda row: cpu_value(row, "probe_drain"))),
        # `or None`: a drain that planned no step pays no step time, and a zero
        # would drag the median and p99 toward 0.
        "probe_plan_steps_ns": figures(over_frames(
            route, lambda row: drain_value(row, "probe_plan_steps_ns") or None)),
        "probe_fixed_ns": figures(over_frames(route, probe_fixed)) if cpu_on else None,
        "lightmap_ceiling_stops": ceiling_stops(route, "lightmap_steps_at_ceiling"),
        "probe_ceiling_stops": ceiling_stops(route, "probe_plan_steps_at_ceiling"),
        "sh_ceiling_stops": ceiling_stops(route, "sh_steps_at_ceiling"),
        "cuts": {name: count_peak(route, key) for name, key in (
            ("lightmap_pairs", "lightmap_cut_pairs"),
            ("lightmap_band", "lightmap_band_cuts"),
            ("probes", "probe_plan_cut"))},
        "reset_clears": {"entries": count_peak(route, "lightmap_entries_cleared")},
        "table_write_runs": count_peak(route, "lightmap_table_write_runs"),
        "stream_wait": {
            "lightmap": stream_wait(route, "lightmap_stream_wait", "lightmap_batches_out"),
            "probes": stream_wait(route, "probe_stream_wait", "probe_batches_out"),
            "sh": stream_wait(route, "sh_waiting_clusters", "sh_batch_out")},
        "installs": {name: count_peak(route, key) for name, key in (
            ("lightmap_pairs", "lightmap_installed_pairs"),
            ("lightmap_waiters", "lightmap_waiter_pairs"),
            ("probes", "probe_installed"))},
        "late_block_frames": count_peak(route, "lightmap_late_block_frames"),
        "cpu_unavailable": None if cpu_on else "CPU timing was off",
    }


def stops_text(stops):
    if stops is None:
        return "unrecorded"
    if stops == NOT_STREAMED:
        return "did not stream"
    return ", ".join(f"{step} {count}" for step, count in stops.items())


def wait_text(wait, unit):
    if wait is None:
        return "unrecorded"
    batches = ("" if wait["batches_max"] is None else
               f", most batches out {wait['batches_max']} (frame {wait['batches_max_frame']})")
    return (f"most {unit} waiting {wait['max']} (frame {wait['max_frame']}){batches}, "
            f"{wait['frames_with_batch_out']} frames ended with a batch out")


def render_streaming_steps(view, ns_ms, table):
    out = ["Streaming steps over unmarked route rows"]
    body = []
    rows = [(f"lightmap {step}", entry)
            for step, entry in (view["lightmap_steps_ns"] or {}).items()]
    rows += [("lightmap bounded steps", view["lightmap_budgeted_ns"]),
             ("lightmap fixed work", view["lightmap_fixed_ns"])]
    rows += [(f"lightmap fixed: {phase}", entry)
             for phase, entry in (view.get("lightmap_phases_ns") or {}).items()]
    rows += [("probe_drain", view["probe_drain_ns"]),
             ("probe plan steps", view.get("probe_plan_steps_ns")),
             ("probe fixed work", view.get("probe_fixed_ns"))]
    for name, entry in rows:
        body.append([name, 0, "-", "-", "-", "-"] if entry is None else
                    [name, entry["n"], ns_ms(entry["median"]), ns_ms(entry["p99"]),
                     ns_ms(entry["max"]), entry["max_frame"]])
    out += table(["work", "drains", "median ms", "p99 ms", "max ms", "frame"], body)
    if view["cpu_unavailable"]:
        out.append(f"  stage times unavailable: {view['cpu_unavailable']}")
    share = view["lightmap_over_share"]
    if share is not None:
        out.append(f"  lightmap_drain over its {ns_ms(share['share'])} ms share: {share['over']} "
                   f"of {share['timed']} frames")
    for entry in view.get("lightmap_worst_fixed") or ():
        parts = sorted(entry["phases_ns"].items(), key=lambda part: -part[1])[:3]
        out.append(f"  lightmap fixed work, frame {entry['frame']}: {ns_ms(entry['fixed_ns'])} ms ("
                   + ", ".join(f"{phase} {ns_ms(ns)}" for phase, ns in parts)
                   + f", unphased {ns_ms(entry['unphased_ns'])}), "
                   f"{entry['target_units']} target units")
    units = view.get("lightmap_target_units")
    none = "none applied" if view.get("lightmap_target_units_recorded") else "unrecorded"
    out.append("  target units a drain that applied any: " + (none if units is None else
               f"median {units['median']}, p99 {units['p99']}, most {units['max']} "
               f"(frame {units['max_frame']}), {units['n']} drains"))
    out.append("  drains a count stopped with work left: lightmap "
               f"{stops_text(view['lightmap_ceiling_stops'])}")
    out.append("  drains a count stopped before the clock: probe plan "
               f"{stops_text(view.get('probe_ceiling_stops'))}")
    out.append("  drains a count stopped before the clock: SH "
               f"{stops_text(view['sh_ceiling_stops'])}")
    for name, key, view_key in (
            ("cut by the time budget, lightmap pairs", "lightmap_pairs", "cuts"),
            ("cut by the time budget, lightmap band pairs", "lightmap_band", "cuts"),
            ("cut by the time budget, probes", "probes", "cuts"),
            ("reset entries cleared", "entries", "reset_clears"),
            ("block table write runs, installs included", None, "table_write_runs")):
        entry = view.get(view_key) if key is None else (view.get(view_key) or {}).get(key)
        out.append(f"  {name}: " + ("unrecorded" if entry is None else
                   f"{entry['total']}, most in a frame {entry['max']} "
                   f"(frame {entry['max_frame']})"))
    # SH's wait is wider than "placed and not landed" (lightmap, probes): it also
    # counts clusters held back by the in-hand cap, a growth's sizing, returned
    # to wait, or awaiting their own eviction.
    for name, key, unit in (("lightmap", "lightmap", "pairs"), ("probes", "probes", "probes"),
                            ("SH, its own wider wait", "sh", "clusters")):
        out.append(f"  stream wait, {name}: " + wait_text(
            (view.get("stream_wait") or {}).get(key), unit))
    for name, key in (("lightmap pairs", "lightmap_pairs"),
                      ("hold waiters seated uncharged", "lightmap_waiters"), ("probes", "probes")):
        entry = view["installs"][key]
        out.append(f"  installed, {name}: " + ("unrecorded" if entry is None else
                   f"{entry['total']}, most in a frame {entry['max']} "
                   f"(frame {entry['max_frame']})"))
    late = view["late_block_frames"]
    out.append("  late block-frames: " + ("unrecorded" if late is None else
               f"{late['total']}, most in a frame {late['max']} (frame {late['max_frame']})"))
    return out
