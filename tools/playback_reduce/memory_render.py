"""Memory mode's command line and text summary."""

import argparse
import json
import sys
from pathlib import Path

from .common import ReduceError, table
from .memory_input import read_samples, select_run
from .memory_summary import mib, summarize


def reduce_memory(record_path, events_path, run, samples_path=None):
    selected = select_run(record_path, events_path, run)
    samples = read_samples(samples_path) if samples_path is not None else None
    return summarize(selected, run, samples)


def signed_mib(value):
    if value is None:
        return "-"
    return ("-" if value < 0 else "") + mib(abs(value))


def unavailable_text(block):
    return "; ".join(f"{u['reason']} ({u['windows']} window(s))" for u in block["unavailable"])


def points_text(series):
    """`N point(s)` with bytes, then the points without bytes apart, by reason."""
    text = f"{series['points']} point(s)"
    for gap in series.get("unavailable") or []:
        text += f", {gap['points']} unavailable: {gap['reason']}"
    return text


def signed_line(block):
    if block["state"] == "unavailable":
        return f"unavailable: {unavailable_text(block)}"
    text = (f"p50 {signed_mib(block['p50_bytes'])} (range {signed_mib(block['min_bytes'])} to "
            f"{signed_mib(block['max_bytes'])}) over {block['windows_available']} window(s)")
    if block["unavailable"]:
        text += f"; unavailable: {unavailable_text(block)}"
    return text


def source_text(source):
    if not isinstance(source, dict):
        return "-"
    kind = source.get("kind", "-")
    if source.get("measure"):
        return f"{kind} {source['measure']}"
    if isinstance(source.get("independent"), dict):
        return f"{kind} of {source['independent'].get('kind')}"
    return kind


def scope_text(scope):
    if not isinstance(scope, dict):
        return "-"
    return ", ".join(str(scope.get(k)) for k in ("extent", "platform", "build_profile")
                     if scope.get(k) is not None)


def mandatory_text(amount):
    if isinstance(amount, dict) and "bytes" in amount:
        return mib(amount["bytes"])
    if isinstance(amount, dict) and isinstance(amount.get("unavailable"), dict):
        return "unavailable: " + str(amount["unavailable"].get("reason"))
    return "-"


def room_text(room):
    if not isinstance(room, dict):
        return "-"
    layout = room.get("layout")
    if layout == "runs":
        return (f"{room.get('count')} free run(s), largest {mib(room.get('largest_bytes'))}, "
                f"tail {mib(room.get('tail_bytes'))}")
    if layout == "layers":
        return (f"{room.get('free_whole_layers')} free whole layer(s) "
                f"({mib(room.get('free_whole_layer_bytes'))}), band headroom "
                f"{mib(room.get('band_headroom_bytes'))}, held "
                f"{mib(room.get('held_room_bytes'))}")
    if layout == "unlisted":
        return f"{mib(room.get('free_bytes'))} free, runs not listed"
    return str(layout)


def slack_text(part):
    if part["slack_note"]:
        return "none (spare)"
    text = mib(part["slack_bytes"])
    if not part["at_last_window"]:
        text += f" (window {part['at_window_index']})"
    return text


def least_slack_text(part):
    if part["slack_note"]:
        return "none (spare)"
    return mib(part["slack_min_bytes"])


def high_water_text(part):
    text = mib(part["high_water_max_bytes"])
    if part["high_water_missing_windows"]:
        text += f" ({part['high_water_missing_windows']} window(s) unavailable)"
    return text


def pool_name(pool):
    ident = pool.get("pool") or {}
    name = ident.get("kind", "-")
    return f"{name}({ident['section']})" if ident.get("section") is not None else name


def index_ranges(indices):
    """Runs of consecutive window indices, as `5-16, 20`."""
    runs = []
    for index in indices:
        if runs and index == runs[-1][1] + 1:
            runs[-1][1] = index
        else:
            runs.append([index, index])
    return ", ".join(str(a) if a == b else f"{a}-{b}" for a, b in runs)


def windows_text(block):
    if not block["windows"]:
        return "none"
    frames = block["frames"]
    return (f"{block['windows']} window(s), indices {index_ranges(block['window_indices'])}, "
            f"frames {frames[0]}-{frames[1]}")


def render_memory_text(s):
    out = []
    head = f"Memory summary ({s['schema']}): run `{s['run']}`"
    if s["partial"]:
        out.append(f"{head}: PARTIAL, read from its telemetry events")
        out.append(f"  {s['partial_reason']}")
    else:
        out.append(f"{head}: read from its complete record {s['record']['path']}")
    route_file = s["route_file"]
    if route_file["path"]:
        origin = f" ({route_file['origin']})" if route_file["origin"] else ""
        out.append(f"  route: {route_file['path']}{origin}")
    if s["map"]:
        out.append(f"  map: {s['map']}")
    hold = s["pawn_hold"]
    if hold:
        out.append(f"  pawn: held at {hold.get('held_at')}, gameplay input "
                   f"{hold.get('gameplay_input')}, sim {hold.get('sim')}")
    else:
        out.append("  pawn: the hold is stated in a record, and this run published none")
    build = s["build"]
    out.append(f"  build: {build['cargo_profile'] or 'profile unrecorded'}, "
               f"{build['build_profile'] or 'unknown'}. {build['statement']}")
    w = s["windows"]
    out.append(f"Windows: {w['route']} route, {w['no_route_row']} with no route row, "
               f"{w['after_change']} after a mid-run change"
               + (f", {w['rows_unknown']} with unknown rows" if w["rows_unknown"] else ""))
    if w["first_change"]:
        change = w["first_change"]
        out.append(f"  first change in window {change['window_index']} (from frame "
                   f"{change['first_frame']}): {'; '.join(change['what'])}")
    if w["gap_marked"]:
        indices = index_ranges([g["window_index"] for g in w["gap_marked"]])
        out.append(f"  window(s) {indices}: marked route rows that a later unmarked route row "
                   "shows were gaps, not changes; kept where their rows put them")
    if w["repeated_memory_windows"]:
        out.append(f"  {w['repeated_memory_windows']} repeated memory window(s) of a span "
                   "already read were left out; the first of each was kept")
    before = s["before_first_row"]
    if before:
        out.append(f"Before the first row ({before['named']}): ledger peak "
                   f"{mib(before['ledger_peak_bytes'])}")
    r = s["route"]
    out.append("")
    out.append(f"Route: {windows_text(r)}; p50 at window close, peak since the previous close")
    for missing in r["without_snapshot"]:
        out.append(f"  window {missing['window_index']}: no snapshot ({missing['reason']})")
    ledger = r["ledger_total"]
    out.append(f"  ledger total ({ledger['meaning']}; {source_text(ledger['source'])}, "
               f"{scope_text(ledger['scope'])}): p50 {mib(ledger['p50_bytes'])}, peak "
               f"{mib(ledger['peak_bytes'])}")
    out.append(f"  target: {s['target']['statement']}")
    out.append(f"  {s['lower_bound']}")
    out.append("  Families (top first):")
    out += table(["family", "p50", "peak"],
                 [[f["family"], mib(f["p50_bytes"]), mib(f["peak_bytes"])]
                  for f in r["families"]], "    ")
    swap = r["swapchain"]
    if swap["windows_derived"]:
        out.append(f"  swapchain (derived, image count assumed): p50 {mib(swap['p50_bytes'])}")
    else:
        out.append(f"  swapchain: absent ({'; '.join(swap['absent_reasons']) or 'no row'})")
    if r["pools"]:
        out.append("  Pools (physical bytes; slack is capacity less live and held room at the "
                   "last window, or the window named; least slack is capacity less the larger "
                   "of high-water and live plus held room, in the tightest window; a spare "
                   "layer holds none):")
        rows = []
        for pool in r["pools"]:
            for part in pool["parts"]:
                rows.append([pool_name(pool), part["part"], mib(part["capacity_bytes"]),
                             mib(part["live_p50_bytes"]), high_water_text(part),
                             slack_text(part), least_slack_text(part),
                             mandatory_text(part["mandatory"]), room_text(part["room"])])
            if pool["retiring_max_bytes"]:
                rows.append([pool_name(pool), "retiring max", mib(pool["retiring_max_bytes"]),
                             "", "", "", "", "", ""])
        out += table(["pool", "part", "capacity", "live p50", "high-water", "slack",
                      "least slack", "mandatory", "free room"], rows, "    ")
    if r["host_rows"]:
        out.append("  Host rows (reserved bytes; "
                   f"{r['host_rows'][0]['build_profile'] or 'build profile unknown'}):")
        out += table(["owner", "name", "p50", "max at close"],
                     [[h["owner"], h["name"], mib(h["p50_bytes"]), mib(h["max_at_close_bytes"])]
                      for h in r["host_rows"]], "    ")
    for total in r["independent_totals"]:
        out.append(f"  independent total {source_text(total['source'])} "
                   f"({scope_text(total['scope'])}): "
                   + ("unavailable: " + unavailable_text(total) if total["state"] == "unavailable"
                      else f"p50 {signed_mib(total['p50_bytes'])}, max at close "
                           f"{signed_mib(total['max_at_close_bytes'])}"))
    device = r["unattributed"]["device"]
    out.append(f"  unattributed, device ({source_text(device['source'])}): {signed_line(device)}"
               + (f"; covers {', '.join(device['covers'])}" if device["covers"] else ""))
    for host in r["unattributed"]["host"]:
        if "series" not in host:
            out.append(f"  unattributed, host: unavailable: {host['reason']} "
                       f"({host['build_profile'] or 'build profile unknown'})")
            continue
        out.append(f"  unattributed, host ({host['series']}, {source_text(host['source'])}, "
                   f"{scope_text(host['scope'])}): {signed_line(host)}")
        if host["includes"]:
            out.append(f"    {host['series']} includes {host['includes']}")
        for unpaired in host["unpaired_windows"][:5]:
            out.append(f"    window {unpaired['window_index']}: {unpaired['reason']}")
        if len(host["unpaired_windows"]) > 5:
            out.append(f"    ... {len(host['unpaired_windows']) - 5} more unpaired window(s)")
    out.append("")
    out.append("Reported apart from the route's p50 and peak:")
    for name, label in (("no_route_row", "windows holding no route row"),
                        ("after_change", "windows from the first mid-run change on"),
                        ("rows_unknown", "windows whose rows the events do not give")):
        block = s["apart"][name]
        if name == "rows_unknown" and not block["windows"]:
            continue
        peak = (f"; ledger peak {mib(block['ledger_peak_bytes'])}"
                if block["windows"] else "")
        out.append(f"  {label}: {windows_text(block)}{peak}")
    after = s["after_last_window"]
    if after:
        out.append("")
        out.append(f"After the last memory window (window {after['last_window_index']}), "
                   f"{after['label']}:")
        if after["span_ms"] is not None:
            to = "the run's end" if after["ended_by"] == "run_end" else "the kill"
            out.append(f"  {after['span_ms']} ms from the last window to {to} "
                       f"(end time from {after['end_time_from']})")
        if after["reason"]:
            out.append(f"  {after['reason']}")
        for series in after["series"]:
            out.append(f"  {series['series']} ({source_text(series['source'])}, "
                       f"{series['extent']}): {points_text(series)}, max "
                       f"{mib(series['max_bytes'])}, last {mib(series['last_bytes'])}")
    if s["life_changes"]:
        out.append("")
        out.append("Pawn life-state changes and teleports:")
        for change in s["life_changes"]:
            where = ("before the first row" if change["span"] != "window"
                     else f"window {change['window_index']}")
            name = change.get("life_state_name")
            frame = change.get("frame")
            at = f", frame {frame}" if frame is not None else ""
            out.append(f"  {where}{at}: "
                       f"{', '.join(change.get('changes') or [])}"
                       + (f" (now {name})" if name else ""))
    samples = s["samples"]
    out.append("")
    if not samples["given"]:
        out.append(f"OS samples: {samples['reason']}")
    else:
        out.append("OS samples (the verb's own, over the whole run):")
        for series in samples["series"]:
            label = f"; {series['label']}" if series["label"] else ""
            out.append(f"  {series['series']} ({source_text(series['source'])}, "
                       f"{scope_text(series['scope'])}, every {series['cadence_ms']} ms): "
                       f"{points_text(series)}, p50 {mib(series['p50_bytes'])}, max "
                       f"{mib(series['max_bytes'])}{label}")
            if series["includes"]:
                out.append(f"    includes {series['includes']}")
    return "\n".join(out) + "\n"


def memory_main(argv):
    parser = argparse.ArgumentParser(
        prog="playback_trace_reduce.py memory",
        description="Summarize what used GPU and host memory over one camera-route playback "
                    "run, from its record or, for a killed run, its telemetry events.")
    parser.add_argument("--record", type=Path, required=True,
                        help="the run's playback record path (it may hold no file)")
    parser.add_argument("--events", type=Path, required=True,
                        help="the telemetry JSONL file the run wrote (POSTRETRO_TELEMETRY)")
    parser.add_argument("--run", required=True, help="the run's telemetry run id")
    parser.add_argument("--samples", type=Path, help="the verb's OS samples (JSONL)")
    parser.add_argument("--json", action="store_true", help="print the summary as JSON")
    args = parser.parse_args(argv)
    try:
        summary = reduce_memory(args.record, args.events, args.run, args.samples)
    except (ReduceError, OSError, ValueError) as err:
        print(f"playback_trace_reduce memory: error: {err}", file=sys.stderr)
        return 2
    if args.json:
        json.dump(summary, sys.stdout, indent=2)
        sys.stdout.write("\n")
    else:
        sys.stdout.write(render_memory_text(summary))
    return 0
