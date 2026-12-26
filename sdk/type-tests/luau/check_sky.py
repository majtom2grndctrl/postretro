#!/usr/bin/env python3
"""Check the generated `postretro/sky` types with the official luau-analyze.

Usage: python3 sdk/type-tests/luau/check_sky.py /path/to/luau-analyze [--show]
The stock CLI cannot load declaration files, so every type here is lifted from
the generated `postretro.d.luau` into a module, without rewriting it. The sky
example must pass, and `sky-refusals.luau` must fail on each line marked
`-- error:` and nowhere else.

It runs the old type solver, which luau-lsp uses unless told otherwise. Under
the new one the generated `defineReaction` refuses a list of steps as a body.
"""

from pathlib import Path
import os
import re
import subprocess
import sys
import tempfile

if len(sys.argv) < 2:
    raise SystemExit(__doc__)

fixtures = Path(__file__).resolve().parent
sdk = fixtures.parents[1] / "types" / "postretro.d.luau"
lines = sdk.read_text(encoding="utf-8").splitlines()


def code(text):
    """`text` without comments and string literals, for reading names out of it."""
    return re.sub(r'"[^"\n]*"|--[^\n]*', lambda found: "_" if found[0].startswith('"') else "", text)


def block(start):
    """The declaration opening on line `start`, through its last line."""
    taken = [lines[start]]
    for line in lines[start + 1:]:
        so_far = code("\n".join(taken))
        depth = sum(so_far.count(c) for c in "{(") - sum(so_far.count(c) for c in "})")
        continues = so_far.rstrip().endswith(("=", "|", "&", ":")) or line.lstrip().startswith(("|", "&"))
        if depth <= 0 and not continues:
            break
        taken.append(line)
    return "\n".join(taken)


types = {}
for number, line in enumerate(lines):
    found = re.match(r"(?:export )?type (\w+)", line)
    if found:
        types[found[1]] = block(number)


def only(pattern):
    found = [number for number, line in enumerate(lines) if re.match(pattern, line)]
    if len(found) != 1:
        raise SystemExit(f"expected exactly one generated line matching {pattern!r}, found {len(found)}")
    return found[0]


def member(module, name):
    """The generated type of `name` in the module type `module`."""
    found = re.findall(rf"(?m)^  {name}: (.*),$", types[module])
    if len(found) != 1:
        raise SystemExit(f"expected exactly one `{name}` in {module}")
    return found[0]


define_reaction = block(only(r"declare defineReaction:")).removeprefix("declare defineReaction:")
wait = re.fullmatch(
    r"declare function wait\((.*)\): (.*)", lines[only(r"declare function wait\(")]
)
if wait is None:
    raise SystemExit("unexpected shape of the generated `wait` declaration")

# What the example and the refusals require, by the module they require it from.
modules = {
    "postretro/sky": "PostretroSkyModule",
    "postretro": "{ defineReaction: %s, wait: (%s) -> %s }" % (define_reaction, wait[1], wait[2]),
    "postretro/ui": "{ playSound: %s, screenShake: %s }" % (
        member("PostretroUiModule", "playSound"),
        member("PostretroUiModule", "screenShake"),
    ),
}

def stub(held):
    """A module returning a value of the generated type `held`, with the
    generated declarations it names."""
    wanted, pending = set(), [held]
    while pending:
        for name in re.findall(r"\b[A-Za-z_]\w*\b", code(pending.pop())):
            if name in types and name not in wanted:
                wanted.add(name)
                pending.append(types[name])
    declared = "\n".join(text for name, text in types.items() if name in wanted)
    return f"--!strict\n{declared}\nreturn (nil :: any) :: {held}\n"


def stub_name(required):
    return "sdk-" + required.replace("/", "-")

def place(root, source, target):
    """Copies `source` to `root/target`, pointing each require at a file."""
    path = root / target
    path.parent.mkdir(parents=True, exist_ok=True)

    def resolve(found):
        wanted_path = found[1]
        held = stub_name(wanted_path) if wanted_path in modules else wanted_path
        relative = os.path.relpath(root / held, path.parent).replace(os.sep, "/")
        if not relative.startswith("."):
            relative = "./" + relative
        return f'require("{relative}")'

    text = source.read_text(encoding="utf-8")
    placed_text = re.sub(r'require\("([^"]+)"\)', resolve, text)
    # A definitions file makes its types global. Stand each one the file names
    # in for that, on its first line so that no line moves.
    named = sorted(
        name for name in set(re.findall(r"[:|]\s*\(?([A-Z]\w*)\b(?!\.)", code(text)))
        if re.search(rf"(?m)^export type {name}\b", stub(modules["postretro/sky"]))
    )
    if named:
        relative = os.path.relpath(root / stub_name("postretro/sky"), path.parent).replace(os.sep, "/")
        if not relative.startswith("."):
            relative = "./" + relative
        aliases = "".join(f"type {name} = Sdk_.{name}; " for name in named)
        placed_text = f'local Sdk_ = require("{relative}"); {aliases}{placed_text}'
    path.write_text(placed_text, encoding="utf-8")
    return path


def errors(root, path):
    result = subprocess.run(
        [sys.argv[1], "--mode=strict", "--solver=old", "--formatter=gnu", str(path.relative_to(root))],
        capture_output=True, text=True, cwd=root,
    )
    output = result.stdout + result.stderr
    found = re.findall(r"(?m)^(.+?):(\d+)\.\d+-\d+\.\d+: \w*Error: (.*)$", output)
    # Lints, such as an unused level function, are not type errors.
    if (result.returncode != 0) != bool(found):
        raise SystemExit(f"unreadable result for {path.name}, exit {result.returncode}:\n{output}")
    # One fault is the generated file's own, in its root state ref types, and
    # no subject of this test.
    stubs = {f"{stub_name(required)}.luau" for required in modules}
    return {
        (Path(file).name, int(line)) for file, line, message in found
        if Path(file).name not in stubs
        or message.strip() != "Recursive type being used with different parameters."
    }, output


with tempfile.TemporaryDirectory(prefix="postretro-luau-sky-types-") as temporary:
    root = Path(temporary)
    for required, held in modules.items():
        (root / f"{stub_name(required)}.luau").write_text(stub(held), encoding="utf-8")
    example = fixtures / "sky"
    # Nothing requires the mod's `skies.luau`, and beside the `skies` folder its
    # name makes this checker call the folder's paths ambiguous.
    placed = [
        place(root, source, "root-skies.luau" if source == example / "skies.luau"
              else source.relative_to(example))
        for source in sorted(example.rglob("*.luau"))
    ]
    for path in placed:
        found, output = errors(root, path)
        if found:
            raise SystemExit(f"the example must pass without diagnostics:\n{output}")
    print(f"example: {len(placed)} files pass")

    # A require that did not resolve, or a type the checker gave up on, would
    # read as `any` and pass anything.
    canary = root / "canary.luau"
    canary.write_text(
        '--!strict\n'
        'local controls = require("./skies/controls")\n'
        'local Postretro = require("./sdk-postretro")\n'
        'controls.power.toggle()\n'
        'Postretro.defineReaction("canary", 5)\n',
        encoding="utf-8",
    )
    found, output = errors(root, canary)
    if found != {("canary.luau", 4), ("canary.luau", 5)}:
        raise SystemExit(f"the generated types must reach the files that require them:\n{output}")

    refusals = place(root, fixtures / "sky-refusals.luau", "sky-refusals.luau")
    marked = {
        (refusals.name, number)
        for number, line in enumerate(refusals.read_text(encoding="utf-8").splitlines(), 1)
        if "-- error:" in line
    }
    if not marked:
        raise SystemExit("no line of sky-refusals.luau is marked")
    found, output = errors(root, refusals)
    if found != marked:
        raise SystemExit(
            f"marked lines that passed: {sorted(marked - found)}\n"
            f"other lines that failed: {sorted(found - marked)}\n{output}"
        )
    print(f"refusals: {len(marked)} marked lines fail, and no other")
    if "--show" in sys.argv:
        print(output)
