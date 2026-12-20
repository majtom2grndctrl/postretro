"""Tests for stages mode's streaming-steps view: the lightmap drain's bounded
steps apart from its fixed work, the probe drain, count stops and installs."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from test_playback_trace_stages import S, SR, record, row, with_cpu  # noqa: E402

STOPPED = {"waiters": False, "placement": False, "room_holding": True, "reset_clearing": False}
SH_STEPS = ("promotion", "eviction", "placement", "clear")


def steps(**ns):
    return {step: ns.get(step, 0)
            for step in ("waiters", "placement", "room_holding", "reset_clearing")}


def streamed_rows():
    rows = [row(k) for k in range(0, 5)]
    for r in rows:
        with_cpu(r, probe_drain=100_000, render_sh_drain=200_000)
        r["drain"].update(lightmap_steps_ns=steps(), lightmap_steps_at_ceiling=dict.fromkeys(
                              STOPPED, False),
                          sh_steps_at_ceiling=dict.fromkeys(SH_STEPS, False),
                          lightmap_installed_pairs=0, lightmap_waiter_pairs=0,
                          probe_installed=0, probe_evicted=0)
    # Frame 2: the lightmap drain's worst, 2.5 of its 3.5 ms in two steps.
    with_cpu(rows[2], lightmap_drain=3_500_000)
    rows[2]["drain"].update(
        lightmap_steps_ns=steps(placement=2_000_000, room_holding=500_000),
        lightmap_steps_at_ceiling=STOPPED, lightmap_installed_pairs=32, lightmap_waiter_pairs=4,
        lightmap_late_block_frames=6)
    # Frame 3: no drain's worst but the probes', and the worst sum.
    with_cpu(rows[3], lightmap_drain=2_000_000, probe_drain=1_500_000, render_sh_drain=900_000)
    rows[3]["drain"].update(
        lightmap_steps_ns=steps(placement=600_000), probe_installed=16,
        lightmap_installed_pairs=8, lightmap_late_block_frames=2,
        sh_steps_at_ceiling=dict(dict.fromkeys(SH_STEPS, False), placement=True))
    rows[3]["gpu"] = {"frame_us": 5_000.0, "lightmap_drain_us": 400.0, "sh_upload_us": 300.0,
                      "probe_writes_us": 250.0}
    return rows


class StreamingStepsTests(unittest.TestCase):
    def setUp(self):
        self.summary = S.summarize_stages(record(streamed_rows()))
        self.view = self.summary["streaming_steps"]

    def test_fixed_work_is_the_lightmap_drain_less_its_bounded_steps(self):
        self.assertEqual((self.view["lightmap_fixed_ns"]["max"],
                          self.view["lightmap_fixed_ns"]["max_frame"]), (1_400_000, 3),
                         "frame 2's drain is longer, but most of it is bounded")
        self.assertEqual((self.view["lightmap_budgeted_ns"]["max"],
                          self.view["lightmap_budgeted_ns"]["max_frame"]), (2_500_000, 2))
        placement = self.view["lightmap_steps_ns"]["placement"]
        self.assertEqual((placement["n"], placement["max"]), (2, 2_000_000),
                         "a drain that never ran the step is not counted")
        self.assertIsNone(self.view["lightmap_steps_ns"]["waiters"])
        self.assertEqual(self.view["lightmap_over_share"]["over"], 1)

    def test_count_stops_installs_and_lateness_total_over_the_route(self):
        self.assertEqual(self.view["lightmap_ceiling_stops"]["room_holding"], 1)
        self.assertEqual(self.view["lightmap_ceiling_stops"]["placement"], 0)
        self.assertEqual(self.view["sh_ceiling_stops"]["placement"], 1)
        self.assertEqual(self.view["installs"]["lightmap_pairs"],
                         {"total": 40, "max": 32, "max_frame": 2})
        self.assertEqual(self.view["installs"]["lightmap_waiters"]["max"], 4)
        self.assertEqual(self.view["installs"]["probes"]["total"], 16)
        self.assertEqual(self.view["late_block_frames"],
                         {"total": 8, "max": 6, "max_frame": 2})

    def test_the_worst_sum_and_the_shared_ceiling_count_all_three_drains(self):
        cpu = self.summary["summed_worst"]["cpu_ns"]["worst"]
        self.assertEqual((cpu["frame"], cpu["sum"], cpu["probe"]), (3, 4_400_000, 1_500_000))
        gpu = self.summary["summed_worst"]["gpu_us"]["worst"]
        self.assertEqual((gpu["sum"], gpu["probe"]), (950.0, 250.0))
        over = self.summary["sh_waiting_budget"]["drains_over_cpu_ceiling"]
        self.assertEqual((over["over"], over["worst"][0]["frame"]), (1, 3),
                         "frame 3 passes 4 ms only with its probe drain")

    def test_a_record_from_before_the_fields_reads_unrecorded(self):
        summary = S.summarize_stages(record([row(k) for k in range(0, 4)]))
        view = summary["streaming_steps"]
        self.assertIsNone(view["lightmap_steps_ns"])
        self.assertIsNone(view["lightmap_fixed_ns"])
        self.assertIsNone(view["sh_ceiling_stops"])
        self.assertIsNone(summary["summed_worst"]["cpu_ns"]["worst"]["probe"])
        self.assertIn("SH unrecorded", SR.render_stages_text(summary))

    def test_a_null_ceiling_field_reads_did_not_stream(self):
        rows = [row(k) for k in range(0, 4)]
        for r in rows:
            r["drain"].update(lightmap_steps_ns=None, lightmap_steps_at_ceiling=None)
        text = SR.render_stages_text(S.summarize_stages(record(rows)))
        self.assertIn("a count stopped with work left: lightmap did not stream", text)

    def test_a_malformed_lightmap_steps_field_exits_2(self):
        rows = streamed_rows()
        rows[3]["drain"]["lightmap_steps_ns"]["placement"] = 1.5
        with self.assertRaises(S.ReduceError) as caught:
            S.summarize_stages(record(rows))
        self.assertIn("record row 3: `drain.lightmap_steps_ns.placement` is not an integer",
                      str(caught.exception))

    def test_a_non_object_lightmap_steps_field_exits_2(self):
        rows = streamed_rows()
        rows[1]["drain"]["lightmap_steps_ns"] = [1, 2]
        with self.assertRaises(S.ReduceError):
            S.summarize_stages(record(rows))

    def test_the_text_reads_each_figure(self):
        text = SR.render_stages_text(self.summary)
        for line in ("lightmap_drain over its 3.000 ms share: 1 of 5 frames",
                     "lightmap waiters 0, placement 0, room_holding 1, reset_clearing 0",
                     "installed, lightmap pairs: 40, most in a frame 32 (frame 2)",
                     "late block-frames: 8, most in a frame 6 (frame 2)"):
            self.assertIn(line, text)


if __name__ == "__main__":
    unittest.main()
