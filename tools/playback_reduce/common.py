"""Constants, the error type and small helpers every reducer module shares."""

import math
import re


APP_SCHEMA = "metal-application-intervals"
GPU_SCHEMA = "metal-gpu-intervals"
ALL_ONES = 0xFFFFFFFFFFFFFFFF

LIGHTMAP = "lightmap"
SH = "sh"
PROBE = "probe"
FRAME = "frame"
# A mark with no site on a command buffer no label names: marked GPU work the
# reducer cannot attribute to a drain or the frame encoder.
OTHER = "unattributed"
# A mark naming a site this reducer does not know: never a drain.
UNKNOWN_SITE = "unknown_site"
# The drains the report joins with the record's `drain` block. Probe batches
# are counted and kept apart: their GPU time is the row's `probe_writes_us`.
DRAINS = (LIGHTMAP, SH)
SITE_KINDS = {LIGHTMAP: LIGHTMAP, SH: SH, PROBE: PROBE, FRAME: FRAME}
KIND_LABELS = (
    (LIGHTMAP, "Streamed Lightmap Drain"),
    (SH, "Streamed SH Upload Copies"),
    (PROBE, "Streamed Probe Installs"),
    (FRAME, "Frame Encoder"),
)
# wgpu-hal's Metal backend relabels the last command buffer of every submit.
SIGNAL_LABEL = "(wgpu internal) Signal"
UNATTRIBUTED_REASON = "marked GPU work on a relabelled command buffer could not be attributed"
UNCLASSIFIED_REASON = "marked GPU work on an unrecognised command buffer could not be attributed"

# `pr-frame <k> <site>`; a mark from before the site was added has no site.
# The site is the whole next token, so `sh-mover` is never read as `sh`.
MARK = re.compile(r"pr-frame (\d+)(?: (\S+))?")
SCHEMA_NAME = re.compile(r'<schema name="([^"]+)"')
TIMESTAMP = re.compile(r"^\s*(\d+)(?:\.(\d+|N))?\s*$")
READING = re.compile(r'"(Core Clock\(MHz\)|Temperature\(C\)|Device Utilization %)"=(\d+)')

# Only these column tags are ever read, so only they are cached for refs.
CACHED_TAGS = frozenset({
    "start-time", "duration", "formatted-label", "metal-nesting-level",
    "metal-command-buffer-id", "gpu-channel-name", "metal-event-name",
})

DEFAULT_BUDGET_MS = 1000.0 / 60.0


class ReduceError(Exception):
    """A failure the CLI reports as an error and a non-zero exit."""


def union_ns(intervals):
    """Busy time of the union of (start, end) intervals."""
    total = 0
    cur_start = cur_end = None
    for start, end in sorted(intervals):
        if cur_end is None or start > cur_end:
            if cur_end is not None:
                total += cur_end - cur_start
            cur_start, cur_end = start, end
        else:
            cur_end = max(cur_end, end)
    if cur_end is not None:
        total += cur_end - cur_start
    return total


def nearest_rank(values, pct):
    if not values:
        return None
    ordered = sorted(values)
    rank = max(1, math.ceil(pct * len(ordered) / 100))
    return ordered[rank - 1]


def stats(values):
    """p50, p95 and max (nearest rank) of a list of numbers."""
    if not values:
        return {"n": 0, "p50": None, "p95": None, "max": None}
    return {
        "n": len(values),
        "p50": nearest_rank(values, 50),
        "p95": nearest_rank(values, 95),
        "max": max(values),
    }


def ranges(frames):
    """Compact `a-b, c` text for a sorted list of ints."""
    out = []
    frames = sorted(frames)
    i = 0
    while i < len(frames):
        j = i
        while j + 1 < len(frames) and frames[j + 1] == frames[j] + 1:
            j += 1
        out.append(str(frames[i]) if i == j else f"{frames[i]}-{frames[j]}")
        i = j + 1
    return ", ".join(out)


def is_int(value):
    # bool is an int subclass; it is never a frame index or a count.
    return isinstance(value, int) and not isinstance(value, bool)


def is_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def ms(value, digits=3):
    return "-" if value is None else f"{value:.{digits}f}"


def table(headers, rows, indent="  "):
    cells = [[str(c) for c in row] for row in rows]
    widths = [len(h) for h in headers]
    for row in cells:
        widths = [max(w, len(c)) for w, c in zip(widths, row)]
    out = [indent + "  ".join(h.ljust(w) for h, w in zip(headers, widths)).rstrip()]
    out.append(indent + "  ".join("-" * w for w in widths))
    for row in cells:
        out.append(indent + "  ".join(c.ljust(w) for c, w in zip(row, widths)).rstrip())
    return out
