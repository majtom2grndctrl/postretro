---
name: create-skill
description: >
  Creates a workspace skill in .agents/skills/ for Antigravity and Codex,
  checking parity with .claude/skills/. Guides the user through designing the
  skill's purpose, trigger conditions, structure, and content. Use when the
  user wants to add a new slash command or automated workflow.
disable-model-invocation: true
argument-hint: "[skill-name]"
---

# Create Skill

## Model guidance

Read [project model guidance](../model-guidance.md) for tier selection and dispatch rules. Use `standard` tier for workflow design; `mechanical` for prescribed wording edits. Reference `../model-guidance.md` in new skills that dispatch workers; name role tiers (`mechanical`, `standard`, `deep`, `frontier`) rather than vendor model strings.

Design a workspace skill in `.agents/skills/<name>/SKILL.md`, shared by Antigravity and Codex. Check whether `.claude/skills/<name>/SKILL.md` should gain or update a twin so the two skill trees stay in parity.

## Existing skills

List `.agents/skills/` and `.claude/skills/` to inspect existing skills and naming.

## Process

### 1. Gather requirements

If name and description are clear, proceed. Otherwise ask focused questions — don't interrogate:

- **Purpose:** What problem does it solve?
- **Trigger:** User-invoked (`disable-model-invocation: true`) or model-discoverable?
- **Scope:** Single-step task or multi-step workflow?
- **Side effects:** Modifies files, runs commands, pushes to git, calls external services?
- **Isolation:** Main conversation or delegated subagent?
- **Parity:** Does `.claude/skills/<name>/SKILL.md` need a matching skill or update?

### 2. Design the skill

Decide on:

**Frontmatter fields:**
- `name` — lowercase, hyphens, max 64 chars
- `description` — third-person voice. Two parts: WHAT it does + WHEN to use it. Front-load the key use case (truncated at 250 chars in listings). Include specific trigger keywords from real workflows. No vendor-specific model names in `.agents/skills/` descriptions.
- `disable-model-invocation` — `true` when the user must explicitly invoke `/<name>` rather than letting the agent auto-load it
- `argument-hint` — autocomplete hint such as `[file-path]` or `[brief-name]`

**Content principles:**
- Follow `context/lib/context_style_guide.md`: direct, brief, active voice, tables over prose.
- Keep `SKILL.md` under 500 lines. Move bulky reference material to separate files inside the skill directory.
- Use concrete examples over abstract rules.
- Include only context the agent does not already have.
- State live inspection steps in plain prose or commands (`List context/plans/drafts/...`, `Run git diff --stat HEAD`) rather than Claude-only `` !`command` `` preprocessor directives, which neither Antigravity nor Codex expands.
- Default to atomic (one skill, one job). Orchestrate only when the workflow requires coordination.

### 3. Write and self-review

Create `.agents/skills/<name>/SKILL.md` (and `.claude/skills/<name>/SKILL.md` when parity applies). Run the `context/lib/context_style_guide.md` loop: edit, self-review against the guide, and repeat until a pass finds no issue.

### 4. Verify

Confirm:
- [ ] Description is specific, third-person, includes trigger keywords, and avoids vendor-locked model strings
- [ ] Frontmatter fields match the skill's needs
- [ ] Content is under 500 lines and clean against `context/lib/context_style_guide.md`
- [ ] Manual-only side-effect skills set `disable-model-invocation: true`
- [ ] Worker dispatch uses role tiers from `../model-guidance.md`
- [ ] `.claude/skills/` parity checked
