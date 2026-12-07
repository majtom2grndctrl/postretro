"""Memory mode's inputs: the playback record, the run's telemetry events and the
verb's OS samples, and which of them a summary reads.

A run's own complete record wins: it copies every memory window event the run
emitted. A record at the path that names another telemetry run (an earlier
run's, left whole by the staged rename), or no record at all, means the run
never published one: its memory window events alone are read, and the summary
is partial. Lines from other runs in the same telemetry file never reach it.
"""

import json
from bisect import bisect_left, bisect_right
from pathlib import Path

from .common import ReduceError, is_int

RECORD_SCHEMA = "postretro.camera_route_playback.v2"
SAMPLES_SCHEMA = "postretro.memory_samples.v1"
ENVELOPE_VERSION = 1
MEMORY_KIND = "playback_memory_window"
WINDOW_KIND = "playback_window"
SPAN_BEFORE_FIRST_ROW = "before_first_row"
SPAN_WINDOW = "window"


def load_json(path, what):
    try:
        with Path(path).open(encoding="utf-8") as handle:
            return json.load(handle)
    except json.JSONDecodeError as err:
        raise ReduceError(f"the {what} {path} is not JSON: {err}")


# ---------------------------------------------------------------- the record


def read_record(path):
    """(record, None), or (None, why) when no record sits at `path`.

    A record of any schema but v2 is an error, whoever's it is: memory mode
    reads only the shape that carries `telemetry_run` and `memory_windows`."""
    path = Path(path)
    if not path.is_file():
        return None, f"no record at {path}"
    record = load_json(path, "record")
    if not isinstance(record, dict) or not isinstance(record.get("header"), dict):
        raise ReduceError(f"the record {path} has no `header` object")
    schema = record["header"].get("schema")
    if schema != RECORD_SCHEMA:
        raise ReduceError(f"the record {path} is schema `{schema}`; memory mode reads only "
                          f"`{RECORD_SCHEMA}`")
    return record, None


def record_windows(record, path):
    """The record's memory windows, each with the rows its window covers,
    and how many memory windows repeated a span already read (the first is
    kept).

    The rows are sorted by frame once, and each window bisects for its own
    frame range: a long run holds hundreds of windows and a hundred thousand
    rows, so a scan of every row per window would cost seconds."""
    windows = record.get("memory_windows")
    if not isinstance(windows, list):
        raise ReduceError(f"the record {path} has no `memory_windows` list")
    rows = record.get("rows") or []
    if not isinstance(rows, list):
        raise ReduceError(f"the record {path}'s `rows` is not a list")
    framed = sorted(((row["frame"], row) for row in rows
                     if isinstance(row, dict) and is_int(row.get("frame"))),
                    key=lambda entry: entry[0])
    frames = [frame for frame, _ in framed]
    out, seen, repeats = [], set(), 0
    for index, event in enumerate(windows):
        window = window_entry(event, f"record {path} memory window {index}")
        key = (window["span"], window["window_index"])
        if key in seen:
            repeats += 1
            continue
        seen.add(key)
        if window["span"] == SPAN_WINDOW:
            covered = [row for _, row in framed[bisect_left(frames, window["first_frame"]):
                                                bisect_right(frames, window["last_frame"])]]
            window["route_rows"] = sum(1 for row in covered if row.get("phase") == "route")
            changes = set()
            for row in covered:
                changes.update(row.get("changes") or [])
            window["changes"] = sorted(changes)
            window["marked_route_rows"] = None
        out.append(window)
    return out, repeats


# ---------------------------------------------------------------- the events


def window_entry(payload, where):
    """A memory window event's payload, checked, as the summary reads it."""
    if not isinstance(payload, dict):
        raise ReduceError(f"{where} is not an object")
    span = payload.get("span")
    if span not in (SPAN_BEFORE_FIRST_ROW, SPAN_WINDOW):
        raise ReduceError(f"{where}: `span` is {span!r}, not `{SPAN_BEFORE_FIRST_ROW}` or "
                          f"`{SPAN_WINDOW}`")
    if span == SPAN_WINDOW:
        for field in ("window_index", "first_frame", "last_frame"):
            if not is_int(payload.get(field)):
                raise ReduceError(f"{where}: `{field}` is not an integer")
    snapshot = payload.get("snapshot")
    if snapshot is not None and not isinstance(snapshot, dict):
        raise ReduceError(f"{where}: `snapshot` is neither an object nor null")
    if snapshot is not None and not is_int(snapshot.get("unix_ms")):
        raise ReduceError(f"{where}: the snapshot has no integer `unix_ms`")
    life_states = payload.get("life_states") or []
    if not isinstance(life_states, list):
        raise ReduceError(f"{where}: `life_states` is not a list")
    return {
        "span": span,
        "window_index": payload.get("window_index"),
        "first_frame": payload.get("first_frame"),
        "last_frame": payload.get("last_frame"),
        "partial": bool(payload.get("partial")),
        "life_states": life_states,
        "snapshot": snapshot,
        "reason": payload.get("reason"),
        # Filled from the rows or the `playback_window` event of the same index.
        "route_rows": None,
        "changes": None,
        # Events only: route rows carrying a change or gap mark, and the
        # route rows carrying neither.
        "marked_route_rows": None,
        "measured_route_rows": None,
        # Wall-clock ms the event entered the sink; events only.
        "event_unix_ms": None,
    }


def read_events(path, run):
    """Run `run`'s lines from a telemetry file, which may hold several runs.

    Returns {"run_start", "run_end", "run_end_t_ms", "memory": [(seq, t_ms,
    payload, line)], "windows": {index: payload}, "duplicate_windows": n,
    "bad_lines": n, "level": map}. A line that does not parse is counted and
    skipped: a kill can cut a file's last line. A second `playback_window`
    of one index is counted and the first kept."""
    path = Path(path)
    if not path.is_file():
        raise ReduceError(f"no telemetry file at {path}")
    found = {"run_start": None, "run_end": None, "run_end_t_ms": None, "memory": [],
             "windows": {}, "duplicate_windows": 0, "bad_lines": 0, "level": None, "lines": 0}
    with path.open(encoding="utf-8", errors="replace") as handle:
        for number, line in enumerate(handle, 1):
            if not line.strip():
                continue
            try:
                envelope = json.loads(line)
            except json.JSONDecodeError:
                found["bad_lines"] += 1
                continue
            if not isinstance(envelope, dict) or envelope.get("run") != run:
                continue
            if envelope.get("v") != ENVELOPE_VERSION:
                raise ReduceError(f"{path} line {number}: run `{run}`'s envelope is version "
                                  f"{envelope.get('v')!r}; this reducer reads {ENVELOPE_VERSION}")
            found["lines"] += 1
            kind, payload = envelope.get("kind"), envelope.get("payload")
            if kind == "run_start":
                found["run_start"] = payload if isinstance(payload, dict) else {}
            elif kind == "run_end":
                found["run_end"] = payload if isinstance(payload, dict) else {}
                found["run_end_t_ms"] = envelope.get("t_ms")
            elif kind == MEMORY_KIND:
                found["memory"].append((envelope.get("seq", 0), envelope.get("t_ms"), payload,
                                        number))
                level = envelope.get("level")
                if isinstance(level, dict) and level.get("map"):
                    found["level"] = level["map"]
            elif kind == WINDOW_KIND and isinstance(payload, dict) \
                    and is_int(payload.get("window_index")):
                if payload["window_index"] in found["windows"]:
                    found["duplicate_windows"] += 1
                else:
                    found["windows"][payload["window_index"]] = payload
    if not found["lines"]:
        raise ReduceError(f"{path} holds no event of run `{run}`")
    found["memory"].sort(key=lambda entry: entry[0])
    return found


def event_windows(events, path):
    """The run's memory windows from its events, each with its
    `playback_window`'s route and measured row counts, and how many memory
    window events repeated a span already read.

    A span appears once: the window of one index, or the span before the
    first row. A repeat is counted and the first event kept."""
    epoch_ms = (events["run_start"] or {}).get("epoch_ms")
    out, seen, repeats = [], set(), 0
    for _, t_ms, payload, number in events["memory"]:
        window = window_entry(payload, f"{path} line {number}")
        key = (window["span"], window["window_index"])
        if key in seen:
            repeats += 1
            continue
        seen.add(key)
        if is_int(epoch_ms) and is_int(t_ms):
            window["event_unix_ms"] = epoch_ms + t_ms
        if window["span"] == SPAN_WINDOW:
            figures = events["windows"].get(window["window_index"])
            if figures is not None and is_int(figures.get("route_rows")) \
                    and is_int(figures.get("measured_rows")):
                window["route_rows"] = figures["route_rows"]
                window["measured_route_rows"] = figures["measured_rows"]
                window["marked_route_rows"] = figures["route_rows"] - figures["measured_rows"]
        out.append(window)
    return out, repeats


def argv_route(run_start):
    """The `--camera-route` path the run's argv names, or None."""
    argv = (run_start or {}).get("argv") or []
    for index, arg in enumerate(argv):
        if arg == "--camera-route" and index + 1 < len(argv):
            return argv[index + 1]
        if isinstance(arg, str) and arg.startswith("--camera-route="):
            return arg.split("=", 1)[1]
    return None


# ---------------------------------------------------------------- the samples


def read_samples(path):
    """The verb's OS samples (JSONL): a `samples` header, `series`
    declarations, `sample` points and an optional `process_end`.

    Returns {"series": {name: declaration + "points": [(unix_ms, bytes or
    None, reason, (query start ms, query end ms) or None)]}, "process_end":
    line or None, "bad_lines": n}. A series declared twice is an error."""
    path = Path(path)
    if not path.is_file():
        raise ReduceError(f"no samples file at {path}")
    out = {"series": {}, "process_end": None, "bad_lines": 0, "schema": None}
    with path.open(encoding="utf-8", errors="replace") as handle:
        for number, line in enumerate(handle, 1):
            if not line.strip():
                continue
            try:
                entry = json.loads(line)
            except json.JSONDecodeError:
                out["bad_lines"] += 1
                continue
            if not isinstance(entry, dict):
                out["bad_lines"] += 1
                continue
            kind = entry.get("kind")
            where = f"{path} line {number}"
            if kind == "samples":
                if entry.get("schema") != SAMPLES_SCHEMA:
                    raise ReduceError(f"{where}: samples schema `{entry.get('schema')}`; this "
                                      f"reducer reads `{SAMPLES_SCHEMA}`")
                out["schema"] = entry["schema"]
            elif kind == "series":
                name = series_name(entry, where)
                if name in out["series"]:
                    raise ReduceError(f"{where}: series `{name}` is declared twice")
                out["series"][name] = declared_series(entry, where)
            elif kind == "sample":
                name = series_name(entry, where)
                if name not in out["series"]:
                    raise ReduceError(f"{where}: a sample of undeclared series `{name}`")
                if not is_int(entry.get("unix_ms")):
                    raise ReduceError(f"{where}: `unix_ms` is not an integer")
                query = query_interval(entry, where)
                if is_int(entry.get("bytes")):
                    point = (entry["unix_ms"], entry["bytes"], None, query)
                else:
                    point = (entry["unix_ms"], None,
                             str(entry.get("unavailable") or "the sampler gave no bytes"), query)
                out["series"][name]["points"].append(point)
            elif kind == "process_end":
                if not is_int(entry.get("unix_ms")):
                    raise ReduceError(f"{where}: `unix_ms` is not an integer")
                out["process_end"] = entry
    if out["schema"] is None:
        raise ReduceError(f"{path} has no `samples` header naming `{SAMPLES_SCHEMA}`")
    for series in out["series"].values():
        series["points"].sort(key=lambda point: point[0])
    return out


def series_name(entry, where):
    name = entry.get("series")
    if not isinstance(name, str) or not name:
        raise ReduceError(f"{where}: no `series` name")
    return name


def query_interval(entry, where):
    """A point's `query_ms` [start, end], or None for a point without one."""
    query = entry.get("query_ms")
    if query is None:
        return None
    if not (isinstance(query, list) and len(query) == 2 and all(is_int(ms) for ms in query)
            and query[0] <= query[1]):
        raise ReduceError(f"{where}: `query_ms` is not [start, end] in integer ms, start first")
    return (query[0], query[1])


def declared_series(entry, where):
    """A `series` line. `feeds_host_unattributed` defaults to true when
    absent; a system-wide series can never feed host `unattributed`."""
    source = entry.get("source")
    if not isinstance(source, dict) or not isinstance(source.get("kind"), str):
        raise ReduceError(f"{where}: `source` is not an object naming its kind")
    if entry.get("extent") not in ("process", "system_wide"):
        raise ReduceError(f"{where}: `extent` is {entry.get('extent')!r}, not `process` or "
                          "`system_wide`")
    if not is_int(entry.get("cadence_ms")) or entry["cadence_ms"] <= 0:
        raise ReduceError(f"{where}: `cadence_ms` is not a positive integer")
    feeds = entry.get("feeds_host_unattributed", True)
    if not isinstance(feeds, bool):
        raise ReduceError(f"{where}: `feeds_host_unattributed` is not true or false")
    if feeds and entry["extent"] == "system_wide" and "feeds_host_unattributed" in entry:
        raise ReduceError(f"{where}: a system-wide series declares it feeds host "
                          "`unattributed`, which only a process series can")
    includes = entry.get("includes")
    if includes is not None and not isinstance(includes, str):
        raise ReduceError(f"{where}: `includes` is not a string")
    return {
        "source": source,
        "extent": entry["extent"],
        "platform": entry.get("platform"),
        "cadence_ms": entry["cadence_ms"],
        "feeds_host_unattributed": feeds and entry["extent"] == "process",
        "includes": includes,
        "points": [],
    }


# ---------------------------------------------------------------- run selection


def select_run(record_path, events_path, run):
    """What a summary of run `run` reads.

    Returns {"read_from": "record" | "events", "windows": [...], "record":
    {...}, "events": {...}, "header": record header or None, "run_start",
    "run_end", "run_end_unix_ms" (wall-clock ms of the run_end event, or
    None), "repeated_memory_windows", "level"}."""
    record, why_not = read_record(record_path)
    record_block = {"path": str(record_path), "used": False, "why_not": why_not,
                    "telemetry_run": None, "outcome": None}
    if record is not None:
        header = record["header"]
        record_block["telemetry_run"] = header.get("telemetry_run")
        record_block["outcome"] = header.get("outcome")
        if header.get("telemetry_run") == run:
            outcome = header.get("outcome")
            if outcome == "aborted":
                raise ReduceError(f"the record {record_path} is marked aborted: "
                                  f"{header.get('abort_reason') or 'no reason given'}; memory "
                                  "mode refuses an aborted record")
            if outcome != "complete":
                raise ReduceError(f"the record {record_path} has outcome {outcome!r}, neither "
                                  "`complete` nor `aborted`")
            windows, repeats = record_windows(record, record_path)
            if not any(window["span"] == SPAN_WINDOW for window in windows):
                raise ReduceError(f"the record {record_path} holds no playback memory window")
            record_block["used"] = True
            record_block["why_not"] = None
            return {"read_from": "record", "windows": windows, "record": record_block,
                    "events": {"path": str(events_path), "read": False}, "header": header,
                    "run_start": None, "run_end": None, "run_end_unix_ms": None,
                    "repeated_memory_windows": repeats, "level": None}
        other = header.get("telemetry_run")
        record_block["why_not"] = (
            f"the record at {record_path} names telemetry run `{other}`, not `{run}`: it is "
            "another run's" if other else
            f"the record at {record_path} names no telemetry run, so it is not shown to be "
            f"run `{run}`'s")
    events = read_events(events_path, run)
    windows, repeats = event_windows(events, events_path)
    if not any(window["span"] == SPAN_WINDOW for window in windows):
        spans = ("only the span before the first row closed" if windows
                 else "no playback_memory_window event at all")
        raise ReduceError(f"run `{run}`'s telemetry in {events_path} holds no memory window "
                          f"({spans}): the run ended before its first window closed (during "
                          "load, Settling or its first 120 rows); there is nothing to summarize")
    epoch_ms = (events["run_start"] or {}).get("epoch_ms")
    end_t_ms = events["run_end_t_ms"]
    run_end_unix_ms = (epoch_ms + end_t_ms if events["run_end"] is not None
                       and is_int(epoch_ms) and is_int(end_t_ms) else None)
    return {"read_from": "events", "windows": windows, "record": record_block,
            "events": {"path": str(events_path), "read": True,
                       "memory_windows": len(windows), "bad_lines": events["bad_lines"],
                       "repeated_playback_windows": events["duplicate_windows"]},
            "header": None, "run_start": events["run_start"], "run_end": events["run_end"],
            "run_end_unix_ms": run_end_unix_ms, "repeated_memory_windows": repeats,
            "level": events["level"]}
