"""Tests for the playback reducer's SH pool growth view in stages mode: each
row's growth facts, each growth from its ask to its swap, and the generation
zeroing named beside the summed worst frames.

Every record is synthetic and built in the shape the engine writes
(`crates/postretro/src/playback/record/row.rs`, schema v2), with the stages
tests' row and record builders.
"""

import json
import tempfile
import unittest
from pathlib import Path

from test_playback_trace_stages import MIB, S, SR, STREAM, record, row, run_cli, with_cpu

from playback_reduce import stages_summed as SM  # noqa: E402

GROWTH = dict(sh_growth_asked=False, sh_grew=False, sh_growth_slots_copied=0,
              sh_growth_rows_copied=0, sh_growth_zeroed_bytes=0)


def grown_rows():
    """Frame 3 asks a growth; the upload thread's zeroing lands on frames 5
    and 6; its slices land on frames 7-9 and it swaps on 9. Frame 12 asks a
    second, whose zeroing lands on 13 and which never swaps."""
    rows = [row(k, **STREAM, **GROWTH) for k in range(0, 16)]
    for r in rows:
        with_cpu(r, render_sh_drain=400_000)
    rows[3]["drain"].update(sh_growth_asked=True, sh_late_cluster_frames=2)
    rows[5]["drain"].update(sh_growth_zeroed_bytes=8 * MIB, sh_late_cluster_frames=3)
    rows[5]["gpu"] = {"frame_us": 7_000.0, "lightmap_drain_us": None, "sh_upload_us": 50.0}
    rows[6]["drain"].update(sh_growth_zeroed_bytes=4 * MIB)
    rows[6]["gpu"] = {"frame_us": 9_000.0, "lightmap_drain_us": None, "sh_upload_us": None}
    for k, (slots, copied_rows, us) in zip((7, 8, 9), ((256, 0, 300.0), (256, 10, 500.0),
                                                       (64, 30, 100.0))):
        rows[k]["drain"].update(sh_growth_slots_copied=slots, sh_growth_rows_copied=copied_rows)
        rows[k]["gpu"] = {"frame_us": 8_000.0, "lightmap_drain_us": None, "sh_upload_us": us}
    with_cpu(rows[8], render_sh_drain=900_000)
    rows[9]["drain"].update(sh_grew=True)
    rows[12]["drain"].update(sh_growth_asked=True)
    rows[13]["drain"].update(sh_growth_zeroed_bytes=2 * MIB)
    return rows


class GrowthFactsTests(unittest.TestCase):
    def test_a_frame_reads_its_ask_copies_zeroing_and_swap(self):
        rows = grown_rows()
        self.assertIn("sh growth asked", SR.facts_text(S.drain_facts(rows[3])))
        self.assertIn("growing (8.0 MiB zeroed)", SR.facts_text(S.drain_facts(rows[5])))
        self.assertIn("growing (256 slots, 10 rows copied)",
                      SR.facts_text(S.drain_facts(rows[8])))
        self.assertIn("grew (64 slots, 30 rows copied)", SR.facts_text(S.drain_facts(rows[9])))
        facts = S.drain_facts(rows[9])["sh"]
        self.assertEqual((facts["grew"], facts["growth_slots_copied"],
                          facts["growth_rows_copied"]), (True, 64, 30))
        self.assertNotIn("grow", SR.facts_text(S.drain_facts(rows[2])),
                         "a frame with no growth says nothing of it")

    def test_a_record_from_before_the_growth_fields_reads_it_unavailable(self):
        rows = [row(k, **STREAM) for k in range(0, 4)]
        summary = S.summarize_stages(record(rows))
        self.assertIsNone(summary["sh_growth"])
        self.assertIsNone(S.drain_facts(rows[1])["sh"]["grew"])
        self.assertIn("unavailable: no unmarked route row carries the growth fields",
                      SR.render_stages_text(summary))

    def test_a_route_with_the_fields_and_no_growth_says_so(self):
        rows = [row(k, **STREAM, **GROWTH) for k in range(0, 4)]
        summary = S.summarize_stages(record(rows))
        self.assertEqual(summary["sh_growth"]["growths"], [])
        self.assertIn("SH pool growth over unmarked route rows\n  no pool growth",
                      SR.render_stages_text(summary))

    def test_a_malformed_growth_field_exits_2(self):
        bad = record(grown_rows())
        bad["rows"][9]["drain"]["sh_grew"] = 1
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "run.playback.json"
            path.write_text(json.dumps(bad), encoding="utf-8")
            code, _, err = run_cli("stages", "--record", str(path))
        self.assertEqual(code, 2)
        self.assertIn("record row 9: `drain.sh_grew` is not a boolean", err)


class GrowthSummaryTests(unittest.TestCase):
    def setUp(self):
        self.summary = S.summarize_stages(record(grown_rows()))
        self.growth = self.summary["sh_growth"]

    def test_each_growth_from_its_ask_to_its_swap(self):
        first, second = self.growth["growths"]
        self.assertEqual(self.growth["swapped"], 1)
        self.assertEqual((first["asked_frame"], first["swap_frame"], first["drains"]),
                         (3, 9, 6))
        self.assertEqual((first["slots_copied"], first["rows_copied"]), (576, 40))
        self.assertEqual((first["copy_frames"], first["zeroing_frames"]), (3, 2))
        self.assertEqual(first["zeroed_bytes"], 12 * MIB)
        self.assertEqual(first["worst_drain"], {"frame": 8, "ns": 900_000})
        self.assertEqual(first["late_cluster_frames"], 5)
        self.assertEqual((second["asked_frame"], second["swap_frame"], second["drains"]),
                         (12, None, None))
        self.assertEqual(second["zeroed_bytes"], 2 * MIB)
        self.assertEqual(self.growth["slots_peak"], {"value": 256, "frame": 7})
        self.assertEqual(self.growth["rows_peak"], {"value": 30, "frame": 9})

    def test_the_gpu_time_of_copying_frames_and_of_zeroing_frames(self):
        first = self.growth["growths"][0]
        self.assertEqual(first["copy_gpu"], {"n": 3, "median_us": 300.0, "max_us": 500.0})
        self.assertEqual(first["zeroing_frame_gpu"]["max_us"], 9_000.0)

    def test_copies_with_no_ask_seen_open_a_growth(self):
        rows = grown_rows()
        rows[3]["changes"] = ["vsync"]
        growth = S.summarize_stages(record(rows))["sh_growth"]["growths"][0]
        self.assertEqual((growth["asked_frame"], growth["first_frame"], growth["swap_frame"]),
                         (None, 5, 9))
        self.assertEqual(growth["drains"], 4)

    def test_the_text_reads_each_growth(self):
        text = SR.render_stages_text(self.summary)
        for line in ("SH pool growth over unmarked route rows",
                     "  2 growths, 1 swapped",
                     "  asked frame 3, swapped frame 9 (6 drains): 576 slots and 40 rows "
                     "copied over 3 frames, 12.0 MiB zeroed over 2 frames",
                     "    worst render_sh_drain 0.900 ms (frame 8); late cluster-frames 5",
                     "    GPU: SH upload on copying frames median 0.300, max 0.500 ms; whole "
                     "frame on zeroing frames max 9.000 ms",
                     "  asked frame 12, not swapped: 0 slots and 0 rows copied over 0 frames, "
                     "2.0 MiB zeroed over 1 frames",
                     "  most in one frame: 256 slots (frame 7), 30 rows (frame 9)"):
            self.assertIn(line, text)


class SummedZeroingTests(unittest.TestCase):
    def test_the_summed_worst_frames_name_the_zeroing_that_landed_in_them(self):
        rows = grown_rows()
        rows[6]["gpu"] = {"frame_us": 9_000.0, "lightmap_drain_us": 2_000.0,
                          "sh_upload_us": 100.0}
        rows[6]["drain"].update(lightmap_pool_growth_layers_zeroed=2)
        gpu = S.summarize_stages(record(rows))["summed_worst"]["gpu_us"]["worst"]
        self.assertEqual((gpu["frame"], gpu["sum"]), (6, 2_100.0),
                         "the zeroing adds no time to the sum")
        self.assertEqual(gpu["zeroing"], {"lightmap_layers": 2, "mask_layers": 0,
                                          "sh_bytes": 4 * MIB})
        text = SR.render_stages_text(S.summarize_stages(record(rows)))
        self.assertIn("zeroing landed", text)
        self.assertIn("lightmap 2 layers, sh 4.0 MiB", text)

    def test_a_frame_with_no_zeroing_reads_a_dash(self):
        rows = grown_rows()
        cpu = S.summarize_stages(record(rows))["summed_worst"]["cpu_ns"]["worst"]
        self.assertEqual(cpu["frame"], 8)
        self.assertEqual(SM.zeroing_text(cpu["zeroing"], SR.size_text), "-")


class GrowthFixtureCliTests(unittest.TestCase):
    """AC 57 and 58: the stage view and its JSON read the growth fields from
    a record file."""

    def test_text_and_json_from_a_grown_record(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "grown.playback.json"
            path.write_text(json.dumps(record(grown_rows())), encoding="utf-8")
            code, text, err = run_cli("stages", "--record", str(path))
            self.assertEqual((code, err), (0, ""))
            self.assertIn("asked frame 3, swapped frame 9 (6 drains)", text)
            code, out, _ = run_cli("stages", "--record", str(path), "--json")
        self.assertEqual(code, 0)
        summary = json.loads(out)
        self.assertEqual(summary["sh_growth"]["swapped"], 1)
        worst = next(s for s in summary["stages"] if s["stage"] == "render_sh_drain")["worst"]
        self.assertEqual(worst["frame"], 8)
        self.assertEqual(worst["drain"]["sh"]["growth_slots_copied"], 256)


if __name__ == "__main__":
    unittest.main()
