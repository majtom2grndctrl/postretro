---
name: implement-task
description: >
  Implements a single task from a plan or ad-hoc description. Reads the task,
  loads relevant context via the agent router, examines dependent code, and
  builds the feature. Use when working a specific task from a plan, or when
  given a focused implementation request.
context: fork
argument-hint: "[plan-name/task-name | task description]"
---

# Implement Task

## Model guidance

Read [project model guidance](../model-guidance.md) for tier selection and dispatch rules. Use `standard` tier for bounded implementation; `deep` for GPU/layout/persistence contracts or producer/consumer seams; `mechanical` for prescribed mechanical edits; `frontier` for unresolved architecture or subtle lifecycle invariants.

Implement a single task. Read the brief or plan, load context, understand dependencies, build the feature. Do not commit — the caller handles integration.

## Disk space

After every numbered workflow step or task, check free space on the workspace filesystem. If less than 15 GB remains, clear Cargo incremental build caches in the active target directory and any workflow-owned target directories. Recheck. If space is still below 15 GB, clear Cargo's downloaded crate archive cache. Recheck before continuing. Delete only caches; keep full target directories, source checkouts, worktrees, and unrelated files.

## Process

### 1. Load context

Read, in order:
1. `context/lib/index.md` — route to the subsystem docs for this task; load only what applies.
2. `context/lib/development_guide.md` — conventions and constraints.
3. `context/lib/testing_guide.md` — what to test and test patterns.

### 2. Load the task

**If given a plan/task reference:**
List `context/plans/in-progress/` when resolving an active plan name. Read the brief's `index.md` and `plan.md` under `context/plans/in-progress/<plan-name>/`, or the named contract file. Extract:
- Problem, Decisions, and Acceptance, or the contract's Goal and Invariants
- Your assigned task — scope, ownership boundaries, acceptance criteria, dependencies

**If given an ad-hoc description:**
Use the description as the task spec. Ask clarifying questions only if acceptance criteria are ambiguous.

### 3. Examine dependencies

Before writing code, understand the systems your task touches:
- Read existing code in modules you'll modify or depend on
- Trace data contracts at subsystem boundaries — what do consumers expect?
- Check for related tests that document existing behavior
- If your task depends on another task's output, verify that output exists

### 4. Implement

Build the feature according to the task contract and context file conventions.

- Deliver the acceptance criteria. No more, no less.
- Follow development guide conventions.
- Follow testing guide conventions.
- Handle error states and degradation paths within scope.
- Do not add scope the task didn't ask for.

### 5. Verify

Before reporting done:
- All acceptance criteria met
- `cargo check` passes — you run solo and own the build, so run it freely
- Focused tests for the touched crate/module pass — `cargo test -p <crate> <name_filter>`, narrowed to one target to skip the `tests/` suite: `--lib` for a library crate, `--bin <name>` for a binary one (`--bin prl-build` for `postretro-level-compiler`). Confirm the reported count is non-zero and matches what you meant to run — a target/filter pair matching nothing prints `0 passed` and exits `ok`. Not the full workspace suite — the caller's gate owns full-suite runs. `postretro-level-compiler`'s cold bakes are `#[ignore]`-gated, so a bare run of it is cheap; never add `-- --ignored` (~5–7 min)
- New code follows conventions from the development guide
- Tests exist where the testing guide says they should

### 6. Report

Report what was built, which files were changed, and whether all acceptance criteria are met. If any criteria are partially met or blocked, explain why.

Do not commit, push, or run preflight. The caller handles integration.
