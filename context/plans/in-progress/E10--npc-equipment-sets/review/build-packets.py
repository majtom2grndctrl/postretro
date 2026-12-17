#!/usr/bin/env python3
"""Rebuild E10 review-panel lens packets from durable triage/scope and the live review-panel skill.

Usage: python3 build-packets.py <out_dir> [SID ...]
Writes <out_dir>/<SID>-<lens>.md for every pending lens of the named slices (all slices when none
named), plus SEAM1..SEAM3 when requested by name. Packets are disposable; this script and the
durable review files reproduce them. Lens blocks are copied verbatim from .claude/skills/review-panel.
"""
import json, re, subprocess, sys
from pathlib import Path

ROOT = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip())
PLAN = "context/plans/in-progress/E10--npc-equipment-sets"
REVIEW = ROOT / PLAN / "review"
BASE = "cfbcaad14"
TIP = "26a1227f8993f605ea940f555029eb9e88fbdd30"
CODES = {"tracer": "CT", "verifier": "CV", "adversarial": "AT", "hygiene_drift": "HD"}
SKILL = (ROOT / ".claude/skills/review-panel/SKILL.md").read_text()
CODE_REVIEW = (ROOT / ".claude/skills/code-review/SKILL.md").read_text()


def block(title):
    m = re.search(r"### " + re.escape(title) + r"\n\n```\n(.*?)\n```", SKILL, re.S)
    if not m:
        sys.exit(f"lens block not found: {title}")
    return m.group(1)


LENS_BLOCK = {
    "tracer": block("Correctness tracer"),
    "verifier": block("Contract verifier"),
    "adversarial": block("Adversarial tester"),
    "hygiene_drift": block("Hygiene + drift"),
}
PREAMBLE = block("Shared preamble (depth agents)")


def triage_section(sid):
    text = (REVIEW / "triage.md").read_text()
    m = re.search(r"(## " + sid + r" — .*?)(?=\n## )", text, re.S)
    return m.group(1).strip()


def seam_section(n):
    text = (REVIEW / "triage.md").read_text()
    sec = re.search(r"## Cross-slice seam pass.*?(?=\n## )", text, re.S).group(0)
    m = re.search(r"\n" + str(n) + r"\. (\*\*.*?)(?=\n\d\. |\n\nThese seam briefs)", sec, re.S)
    return m.group(1).strip()


def numstat(rev, paths):
    out = subprocess.check_output(["git", "diff", "--numstat", rev, "--"] + paths, text=True, cwd=ROOT)
    res = {}
    for line in out.splitlines():
        a, d, p = line.split("\t")
        res[p] = (int(a), int(d))
    return res


HEAD = subprocess.check_output(["git", "rev-parse", "--short=9", "HEAD"], text=True, cwd=ROOT).strip()


def resolved_findings(status):
    rows = []
    for f in status["findings"]:
        rows.append(f"- {f['id']} ({f['status']}): {f['summary']} — {', '.join(f['locations'])}")
    return "\n".join(rows)


COMMON_RULES = """## Role and rules

- You are an independent reviewer running ONE lens. You did not write this code and have no access to the implementer's reasoning. Evaluate on the code's merits.
- Read-only. Do not edit source, tests, docs, plan, proof map or status files. Do not run Cargo or any build/test (the coordinator owns the single Cargo runner; you did not execute tests, so claim no runtime evidence). Do not commit. Do not spawn agents.
- The ONLY file you may write is your report, `{report}`, written with a single Bash heredoc (`cat > … <<'EOF'`), overwriting any earlier copy. If your harness forbids creating files, write nothing and return the COMPLETE report as your final message instead; the coordinator saves it verbatim.
- Read each required range completely, in bounded chunks (e.g. Read with offset/limit). Output that was truncated does not count as read. Disclose every required range you did not read as a reading gap.
- Completeness is the acceptance bar for your scope: every scoped line, the producer/consumer code your flow or surface crosses, and the context sections that govern it. A report that skips any of those goes back to you to finish; disclosing a skipped read does not stand in for doing it. Context your flow or surface does not cross is not required. Use exact line numbers, never `~`.
- Owner invariants (never propose weakening): no `unsafe` without owner approval; the renderer owns GPU calls; frame order Input → Game logic → Audio → Render → Present; NPC equipment is not Inventory; the brief's switching, retention, availability and clip-ownership rules stay unchanged. The brief's Decisions and Acceptance rows are the owner contract: a finding that would change one is reported as `owner decision`, not as a fix.
- Report only concrete, source-grounded findings: file:line, quoted live text, and (for depth lenses) the concrete input sequence, what you expected at that step and what the code does. A suspicion you cannot ground is not a finding; put it under reading gaps or open questions.
- Do not re-report findings already resolved (listed below) unless the live code still exhibits them.
- Final message to the coordinator: if you wrote the report, ≤ 300 words with the verdict, each finding as `ID · severity · file:line · one line`, and reading gaps. If you could not write it, that short summary followed by the complete report.
"""

CONTEXT = """## Required governing context

Read before reviewing, and read only what your scope crosses:

1. `context/lib/index.md` in full — it is short and routes the rest. From `context/lib/development_guide.md` and `context/lib/testing_guide.md`, read the sections your lens applies.
2. The routed contracts your scope touches. Triage names these as governing: `context/lib/entity_model.md` §2, §4, §7c; `context/lib/scripting.md` §2, §11, §12 and hot reload; `context/lib/networking.md` snapshot ordering / version gates; `context/lib/resource_management.md` §7. Read completely each section your flow or surface crosses; skip the rest.
3. The E10 brief `{plan}/index.md` (owner contract): its Decisions and every Acceptance row your scope touches. Then the `{plan}/research.md` pins and `{plan}/plan.md` entries those rows and your files cite (later dated entries supersede earlier ones), and the matching `{plan}/proof-map.md` rows (A001–A108 / M01–M03 map to tests).

Grep may find a section; it does not replace reading it. List each section you read and each you judged out of scope.
"""

REPORT_FMT = """## Report format (`{report}`)

```
# {sid} — {lens_title}

Reviewer: independent {lens} lens ({model}); HEAD {head}; target {base}..{tip} plus overlay.

## Verdict
approve | approve_after_fixes | request_changes — one paragraph.

## Code findings
### 🔴 Must fix / ### 🟡 Should fix / ### 🟢 Nits   (omit empty)
{sid}-{code}-NN — file:line — quoted live text — concrete sequence, expected vs actual — proposed fix.

## Comment drift
(🔴/🟡/🟢 with quoted live text; or "None")

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
Context sections read and sections judged out of scope; producers/consumers read outside scope (path:ranges).

## Reading gaps
"None" or each unread required range and why.

## What's done well

## Self-check
Accuracy and completeness check of this report; state that no tests were executed.
```
"""


def scope_block(files):
    paths = [f["path"] for f in files]
    over = numstat(f"{TIP}..HEAD", paths)
    rows = ["| Path | Status | Baseline +/- | Overlay since tip +/- |", "|---|---|---|---|"]
    ta = td = oa = od = 0
    for f in files:
        o = over.get(f["path"], (0, 0))
        rows.append(f"| `{f['path']}` | {f['status']} | +{f['added']}/−{f['deleted']} | +{o[0]}/−{o[1]} |")
        ta += f["added"]; td += f["deleted"]; oa += o[0]; od += o[1]
    rows.append(f"| **Total** | | +{ta}/−{td} = {ta+td} | +{oa}/−{od} |")
    plist = " \\\n  ".join(paths)
    return "\n".join(rows), plist, oa + od


def slice_packet(s, lens, status, model):
    sid = s["id"]
    report = f"{PLAN}/review/{sid}-{lens}.md"
    table, plist, overlay = scope_block(s["files"])
    parts = [f"# E10 review packet — {sid} — {lens}", ""]
    parts.append(f"Target: production baseline `{BASE}..{TIP}` on branch `codex/e10-npc-equipment-sets`; live HEAD `{HEAD}`. Review every changed line of the baseline diff for the paths below, plus any post-baseline overlay (repairs made during this review) on the same paths.\n")
    parts.append(COMMON_RULES.format(report=report))
    parts.append(CONTEXT.format(plan=PLAN))
    if lens == "hygiene_drift":
        parts.append("## Breadth checklist — full `.claude/skills/code-review/SKILL.md` (apply it to this scope; its `!` shell lines are for you to run if useful)\n\n" + CODE_REVIEW)
        parts.append("## Lens\n\n" + LENS_BLOCK[lens])
    else:
        parts.append("## Lens\n\n" + PREAMBLE + "\n\n" + LENS_BLOCK[lens])
        named = {"tracer": "flow", "verifier": "contract surface", "adversarial": "subtle-invariant area"}[lens]
        parts.append(f"Your named {named}: take it from the slice triage below (`Flow:` for tracers, `Contract:` for verifiers, both for adversarial). Follow producers and consumers outside the slice only where they feed or read that {named}.")
    parts.append("## Slice triage (verbatim from review/triage.md)\n\n" + triage_section(sid))
    parts.append(
        "## Exact scope\n\n" + table +
        f"\n\nBaseline diff: `git diff {BASE}..{TIP} -- \\\n  {plist}`\n\n"
        + (f"Overlay: `git diff {TIP}..HEAD -- <same paths>` ({overlay} changed lines). Review the live file.\n" if overlay else "No post-baseline overlay on these paths.\n")
        + "\nFor files with status A, reading the complete current file covers the diff. For extractions or moves, compare old and new bodies and the wiring between them.")
    parts.append("## Already-resolved findings (do not re-report unless live code still shows them)\n\n" + resolved_findings(status))
    parts.append(REPORT_FMT.format(report=report, sid=sid, lens=lens, lens_title=lens.replace("_", " + ").title(), model=model, head=HEAD, base=BASE, tip=TIP, code=CODES[lens]))
    return "\n\n".join(parts) + "\n"


def seam_packet(n, status):
    sid = f"SEAM{n}"
    report = f"{PLAN}/review/{sid}-tracer.md"
    parts = [f"# E10 review packet — {sid} — cross-slice correctness tracer", ""]
    parts.append(f"Target: production baseline `{BASE}..{TIP}` on branch `codex/e10-npc-equipment-sets`; live HEAD `{HEAD}`, including post-baseline review repairs. `review/scope.json` maps each slice id (S01–S28) to its exact paths.\n")
    parts.append(COMMON_RULES.format(report=report))
    parts.append(CONTEXT.format(plan=PLAN))
    parts.append("## Lens\n\n" + PREAMBLE + "\n\n" + LENS_BLOCK["tracer"])
    parts.append("You trace ONE cross-slice flow end to end, across the slices it names — not either end alone. Slice panels review each slice locally; your job is the seams between them: producer in one slice, consumer in another.")
    parts.append("## Your flow (verbatim from review/triage.md)\n\n" + seam_section(n))
    parts.append("## Already-resolved findings\n\n" + resolved_findings(status))
    parts.append(REPORT_FMT.format(report=report, sid=sid, lens="tracer", lens_title="Seam Tracer", model="opus", head=HEAD, base=BASE, tip=TIP, code="ST"))
    return "\n\n".join(parts) + "\n"


def main():
    out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
    want = set(sys.argv[2:])
    scope = json.loads((REVIEW / "scope.json").read_text())
    status = json.loads((REVIEW / "status.json").read_text())
    st = {s["id"]: s for s in status["slices"]}
    for s in scope["slices"]:
        if want and s["id"] not in want:
            continue
        for lens in st[s["id"]]["lenses"]:
            if lens["status"] == "completed":
                continue
            model = "sonnet" if lens["lens"] == "hygiene_drift" else "opus"
            p = out / f"{s['id']}-{lens['lens']}.md"
            p.write_text(slice_packet(s, lens["lens"], status, model))
            print(p)
    for n in (1, 2, 3):
        if f"SEAM{n}" in want:
            p = out / f"SEAM{n}-tracer.md"
            p.write_text(seam_packet(n, status))
            print(p)


if __name__ == "__main__":
    main()
