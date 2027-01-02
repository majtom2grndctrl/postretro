"""Tests for the telemetry reducer against the checked-in two-run sample.

The sample (`crates/telemetry/tests/fixtures/two_run_sample.jsonl`) holds a
`prl-build` bake of stress-warren, then an engine run that loads its output,
changes level across a cancelled generation, and unloads a third level before
its reveal. The telemetry crate's own tests parse every line of it.
"""

import contextlib
import importlib.util
import io
import json
import unittest
from pathlib import Path

REPO = Path(__file__).parents[2]
SAMPLE = REPO / "crates" / "telemetry" / "tests" / "fixtures" / "two_run_sample.jsonl"

BAKE_RUN = "18f2a3b4c5d-1a2b"
ENGINE_RUN = "18f2a3b9f10-1a40"
MAP = "/work/game/maps/stress-warren.map"
PRL = "/work/game/maps/stress-warren.prl"
PRL2 = "/work/game/maps/arena-loop.prl"
PRL3 = "/work/game/maps/hub.prl"


def load_reducer_module():
    script = Path(__file__).parents[1] / "telemetry_reduce.py"
    spec = importlib.util.spec_from_file_location("telemetry_reduce_test", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


REDUCER = load_reducer_module()


def envelope(run, seq, kind, payload, source="engine", level=None, t_ms=0):
    return json.dumps({
        "v": 1, "run": run, "seq": seq, "t_ms": t_ms, "source": source,
        "level": level, "kind": kind, "payload": payload,
    })


def run_start(run, source="engine", producers=()):
    return envelope(run, 0, "run_start", {
        "epoch_ms": 0, "argv": [source], "version": "0.1.0", "sink": None,
        "producers": list(producers),
    }, source=source)


def phases_of(table):
    return [(p["name"], p["ms"], [(m["name"], m["ms"]) for m in p["marks"]]) for p in table]


def by_label(rows):
    return {row["label"]: row for row in rows}


class SampleSummaryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with SAMPLE.open(encoding="utf-8") as handle:
            cls.summary = REDUCER.reduce_lines(handle)
        cls.runs = {run["run"]: run for run in cls.summary["runs"]}
        cls.loads = {(l["run"], l["generation"]): l for l in cls.summary["loads"]}

    def test_every_line_parses(self):
        self.assertEqual(self.summary["lines"], 45)
        self.assertEqual(self.summary["malformed"], 0)
        self.assertEqual(self.summary["malformed_lines"], [])
        self.assertEqual(self.summary["unknown_kinds"], {})

    def test_runs_in_file_order_with_sources_and_clean_ends(self):
        self.assertEqual([r["run"] for r in self.summary["runs"]], [BAKE_RUN, ENGINE_RUN])
        bake, engine = self.runs[BAKE_RUN], self.runs[ENGINE_RUN]
        self.assertEqual(bake["source"], "prl-build")
        self.assertEqual(engine["source"], "engine")
        for run in (bake, engine):
            self.assertEqual(run["version"], "0.1.0")
            self.assertEqual(run["end"], {"reason": "clean", "detail": None})
            self.assertEqual(run["seq_gaps"], 0)
        self.assertEqual(bake["argv"], ["prl-build", MAP, "-o", PRL])
        self.assertEqual(engine["argv"], ["postretro", PRL])

    def test_producer_state_settles_gpu_timing_pending_to_enabled(self):
        with SAMPLE.open(encoding="utf-8") as handle:
            starts = [json.loads(line) for line in handle if '"kind":"run_start"' in line]
        (engine_start,) = [s for s in starts if s["run"] == ENGINE_RUN]
        announced = {p["producer"]: p["state"] for p in engine_start["payload"]["producers"]}
        self.assertEqual(announced["gpu_timing"], "pending")

        producers = self.runs[ENGINE_RUN]["producers"]
        self.assertEqual(list(producers), [
            "load_phases", "geometry_install", "sh_streaming", "lightmap_streaming",
            "cpu_timing", "gpu_timing", "log",
        ])
        self.assertEqual(producers["gpu_timing"],
                         {"state": "enabled", "variable": "POSTRETRO_GPU_TIMING", "reason": None})
        self.assertEqual(producers["cpu_timing"],
                         {"state": "enabled", "variable": "POSTRETRO_CPU_TIMING", "reason": None})
        self.assertNotIn("pending", {p["state"] for p in producers.values()})

    def test_log_counts_per_level(self):
        self.assertEqual(self.runs[BAKE_RUN]["log_counts"], {"warn": 1})
        self.assertEqual(self.runs[ENGINE_RUN]["log_counts"], {"info": 3, "warn": 1})

    def test_bake_durations_come_from_the_summary(self):
        (bake,) = self.summary["bakes"]
        self.assertEqual(bake["run"], BAKE_RUN)
        self.assertEqual(bake["status"], "ok")
        self.assertTrue(bake["success"])
        self.assertEqual(bake["source"], MAP)
        self.assertEqual(bake["output"], PRL)
        self.assertEqual([(s["name"], s["ms"]) for s in bake["stages"]], [
            ("Parsing", 41.2), ("Partitioning", 312.5), ("Visibility", 88.0),
            ("NavMesh", 0.4), ("SH Bake", 2410.7), ("Lightmap Bake", 5120.9),
            ("Packing", 205.1),
        ])
        self.assertEqual(bake["non_stage"], [])
        self.assertEqual([(s["parent"], s["name"], s["ms"]) for s in bake["sub_rows"]], [
            ("SH Bake", "TexelSteps (CPU sum)", 310.0), ("Packing", "SH bound", 12.6),
            ("Lightmap Bake", "TexelSteps (CPU sum)", 840.2),
            ("Packing", "Lightmap bound", 9.4),
        ])
        text = REDUCER.render_text(self.summary)
        self.assertIn("SH Bake / TexelSteps (CPU sum)", text)
        self.assertIn("Lightmap Bake / TexelSteps (CPU sum)", text)
        self.assertEqual(bake["total_ms"], 5778.3)
        self.assertEqual(bake["skipped"], ["NavMesh"])
        self.assertEqual(bake["background"], ["Lightmap Bake"])

    def test_first_load_phase_table(self):
        load = self.loads[(ENGINE_RUN, 1)]
        self.assertEqual(load["status"], "revealed")
        self.assertEqual(load["prl"], PRL)
        self.assertEqual(phases_of(load["phases"]), [
            ("load_dispatch", 0.8, []),
            ("bundle_ready", 412.6, [("prl_parse", 120.3), ("upload", 182.4),
                                     ("textures", 96.0), ("sh_plan", 34.2)]),
            ("commit_checks", 1.2, []),
            ("settle_hold", 210.0, []),
            ("commit_frame", 57.2, [("set_publish", 3.1),
                                    ("classname_dispatch", 9.8), ("model_install", 22.6),
                                    ("audio_load", 17.4), ("streaming_sessions", 4.0),
                                    ("enter_running", 0.3)]),
            ("first_level_frame", 15.9, []),
        ])
        self.assertEqual(load["geometry_install"], {
            "has_geometry": True,
            "total_ms": 182.4,
            "phases": [
                {"name": "buffers_and_sh_streaming", "ms": 61.0},
                {"name": "sdf_atlas_and_compose", "ms": 48.2},
                {"name": "lightmap_and_sdf_shadow", "ms": 39.5},
                {"name": "bvh_and_cull", "ms": 27.1},
            ],
            "other_ms": 6.6,
        })
        self.assertEqual(load["unload_ms"], 24.3)

    def test_second_revealed_load_phase_table_has_no_bake(self):
        load = self.loads[(ENGINE_RUN, 3)]
        self.assertEqual(load["status"], "revealed")
        self.assertEqual(load["prl"], PRL2)
        self.assertEqual(phases_of(load["phases"]), [
            ("load_dispatch", 0.5, []),
            ("bundle_ready", 288.1, [("prl_parse", 71.6), ("upload", 66.0), ("textures", 40.3)]),
            ("commit_checks", 0.9, []),
            ("settle_hold", 96.4, []),
            ("commit_frame", 30.3, [("set_publish", 1.8),
                                    ("model_install", 14.1), ("audio_load", 11.6),
                                    ("streaming_sessions", 2.6), ("enter_running", 0.2)]),
            ("first_level_frame", 16.1, []),
        ])
        self.assertEqual(load["geometry_install"]["total_ms"], 66.0)
        self.assertEqual(load["unload_ms"], 11.8)
        self.assertIsNone(load["bake"])

    def test_engine_load_joins_its_bake(self):
        bake = self.loads[(ENGINE_RUN, 1)]["bake"]
        self.assertEqual(bake["run"], BAKE_RUN)
        self.assertEqual(bake["source"], MAP)
        self.assertTrue(bake["success"])
        self.assertEqual(bake["stages"][4], {"name": "SH Bake", "ms": 2410.7})
        self.assertEqual(len(bake["stages"]), 7)

    def test_level_unloaded_before_reveal(self):
        load = self.loads[(ENGINE_RUN, 4)]
        self.assertEqual(load["status"], "unloaded before reveal")
        self.assertEqual(load["prl"], PRL3)
        self.assertIsNone(load["phases"])
        self.assertEqual(load["geometry_install"]["total_ms"], 82.9)
        self.assertEqual(load["unload_ms"], 9.6)

    def test_cancelled_generation_is_a_gap(self):
        self.assertEqual(sorted(self.loads), [(ENGINE_RUN, 1), (ENGINE_RUN, 3), (ENGINE_RUN, 4)])
        self.assertEqual(self.summary["generation_gaps"],
                         [{"run": ENGINE_RUN, "generation": 2, "status": "cancelled"}])

    def test_sh_miss_buckets_per_load_include_the_partial_window(self):
        sh = self.loads[(ENGINE_RUN, 1)]["windows"]["sh"]
        # Two full windows plus the partial written at unload.
        self.assertEqual(sh, {
            "windows": 3, "partial_windows": 1,
            "misses": 14 + 4 + 3,
            "mirror_misses": 0,
            "miss_reach": 6 + 1,
            "miss_pressure": 2,
            # An episode moved into the wait's bucket in each later window:
            # in flight falls by one in the partial, and the sum still holds.
            "miss_in_flight": 5 + 1 - 1,
            "miss_budget": 2 + 1,
            "miss_stream": 0 + 1 + 1,
            "miss_compose": 1,
            "miss_failed": 0,
            "miss_device_limit": 0,
            "miss_map_cap": 1,
        })
        sh3 = self.loads[(ENGINE_RUN, 3)]["windows"]["sh"]
        self.assertEqual((sh3["windows"], sh3["partial_windows"], sh3["misses"],
                          sh3["miss_reach"], sh3["miss_device_limit"]), (1, 0, 5, 3, 2))
        self.assertEqual(self.loads[(ENGINE_RUN, 4)]["windows"]["sh"]["windows"], 0)

    def test_lightmap_miss_buckets_per_load(self):
        lightmap = self.loads[(ENGINE_RUN, 1)]["windows"]["lightmap"]
        self.assertEqual(lightmap, {
            "windows": 2, "partial_windows": 1,
            "missed_outside_baked_set": 3,
            "missed_not_resident": 7 + 2,
            "mirror_misses": 0,
            "miss_reach": 0,
            "miss_in_flight": 4 + 2,
            "miss_permit": 0,
            "miss_in_hand_cap": 1,
            "miss_budget": 2,
            "miss_renderer_drain": 0,
            "miss_deferred": 0,
            "miss_hold": 0,
            "miss_stream": 0,
            "miss_frame_budget": 0,
            "miss_refused": 0,
            "miss_failed": 0,
        })
        self.assertEqual(self.loads[(ENGINE_RUN, 3)]["windows"]["lightmap"]["windows"], 0)

    def test_a_lightmap_window_from_before_the_hold_bucket_reads_it_0(self):
        # A window written before the hold bucket carries no `miss_hold`.
        lines = []
        with SAMPLE.open(encoding="utf-8") as handle:
            for line in handle:
                event = json.loads(line)
                if event["kind"] == "lightmap_streaming_window":
                    for side in ("delta", "total"):
                        del event["payload"][side]["miss_hold"]
                    line = json.dumps(event)
                lines.append(line)
        summary = REDUCER.reduce_lines(lines)
        self.assertEqual(summary["malformed"], 0)
        loads = {(l["run"], l["generation"]): l for l in summary["loads"]}
        lightmap = loads[(ENGINE_RUN, 1)]["windows"]["lightmap"]
        self.assertEqual((lightmap["windows"], lightmap["miss_hold"]), (2, 0))
        self.assertEqual(lightmap["miss_budget"], 2, "the other buckets fold as before")

    def test_cpu_p50_and_max_across_windows(self):
        for cpu in (self.runs[ENGINE_RUN]["cpu"], self.loads[(ENGINE_RUN, 1)]["windows"]["cpu"]):
            self.assertEqual(cpu["windows"], 2)
            stages = by_label(cpu["stages"])
            # Count rows carry no milliseconds.
            self.assertNotIn("ticks", stages)
            render = stages["render"]
            self.assertEqual(render["windows"], 2)
            self.assertAlmostEqual(render["p50_average_ms"], 2.9)
            self.assertEqual(render["max_average_ms"], 3.0)
            self.assertEqual(render["max_ms"], 7.0)
            total = stages["total"]
            self.assertTrue(total["aggregate"])
            self.assertAlmostEqual(total["p50_average_ms"], 7.2)
            self.assertEqual(total["max_ms"], 14.2)
            self.assertEqual(stages["render_submit"]["parent"], "render")
        self.assertEqual(self.loads[(ENGINE_RUN, 3)]["windows"]["cpu"]["windows"], 0)

    def test_gpu_null_mean_is_absent_not_zero(self):
        for gpu in (self.runs[ENGINE_RUN]["gpu"], self.loads[(ENGINE_RUN, 1)]["windows"]["gpu"]):
            self.assertEqual(gpu["windows"], 2)
            passes = by_label(gpu["passes"])
            compose = passes["sh_compose"]
            self.assertEqual(compose["windows"], 1)
            self.assertEqual(compose["absent_windows"], 1)
            self.assertEqual(compose["p50_mean_ms"], 0.31)
            self.assertEqual(compose["max_mean_ms"], 0.31)
            forward = passes["forward"]
            self.assertEqual((forward["windows"], forward["absent_windows"]), (2, 0))
            self.assertAlmostEqual(forward["p50_mean_ms"], 2.97)
            self.assertEqual(forward["max_mean_ms"], 3.10)

    def test_text_and_json_render_the_summary(self):
        text = REDUCER.render_text(self.summary)
        self.assertIn("gen 4  unloaded before reveal", text)
        self.assertIn("gen 2  cancelled", text)
        self.assertIn(f"baked by {BAKE_RUN}", text)
        self.assertEqual(json.loads(json.dumps(self.summary))["malformed"], 0)

    def test_cli_prints_json(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            REDUCER.main([str(SAMPLE), "--json"])
        self.assertEqual(json.loads(out.getvalue())["generation_gaps"][0]["generation"], 2)


class EdgeCaseTests(unittest.TestCase):
    def test_run_without_run_end_reads_killed(self):
        summary = REDUCER.reduce_lines([
            run_start("aa-1"),
            envelope("aa-1", 1, "log", {"level": "info", "target": "t", "message": "m",
                                        "truncated": False}),
        ])
        (run,) = summary["runs"]
        self.assertEqual(run["end"], {"reason": "killed", "detail": None})
        self.assertEqual(run["log_counts"], {"info": 1})

    def test_geometry_install_without_unload_or_phases_is_not_revealed(self):
        summary = REDUCER.reduce_lines([
            run_start("dd-4", producers=[{"producer": "gpu_timing", "state": "pending",
                                          "variable": "POSTRETRO_GPU_TIMING", "reason": None}]),
            envelope("dd-4", 1, "geometry_install", {
                "generation": 1, "has_geometry": True, "total_ms": 5.0,
                "phases": [], "other_ms": 5.0}),
            envelope("dd-4", 2, "producer_state", {
                "producer": "gpu_timing", "state": "unsupported",
                "variable": "POSTRETRO_GPU_TIMING", "reason": "no timestamp queries"}),
        ])
        (load,) = summary["loads"]
        self.assertEqual(load["status"], "not revealed")
        self.assertEqual(summary["runs"][0]["producers"]["gpu_timing"]["reason"],
                         "no timestamp queries")

    def test_summary_without_parent_field_treats_every_row_as_top_level(self):
        source = "prl-build"
        summary = REDUCER.reduce_lines([
            run_start("bb-3", source),
            envelope("bb-3", 1, "bake_summary",
                     {"success": True, "source": "/m/a.map", "output": "/m/a.prl",
                      "timings": [
                          {"name": "Parsing", "ms": 5.0, "stage": True},
                          {"name": "  TexelSteps", "ms": 840.2, "stage": False},
                          {"name": "SH bound", "ms": 12.6, "stage": False}],
                      "total_ms": 5.0}, source),
            envelope("bb-3", 2, "run_end", {"reason": "exit", "detail": None}, source),
        ])
        (bake,) = summary["bakes"]
        self.assertEqual([s["name"] for s in bake["stages"]], ["Parsing"])
        self.assertEqual([(s["name"], s["ms"]) for s in bake["non_stage"]],
                         [("  TexelSteps", 840.2), ("SH bound", 12.6)])
        self.assertEqual(bake["sub_rows"], [])

    def test_failed_bake_reports_stages_begun_and_no_durations(self):
        source = "prl-build"
        summary = REDUCER.reduce_lines([
            run_start("bb-2", source),
            envelope("bb-2", 1, "bake_stage",
                     {"stage": "Parsing", "transition": "begin", "background": False}, source),
            envelope("bb-2", 2, "bake_stage",
                     {"stage": "Parsing", "transition": "finish", "background": False}, source),
            envelope("bb-2", 3, "bake_stage",
                     {"stage": "Partitioning", "transition": "begin", "background": False}, source),
            envelope("bb-2", 4, "bake_summary",
                     {"success": False, "source": "/m/a.map", "output": "/m/a.prl",
                      "timings": None, "total_ms": None}, source),
            envelope("bb-2", 5, "run_end", {"reason": "error", "detail": "leak"}, source),
        ])
        (bake,) = summary["bakes"]
        self.assertEqual(bake["status"], "failed")
        self.assertEqual(bake["stages"], [])
        self.assertEqual(bake["non_stage"], [])
        self.assertIsNone(bake["total_ms"])
        self.assertEqual(bake["began"], ["Parsing", "Partitioning"])
        self.assertEqual(summary["runs"][0]["end"], {"reason": "error", "detail": "leak"})
        self.assertIn("no durations; stages begun: Parsing, Partitioning",
                      REDUCER.render_text(summary))

    def test_malformed_blank_and_unknown_lines(self):
        summary = REDUCER.reduce_lines([
            run_start("cc-3"),
            "",
            "{not json",
            json.dumps({"v": 2, "run": "cc-3", "seq": 1, "t_ms": 0, "source": "engine",
                        "level": None, "kind": "log", "payload": {}}),
            envelope("cc-3", 1, "future_kind", {}),
            envelope("cc-3", 2, "gpu_timing_window", {"readbacks": 120, "passes": [
                {"label": "forward", "mean_ms": 1.5, "sampled_readbacks": 120,
                 "malformed_readbacks": 0}]}),
        ])
        self.assertEqual(summary["lines"], 5)
        self.assertEqual(summary["malformed"], 2)
        self.assertEqual([m["line"] for m in summary["malformed_lines"]], [3, 4])
        self.assertEqual(summary["unknown_kinds"], {"future_kind": 1})
        (run,) = summary["runs"]
        no_level = run["no_level_windows"]
        self.assertEqual(no_level["gpu"]["windows"], 1)
        self.assertEqual(no_level["gpu"]["passes"][0]["p50_mean_ms"], 1.5)
        self.assertEqual(summary["loads"], [])

    def test_a_payload_missing_what_its_kind_needs_is_counted_not_fatal(self):
        summary = REDUCER.reduce_lines([
            run_start("dd-4"),
            envelope("dd-4", 1, "load_phases", {}),
            envelope("dd-4", 2, "load_phases", {"generation": None, "prl": None, "phases": []}),
            envelope("dd-4", 3, "producer_state", {"state": "enabled"}),
            envelope("dd-4", 4, "geometry_install", {"generation": 2, "has_geometry": True,
                                                    "total_ms": 1.0, "phases": [],
                                                    "other_ms": 0.0}),
        ])
        self.assertEqual([m["line"] for m in summary["malformed_lines"]], [2, 3, 4])
        self.assertEqual([load["generation"] for load in summary["loads"]], [2])

    def test_a_half_bad_payload_applies_nothing(self):
        summary = REDUCER.reduce_lines([
            run_start("ee-5"),
            envelope("ee-5", 1, "load_phases", {"generation": 7, "prl": "/m.prl",
                                                "phases": [{"name": "load_dispatch"}]}),
            envelope("ee-5", 2, "cpu_timing_window", {"frames": 120, "stages": [
                {"label": "render", "kind": "time", "frames": 120, "average": "1.2",
                 "max": 2.0}]}),
            envelope("ee-5", 3, "sh_streaming_window", {"session": 1, "partial": False,
                                                       "delta": {"misses": "4"}},
                     level={"gen": True, "map": "/m.prl"}),
        ])
        self.assertEqual(summary["loads"], [], "the half-bad load_phases created no load")
        (run,) = summary["runs"]
        self.assertEqual(run["cpu"]["windows"], 0)
        self.assertEqual(summary["malformed"], 3)


def playback_window(index, partial=False, cap_source="seed", cap_bytes=4194304, **figures):
    """A `playback_window` payload (`crates/postretro/src/playback/window.rs`)."""
    payload = {
        "window_index": index, "first_frame": 120 * index, "last_frame": 120 * index + 119,
        "rows": 120, "route_rows": 120, "measured_rows": 118, "excluded_rows": 2,
        "frame_time_p99_ms": None, "frames_over_33ms": None,
        "lightmap_drain_cpu_max_ms": None, "sh_drain_cpu_max_ms": None,
        "lightmap_late_block_frames": None, "sh_late_cluster_frames": None,
        "pacing": "frame-locked",
        "cap": {"source": cap_source, "decoded_bytes_per_drain": cap_bytes},
        "partial": partial,
    }
    payload.update(figures)
    return payload


class PlaybackWindowTests(unittest.TestCase):
    NULL_FIGURES = ("frame_time_p99_ms_max", "frames_over_33ms", "lightmap_drain_cpu_max_ms",
                    "sh_drain_cpu_max_ms", "lightmap_late_block_frames",
                    "sh_late_cluster_frames")

    def test_window_figures_fold_and_a_null_stays_null(self):
        summary = REDUCER.reduce_lines([
            run_start("pb-1"),
            # CPU timing on, both drains streaming.
            envelope("pb-1", 1, "playback_window", playback_window(
                0, frame_time_p99_ms=21.5, frames_over_33ms=1, lightmap_drain_cpu_max_ms=0.8,
                sh_drain_cpu_max_ms=1.25, lightmap_late_block_frames=4,
                sh_late_cluster_frames=0)),
            # Every figure null: no measured row carried one.
            envelope("pb-1", 2, "playback_window", playback_window(
                1, measured_rows=0, excluded_rows=120)),
            # A partial window after a cap change; SH figures null.
            envelope("pb-1", 3, "playback_window", playback_window(
                2, partial=True, cap_source="slider", cap_bytes=8388608,
                frame_time_p99_ms=40.25, frames_over_33ms=2, lightmap_drain_cpu_max_ms=0.5,
                lightmap_late_block_frames=3)),
        ])
        self.assertEqual(summary["malformed"], 0)
        (run,) = summary["runs"]
        playback = run["no_level_windows"]["playback"]
        self.assertEqual((playback["windows"], playback["partial_windows"]), (3, 1))
        self.assertEqual((playback["rows"], playback["route_rows"], playback["measured_rows"],
                          playback["excluded_rows"]), (360, 360, 236, 124))
        self.assertEqual(playback["frame_time_p99_ms_max"], 40.25)
        self.assertEqual(playback["frames_over_33ms"], 3)
        self.assertEqual(playback["lightmap_drain_cpu_max_ms"], 0.8)
        self.assertEqual(playback["sh_drain_cpu_max_ms"], 1.25)
        self.assertEqual(playback["lightmap_late_block_frames"], 7)
        self.assertEqual(playback["sh_late_cluster_frames"], 0, "a real zero stays zero")
        self.assertEqual(playback["pacings"], ["frame-locked"])
        self.assertEqual(playback["caps"], [
            {"source": "seed", "decoded_bytes_per_drain": 4194304},
            {"source": "slider", "decoded_bytes_per_drain": 8388608}])
        self.assertEqual(playback["cap_changes"], 1)
        text = REDUCER.render_text(summary)
        self.assertIn("pacing frame-locked; cap seed 4194304 B -> slider 8388608 B "
                      "(changed between windows 1 time(s))", text)

    def test_windows_with_every_figure_null_never_read_as_zero(self):
        summary = REDUCER.reduce_lines([
            run_start("pb-2"),
            envelope("pb-2", 1, "playback_window", playback_window(0)),
            envelope("pb-2", 2, "playback_window", playback_window(1, partial=True)),
        ])
        (run,) = summary["runs"]
        playback = run["no_level_windows"]["playback"]
        self.assertEqual(playback["windows"], 2)
        for name in self.NULL_FIGURES:
            self.assertIsNone(playback[name], name)
        self.assertEqual(playback["cap_changes"], 0)
        json.dumps(summary)  # serializable, nulls included
        text = REDUCER.render_text(summary)
        line = next(l for l in text.splitlines() if "p99 max" in l)
        values = text.splitlines()[text.splitlines().index(line) + 2]
        self.assertNotIn("0", values, "a null figure renders as '-', never zero")
        self.assertIn("cap seed 4194304 B", text)
        self.assertNotIn("changed between windows", text)


CROSSINGS = SAMPLE.with_name("seam_crossings.jsonl")
DOCS = REPO / "docs" / "agent-runs.md"
SEAM = {"seam": "door", "from": "lab", "to": "reactor"}
NOT_READY = {"holder": "not_ready", "viewer": None, "map": None}
EYE = {"holder": "eye", "viewer": "local", "map": "lab"}


def ahead(state, generation, since, reason=None, **names):
    return "transition_prefetch", {
        **SEAM, "generation": generation, "state": state, "reason": reason,
        "since_dispatch_ms": since, **names,
    }


def waits(state, generation, since, holders, reason=None, **names):
    return "transition_wait", {
        **SEAM, "generation": generation, "state": state, "reason": reason,
        "holders": holders, "since_open_ms": since, **names,
    }


def falls_back(generation, reason, holders=()):
    return "transition_fallback", {
        **SEAM, "generation": generation, "reason": reason, "holders": list(holders),
    }


def swaps(generation, since, stopped_by=None):
    return "transition_swap", {
        **SEAM, "generation": generation, "since_dispatch_ms": since, "swap_frame_ms": 6.5,
        "swap_frame": [{"name": "unload", "ms": 6.5}], "stepper_frames": 4,
        "slowest_frame_ms": 5.5, "slowest_stage": {"name": "data_script", "ms": 5.0},
        "late_spawns": 1, "incomplete_entries": 0, "stopped_by": stopped_by,
    }


class CrossingTests(unittest.TestCase):
    def reduce(self, *events, level=None):
        lines = [run_start("r")]
        lines += [envelope("r", seq, kind, payload, level=level)
                  for seq, (kind, payload) in enumerate(events, 1)]
        summary = REDUCER.reduce_lines(lines)
        self.assertEqual(summary["malformed"], 0, summary["malformed_lines"])
        return summary

    def outcomes(self, *events):
        return [(c["generation"], c["outcome"], c["reason"])
                for c in self.reduce(*events)["crossings"]]

    def test_a_swap_gives_every_figure_of_its_crossing(self):
        (crossing,) = self.reduce(
            ahead("started", 2, 0.0),
            waits("opened", 2, 0.0, [NOT_READY]),
            ahead("ready", 2, 3000.0),
            waits("holders", 2, 800.0, [EYE]),
            waits("ended", 2, 1400.0, [EYE], "ready"),
            swaps(2, 4500.0),
        )["crossings"]
        self.assertEqual(crossing["load"], {
            "started_in_file": True, "ready_ms": 3000.0, "held_ms": 1500.0, "end": None,
        })
        self.assertEqual(crossing["waits"], [{
            "opened_in_file": True, "ms": 1400.0, "ended": "ready",
            "holders": [{**NOT_READY, "ms": 800.0}, {**EYE, "ms": 600.0}],
        }])
        self.assertEqual(crossing["outcome"], "swapped")
        self.assertEqual(crossing["swap"], {
            "swap_frame_ms": 6.5, "stepper_frames": 4, "slowest_frame_ms": 5.5,
            "slowest_stage": {"name": "data_script", "ms": 5.0}, "late_spawns": 1,
            "incomplete_entries": 0, "stopped_by": None,
        })

    def test_each_way_a_load_ends_without_a_swap(self):
        for state, reason in [("released", "window_empty"), ("restarted", "shadow_tier"),
                              ("failed", "bad file")]:
            with self.subTest(state):
                (crossing,) = self.reduce(
                    ahead("started", 2, 0.0), ahead("ready", 2, 100.0),
                    ahead(state, 2, 250.0, reason),
                )["crossings"]
                self.assertEqual((crossing["outcome"], crossing["reason"]), (state, reason))
                self.assertEqual(crossing["load"]["held_ms"], 150.0)
        self.assertEqual(self.outcomes(ahead("started", 2, 0.0), swaps(2, 9.0, "suspend")),
                         [(2, "swap stopped", "suspend")])
        self.assertEqual(self.outcomes(ahead("started", 2, 0.0)), [(2, "unfinished", None)])

    def test_a_loading_screen_keeps_the_load_or_loads_afresh(self):
        # Kept: the fallback names the load, which is converted.
        kept = self.reduce(
            ahead("started", 2, 0.0), waits("opened", 2, 0.0, [NOT_READY]),
            waits("ended", 2, 10000.0, [NOT_READY], "loading_screen"),
            falls_back(2, "timeout", [NOT_READY]),
            ahead("converted", 2, 11000.0, "loading_screen"),
        )
        # Afresh: it names none, and joins the wait it ended.
        afresh = self.reduce(
            ahead("started", 2, 0.0), waits("opened", 2, 0.0, [NOT_READY]),
            waits("ended", 2, 5.0, [NOT_READY], "loading_screen"), falls_back(None, "no_window"),
        )
        for summary, reason, goes_on in [(kept, "timeout", True), (afresh, "no_window", False)]:
            (crossing,) = summary["crossings"]
            self.assertEqual((crossing["generation"], crossing["outcome"], crossing["reason"]),
                             (2, "loading screen", reason))
            self.assertEqual(crossing["fallback"]["load_goes_on"], goes_on)
            text = REDUCER.render_text(summary)
            self.assertEqual("the level loaded afresh" in text, not goes_on)

    def test_a_fallback_without_a_wait_joins_the_load_that_failed(self):
        self.assertEqual(
            self.outcomes(ahead("started", 2, 0.0), ahead("failed", 2, 9.0, "bad file"),
                          falls_back(None, "load_failed")),
            [(2, "loading screen", "load_failed")])
        self.assertEqual(self.outcomes(falls_back(None, "no_window")),
                         [(None, "loading screen", "no_window")])

    def test_a_wait_belongs_to_the_last_load_it_saw(self):
        two = self.reduce(
            waits("opened", None, 0.0, [NOT_READY]), ahead("started", 2, 0.0),
            ahead("restarted", 2, 40.0, "shadow_tier"), ahead("started", 3, 0.0),
            waits("ended", 3, 90.0, [NOT_READY], "ready"), swaps(3, 95.0),
        )["crossings"]
        self.assertEqual([(c["generation"], len(c["waits"])) for c in two], [(3, 1), (2, 0)])
        # Told by its own events alone, or by the load's alone.
        own = self.reduce(waits("opened", 2, 0.0, [NOT_READY]),
                          waits("ended", 3, 90.0, [NOT_READY], "ready"))["crossings"]
        self.assertEqual([c["generation"] for c in own], [3])
        loads = self.reduce(waits("opened", None, 0.0, [NOT_READY]),
                            ahead("started", 2, 0.0))["crossings"]
        self.assertEqual([(c["generation"], len(c["waits"])) for c in loads], [(2, 1)])
        # No load at all: a crossing all the same.
        self.assertEqual(
            self.outcomes(waits("opened", None, 0.0, [EYE]),
                          waits("ended", None, 5.0, [EYE], "seam_empty")),
            [(None, "unfinished", None)])

    def test_two_loads_in_one_file_and_two_runs_stay_apart(self):
        hatch = {"seam": "hatch", "to": "vault"}
        self.assertEqual(
            self.outcomes(ahead("started", 2, 0.0), ahead("released", 2, 9.0, "superseded"),
                          ahead("started", 3, 0.0, **hatch)),
            [(2, "released", "superseded"), (3, "unfinished", None)])
        kind, payload = ahead("started", 2, 0.0)
        lines = [run_start("a"), envelope("a", 1, kind, payload),
                 run_start("b"), envelope("b", 1, kind, payload)]
        self.assertEqual([c["run"] for c in REDUCER.reduce_lines(lines)["crossings"]], ["a", "b"])

    def test_a_file_that_begins_in_mid_crossing_says_what_it_did_not_see(self):
        # The wait and the swap.
        summary = self.reduce(waits("holders", 2, 800.0, [EYE]),
                              waits("ended", 2, 1400.0, [EYE], "ready"), swaps(2, 4500.0))
        (crossing,) = summary["crossings"]
        self.assertEqual(crossing["load"], {
            "started_in_file": False, "ready_ms": None, "held_ms": None, "end": None,
        })
        (wait,) = crossing["waits"]
        self.assertEqual((wait["opened_in_file"], wait["ms"], wait["holders"]),
                         (False, 1400.0, [{**EYE, "ms": 600.0}]))
        text = REDUCER.render_text(summary)
        self.assertIn("dispatched before this file's first event of it, not seen ready", text)
        self.assertIn("opened before this file's first event of it", text)
        # Only the wait's end: how long its holder held is not known, not zero.
        (crossing,) = self.reduce(waits("ended", 2, 1400.0, [EYE], "ready"))["crossings"]
        self.assertEqual(crossing["waits"][0]["holders"], [{**EYE, "ms": None}])
        # Ready and no start: the time from dispatch is in the event.
        (crossing,) = self.reduce(ahead("ready", 2, 3000.0), swaps(2, 4500.0))["crossings"]
        self.assertEqual((crossing["load"]["ready_ms"], crossing["load"]["held_ms"]),
                         (3000.0, 1500.0))

    def test_a_swapped_load_is_swapped_in_and_a_released_one_is_no_gap(self):
        def run(loads):
            level = {"gen": 3, "map": PRL}
            lines = [run_start("r"), envelope("r", 1, "load_phases", {
                "generation": 1, "prl": PRL, "phases": []}, level={"gen": 1, "map": PRL})]
            lines += [envelope("r", seq, *event) for seq, event in enumerate(loads, 2)]
            lines.append(envelope("r", 9, "unload", {
                "generation": 3, "prl": PRL, "unload_ms": 1.0}, level=level))
            return REDUCER.reduce_lines(lines)

        crossed = run([ahead("started", 2, 0.0), ahead("released", 2, 9.0, "window_empty"),
                       swaps(3, 9.0)])
        self.assertEqual({l["generation"]: l["status"] for l in crossed["loads"]},
                         {1: "revealed", 3: "swapped in"})
        self.assertEqual(crossed["generation_gaps"], [])
        # Without its crossing, generation 2 was cancelled.
        self.assertEqual(run([])["generation_gaps"], [{
            "run": "r", "generation": 2, "status": "cancelled"}])

    def test_a_file_with_no_crossing_prints_nothing_new(self):
        with SAMPLE.open(encoding="utf-8") as handle:
            summary = REDUCER.reduce_lines(handle)
        self.assertEqual(summary["crossings"], [])
        self.assertNotIn("rossing", REDUCER.render_text(summary))

    def test_a_malformed_crossing_event_is_counted_not_fatal(self):
        for (kind, payload), name in [
            (ahead("ready", 2, 5.0), "since_dispatch_ms"),
            (waits("opened", 2, 0.0, [NOT_READY]), "since_open_ms"),
            (falls_back(2, "timeout"), "holders"), (swaps(2, 5.0), "swap_frame_ms"),
        ]:
            broken = {**payload, name: "soon"}
            summary = REDUCER.reduce_lines([run_start("r"), envelope("r", 1, kind, broken)])
            self.assertEqual((summary["malformed"], summary["crossings"]), (1, []), kind)


class RecordedCrossingTests(unittest.TestCase):
    """A file the engine wrote: `seam_crossing_record_tests.rs` keeps it so."""

    @classmethod
    def setUpClass(cls):
        with CROSSINGS.open(encoding="utf-8") as handle:
            cls.summary = REDUCER.reduce_lines(handle)

    def test_every_crossing_reads_as_it_went(self):
        self.assertEqual((self.summary["malformed"], self.summary["unknown_kinds"]), (0, {}))
        self.assertEqual(
            [(c["generation"], c["from"], c["outcome"], c["reason"])
             for c in self.summary["crossings"]],
            [(1, "seam-source", "released", "window_empty"),
             (2, "seam-source", "restarted", "shadow_tier"),
             (3, "seam-source", "swapped", None),
             (4, "seam-destination", "loading screen", "timeout")])
        crossed = self.summary["crossings"][2]
        self.assertEqual((crossed["load"]["ready_ms"], crossed["load"]["held_ms"]),
                         (3000.0, 4000.0))
        self.assertEqual([(h["holder"], h["ms"]) for h in crossed["waits"][0]["holders"]],
                         [("not_ready", 1000.0), ("eye", 3000.0)])
        self.assertEqual((crossed["swap"]["swap_frame_ms"], crossed["swap"]["stepper_frames"],
                          crossed["swap"]["slowest_stage"]),
                         (3.0, 3, {"name": "data_script", "ms": 5.0}))

    def test_the_guide_shows_what_the_reducer_prints(self):
        printed = REDUCER.render_text(self.summary)
        section = "Crossings\n" + printed.split("\nCrossings\n")[1].rstrip()
        shown = f"```text\n{section}\n```" in DOCS.read_text(encoding="utf-8")
        self.assertTrue(shown, f"docs/agent-runs.md does not show:\n{section}")


if __name__ == "__main__":
    unittest.main()
