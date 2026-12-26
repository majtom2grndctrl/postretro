"""Tests for measure_see_through.py: the figures it reads out of a report.

Run with `python3 -m unittest discover -s tools/tests -p test_measure_see_through.py`.
"""

import importlib.util
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "measure_see_through", ROOT / "tools/measure_see_through.py"
)
MEASURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MEASURE)


def gpu_window(average_ms, sampled):
    row = {"label": "forward", "average_ms": average_ms, "sampled_readbacks": sampled}
    return {"readbacks": 120, "passes": [row]}


def report(gpu_windows):
    stages = [
        {"label": label, "kind": "time", "frames": 120, "average": average, "max": 1.0}
        for label, average in (("rec_see_through_sort", 0.25), ("rec_fluid_surface", 0.5))
    ]
    return {
        "adapter": {"name": "Test Adapter", "backend": "Vulkan"},
        "gpu_timing": {"availability": "available", "windows": gpu_windows},
        "cpu_stages": {"availability": "available", "windows": [{"frames": 120, "stages": stages}]},
    }


class MeasureSeeThrough(unittest.TestCase):
    def test_pass_time_weighs_each_window_by_its_samples(self):
        self.assertEqual(MEASURE.gpu_ms(report([gpu_window(1.0, 90), gpu_window(2.0, 30)]), "forward"), 1.25)

    def test_unsampled_pass_reads_as_missing_not_zero(self):
        unsampled = report([gpu_window(None, 0)])
        self.assertIsNone(MEASURE.gpu_ms(unsampled, "forward"))
        self.assertIsNone(MEASURE.gpu_ms(unsampled, "fluid_surface"))
        row = next(line for line in MEASURE.table(unsampled, unsampled) if line.startswith("gpu forward"))
        self.assertEqual(row.count("not sampled"), 2)

    def test_table_shows_the_sort_apart_from_the_pass_it_orders(self):
        lines = MEASURE.table(report([]), report([]))
        for stage, figure in (("rec_see_through_sort", "0.2500"), ("rec_fluid_surface", "0.5000")):
            row = next(line for line in lines if line.startswith(f"cpu {stage}"))
            self.assertEqual(row.count(figure), 2)

    def test_table_says_why_gpu_time_is_missing(self):
        blind = report([])
        blind["gpu_timing"] = {
            "availability": "unsupported",
            "reason": "adapter-missing-timestamp-features",
        }
        lines = MEASURE.table(blind, report([gpu_window(1.0, 120)]))
        self.assertIn("see-through gpu_timing: unsupported (adapter-missing-timestamp-features)", lines)

    def test_movers_view_prints_the_mover_pass_beside_the_sorted_stage(self):
        level, gpu_passes, cpu_stages = MEASURE.VIEWS["movers"]
        self.assertEqual(level, "see-through-movers-perf")
        seen = report([gpu_window(1.0, 120)])
        seen["gpu_timing"]["windows"][0]["passes"] += [
            {"label": "kinematic_brush", "average_ms": 0.75, "sampled_readbacks": 120},
            {"label": "fluid_surface", "average_ms": 0.125, "sampled_readbacks": 120},
        ]
        lines = MEASURE.table(seen, report([]), gpu_passes, cpu_stages)
        for label, figure in (("kinematic_brush", "0.7500"), ("fluid_surface", "0.1250")):
            (row,) = [line for line in lines if line.startswith(f"gpu {label} ")]
            self.assertEqual((row.count(figure), row.count("not sampled")), (1, 1))
        self.assertTrue(any(line.startswith("cpu rec_kinematic_brush ") for line in lines))

    def test_every_view_names_stages_the_engine_reports(self):
        render = ROOT / "crates/renderer/src/render"
        passes = (render / "renderer_init_resources.rs").read_text(encoding="utf-8")
        stages = (render / "cpu_stages.rs").read_text(encoding="utf-8")
        for level, gpu_passes, cpu_stages in MEASURE.VIEWS.values():
            for name in (level, f"{level}-opaque"):
                self.assertTrue((MEASURE.SCENES / f"{name}.scene.json").is_file(), name)
            for label in gpu_passes:
                self.assertIn(f'] = "{label}";', passes)
            for label in cpu_stages:
                self.assertIn(f'=> "{label}"', stages)


if __name__ == "__main__":
    unittest.main()
