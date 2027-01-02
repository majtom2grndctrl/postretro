# Project model and dispatch guidance

Read when choosing a model tier, subagent shape, or command gate in `.agents/skills/`. Both Antigravity and OpenAI Codex load `.agents/skills/`, so skills name role tiers rather than vendor model strings.

Follow `context/lib/development_guide.md` §Build and run (*Windows shells*) when running on Windows.

## Role tiers

Keep the lightest tier that meets acceptance and review quality. User model or effort choices take precedence; skill defaults do not switch the active session's model or authorize extra workers.

| Tier | Work | Antigravity (`invoke_subagent`) | Codex (`spawn_agent`) |
|---|---|---|---|
| `mechanical` | Exact source lookup, prescribed mechanical edit, single-file repair with no contract change, mechanical-only hygiene scan, test execution and reporting | `Model: "flash"` (`"flash_lite"` for trivial lookups), or `"inherit"` when the user asked to keep one model | `gpt-6-luna` at `low` (lookups, test runner) or `medium` (edits, mechanical hygiene) |
| `standard` | Bounded implementation inside a settled contract, skill design, build coordination, breadth hygiene + drift review on logic diffs | `Model: "inherit"` | `gpt-6.1-sol` at `medium` |
| `deep` | Brief drafting, direction/brief/code review, cross-file repairs, GPU/layout/persistence contracts, producer/consumer seams, depth review lenses | `Model: "inherit"` (or `"pro"` if coordinating from a lighter session model) | `gpt-6.1-sol` at `high`; `xhigh` for GPU/layout/persistence contracts, cross-crate seams, and depth review lenses |
| `frontier` | Unresolved architecture, conflicting evidence, subtle lifecycle invariants, failed focused retry | `Model: "pro"` (or `"inherit"` when already on a frontier session model) | `gpt-6-astra` at `high` or `xhigh` |

Use `mechanical` only when the brief supplies behavior and scope. Source lookup reports facts, never decides contracts. A small diff still uses `standard`, `deep`, or `frontier` when a contract is at stake. Escalate when a worker uncovers ambiguity or downstream consumers; higher effort on a small model does not replace a stronger model's judgment.

## Harness dispatch rules

### Antigravity

- **Model parameter.** Default to `Model: "inherit"` unless downsizing a `mechanical` worker to `"flash"` / `"flash_lite"` or escalating from a lighter session model to `"pro"`. Never pass model display names unless the user asked for one, and never pass OpenAI or Claude model strings.
- **Read-only reviewers and scouts.** Dispatch with `TypeName: "research"`. It runs in a read-only sandbox with no write tools and no `invoke_subagent` tool, preventing recursive reviewer fan-out by construction.
- **Writing workers (depth-2 cap).** Define a session worker via `define_subagent` with `EnableWriteTools: true` and `EnableSubagentTools: false` so workers cannot spawn nested writers, or invoke `TypeName: "self"` with an explicit rule not to call `invoke_subagent`.
- **Workspace isolation.** Sequential tracks and edit-only fixers use `Workspace: "inherit"`. Concurrent build tracks use git worktrees cut from the feature branch (`development_guide.md` §Worktree builds) or `Workspace: "branch"` / `"share"`. Integrate edits before calling `manage_subagents` with `kill`, which deletes branched and shared workspaces.
- **Long Cargo commands.** `run_command` caps synchronous wait (`WaitMsBeforeAsync`) at `10000` ms and auto-backgrounds longer builds and test runs. Set `WaitMsBeforeAsync: 10000` and `NotificationTimeoutSeconds`, then end the turn without polling so reactive wakeup resumes on completion. A gate subagent reports back to the coordinator only after every command finishes — never hand off a still-running background task.

### Codex

- **Availability and fallbacks.** Check the live model and effort list before dispatch. Prefer `gpt-6.1-sol` over `gpt-6-sol`, then `gpt-5.6-sol`, at the same supported effort. If `gpt-6-luna` is unavailable, use Sol at `low` or `medium`. If `gpt-6-astra` is unavailable, use Sol at `xhigh` and report the substitution for consequential work. Never downgrade a contract task to Luna. Reserve `max` for a named hard question; never default a panel to `max` or `ultra`.
- **Context and overrides.** Explicit model/effort overrides require a fresh or limited-history worker (`fork_turns: "none"` or a positive turn count) with a self-contained brief. Full-history workers inherit parent model and effort.
- **Read-only reviewers and scouts.** Dispatch with a read-only worker type that lacks agent-spawning tools so reviewers cannot recursively fan out.
- **Writing workers and gates.** Keep writes at depth 2. Run Cargo gate commands synchronously in the foreground with a generous timeout; never return a backgrounded build or test to the coordinator.
