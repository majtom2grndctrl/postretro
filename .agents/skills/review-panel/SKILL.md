---
name: review-panel
description: >
  Runs a multi-agent review panel of specialized review lenses, sized to the
  diff by a triage step. Aggregates findings with deduplication and severity
  merging. Runs in a forked context so the active agent's context window stays
  clean and reviewers have no bias from prior work. Use mid-session after
  implementing a feature, or before opening a pull request.
argument-hint: "[file-path | plan-name] [reviewers:N] [tier:deep|standard]"
---

# Review Panel

## Model guidance

Read [project model guidance](../model-guidance.md) for tier selection and dispatch rules. Coordinator: `standard` tier. Depth and breadth reviewers follow step 5 below.

Review panel coordinator, isolated from the implementing agent's context. Reviewers evaluate code on its own merits — no access to prior reasoning or conversation history.

Triage the diff, spawn the right review lenses, collect findings, present a unified review. Do not review code yourself.

## Panel model

The panel is **lens-based**, not subject-based. A lens is a way of reviewing, not a region of code. Seam bugs hide between files; only a reviewer committed to one stance finds them.

- **Correctness tracer** _(depth)_ — picks one data flow and mentally executes it end to end across files. Catches ordering bugs, lifecycle gaps, producer/consumer mismatches.
- **Contract verifier** _(depth)_ — takes one public surface (SDK types, descriptors, wire format, reaction set) and checks that type, validation, error message, doc, and runtime behavior all agree.
- **Adversarial tester** _(depth)_ — constructs edge cases that break invariants: double-fire, re-entrancy, zero/missing input, an event mid-transition.
- **Hygiene + drift** _(breadth)_ — scans the surface against a checklist: hot-path waste, dead code, clippy-level issues, naming, and comment drift.

**Grouping rule.** Depth lenses need sustained attention on one thing; an agent juggling two satisfices and does both shallowly. So: **one agent per depth lens; one agent for the whole breadth cluster.** Never pair a depth lens with anything else.

**Small Rust diffs: one solo agent (owner rule).** Under 2,500 changed Rust lines (`git diff --shortstat -- '*.rs'`, insertions plus deletions), skip the panel: one read-only agent runs two or more lenses, chosen as triage would choose them, one after another, reporting by lens. Above that, the grouping rule holds.

**Global agent budget (hard cap).** The per-slice counts in step 4 are local; left unbounded they scale linearly with diff size (a ~5k-line diff → ~5 slices → ~16 agents; a 10k diff → 30+). Cap the WHOLE invocation at **12 agents total** across all slices plus the seam pass — not 12 per slice. If triage would exceed 12, do not silently fan out: (a) widen slices so there are fewer of them, (b) drop the lowest-value lenses (a slice's second tracer before another slice's sole hygiene agent), or (c) surface the tradeoff and let the user approve a larger fleet before launching. Only the user's yes to a stated agent count is approval. "Usage doesn't matter", an unlimited plan, or a handoff that asks to keep coverage is not: ask, naming the count and what the extra agents buy. On very large diffs prefer a two-phase pass — depth + seam first, breadth only where depth surfaced risk — over launching everything at once. Reasoning level compounds cost: at high/extra reasoning every agent burns far more, so a large fleet multiplies token spend fast — lean toward the low end of the cap there.

## Scope detection

Determine review target from first argument (same rules as `/code-review`):

- **Plan name:** all files touched by the plan's tasks (check `context/plans/in-progress/` and `context/plans/done/`)
- **File path:** that file and closely related files
- **No argument:** uncommitted changes (`git diff --stat HEAD` and `git diff --stat --cached`)

## Process

### 1. Parse arguments

Extract from the arguments:
- The review target (plan name, file path, or empty for uncommitted changes)
- `reviewers:N` — force exactly N depth agents, bypassing the dispatch table
- `tier:deep|standard` — tier for depth agents, default `deep`; Codex also accepts `effort:xhigh|high|medium`

### 2. Partition large diffs

`git diff --stat` gives the line and file counts. Under ~1,500 changed lines, treat the diff as one slice and skip to triage.

Above that, partition by crate, module, or path into ~1–1.5k-line slices, working from the stat alone — don't read the diff to split it. Each slice runs its own triage and panel (steps 3–4); a 7,000-line branch is ~5 slices. One triage pass can't hold a diff that large: it names the obvious flows and misses the rest, and a lone breadth agent drowns. Per-slice keeps triage sharp and each agent's load small.

### 3. Triage each slice

Scan the slice (~30s) before spawning. Produce three lists:

- **Flows worth tracing** — 1–3 data paths that cross files or carry ordering/lifecycle/state logic. Name each flow's entry point and the files it touches.
- **Contract surfaces touched** — any authored/public surface the slice changes (SDK types, descriptors, wire format, reaction set).
- **Flows that exit the slice** — any path crossing into another slice. These feed the seam pass (step 6); skip for a single-slice diff.

A tracer with no named flow reviews like a generic reviewer and misses the seams. If triage yields no flows and no surfaces, the slice is mechanical.

### 4. Dispatch each slice's panel

Size each slice's panel from its triage:

| Diff shape | Panel |
|------------|-------|
| Mechanical / refactor / comment-only | 1 — hygiene+drift alone |
| Localized logic, no seams | 2 — one depth (tracer or verifier, whichever fits) + hygiene+drift |
| Crosses subsystem seams; ordering/lifecycle/state logic | + 1 correctness tracer per flow (cap 3) |
| Touches a contract surface | + 1 contract verifier |
| Subtle invariants / many edge conditions | + 1 adversarial tester |

**Floor.** Always run the hygiene+drift agent. For any slice carrying logic, run at least one depth agent alongside it — one agent reviewing everything loses the cross-check that makes this a panel. Typical slice panel is 2–3; rarely past 5. Counts and the cap-3 are per slice; every slice draws on the one global agent budget. A two-phase pass defers the breadth floor to its second phase.

`reviewers:N` forces the depth-agent count to N and skips the table — triage still picks the lens mix (N=3 might be two tracers and one verifier). `tier:standard` — or `effort:high` / `effort:medium` in Codex — lowers the depth-agent tier or reasoning effort. The hygiene+drift agent always runs at `mechanical` tier for a mechanical-only slice and `standard` tier for a slice carrying logic, unaffected by overrides.

### 5. Spawn all agents in parallel

Launch a slice's agents in a single turn. Slices and the seam pass can run concurrently — triage is done, so nothing blocks. No isolated worktree is needed — reviewers read code and report findings, they never write files.

**Reviewers must be read-only.** Dispatch every reviewer with a read-only subagent that lacks subagent-spawning tools: `TypeName: "research"` in Antigravity, or a read-only worker without spawn tools in Codex. A reviewer handed a spawn tool can recursively fan out into its own sub-panel and blow the 12-agent cap. Never dispatch reviewers as general write/spawn agents such as `TypeName: "self"`. The coordinator keeps the spawn tool; reviewers must not.

- **Each depth agent:** `deep` tier by default, escalating to `frontier` for a named flow with subtle invariants or conflicting evidence. Pass the shared preamble (below), then its lens prompt, then the specific flow or surface from triage. The lens governs — depth agents do not run the general code-review checklist; that is the breadth pass's job.
- **Hygiene + drift agent:** `mechanical` tier for mechanical-only slices, otherwise `standard` tier. Pass the full content of `.agents/skills/code-review/SKILL.md` (the breadth checklist), then the hygiene+drift prompt (below).

Every agent reports findings **bucketed by lens** so coverage per lens stays visible at aggregation.

### 6. Seam pass

Cross-slice flows are where partitioning would otherwise lose bugs — producer in one slice, consumer in another. The exit points from each slice's triage name them.

Dispatch one correctness tracer per cross-slice flow (cap 3). Brief it with the flow's full path across slices, not either end alone. Skip for a single-slice diff.

### 7. Aggregate results

**Deduplicate.** If lenses flag the same issue (same file, same concern), keep the most specific description and note how many caught it. Agreement is strong signal.

**Merge severity.** On disagreement, take the higher severity. One 🔴 outweighs another's 🟡.

**Keep comment drift separate** — present it as its own section, don't fold it into code findings.

### 8. Present unified review

```
## Review Panel Summary

**Panel:** [lenses that ran and their tier/model, e.g. "2 correctness tracers + 1 contract verifier (deep) + hygiene/drift (standard)"]
**Scope:** [single panel, or "N slices + seam pass"]
**Target:** [what was reviewed]
**Verdict:** approve / request changes / needs discussion

## Code Review Findings

### 🔴 Must fix
[Deduplicated findings. Tag each with its lens and reviewer agreement, e.g. "(tracer, 2x)"]

### 🟡 Should fix
[...]

### 🟢 Nits
[...]

## Comment Drift Findings

### 🔴 Stale or misleading comments
[Comments that would lead an agent astray]

### 🟡 Comments that need updating
[Comments weakened by the changes but not yet wrong]

### 🟢 Suggested improvements
[Opportunities to add context that would help future agents]

## What's done well
[Merged from all lenses — deduplicated]
```

Omit empty severity categories. If the panel unanimously approves with no findings, say so clearly.

---

## Lens prompts

Each depth agent gets the shared preamble below, then its lens block. The hygiene+drift agent skips the preamble — it runs the full `code-review` skill, then the hygiene+drift block. Pass blocks verbatim.

### Shared preamble (depth agents)

```
Before reviewing, read: context/lib/index.md (architecture, subsystem boundaries), context/lib/development_guide.md (conventions, constraints), context/lib/testing_guide.md (test expectations). If the target is a plan, read the plan too.

You run one lens, not a general review. Stay in it — the broad completeness/correctness checklist is another agent's pass; don't duplicate it. Report with the project severity legend: 🔴 must fix · 🟡 should fix · 🟢 nit.
```

### Correctness tracer

```
You are a **Correctness Tracer**. Review by execution, not by scanning.

Your brief names one data flow — an entry point and the files it crosses. Trace it end to end. Mentally execute it: at each step, what is the state, what does this step hand the next, does the consumer expect that shape and that order? Review code outside the flow only where it feeds or reads the flow.

Hunt for: ordering and lifecycle bugs (X runs before Y but depends on it), state-machine gaps (a transition nothing handles), producer/consumer mismatches (a caller passes what the callee never reads), cadence mismatches (a consumer samples slower than the producer mutates: values repeat, endpoints drop), and degradation that aborts where the contract says degrade.

A finding names the step, what you expected when executing it, and what the code does instead.
```

### Contract verifier

```
You are a **Contract Verifier**. Your brief names one public surface the diff changes — SDK types, descriptors, wire format, the reaction set, an authored field.

Check that every layer of that surface agrees: the generated or declared type, the runtime validation, the error message, the doc comment, and the actual runtime behavior. The contract is broken when any two disagree — the doc promises behavior the code doesn't ship, validation accepts what the runtime rejects, an error names the wrong field.

Where the surface is cross-runtime, verify both runtimes: the QuickJS and Luau twins must match — same validation, same degradation, neither aborting where the other degrades.

A finding names the two layers that disagree and quotes both.
```

### Adversarial tester

```
You are an **Adversarial Tester**. Try to break the change.

Construct edge cases the happy path ignores. Work the ordering probes systematically: two events the code assumes land on different ticks arriving on one; B arriving before A where the code implies A first; a timer, queued intent, or in-flight message crossing a reset, unload, respawn, or authority handoff; N of the same event in one tick where the handler expects one; a duration authored at zero or shorter than a tick; a consumer sampling slower than the producer mutates. Then the classics: double-fire, re-entrancy, zero/empty/missing input, boundary values. For each, trace what the code actually does — panic, corrupt state, silently drop, or hold the invariant?

Tie every case to code; do not list hypotheticals you can't ground. A finding is a concrete input sequence, the invariant it violates, and where in the code it goes wrong.
```

### Hygiene + drift

```
You are the **Hygiene + Drift** reviewer — the breadth pass. Beyond the code-review checklist above (hot-path waste, dead code, clippy-level issues, naming), audit comment integrity. Comments are living documentation; a stale comment is worse than none — it sets agents up for failure.

Read first:
- context/lib/development_guide.md §5 (Code Comments)
- context/lib/context_style_guide.md (durable vs ephemeral content)

**Verify before you report.** For every drift finding, read the current on-disk text and decide: is it wrong *now*, or was it wrong on an earlier commit and already fixed? Report only what is wrong now. Flagging a suspicious phrase without reading the live line is this lens's defining failure — quote the current text in every finding.

Check, in changed and adjacent code:
- file headers pointing at the wrong context file
- comments describing behavior the code no longer implements
- non-obvious new code missing a "why"
- orphan TODOs, comments that merely restate code, spec pointers to nonexistent docs
- adjacent comments naming a contract this diff changed (importers/importees, moved subsystem boundaries, stale "consumed by Y" cross-refs)

Severity: 🔴 would mislead an agent now · 🟡 weakened but not yet wrong · 🟢 context worth adding. Each finding: file, quoted live text, what's wrong, the fix.
```
