"""The text summary of a trace reduction."""

from .common import FRAME, LIGHTMAP, OTHER, PROBE, SH, SIGNAL_LABEL, ms, table


def tri(value):
    return "unknown" if value is None else ("yes" if value else "no")


def drain_cell(drains, resource):
    entry = drains[resource]
    if entry["state"] == "none":
        return "-"
    if entry["state"] == "missing":
        return "missing"
    return ms(entry["gpu_us"] / 1000.0)


def unattributed_cell(work):
    if work is None:
        return "-"
    return "missing" if work["gpu_us"] is None else ms(work["gpu_us"] / 1000.0)


def render_text(s, all_frames=False):
    rec, trace, join = s["record"], s["trace"], s["join"]
    clock = s["gpu_clock"]["text"]
    out = []
    phases = rec["phases"]
    out.append(f"Record: {rec.get('path', '')}  ({rec['schema']})")
    cap = rec["cap"]
    cap_text = "-" if not cap else f"{cap.get('source')} {cap.get('decoded_bytes_per_drain')} B"
    out.append(f"  pacing {rec['pacing'] or '-'}  present {rec['present_mode'] or '-'}  "
               f"cap {cap_text}  outcome {rec['outcome'] or '-'}")
    out.append(f"  rows {rec['rows']}: hold {phases['hold']}, route {phases['route']}, "
               f"no-draw {phases['no_draw']}")
    if rec["marks_unrecorded_rows"]:
        out.append(f"  change and gap marks: not in the record ({rec['marks_unrecorded_rows']} rows,"
                   " minimal schema); no row is excluded as marked")
    out.append(f"Trace: {trace.get('dir', '')}")
    enc = trace["marked_encoders"]
    out.append(f"  marked frames {trace['marked_frames']} ({trace['first_marked']}-"
               f"{trace['last_marked']}); marked encoders: lightmap {enc[LIGHTMAP]}, "
               f"SH {enc[SH]}, probes {enc[PROBE]}, frame {enc[FRAME]}, "
               f"unattributed {enc[OTHER]}")
    if trace["marks_with_site"] < trace["marks"]:
        out.append(f"  marks naming their site: {trace['marks_with_site']} of {trace['marks']}; "
                   "a mark with none is attributed by its command buffer's label")
    if trace["unknown_site_marks"]:
        sites = ", ".join(f"{name} {n}" for name, n in sorted(trace["unknown_sites"].items()))
        out.append(f"  marks naming an unknown site: {trace['unknown_site_marks']} ({sites}); "
                   "counted apart, never a drain")
    if trace["marked_frames_without_record_row"]:
        out.append(f"  marked frames with no record row: {trace['marked_frames_without_record_row']}")
    out.append("")
    out.append("Join")
    out.append(f"  route frames: {join['route_rows']}; matched {join['route_matched']}; "
               f"unmatched {join['route_unmatched']}"
               + (f" (frames {join['route_unmatched_frames']})" if join["route_unmatched"] else ""))
    out.append(f"  hold frames unmatched: {join['hold_unmatched']} (not an error)")
    out.append("")
    budget = s["budget_ms"]
    out.append(f"Route intervals, ms (matched route frames, change- and gap-marked left out; "
               f"budget {budget:.3f} ms)")
    rows = []
    for name, b in (("route (matched)", s["route"]),
                    ("route (record-wide, trace-independent)", s["route_record_wide"])):
        rows.append([name, b["rows"], b["n"], ms(b["p50"]), ms(b["p95"]), ms(b["max"]),
                     "-" if b["over_budget"] is None else b["over_budget"]])
    out += table(["rows", "count", "timed", "p50", "p95", "max", "over budget"], rows)
    out.append("")
    out.append("Reported apart (matched rows' intervals; drain GPU ms)")
    out.append(f"  {clock}")
    rows = []
    for name, b in s["apart"].items():
        d = b["drain_gpu"]
        rows.append([name, b["rows"], b["matched"], ms(b["p50"]), ms(b["p95"]), ms(b["max"]),
                     "-" if b["over_budget"] is None else b["over_budget"], d["n"], ms(d["max"]),
                     d["missing"]])
    out += table(["rows", "count", "matched", "p50", "p95", "max", "over budget", "drains",
                  "drain max", "missing"], rows)
    marked = s["apart"]["marked"]
    if marked["changes"] or marked["gaps"]:
        kinds = ", ".join(f"{k} {n}" for k, n in sorted(marked["changes"].items()))
        out.append(f"  marked: changes {kinds or 'none'}; gaps {marked['gaps']}")
    out.append("")
    d = s["drain_gpu"]
    out.append("Drain GPU time, ms (matched, unmarked route frames; union per frame)")
    out.append(f"  {clock}")
    rows = []
    for resource in (LIGHTMAP, SH, "total"):
        b = d["resources"][resource]
        rows.append([resource, b["n"], ms(b["p50"]), ms(b["p95"]), ms(b["max"]), ms(b["total"]),
                     d["missing"][resource]])
    out += table(["drain", "frames", "p50", "p95", "max", "sum", "missing"], rows)
    rows = []
    for resource in (LIGHTMAP, SH, "total"):
        for cat, b in d["categories"][resource].items():
            rows.append([resource, cat, b["n"], ms(b["p50"]), ms(b["max"])])
    out.append("  by kind (a frame both cold and growing counts in both):")
    out += table(["drain", "kind", "frames", "p50", "max"], rows, "    ")
    u = s["unattributed"]
    if u["frames"]:
        out.append(f"  unattributed marked GPU work (matched frames, any phase): {u['frames']} "
                   f"frame(s) ({u['frame_list']}), {u['encoders']} encoder(s), "
                   f"{u['relabelled']} on a \"{SIGNAL_LABEL}\" command buffer; "
                   f"sum {ms(u['gpu_ms_sum'])} ms, max {ms(u['gpu_ms_max'])} ms"
                   + (f", {u['gpu_missing']} frame(s) with no GPU row" if u["gpu_missing"] else "")
                   + "; those frames' drains read missing")
    out.append("")
    c = s["over_budget_charge"]
    out.append(f"Over-budget charge ({c['over_budget']} measured route frames over {budget:.3f} ms)")
    out.append(f"  {clock}")
    out.append("  own: the drain of frame k - 1, whose start opens row k's interval; "
               "in flight: earlier drains still on the GPU when frame k - 1 began")
    out.append(f"  own drain: {c['with_own_drain']}; own or known in-flight drain: "
               f"{c['with_own_or_in_flight_drain']}; possible in-flight drain: "
               f"{c['with_possible_in_flight_drain']}; no drain: {c['with_no_drain']}"
               + (f"; own drain missing: {c['own_missing']}" if c["own_missing"] else "")
               + (f"; in-flight reading missing: {c['in_flight_missing']}"
                  if c["in_flight_missing"] else ""))
    if c["in_flight_blanked_by"]:
        out.append("  in-flight readings left missing, by cause (a row may have several):")
        for b in c["in_flight_blanked_by"]:
            out.append(f"    {b['text']}: {b['rows']} row(s) ({b['row_frames']})")

    def missing_ms(value):
        return "missing" if value is None else ms(value)

    def in_flight_cell(f):
        parts = [",".join(str(j) for j in f["in_flight_frames"])]
        for key, word in (("in_flight_possible_frames", "possibly"),
                          ("in_flight_partial_frames", "partial")):
            if f[key]:
                parts.append(f"{word} " + ",".join(str(j) for j in f[key]))
        if any(c["cause"] in ("uncovered", "not_covered") for c in f["in_flight_causes"]):
            parts.append("earlier drains may be missing from the trace")
        return "; ".join(p for p in parts if p) or "-"

    listed = [f for f in c["frames"]
              if all_frames or f["own_ms"] or f["own_ms"] is None or f["in_flight_frames"]
              or f["in_flight_reason"] is not None]
    if listed:
        if not all_frames and len(listed) < len(c["frames"]):
            out.append("  frames with a drain charged or missing (--all-frames lists every one):")
        rows = [[f["frame"], ms(f["interval_ms"]), missing_ms(f["own_ms"]),
                 missing_ms(f["own_plus_in_flight_ms"]), in_flight_cell(f)]
                for f in listed]
        out += table(["frame", "interval", "own (k - 1)", "own+in flight", "in-flight frames"],
                     rows, "    ")
    out.append("")
    charged = {f["frame"] for f in c["frames"]
               if f["in_flight_frames"] or f["in_flight_possible_frames"]
               or f["in_flight_partial_frames"]}
    shown = [f for f in s["frames"] if f["matched"] and (
        all_frames or f["drains"]["total"]["state"] != "none" or f["frame"] in charged)]
    title = ("every matched frame" if all_frames
             else "matched frames with a drain, or over budget with one in flight; "
                  "--all-frames lists every one")
    out.append(f"Per frame ({title}; drain GPU ms)")
    out.append(f"  {clock}")
    rows = []
    for f in shown:
        marks = ",".join(f["changes"] + (["gap"] if f["gap"] else [])) or "-"
        rows.append([f["frame"], f["phase"], f["pose"], ms(None if f["interval_us"] is None
                                                            else f["interval_us"] / 1000.0),
                     drain_cell(f["drains"], LIGHTMAP), drain_cell(f["drains"], SH),
                     drain_cell(f["drains"], "total"), unattributed_cell(f["unattributed"]),
                     tri(f["cold"]), tri(f["pool_grew"]), marks])
    out += table(["frame", "phase", "pose", "interval", "lightmap", "SH", "total",
                  "unattributed", "cold", "growth", "marks"], rows)
    return "\n".join(out) + "\n"
