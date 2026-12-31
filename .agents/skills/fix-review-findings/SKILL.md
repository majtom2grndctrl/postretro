---
name: fix-review-findings
description: >
  Acts on review panel findings by dispatching concurrent mechanical workers
  for small-blast-radius items (one per file), then sequential deep workers
  for remaining issues with knock-on effects. All workers read relevant context
  files. Use after /review-panel produces findings.
argument-hint: ""
---

# Fix Findings

## Model guidance

Read [project model guidance](../model-guidance.md) for tier selection and dispatch rules. Coordinator: `standard` tier. Worker tiers follow the triage below.

Triage review panel findings and dispatch workers to fix them. Coordinate — don't produce.

## Disk space

After every numbered workflow step or task, check free space on the workspace filesystem. If less than 15 GB remains, clear Cargo incremental build caches in the active target directory and any workflow-owned target directories. Recheck. If space is still below 15 GB, clear Cargo's downloaded crate archive cache. Recheck before continuing. Delete only caches; keep full target directories, source checkouts, worktrees, and unrelated files.

## Agent brief (provide to every worker)

- The specific findings to address (`file:line`, problem, fix)
- Read `context/lib/index.md` and any files the router points to for the relevant area
- Read `context/lib/context_style_guide.md` before updating any comments or docs
- Read `context/lib/development_guide.md` before writing code
- Do not spawn subagents; writes stay at depth 2
- **Edit only — no `cargo check`, `cargo test`, or any cargo command.** Make the change, report what you touched. Concurrent workers share one `target/`; cargo's exclusive build lock serializes them and churns the incremental cache. Step 5 compiles and tests once, on a warm cache, after all edits land.

## Process

### 1. Triage

**Re-verify before classifying.** Findings may be stale — the branch can advance mid-review and concurrent workers may have already fixed things. For each finding, grep the named symbol in its *current* location (it may have moved or been renamed) and confirm the defect still exists. Drop already-resolved findings; don't dispatch fixes for them. When two panels disagree on a finding, resolve on a decisive fact — such as what the pre-refactor code did — not by vote-count.

Classify each surviving finding from the review panel output:

**Small blast radius** — `mechanical` tier, concurrent:
- Confined to a single file
- No interface or contract changes
- No knock-on effects in other crates
- Examples: missing error handling, nit, stale comment, dead code

**Everything else** — `deep` tier, sequential:
- Crosses file or crate boundaries
- Interface, contract, or exported type changes
- Knock-on effects likely
- Requires architectural judgment

Group small findings by file. Each file gets one worker.

### 2. Small-blast-radius workers (parallel)

Spawn one `mechanical` writing worker per file in a single turn. Provide the agent brief above. Escalate to `deep` if a repair exposes ambiguity or downstream consumers.

### 3. Wait and assess

Review outputs. Note unresolved findings.

### 4. Cross-file and contract workers (sequential)

Spawn 1–2 `deep` writing workers, one at a time. Provide the agent brief, plus an enumeration of likely knock-on targets. Edit-only, same as above. Escalate to `frontier` for unresolved architecture, subtle invariants, or a failed focused retry.

### 5. Compile-and-test gate

Once all edits land, spawn **one** `mechanical` test-runner worker. On the warm cache it runs:
- `cargo check` for touched crates
- **focused** tests for the touched crate/module — `cargo test -p <crate> <name_filter>`, narrowed to one target to skip the `tests/` suite: `--lib` for a library crate, `--bin <name>` for a binary one (`--bin prl-build` for `postretro-level-compiler`). Check the count — a target/filter pair matching nothing prints `0 passed` and exits `ok`. `postretro-level-compiler`'s cold bakes are `#[ignore]`-gated, so a bare run of it is cheap; never add `-- --ignored` (~5–7 min).

**Run contract:**
- Never report back to the coordinator while a build or test is still running. A "still running in the background" hand-off is a step failure.
- **Codex:** run every Cargo command in the foreground with a generous timeout; never background it. If a single command would exceed the timeout, narrow `-p <crate>`, `--lib`/`--bin <name>`, and the test filter.
- **Antigravity:** `run_command` caps synchronous wait at `10000` ms and auto-backgrounds longer runs. Set `WaitMsBeforeAsync: 10000` and `NotificationTimeoutSeconds`, end the turn without polling so reactive wakeup resumes on completion, and report only after every command finishes.

The runner reports which crates fail to compile and which tests fail, mapped to the responsible file. A dedicated runner keeps the coordinator's context clean of build output. For one or two trivial findings, run the gate inline instead.

### 6. Fix failures

Dispatch a fix worker per failure — one `mechanical` worker per file for independent failures (concurrent, edit-only), sequential `deep` workers for cross-cutting ones. Re-run step 5 until clean, or until a failure needs a user decision. Fix workers don't run cargo either — same lock contention.

### 7. Report

What was fixed, what was skipped and why, and the gate result.

Once clean, the coordinator runs `/preflight` before commit or push. The full preflight gate is authoritative; step 5 is for fast feedback and lower cache churn.
