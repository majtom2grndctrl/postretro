"""Tests for the playback reducer's memory mode (`playback_trace_reduce.py memory`).

Every input is synthetic and built here in the shapes the engine writes: the
record (`crates/postretro/src/playback/record/`, schema v2), its
`playback_memory_window` and `playback_window` events in one telemetry file
(`crates/telemetry/src/envelope.rs`), the memory snapshot each carries
(`crates/memory/src/snapshot.rs`), and the measuring verb's OS samples, whose
format the reducer's docstring defines. Byte figures are whole MiB so the
expected p50 and peak read straight off the builders' arguments.
"""

import contextlib
import importlib.util
import io
import json
import re
import tempfile
import unittest
from pathlib import Path

MIB = 1 << 20
GIB = 1 << 30
BASE_MS = 1_765_000_000_000
STEP_MS = 2_000
ROWS = 120
POOL_RS = Path(__file__).parents[2] / "crates" / "memory" / "src" / "pool.rs"


def load_reducer_module():
    script = Path(__file__).parents[1] / "playback_trace_reduce.py"
    spec = importlib.util.spec_from_file_location("playback_trace_reduce_memory_test", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


R = load_reducer_module()


def run_cli(*args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = R.main(list(args))
    return code, out.getvalue(), err.getvalue()


# ---------------------------------------------------------------- builders


def scope(extent="device", platform="vulkan", profile="debug_assertions"):
    return {"extent": extent, "platform": platform, "build_profile": profile}


def total(kind, value=None, reason=None, independent=None, profile="debug_assertions"):
    source = {"kind": kind}
    if kind == "unattributed":
        source["independent"] = independent
    amount = {"bytes": value} if reason is None else {"unavailable": {"reason": reason}}
    return {"source": source, "scope": scope(profile=profile), "amount": amount}


def snapshot(index, families, peaks=None, independent_extra=30 * MIB, host=None,
             pool=None, profile="debug_assertions", unattributed_reason=None, unix_ms=None):
    """A memory snapshot: `families` and `peaks` map family to MiB."""
    peaks = dict(peaks or {})
    for name, mib in families.items():
        peaks[name] = max(peaks.get(name, 0), mib)
    ledger = sum(families.values()) * MIB
    peak_total = max(ledger, sum(peaks.values()) * MIB)
    if unattributed_reason is None:
        independent = [total("allocator_allocated", ledger + independent_extra, profile=profile)]
        unattributed = total("unattributed", independent_extra,
                             independent={"kind": "allocator_allocated"}, profile=profile)
    else:
        independent = []
        unattributed = total("unattributed", reason=unattributed_reason, profile=profile)
    host = [("lightmap stream", "upload scratch", 90), ("level", "world arrays", 40)] \
        if host is None else host
    return {
        "unix_ms": BASE_MS + index * STEP_MS if unix_ms is None else unix_ms,
        "ledger_epoch": index,
        "families": [{"family": name, "lifetime": {"level_set": 1}, "live_bytes": mib * MIB,
                      "pending_free_bytes": 0, "assumed_bytes": 0, "rows": 1}
                     for name, mib in families.items()],
        "unclaimed": [],
        "ledger_total": total("ledger", ledger, profile=profile),
        "pending_free_bytes": 0,
        "peaks": {"read": "take_window", "total_bytes": peak_total,
                  "families": [{"family": n, "bytes": b * MIB} for n, b in peaks.items()]},
        "swapchain": {"state": "derived", "width": 1920, "height": 1080,
                      "format": "bgra8unorm-srgb", "image_count": 3,
                      "image_count_assumed": True, "bytes": 1920 * 1080 * 4 * 3},
        "host_rows": [{"owner": o, "name": n, "reserved_bytes": b * MIB} for o, n, b in host],
        "pools": [pool if pool is not None else sh_pool(512, families.get("sh", 0), 64)],
        "independent_totals": independent,
        "unattributed": {"total": unattributed, "covers": ["glyphon", "driver_padding"]},
        "named_gaps": [{"name": "glyphon",
                        "treatment": {"treatment": "in_unattributed", "why": "own crate"}}],
    }


def sh_pool(capacity, live, high_water, mandatory=48, mandatory_reason=None):
    mandatory_amount = ({"bytes": mandatory * MIB} if mandatory_reason is None
                        else {"unavailable": {"reason": mandatory_reason}})
    return {
        "pool": {"kind": "sh_dense"},
        "family": "sh",
        "rows": [{
            "part": "slots",
            "capacity_bytes": capacity * MIB,
            "live_bytes": live * MIB,
            "reserved_bytes": 0,
            "mandatory": mandatory_amount,
            "high_water_bytes": max(high_water, live) * MIB,
            "room": {"layout": "runs", "unit_bytes": 2176, "count": 1,
                     "largest_bytes": (capacity - live) * MIB, "total_bytes": (capacity - live) * MIB,
                     "tail_bytes": (capacity - live) * MIB,
                     "runs": [{"offset_bytes": live * MIB, "bytes": (capacity - live) * MIB,
                               "tail": True}],
                     "listed_all": True},
        }],
        "retiring_bytes": 0,
        "footprint_high_water_bytes": max(high_water, live) * MIB,
    }


def memory_window(span, index=None, frames=None, snap=None, life=(), partial=False):
    return {
        "span": span,
        "window_index": index,
        "first_frame": None if frames is None else frames[0],
        "last_frame": None if frames is None else frames[1],
        "partial": partial,
        "life_states": list(life),
        "snapshot": snap,
        "reason": None if snap is not None else "no renderer existed to read the ledger",
    }


def life(frame, changes, name=None):
    return {"frame": frame, "changes": list(changes), "pawn": 4, "life_state": 1,
            "life_state_name": name, "life_state_entry": 2, "teleport_generation": 1,
            "table_revision": 1, "previous_life_state": 0}


def rows(hold, route, marked_from=None, mark="extents"):
    out = []
    for frame in range(hold + route):
        phase = "hold" if frame < hold else "route"
        changes = [mark] if marked_from is not None and frame >= marked_from else []
        out.append({"frame": frame, "phase": phase, "pose": max(0, frame - hold),
                    "interval_us": 16_667, "changes": changes, "gap": False})
    return out


def window_frames(index):
    return (index * ROWS, index * ROWS + ROWS - 1)


def standard_windows(families_by_window, peaks_by_window=None, before=None, **snap_kwargs):
    """A before-first-row span, then one window per entry of `families_by_window`."""
    windows = [memory_window("before_first_row",
                             snap=snapshot(0, before or {"sh": 200}, **snap_kwargs))]
    for index, families in enumerate(families_by_window):
        peaks = (peaks_by_window or {}).get(index)
        windows.append(memory_window("window", index, window_frames(index),
                                     snapshot(index + 1, families, peaks, **snap_kwargs)))
    return windows


def record(run, windows, record_rows, outcome="complete", abort_reason=None,
           schema="postretro.camera_route_playback.v2"):
    return {
        "header": {
            "schema": schema,
            "build": {"profile": "dev", "debug_assertions": True, "features": ["dev-tools"]},
            "pose_file": {"path": "routes/warren.txt", "origin": "generated far_point"},
            "outcome": outcome,
            "abort_reason": abort_reason,
            "pawn_hold": {"held_at": "spawn", "gameplay_input": "suspended", "sim": "ticking"},
            "telemetry_run": run,
        },
        "rows": record_rows,
        "life_states": [],
        "memory_windows": windows,
    }


def envelope(run, seq, t_ms, kind, payload, level=True):
    return json.dumps({"v": 1, "run": run, "seq": seq, "t_ms": t_ms, "source": "engine",
                       "level": {"gen": 1, "map": "/maps/warren.prl"} if level else None,
                       "kind": kind, "payload": payload})


def run_events(run, windows, route_rows_by_index, measured_by_index=None, ended=True,
               epoch_ms=BASE_MS - 10_000):
    """One run's telemetry lines: `run_start`, each memory window after its
    `playback_window`, and `run_end` when the run `ended`."""
    lines = [envelope(run, 0, 0, "run_start",
                      {"epoch_ms": epoch_ms, "argv": ["postretro-engine", "--camera-route",
                                                      "routes/warren.txt", "maps/warren.prl"],
                       "version": "0.1.0", "sink": "/t.jsonl", "producers": []}, level=False)]
    seq = 1
    for window in windows:
        t_ms = ((window["snapshot"] or {}).get("unix_ms", epoch_ms) - epoch_ms)
        if window["span"] == "window":
            index = window["window_index"]
            route = route_rows_by_index.get(index, ROWS)
            measured = (measured_by_index or {}).get(index, route)
            lines.append(envelope(run, seq, t_ms, "playback_window", {
                "window_index": index, "first_frame": window["first_frame"],
                "last_frame": window["last_frame"], "rows": ROWS, "route_rows": route,
                "measured_rows": measured, "excluded_rows": ROWS - measured,
                "pacing": "frame-locked", "partial": window["partial"]}))
            seq += 1
        lines.append(envelope(run, seq, t_ms, "playback_memory_window", window))
        seq += 1
    if ended:
        lines.append(envelope(run, seq, seq * 1000, "run_end", {"reason": "clean",
                                                                "detail": None}))
    return lines


def samples_lines(series, points, process_end=None):
    """`series`: [(name, extent, cadence_ms, measure)]; `points`: {name: [(ms, MiB)]}."""
    lines = [json.dumps({"kind": "samples", "schema": "postretro.memory_samples.v1",
                         "pid": 4242})]
    for name, extent, cadence, measure in series:
        lines.append(json.dumps({"kind": "series", "series": name,
                                 "source": {"kind": "os_process" if extent == "process"
                                            else "ioreg", "measure": measure},
                                 "extent": extent, "platform": "windows",
                                 "cadence_ms": cadence}))
    for name, values in points.items():
        for unix_ms, mib in values:
            entry = {"kind": "sample", "series": name, "unix_ms": unix_ms}
            if mib is None:
                entry["unavailable"] = "the process query failed"
            else:
                entry["bytes"] = mib * MIB
            lines.append(json.dumps(entry))
    if process_end is not None:
        lines.append(json.dumps({"kind": "process_end", "unix_ms": process_end,
                                 "how": "killed"}))
    return lines


def snapshot_times(count):
    """Wall times of window snapshots 0..count-1 (before-first-row is index 0)."""
    return [BASE_MS + (index + 1) * STEP_MS for index in range(count)]


class Workdir:
    def __init__(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.path = Path(self.tmp.name)

    def write(self, name, content):
        path = self.path / name
        if isinstance(content, list):
            content = "\n".join(content) + "\n"
        elif not isinstance(content, str):
            content = json.dumps(content)
        with path.open("w", encoding="utf-8", newline="\n") as handle:
            handle.write(content)
        return path

    def close(self):
        self.tmp.cleanup()


class MemoryCase(unittest.TestCase):
    def setUp(self):
        self.dir = Workdir()
        self.addCleanup(self.dir.close)

    def reduce(self, record_obj=None, events=None, run="run-b", samples=None):
        record_path = (self.dir.write("run.playback.json", record_obj) if record_obj is not None
                       else self.dir.path / "absent.playback.json")
        events_path = self.dir.write("telemetry.jsonl", events or [])
        samples_path = self.dir.write("samples.jsonl", samples) if samples is not None else None
        self.paths = (record_path, events_path, samples_path)
        return R.reduce_memory(record_path, events_path, run, samples_path)

    def cli(self, *extra):
        record_path, events_path, samples_path = self.paths
        args = ["memory", "--record", str(record_path), "--events", str(events_path),
                "--run", "run-b"]
        if samples_path is not None:
            args += ["--samples", str(samples_path)]
        return run_cli(*args, *extra)


def family(summary, name, group="route"):
    for entry in summary[group]["families"]:
        if entry["family"] == name:
            return entry
    raise AssertionError(f"no family {name}")


# Three route windows after one hold window. sh at close 300, 320, 310 (p50
# 310) with window peaks 350, 400, 330 (peak 400); lightmap 200, 210, 220.
ROUTE_FAMILIES = [
    {"sh": 250, "lightmap": 150, "world_geometry": 100},
    {"sh": 300, "lightmap": 200, "world_geometry": 100},
    {"sh": 320, "lightmap": 210, "world_geometry": 100},
    {"sh": 310, "lightmap": 220, "world_geometry": 100},
]
ROUTE_PEAKS = {1: {"sh": 350}, 2: {"sh": 400}, 3: {"sh": 330}}


def complete_fixture(**snap_kwargs):
    windows = standard_windows(ROUTE_FAMILIES, ROUTE_PEAKS, before={"sh": 600, "lightmap": 300},
                               **snap_kwargs)
    return record("run-b", windows, rows(hold=ROWS, route=3 * ROWS))


def process_points(times, mib=1000, offset_ms=300):
    return [(t + offset_ms, mib) for t in times]


# ---------------------------------------------------------------- the summary


class SummaryTest(MemoryCase):
    def test_memory_summary_from_fixture(self):
        times = snapshot_times(5)
        summary = self.reduce(complete_fixture(), samples=samples_lines(
            [("process", "process", 1000, "working_set")],
            {"process": process_points(times)}))
        self.assertEqual(summary["schema"], "postretro.memory_summary.v1")
        self.assertEqual(summary["read_from"], "record")
        self.assertFalse(summary["partial"])
        self.assertEqual(summary["windows"]["route"], 3)
        self.assertEqual(summary["route"]["window_indices"], [1, 2, 3])
        self.assertEqual(family(summary, "sh"), {"family": "sh", "p50_bytes": 310 * MIB,
                                                 "peak_bytes": 400 * MIB})
        self.assertEqual(family(summary, "lightmap")["p50_bytes"], 210 * MIB)
        self.assertEqual(family(summary, "lightmap")["peak_bytes"], 220 * MIB)
        self.assertEqual(summary["route"]["families"][0]["family"], "sh", "top family first")
        ledger = summary["route"]["ledger_total"]
        self.assertEqual(ledger["p50_bytes"], 630 * MIB)  # 600, 630, 630 at close
        self.assertEqual(ledger["peak_bytes"], 710 * MIB)  # window 2: 400 + 210 + 100
        # Per-pool slack in the pool's own physical bytes.
        pool = summary["route"]["pools"][0]
        self.assertEqual(pool["pool"], {"kind": "sh_dense"})
        part = pool["parts"][0]
        self.assertEqual(part["capacity_bytes"], 512 * MIB)
        self.assertEqual(part["live_p50_bytes"], 310 * MIB)
        self.assertEqual(part["slack_bytes"], (512 - 310) * MIB)
        self.assertEqual(part["slack_min_bytes"], (512 - 320) * MIB)
        self.assertEqual(part["mandatory"], {"bytes": 48 * MIB})
        self.assertNotIn("runs", part["room"], "the summary keeps the room, not its listing")
        # Unattributed, device and host.
        device = summary["route"]["unattributed"]["device"]
        self.assertEqual((device["state"], device["p50_bytes"]), ("available", 30 * MIB))
        self.assertEqual(device["source"], {"kind": "unattributed",
                                            "independent": {"kind": "allocator_allocated"}})
        host = summary["route"]["unattributed"]["host"][0]
        self.assertEqual(host["windows_available"], 3)
        self.assertEqual(host["p50_bytes"], (1000 - 130) * MIB)
        self.assertEqual(host["process_total_p50_bytes"], 1000 * MIB)
        # Swapchain and host rows pass through.
        self.assertEqual(summary["route"]["swapchain"]["p50_bytes"], 1920 * 1080 * 4 * 3)
        self.assertEqual(summary["route"]["host_rows"][0]["name"], "upload scratch")
        self.assertEqual(summary["route_file"]["path"], "routes/warren.txt")
        self.assertEqual(summary["pawn_hold"]["held_at"], "spawn")

    def test_cli_needs_no_trace_and_prints_text_and_json(self):
        self.reduce(complete_fixture())
        code, out, err = self.cli()
        self.assertEqual((code, err), (0, ""))
        self.assertIn("Families (top first)", out)
        self.assertIn("unattributed, host: unavailable: no --samples given", out)
        code, out, _ = self.cli("--json")
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out)["route"]["windows"], 3)

    def test_memory_rejects_schema_version(self):
        for schema in ("postretro.camera_route_playback.v1", "postretro.camera_route_playback.v3"):
            fixture = complete_fixture()
            fixture["header"]["schema"] = schema
            with self.assertRaises(R.ReduceError) as caught:
                self.reduce(fixture)
            self.assertIn(schema, str(caught.exception))
            code, out, err = self.cli()
            self.assertEqual((code, out), (2, ""))
            self.assertIn("memory mode reads only `postretro.camera_route_playback.v2`", err)

    def test_memory_over_target_is_reported(self):
        windows = standard_windows([{"sh": 100}, {"sh": 2500, "lightmap": 572}])
        summary = self.reduce(record("run-b", windows, rows(hold=0, route=2 * ROWS)))
        target = summary["target"]
        self.assertEqual(target["bytes"], 2 * GIB)
        self.assertEqual(target["ledger_peak_bytes"], 3072 * MIB)
        self.assertEqual(target["ledger_peak_less_target_bytes"], GIB)
        self.assertIn("over the 2 GiB target by 1,024.00 MiB", target["statement"])
        self.assertIn("never a failure", target["statement"])
        code, out, _ = self.cli()
        self.assertEqual(code, 0, "over the target is not a failure")
        self.assertIn("over the 2 GiB target", out)

    def test_memory_states_lower_bound(self):
        summary = self.reduce(complete_fixture())
        self.assertIn("lower bounds on the map's worst camera cell", summary["lower_bound"])
        _, out, _ = self.cli()
        self.assertIn("Route peaks are lower bounds on the map's worst camera cell", out)

    def test_before_first_row_peak_reported_apart_and_named(self):
        summary = self.reduce(complete_fixture())
        before = summary["before_first_row"]
        self.assertEqual(before["ledger_peak_bytes"], 900 * MIB)
        self.assertIn("never a route peak", before["named"])
        self.assertLess(summary["route"]["ledger_total"]["peak_bytes"], 900 * MIB)
        _, out, _ = self.cli()
        self.assertIn("Before the first row (load and Settling", out)

    def test_unavailable_figures_pass_through_never_zero(self):
        windows = standard_windows(
            [{"sh": 100}, {"sh": 120}],
            unattributed_reason="no independent device total on metal",
            pool=sh_pool(256, 100, 100, mandatory_reason="no mandatory set was named"))
        summary = self.reduce(record("run-b", windows, rows(hold=0, route=2 * ROWS)))
        device = summary["route"]["unattributed"]["device"]
        self.assertEqual(device["state"], "unavailable")
        self.assertIsNone(device["p50_bytes"])
        self.assertEqual(device["unavailable"],
                         [{"reason": "no independent device total on metal", "windows": 2}])
        part = summary["route"]["pools"][0]["parts"][0]
        self.assertEqual(part["mandatory"],
                         {"unavailable": {"reason": "no mandatory set was named"}})
        host = summary["route"]["unattributed"]["host"][0]
        self.assertEqual((host["state"], host["reason"]), ("unavailable", "no --samples given"))
        _, out, _ = self.cli()
        self.assertIn("unavailable: no independent device total on metal", out)
        self.assertIn("unavailable: no mandatory set was named", out)

    def test_windows_without_a_snapshot_are_named_never_zero(self):
        # A window closed with no renderer carries no snapshot and its reason.
        windows = standard_windows([{"sh": 100}, {"sh": 200}])
        windows[2]["snapshot"] = None
        windows[2]["reason"] = "no renderer existed to read the ledger"
        summary = self.reduce(record("run-b", windows, rows(hold=0, route=2 * ROWS)))
        self.assertEqual(summary["route"]["without_snapshot"],
                         [{"window_index": 1, "reason": "no renderer existed to read the ledger"}])
        self.assertEqual(summary["route"]["ledger_total"]["peak_bytes"], 100 * MIB)

        # A run whose windows all hold hold rows has no route figures: none,
        # never zero, and the target says why.
        windows = standard_windows([{"sh": 100}])
        summary = self.reduce(record("run-b", windows, rows(hold=ROWS, route=0)))
        route = summary["route"]
        self.assertEqual(route["windows"], 0)
        self.assertIsNone(route["ledger_total"]["p50_bytes"])
        self.assertIsNone(route["ledger_total"]["peak_bytes"])
        self.assertEqual(route["unattributed"]["device"]["state"], "unavailable")
        self.assertIn("no window in this group holds a snapshot",
                      route["unattributed"]["device"]["unavailable"][0]["reason"])
        self.assertIsNone(summary["target"]["ledger_peak_less_target_bytes"])
        self.assertEqual(summary["apart"]["no_route_row"]["window_indices"], [0])
        code, out, _ = self.cli()
        self.assertEqual(code, 0)
        self.assertIn("Route: none", out)

    def test_memory_hold_and_marked_windows_apart(self):
        # Pin M5: window 0 holds only hold rows; window 2 holds the first
        # extents-marked row, window 3 follows it; window 1 alone is the route.
        windows = standard_windows([{"sh": 100}, {"sh": 200}, {"sh": 900}, {"sh": 950}])
        fixture = record("run-b", windows,
                         rows(hold=ROWS, route=3 * ROWS, marked_from=2 * ROWS + 40))
        summary = self.reduce(fixture)
        self.assertEqual(summary["route"]["window_indices"], [1])
        self.assertEqual(summary["apart"]["no_route_row"]["window_indices"], [0])
        self.assertEqual(summary["apart"]["after_change"]["window_indices"], [2, 3])
        self.assertEqual(summary["windows"]["first_change"]["what"], ["marked extents"])
        self.assertEqual(summary["route"]["ledger_total"]["peak_bytes"], 200 * MIB)
        self.assertEqual(family(summary, "sh")["peak_bytes"], 200 * MIB)
        self.assertEqual(summary["apart"]["after_change"]["ledger_peak_bytes"], 950 * MIB)
        self.assertEqual(summary["apart"]["no_route_row"]["windows"], 1)

        # A teleport the window's event names sets it and every later one apart.
        windows = standard_windows([{"sh": 100}, {"sh": 200}, {"sh": 900}])
        windows[2]["life_states"] = [life(150, ["teleport"])]
        summary = self.reduce(record("run-b", windows, rows(hold=0, route=3 * ROWS)))
        self.assertEqual(summary["route"]["window_indices"], [0])
        self.assertEqual(summary["apart"]["after_change"]["window_indices"], [1, 2])
        self.assertEqual(summary["windows"]["first_change"]["what"], ["pawn teleport"])

    def test_events_marked_route_rows_set_windows_apart(self):
        windows = standard_windows([{"sh": 100}, {"sh": 200}, {"sh": 900}])
        events = run_events("run-b", windows, {}, measured_by_index={1: 80}, ended=False)
        summary = self.reduce(events=events)
        self.assertEqual(summary["route"]["window_indices"], [0])
        self.assertEqual(summary["apart"]["after_change"]["window_indices"], [1, 2])
        self.assertIn("a mid-run change or a gap, which playback_window events do not tell "
                      "apart", summary["windows"]["first_change"]["what"][0])

    def test_host_totals_name_build_profile(self):
        summary = self.reduce(complete_fixture(), samples=samples_lines(
            [("process", "process", 1000, "working_set")],
            {"process": process_points(snapshot_times(5))}))
        self.assertEqual(summary["build"]["build_profile"], "debug_assertions")
        self.assertEqual(summary["build"]["cargo_profile"], "dev")
        self.assertIn("not a release engine's", summary["build"]["statement"])
        self.assertEqual(summary["route"]["unattributed"]["host"][0]["scope"]["build_profile"],
                         "debug_assertions")
        self.assertTrue(all(row["build_profile"] == "debug_assertions"
                            for row in summary["route"]["host_rows"]))
        self.assertEqual(summary["samples"]["series"][0]["scope"]["build_profile"],
                         "debug_assertions")

        # A killed run's partial summary names it too; a release engine's
        # makes no debug statement.
        windows = standard_windows([{"sh": 100}, {"sh": 120}], profile="no_debug_assertions")
        summary = self.reduce(events=run_events("run-b", windows, {}, ended=False))
        self.assertTrue(summary["partial"])
        self.assertEqual(summary["build"]["build_profile"], "no_debug_assertions")
        self.assertNotIn("not a release", summary["build"]["statement"])
        host = summary["route"]["unattributed"]["host"][0]
        self.assertEqual(host["build_profile"], "no_debug_assertions")


# ---------------------------------------------------------------- run selection


class RunSelectionTest(MemoryCase):
    def test_aborted_record_refused_by_reason(self):
        for reason in ("level change before the route ended",
                       "stalled: no hold or route frame within 30 s; the screen waited on is "
                       "the first-run accessibility panel"):
            fixture = complete_fixture()
            fixture["header"]["outcome"] = "aborted"
            fixture["header"]["abort_reason"] = reason
            with self.assertRaises(R.ReduceError) as caught:
                self.reduce(fixture)
            self.assertIn("marked aborted", str(caught.exception))
            self.assertIn(reason, str(caught.exception))
            code, out, err = self.cli()
            self.assertEqual((code, out), (2, ""))
            self.assertIn(reason, err)

    def test_killed_run_reads_own_events_only(self):
        # Pin M1: run-a completed and left its record at the path, and its
        # events come first in the file. run-b was killed mid-route.
        earlier = standard_windows([{"sh": 4000}, {"sh": 5000}])
        earlier_record = record("run-a", earlier, rows(hold=0, route=2 * ROWS))
        killed = standard_windows([{"sh": 100}, {"sh": 300}, {"sh": 200}])
        events = run_events("run-a", earlier, {}) + run_events("run-b", killed, {}, ended=False)
        summary = self.reduce(earlier_record, events)
        self.assertEqual(summary["run"], "run-b")
        self.assertEqual(summary["read_from"], "events")
        self.assertTrue(summary["partial"])
        self.assertFalse(summary["record"]["used"])
        self.assertIn("names telemetry run `run-a`, not `run-b`", summary["record"]["why_not"])
        self.assertIn("killed", summary["partial_reason"])
        self.assertEqual(summary["route"]["window_indices"], [0, 1, 2])
        self.assertEqual(family(summary, "sh")["peak_bytes"], 300 * MIB,
                         "neither the earlier record nor the earlier run's events reach it")
        self.assertEqual(summary["route_file"]["path"], "routes/warren.txt")
        self.assertEqual(summary["map"], "/maps/warren.prl")
        code, out, _ = self.cli()
        self.assertEqual(code, 0)
        self.assertIn("run `run-b`: PARTIAL, read from its telemetry events", out)

    def test_own_record_wins_over_events(self):
        events = run_events("run-b", standard_windows([{"sh": 9000}]), {})
        summary = self.reduce(complete_fixture(), events)
        self.assertEqual(summary["read_from"], "record")
        self.assertFalse(summary["events"]["read"])
        self.assertEqual(family(summary, "sh")["peak_bytes"], 400 * MIB)

    def test_sample_point_counts_leave_out_unavailable_points(self):
        # A point the sampler could not read is counted apart, by reason,
        # never as a point with bytes.
        times = snapshot_times(5)
        samples = samples_lines([("process", "process", 1000, "working_set")],
                                {"process": process_points(times)
                                 + [(times[-1] + 900, None)]})
        summary = self.reduce(complete_fixture(), samples=samples)
        series = {s["series"]: s for s in summary["samples"]["series"]}["process"]
        self.assertEqual(series["points"], len(times))
        self.assertEqual(series["points_without_bytes"], 1)
        self.assertEqual(series["unavailable"],
                         [{"reason": "the process query failed", "points": 1}])
        _, out, _ = self.cli()
        self.assertIn(f"{len(times)} point(s), 1 unavailable: the process query failed", out)

        clean = samples_lines([("process", "process", 1000, "working_set")],
                              {"process": process_points(times)})
        self.reduce(complete_fixture(), samples=clean)
        _, out, _ = self.cli()
        self.assertIn(f"{len(times)} point(s), p50", out)
        self.assertNotIn("unavailable: the process query failed", out)

    def test_kill_gap_covered_by_verb_samples(self):
        # Pin M2: killed 1.5 s after window 1 closed; the verb's samples ran
        # until the process died, and only they cover that span.
        windows = standard_windows([{"sh": 100}, {"sh": 200}])
        last_ms = windows[-1]["snapshot"]["unix_ms"]
        times = snapshot_times(2)
        samples = samples_lines(
            [("process", "process", 1000, "working_set"), ("vram", "system_wide", 2000, "ioreg")],
            {"process": process_points(times, offset_ms=-300)
             + [(last_ms + 500, 1400), (last_ms + 1400, 1500)],
             "vram": [(last_ms + 1000, 3100)]},
            process_end=last_ms + 1500)
        summary = self.reduce(events=run_events("run-b", windows, {}, ended=False),
                              samples=samples)
        after = summary["after_last_window"]
        self.assertEqual(after["last_window_index"], 1)
        self.assertEqual(after["span_ms"], 1500)
        self.assertEqual(after["kill_time_from"], "the verb's process_end line")
        self.assertIn("outside the ledger", after["label"])
        by_name = {s["series"]: s for s in after["series"]}
        self.assertEqual((by_name["process"]["points"], by_name["process"]["max_bytes"]),
                         (2, 1500 * MIB))
        self.assertEqual(by_name["vram"]["points"], 1)
        self.assertEqual(by_name["process"]["build_profile"], "debug_assertions")
        _, out, _ = self.cli()
        self.assertIn("1500 ms from the last window to the kill", out)
        self.assertIn("outside the ledger: the verb's own OS samples only", out)

        # Without a process_end line the kill time is the last sample's, named.
        samples = samples_lines([("process", "process", 1000, "working_set")],
                                {"process": [(last_ms + 900, 1400)]})
        summary = self.reduce(events=run_events("run-b", windows, {}, ended=False),
                              samples=samples)
        self.assertEqual(summary["after_last_window"]["span_ms"], 900)
        self.assertIn("last sample", summary["after_last_window"]["kill_time_from"])

        # A run that ended itself has no gap to cover.
        summary = self.reduce(events=run_events("run-b", windows, {}, ended=True),
                              samples=samples)
        self.assertIsNone(summary["after_last_window"])

    def test_no_memory_events_is_error(self):
        # Pin M3: killed during load, then killed after the first row but
        # before the first window closed.
        cases = (([], "no playback_memory_window event at all"),
                 ([memory_window("before_first_row", snap=snapshot(0, {"sh": 10}))],
                  "only the span before the first row closed"))
        for windows, named in cases:
            events = run_events("run-b", windows, {}, ended=False)
            with self.assertRaises(R.ReduceError) as caught:
                self.reduce(events=events)
            self.assertIn("holds no memory window", str(caught.exception))
            self.assertIn(named, str(caught.exception))
            code, out, err = self.cli()
            self.assertEqual((code, out), (2, ""), "no empty or zero summary")
            self.assertIn("nothing to summarize", err)

    def test_unknown_run_is_error(self):
        events = run_events("run-a", standard_windows([{"sh": 1}]), {})
        with self.assertRaises(R.ReduceError) as caught:
            self.reduce(events=events, run="run-z")
        self.assertIn("holds no event of run `run-z`", str(caught.exception))

    def test_a_cut_last_line_is_counted_not_fatal(self):
        events = run_events("run-b", standard_windows([{"sh": 100}, {"sh": 200}]), {},
                            ended=False)
        events.append(events[-1][:40])
        summary = self.reduce(events=events)
        self.assertEqual(summary["events"]["bad_lines"], 1)
        self.assertEqual(summary["route"]["windows"], 2)

    def test_partial_summary_names_life_change(self):
        windows = standard_windows([{"sh": 100}, {"sh": 200}])
        windows[2]["life_states"] = [life(170, ["life_state", "teleport"], name="dead")]
        summary = self.reduce(events=run_events("run-b", windows, {}, ended=False))
        self.assertTrue(summary["partial"])
        changes = summary["life_changes"]
        self.assertEqual(len(changes), 1)
        self.assertEqual((changes[0]["window_index"], changes[0]["changes"]),
                         (1, ["life_state", "teleport"]))
        _, out, _ = self.cli()
        self.assertIn("window 1, frame 170: life_state, teleport (now dead)", out)


# ---------------------------------------------------------------- sample pairing


class SamplePairingTest(MemoryCase):
    def test_distant_host_sample_leaves_unattributed_unavailable(self):
        # Pin M6: the working-set sampler stalled across window 2's close (it
        # slept from just after window 1's sample to 3.4 s after window 2's
        # close), so its nearest sample sits 1.8 s away, past its 1 s cadence.
        # The private-bytes sampler kept its cadence and thins nothing.
        times = snapshot_times(5)  # times[w] is window w's close
        working = [(t + 200, 1000) for w, t in enumerate(times) if w != 2]
        working.append((times[2] + 3400, 1000))
        private = [(t - 100, 1200) for t in times]
        summary = self.reduce(complete_fixture(), samples=samples_lines(
            [("working_set", "process", 1000, "working_set"),
             ("private", "process", 1000, "private_bytes")],
            {"working_set": working, "private": private}))
        hosts = {h["series"]: h for h in summary["route"]["unattributed"]["host"]}
        working_block = hosts["working_set"]
        self.assertEqual(working_block["windows_available"], 2)
        self.assertEqual(len(working_block["unpaired_windows"]), 1)
        unpaired = working_block["unpaired_windows"][0]
        self.assertEqual(unpaired["window_index"], 2)
        self.assertIn("1800 ms from the snapshot", unpaired["reason"])
        self.assertIn("1000 ms cadence", unpaired["reason"])
        self.assertEqual(working_block["p50_bytes"], (1000 - 130) * MIB,
                         "never paired with the distant sample")
        self.assertEqual(hosts["private"]["windows_available"], 3,
                         "the other series keeps every point")
        self.assertEqual(hosts["private"]["p50_bytes"], (1200 - 130) * MIB)
        self.assertEqual(hosts["working_set"]["source"],
                         {"kind": "os_process", "measure": "working_set"})

    def test_system_wide_series_never_feeds_unattributed(self):
        times = snapshot_times(5)
        summary = self.reduce(complete_fixture(), samples=samples_lines(
            [("vram", "system_wide", 2000, "ioreg")],
            {"vram": [(t, 3000) for t in times]}))
        host = summary["route"]["unattributed"]["host"]
        self.assertEqual(host[0]["state"], "unavailable")
        self.assertIn("no process series", host[0]["reason"])
        series = summary["samples"]["series"][0]
        self.assertFalse(series["feeds_unattributed"])
        self.assertIn("never feeds unattributed", series["label"])


# ---------------------------------------------------------------- field scan


def forbidden_words():
    """The words `no_report_field_pairs_source_and_physical` forbids, read from
    the Rust source so the two scans stay in step."""
    source = POOL_RS.read_text(encoding="utf-8")
    words = []
    for name in ("SOURCE_FIGURE_FIELD_WORDS", "RATIO_FIELD_WORDS"):
        match = re.search(name + r": \[&str; \d+\] = \[([^\]]*)\]", source)
        if match is None:
            raise AssertionError(f"{name} not found in {POOL_RS}")
        words += re.findall(r'"([^"]+)"', match.group(1))
    return words


def names_word(field, word):
    """Whether `field` names `word` as one of its `_`-separated parts. A word
    ending in `_` (`source_`) names a prefix part, one more part follows it.
    Parts, not substrings: `teleport_generation` holds `ratio` only inside
    `generation`."""
    parts = field.split("_")
    if word.endswith("_"):
        return word[:-1] in parts[:-1]
    return word in parts


def field_names(value, out):
    if isinstance(value, dict):
        for key, item in value.items():
            out.add(key)
            field_names(item, out)
    elif isinstance(value, list):
        for item in value:
            field_names(item, out)
    return out


class FieldScanTest(MemoryCase):
    # The reducer half of `no_report_field_pairs_source_and_physical`: no
    # output field is a ratio or names a source-payload figure.
    def test_no_reducer_output_field_pairs_source_and_physical(self):
        words = forbidden_words()
        self.assertIn("payload", words)
        self.assertIn("ratio", words)
        times = snapshot_times(5)
        samples = samples_lines([("process", "process", 1000, "working_set"),
                                 ("vram", "system_wide", 2000, "ioreg")],
                                {"process": process_points(times), "vram": [(times[0], 9)]},
                                process_end=times[-1] + 900)
        fields = field_names(self.reduce(complete_fixture(), samples=samples), set())
        windows = standard_windows(ROUTE_FAMILIES)
        windows[2]["life_states"] = [life(130, ["teleport"])]
        fields |= field_names(self.reduce(events=run_events("run-b", windows, {}, ended=False),
                                          samples=samples), set())
        self.assertGreater(len(fields), 80, "the scan read the summary's fields")
        for expected in ("slack_bytes", "after_last_window", "unpaired_windows"):
            self.assertIn(expected, fields)
        self.assertTrue(names_word("payload_bytes", "payload"))
        self.assertTrue(names_word("source_bytes", "source_"))
        self.assertFalse(names_word("source", "source_"))
        self.assertFalse(names_word("teleport_generation", "ratio"))
        for field in sorted(fields):
            for word in words:
                self.assertFalse(names_word(field, word), f"output field `{field}` names `{word}`")


class WindowIndexTextTest(unittest.TestCase):
    def test_window_indices_print_as_ranges(self):
        from playback_reduce.memory_render import index_ranges
        self.assertEqual(index_ranges([5, 6, 7, 8, 12, 14, 15]), "5-8, 12, 14-15")
        self.assertEqual(index_ranges([0]), "0")
        self.assertEqual(index_ranges(list(range(5, 843))), "5-842")


if __name__ == "__main__":
    unittest.main()
