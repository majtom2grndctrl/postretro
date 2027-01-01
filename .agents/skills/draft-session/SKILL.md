---
name: draft-session
description: >
  Guides a planning conversation before choosing an execution artifact.
  Grounds the problem in source, resolves owner decisions, defines proof,
  and routes the work to a direct build, a problem brief, or no work. Invoke
  first, before /draft-brief, unless the route is already settled.
---

# Draft Session

## Model guidance

Read [project model guidance](../model-guidance.md) for tier selection and dispatch rules. Orchestrator: `deep` tier (`frontier` for unresolved architecture or conflicting evidence). Bounded read-only scouts: `mechanical` for exact symbol checks, `standard` or `deep` when tracing cross-file behavior.

Run the conversation that precedes an artifact. The session ends in a handoff block; the route's skill consumes it. `/draft-brief` carries the format rules and assumes this session already happened.

## Current plans

List `context/plans/drafts/`, `context/plans/ready/`, and `context/plans/in-progress/` before routing.

## Stance

**Build more right faster.** Agents write code fast enough that baby steps cost more than they save. When the destination is clear, decide the full shape and build it in strides. Small increments earn their cost only where the path is uncertain, and this session resolves that uncertainty up front. A foundation ships with its first consumer, which proves it. Size capacity for the genre's table stakes (hordes, large arenas, co-op), not today's maps; measuring current content confirms a design and never gates it. Pre-stable, break rather than bridge: retire the old field, form or path, and fix every consumer in the same change. Keep no fallback or alias for compatibility alone. Ask only when the break carries a product cost.

**Work as an orchestrator.** After a baseline read, dispatch bounded, read-only research agents — one question each, returning claim, symbol, and confidence. Keep your own context for decisions. Never delegate a product or architectural decision: a delegated answer is a report, and it grounds no one.

**Do not delegate task decomposition, line-level verification, or a map of the whole tree.** Each is the executor's job. Pre-doing it is how a conversation turns into a plan nobody asked for.

## The loop

### 1. Understand the observation

Who raised it — player, modder, developer, a review finding — and what outcome matters. Name the basis: an observed defect, a requested capability, an anticipated need, or an experiment. A defect gets a cause in one sentence; check that the outcome cures it, because an outcome that reads just as well with the cause deleted is aimed at a symptom. A capability gets the behavior it adds and who uses it; do not manufacture a defect to justify it.

### 2. Ground the premise

The user's diagnosis or framing is a hypothesis. Route through `context/lib/index.md`, open the source, and separate verified facts from hypotheses before anything else. A research question is well-formed when you can name the decision its answer would change.

| Research | What it answers |
|---|---|
| Basis | Whether the defect's cause holds in source, or whether the requested capability already exists in some form. Cheapest place to discover a different problem than the one requested. |
| Premise | The claim about the code each candidate decision rests on. One claim, one agent, answered with the symbol. |
| Commitment | What the repo already decided that touches this — `plans/done/` and `context/lib/`, grepped by concept (ownership, authority, mechanism-vs-policy), not by subsystem. |
| Precedent | A sibling feature with the same shape. Candidate reuse, not proof of equivalent semantics. |
| Doors | What the shape opens or closes later — adjacent drafts, the roadmap. |
| Lifetime | For resource-bound work, which large representations coexist across the lifetime defined in `context/lib/development_guide.md` §1.4. |

Habits that keep hypotheses from becoming facts:

- **A coherent rationale is not evidence.** Open the file before building an argument on what it does, then check the step you took from what you read. Common slips: *this path* → *every path*; *runs there* → *knows what's in scope there*; *handles this type* → *accepts this value*.
- **Cite by symbol.** Line numbers get reconstructed from memory and go stale on the next edit.
- **Warrant work-creating claims as well as work-eliminating ones.** "This requires changing X" invents scope and a one-way door, and passes review because it looks conservative. It needs the same warrant as "no separate test needed."
- **Name the consumer before calling something a gap.** A missing value nothing reads is not a gap. No reader, no defect.
- **Verify falsity before flagging a premise as wrong.** Suspicion is not a finding. The real defect is sometimes adjacent, with a different fix.

Stop when the basis is confirmed and every candidate decision's premise is grounded.

### 3. Find the decisions

Identify what the work must settle: behavior, policy, defaults, ownership, layer placement, compatibility, one-way doors. Name the placement axis before judging it — engine-vs-mod, mechanism-vs-policy, host-vs-client, load-time-vs-runtime, descriptor-vs-code, floor-vs-authored. Non-goals are decisions too; carry a warrant only where a reader would assume the work was owed.

### 4. Ask only owner questions

Usually after step 2 — a grounded question is short and a hypothetical one wastes the owner's turn. Ask earlier only when the requested outcome is too ambiguous to aim source research. Ask about choices the repository cannot answer: product behavior, policy, a modder-facing surface, a one-way door. Recommend a direction with each question. Do not ask what source already settles.

**Zoom out before asking** (owner, 2026-12-13). Before a question reaches the owner, restate three things: what PostRetro is, what an agent-enabled engine asks of this work (agents act without eyes or an editor, on content the author owns), and what this work solves. Answer the question against them. Bring that reasoning and the recommendation it yields; when the reflection reverses an earlier recommendation, say so.

### 5. Define proof

State the observable evidence, split into automated and manual — visual, playtest, audio, network, runtime diagnostics. Name edges, not steady state: start, stop, reverse, zero iterations, two on one tick, a timer across a reset. Pin both sides of every predicate — the case it must refuse and the case it must permit; a guard tested only where it refuses passes while over-tight. Run each row against the Problem: if it could pass with the defect still present, it measures something adjacent.

A manual or measured proof names its hypothesis (`context/lib/development_guide.md` §6.3). For resource-bound work, read `context/lib/testing_guide.md` §Resource bounds. Carry its proof and measurement requirements into the handoff. Capacity work proves itself on a stress fixture at the target scale.

### 6. Choose the route

Route by the cost of a wrong decision after code exists, not by breadth. Work that crosses movement, scripting, content, and networking can still be a direct build when its decisions are settled and cheap to reverse.

| Route | Use when |
|---|---|
| Direct build | Decisions are clear and reversible after code exists; one integrating executor retains the conversation; durable capture can wait for landing |
| Problem brief | A decision must be reviewed before code exists — a modder-facing surface, a wire format, a one-way door — or the record must outlive the session. One integrating executor still owns decomposition, seams, and sequencing. Compact vs resumable is `/draft-brief`'s call |
| No work | Source disproves the premise, existing behavior already delivers the outcome, or an existing plan owns it |

A spike is not a route. Build-to-learn work takes the brief route with the AC shape from `context/lib/experimental_spikes.md`.

Routing is provisional. `/validate-plan` can still return *Not a brief* or *Under-scoped* once an artifact exists; surface that verdict, never act on it unilaterally.

**Brief loop.** `/draft-brief` drafts; it may run in a subagent. The orchestrating session owns what follows. Once `/validate-plan` returns *Direction sound*, run the `/review-brief` loop yourself: review → fix → self-review → re-review, until its stop rule or an owner item. Self-review is part of every edit to a brief or a doc: read it again and fix it until a pass finds nothing. It stands in for no review. Once clean, go on to the next step here without being asked. Promotion waits for the loop and the owner's sign-off, then follows `/draft-brief` §Promoting to `ready/`: it starts by merging `origin/main` and ends by pushing `main`. Planning authorization covers the loop; it edits the draft, not source.

**Direct build loop.** `/build-brief` assumes a promoted brief and lifecycle directories; a direct build has neither, so its loop is stated here. The session is the integrating executor:

1. Recheck the handoff's load-bearing facts if source changed since `Read at`.
2. Keep one owner for shared contracts, integration, and commits.
3. Delegate bounded slices only with the full handoff and routed context; workers do not commit.
4. Run focused tests during implementation; confirm filters matched tests.
5. Run a review-readiness gate: format check, checks for touched crates, and focused tests. Confirm filters matched. Do not run the full workspace suite.
6. Run `/review-panel` → `/fix-review-findings` → focused retest until no new finding appears.
7. Run `/preflight` once as the final gate.
8. Record each proof row's result and any outstanding manual proof in the PR body, under the handoff block. No silent gaps.
9. Land durable decisions in `context/lib/` with the change. A direct build defers the record; it does not skip it. Hold each edit to `context/lib/context_style_guide.md`: edit, self-review the changed text against the guide, and repeat until a review finds no issue. Review it yourself, not with a reviewer agent.

## Handoff

End the session with this block. The route's skill reads it; for a direct build it is the record.

`Next action` is inferred from authorization already given, never assumed. A request to plan or explore ends at the handoff and waits. A request to build, or a "proceed" after the route is stated, continues into it. Planning authorization is not implementation authorization.

```markdown
Problem:
Outcome:
Read at: <short-sha>
Verified facts: (by symbol)
Not verified:
Decisions:
Non-goals:
Proof:
Open owner questions:
Route: direct build | brief | no work
Why this route:
Next action: discuss | draft | build
```

## Closing note

Self-review finds typos and contradictions you remember making. It does not find defects you argued yourself into — the argument still seems sound. Independent lenses that cannot see each other catch those, which is why every route past *no work* still runs review.
