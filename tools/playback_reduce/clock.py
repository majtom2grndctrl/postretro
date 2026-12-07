"""The GPU clock: `ioreg` polls joined to the trace by wall time."""

import statistics

from .common import READING, TIMESTAMP
from .trace_input import join_key


def parse_ioreg(text):
    """Polls: [{'t': seconds, 'whole_seconds': bool, 'clock': [...], ...}]."""
    polls = []
    current = None
    for line in text.splitlines():
        stamp = TIMESTAMP.match(line)
        if stamp:
            whole = stamp.group(2) in (None, "N")
            t = float(stamp.group(1)) if whole else float(f"{stamp.group(1)}.{stamp.group(2)}")
            current = {"t": t, "whole_seconds": whole, "clock": [], "temp": [], "util": []}
            polls.append(current)
            continue
        if current is None:
            continue
        for name, value in READING.findall(line):
            key = {"Core Clock(MHz)": "clock", "Temperature(C)": "temp",
                   "Device Utilization %": "util"}[name]
            current[key].append(int(value))
    return polls


def clock_unrecorded(header):
    source = (header or {}).get("gpu_clock")
    named = ("the record names no clock" if source is None
             else f"the record names the clock `{source}`")
    why = f"no --ioreg poll given; {named}"
    return {"state": "unrecorded", "reason": why, "text": f"GPU clock: unrecorded ({why})"}


def clock_summary(polls, window=None, scope=None):
    """The clock over polls inside `window` (epoch seconds), or every poll."""
    if window is not None:
        lo, hi = window
        chosen = [p for p in polls
                  if (lo - (1.0 if p["whole_seconds"] else 0.0)) <= p["t"] <= hi]
    else:
        chosen = list(polls)
    readings = [c for p in chosen for c in p["clock"] if c > 0]
    recorded_polls = sum(1 for p in chosen if any(c > 0 for c in p["clock"]))
    scope = scope or "the trace's matched route span"
    if not readings:
        why = f"no non-zero Core Clock reading in {len(chosen)} poll(s) over {scope}"
        return {"state": "unrecorded", "reason": why, "polls": len(chosen),
                "text": f"GPU clock: unrecorded ({why})"}
    median = statistics.median(readings)
    temps = [t for p in chosen for t in p["temp"]]
    utils = [u for p in chosen for u in p["util"]]
    out = {
        "state": "recorded",
        "scope": scope,
        "median_mhz": median,
        "min_mhz": min(readings),
        "max_mhz": max(readings),
        "readings": len(readings),
        "polls": len(chosen),
        "unrecorded_polls": len(chosen) - recorded_polls,
        "temperature_max_c": max(temps) if temps else None,
        "utilization_median_pct": statistics.median(utils) if utils else None,
    }
    out["text"] = (f"GPU clock: median {median:g} MHz (min {out['min_mhz']}, max {out['max_mhz']}; "
                   f"{len(readings)} readings from {recorded_polls} polls"
                   f"{', ' + str(out['unrecorded_polls']) + ' unrecorded' if out['unrecorded_polls'] else ''}"
                   f") over {scope}")
    return out


def route_span_ns(summary, gpu, marks):
    """Trace-time span of the matched, measured route frames' marked work."""
    frames = {f["frame"] for f in summary["frames"]
              if f["matched"] and f["phase"] == "route" and not f["changes"] and not f["gap"]}
    starts, ends = [], []
    for m in marks:
        if m["frame"] in frames:
            starts.append(m["start"])
            ends.append(m["end"])
            ends += [e for _, e, _ in gpu.get(join_key(m), ())]
    if not starts:
        return None
    return min(starts), max(ends)
