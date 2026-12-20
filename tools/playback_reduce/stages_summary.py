"""Stages mode: each CPU stage's worst frame and what its drains did, read from
a playback record alone."""

from .common import ReduceError, is_int, is_number, nearest_rank
from .record import validate_record
from .stages_budget import waiting_budget
from .stages_growth import growth_summary
from .stages_lightmap import streaming_steps, validate_lightmap
from .stages_sh import phase_summary, sh_facts, stream_summary, validate_sh
from .stages_summed import summed_worst_frames

RECORD_SCHEMA = "postretro.camera_route_playback.v2"
SUMMARY_SCHEMA = "postretro.playback_stages.v1"
# Record rows per playback window (`WINDOW_ROWS`, `playback/window.rs`). A
# window closes at the end of the frame that wrote its last row, so the next
# row, whose frame is a multiple of this, carries the close's log lines,
# telemetry and memory snapshot in its interval, unmarked.
WINDOW_ROWS = 120
WORST_ROWS = 10
RESOURCES = ("lightmap", "sh")
POOLS = ("lightmap", "mask")


def is_window_close(frame):
    return frame > 0 and frame % WINDOW_ROWS == 0


def is_unmarked_route(row):
    return row.get("phase") == "route" and not row.get("changes") and not row.get("gap")


def marks(row):
    """A row's marks, by name: its change keys, then `gap`."""
    return list(row.get("changes") or []) + (["gap"] if row.get("gap") else [])


def drain_facts(row):
    """What a frame's drains did, from its own row's `drain`. A field the
    record does not carry (a record from before it existed) reads None, never
    zero or false."""
    drain = row.get("drain") or {}
    return {
        "admitted_items": {r: drain.get(f"{r}_admitted_items") for r in RESOURCES},
        "admitted_bytes": {r: drain.get(f"{r}_admitted_bytes") for r in RESOURCES},
        "cold": {r: drain.get(f"cold_{r}") for r in RESOURCES},
        "pools": {pool: {
            # The kind shows on the frame a repack's plan takes effect; its later
            # slices read `none` with their copies.
            "repack": drain.get(f"{pool}_pool_repack"),
            # A compaction that found no copy order took effect: its search ran
            # earlier, on the planning worker, and the repack kind reads `none`
            # or `downward`.
            "compaction_failed": drain.get(f"{pool}_pool_compaction_failed"),
            # Copies recorded on this frame, not the plan's total.
            "repack_copies": drain.get(f"{pool}_pool_repack_copies"),
            # A growth spreads: `grew` marks its swap, and the copies and the
            # upload thread's zeroing land on the frames before it.
            "grew": drain.get(f"{pool}_pool_grew"),
            "growth_layers_copied": drain.get(f"{pool}_pool_growth_layers_copied"),
            "growth_layers_zeroed": drain.get(f"{pool}_pool_growth_layers_zeroed"),
        } for pool in POOLS},
        # The lightmap pools' hold: held after the frame's drain (a plan out,
        # a repack's copy slices or a growth before its swap), a repack plan
        # still out on the worker, the lightmap drains a landed plan took
        # (`lightmap_plan_frames` counts drains), and on the first batch after
        # a hold, the target changes it carried and the bytes of the waiting
        # pairs it carried outside the drain budget, installed or not.
        "hold": {
            "held": drain.get("lightmap_held"),
            "plan_in_flight": drain.get("lightmap_plan_in_flight"),
            "plan_frames": drain.get("lightmap_plan_frames"),
            "post_hold_delta": drain.get("lightmap_post_hold_delta"),
            "uncharged_bytes": drain.get("lightmap_uncharged_bytes"),
        },
        # The SH drain: what it evicted, released, staged and installed, its
        # write stream (slices landed, batches built, carried, waiting, in
        # hand, batch out), a pool growth's ask, copies, zeroing and swap, and
        # its CPU time per phase with the time outside them.
        "sh": sh_facts(row),
        # The probe lane: admitted into this frame's drain, and what landed
        # this frame, whichever frame asked.
        "probe": {key: drain.get(key) for key in (
            "probe_admitted_items", "probe_admitted_bytes", "probe_installed", "probe_evicted")},
    }


def interval_figures(rows):
    values = [row["interval_us"] for row in rows if row.get("interval_us") is not None]
    if not values:
        return {"n": 0, "median_us": None, "p99_us": None, "max_us": None}
    return {"n": len(values), "median_us": nearest_rank(values, 50),
            "p99_us": nearest_rank(values, 99), "max_us": max(values)}


def interval_of(frame, by_frame):
    """Frame `frame`'s own time: the interval on the row after it."""
    after = by_frame.get(frame + 1)
    out = {"interval_row": frame + 1, "interval_us": None,
           "window_close": is_window_close(frame + 1), "interval_row_marks": [],
           "interval_row_phase": None, "interval_note": None}
    if after is None:
        out["interval_note"] = "the record holds no row after it"
        return out
    out["interval_us"] = after.get("interval_us")
    out["interval_row_marks"] = marks(after)
    out["interval_row_phase"] = after.get("phase")
    if out["interval_us"] is None:
        out["interval_note"] = "its interval row carries no interval"
    return out


def charged_frame(row, by_frame):
    """Row k's interval is frame k - 1's time: that frame's phase, marks, CPU
    split and drain facts."""
    frame = row["frame"] - 1
    charged = by_frame.get(frame)
    if charged is None:
        return {"charged_frame": frame, "charged_phase": None, "charged_marks": [],
                "cpu_ns": None, "drain": None,
                "charged_note": "the record holds no row for the charged frame"}
    return {"charged_frame": frame, "charged_phase": charged.get("phase"),
            "charged_marks": marks(charged), "cpu_ns": charged.get("cpu_ns"),
            "drain": drain_facts(charged), "charged_note": None}


def stage_labels(rows):
    """Every CPU column the rows carry, in the record's column order."""
    labels = {}
    for row in rows:
        for label in row.get("cpu_ns") or {}:
            labels.setdefault(label, None)
    return list(labels)


def worst_frame(label, rows, by_frame):
    """The frame among `rows` with the largest `label` time, earliest on a tie."""
    best = None
    for row in rows:
        value = (row.get("cpu_ns") or {}).get(label)
        if value is not None and (best is None or value > best[1]):
            best = (row, value)
    if best is None:
        return None
    row, value = best
    entry = {"frame": row["frame"], "stage_ns": value}
    entry.update(interval_of(row["frame"], by_frame))
    entry["drain"] = drain_facts(row)
    return entry


def stage_summary(label, route, by_frame):
    ran = [row for row in route if (row.get("cpu_ns") or {}).get(label) is not None]
    if not ran:
        return {"stage": label, "ran": 0, "worst": None, "worst_without_window_close": None,
                "absent": "it ran on no unmarked route frame"}
    kept = [row for row in ran if not is_window_close(row["frame"] + 1)]
    return {"stage": label, "ran": len(ran), "absent": None,
            "worst": worst_frame(label, ran, by_frame),
            "worst_without_window_close": worst_frame(label, kept, by_frame)}


def worst_rows(rows, by_frame):
    timed = [row for row in rows if row.get("interval_us") is not None]
    timed.sort(key=lambda row: (-row["interval_us"], row["frame"]))
    out = []
    for row in timed[:WORST_ROWS]:
        entry = {"row": row["frame"], "interval_us": row["interval_us"],
                 "window_close": is_window_close(row["frame"])}
        entry.update(charged_frame(row, by_frame))
        out.append(entry)
    return out


def validate_cpu(rows):
    """Each row's CPU split and admitted bytes. The drain is checked on every
    row, CPU split or not."""
    for row in rows:
        where = f"record row {row['frame']}"
        drain = row.get("drain") or {}
        for key in ("lightmap_admitted_bytes", "sh_admitted_bytes"):
            value = drain.get(key)
            if value is not None and not is_int(value):
                raise ReduceError(f"{where}: `drain.{key}` is not an integer")
        validate_sh(row, where, ReduceError)
        validate_lightmap(row, where, ReduceError)
        cpu = row.get("cpu_ns")
        if cpu is None:
            continue
        if not isinstance(cpu, dict):
            raise ReduceError(f"{where}: `cpu_ns` is not an object")
        for label, value in cpu.items():
            if value is not None and not is_number(value):
                raise ReduceError(f"{where}: `cpu_ns.{label}` is not a number ({value!r})")


def summarize_stages(record, path=None):
    if not isinstance(record, dict):
        raise ReduceError("the record's top level is not a JSON object")
    schema = (record.get("header") or {}).get("schema")
    if schema != RECORD_SCHEMA:
        raise ReduceError(f"the record's schema is `{schema}`; stages mode reads only "
                          f"`{RECORD_SCHEMA}`")
    header, rows = validate_record(record)
    validate_cpu(rows)
    by_frame = {row["frame"]: row for row in rows}
    route = [row for row in rows if is_unmarked_route(row)]
    kept = [row for row in route if not is_window_close(row["frame"])]

    timing = header.get("cpu_timing") or {}
    cpu_on = timing.get("state") == "enabled"
    if not cpu_on:
        why = timing.get("reason") or f"CPU timing reads `{timing.get('state')}`"
        stages, unavailable = [], f"CPU timing was off ({why})"
    elif not any(row.get("cpu_ns") for row in route):
        stages, unavailable = [], "no unmarked route frame carries a CPU split"
    else:
        stages = [stage_summary(label, route, by_frame) for label in stage_labels(rows)]
        unavailable = None

    return {
        "schema": SUMMARY_SCHEMA,
        "record": {"path": None if path is None else str(path),
                   "outcome": header.get("outcome"), "abort_reason": header.get("abort_reason"),
                   "pacing": header.get("pacing"), "rows": len(rows),
                   "unmarked_route_rows": len(route),
                   "window_close_rows": len(route) - len(kept),
                   "cpu_timing": timing.get("state")},
        "intervals": {"all": interval_figures(route),
                      "without_window_close": interval_figures(kept)},
        "stages": stages,
        "stages_unavailable": unavailable,
        "worst_rows": worst_rows(route, by_frame),
        "worst_rows_without_window_close": worst_rows(kept, by_frame),
        "summed_worst": summed_worst_frames(route, kept_frames(route), cpu_on, by_frame,
                                            interval_of, drain_facts),
        "streaming_steps": streaming_steps(route, cpu_on),
        "sh_phases": phase_summary(route) if cpu_on else None,
        "sh_stream": stream_summary(route, kept_frames(route), cpu_on),
        "sh_waiting_budget": waiting_budget(route, cpu_on),
        "sh_growth": growth_summary(route),
    }


def kept_frames(route):
    """Route frames whose own interval row closes no playback window."""
    return [row for row in route if not is_window_close(row["frame"] + 1)]
