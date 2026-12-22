#!/usr/bin/env python3
"""Check (and with --fix, repair) test anchors in plan.md and proof-map.md.

An anchor is a markdown link [`fn_name`](relative/path.rs#L123). It is correct
when line 123 of that file holds `fn fn_name(`. With --fix, a stale line number
is rewritten to the line that does; a name found nowhere in the file is
reported and left alone.
"""
import re
import sys
from pathlib import Path

BRIEF = Path(__file__).resolve().parent.parent
DOCS = [BRIEF / "plan.md", BRIEF / "proof-map.md"]
LINK = re.compile(r"\[`([A-Za-z0-9_:]+)`\]\(([^)#]+\.rs)#L(\d+)\)")


def fn_line(path: Path, name: str):
    short = name.split("::")[-1]
    pat = re.compile(r"\bfn\s+" + re.escape(short) + r"\s*[<(]")
    hits = [i for i, line in enumerate(path.read_text().splitlines(), 1) if pat.search(line)]
    return hits


def main():
    fix = "--fix" in sys.argv
    bad = 0
    for doc in DOCS:
        text = doc.read_text()

        def repl(m):
            nonlocal bad
            name, rel, line = m.group(1), m.group(2), int(m.group(3))
            path = (doc.parent / rel).resolve()
            if not path.exists():
                bad += 1
                print(f"{doc.name}: missing file {rel} for {name}")
                return m.group(0)
            hits = fn_line(path, name)
            if line in hits:
                return m.group(0)
            bad += 1
            if len(hits) != 1:
                print(f"{doc.name}: {name} found {len(hits)} times in {rel} (link L{line})")
                return m.group(0)
            print(f"{doc.name}: {name} {rel} L{line} -> L{hits[0]}")
            return f"[`{name}`]({rel}#L{hits[0]})" if fix else m.group(0)

        new = LINK.sub(repl, text)
        if fix and new != text:
            doc.write_text(new)
    print(f"{bad} stale or unresolved anchor(s){' (fixed where unique)' if fix else ''}")
    return 1 if bad and not fix else 0


if __name__ == "__main__":
    sys.exit(main())
