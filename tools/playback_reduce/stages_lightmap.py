"""Stages mode's streaming-steps view: what each drain's bounded steps took
and how often a count, not a clock, stopped one; the lightmap drain's work
outside those steps; the pairs and probes installed; and late block-frames."""

from .common import is_int, nearest_rank
from .stages_sh import cpu_value

# The lightmap drain's frame-thread share (`rendering_pipeline.md` §4,
# Streaming frame bounds: Shares).
LIGHTMAP_CPU_SHARE_NS = 3_000_000
# `ceiling_stops` for a record whose field is present and null.
NOT_STREAMED = "not_streamed"


def drain_value(row, name):
    return (row.get("drain") or {}).get(name)


def validate_lightmap(row, where, error):
    """`drain.lightmap_steps_ns` is null or an object of integers; the
    ceiling flags are null or an object of booleans."""
    drain = row.get("drain") or {}
    steps = drain.get("lightmap_steps_ns")
    if steps is not None:
        if not isinstance(steps, dict):
            raise error(f"{where}: `drain.lightmap_steps_ns` is not an object")
        for label, value in steps.items():
            if not is_int(value):
                raise error(f"{where}: `drain.lightmap_steps_ns.{label}` is not an integer")
    stops = drain.get("lightmap_steps_at_ceiling")
    if stops is not None:
        if not isinstance(stops, dict):
            raise error(f"{where}: `drain.lightmap_steps_at_ceiling` is not an object")
        for label, value in stops.items():
            if not isinstance(value, bool):
                raise error(f"{where}: `drain.lightmap_steps_at_ceiling.{label}` "
                            "is not a boolean")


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
    share = over_frames(route, lambda row: cpu_value(row, "lightmap_drain"))
    return {
        "lightmap_steps_ns": steps or None,
        "lightmap_budgeted_ns": figures(over_frames(route, budgeted)),
        "lightmap_fixed_ns": figures(over_frames(route, fixed)) if cpu_on else None,
        "lightmap_over_share": {"share": LIGHTMAP_CPU_SHARE_NS, "timed": len(share),
                                "over": sum(1 for _, ns in share if ns > LIGHTMAP_CPU_SHARE_NS)}
        if share else None,
        "probe_drain_ns": figures(over_frames(route, lambda row: cpu_value(row, "probe_drain"))),
        "lightmap_ceiling_stops": ceiling_stops(route, "lightmap_steps_at_ceiling"),
        "sh_ceiling_stops": ceiling_stops(route, "sh_steps_at_ceiling"),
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


def render_streaming_steps(view, ns_ms, table):
    out = ["Streaming steps over unmarked route rows"]
    body = []
    rows = [(f"lightmap {step}", entry)
            for step, entry in (view["lightmap_steps_ns"] or {}).items()]
    rows += [("lightmap bounded steps", view["lightmap_budgeted_ns"]),
             ("lightmap fixed work", view["lightmap_fixed_ns"]),
             ("probe_drain", view["probe_drain_ns"])]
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
    out.append("  drains a count stopped with work left: lightmap "
               f"{stops_text(view['lightmap_ceiling_stops'])}")
    out.append("  drains a count stopped before the clock: SH "
               f"{stops_text(view['sh_ceiling_stops'])}")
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
