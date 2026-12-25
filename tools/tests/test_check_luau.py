"""Tests for `tools/check_luau.py`: what it checks and when a run fails."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_luau
from check_luau import KNOWN_ERRORS, judge, parse_diagnostics

MARKED = "local a = 1\nlocal b: string = a -- expect-error\n"
MARKED_ERROR = f"{KNOWN_ERRORS}(2,19): TypeError: Expected this to be 'string', but got 'number'\n"


class CheckedScripts(unittest.TestCase):
    def test_a_script_is_checked_wherever_it_sits(self):
        for path in (
            "content/dev/scripts/a.luau",
            "content/dev/scripts/nested/a.luau",
            "sdk/behaviors/reference/a.luau",
            "sdk/templates/a.luau",
            "crates/postretro/tests/fixtures/mod/start-script.luau",
        ):
            self.assertTrue(check_luau.is_checked_script(path), path)

    def test_declarations_and_sdk_chunks_are_not_scripts(self):
        for path in (
            "sdk/types/postretro.d.luau",
            "sdk/lib/ui/tree.luau",
            KNOWN_ERRORS,
            "crates/scripting-core/src/typedef/templates/sdk_lib.luau",
            "content/dev/scripts/a.ts",
        ):
            self.assertFalse(check_luau.is_checked_script(path), path)


class Judgement(unittest.TestCase):
    def test_a_lint_warning_is_not_an_error(self):
        output = MARKED_ERROR + "content/a.luau(4,10): FunctionUnused: Function 'f' is never used\n"
        self.assertEqual(judge(parse_diagnostics(output), MARKED), ([], []))

    def test_a_script_error_keeps_its_whole_message(self):
        output = (
            "[INFO] Loading definitions file\n"
            "content\\a.luau(4,10): TypeError: Expected this to be\n\t'A'\nbut got\n\t'B'\n"
            "[INFO] done\n" + MARKED_ERROR
        )
        diagnostics = parse_diagnostics(output)
        self.assertEqual(diagnostics[0].file, "content/a.luau")
        errors, mismatches = judge(diagnostics, MARKED)
        self.assertEqual(
            errors, ["content\\a.luau(4,10): TypeError: Expected this to be\n\t'A'\nbut got\n\t'B'"]
        )
        self.assertEqual(mismatches, [])

    def test_a_syntax_error_fails_the_run(self):
        output = MARKED_ERROR + "content/a.luau(1,1): SyntaxError: Expected identifier\n"
        self.assertEqual(len(judge(parse_diagnostics(output), MARKED)[0]), 1)

    def test_an_analyzer_that_reports_nothing_fails_the_run(self):
        _, mismatches = judge([], MARKED)
        self.assertEqual(mismatches, [f"{KNOWN_ERRORS}(2): expected an error, got none"])

    def test_an_error_on_an_unmarked_line_fails_the_run(self):
        output = MARKED_ERROR + f"{KNOWN_ERRORS}(1,1): TypeError: Unknown type\n"
        self.assertEqual(len(judge(parse_diagnostics(output), MARKED)[1]), 1)

    def test_a_fixture_with_no_marked_line_fails_the_run(self):
        self.assertEqual(len(judge([], "local a = 1\n")[1]), 1)


class PinnedRelease(unittest.TestCase):
    def test_every_supported_platform_has_a_pinned_archive(self):
        for system, machine in (
            ("Darwin", "x86_64"), ("Darwin", "arm64"), ("Windows", "AMD64"),
            ("Linux", "x86_64"), ("Linux", "aarch64"),
        ):
            self.assertIn(check_luau.release_name(system, machine), check_luau.LUAU_LSP_ARCHIVES)

    def test_an_unsupported_platform_asks_for_a_binary(self):
        with self.assertRaisesRegex(check_luau.CheckFailure, "--luau-lsp"):
            check_luau.release_name("Linux", "riscv64")


if __name__ == "__main__":
    unittest.main()
