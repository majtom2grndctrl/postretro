"""Tests for measure_sky.py: its scenes, and the figures it reads out of a report.

Run with `python3 -m unittest discover -s tools/tests -p test_measure_sky.py`.
"""

import importlib.util
import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("measure_sky", ROOT / "tools/measure_sky.py")
MEASURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MEASURE)


def report(label, *averages):
    windows = [
        {"passes": [{"label": label, "average_ms": ms, "sampled_readbacks": 120}]} for ms in averages
    ]
    return {"gpu_timing": {"availability": "available", "windows": windows}}


class MeasureSky(unittest.TestCase):
    def test_median_ignores_one_slow_window(self):
        self.assertEqual(MEASURE.median_ms(report("sky", 1.0, 1.0, 9.0), "sky"), (1.0, 360))

    def test_unsampled_pass_reads_as_missing_not_zero(self):
        self.assertIsNone(MEASURE.median_ms(report("sky", None), "sky"))
        self.assertIsNone(MEASURE.median_ms(report("forward", 1.0), "sky"))

    def test_ratio_holds_the_sky_against_the_brick_of_its_moment(self):
        lines = MEASURE.table(
            {
                "gate-brick-rest": report("forward", 0.5),
                "gate-sky-rest": report("sky", 1.0),
                "gate-brick-collapse": report("forward", 0.5),
                "gate-sky-collapse": report("sky", 2.0),
            }
        )
        self.assertIn("rest: 2.00 times the brick, within the gate of 3", lines)
        self.assertIn("collapse: 4.00 times the brick, OVER the gate of 3", lines)

    def test_a_run_changes_only_the_sky_and_where_it_writes(self):
        text = (MEASURE.SCENES / "sky-perf.scene.json").read_text(encoding="utf-8")
        base = json.loads(text)
        run = MEASURE.scene_for(base, "layers-1", {"layers": [2]}, 360)
        self.assertEqual(run["sky"], {"layers": [2]})
        self.assertEqual(run["measurement"]["sample_frames"], 360)
        same = ("map", "camera", "resolution")
        self.assertEqual([run[key] for key in same], [base[key] for key in same])
        self.assertNotIn("measurement", MEASURE.scene_for(base, "still-rest", {}, 0))
        self.assertEqual(base, json.loads(text))


if __name__ == "__main__":
    unittest.main()
