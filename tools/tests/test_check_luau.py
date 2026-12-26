"""Tests for `tools/check_luau.py`: what it checks and when a run fails."""

import http.client
import io
import subprocess
import sys
import tempfile
import unittest
from contextlib import contextmanager, redirect_stderr
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_luau
from check_luau import KNOWN_ERRORS, judge, parse_diagnostics

MARKED = "local a = 1\nlocal b: string = a -- expect-error\n"
MARKED_ERROR = f"{KNOWN_ERRORS}(2,19): TypeError: Expected this to be 'string', but got 'number'\n"


@contextmanager
def repository(*tracked: str):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        for path in tracked:
            (root / path).touch()
        subprocess.run(["git", "add", "--", *tracked], cwd=root, check=True)
        yield root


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

    def test_untracked_scripts_count_and_deleted_or_ignored_ones_do_not(self):
        with repository("kept.luau", "deleted.luau") as root:
            (root / "deleted.luau").unlink()
            (root / "new.luau").touch()
            (root / "ignored.luau").touch()
            (root / ".gitignore").write_text("ignored.luau\n", encoding="utf-8")
            self.assertEqual(check_luau.checked_scripts(root), ["kept.luau", "new.luau"])

    def test_finding_no_scripts_is_a_failure(self):
        with repository("notes.txt") as root:
            with self.assertRaisesRegex(check_luau.CheckFailure, "no Luau scripts"):
                check_luau.checked_scripts(root)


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


    def test_the_new_solver_must_reject_the_marked_lines_and_may_reject_others(self):
        output = MARKED_ERROR + f"{KNOWN_ERRORS}(1,1): TypeError: None of the overloads\n"
        self.assertEqual(check_luau.judge_new_solver(parse_diagnostics(output), MARKED), [])
        self.assertEqual(len(check_luau.judge_new_solver([], MARKED)), 1)


class Analysis(unittest.TestCase):
    def analyze(self, returncode: int, stdout: str = "", stderr: str = "", **options):
        run = subprocess.CompletedProcess([], returncode, stdout, stderr)
        with mock.patch.object(check_luau.subprocess, "run", return_value=run) as call:
            found = check_luau.analyze(Path("."), Path("luau-lsp"), [KNOWN_ERRORS], **options)
        return found, call.call_args.args[0]

    def test_findings_are_not_a_failure_to_run(self):
        found, command = self.analyze(1, MARKED_ERROR)
        self.assertEqual([d.line for d in found], [2])
        self.assertIn("--flag:LuauSolverV2=false", command)
        self.assertIn("--flag:LuauSolverV2=true", self.analyze(0, new_solver=True)[1])

    def test_refused_declarations_name_the_solver(self):
        refused = "[ERROR] Failed to read definitions file /x/postretro.d.luau.\n"
        for new_solver, name in ((False, "old"), (True, "new")):
            with self.assertRaisesRegex(check_luau.CheckFailure, f"the {name} type solver"):
                self.analyze(0, stderr=refused, new_solver=new_solver)

    def test_a_crash_is_a_failure_to_run(self):
        with self.assertRaisesRegex(check_luau.CheckFailure, "exited with -11"):
            self.analyze(-11, MARKED_ERROR)


class PinnedRelease(unittest.TestCase):
    def download(self, read):
        response = mock.MagicMock()
        response.__enter__.return_value.read = read
        with tempfile.TemporaryDirectory() as directory, redirect_stderr(io.StringIO()):
            root = Path(directory)
            with (
                mock.patch.object(check_luau.platform, "system", return_value="Linux"),
                mock.patch.object(check_luau.platform, "machine", return_value="x86_64"),
                mock.patch.object(check_luau.urllib.request, "urlopen", return_value=response),
            ):
                try:
                    check_luau.pinned_luau_lsp(root)
                finally:
                    self.assertEqual(list(root.iterdir()), [])

    def test_an_archive_with_the_wrong_hash_is_refused(self):
        with self.assertRaisesRegex(check_luau.CheckFailure, "not the pinned"):
            self.download(mock.Mock(return_value=b"not the release"))

    def test_a_download_cut_short_is_a_failure_to_run(self):
        with self.assertRaisesRegex(check_luau.CheckFailure, "cannot download"):
            self.download(mock.Mock(side_effect=http.client.IncompleteRead(b"half")))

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
