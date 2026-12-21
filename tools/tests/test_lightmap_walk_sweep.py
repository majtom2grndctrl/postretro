"""Tests for the lightmap walk sweep helper (`tools/lightmap_walk_sweep.py`).

The fixture logs (`fixtures/lightmap_walk_sweep/<value>.log`) are synthetic:
one per slice count, each holding a random and a far-point run's
`walk-result` line trimmed to the keys the sweep reads, among the walk's
prose lines. Each run sets late block-frames in some causes, in their
`_spawn` twins and in the stream wait, which the late total leaves out.
Per value, late outside the stream wait (random + far-point), holds and the
longest hold:

* 224: 15 + 32 = 47, holds 7, longest 9, stream 7
* 256: 20 + 40 = 60, holds 8, longest 12, stream 0
* 288: 60 + 40 = 100, holds 6, longest 7, stream 11

Running cargo is not tested.
"""

import contextlib
import importlib.util
import io
import json
import shutil
import tempfile
import unittest
from pathlib import Path

FIXTURES = Path(__file__).parent / "fixtures" / "lightmap_walk_sweep"
LEVER = "POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT"
VALUES = ["224", "256", "288"]


def load_sweep_module():
    script = Path(__file__).parents[1] / "lightmap_walk_sweep.py"
    spec = importlib.util.spec_from_file_location("lightmap_walk_sweep_test", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SWEEP = load_sweep_module()


def fixture_results(value):
    return SWEEP.parse_results((FIXTURES / f"{value}.log").read_text().splitlines())


class LateTotalTests(unittest.TestCase):
    def test_late_total_leaves_out_spawn_twins_and_the_stream_wait(self):
        random, far_point = fixture_results("224")
        self.assertEqual(SWEEP.late_outside_stream_wait(random), 15)
        self.assertEqual(SWEEP.late_outside_stream_wait(far_point), 32)

    def test_late_total_skips_null_and_boolean_values(self):
        result = {"lm_late_waiting_on_permit": 4, "lm_late_refused": None, "lm_late_x": True}
        self.assertEqual(SWEEP.late_outside_stream_wait(result), 4)

    def test_only_walk_result_lines_parse(self):
        self.assertEqual(len(fixture_results("256")), 2)
        self.assertEqual(SWEEP.parse_results(["walk-results are below", "### random"]), [])


class SummaryTests(unittest.TestCase):
    def test_a_value_sums_its_runs_and_keeps_each_walk(self):
        summary = SWEEP.summarize_value(fixture_results("224"))
        self.assertEqual(summary["runs"], 2)
        self.assertEqual(summary["late"], 47)
        self.assertEqual(summary["holds"], 7)
        self.assertEqual(summary["longest_hold"], 9)
        self.assertEqual(summary["stream_wait"], 7)
        self.assertEqual(
            summary["walks"],
            {"random L16 pools id58/id58": 15, "far-point L16 pools id58/id58": 32},
        )

    def test_holds_are_absent_when_a_line_lacks_them(self):
        results = fixture_results("224")
        del results[0]["lm_holds"]
        self.assertIsNone(SWEEP.summarize_value(results)["holds"])

    def test_two_runs_with_one_label_are_refused(self):
        random = fixture_results("224")[0]
        with self.assertRaises(ValueError):
            SWEEP.summarize_value([random, dict(random)])

    def test_spread_is_median_and_range(self):
        self.assertEqual(SWEEP.spread([60, 47, 100]), {"median": 60, "min": 47, "max": 100})
        self.assertEqual(SWEEP.spread([47, 60])["median"], 53.5)
        self.assertIsNone(SWEEP.spread([]))


class LeverReadbackTests(unittest.TestCase):
    def test_a_log_reads_back_its_own_value(self):
        summary = SWEEP.summarize_log(LEVER, "224", FIXTURES / "224.log")
        self.assertEqual(summary["late"], 47)

    def test_a_log_from_another_value_is_refused(self):
        summary = SWEEP.summarize_log(LEVER, "256", FIXTURES / "224.log")
        self.assertIsInstance(summary, str)
        self.assertIn("do not read back", summary)

    def test_the_price_scale_reads_back_as_its_factor(self):
        results = [dict(result, price_scale=0.95) for result in fixture_results("224")]
        lever = "POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE"
        self.assertEqual(SWEEP.lever_mismatches(lever, "0.95", results), [])
        self.assertEqual(len(SWEEP.lever_mismatches(lever, "1.05", results)), 2)
        unset = fixture_results("224")
        self.assertEqual(len(SWEEP.lever_mismatches(lever, "1", unset)), 2)

    def test_a_lever_without_a_result_key_is_not_checked(self):
        results = fixture_results("224")
        self.assertEqual(
            SWEEP.lever_mismatches("POSTRETRO_LIGHTMAP_WALK_STEP_ORDER", "room-first", results),
            [],
        )

    def test_a_missing_or_empty_log_is_an_error(self):
        self.assertIn("unreadable", SWEEP.summarize_log(LEVER, "1", FIXTURES / "1.log"))
        with tempfile.TemporaryDirectory() as tmp:
            empty = Path(tmp) / "1.log"
            empty.write_text("running 1 test\n")
            self.assertIn("no walk-result", SWEEP.summarize_log(LEVER, "1", empty))


class TableTests(unittest.TestCase):
    def table(self, values=VALUES):
        summaries = {
            value: SWEEP.summarize_log(LEVER, value, FIXTURES / f"{value}.log")
            for value in values
        }
        return SWEEP.format_table(LEVER, summaries).splitlines()

    def test_table_rows_per_value_then_per_walk_then_the_spread(self):
        lines = self.table()
        self.assertEqual(lines[0], f"lever {LEVER}")
        rows = {line.split()[0]: line.split() for line in lines[3:6]}
        self.assertEqual(rows["224"], ["224", "2", "47", "7", "9", "7"])
        self.assertEqual(rows["256"], ["256", "2", "60", "8", "12", "0"])
        self.assertEqual(rows["288"], ["288", "2", "100", "6", "7", "11"])
        far_point = next(line for line in lines if line.startswith("far-point"))
        self.assertEqual(far_point.split()[-3:], ["32", "40", "40"])
        self.assertIn(
            "late outside stream wait over 3 values: median 60, range 47-100", lines
        )
        self.assertIn("holds: median 7, range 6-8", lines)

    def test_a_failed_value_is_named_and_left_out_of_the_spread(self):
        summaries = {
            "224": SWEEP.summarize_log(LEVER, "224", FIXTURES / "224.log"),
            "192": "exit 101; see 192.log",
        }
        lines = SWEEP.format_table(LEVER, summaries).splitlines()
        self.assertIn("late outside stream wait over 1 values: median 47, range 47-47", lines)
        self.assertIn("failed: 192", lines)


class ArgumentTests(unittest.TestCase):
    def test_values_and_env_pairs_parse_and_refuse(self):
        self.assertEqual(SWEEP.parse_values("224, 256,288"), VALUES)
        for bad in ["224,,256", "224,224", ""]:
            with self.assertRaises(ValueError):
                SWEEP.parse_values(bad)
        reserved = {LEVER, SWEEP.PRL_ENV}
        self.assertEqual(
            SWEEP.parse_env_pairs(["A=1", "B=x=y"], reserved), {"A": "1", "B": "x=y"}
        )
        for bad in ["A", "=1", f"{LEVER}=256"]:
            with self.assertRaises(ValueError):
                SWEEP.parse_env_pairs([bad], reserved)

    def test_a_value_with_path_characters_stays_one_file_name(self):
        path = SWEEP.log_path(Path("out"), "34/15")
        self.assertEqual(path.parent, Path("out"))
        self.assertNotIn("/", path.name)
        self.assertEqual(SWEEP.log_path(Path("out"), "224"), Path("out/224.log"))

    def test_summarize_only_reads_the_logs_and_runs_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            for value in VALUES:
                shutil.copy(FIXTURES / f"{value}.log", Path(tmp) / f"{value}.log")
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout):
                code = SWEEP.main([
                    "--lever", LEVER, "--values", ",".join(VALUES),
                    "--out", tmp, "--summarize-only",
                ])
            self.assertEqual(code, 0)
            self.assertIn("median 60, range 47-100", stdout.getvalue())

    def test_a_failed_log_makes_the_exit_non_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout):
                code = SWEEP.main([
                    "--lever", LEVER, "--values", "224", "--out", tmp, "--summarize-only",
                ])
            self.assertEqual(code, 1)
            self.assertIn("failed: 224", stdout.getvalue())


if __name__ == "__main__":
    unittest.main()
