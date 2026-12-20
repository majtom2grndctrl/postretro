"""The join: a record's frames against the trace's marks, per frame and per run."""

from .clock import clock_unrecorded
from .common import (
    DEFAULT_BUDGET_MS, DRAINS, FRAME, LIGHTMAP, OTHER, PROBE, SH, UNATTRIBUTED_REASON,
    UNCLASSIFIED_REASON, UNKNOWN_SITE, ReduceError, ranges, stats, union_ns,
)
from .record import validate_record
from .trace_input import join_key, names_encoder


def row_marks(row):
    """(changes, gap, recorded) — a minimal record carries no marks."""
    if "changes" not in row and "gap" not in row:
        return [], False, False
    return list(row.get("changes") or []), bool(row.get("gap")), True


def flag(drain, key):
    """A drain flag: True, False, or None when the record lacks it."""
    if not isinstance(drain, dict) or key not in drain:
        return None
    value = drain[key]
    return None if value is None else bool(value)


def admitted(drain, resource):
    if not isinstance(drain, dict):
        return None
    return drain.get(f"{resource}_admitted_items")


# Fields whose count above zero means the resource's drain submitted GPU work
# on this frame: its batch landed, whichever frame admitted its items. A
# lightmap batch also submits for repack copies and growth layers, with no pair
# installed. The first field of each is the one a record from before the
# landed counts lacks.
LANDED_FIELDS = {
    LIGHTMAP: ("lightmap_installed_pairs", "lightmap_pool_repack_copies",
               "lightmap_pool_growth_layers_copied"),
    SH: ("sh_slices_landed",),
}


def expects_encoder(drain, resource):
    """Whether the record says the frame submitted this resource's drain work.
    Items admitted on frame k are submitted on k + 1 or later, so a record
    that carries the landed fields is judged on those; a record without them
    falls back to its admitted items."""
    if not isinstance(drain, dict):
        return False
    fields = LANDED_FIELDS[resource]
    # The first field names the record generation: an older record lacks it.
    if fields[0] in drain:
        for f in fields:
            value = drain.get(f)
            if isinstance(value, (int, float)) and not isinstance(value, bool) and value > 0:
                return True
        return False
    return bool(admitted(drain, resource))


def drain_encoders(marks, resource=None):
    """A frame's marked drain encoders, of one resource or both. A mark on a
    command buffer row names no encoder, so it is never one of them."""
    kinds = DRAINS if resource is None else (resource,)
    return [m for m in marks if m["kind"] in kinds and names_encoder(m)]


def unattributed_encoders(marks):
    """A frame's marked encoders no site or label attributes."""
    return [m for m in marks if m["kind"] == OTHER and names_encoder(m)]


def unattributed_work(marks, gpu):
    """A frame's marked-but-unattributed GPU work, or None when it has none.
    `gpu_us` is the union of its GPU rows, None when an encoder has none."""
    encs = unattributed_encoders(marks)
    if not encs:
        return None
    intervals = []
    no_row = 0
    for m in encs:
        rows = gpu.get(join_key(m))
        if rows:
            intervals += [(s, e) for s, e, _ in rows]
        else:
            no_row += 1
    relabelled = sum(1 for m in encs if m["relabelled"])
    return {
        "encoders": len(encs),
        "relabelled": relabelled,
        "no_gpu_row": no_row,
        "gpu_us": None if no_row else union_ns(intervals) / 1000.0,
        "reason": UNATTRIBUTED_REASON if relabelled == len(encs) else UNCLASSIFIED_REASON,
    }


def frame_drains(frame, marks_of, gpu, drain):
    """Per-resource drain state for a matched frame.

    Marked work the reducer cannot attribute may belong to either drain, so
    it makes both resources and the total read `missing`, never a partial
    number. Each missing entry carries `causes`: `no_encoder` (landed
    work, no encoder) and `no_gpu_row` leave the drain's GPU end unknown;
    `unattributed` leaves only its split unknown. A drain's GPU rows are its
    marked command buffers' rows, every encoder of each."""
    marks = marks_of.get(frame, ())
    unattributed = unattributed_work(marks, gpu)
    out = {}
    own_reasons = []
    intervals_all = []
    for resource in DRAINS:
        encs = drain_encoders(marks, resource)
        reasons, causes = [], []
        if not encs and expects_encoder(drain, resource):
            reasons.append("record landed work, trace holds no encoder")
            causes.append("no_encoder")
            own_reasons.append(f"{resource}: {reasons[-1]}")
        intervals = []
        missing = 0
        for key in sorted({join_key(m) for m in encs}):
            rows = gpu.get(key)
            if not rows:
                missing += 1
            else:
                intervals += [(s, e) for s, e, _ in rows]
        if missing:
            reasons.append(f"{missing} marked command buffer(s) with no GPU row")
            causes.append("no_gpu_row")
            own_reasons.append(f"{resource}: {reasons[-1]}")
        if unattributed is not None:
            reasons.append(unattributed["reason"])
            causes.append("unattributed")
        if reasons:
            out[resource] = {"state": "missing", "encoders": len(encs), "gpu_us": None,
                             "reason": "; ".join(reasons), "causes": causes}
        elif encs:
            out[resource] = {"state": "measured", "encoders": len(encs),
                             "gpu_us": union_ns(intervals) / 1000.0}
            intervals_all += intervals
        else:
            out[resource] = {"state": "none", "encoders": 0, "gpu_us": None}
    missing = [r for r in DRAINS if out[r]["state"] == "missing"]
    if missing:
        if unattributed is not None:
            own_reasons.append(unattributed["reason"])
        causes = sorted({c for r in missing for c in out[r]["causes"]})
        total = {"state": "missing", "gpu_us": None, "reason": "; ".join(own_reasons),
                 "causes": causes}
    elif any(out[r]["state"] == "measured" for r in DRAINS):
        total = {"state": "measured", "gpu_us": union_ns(intervals_all) / 1000.0}
    else:
        total = {"state": "none", "gpu_us": None}
    out["total"] = total
    return out, unattributed


def drain_gpu_by_frame(marks_of, gpu):
    """Per trace frame with a marked drain or unattributed encoder: the latest
    end of their GPU rows (None when they have none), the drains' busy µs,
    and how many of their joins have no GPU row, so their end is unknown."""
    out = {}
    for frame, marks in marks_of.items():
        drains = {join_key(m) for m in drain_encoders(marks)}
        others = {join_key(m) for m in unattributed_encoders(marks)}
        encs = [(key, True) for key in sorted(drains)] + [(key, False) for key in sorted(others)]
        if not encs:
            continue
        intervals, busy = [], []
        no_row = 0
        for key, is_drain in encs:
            rows = gpu.get(key)
            if rows:
                intervals += [(s, e) for s, e, _ in rows]
                if is_drain:
                    busy += [(s, e) for s, e, _ in rows]
            else:
                no_row += 1
        out[frame] = {
            "end": max(e for _, e in intervals) if intervals else None,
            "busy_us": union_ns(busy) / 1000.0,
            "no_gpu_row": no_row,
        }
    return out


def frame_spans(marks):
    """Per trace frame: the earliest start and latest end, in trace ns, of its
    marked app rows and their command buffer rows. Frame k encodes them all
    after its own start and before frame k + 1's."""
    spans = {}
    for m in marks:
        lo, hi = m["start"], m["end"]
        if m["buffer_start"] is not None:
            lo = min(lo, m["buffer_start"])
            hi = max(hi, m["buffer_end"])
        current = spans.get(m["frame"])
        spans[m["frame"]] = (lo, hi) if current is None else (min(current[0], lo),
                                                              max(current[1], hi))
    return spans


def start_bounds(k, interval_us, spans):
    """(L, U): trace-ns bounds on S(k - 1), frame k - 1's start, for row k.

    With S(j) <= the earliest of frame j's rows and S(j + 1) >= the latest
    end of frame j's rows, and S(k) - S(k - 1) = interval_k:
    U = min(earliest(k - 1), earliest(k) - interval_k) and
    L = max(latest(k - 2), latest(k - 1) - interval_k). The record stores the
    interval truncated to the microsecond, so L takes one microsecond more.
    Either bound is None when the trace gives none."""
    interval_ns = interval_us * 1000
    lower, upper = [], []
    if k - 2 in spans:
        lower.append(spans[k - 2][1])
    if k - 1 in spans:
        lower.append(spans[k - 1][1] - interval_ns - 1000)
        upper.append(spans[k - 1][0])
    if k in spans:
        upper.append(spans[k][0] - interval_ns)
    return (max(lower) if lower else None, min(upper) if upper else None)


def reduce_run(record, marks, gpu, budget_ms=DEFAULT_BUDGET_MS, clock=None):
    header, rows = validate_record(record)
    if not rows:
        raise ReduceError("the record holds no rows")
    marks_of = {}
    for m in marks:
        marks_of.setdefault(m["frame"], []).append(m)
    record_frames = {row["frame"] for row in rows}
    first_frame = min(record_frames)
    # A mark on a frame encoder's command buffer row counts here: it places
    # the frame encoder in the trace even though it joins no GPU row.
    fe_start = {}
    for f, ms in marks_of.items():
        starts = [m["start"] for m in ms if m["kind"] == FRAME]
        if starts:
            fe_start[f] = min(starts)
    fe_frames = set(fe_start)

    phase_of = {row["frame"]: row.get("phase") for row in rows}
    last_marked = max(marks_of) if marks_of else None
    covered = {}
    for frame in sorted(record_frames):
        previous = frame - 1
        covered[frame] = (frame == first_frame or previous in fe_frames
                          or (phase_of.get(previous) == "no_draw" and covered.get(previous, False)))

    def matched(frame):
        if not covered[frame]:
            return False
        if phase_of.get(frame) == "no_draw":
            return last_marked is not None and last_marked > frame
        return frame in fe_frames

    def is_covered(frame):
        # A trace frame with no record row is covered when the trace holds
        # its predecessor's frame encoder.
        if frame in covered:
            return covered[frame]
        return frame - 1 in fe_frames

    frames = []
    for row in rows:
        frame = row["frame"]
        changes, gap, marks_recorded = row_marks(row)
        drain = row.get("drain")
        entry = {
            "frame": frame,
            "phase": row.get("phase"),
            "pose": row.get("pose"),
            "route_time_s": row.get("route_time_s"),
            "interval_us": row.get("interval_us"),
            "changes": changes,
            "gap": gap,
            "marks_recorded": marks_recorded,
            "cold": flag(drain, "cold"),
            "cold_lightmap": flag(drain, "cold_lightmap"),
            "cold_sh": flag(drain, "cold_sh"),
            "pool_grew": flag(drain, "pool_grew"),
            "matched": matched(frame),
        }
        if entry["matched"]:
            entry["drains"], entry["unattributed"] = frame_drains(frame, marks_of, gpu, drain)
            entry["frame_encoder_ns"] = fe_start.get(frame)
        else:
            entry["drains"] = entry["unattributed"] = None
        frames.append(entry)

    if not any(f["matched"] for f in frames):
        if not marks:
            raise ReduceError("the trace holds no `pr-frame` mark")
        raise ReduceError(
            f"no record frame matches a frame mark: the trace marks frames "
            f"{ranges(sorted(marks_of))}, the record holds frames {ranges(sorted(record_frames))}")

    def measured(f):
        return f["phase"] == "route" and not f["changes"] and not f["gap"]

    route = [f for f in frames if f["phase"] == "route"]
    route_matched = [f for f in route if f["matched"]]
    route_measured = [f for f in route_matched if measured(f)]

    def intervals_of(group):
        return [f["interval_us"] / 1000.0 for f in group if f["interval_us"] is not None]

    def interval_block(group):
        values = intervals_of(group)
        block = stats(values)
        block["rows"] = len(group)
        block["over_budget"] = sum(1 for v in values if v > budget_ms) if values else None
        return block

    apart = {}
    for name, pick in (
        ("hold", lambda f: f["phase"] == "hold"),
        ("no_draw", lambda f: f["phase"] == "no_draw"),
        ("marked", lambda f: f["phase"] == "route" and (f["changes"] or f["gap"])),
    ):
        group = [f for f in frames if pick(f)]
        block = interval_block([f for f in group if f["matched"]])
        block["rows"] = len(group)
        block["matched"] = sum(1 for f in group if f["matched"])
        drained = [f["drains"]["total"] for f in group
                   if f["matched"] and f["drains"]["total"]["state"] != "none"]
        block["drain_gpu"] = stats([d["gpu_us"] / 1000.0 for d in drained
                                    if d["state"] == "measured"])
        block["drain_gpu"]["missing"] = sum(1 for d in drained if d["state"] == "missing")
        apart[name] = block
    marked_rows = [f for f in route if f["changes"] or f["gap"]]
    change_counts = {}
    for f in marked_rows:
        for kind in f["changes"]:
            change_counts[kind] = change_counts.get(kind, 0) + 1
    apart["marked"]["changes"] = change_counts
    apart["marked"]["gaps"] = sum(1 for f in marked_rows if f["gap"])

    drain_block = drain_summary(route_measured)
    charge = over_budget_charge(frames, route_measured, budget_ms * 1000.0, marks_of,
                                frame_spans(marks), drain_gpu_by_frame(marks_of, gpu),
                                is_covered, unseen_drains(rows, marks_of))

    unmatched_route = [f["frame"] for f in route if not f["matched"]]
    unmatched_hold = [f["frame"] for f in frames if f["phase"] == "hold" and not f["matched"]]
    marks_unrecorded = sum(1 for f in frames if not f["marks_recorded"])
    trace_only = sorted(set(marks_of) - record_frames)
    unknown_sites = {}
    for m in marks:
        if m["kind"] == UNKNOWN_SITE:
            unknown_sites[m["site"]] = unknown_sites.get(m["site"], 0) + 1

    return {
        "record": {
            "schema": header.get("schema"),
            "pacing": header.get("pacing"),
            "present_mode": header.get("present_mode"),
            "cap": header.get("cap"),
            "outcome": header.get("outcome"),
            "hold_frames": header.get("hold_frames"),
            "adapter": (header.get("machine") or {}).get("adapter") or header.get("adapter"),
            # null when the record names no clock (it predates the field).
            "gpu_clock": header.get("gpu_clock"),
            "rows": len(rows),
            "phases": {p: sum(1 for f in frames if f["phase"] == p)
                       for p in ("hold", "route", "no_draw")},
            "marks_unrecorded_rows": marks_unrecorded,
        },
        "trace": {
            "marked_frames": len(marks_of),
            "first_marked": min(marks_of) if marks_of else None,
            "last_marked": max(marks_of) if marks_of else None,
            "marked_encoders": {k: sum(1 for m in marks if m["kind"] == k)
                                for k in (LIGHTMAP, SH, PROBE, FRAME, OTHER)},
            "marks_with_site": sum(1 for m in marks if m["site"]),
            # Marks naming a site the reducer does not know, per site name.
            "unknown_site_marks": sum(unknown_sites.values()),
            "unknown_sites": unknown_sites,
            "marks": len(marks),
            "marked_frames_without_record_row": len(trace_only),
        },
        "budget_ms": budget_ms,
        "gpu_clock": clock or clock_unrecorded(header),
        "join": {
            "route_rows": len(route),
            "route_matched": len(route_matched),
            "route_unmatched": len(unmatched_route),
            "route_unmatched_frames": ranges(unmatched_route),
            "hold_unmatched": len(unmatched_hold),
        },
        "route": interval_block(route_measured),
        "route_record_wide": interval_block([f for f in route if measured(f)]),
        "apart": apart,
        "drain_gpu": drain_block,
        "unattributed": unattributed_summary(frames),
        "over_budget_charge": charge,
        "frames": frames,
    }


def unattributed_summary(frames):
    """Matched frames' marked-but-unattributed GPU work, every phase."""
    hit = [f for f in frames if f["matched"] and f["unattributed"] is not None]
    known = [f["unattributed"]["gpu_us"] / 1000.0 for f in hit
             if f["unattributed"]["gpu_us"] is not None]
    return {
        "frames": len(hit),
        "frame_list": ranges(f["frame"] for f in hit),
        "encoders": sum(f["unattributed"]["encoders"] for f in hit),
        "relabelled": sum(f["unattributed"]["relabelled"] for f in hit),
        "gpu_ms_sum": sum(known) if known else None,
        "gpu_ms_max": max(known) if known else None,
        # Frames with an unattributed encoder that has no GPU row.
        "gpu_missing": len(hit) - len(known),
    }


def unseen_drains(rows, marks_of):
    """Record frames inside the trace's marked span that landed work for a
    drain the trace holds no encoder for, matched or not: their drain ran,
    but its GPU end is unknown."""
    if not marks_of:
        return set()
    first, last = min(marks_of), max(marks_of)
    out = set()
    for row in rows:
        frame = row["frame"]
        if not first <= frame <= last:
            continue
        marks = marks_of.get(frame, ())
        if any(expects_encoder(row.get("drain"), r) and not drain_encoders(marks, r)
               for r in DRAINS):
            out.add(frame)
    return out


def drain_category(frame, resource=None):
    """warm, cold, growth or unknown for a drain frame (cold and growth may both hold)."""
    cold = frame["cold"] if resource is None else frame[f"cold_{resource}"]
    growth = frame["pool_grew"] if resource in (None, LIGHTMAP) else False
    if cold is None or growth is None:
        return ["unknown"]
    cats = []
    if cold:
        cats.append("cold")
    if growth:
        cats.append("growth")
    return cats or ["warm"]


def drain_summary(route_measured):
    out = {"missing": {}, "resources": {}, "categories": {}}
    for resource in DRAINS + ("total",):
        drained = [f for f in route_measured if f["drains"][resource]["state"] != "none"]
        known = [f for f in drained if f["drains"][resource]["state"] == "measured"]
        out["missing"][resource] = len(drained) - len(known)
        values = [f["drains"][resource]["gpu_us"] / 1000.0 for f in known]
        block = stats(values)
        block["total"] = sum(values) if values else None
        block["encoders"] = sum(f["drains"][resource].get("encoders", 0) for f in known) \
            if resource != "total" else None
        out["resources"][resource] = block
        cats = {}
        for f in known:
            for cat in drain_category(f, None if resource == "total" else resource):
                cats.setdefault(cat, []).append(f["drains"][resource]["gpu_us"] / 1000.0)
        out["categories"][resource] = {
            cat: stats(cats.get(cat, []))
            for cat in ("warm", "cold", "growth", "unknown")
            if not (resource == SH and cat == "growth")
        }
    return out


def stretch_starts(frames, marks_of, is_covered):
    """Per frame, the first frame of the covered stretch that ends at it, or
    None when it is not covered. Every frame in a stretch has all its drains
    in the trace."""
    known = set(marks_of) | {f["frame"] for f in frames}
    out = {}
    start = None
    for frame in range(min(known), max(known) + 1):
        if is_covered(frame):
            start = frame if start is None else start
        else:
            start = None
        out[frame] = start
    return out


def own_drain(by_frame, k):
    """Row k's own charge, frame k - 1's drain: (state, ms, reason)."""
    previous = by_frame.get(k - 1)
    if previous is None:
        return "missing", None, f"frame {k - 1} has no record row"
    if not previous["matched"]:
        return "missing", None, f"frame {k - 1} is not matched in the trace"
    total = previous["drains"]["total"]
    if total["state"] == "missing":
        return "missing", None, f"frame {k - 1}'s drain is missing ({total['reason']})"
    if total["state"] == "none":
        return "none", 0.0, None
    return "measured", total["gpu_us"] / 1000.0, None


# Why an in-flight reading is blank, per earlier frame j.
CAUSE_TEXT = {
    "end_unknown": "frame {j}'s drain end is unknown",
    "time_unknown": "frame {j}'s drain was in flight, its GPU time unknown",
    "possible": "frame {j}'s drain may have been in flight",
    "uncovered": "frame {j} opens the trace's covered stretch, so an earlier drain may be "
                 "missing from the trace",
    "not_covered": "frame {j} is not covered, so an earlier drain may be missing from the trace",
}


def over_budget_charge(frames, route_measured, budget_us, marks_of, spans, drain_gpu,
                       is_covered, unseen):
    by_frame = {f["frame"]: f for f in frames}
    stretch = stretch_starts(frames, marks_of, is_covered)
    # A drain's GPU end is unknown when a joined command buffer or encoder has
    # no GPU row, or when the record landed work the trace holds no
    # encoder for (`unseen`, matched frames or not).
    end_unknown = {j for j, d in drain_gpu.items() if d["no_gpu_row"]} | set(unseen)
    candidates = sorted(set(drain_gpu) | end_unknown)
    frames_out = []
    for f in route_measured:
        interval = f["interval_us"]
        if interval is None or interval <= budget_us:
            continue
        k = f["frame"]
        own_state, own_ms, own_reason = own_drain(by_frame, k)
        lower, upper = start_bounds(k, interval, spans)
        in_flight, possible, partial, causes = [], [], [], []
        for j in candidates:
            if j >= k - 1:
                break
            entry = by_frame.get(j)
            if j in end_unknown:
                partial.append(j)
                causes.append(("end_unknown", j))
                continue
            end = drain_gpu[j]["end"]
            if lower is not None and end <= lower:
                continue
            if upper is None or end <= upper:
                possible.append(j)
                causes.append(("possible", j))
            elif (entry is not None and entry["matched"]
                  and entry["drains"]["total"]["state"] == "measured"):
                in_flight.append((j, drain_gpu[j]["busy_us"] / 1000.0))
            else:
                partial.append(j)
                causes.append(("time_unknown", j))
        first = stretch.get(k - 1)
        if first is None:
            causes.append(("not_covered", k - 1))
        else:
            seen_from = min((spans[g][0] for g in range(first, k + 1) if g in spans),
                            default=None)
            # S(k - 1) may precede the stretch's first marked row, so a drain
            # of a frame before the stretch may be in flight unseen.
            if lower is None or seen_from is None or lower < seen_from:
                causes.append(("uncovered", first))
        in_flight_reason = "; ".join(CAUSE_TEXT[c].format(j=j) for c, j in causes) or None
        in_flight_ms = None if causes else sum(ms for _, ms in in_flight)
        frames_out.append({
            "frame": k,
            "interval_ms": interval / 1000.0,
            "own_frame": k - 1,
            "own_state": own_state,
            "own_ms": own_ms,
            "own_reason": own_reason,
            # Bounds on frame k - 1's start, in trace ns.
            "start_lower_ns": lower,
            "start_upper_ns": upper,
            "in_flight_frames": [j for j, _ in in_flight],
            "in_flight_possible_frames": possible,
            "in_flight_partial_frames": partial,
            "in_flight_causes": [{"cause": c, "frame": j} for c, j in causes],
            "in_flight_reason": in_flight_reason,
            "own_plus_in_flight_ms": None if own_ms is None or in_flight_ms is None
            else own_ms + in_flight_ms,
        })

    blanked = {}
    for f in frames_out:
        for cause in f["in_flight_causes"]:
            blanked.setdefault((cause["cause"], cause["frame"]), []).append(f["frame"])
    blanked_by = [{"cause": c, "frame": j, "text": CAUSE_TEXT[c].format(j=j), "rows": len(rows),
                   "row_frames": ranges(rows)}
                  for (c, j), rows in sorted(blanked.items(), key=lambda kv: (-len(kv[1]),
                                                                             kv[0][1]))]
    return {
        "over_budget": len(frames_out),
        "with_own_drain": sum(1 for f in frames_out if f["own_ms"]),
        # Known drains only: own, or one known to be in flight.
        "with_own_or_in_flight_drain": sum(1 for f in frames_out
                                           if f["own_ms"] or f["in_flight_frames"]),
        # A drain that may have been in flight, or was with its time unknown.
        "with_possible_in_flight_drain": sum(
            1 for f in frames_out
            if f["in_flight_possible_frames"] or f["in_flight_partial_frames"]),
        # Known to have none: own reads 0 and the in-flight reading is whole.
        "with_no_drain": sum(1 for f in frames_out if f["own_state"] == "none"
                             and f["in_flight_reason"] is None and not f["in_flight_frames"]),
        "own_missing": sum(1 for f in frames_out if f["own_ms"] is None),
        "in_flight_missing": sum(1 for f in frames_out if f["in_flight_reason"] is not None),
        "in_flight_blanked_by": blanked_by,
        "frames": frames_out,
    }
