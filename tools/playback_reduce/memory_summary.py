"""Memory mode's summary: what used GPU and host memory over a playback run.

Every figure is read from the run's memory window snapshots (and the verb's OS
samples), never recomputed from anything else. A figure the snapshot reports
unavailable stays unavailable with its reason; it never reads 0.
"""

from .common import is_int, nearest_rank
from .memory_input import SPAN_BEFORE_FIRST_ROW, SPAN_WINDOW, argv_route

SUMMARY_SCHEMA = "postretro.memory_summary.v1"
# `index.md` §1.1: a loaded level's resident GPU memory fits 2 GB, read here as
# 2 GiB. A fact the summary states, never a failure.
TARGET_BYTES = 2 * 1024 ** 3
TARGET_TEXT = "index.md §1.1's 2 GB VRAM target, read as 2 GiB (2,147,483,648 bytes)"
LOWER_BOUND = ("Route peaks are lower bounds on the map's worst camera cell: the route "
               "stood in some cells from some poses, and the worst cell may be one it never "
               "reached.")
SAMPLES_LABEL = "outside the ledger: the verb's own OS samples only"
NO_SAMPLES = "no --samples given"
NO_SNAPSHOT = "no window in this group holds a snapshot"


def bytes_of(total):
    """A total's signed bytes, or None when it reports unavailable."""
    amount = (total or {}).get("amount")
    if isinstance(amount, dict) and "bytes" in amount:
        return amount["bytes"]
    return None


def reason_of(total):
    amount = (total or {}).get("amount")
    if isinstance(amount, dict) and isinstance(amount.get("unavailable"), dict):
        return amount["unavailable"].get("reason") or "unavailable, no reason given"
    return "no total"


def p50(values):
    return nearest_rank(values, 50)


def family_bytes(snapshot):
    """Bytes held per family at the snapshot, every lifetime, pending-free
    included. A family with no row holds nothing: the ledger is complete."""
    out = {}
    for row in snapshot.get("families") or []:
        name = row.get("family")
        out[name] = out.get(name, 0) + (row.get("live_bytes") or 0) \
            + (row.get("pending_free_bytes") or 0)
    return out


def family_peaks(snapshot):
    peaks = snapshot.get("peaks") or {}
    return {peak.get("family"): peak.get("bytes") or 0 for peak in peaks.get("families") or []}


def unmarked_after(windows):
    """Per window index, whether a later window holds an unmarked route row.

    A mid-run change marks every row from the first it touches on, so an
    unmarked route row after a window's marks proves those marks were gaps."""
    out, seen = {}, False
    for window in reversed(windows):
        if window["span"] != SPAN_WINDOW:
            continue
        out[window["window_index"]] = seen
        if (window["measured_route_rows"] or 0) > 0:
            seen = True
    return out


def classify(windows, read_from):
    """Sort the run's span windows into the route and the groups reported apart.

    From the first window holding a mid-run change (a change-marked row, or a
    pawn life-state change or teleport its event names), every later window is
    apart. Before that, a window holding no route row is apart. A gap sets
    nothing apart: it marks a frame interval, not memory.

    From events, `playback_window` counts marked route rows without telling a
    change from a gap. Marks with an unmarked route row in some later window
    were gaps, since a change marks every later row: that window stays where
    its rows put it, and is named. Marks no unmarked row follows may be a
    change, so every window from there on is set apart.

    Returns (groups, first change or None, windows whose marks were gaps)."""
    groups = {"route": [], "no_route_row": [], "after_change": [], "rows_unknown": []}
    changed, gaps = None, []
    proven_gaps = unmarked_after(windows) if read_from == "events" else {}
    for window in windows:
        if window["span"] != SPAN_WINDOW:
            continue
        what = []
        pawn = sorted({change for entry in window["life_states"]
                       for change in (entry.get("changes") or [])})
        if pawn:
            what.append("pawn " + ", ".join(pawn))
        if read_from == "record" and window["changes"]:
            what.append("marked " + ", ".join(window["changes"]))
        marked = window["marked_route_rows"] if read_from == "events" else None
        if marked and proven_gaps.get(window["window_index"]):
            if changed is None:
                gaps.append({"window_index": window["window_index"],
                             "marked_route_rows": marked})
        elif marked:
            what.append(f"{marked} marked route row(s) that no unmarked route row follows: a "
                        "mid-run change, or gaps to the run's end, which playback_window events "
                        "do not tell apart")
        if changed is None and what:
            changed = {"window_index": window["window_index"],
                       "first_frame": window["first_frame"], "what": what}
        if changed is not None:
            groups["after_change"].append(window)
        elif window["route_rows"] is None:
            groups["rows_unknown"].append(window)
        elif window["route_rows"] == 0:
            groups["no_route_row"].append(window)
        else:
            groups["route"].append(window)
    return groups, changed, gaps


def snapshots_of(windows):
    return [w["snapshot"] for w in windows if w["snapshot"] is not None]


def without_snapshot(windows):
    return [{"window_index": w["window_index"], "reason": w["reason"] or "no snapshot"}
            for w in windows if w["snapshot"] is None]


def frames_of(windows):
    if not windows:
        return None
    return [windows[0]["first_frame"], windows[-1]["last_frame"]]


def ledger_block(snaps):
    values = [bytes_of(s.get("ledger_total")) for s in snaps]
    values = [v for v in values if v is not None]
    peaks = [(s.get("peaks") or {}).get("total_bytes") for s in snaps]
    peaks = [p for p in peaks if p is not None]
    last = snaps[-1].get("ledger_total") if snaps else None
    return {
        "p50_bytes": p50(values),
        "peak_bytes": max(peaks) if peaks else None,
        "source": (last or {}).get("source"),
        "scope": (last or {}).get("scope"),
        "meaning": "requested bytes, never driver memory",
    }


def families_block(snaps):
    names = set()
    for s in snaps:
        names.update(family_bytes(s))
        names.update(family_peaks(s))
    out = []
    for name in names:
        at_close = [family_bytes(s).get(name, 0) for s in snaps]
        peak = max(max(family_peaks(s).get(name, 0), family_bytes(s).get(name, 0))
                   for s in snaps)
        out.append({"family": name, "p50_bytes": p50(at_close), "peak_bytes": peak})
    out.sort(key=lambda f: (-f["peak_bytes"], f["family"]))
    return out


def swapchain_block(snaps):
    rows = [s.get("swapchain") or {} for s in snaps]
    derived = [row for row in rows if row.get("state") == "derived"]
    values = [row.get("bytes") or 0 for row in derived]
    reasons = sorted({row.get("reason") or "no swapchain row"
                      for row in rows if row.get("state") != "derived"})
    return {"p50_bytes": p50(values), "max_at_close_bytes": max(values) if values else None,
            "windows_derived": len(derived), "absent_reasons": reasons,
            "image_count_assumed": derived[-1].get("image_count_assumed") if derived else None}


def host_rows_block(snaps, build_profile):
    keys = []
    for s in snaps:
        for row in s.get("host_rows") or []:
            key = (row.get("owner"), row.get("name"))
            if key not in keys:
                keys.append(key)
    out = []
    for owner, name in keys:
        values = [sum(r.get("reserved_bytes") or 0 for r in s.get("host_rows") or []
                      if (r.get("owner"), r.get("name")) == (owner, name)) for s in snaps]
        out.append({"owner": owner, "name": name, "p50_bytes": p50(values),
                    "max_at_close_bytes": max(values), "build_profile": build_profile})
    out.sort(key=lambda r: (-r["max_at_close_bytes"], r["owner"] or "", r["name"] or ""))
    return out


def pool_key(pool):
    ident = pool.get("pool") or {}
    return (ident.get("kind"), ident.get("section"))


def room_summary(room):
    """A row's free room without its run listing."""
    if not isinstance(room, dict):
        return None
    return {k: v for k, v in room.items() if k not in ("runs", "listed_all")}


SPARE_NOTE = ("the spare layer a repack moves through: never free and never live, so it "
              "holds no slack")


def room_layout(row):
    room = row.get("room")
    return room.get("layout") if isinstance(room, dict) else None


def held_room(row):
    """Room a layered part holds for demand not yet placed: not free, so
    never slack. Other layouts hold none."""
    room = row.get("room")
    if room_layout(row) == "layers" and is_int(room.get("held_room_bytes")):
        return room["held_room_bytes"]
    return 0


def slack_figures(rows):
    """A part's slack at its last window and its least slack over every
    window, in the pool's own physical bytes.

    Slack is capacity less live less held room. The least slack takes each
    window's tighter reading: capacity less high-water, or less live and held
    room at the close. A spare part has none. A window with no high-water is
    left out of the least slack and counted, never read as 0."""
    last = rows[-1]
    if room_layout(last) == "spare":
        return {"slack_bytes": None, "slack_min_bytes": None, "slack_note": SPARE_NOTE}
    capacity = last.get("capacity_bytes") or 0
    least = [(r.get("capacity_bytes") or 0)
             - max(r["high_water_bytes"], (r.get("live_bytes") or 0) + held_room(r))
             for r in rows if is_int(r.get("high_water_bytes"))]
    return {
        "slack_bytes": capacity - (last.get("live_bytes") or 0) - held_room(last),
        "slack_min_bytes": min(least) if least else None,
        "slack_note": None,
    }


def pools_block(windows):
    """Per pool and part, over `windows` (each holding a snapshot). A part's
    last figures are read at the last window that lists it, named, so a pool
    gone from later windows never reads as the group's last window."""
    order, seen = [], {}
    for window in windows:
        for pool in window["snapshot"].get("pools") or []:
            key = pool_key(pool)
            if key not in seen:
                seen[key] = []
                order.append(key)
            seen[key].append((window["window_index"], pool))
    last_index = windows[-1]["window_index"] if windows else None
    out = []
    for key in order:
        entries = seen[key]
        pools = [pool for _, pool in entries]
        parts, part_order = {}, []
        for index, pool in entries:
            for row in pool.get("rows") or []:
                part = row.get("part")
                if part not in parts:
                    parts[part] = []
                    part_order.append(part)
                parts[part].append((index, row))
        part_blocks = []
        for part in part_order:
            rows = [row for _, row in parts[part]]
            at_index, last = parts[part][-1]
            high_waters = [r["high_water_bytes"] for r in rows
                           if is_int(r.get("high_water_bytes"))]
            block = {
                "part": part,
                "windows": len(rows),
                "at_window_index": at_index,
                "at_last_window": at_index == last_index,
                "capacity_bytes": last.get("capacity_bytes"),
                "capacity_max_bytes": max(r.get("capacity_bytes") or 0 for r in rows),
                "live_p50_bytes": p50([r.get("live_bytes") or 0 for r in rows]),
                "live_bytes": last.get("live_bytes"),
                "reserved_bytes": last.get("reserved_bytes"),
                "high_water_max_bytes": max(high_waters) if high_waters else None,
                "high_water_missing_windows": len(rows) - len(high_waters),
                "mandatory": last.get("mandatory"),
                "room": room_summary(last.get("room")),
            }
            block.update(slack_figures(rows))
            part_blocks.append(block)
        out.append({
            "pool": pools[-1].get("pool"),
            "family": pools[-1].get("family"),
            "windows": len(pools),
            "parts": part_blocks,
            "retiring_max_bytes": max(p.get("retiring_bytes") or 0 for p in pools),
            "footprint_high_water_max_bytes": max(p.get("footprint_high_water_bytes") or 0
                                                  for p in pools),
        })
    return out


def signed_block(values, reasons):
    """p50 and range of signed bytes, with the reasons for windows that had none."""
    counts = {}
    for reason in reasons:
        counts[reason] = counts.get(reason, 0) + 1
    return {
        "state": "available" if values else "unavailable",
        "windows_available": len(values),
        "p50_bytes": p50(values),
        "min_bytes": min(values) if values else None,
        "max_bytes": max(values) if values else None,
        "unavailable": [{"reason": r, "windows": n} for r, n in sorted(counts.items())],
    }


def device_unattributed_block(snaps):
    values, reasons = [], [] if snaps else [NO_SNAPSHOT]
    for s in snaps:
        total = (s.get("unattributed") or {}).get("total")
        value = bytes_of(total)
        if value is None:
            reasons.append(reason_of(total))
        else:
            values.append(value)
    block = signed_block(values, reasons)
    last = (snaps[-1].get("unattributed") or {}) if snaps else {}
    block["source"] = (last.get("total") or {}).get("source")
    block["scope"] = (last.get("total") or {}).get("scope")
    block["covers"] = last.get("covers") or []
    return block


def independent_block(snaps):
    by_kind, order = {}, []
    for s in snaps:
        for total in s.get("independent_totals") or []:
            kind = ((total.get("source") or {}).get("kind"))
            if kind not in by_kind:
                by_kind[kind] = {"values": [], "reasons": [], "last": total}
                order.append(kind)
            entry = by_kind[kind]
            entry["last"] = total
            value = bytes_of(total)
            if value is None:
                entry["reasons"].append(reason_of(total))
            else:
                entry["values"].append(value)
    out = []
    for kind in order:
        entry = by_kind[kind]
        block = signed_block(entry["values"], entry["reasons"])
        block["max_at_close_bytes"] = block.pop("max_bytes")
        block.pop("min_bytes")
        block["source"] = entry["last"].get("source")
        block["scope"] = entry["last"].get("scope")
        out.append(block)
    return out


def pairing_reach(point, unix_ms):
    """How far from `unix_ms` the point's reading may have been taken: the
    farther end of its query when the point carries one, else its stamp."""
    stamp, _, _, query = point
    if query is None:
        return abs(stamp - unix_ms)
    return max(abs(query[0] - unix_ms), abs(query[1] - unix_ms))


def nearest_sample(points, unix_ms):
    """The point with bytes nearest `unix_ms` by its reach, as (reach_ms,
    bytes, query or None), or None."""
    best = None
    for point in points:
        if point[1] is None:
            continue
        reach = pairing_reach(point, unix_ms)
        if best is None or reach < best[0]:
            best = (reach, point[1], point[3])
    return best


def unpaired_reason(name, nearest, unix_ms, cadence_ms):
    """Why a snapshot found no sample within one cadence, naming the gap."""
    reach, _, query = nearest
    if query is None:
        return (f"the nearest `{name}` sample is {reach} ms from the snapshot, past the "
                f"series' {cadence_ms} ms cadence")
    return (f"the nearest `{name}` sample's query ran from {query[0] - unix_ms:+} to "
            f"{query[1] - unix_ms:+} ms of the snapshot; its far end, {reach} ms away, lies "
            f"past the series' {cadence_ms} ms cadence")


def host_unattributed_block(windows, samples, build_profile):
    """Per process series that feeds it: the process total less every
    declared host row, each snapshot paired with its series' nearest sample.
    A sample pairs only when its whole query lies within one cadence of the
    snapshot (its stamp, for a point naming no query). A farther sample
    leaves that snapshot unavailable, naming the gap."""
    if samples is None:
        return [{"state": "unavailable", "reason": NO_SAMPLES, "build_profile": build_profile}]
    feeding = [(name, s) for name, s in samples["series"].items()
               if s["feeds_host_unattributed"]]
    if not feeding:
        left_out = [name for name, s in samples["series"].items() if s["extent"] == "process"]
        reason = "the samples declare no process series that feeds host unattributed"
        if left_out:
            reason += f" ({', '.join(left_out)} declare they do not)"
        return [{"state": "unavailable", "reason": reason, "build_profile": build_profile}]
    out = []
    for name, series in feeding:
        cadence = series["cadence_ms"]
        values, totals, grouped, unpaired = [], [], [], []
        for window in windows:
            snapshot = window["snapshot"]
            if snapshot is None:
                continue
            nearest = nearest_sample(series["points"], snapshot["unix_ms"])
            if nearest is None:
                why = (f"series `{name}` holds no sample with bytes"
                       + (f" ({series['points'][-1][2]})" if series["points"] else ""))
                group = why
            elif nearest[0] > cadence:
                why = unpaired_reason(name, nearest, snapshot["unix_ms"], cadence)
                group = f"the nearest sample lay past the {cadence} ms cadence"
            else:
                held = sum(r.get("reserved_bytes") or 0 for r in snapshot.get("host_rows") or [])
                values.append(nearest[1] - held)
                totals.append(nearest[1])
                continue
            grouped.append(group)
            unpaired.append({"window_index": window["window_index"], "reason": why})
        if not any(window["snapshot"] is not None for window in windows):
            grouped.append(NO_SNAPSHOT)
        # Each unpaired window names its own gap below; the counts group them.
        block = signed_block(values, grouped)
        block.update({
            "series": name,
            "source": series["source"],
            "scope": {"extent": "process", "platform": series.get("platform"),
                      "build_profile": build_profile},
            "includes": series["includes"],
            "cadence_ms": cadence,
            "process_total_p50_bytes": p50(totals),
            "unpaired_windows": unpaired,
            "meaning": "the process total less every declared host row",
        })
        out.append(block)
    return out


def group_block(windows, samples, build_profile):
    snaps = snapshots_of(windows)
    return {
        "windows": len(windows),
        "window_indices": [w["window_index"] for w in windows],
        "frames": frames_of(windows),
        "without_snapshot": without_snapshot(windows),
        "ledger_total": ledger_block(snaps),
        "families": families_block(snaps),
        "swapchain": swapchain_block(snaps),
        "host_rows": host_rows_block(snaps, build_profile),
        "pools": pools_block([w for w in windows if w["snapshot"] is not None]),
        "independent_totals": independent_block(snaps),
        "unattributed": {
            "device": device_unattributed_block(snaps),
            "host": host_unattributed_block(windows, samples, build_profile),
        },
    }


def apart_block(windows):
    snaps = snapshots_of(windows)
    peaks = [(s.get("peaks") or {}).get("total_bytes") for s in snaps]
    peaks = [p for p in peaks if p is not None]
    return {
        "windows": len(windows),
        "window_indices": [w["window_index"] for w in windows],
        "frames": frames_of(windows),
        "without_snapshot": without_snapshot(windows),
        "ledger_peak_bytes": max(peaks) if peaks else None,
        "families": families_block(snaps),
    }


def before_first_row_block(windows):
    spans = [w for w in windows if w["span"] == SPAN_BEFORE_FIRST_ROW]
    if not spans:
        return None
    snaps = snapshots_of(spans)
    peaks = [(s.get("peaks") or {}).get("total_bytes") for s in snaps]
    peaks = [p for p in peaks if p is not None]
    return {
        "named": "load and Settling, before the run's first record row; never a route peak",
        "ledger_peak_bytes": max(peaks) if peaks else None,
        "families": families_block(snaps),
        "without_snapshot": without_snapshot(spans),
        "life_states": [e for w in spans for e in w["life_states"]],
    }


def build_block(header, windows):
    profile = None
    for window in windows:
        scope = ((window["snapshot"] or {}).get("ledger_total") or {}).get("scope") or {}
        if scope.get("build_profile"):
            profile = scope["build_profile"]
            break
    cargo = ((header or {}).get("build") or {}).get("profile")
    if profile == "debug_assertions":
        statement = ("This engine was built with debug assertions: its host figures (host rows, "
                     "process totals, host unattributed) are not a release engine's.")
    elif profile == "no_debug_assertions":
        statement = "This engine was built without debug assertions."
    else:
        statement = "The build profile is unknown: no snapshot names one."
    return {"build_profile": profile, "cargo_profile": cargo, "statement": statement}


def target_block(route):
    peak = route["ledger_total"]["peak_bytes"]
    if peak is None:
        if not route["windows"]:
            why = "The route has no windows: each was set apart, as named below"
        elif len(route["without_snapshot"]) == route["windows"]:
            why = "No route window holds a snapshot"
        else:
            why = "No route window's snapshot names a ledger peak"
        return {"bytes": TARGET_BYTES, "reads": TARGET_TEXT, "ledger_peak_bytes": None,
                "ledger_peak_less_target_bytes": None,
                "statement": f"{why}, so the route has no ledger peak to set beside the "
                             "target."}
    difference = peak - TARGET_BYTES
    side = "over" if difference > 0 else "within"
    return {
        "bytes": TARGET_BYTES,
        "reads": TARGET_TEXT,
        "ledger_peak_bytes": peak,
        "ledger_peak_less_target_bytes": difference,
        "statement": (f"The route's ledger peak, {mib(peak)} of requested GPU bytes, is {side} "
                      f"the 2 GiB target by {mib(abs(difference))}. Reported as a fact, never "
                      "a failure."),
    }


def mib(value):
    return "-" if value is None else f"{value / (1024 * 1024):,.2f} MiB"


def after_last_window_block(selected, samples, build_profile):
    """A run read from its events (killed, or ended without publishing its
    record, a mid-route panic among them): the time from its last memory
    window event to its end, covered only by the verb's samples, labelled as
    outside the ledger. The end is its run_end event when it wrote one, else
    the kill the verb's samples saw."""
    if selected["read_from"] != "events":
        return None
    last = selected["windows"][-1]
    start = (last["snapshot"] or {}).get("unix_ms") or last["event_unix_ms"]
    end, end_from = None, None
    ended_by = "run_end" if selected["run_end"] is not None else "kill"
    if selected.get("run_end_unix_ms") is not None:
        end = selected["run_end_unix_ms"]
        end_from = f"its run_end event ({selected['run_end'].get('reason')!r})"
    elif samples is not None and samples["process_end"] is not None:
        end, end_from = samples["process_end"]["unix_ms"], "the verb's process_end line"
    elif samples is not None:
        times = [p[0] for s in samples["series"].values() for p in s["points"]]
        if times:
            end, end_from = max(times), "the verb's last sample (no process_end line)"
    block = {
        "label": SAMPLES_LABEL,
        "last_window_index": last["window_index"],
        "ended_by": ended_by,
        "from_unix_ms": start,
        "to_unix_ms": end,
        "span_ms": end - start if end is not None and start is not None else None,
        "end_time_from": end_from,
        "reason": None,
        "series": [],
    }
    if samples is None:
        block["reason"] = (f"{NO_SAMPLES}: nothing covers the span after the last window"
                           + ("" if end is not None else ", and the kill time is unknown"))
        return block
    if end is None:
        block["reason"] = "the samples hold no point and no process_end line: the kill time " \
                          "is unknown"
    if start is None:
        block["reason"] = "the last memory window names no time: the span after it is unknown"
    for name, series in samples["series"].items():
        points = [p for p in series["points"]
                  if start is not None and p[0] > start and (end is None or p[0] <= end)]
        valued = [p[1] for p in points if p[1] is not None]
        block["series"].append({
            "series": name,
            "source": series["source"],
            "extent": series["extent"],
            "build_profile": build_profile,
            "points": len(valued),
            "unavailable": unavailable_points(points),
            "max_bytes": max(valued) if valued else None,
            "last_bytes": valued[-1] if valued else None,
        })
    return block


def unavailable_points(points):
    """The points that gave no bytes, counted by reason, sorted by reason."""
    counts = {}
    for point in points:
        if point[1] is None:
            reason = point[2] or "the sampler gave no bytes"
            counts[reason] = counts.get(reason, 0) + 1
    return [{"reason": r, "points": n} for r, n in sorted(counts.items())]


def samples_block(samples, build_profile):
    """Per series: `points` counts the points with bytes; points without
    bytes are counted apart, by reason, never in `points`."""
    if samples is None:
        return {"given": False, "reason": NO_SAMPLES, "series": []}
    out = []
    for name, series in samples["series"].items():
        valued = [p[1] for p in series["points"] if p[1] is not None]
        out.append({
            "series": name,
            "source": series["source"],
            "scope": {"extent": series["extent"], "platform": series.get("platform"),
                      "build_profile": build_profile},
            "cadence_ms": series["cadence_ms"],
            "points": len(valued),
            "points_without_bytes": len(series["points"]) - len(valued),
            "unavailable": unavailable_points(series["points"]),
            "p50_bytes": p50(valued),
            "max_bytes": max(valued) if valued else None,
            "feeds_host_unattributed": series["feeds_host_unattributed"],
            "includes": series["includes"],
            "label": series_label(series),
        })
    return {"given": True, "bad_lines": samples["bad_lines"], "series": out}


def series_label(series):
    """Why a series feeds no host `unattributed`, from its declaration; None
    when it feeds it."""
    if series["feeds_host_unattributed"]:
        return None
    if series["extent"] != "process":
        return "system-wide; never feeds host unattributed"
    return "declared not host-only; feeds no host unattributed"


def life_changes(windows):
    out = []
    for window in windows:
        for entry in window["life_states"]:
            out.append({"span": window["span"], "window_index": window["window_index"],
                        **entry})
    return out


def route_name(selected):
    header = selected["header"]
    if header is not None:
        pose = header.get("pose_file") or {}
        return {"path": pose.get("path"), "origin": pose.get("origin"), "named_by": "record"}
    path = argv_route(selected["run_start"])
    return {"path": path, "origin": None, "named_by": "run_start argv" if path else None}


def summarize(selected, run, samples=None):
    windows = selected["windows"]
    groups, changed, gaps = classify(windows, selected["read_from"])
    build = build_block(selected["header"], windows)
    profile = build["build_profile"]
    route = group_block(groups["route"], samples, profile)
    partial = selected["read_from"] == "events"
    if partial:
        ended = selected["run_end"]
        how = ("killed: its telemetry holds no run_end" if ended is None else
               f"its run_end reads {ended.get('reason')!r} ({ended.get('detail') or 'no detail'})")
        partial_reason = (f"{selected['record']['why_not']}; run `{run}` {how}. This summary "
                          f"reads its {len(windows)} memory window events alone.")
    else:
        partial_reason = None
    header = selected["header"] or {}
    return {
        "schema": SUMMARY_SCHEMA,
        "run": run,
        "read_from": selected["read_from"],
        "partial": partial,
        "partial_reason": partial_reason,
        "record": selected["record"],
        "events": selected["events"],
        "route_file": route_name(selected),
        "map": selected["level"],
        "pawn_hold": header.get("pawn_hold"),
        "build": build,
        "lower_bound": LOWER_BOUND,
        "target": target_block(route),
        "windows": {
            "spans": len(windows),
            "route": len(groups["route"]),
            "no_route_row": len(groups["no_route_row"]),
            "after_change": len(groups["after_change"]),
            "rows_unknown": len(groups["rows_unknown"]),
            "first_change": changed,
            "gap_marked": gaps,
            "repeated_memory_windows": selected.get("repeated_memory_windows", 0),
        },
        "before_first_row": before_first_row_block(windows),
        "route": route,
        "apart": {name: apart_block(groups[name])
                  for name in ("no_route_row", "after_change", "rows_unknown")},
        "after_last_window": after_last_window_block(selected, samples, profile),
        "life_changes": life_changes(windows),
        "samples": samples_block(samples, profile),
    }
