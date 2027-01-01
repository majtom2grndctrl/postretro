---
name: build-brief
description: >
  Executes a promoted PostRetro problem brief end to end. Compact briefs use
  one continuous build with light checkpoints. Resumable briefs add an owner
  plan review and durable task checkpoints. Both verify decisions, map
  acceptance to proof, run review and fix loops, and land the result.
argument-hint: "[brief-name]"
---

# Build Brief

## Model guidance

Read [project model guidance](../model-guidance.md) for tier selection and dispatch rules. Integrating executor: `standard` tier (`deep` for planning and shared contracts; `frontier` for unresolved architecture or subtle lifecycle invariants). Bounded workers: `standard` (`deep` for cross-crate seams or layout contracts). Prescribed mechanical edits: `mechanical`.

Build one promoted brief. Read its `compact` or `resumable` mode from the header. Both modes preserve the same Decisions and Acceptance contract. Mode changes coordination weight.

The integrating executor owns `plan.md`, shared contracts, commits, and final verification. It may delegate bounded implementation slices. Every worker reads the whole brief and relevant context. Never dispatch a task paragraph alone.

## Disk space

After every numbered workflow step or task, check free space on the workspace filesystem. If less than 15 GB remains, clear Cargo incremental build caches in the active target directory and any workflow-owned target directories. Recheck. If space is still below 15 GB, clear Cargo's downloaded crate archive cache. Recheck before continuing. Delete only caches; keep full target directories, source checkouts, worktrees, and unrelated files.

In a disposable cloud container, also delete whole target directories the next step does not build: another profile's (`target/release` after a release-only check) or a finished worktree's. A rebuild costs only time there. On the owner's machine, keep them.

## Locate the brief

Inspect `context/plans/ready/` and `context/plans/in-progress/`.

| State | Action |
|---|---|
| Brief in `ready/` | Start at **Take the brief**. |
| Brief in `in-progress/`, no `plan.md` | Claimed, not planned. Create the feature branch if missing. Resume at the reading list in **Take the brief**. |
| Compact `plan.md` says `active` | Resume the first unfinished task. |
| Resumable `plan.md` says `proposed` | Report the plan and wait for owner approval. |
| Resumable `plan.md` says `approved` | Resume the first unfinished task. |
| All tasks done | Resume at **Preflight and review**. |
| AC-to-proof table has results | Report them and wait for "land the plane." |
| `plan.md` says `blocked` | Report the block and wait for the owner. |

When the owner resolves a block, apply only the authorized wording or decision. Return to the step that raised it and re-run that check. Set the mode's normal status only after the block clears.

## Take the brief

Start from clean, current `main`. Move the brief from `ready/` to `in-progress/`. Commit the move alone and push it to `main`. The push claims the brief so no other session takes it. If the push is rejected, rebase on `origin/main` and push again. Then create the feature branch from that commit.

Read, in order:

1. `context/lib/index.md` and routed subsystem docs.
2. `context/lib/development_guide.md` and `context/lib/testing_guide.md`.
3. Brief `index.md`, then `research.md` when present.

Problem defines success. Decisions and Acceptance define the contract.

## Verify source

Resumable mode re-reads every source symbol cited by Decisions and Path.

Compact mode inspects source changes since the brief's `read at` commit. If no source changed, reuse the grounded Decision reads. Otherwise re-open affected cited symbols and their boundary consumers. Conversation continuity is not proof of unchanged source.

- **Stale Path:** record current source and adjusted approach under *Corrections*. Continue.
- **False Decision premise:** create a minimal `plan.md` with `status: blocked` and the evidence. Commit it, then stop. The owner decides whether the Decision survives.

Decisions and Acceptance belong to the owner. Stop for a material change to either. Record a clarification under *Corrections* and continue when both keep the same meaning.

## Write the plan of record

Create `plan.md` beside the brief. It must support resumption without the prior conversation.

```markdown
# <brief name> — plan of record

mode: compact | resumable
status: active | proposed | approved | blocked
read at: <short sha>

## Corrections
- <brief claim> → <current source fact>; planning around it by <approach>

## Delegated answers
- <brief question> — <answer and one-sentence reason>

## AC-to-proof

| AC | Proof | Status |
|---|---|---|
| 1 | `focused_test` | achievable as stated |
| 4 | owner, in-engine | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | <thin slice testing highest-risk premise> | integrating executor | — | |
```

Include every Acceptance row. Assign automated proof, manual proof, or `needs restatement` with exact proposed wording. Start with a thin slice only when the brief's Path names one. Task 1 is then exactly that slice, with nothing added. Otherwise order tasks by full scope, without inventing a slice: an invented one causes confusion later (owner).

If any row needs restatement, set `status: blocked`, commit the plan, and stop. This applies to both modes.

For compact mode, set `status: active`. Commit the plan, then continue. Promotion and `/build-brief` invocation are approval.

For resumable mode, set `status: proposed`. Commit the plan. Report corrections, ownership, and task order. Stop for the owner's skim. On approval, set `status: approved` and commit before implementation so a new session can recover the approval.

## Build

Execute tasks in dependency order. Keep shared contracts and integration with the integrating executor.

Delegate only when a slice has clear ownership and can be reviewed independently. Give each worker:

- Full brief and relevant `research.md`.
- Routed context docs and full Acceptance list.
- Named files or subsystem ownership.
- Upstream contracts and downstream consumers.
- Instruction not to edit `plan.md`, commit, or spawn writing subagents.

Run independent workers concurrently when their files and contracts do not overlap. The integrating executor resolves shared seams and runs Cargo commands after concurrent edits finish.

**Cargo under concurrency.** Concurrent workers run in isolated worktrees cut from the feature branch, each with its own `target/`, within the limits in `context/lib/development_guide.md` §Worktree builds. A fresh worktree's first build is cold and the engine's most expensive compile, so concurrent workers skip `cargo check` and tests. The integrating executor merges their work into the feature branch, then runs `cargo check` and focused tests once against its warm target. Sequential workers use the feature branch directly and check and test per task.

For each task:

1. Read dependent code before editing.
2. Implement and integrate.
3. Run focused tests; confirm filters matched tests.
4. Update the task row with proof and status.

Compact mode commits coherent milestones. One commit may cover the feature. Include the matching `plan.md` update in the same commit.

Resumable mode commits each completed task with its `plan.md` update. Do not create a second status-only commit.

A false Decision premise remains a blocked stop. A Path change remains a Correction. A material Decision or Acceptance change requires owner direction. A clarification that preserves their meaning does not.

A measure-and-report row does not gate the build. Never tune the change to chase its target. Its AC-to-proof result is the figure and its distance from the target, not pass or fail. When the figure misses its target, the report names the options seen; the owner decides.

## Preflight and review

Run `/preflight` after integration. Then run `/review-panel` and `/fix-review-findings` as a review → fix → focused retest loop. Repeat only while new concrete findings appear.

Mechanical fixes proceed. Findings that change a Decision or Acceptance row go to the owner. After fixes, run the full relevant gate once.

## Report results

Add a result column to the AC-to-proof table. Record pass, fail, the measured figure, or outstanding manual proof for every row. No silent gaps.

Add trial notes only when the owner is evaluating the process:

```markdown
## Trial notes
- mode: compact | resumable
- sessions used: N
- delegated implementation slices: N
- review-panel findings: N (N acted on)
- Decision premises found false: N
- Path claims corrected: N
```

Commit the plan. Report the branch, landing table, review loop, and outstanding manual checks. Wait for the owner to say "land the plane."

## Land the plane

When the owner says "land the plane":

1. Update durable `context/lib/` contracts. Hold each edit to `context/lib/context_style_guide.md`: edit, self-review the changed text against the guide, and repeat until a review finds no issue. Review it yourself, not with a reviewer agent.
2. Move the brief to `context/plans/done/`. Mark it done in `context/plans/roadmap.md` when listed.
3. Commit the move, plan, and context updates together.
4. Remove session worktrees, their dedicated target dirs, and session-owned temporary files.
5. Run `cargo clean -p <crate>` for crates with heavy session churn. Never run bare `cargo clean`.
6. Push the feature branch.
7. Open a pull request into `main` unless one already exists for the branch (check first; if it does, update its description instead). Use `gh pr create` where `gh` is available, otherwise the GitHub MCP `create_pull_request` tool. The orchestrator opens the PR and writes the description itself, because it holds the session's context.
8. Report the PR link to the owner.

### Pull request description

Write the description from `plan.md` and the session, not from the commit log. If the repo has a PR template, mirror its headings. Otherwise use:

- **Summary.** The problem the brief solved and what changed, in a few sentences. Name the brief.
- **Acceptance results.** The final AC-to-proof table: pass, fail, the measured figure, or outstanding manual proof for every row. No silent gaps.
- **Corrections and decisions.** Corrections recorded against the brief, and any owner rulings made during the build.
- **Review.** What `/review-panel` found, what was fixed, and what was deliberately left, each with its reason.
- **Verification.** The gate that ran (preflight, focused tests) and its result, plus anything that could not run in this environment, such as GPU-gated tests.
- **Context updated.** The `context/lib/` docs changed by step 1.
- **Manual checks for the reviewer.** Anything the owner still has to try in-engine.

Include an attribution footer only if the active harness requires one for pull requests.

## Merged

When the owner says "we're merged" or otherwise reports the branch merged into `main`:

1. `git fetch origin`.
2. Verify the merge: `git merge-base --is-ancestor <feature-branch> origin/main` succeeds, or `gh pr view <feature-branch>` reports `MERGED` after a squash merge. Confirm the brief sits in `context/plans/done/` on `origin/main`. Stop and report if either check fails.
3. Switch to `main`. Fast-forward to `origin/main`.
4. Delete the local feature branch. `-D` is safe once step 2 passes. Remove its worktrees, then `git worktree prune`.
5. Clean every PostRetro crate from both target dirs; on Windows PowerShell, translate per `context/lib/development_guide.md` §Build and run (*Windows shells*):

```bash
cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | "-p", .name' | xargs cargo clean
cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | "-p", .name' | xargs cargo clean --target-dir target/preflight-clippy
```

## Invariants

- `plan.md` holds state needed to resume.
- Decisions and Acceptance remain owner-owned.
- Compact changes checkpoints, not contract rigor.
- Delegation shares full context; no task-paragraph contracts.
- Integrating executor owns seams, tests, and commits.
