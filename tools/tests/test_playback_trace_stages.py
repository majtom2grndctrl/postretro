"""Tests for the playback reducer's stages mode (`playback_trace_reduce.py stages`).

Every record is synthetic and built here in the shape the engine writes
(`crates/postretro/src/playback/record/`, schema v2): rows with `cpu_ns` in
nanoseconds, `interval_us` in microseconds, and the drain columns of
`record/row.rs`, each pool's repack kind, copies and growth layers included.
"""

import contextlib
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path


def load_reducer_module():
    script = Path(__file__).parents[1] / "playback_trace_reduce.py"
    spec = importlib.util.spec_from_file_location("playback_trace_reduce_stages_test", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


R = load_reducer_module()
# Loading the script puts its modules' folder on the path.
from playback_reduce import stages_render as SR, stages_summary as S  # noqa: E402

DRAIN = dict(
    lightmap_admitted_items=0, lightmap_admitted_bytes=0, sh_admitted_items=0,
    sh_admitted_bytes=0, cold=False, cold_lightmap=False, cold_sh=False, pool_grew=False,
    lightmap_pool_grew=False, mask_pool_grew=False,
    lightmap_pool_repack="none", lightmap_pool_compaction_failed=False,
    lightmap_pool_repack_copies=0, lightmap_pool_growth_layers_copied=0,
    lightmap_pool_growth_layers_zeroed=0,
    mask_pool_repack="none", mask_pool_compaction_failed=False, mask_pool_repack_copies=0,
    mask_pool_growth_layers_copied=0, mask_pool_growth_layers_zeroed=0,
    lightmap_held=False, lightmap_post_hold_delta=0, lightmap_uncharged_bytes=0,
    lightmap_plan_in_flight=False, lightmap_plan_frames=0,
    lightmap_late_block_frames=0, sh_late_cluster_frames=0,
    sh_evicted_clusters=0, sh_released_words=0, sh_released_rows=0, sh_staged_bytes=0,
    sh_copy_commands=0, sh_placed_clusters=0, sh_placed_bytes=0, sh_installed_clusters=0,
    sh_installed_bytes=0, sh_phases_ns=None)

# The SH drain's phases, in the engine's order (`ShDrainPhase::ALL`).
SH_PHASES = ("targets", "promotion", "eviction_bookkeeping", "eviction_packing",
             "install_placement", "stream_send", "staging_acquire",
             "staging_copy", "copy_recording", "encoder_finish", "submit", "stream_land",
             "release", "pool_growth", "mover_depth_tiles", "diagnostics", "other")


def sh_phases(**ns):
    """A timed drain's phase map: every phase, zero unless named."""
    return {label: ns.get(label, 0) for label in SH_PHASES}

STAGES = ("total", "work", "lightmap_residency", "lightmap_drain", "render_sh_drain")


def row(frame, phase="route", interval_us=16_000, changes=(), gap=False, cpu="steady",
        **drain):
    fields = dict(DRAIN)
    fields.update(drain)
    if cpu == "steady":
        cpu = {"total": 10_000_000, "work": 8_000_000, "lightmap_residency": 200_000,
               "lightmap_drain": 300_000, "render_sh_drain": None}
    return {"frame": frame, "phase": phase, "pose": frame, "route_time_s": None,
            "interval_us": None if frame == 0 else interval_us, "changes": list(changes),
            "gap": gap, "cpu_ns": cpu, "ticks": None if cpu is None else 1, "drain": fields,
            "gpu": None}


def record(rows, cpu_timing="enabled", schema="postretro.camera_route_playback.v2"):
    timing = {"state": cpu_timing,
              "reason": None if cpu_timing == "enabled" else "POSTRETRO_CPU_TIMING=1 enables it"}
    return {"header": {"schema": schema, "pacing": "frame-locked", "hold_frames": 2,
                       "outcome": "complete", "abort_reason": None, "cpu_timing": timing},
            "rows": rows, "life_states": [], "memory_windows": []}


def with_cpu(r, **stages):
    r["cpu_ns"] = dict(r["cpu_ns"], **stages)
    return r


def run_cli(*args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = R.main(list(args))
    return code, out.getvalue(), err.getvalue()


def stage(summary, label):
    return next(s for s in summary["stages"] if s["stage"] == label)


class ChargingTests(unittest.TestCase):
    def setUp(self):
        # Frames 0-1 hold, 2-9 route. Frame 4 does the worst lightmap drain
        # and compacts; its own time is row 5's interval. Row 7 is the worst
        # interval, so it charges frame 6.
        rows = [row(0, "hold"), row(1, "hold")] + [row(k) for k in range(2, 10)]
        with_cpu(rows[4], lightmap_drain=189_000_000, total=200_000_000)
        rows[4]["drain"].update(lightmap_pool_repack="compaction",
                                lightmap_pool_repack_copies=1_076,
                                lightmap_admitted_items=3, lightmap_admitted_bytes=65_536)
        rows[5]["interval_us"] = 201_000
        rows[7]["interval_us"] = 250_000
        with_cpu(rows[6], render_sh_drain=40_000_000)
        rows[6]["drain"].update(mask_pool_repack="downward", mask_pool_repack_copies=6,
                                mask_pool_grew=True, pool_grew=True,
                                mask_pool_growth_layers_copied=3, cold_sh=True, cold=True,
                                sh_admitted_items=2, sh_admitted_bytes=4_096)
        self.summary = S.summarize_stages(record(rows))

    def test_a_stages_worst_frame_names_the_row_after_it_as_its_interval(self):
        worst = stage(self.summary, "lightmap_drain")["worst"]
        self.assertEqual(worst["frame"], 4)
        self.assertEqual(worst["stage_ns"], 189_000_000)
        self.assertEqual(worst["interval_row"], 5)
        self.assertEqual(worst["interval_us"], 201_000, "frame 4's time is row 5's interval")
        self.assertFalse(worst["window_close"])

    def test_a_compaction_frames_drain_facts_name_its_kind_copies_and_bytes(self):
        facts = stage(self.summary, "lightmap_drain")["worst"]["drain"]
        self.assertEqual(facts["pools"]["lightmap"]["repack"], "compaction")
        self.assertEqual(facts["pools"]["lightmap"]["repack_copies"], 1_076)
        self.assertEqual(facts["pools"]["mask"]["repack"], "none")
        self.assertEqual(facts["admitted_bytes"], {"lightmap": 65_536, "sh": 0})
        self.assertFalse(facts["pools"]["lightmap"]["grew"])
        text = SR.facts_text(facts)
        self.assertIn("lightmap pool compaction x1076", text)
        self.assertIn("lm 3/64.0 KiB", text)
        self.assertNotIn("mask pool", text, "a pool that did nothing is left out")

    def test_a_compaction_with_no_copy_order_reads_failed_beside_its_fallback(self):
        # The planner's whole search ran, then the pool fell back to the
        # downward pass: the repack kind alone would hide the cost.
        rows = [row(k) for k in range(0, 4)]
        with_cpu(rows[2], lightmap_drain=150_000_000)
        rows[2]["drain"].update(lightmap_pool_compaction_failed=True,
                                lightmap_pool_repack="downward", lightmap_pool_repack_copies=4)
        facts = stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]["drain"]
        self.assertTrue(facts["pools"]["lightmap"]["compaction_failed"])
        self.assertFalse(facts["pools"]["mask"]["compaction_failed"])
        self.assertIn("lightmap pool compaction failed, downward x4", SR.facts_text(facts))
        rows[2]["drain"].update(lightmap_pool_repack="none", lightmap_pool_repack_copies=0)
        facts = stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]["drain"]
        self.assertIn("lightmap pool compaction failed", SR.facts_text(facts))

    def test_a_worst_interval_charges_the_frame_before_it(self):
        worst = self.summary["worst_rows"][0]
        self.assertEqual((worst["row"], worst["interval_us"]), (7, 250_000))
        self.assertEqual(worst["charged_frame"], 6)
        self.assertEqual(worst["cpu_ns"]["render_sh_drain"], 40_000_000)
        pools = worst["drain"]["pools"]
        self.assertEqual(pools["mask"], {"repack": "downward", "compaction_failed": False,
                                         "repack_copies": 6, "grew": True,
                                         "growth_layers_copied": 3,
                                         "growth_layers_zeroed": 0})
        self.assertEqual(worst["drain"]["cold"], {"lightmap": False, "sh": True})
        text = SR.facts_text(worst["drain"])
        self.assertIn("mask pool downward x6, grew (3 layers copied)", text)
        self.assertIn("cold sh", text)
        self.assertEqual(self.summary["worst_rows"][1]["row"], 5)
        self.assertEqual(self.summary["worst_rows"][1]["charged_frame"], 4)

    def test_the_first_route_rows_interval_charges_the_last_hold_frame(self):
        # Row 2 is a route row; its interval is hold frame 1's time.
        rows = self.summary["worst_rows"]
        first = next(entry for entry in rows if entry["row"] == 2)
        self.assertEqual((first["charged_frame"], first["charged_phase"]), (1, "hold"))

    def test_figures_cover_unmarked_route_rows_only(self):
        self.assertEqual(self.summary["record"]["unmarked_route_rows"], 8)
        self.assertEqual(self.summary["intervals"]["all"]["n"], 8)
        self.assertEqual(self.summary["intervals"]["all"]["max_us"], 250_000)


class HoldAndGrowthTests(unittest.TestCase):
    """A worst frame shows the lightmap pools' hold and a spread growth's
    progress: a plan in flight, the delta and uncharged bytes of the first
    batch after the hold, and the layers each frame copied and zeroed."""

    def worst_facts(self, **drain):
        rows = [row(k) for k in range(0, 4)]
        with_cpu(rows[2], lightmap_drain=50_000_000)
        rows[2]["drain"].update(drain)
        return stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]["drain"]

    def test_a_held_frame_with_a_plan_in_flight_reads_both(self):
        facts = self.worst_facts(lightmap_held=True, lightmap_plan_in_flight=True)
        self.assertEqual(facts["hold"], {"held": True, "plan_in_flight": True, "plan_frames": 0,
                                         "post_hold_delta": 0, "uncharged_bytes": 0})
        self.assertIn("lm held, plan in flight", SR.facts_text(facts))

    def test_the_first_frame_after_a_hold_reads_its_delta_and_uncharged_bytes(self):
        facts = self.worst_facts(lightmap_post_hold_delta=37, lightmap_uncharged_bytes=196_608,
                                 lightmap_plan_frames=3)
        self.assertEqual(facts["hold"]["post_hold_delta"], 37)
        self.assertEqual(facts["hold"]["uncharged_bytes"], 196_608)
        text = SR.facts_text(facts)
        # `lightmap_plan_frames` counts lightmap drains.
        self.assertIn("lm plan landed after 3 drains, post-hold delta 37, uncharged 192.0 KiB",
                      text)
        self.assertNotIn("held", text, "the hold ended before this frame's drain")

    def test_a_spread_repacks_later_slice_reads_slice_with_its_copies(self):
        # The plan's kind showed on the frame it took effect; a later slice's
        # row reads kind `none` with the copies it recorded.
        facts = self.worst_facts(lightmap_held=True, lightmap_pool_repack_copies=256)
        self.assertEqual(facts["pools"]["lightmap"]["repack"], "none")
        text = SR.facts_text(facts)
        self.assertIn("lightmap pool slice x256", text)
        self.assertIn("lm held", text)
        facts = self.worst_facts(lightmap_pool_repack="compaction",
                                 lightmap_pool_repack_copies=256)
        self.assertIn("lightmap pool compaction x256", SR.facts_text(facts))
        self.assertNotIn("slice", SR.facts_text(facts))

    def test_a_growth_slice_frame_reads_growing_and_the_swap_reads_grew(self):
        facts = self.worst_facts(lightmap_held=True, lightmap_pool_growth_layers_copied=2,
                                 lightmap_pool_growth_layers_zeroed=2)
        self.assertEqual(facts["pools"]["lightmap"]["growth_layers_zeroed"], 2)
        text = SR.facts_text(facts)
        self.assertIn("lightmap pool growing (2 layers copied, 2 zeroed)", text)
        self.assertIn("lm held", text)
        facts = self.worst_facts(lightmap_pool_grew=True, pool_grew=True,
                                 lightmap_pool_growth_layers_copied=1)
        self.assertIn("lightmap pool grew (1 layers copied)", SR.facts_text(facts))

    def test_a_quiet_frame_says_nothing_of_holds_or_growth(self):
        text = SR.facts_text(self.worst_facts())
        self.assertNotIn("lm held", text)
        self.assertNotIn("pool", text)

    def test_a_record_from_before_the_hold_columns_reads_them_none(self):
        rows = [row(k) for k in range(0, 4)]
        for r in rows:
            for key in [k for k in r["drain"] if k.startswith("lightmap_plan")
                        or k in ("lightmap_held", "lightmap_post_hold_delta",
                                 "lightmap_uncharged_bytes")
                        or k.endswith("growth_layers_zeroed")]:
                del r["drain"][key]
        with_cpu(rows[2], lightmap_drain=9_000_000)
        rows[2]["drain"].update(lightmap_pool_growth_layers_copied=2)
        facts = stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]["drain"]
        self.assertEqual(set(facts["hold"].values()), {None})
        self.assertIsNone(facts["pools"]["mask"]["growth_layers_zeroed"])
        text = SR.facts_text(facts)
        self.assertIn("lm hold ?", text)
        self.assertNotIn("lm held", text)
        self.assertIn("lightmap pool growing (2 layers copied, zeroed ?)", text)
        self.assertNotIn("mask pool", text, "no growth, so no zeroed layers to read")

    def test_a_record_with_some_hold_columns_reads_the_missing_ones_unrecorded(self):
        # The hold's own columns came before the plan's.
        rows = [row(k) for k in range(0, 4)]
        for r in rows:
            for key in [k for k in r["drain"] if k.startswith("lightmap_plan")]:
                del r["drain"][key]
        with_cpu(rows[2], lightmap_drain=9_000_000)
        rows[2]["drain"].update(lightmap_held=True)
        facts = stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]["drain"]
        self.assertIn("lm held, plan in flight ?, plan drains ?", SR.facts_text(facts))


class MarkedRowTests(unittest.TestCase):
    def test_hold_no_draw_change_and_gap_rows_leave_every_figure(self):
        rows = [row(k) for k in range(0, 8)]
        rows[0]["phase"] = "hold"
        rows[1]["phase"] = "no_draw"
        rows[2]["gap"] = True
        rows[2]["interval_us"] = 900_000
        for r in rows[6:]:
            r["changes"] = ["vsync"]
        for r in (rows[0], rows[1], rows[2], rows[6]):
            with_cpu(r, lightmap_drain=500_000_000)
        rows[6]["interval_us"] = 800_000
        summary = S.summarize_stages(record(rows))
        self.assertEqual(summary["record"]["unmarked_route_rows"], 3)
        self.assertEqual(summary["intervals"]["all"]["max_us"], 16_000)
        worst = stage(summary, "lightmap_drain")
        self.assertEqual(worst["ran"], 3)
        self.assertEqual(worst["worst"]["stage_ns"], 300_000, "no marked frame is a worst")
        self.assertEqual([r["row"] for r in summary["worst_rows"]], [3, 4, 5])

    def test_a_worst_frames_interval_row_reports_its_marks(self):
        rows = [row(k) for k in range(0, 4)]
        with_cpu(rows[2], lightmap_drain=9_000_000)
        rows[3]["gap"] = True
        worst = stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]
        self.assertEqual(worst["interval_row_marks"], ["gap"])
        self.assertIn("(gap)", SR.interval_cell(worst))

    def test_the_last_frames_interval_row_is_missing(self):
        rows = [row(k) for k in range(0, 3)]
        with_cpu(rows[2], lightmap_drain=9_000_000)
        worst = stage(S.summarize_stages(record(rows)), "lightmap_drain")["worst"]
        self.assertIsNone(worst["interval_us"])
        self.assertEqual(worst["interval_note"], "the record holds no row after it")


class WindowCloseTests(unittest.TestCase):
    def setUp(self):
        rows = [row(k) for k in range(0, 250)]
        # Window closes ride rows 120 and 240; frame 119's drain is worst.
        rows[120]["interval_us"] = 60_000
        rows[240]["interval_us"] = 55_000
        rows[50]["interval_us"] = 30_000
        with_cpu(rows[119], lightmap_drain=20_000_000)
        with_cpu(rows[30], lightmap_drain=5_000_000)
        self.summary = S.summarize_stages(record(rows))

    def test_rows_whose_frame_is_a_multiple_of_the_window_are_flagged(self):
        flags = {entry["row"]: entry["window_close"] for entry in self.summary["worst_rows"]}
        self.assertTrue(flags[120] and flags[240])
        self.assertFalse(flags[50])
        self.assertEqual(self.summary["record"]["window_close_rows"], 2)
        self.assertFalse(S.is_window_close(0), "frame 0 closes no window")

    def test_interval_figures_are_given_with_and_without_window_close_rows(self):
        self.assertEqual(self.summary["intervals"]["all"]["max_us"], 60_000)
        self.assertEqual(self.summary["intervals"]["all"]["n"], 249)
        kept = self.summary["intervals"]["without_window_close"]
        self.assertEqual((kept["n"], kept["max_us"]), (247, 30_000))
        self.assertEqual(self.summary["worst_rows_without_window_close"][0]["row"], 50)
        self.assertNotIn(120, [e["row"] for e in self.summary["worst_rows_without_window_close"]])

    def test_a_stages_worst_is_given_without_frames_whose_interval_closes_a_window(self):
        lightmap = stage(self.summary, "lightmap_drain")
        self.assertEqual(lightmap["worst"]["frame"], 119)
        self.assertTrue(lightmap["worst"]["window_close"])
        self.assertEqual(lightmap["worst_without_window_close"]["frame"], 30)
        text = SR.render_stages_text(self.summary)
        self.assertIn("worst without them", text)
        self.assertIn("window-close rows left out", text)


class AbsentStageTests(unittest.TestCase):
    def test_cpu_timing_off_reads_unavailable_with_its_reason(self):
        rows = [row(k, cpu=None) for k in range(0, 5)]
        summary = S.summarize_stages(record(rows, cpu_timing="disabled"))
        self.assertEqual(summary["stages"], [])
        self.assertIn("POSTRETRO_CPU_TIMING=1", summary["stages_unavailable"])
        self.assertEqual(summary["intervals"]["all"]["n"], 4, "intervals need no timing")
        self.assertIn("unavailable: CPU timing was off",
                      SR.render_stages_text(summary))

    def test_a_stage_that_never_ran_reads_absent_not_zero(self):
        rows = [row(k) for k in range(0, 5)]
        sh = stage(S.summarize_stages(record(rows)), "render_sh_drain")
        self.assertEqual(sh["ran"], 0)
        self.assertIsNone(sh["worst"])
        self.assertEqual(sh["absent"], "it ran on no unmarked route frame")

    def test_a_stage_absent_on_some_frames_counts_only_those_it_ran(self):
        rows = [row(k) for k in range(0, 5)]
        with_cpu(rows[3], render_sh_drain=0)
        with_cpu(rows[4], render_sh_drain=7)
        sh = stage(S.summarize_stages(record(rows)), "render_sh_drain")
        self.assertEqual(sh["ran"], 2, "a zero ran; a null did not")
        self.assertEqual(sh["worst"]["frame"], 4)

    def test_a_record_from_before_the_repack_columns_reads_them_unrecorded(self):
        rows = [row(k) for k in range(0, 4)]
        for r in rows:
            for key in [k for k in r["drain"]
                        if "repack" in k or "layers_copied" in k or "compaction_failed" in k]:
                del r["drain"][key]
        with_cpu(rows[2], lightmap_drain=9_000_000)
        facts = stage(S.summarize_stages(record(rows)), "lightmap_drain")[
            "worst"]["drain"]
        self.assertIsNone(facts["pools"]["lightmap"]["repack"])
        self.assertIn("lightmap pool repack ?", SR.facts_text(facts))
        for r in rows:
            for key in [k for k in r["drain"] if k.endswith("_pool_grew")]:
                del r["drain"][key]
        facts = stage(S.summarize_stages(record(rows)), "lightmap_drain")[
            "worst"]["drain"]
        self.assertIn("lightmap pool ?; mask pool ?", SR.facts_text(facts))


class ShDrainTests(unittest.TestCase):
    """The SH drain's facts and phases on its worst frames, the summed worst
    frames of the streaming drains, and the phase summary over the run."""

    INSTALL_BYTES = 15_464_856

    def rows(self):
        rows = [row(k) for k in range(0, 10)]
        for r in rows[2:]:
            with_cpu(r, render_sh_drain=150_000)
            r["drain"]["sh_phases_ns"] = sh_phases(targets=20_000, promotion=10_000,
                                                   other=100_000)
        # Frame 3 installs one large cluster: the worst SH drain.
        with_cpu(rows[3], render_sh_drain=9_000_000, lightmap_drain=1_000_000)
        rows[3]["drain"].update(
            sh_admitted_items=1, sh_admitted_bytes=self.INSTALL_BYTES, sh_placed_clusters=1,
            sh_placed_bytes=self.INSTALL_BYTES, sh_installed_clusters=1,
            sh_installed_bytes=self.INSTALL_BYTES, sh_staged_bytes=16_000_000,
            sh_copy_commands=1_900,
            sh_phases_ns=sh_phases(targets=10_000, install_placement=800_000,
                                   stream_send=3_000_000, staging_acquire=50_000,
                                   staging_copy=2_000_000, copy_recording=400_000,
                                   encoder_finish=1_000_000, submit=500_000,
                                   release=1_000_000, other=40_000))
        # Frame 5 admits nothing and evicts a cohort.
        with_cpu(rows[5], render_sh_drain=4_000_000)
        rows[5]["drain"].update(
            sh_evicted_clusters=3, sh_released_words=12_000, sh_released_rows=40,
            sh_staged_bytes=2_097_152, sh_copy_commands=412,
            sh_phases_ns=sh_phases(eviction_bookkeeping=2_500_000, eviction_packing=1_000_000,
                                   submit=300_000, other=100_000))
        # Frame 6 is neither drain's worst alone, but the worst summed.
        with_cpu(rows[6], lightmap_drain=8_000_000, render_sh_drain=2_500_000)
        # Frame 7 does the worst lightmap drain.
        with_cpu(rows[7], lightmap_drain=9_000_000)
        rows[4]["gpu"] = {"frame_us": 9_000.0, "lightmap_drain_us": 300.0,
                          "sh_upload_us": 900.0}
        rows[6]["gpu"] = {"frame_us": 9_000.0, "lightmap_drain_us": 1_000.0,
                          "sh_upload_us": None}
        return rows

    def setUp(self):
        self.summary = S.summarize_stages(record(self.rows()))

    def test_the_worst_sh_drain_frame_carries_its_facts_and_phases(self):
        worst = stage(self.summary, "render_sh_drain")["worst"]
        self.assertEqual(worst["frame"], 3)
        sh = worst["drain"]["sh"]
        self.assertEqual((sh["installed_clusters"], sh["installed_bytes"]),
                         (1, self.INSTALL_BYTES))
        self.assertEqual((sh["staged_bytes"], sh["copy_commands"]), (16_000_000, 1_900))
        self.assertEqual(sh["phases_ns"]["stream_send"], 3_000_000)
        # render_sh_drain less every phase: the time outside the meter.
        self.assertEqual(sh["unattributed_ns"], 9_000_000 - 8_800_000)
        text = SR.facts_text(worst["drain"])
        self.assertIn("sh placed 1/14.7 MiB, installed 1/14.7 MiB, staged 15.3 MiB x1900", text)
        rendered = SR.render_stages_text(self.summary)
        self.assertIn("render_sh_drain worst frames by SH drain phase", rendered)
        self.assertIn("stream_send", rendered)

    def test_an_eviction_frames_facts_read_its_words_and_rows(self):
        facts = S.drain_facts(self.rows()[5])
        self.assertEqual(facts["sh"]["evicted_clusters"], 3)
        self.assertIn("sh evicted 3 (12000 words, 40 rows), staged 2.0 MiB x412",
                      SR.facts_text(facts))
        self.assertEqual(SR.facts_text(S.drain_facts(self.rows()[2])), "lm 0/0 B, sh 0/0 B",
                         "a drain that did nothing says nothing more of SH")

    def test_the_summed_worst_frames_add_the_drains_cpu_and_gpu(self):
        summed = self.summary["summed_worst"]
        cpu = summed["cpu_ns"]["worst"]
        self.assertEqual((cpu["frame"], cpu["sum"]), (6, 10_500_000))
        self.assertEqual((cpu["lightmap"], cpu["sh"]), (8_000_000, 2_500_000))
        self.assertEqual(cpu["interval_row"], 7)
        self.assertEqual(stage(self.summary, "lightmap_drain")["worst"]["frame"], 7)
        gpu = summed["gpu_us"]["worst"]
        self.assertEqual((gpu["frame"], gpu["sum"]), (4, 1_200.0))
        self.assertEqual((gpu["lightmap"], gpu["sh"]), (300.0, 900.0))
        # A span absent on its frame adds nothing and reads absent.
        rows = self.rows()
        rows[4]["gpu"] = None
        gpu = S.summarize_stages(record(rows))["summed_worst"]["gpu_us"]["worst"]
        self.assertEqual((gpu["frame"], gpu["sum"], gpu["sh"]), (6, 1_000.0, None))
        rendered = SR.render_stages_text(self.summary)
        self.assertIn("Worst frames by every streaming drain summed", rendered)
        self.assertIn("CPU lightmap_drain + probe_drain + render_sh_drain", rendered)

    def test_the_phase_summary_reads_medians_worsts_cost_per_mib_and_dominant_phases(self):
        phases = self.summary["sh_phases"]
        self.assertEqual(phases["drains"], 8)
        self.assertEqual(phases["install_drains"], 1)
        by = {p["phase"]: p for p in phases["phases"]}
        self.assertEqual([p["phase"] for p in phases["phases"]], list(SH_PHASES))
        self.assertEqual(by["targets"]["ran"], 7, "the eviction drain entered no targets")
        self.assertEqual(by["targets"]["max_ns"], 20_000)
        self.assertEqual(by["targets"]["median_ns"], 20_000)
        self.assertEqual(by["pool_growth"]["ran"], 0)
        self.assertIsNone(by["pool_growth"]["median_ns"])
        mib = self.INSTALL_BYTES / (1 << 20)
        self.assertAlmostEqual(by["stream_send"]["ns_per_placed_mib"], 3_000_000 / mib)
        dominant = phases["dominant"]
        self.assertEqual(dominant["install_drains"]["phase"], "stream_send")
        self.assertAlmostEqual(dominant["install_drains"]["share"], 3_000_000 / 8_800_000)
        self.assertEqual(dominant["eviction_drains"]["drains"], 1)
        self.assertEqual(dominant["eviction_drains"]["phase"], "eviction_bookkeeping")
        # Frame 6's 2.5 ms drain carries 0.13 ms of phases.
        self.assertEqual(phases["unattributed"]["max_ns"], 2_370_000)
        rendered = SR.render_stages_text(self.summary)
        self.assertIn("SH drain phases over unmarked route drains", rendered)
        self.assertIn("install drains: 1, dominated by stream_send (34% of their phase time)",
                      rendered)
        self.assertIn("eviction drains (evicted, placed nothing): 1, dominated by "
                      "eviction_bookkeeping", rendered)

    def test_install_drains_are_the_drains_that_placed(self):
        # Frame 3 places; its batch lands in frame 4, which only installs.
        rows = self.rows()
        rows[3]["drain"].update(sh_installed_clusters=0, sh_installed_bytes=0)
        rows[4]["drain"].update(sh_installed_clusters=1, sh_installed_bytes=self.INSTALL_BYTES)
        phases = S.summarize_stages(record(rows))["sh_phases"]
        self.assertEqual(phases["install_drains"], 1)
        self.assertAlmostEqual(phases["placed_mib"], self.INSTALL_BYTES / (1 << 20))
        self.assertEqual(phases["dominant"]["install_drains"]["phase"], "stream_send")

    def test_time_per_placed_mib_covers_every_drain_a_placement_ran_in(self):
        # Frame 3's cluster was placed over frames 2 and 3: frame 2 ran
        # placement and placed nothing. Its time counts per placed MiB.
        rows = self.rows()
        rows[2]["drain"]["sh_phases_ns"]["install_placement"] = 600_000
        phases = S.summarize_stages(record(rows))["sh_phases"]
        self.assertEqual((phases["install_drains"], phases["placement_drains"]), (1, 2))
        by = {p["phase"]: p for p in phases["phases"]}
        mib = self.INSTALL_BYTES / (1 << 20)
        self.assertAlmostEqual(by["install_placement"]["ns_per_placed_mib"], 1_400_000 / mib)
        self.assertEqual(phases["dominant"]["install_drains"]["drains"], 1)
        self.assertIn("1 placed 14.7 MiB; placement ran in 2,",
                      SR.render_stages_text(S.summarize_stages(record(rows))))

    def test_a_record_from_before_placement_reads_installs_as_placed(self):
        rows = self.rows()
        for r in rows:
            del r["drain"]["sh_placed_clusters"]
            del r["drain"]["sh_placed_bytes"]
        phases = S.summarize_stages(record(rows))["sh_phases"]
        self.assertEqual(phases["install_drains"], 1)
        self.assertEqual(phases["dominant"]["install_drains"]["phase"], "stream_send")

    def test_cpu_timing_off_leaves_gpu_sums_and_reads_the_rest_unavailable(self):
        rows = self.rows()
        for r in rows:
            r["cpu_ns"] = None
            r["drain"]["sh_phases_ns"] = None
        summary = S.summarize_stages(record(rows, cpu_timing="disabled"))
        self.assertIsNone(summary["sh_phases"])
        self.assertIsNone(summary["summed_worst"]["cpu_ns"])
        self.assertEqual(summary["summed_worst"]["cpu_unavailable"], "CPU timing was off")
        self.assertEqual(summary["summed_worst"]["gpu_us"]["worst"]["frame"], 4)
        self.assertEqual(S.drain_facts(rows[5])["sh"]["evicted_clusters"], 3,
                         "facts count untimed")
        self.assertIn("CPU timing was off", SR.render_stages_text(summary))

    def test_no_gpu_row_reads_the_gpu_sum_unavailable(self):
        rows = self.rows()
        for r in rows:
            r["gpu"] = None
        summed = S.summarize_stages(record(rows))["summed_worst"]
        self.assertIsNone(summed["gpu_us"])
        self.assertIn("no unmarked route row carries a GPU span", summed["gpu_unavailable"])

    def test_a_record_from_before_the_sh_fields_reads_them_unrecorded(self):
        rows = self.rows()
        for r in rows:
            for key in [k for k in r["drain"] if k.startswith("sh_")
                        and k not in ("sh_admitted_items", "sh_admitted_bytes",
                                      "sh_late_cluster_frames")]:
                del r["drain"][key]
        summary = S.summarize_stages(record(rows))
        worst = stage(summary, "render_sh_drain")["worst"]
        self.assertIsNone(worst["drain"]["sh"]["installed_bytes"])
        self.assertIsNone(worst["drain"]["sh"]["unattributed_ns"])
        self.assertIn("sh drain ?", SR.facts_text(worst["drain"]))
        self.assertIsNone(summary["sh_phases"])
        rendered = SR.render_stages_text(summary)
        self.assertIn("no phase times", rendered)
        self.assertIn("unavailable: no unmarked route row carries SH phase times", rendered)

    def test_a_malformed_sh_field_exits_2(self):
        bad = record(self.rows())
        bad["rows"][3]["drain"]["sh_phases_ns"]["submit"] = 1.5
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "run.playback.json"
            path.write_text(json.dumps(bad), encoding="utf-8")
            code, _, err = run_cli("stages", "--record", str(path))
        self.assertEqual(code, 2)
        self.assertIn("record row 3: `drain.sh_phases_ns.submit` is not an integer", err)


# The write stream's row fields (`record/row.rs`), quiet: nothing landed,
# nothing waits, the stream thread idle.
STREAM = dict(
    sh_slices_landed=0, sh_batch_out=False, sh_stream_batches=0, sh_stream_build_ns=0,
    sh_stream_batch_bytes=0, sh_stream_busy_ns=0, sh_stream_staging_created=0, sh_carried_clusters=0,
    sh_waiting_clusters=0, sh_longest_wait_drains=0, sh_longest_mandatory_wait_drains=0,
    sh_longest_wait_while_mandatory_drains=0, sh_in_hand_bytes=0, sh_largest_landed_bytes=0,
    sh_largest_landed_drains=0)
MIB = 1 << 20


class ShStreamTests(unittest.TestCase):
    """The write stream's figures a stream run reads: the in-hand peak, the
    longest waits, landings, the build cost per MiB with the staging it
    created, frames over SH's CPU share, the worst frame that admitted
    nothing, and the frame thread outside the drains while the stream thread
    builds against while it idles."""

    def rows(self):
        rows = [row(k, **STREAM) for k in range(0, 12)]
        for r in rows:
            with_cpu(r, render_sh_drain=500_000)
        # The stream thread builds during frames 2-4, and the frame thread's
        # other work runs a millisecond longer there.
        for k in (2, 3, 4):
            rows[k]["drain"].update(sh_stream_busy_ns=2_000_000 + k, sh_batch_out=True)
            with_cpu(rows[k], work=9_000_000)
        rows[3]["drain"].update(sh_in_hand_bytes=40 * MIB, sh_waiting_clusters=2,
                                sh_longest_wait_drains=3, sh_longest_mandatory_wait_drains=2,
                                sh_carried_clusters=1, sh_slices_landed=4)
        rows[4]["drain"].update(sh_in_hand_bytes=24 * MIB, sh_longest_wait_drains=5)
        # Frame 5 lands a 15 MiB cluster four drains after its placement.
        rows[5]["drain"].update(sh_largest_landed_bytes=15 * MIB, sh_largest_landed_drains=4,
                                sh_stream_batches=2, sh_stream_build_ns=6_000_000,
                                sh_stream_batch_bytes=12 * MIB, sh_staged_bytes=MIB,
                                sh_stream_staging_created=1,
                                sh_installed_clusters=2, sh_installed_bytes=16 * MIB)
        # Frame 6 lands a small cluster, slowest of all.
        rows[6]["drain"].update(sh_largest_landed_bytes=MIB, sh_largest_landed_drains=6,
                                sh_stream_batches=1, sh_stream_build_ns=1_000_000,
                                sh_stream_batch_bytes=4 * MIB, sh_staged_bytes=MIB)
        # Frame 9 lands a slice of a batch still building: staged bytes,
        # no batch, which build time per MiB leaves out.
        rows[9]["drain"].update(sh_staged_bytes=2 * MIB, sh_slices_landed=2)
        # Frames 7 and 8 pass SH's 1 ms share; only 8 admitted nothing.
        with_cpu(rows[7], render_sh_drain=3_000_000)
        rows[7]["drain"].update(sh_admitted_items=1, sh_admitted_bytes=MIB)
        with_cpu(rows[8], render_sh_drain=2_000_000)
        rows[8]["drain"].update(sh_evicted_clusters=40)
        return rows

    def setUp(self):
        self.summary = S.summarize_stages(record(self.rows()))
        self.stream = self.summary["sh_stream"]

    def test_peaks_waits_and_landings(self):
        self.assertEqual(self.stream["in_hand_peak"], {"value": 40 * MIB, "frame": 3})
        self.assertEqual(self.stream["longest_wait"], {"value": 5, "frame": 4})
        self.assertEqual(self.stream["longest_mandatory_wait"], {"value": 2, "frame": 3})
        self.assertEqual(self.stream["carried_peak"], {"value": 1, "frame": 3})
        landing = self.stream["landing"]
        self.assertEqual(landing["landings"], 2)
        self.assertEqual(landing["slowest"], {"frame": 6, "bytes": MIB, "drains": 6})
        self.assertEqual(landing["largest"], {"frame": 5, "bytes": 15 * MIB, "drains": 4})
        self.assertEqual(landing["large"], {"n": 1, "median_drains": 4, "max_drains": 4})

    def test_build_cost_per_mib_and_staging_created(self):
        build = self.stream["build"]
        self.assertEqual((build["batches"], build["build_ns"]), (3, 7_000_000))
        self.assertEqual(build["batch_bytes"], 16 * MIB,
                         "each batch's whole bytes, not the slices staged where they land")
        self.assertAlmostEqual(build["build_ns_per_mib"], 7_000_000 / 16)
        self.assertEqual((build["staging_created"], build["staging_created_frames"]), (1, [5]))

    def test_frames_over_shs_share_and_the_worst_that_admitted_nothing(self):
        share = self.stream["over_share"]
        self.assertEqual((share["over"], share["timed"]), (2, 12))
        self.assertEqual(share["worst"], {"frame": 7, "ns": 3_000_000})
        nothing = self.stream["worst_admitting_nothing"]
        self.assertEqual((nothing["frame"], nothing["ns"]), (8, 2_000_000))
        self.assertEqual(nothing["sh"]["evicted_clusters"], 40)

    def test_stages_outside_the_drains_while_the_stream_builds_against_idle(self):
        rows = self.stream["contention"]
        building, idle = rows["building"], rows["idle"]
        self.assertEqual((building["frames"], idle["frames"]), (3, 9))
        # work less lightmap_drain (0.3 ms) and render_sh_drain.
        self.assertEqual(building["outside_drains"]["median_ns"], 8_200_000)
        self.assertEqual(idle["outside_drains"]["median_ns"], 7_200_000)
        self.assertEqual(idle["outside_drains"]["n"], 9)
        self.assertEqual(building["busy_ns"]["median_ns"], 2_000_003)
        self.assertIsNone(idle["busy_ns"])
        self.assertEqual(list(building["stages"]), ["lightmap_residency"],
                         "every stage but the aggregates and both drains")

    def test_a_worst_frame_reads_its_stream_facts(self):
        text = SR.facts_text(S.drain_facts(self.rows()[3]))
        self.assertIn("4 slices, carried 1, waiting 2 (longest 3 drains, mandatory 2), "
                      "in hand 40.0 MiB, batch out", text)
        text = SR.facts_text(S.drain_facts(self.rows()[5]))
        self.assertIn("2 batches built in 6.000 ms", text)
        rendered = SR.render_stages_text(self.summary)
        for line in ("SH write stream over unmarked route rows",
                     "in hand peak: 40.0 MiB (frame 3)",
                     "longest wait: 5 drains (frame 4); mandatory: 2 drains (frame 3)",
                     "large clusters (>= 4.0 MiB): 1 landed, median 4 drains, max 4 drains",
                     "3 batches, 7.000 ms for 16.0 MiB built, 0.438 ms per MiB; "
                     "1 staging buffers created (frames 5)",
                     "render_sh_drain over SH's 1.000 ms share: 2 of 12 frames, worst "
                     "3.000 ms (frame 7)",
                     "worst render_sh_drain admitting nothing: 2.000 ms (frame 8)",
                     "outside drains      3           8.200      8.200   9       7.200"):
            self.assertIn(line, rendered)

    def test_cpu_timing_off_keeps_the_counted_figures(self):
        rows = self.rows()
        for r in rows:
            r["cpu_ns"] = None
        stream = S.summarize_stages(record(rows, cpu_timing="disabled"))["sh_stream"]
        self.assertEqual(stream["in_hand_peak"]["value"], 40 * MIB)
        self.assertIsNone(stream["over_share"])
        self.assertIsNone(stream["contention"])
        self.assertEqual(stream["cpu_unavailable"], "CPU timing was off")

    def test_a_record_from_before_the_stream_fields_reads_it_unavailable(self):
        rows = [row(k) for k in range(0, 4)]
        summary = S.summarize_stages(record(rows))
        self.assertIsNone(summary["sh_stream"])
        self.assertIn("unavailable: no unmarked route row carries the stream's fields",
                      SR.render_stages_text(summary))

    def test_a_malformed_stream_flag_exits_2(self):
        bad = record(self.rows())
        bad["rows"][3]["drain"]["sh_batch_out"] = 1
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "run.playback.json"
            path.write_text(json.dumps(bad), encoding="utf-8")
            code, _, err = run_cli("stages", "--record", str(path))
        self.assertEqual(code, 2)
        self.assertIn("record row 3: `drain.sh_batch_out` is not a boolean", err)


BUDGET = dict(sh_budget_ns=600_000, sh_budget_raised=False, sh_landing_bound_bytes=MIB)


class WaitingBudgetTests(unittest.TestCase):
    """The waiting budget's replay figures: lateness as a player
    sees it (the longest wait while mandatory with the budget then, late
    cluster-frames in total and the longest unbroken late run), the longest
    mandatory wait with the budget then, the budget's peak and how long it
    stayed raised, frames where both streaming drains together passed 4 ms
    with how far over, and frames where SH's GPU upload passed 0.5 ms with
    the worst."""

    def rows(self):
        rows = [row(k, **STREAM, **BUDGET) for k in range(0, 16)]
        for r in rows:
            with_cpu(r, render_sh_drain=500_000)
        # A raise over frames 3-7 to the 3.0 ms cap, then back down over 8-9;
        # a second, one-drain raise at frame 12.
        for k, budget in zip(range(3, 10), (1_000, 1_400, 1_800, 3_000, 3_000, 2_600, 2_200)):
            rows[k]["drain"].update(sh_budget_ns=budget * 1_000, sh_budget_raised=True,
                                    sh_landing_bound_bytes=min(budget * MIB // 600, 4 * MIB))
        rows[12]["drain"].update(sh_budget_ns=1_000_000, sh_budget_raised=True)
        rows[7]["drain"].update(sh_longest_mandatory_wait_drains=30)
        # Waited 30 drains in all, 12 of them while mandatory, at frame 5.
        rows[5]["drain"].update(sh_longest_wait_while_mandatory_drains=12)
        # Late cluster-frames: a run of three from frame 2, one of two from 10.
        for k, late in ((2, 1), (3, 2), (4, 3), (10, 5), (11, 1)):
            rows[k]["drain"].update(sh_late_cluster_frames=late)
        # Frames 5 and 6 pass the drains' shared 4 ms, by 0.5 and 1.2 ms.
        with_cpu(rows[5], lightmap_drain=1_500_000, render_sh_drain=3_000_000)
        with_cpu(rows[6], lightmap_drain=2_000_000, render_sh_drain=3_200_000)
        # GPU spans on frames 4-6: 6 passes SH's 0.5 ms share.
        for k, us in ((4, 400.0), (5, 500.0), (6, 1_600.0)):
            rows[k]["gpu"] = {"frame_us": 9_000.0, "lightmap_drain_us": None,
                              "sh_upload_us": us}
        return rows

    def setUp(self):
        self.summary = S.summarize_stages(record(self.rows()))
        self.budget = self.summary["sh_waiting_budget"]

    def test_the_longest_mandatory_wait_reads_the_budget_then(self):
        wait = self.budget["budget"]["longest_mandatory_wait"]
        self.assertEqual(wait, {"value": 30, "frame": 7, "budget_ns": 3_000_000,
                                "budget_raised": True})

    def test_the_longest_wait_while_mandatory_reads_the_budget_then(self):
        wait = self.budget["budget"]["longest_wait_while_mandatory"]
        self.assertEqual(wait, {"value": 12, "frame": 5, "budget_ns": 1_800_000,
                                "budget_raised": True})

    def test_late_cluster_frames_and_the_longest_unbroken_late_run(self):
        self.assertEqual(self.budget["lateness"], {
            "late_cluster_frames": 12, "longest_run": {"first_frame": 2, "frames": 3}})
        # A marked row is left out: it ends the run, and its frames count not.
        rows = self.rows()
        rows[3]["gap"] = True
        late = S.summarize_stages(record(rows))["sh_waiting_budget"]["lateness"]
        self.assertEqual(late, {"late_cluster_frames": 10,
                                "longest_run": {"first_frame": 10, "frames": 2}})
        # No late frame at all: a total of zero and no run.
        rows = self.rows()
        for r in rows:
            r["drain"]["sh_late_cluster_frames"] = 0
        late = S.summarize_stages(record(rows))["sh_waiting_budget"]["lateness"]
        self.assertEqual(late, {"late_cluster_frames": 0, "longest_run": None})

    def test_the_budget_peak_and_how_long_it_stayed_raised(self):
        budget = self.budget["budget"]
        self.assertEqual(budget["peak"], {"value": 3_000_000, "frame": 6})
        self.assertEqual(budget["landing_peak"], {"value": 4 * MIB, "frame": 6})
        self.assertEqual(budget["drains"], 16)
        self.assertEqual(budget["raised"], {
            "runs": 2, "raised_drains": 8,
            "longest": {"first_frame": 3, "last_frame": 9, "drains": 7}})

    def test_a_marked_row_ends_a_raised_run(self):
        rows = self.rows()
        rows[6]["gap"] = True
        budget = S.summarize_stages(record(rows))["sh_waiting_budget"]["budget"]
        self.assertEqual(budget["raised"]["runs"], 3)
        self.assertEqual(budget["raised"]["longest"],
                         {"first_frame": 3, "last_frame": 5, "drains": 3})

    def test_frames_where_both_drains_pass_four_ms_and_by_how_much(self):
        cpu = self.budget["drains_over_cpu_ceiling"]
        self.assertEqual((cpu["over"], cpu["carried"]), (2, 16))
        self.assertEqual(cpu["max_over"], 1_200_000)
        self.assertEqual(cpu["median_over"], 500_000)
        self.assertEqual([entry["frame"] for entry in cpu["worst"]], [6, 5])
        self.assertEqual(cpu["worst"][0], {"frame": 6, "value": 5_200_000, "over": 1_200_000})

    def test_frames_where_shs_gpu_upload_passes_its_share_with_the_worst(self):
        gpu = self.budget["sh_gpu_over_share"]
        self.assertEqual((gpu["over"], gpu["carried"]), (1, 3), "0.5 ms itself is not over")
        self.assertEqual(gpu["worst"], [{"frame": 6, "value": 1_600.0, "over": 1_100.0}])

    def test_the_text_reads_each_figure(self):
        rendered = SR.render_stages_text(self.summary)
        for line in ("SH waiting budget over unmarked route rows",
                     "longest wait while mandatory: 12 drains (frame 5), budget 1.800 ms "
                     "raised then",
                     "late cluster-frames: 12",
                     "longest late run: 3 frames (from frame 2)",
                     "longest mandatory wait: 30 drains (frame 7), budget 3.000 ms raised then",
                     "budget peak: 3.000 ms (frame 6); landing bound peak: 4.0 MiB (frame 6)",
                     "raised: 8 of 16 drains in 2 runs; longest 7 drains (frames 3..9)",
                     "lightmap_drain + probe_drain + render_sh_drain over 4.000 ms: 2 of 16 frames, over by "
                     "median 0.500 ms, max 1.200 ms; worst: frame 6 5.200 ms, frame 5 4.500 ms",
                     "SH GPU upload over 0.500 ms: 1 of 3 frames, over by median 1.100 ms, max "
                     "1.100 ms; worst: frame 6 1.600 ms"):
            self.assertIn(line, rendered)
        text = SR.facts_text(S.drain_facts(self.rows()[4]))
        self.assertIn("budget raised to 1.4 ms, landing 2.3 MiB", text)

    def test_timing_off_and_a_record_from_before_the_budget_read_unavailable(self):
        rows = [row(k, **STREAM) for k in range(0, 4)]
        for r in rows:
            r["cpu_ns"] = None
        summary = S.summarize_stages(record(rows, cpu_timing="disabled"))
        budget = summary["sh_waiting_budget"]
        self.assertIsNone(budget["budget"])
        self.assertIsNone(budget["drains_over_cpu_ceiling"])
        self.assertIsNone(budget["sh_gpu_over_share"])
        rendered = SR.render_stages_text(summary)
        for line in ("budget: unrecorded (a record from before the budget's fields)",
                     "over its ceiling: unavailable: CPU timing was off",
                     "SH GPU upload over its ceiling: unavailable: no unmarked route row "
                     "carries an SH upload GPU span"):
            self.assertIn(line, rendered)

    def test_a_malformed_budget_field_exits_2(self):
        bad = record(self.rows())
        bad["rows"][4]["drain"]["sh_budget_raised"] = 1
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "run.playback.json"
            path.write_text(json.dumps(bad), encoding="utf-8")
            code, _, err = run_cli("stages", "--record", str(path))
        self.assertEqual(code, 2)
        self.assertIn("record row 4: `drain.sh_budget_raised` is not a boolean", err)


class CliTests(unittest.TestCase):
    def write(self, tmp, data):
        path = Path(tmp) / "run.playback.json"
        path.write_text(json.dumps(data), encoding="utf-8")
        return path

    def test_text_and_json_from_a_record_alone(self):
        rows = [row(k) for k in range(0, 6)]
        with_cpu(rows[3], lightmap_drain=12_000_000)
        rows[3]["drain"].update(lightmap_pool_repack="compaction", lightmap_pool_repack_copies=9)
        with tempfile.TemporaryDirectory() as tmp:
            path = self.write(tmp, record(rows))
            code, text, err = run_cli("stages", "--record", str(path))
            self.assertEqual((code, err), (0, ""))
            self.assertIn("Worst unmarked route frame per CPU stage", text)
            self.assertIn("lightmap pool compaction x9", text)
            code, out, _ = run_cli("stages", "--record", str(path), "--json")
            self.assertEqual(code, 0)
            summary = json.loads(out)
            self.assertEqual(summary["schema"], "postretro.playback_stages.v1")
            self.assertEqual([s["stage"] for s in summary["stages"]], list(STAGES))

    def test_another_schema_or_a_malformed_record_exits_2(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = self.write(tmp, record([row(0)], schema="postretro.camera_route_playback.v1"))
            code, _, err = run_cli("stages", "--record", str(path))
            self.assertEqual(code, 2)
            self.assertIn("stages mode reads only `postretro.camera_route_playback.v2`", err)
            bad = record([row(0), row(1)])
            bad["rows"][1]["cpu_ns"]["lightmap_drain"] = "slow"
            code, _, err = run_cli("stages", "--record", str(self.write(tmp, bad)))
            self.assertEqual(code, 2)
            self.assertIn("cpu_ns.lightmap_drain", err)
            # A row with no CPU split still has its drain checked.
            bad = record([row(0), row(1, cpu=None)], cpu_timing="disabled")
            bad["rows"][1]["drain"]["sh_admitted_bytes"] = 1.5
            code, _, err = run_cli("stages", "--record", str(self.write(tmp, bad)))
            self.assertEqual(code, 2)
            self.assertIn("record row 1: `drain.sh_admitted_bytes` is not an integer", err)


if __name__ == "__main__":
    unittest.main()
