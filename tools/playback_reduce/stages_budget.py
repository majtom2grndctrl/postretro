"""Stages mode's waiting-budget view, what a replay of the SH drain's waiting
budget reports (AC 67 of `streaming-frame-bounds--sh-pool`): lateness as a
player sees it (the longest wait while mandatory, late cluster-frames in
total and the longest unbroken run of frames drawing a late cluster), the
longest mandatory wait counted whole, how high the drain's time budget peaked
and how long it stayed raised, frames where the two streaming drains together
passed their shared 4 ms, and frames where SH's GPU upload passed its 0.5 ms
share."""

from .common import nearest_rank
from .stages_sh import cpu_value, peak, sh_value

# The lightmap and SH drains' shared frame-thread ceiling, and SH's GPU share
# of a frame (`rendering_pipeline.md` §4, Streaming frame bounds: Shares).
DRAINS_CPU_CEILING_NS = 4_000_000
SH_GPU_SHARE_US = 500
# How many of the worst frames over a ceiling are listed.
WORST_LISTED = 10


def raised_runs(route):
    """Runs of consecutive route frames whose SH drain ran a raised budget:
    the longest, with its first and last frame, the number of runs and the
    raised drains in all. A frame whose budget reads null or not raised, or a
    gap in the frame numbers (a marked row left out), ends a run."""
    runs, current, previous = [], None, None
    for row in route:
        raised = sh_value(row, "budget_raised") is True
        contiguous = previous is not None and row["frame"] == previous + 1
        if raised and current is not None and contiguous:
            current["last_frame"] = row["frame"]
            current["drains"] += 1
        elif raised:
            current = {"first_frame": row["frame"], "last_frame": row["frame"], "drains": 1}
            runs.append(current)
        else:
            current = None
        previous = row["frame"]
    longest = max(runs, key=lambda run: (run["drains"], -run["first_frame"]), default=None)
    return {"runs": len(runs), "raised_drains": sum(run["drains"] for run in runs),
            "longest": longest}


def wait_peak(route, name):
    """The largest `drain.sh_<name>` wait with the budget in force on its
    frame; None when no row carries it."""
    wait = peak(route, name)
    if wait is not None:
        row = next(row for row in route if row["frame"] == wait["frame"])
        wait["budget_ns"] = sh_value(row, "budget_ns")
        wait["budget_raised"] = sh_value(row, "budget_raised")
    return wait


def budget_summary(route):
    """The budget's peak and landing peak, how long it stayed raised, and the
    longest mandatory wait, whole and while mandatory, each with the budget
    in force on its frame. None for a record from before the budget's row
    fields; the wait while mandatory reads None for one from before its
    field."""
    if not any(sh_value(row, "budget_ns") is not None for row in route):
        return None
    return {"drains": sum(1 for row in route if sh_value(row, "budget_ns") is not None),
            "peak": peak(route, "budget_ns"),
            "landing_peak": peak(route, "landing_bound_bytes"),
            "raised": raised_runs(route),
            "longest_mandatory_wait": wait_peak(route, "longest_mandatory_wait_drains"),
            "longest_wait_while_mandatory":
                wait_peak(route, "longest_wait_while_mandatory_drains")}


def lateness(route):
    """Late cluster-frames as a player sees them: their total over the route
    (`drain.sh_late_cluster_frames` summed), and the longest unbroken run of
    frames with any, its length and first frame. A frame with none, or a gap
    in the frame numbers (a marked row left out), ends a run. None when no
    row carries the field."""
    if not any(sh_value(row, "late_cluster_frames") is not None for row in route):
        return None
    total, longest, current, previous = 0, None, None, None
    for row in route:
        late = sh_value(row, "late_cluster_frames") or 0
        total += late
        contiguous = previous is not None and row["frame"] == previous + 1
        if late > 0 and current is not None and contiguous:
            current["frames"] += 1
        elif late > 0:
            current = {"first_frame": row["frame"], "frames": 1}
        else:
            current = None
        if current is not None and (longest is None or current["frames"] > longest["frames"]):
            longest = dict(current)
        previous = row["frame"]
    return {"late_cluster_frames": total, "longest_run": longest}


def over(rows, value, ceiling):
    """Rows whose `value` passes `ceiling`: their count among the rows that
    carry it, the median and largest amount over, and the worst few by it."""
    carried = [(row, value(row)) for row in rows]
    carried = [(row, figure) for row, figure in carried if figure is not None]
    passing = [(row, figure) for row, figure in carried if figure > ceiling]
    passing.sort(key=lambda pair: (-pair[1], pair[0]["frame"]))
    amounts = [figure - ceiling for _, figure in passing]
    return {"ceiling": ceiling, "carried": len(carried), "over": len(passing),
            "median_over": nearest_rank(sorted(amounts), 50) if amounts else None,
            "max_over": amounts[0] if amounts else None,
            "worst": [{"frame": row["frame"], "value": figure, "over": figure - ceiling}
                      for row, figure in passing[:WORST_LISTED]]}


def drains_cpu(row):
    lightmap, sh = cpu_value(row, "lightmap_drain"), cpu_value(row, "render_sh_drain")
    if lightmap is None and sh is None:
        return None
    return (lightmap or 0) + (sh or 0)


def sh_gpu(row):
    return (row.get("gpu") or {}).get("sh_upload_us")


def waiting_budget(route, cpu_on):
    """The waiting budget's figures over unmarked route rows. The 4 ms test
    needs CPU timing, the 0.5 ms one GPU timing; each reads unavailable
    without it."""
    gpu = over(route, sh_gpu, SH_GPU_SHARE_US)
    return {
        "budget": budget_summary(route),
        "lateness": lateness(route),
        "drains_over_cpu_ceiling": over(route, drains_cpu, DRAINS_CPU_CEILING_NS)
        if cpu_on else None,
        "sh_gpu_over_share": gpu if gpu["carried"] else None,
        "cpu_unavailable": None if cpu_on else "CPU timing was off",
        "gpu_unavailable": None if gpu["carried"] else
            "no unmarked route row carries an SH upload GPU span",
    }


def render_wait(name, wait, ns_ms):
    if wait is None:
        return f"  {name}: -"
    state = ("raised" if wait["budget_raised"] else "base") \
        if wait["budget_ns"] is not None else "unlimited"
    return (f"  {name}: {wait['value']} drains (frame {wait['frame']}),"
            f" budget {ns_ms(wait['budget_ns'])} ms {state} then")


def render_lateness(late):
    if late is None:
        return ["  late cluster-frames: unrecorded",
                "  longest late run: unrecorded"]
    run = late["longest_run"]
    return [f"  late cluster-frames: {late['late_cluster_frames']}",
            "  longest late run: " + ("-" if run is None else
                                      f"{run['frames']} frames (from frame {run['first_frame']})")]


def render_waiting_budget(summary, ns_ms, us_ms, size_text):
    out = ["SH waiting budget over unmarked route rows"]
    budget = summary["budget"]
    if budget is None:
        out.append("  budget: unrecorded (a record from before the budget's fields)")
    else:
        out.append(render_wait("longest wait while mandatory",
                               budget["longest_wait_while_mandatory"], ns_ms))
    out.extend(render_lateness(summary["lateness"]))
    if budget is not None:
        out.append(render_wait("longest mandatory wait", budget["longest_mandatory_wait"],
                               ns_ms))
        top, landing = budget["peak"], budget["landing_peak"]
        out.append(f"  budget peak: {ns_ms(top['value'])} ms (frame {top['frame']}); landing "
                   "bound peak: " + ("-" if landing is None else
                                     f"{size_text(landing['value'])} (frame {landing['frame']})"))
        raised = budget["raised"]
        longest = raised["longest"]
        out.append(f"  raised: {raised['raised_drains']} of {budget['drains']} drains in "
                   f"{raised['runs']} runs"
                   + ("" if longest is None else
                      f"; longest {longest['drains']} drains (frames "
                      f"{longest['first_frame']}..{longest['last_frame']})"))
    for key, why, name, to_ms in (
            ("drains_over_cpu_ceiling", "cpu_unavailable",
             "lightmap_drain + render_sh_drain over", ns_ms),
            ("sh_gpu_over_share", "gpu_unavailable", "SH GPU upload over", us_ms)):
        figures = summary[key]
        if figures is None:
            out.append(f"  {name} its ceiling: unavailable: {summary[why]}")
            continue
        line = (f"  {name} {to_ms(figures['ceiling'])} ms: {figures['over']} of "
                f"{figures['carried']} frames")
        if figures["over"]:
            line += (f", over by median {to_ms(figures['median_over'])} ms, max "
                     f"{to_ms(figures['max_over'])} ms; worst: "
                     + ", ".join(f"frame {entry['frame']} {to_ms(entry['value'])} ms"
                                 for entry in figures["worst"]))
        out.append(line)
    return out
