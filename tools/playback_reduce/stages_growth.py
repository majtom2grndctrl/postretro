"""Stages mode's SH pool growth view, what a grown run reports (the growth
row of `streaming-frame-bounds--sh-pool`): each growth from its ask to its
swap, the drains it took, the dense slots and sparse rows its slices copied
and the bytes the upload thread zeroed, the worst `render_sh_drain` and the
late cluster-frames while it ran, and the GPU time of the frames that copied
and of the frames its zeroing landed in."""

from .common import nearest_rank
from .stages_sh import cpu_value, peak, sh_value


def gpu_value(row, name):
    return (row.get("gpu") or {}).get(name)


def gpu_figures(rows, name):
    """`gpu.<name>` over `rows` that carry it: count, median and worst (µs)."""
    values = [gpu_value(row, name) for row in rows]
    values = [value for value in values if value is not None]
    return {"n": len(values), "median_us": nearest_rank(values, 50),
            "max_us": max(values) if values else None}


def copied(row):
    return bool(sh_value(row, "growth_slots_copied") or sh_value(row, "growth_rows_copied"))


def segments(route):
    """Each growth's route rows, from its ask to its swap. A swap closes its
    growth before the frame's own ask opens the next, since a drain swaps
    before it places. An ask while one is open closes that one unswapped (it
    was dropped or refused); copies or zeroing with no ask seen open one (its
    ask fell on a marked row); one still open at the route's end is
    unswapped."""
    growths, current = [], None
    for row in route:
        swapped = False
        if current is None and not sh_value(row, "growth_asked") and (
                copied(row) or sh_value(row, "growth_zeroed_bytes") or sh_value(row, "grew")):
            current = {"asked_frame": None, "swap_frame": None, "rows": []}
            growths.append(current)
        if current is not None:
            current["rows"].append(row)
            if sh_value(row, "grew"):
                current["swap_frame"] = row["frame"]
                current, swapped = None, True
        if sh_value(row, "growth_asked"):
            if current is not None and not swapped:
                current["rows"].pop()
            current = {"asked_frame": row["frame"], "swap_frame": None, "rows": [row]}
            growths.append(current)
    return growths


def growth_entry(segment):
    rows = segment["rows"]
    first = segment["asked_frame"] if segment["asked_frame"] is not None else rows[0]["frame"]
    copying = [row for row in rows if copied(row)]
    zeroing = [row for row in rows if sh_value(row, "growth_zeroed_bytes")]
    timed = [row for row in rows if cpu_value(row, "render_sh_drain") is not None]
    worst = max(timed, key=lambda row: (cpu_value(row, "render_sh_drain"), -row["frame"]),
                default=None)
    late = [sh_value(row, "late_cluster_frames") for row in rows]
    return {
        "asked_frame": segment["asked_frame"],
        "first_frame": first,
        "swap_frame": segment["swap_frame"],
        # Drains from the ask to the swap: one a frame.
        "drains": None if segment["swap_frame"] is None else segment["swap_frame"] - first,
        "slots_copied": sum(sh_value(row, "growth_slots_copied") or 0 for row in rows),
        "rows_copied": sum(sh_value(row, "growth_rows_copied") or 0 for row in rows),
        "zeroed_bytes": sum(sh_value(row, "growth_zeroed_bytes") or 0 for row in rows),
        "copy_frames": len(copying),
        "zeroing_frames": len(zeroing),
        "worst_drain": None if worst is None else
            {"frame": worst["frame"], "ns": cpu_value(worst, "render_sh_drain")},
        "late_cluster_frames": sum(value or 0 for value in late),
        # The SH upload's span on frames whose slices landed, and the whole
        # frame's span on frames the zeroing landed in: the zeroing is queue
        # writes with no span of its own.
        "copy_gpu": gpu_figures(copying, "sh_upload_us"),
        "zeroing_frame_gpu": gpu_figures(zeroing, "frame_us"),
    }


def growth_summary(route):
    """Every SH pool growth over unmarked route rows, and the most slots and
    rows one frame copied. None for a record from before the growth fields."""
    if not any(sh_value(row, "grew") is not None for row in route):
        return None
    growths = [growth_entry(segment) for segment in segments(route)]
    return {"growths": growths,
            "swapped": sum(1 for growth in growths if growth["swap_frame"] is not None),
            "slots_peak": peak(route, "growth_slots_copied"),
            "rows_peak": peak(route, "growth_rows_copied")}


def render_growth(summary, ns_ms, us_ms, size_text):
    out = ["SH pool growth over unmarked route rows"]
    if summary is None:
        return out + ["  unavailable: no unmarked route row carries the growth fields"]
    if not summary["growths"]:
        return out + ["  no pool growth"]
    out.append(f"  {len(summary['growths'])} growths, {summary['swapped']} swapped")
    for growth in summary["growths"]:
        asked = ("asked on a marked row" if growth["asked_frame"] is None
                 else f"asked frame {growth['asked_frame']}")
        swap = ("not swapped" if growth["swap_frame"] is None else
                f"swapped frame {growth['swap_frame']} ({growth['drains']} drains)")
        out.append(f"  {asked}, {swap}: {growth['slots_copied']} slots and "
                   f"{growth['rows_copied']} rows copied over {growth['copy_frames']} frames, "
                   f"{size_text(growth['zeroed_bytes'])} zeroed over "
                   f"{growth['zeroing_frames']} frames")
        worst = growth["worst_drain"]
        out.append("    worst render_sh_drain "
                   + ("-" if worst is None else f"{ns_ms(worst['ns'])} ms (frame {worst['frame']})")
                   + f"; late cluster-frames {growth['late_cluster_frames']}")
        copy, zero = growth["copy_gpu"], growth["zeroing_frame_gpu"]
        out.append("    GPU: SH upload on copying frames "
                   + (f"median {us_ms(copy['median_us'])}, max {us_ms(copy['max_us'])} ms"
                      if copy["n"] else "-")
                   + "; whole frame on zeroing frames "
                   + (f"max {us_ms(zero['max_us'])} ms" if zero["n"] else "-"))
    slots, rows = summary["slots_peak"], summary["rows_peak"]
    if slots and (slots["value"] or rows["value"]):
        out.append(f"  most in one frame: {slots['value']} slots (frame {slots['frame']}), "
                   f"{rows['value']} rows (frame {rows['frame']})")
    return out
