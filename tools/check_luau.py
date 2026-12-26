#!/usr/bin/env python3
"""Type-check every Luau script in the repository against the SDK declarations.

Runs a pinned `luau-lsp`, the analyzer behind the Luau editor extension, with
`sdk/types/postretro.d.luau` loaded and fails on any type or syntax error. Lint
warnings do not count.

It checks what git tracks plus new files git does not ignore, so a script is
covered as soon as it exists. `sdk/lib` is left out: those chunks build the SDK
surface the declarations describe, from globals no script sees.

`sdk/type-tests/luau/known-errors.luau` holds deliberate mistakes, each on a
line marked `-- expect-error`. The check also fails when a marked line passes,
so an analyzer that stopped checking cannot read as a clean run.

Scripts are checked in strict mode, set by `tools/check_luau.luaurc`, whether
or not they say `--!strict`.

Scripts are checked with the old type solver only, since the new one still
rejects correct code. The new one runs on the deliberate mistakes alone, to
prove that it still loads the declarations: an editor using it drops the whole
file over one declaration it cannot take.

Standard library only. The first run downloads the pinned release into
`tools/local-bin/`, which git ignores, and checks its hash. Usage:

    python3 tools/check_luau.py [--luau-lsp <path to a luau-lsp binary>]
"""

import argparse
import hashlib
import http.client
import io
import os
import platform
import re
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path
from typing import NamedTuple

# To move to a newer luau-lsp, change the version and all four SHA-256 hashes
# of its release archives together, then fix what the new version reports.
LUAU_LSP_VERSION = "1.71.0"
LUAU_LSP_ARCHIVES = {
    "linux-x86_64": "8da6ed202c577bca5907ba40d43eb8f50c8807f427a866622c8831fdc11418c2",
    "linux-arm64": "840f1a91119fccf677bedebc695bc7ec74cb72be130cab890d7dcc733517036b",
    "macos": "612629aebc90b80d5925409d42958bacbca4921879ed01474308af1324dea726",
    "win64": "161e790671463b39b2f5060df1846c2e7cb1caa62bb579d0e49c695045cf1693",
}

DEFINITIONS = "sdk/types/postretro.d.luau"
KNOWN_ERRORS = "sdk/type-tests/luau/known-errors.luau"
EXPECT_ERROR = "-- expect-error"
BASE_CONFIG = "tools/check_luau.luaurc"
# Luau that is not a script written against the declarations: the SDK's own
# chunks, the generator's templates, and fixtures with a runner of their own.
EXCLUDED_PREFIXES = (
    "sdk/lib/",
    "sdk/type-tests/",
    "crates/scripting-core/src/typedef/templates/",
)

DIAGNOSTIC = re.compile(r"^(?P<file>.+?\.luau)\((?P<line>\d+),\d+\): (?P<kind>\w+): ")


class CheckFailure(Exception):
    """The check could not run, as opposed to a script with errors."""


class Diagnostic(NamedTuple):
    file: str
    line: int
    kind: str
    text: str

    @property
    def is_error(self) -> bool:
        return self.kind.endswith("Error")


def is_checked_script(path: str) -> bool:
    return (
        path.endswith(".luau")
        and not path.endswith(".d.luau")
        and not path.startswith(EXCLUDED_PREFIXES)
    )


def parse_diagnostics(output: str) -> list[Diagnostic]:
    """Read the analyzer's output; a message keeps its continuation lines."""
    found: list[Diagnostic] = []
    for line in output.splitlines():
        match = DIAGNOSTIC.match(line)
        if match:
            file = match["file"].replace("\\", "/")
            found.append(Diagnostic(file, int(match["line"]), match["kind"], line))
        elif found and not line.startswith("["):
            found[-1] = found[-1]._replace(text=f"{found[-1].text}\n{line}")
    return found


def marked_lines(known_errors_source: str) -> set[int]:
    return {
        number
        for number, line in enumerate(known_errors_source.splitlines(), 1)
        if line.rstrip().endswith(EXPECT_ERROR)
    }


def judge(diagnostics: list[Diagnostic], known_errors_source: str) -> tuple[list[str], list[str]]:
    """Split a run into script errors and mismatches with the marked lines."""
    errors = [d for d in diagnostics if d.is_error]
    marked = marked_lines(known_errors_source)
    reported = {d.line for d in errors if d.file == KNOWN_ERRORS}
    script_errors = [d.text for d in errors if d.file != KNOWN_ERRORS]
    mismatches = [f"{KNOWN_ERRORS}({n}): expected an error, got none" for n in sorted(marked - reported)]
    mismatches += [d.text for d in errors if d.file == KNOWN_ERRORS and d.line not in marked]
    if not marked:
        mismatches.append(f"{KNOWN_ERRORS}: no line is marked `{EXPECT_ERROR}`")
    return script_errors, mismatches


def judge_new_solver(diagnostics: list[Diagnostic], known_errors_source: str) -> list[str]:
    """Marked lines the new solver passed. It may also reject correct ones."""
    reported = {d.line for d in diagnostics if d.is_error and d.file == KNOWN_ERRORS}
    return [
        f"{KNOWN_ERRORS}({n}): expected an error from the new type solver, got none"
        for n in sorted(marked_lines(known_errors_source) - reported)
    ]


def release_name(system: str, machine: str) -> str:
    if system == "Darwin":
        return "macos"
    if system == "Windows":
        return "win64"
    if system == "Linux" and machine in ("x86_64", "AMD64"):
        return "linux-x86_64"
    if system == "Linux" and machine in ("aarch64", "arm64"):
        return "linux-arm64"
    raise CheckFailure(f"no pinned luau-lsp for {system} {machine}; pass --luau-lsp")


def pinned_luau_lsp(root: Path) -> Path:
    name = release_name(platform.system(), platform.machine())
    member = "luau-lsp.exe" if name == "win64" else "luau-lsp"
    binary = root / "tools" / "local-bin" / f"luau-lsp-{LUAU_LSP_VERSION}-{name}" / member
    if binary.is_file():
        return binary

    url = (
        "https://github.com/JohnnyMorganz/luau-lsp/releases/download/"
        f"{LUAU_LSP_VERSION}/luau-lsp-{name}.zip"
    )
    print(f"downloading {url}", file=sys.stderr)
    try:
        with urllib.request.urlopen(url, timeout=60) as response:
            archive = response.read()
    # A connection cut mid-body raises `IncompleteRead`, which is no `OSError`.
    except (OSError, http.client.HTTPException) as error:
        raise CheckFailure(f"cannot download luau-lsp: {error}; pass --luau-lsp") from error
    digest = hashlib.sha256(archive).hexdigest()
    if digest != LUAU_LSP_ARCHIVES[name]:
        raise CheckFailure(f"{url} has SHA-256 {digest}, not the pinned {LUAU_LSP_ARCHIVES[name]}")

    binary.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=binary.parent, delete=False) as staged:
        staged.write(zipfile.ZipFile(io.BytesIO(archive)).read(member))
    os.chmod(staged.name, 0o755)
    os.replace(staged.name, binary)
    return binary


def checked_scripts(root: Path) -> list[str]:
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.luau"],
        cwd=root, capture_output=True, text=True, encoding="utf-8",
    )
    if listed.returncode != 0:
        raise CheckFailure(f"git ls-files failed: {listed.stderr.strip()}")
    # A file deleted but not yet staged is still listed.
    scripts = sorted(
        path for path in set(listed.stdout.split("\0"))
        if is_checked_script(path) and (root / path).is_file()
    )
    if not scripts:
        raise CheckFailure(f"found no Luau scripts in {root}")
    return scripts


def analyze(
    root: Path, luau_lsp: Path, files: list[str], *, new_solver: bool = False
) -> list[Diagnostic]:
    # `analyze` turns every solver flag on unless told not to; an editor does not.
    command = [
        str(luau_lsp), "analyze", "--no-flags-enabled",
        f"--flag:LuauSolverV2={str(new_solver).lower()}",
        f"--base-luaurc={BASE_CONFIG}", f"--definitions=@postretro={DEFINITIONS}", *files,
    ]
    try:
        run = subprocess.run(
            command, cwd=root, capture_output=True, text=True, encoding="utf-8", errors="replace",
        )
    except OSError as error:
        raise CheckFailure(f"cannot run {luau_lsp}: {error}") from error
    output = run.stdout + run.stderr
    # The analyzer goes on without the declarations when it cannot read them.
    if "Failed to read definitions file" in output:
        solver = "new" if new_solver else "old"
        raise CheckFailure(
            f"the {solver} type solver rejected {DEFINITIONS}:\n{output.strip()}"
        )
    # 0 is clean and 1 is "found something"; anything else is a crash.
    if run.returncode not in (0, 1):
        raise CheckFailure(f"luau-lsp exited with {run.returncode}:\n{output.strip()}")
    return parse_diagnostics(output)


def main() -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--luau-lsp", type=Path, help="use this binary, not the pinned one")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    try:
        luau_lsp = arguments.luau_lsp.resolve() if arguments.luau_lsp else pinned_luau_lsp(root)
        scripts = checked_scripts(root)
        diagnostics = analyze(root, luau_lsp, [*scripts, KNOWN_ERRORS])
        new_solver_diagnostics = analyze(root, luau_lsp, [KNOWN_ERRORS], new_solver=True)
        known_errors_source = (root / KNOWN_ERRORS).read_text(encoding="utf-8")
    except (CheckFailure, OSError) as error:
        print(f"check_luau: {error}", file=sys.stderr)
        return 2

    script_errors, mismatches = judge(diagnostics, known_errors_source)
    mismatches += judge_new_solver(new_solver_diagnostics, known_errors_source)
    for text in script_errors + mismatches:
        print(text)
    if mismatches:
        print(f"check_luau: {KNOWN_ERRORS} did not fail on its marked lines as expected", file=sys.stderr)
    if script_errors:
        print(f"check_luau: {len(script_errors)} errors in {len(scripts)} scripts", file=sys.stderr)
    if script_errors or mismatches:
        return 1
    print(f"check_luau: {len(scripts)} scripts, no errors")
    return 0


if __name__ == "__main__":
    sys.exit(main())
