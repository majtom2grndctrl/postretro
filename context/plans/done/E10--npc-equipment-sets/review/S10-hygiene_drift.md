# S10 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none).

## Verdict
approve_after_fixes. The code is clean: no dead code, no unsafe, no TODOs, and every touched `ActionVerb` match handles `Wield` explicitly. The behavior I traced matches the brief's Decisions. Two comment-integrity items remain worth fixing (one 🟡, one 🟢 pair), and the earlier S10-HD-01 is withdrawn after re-reading the brief.

## Code findings
None.

## Comment drift
### 🟡 Should fix
S10-HD-03 — crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs:1-3 — live text: `//! Load-time checks for `action.at`, an attack fired at a clip event, and the` / `//! turn mark it implies.` / `//! See: context/lib/entity_model.md §7c (Clip-timed attacks).` — The module now also owns `validate_action` (clip_timed_actions.rs:81-110), the one admissibility check for every activity or selector-row action: attack-name resolution, a non-empty `wield` name, and the `at` check. It moved here from recursive.rs, and `reject_row_at` (:33) now also rejects `wield` outright. Per development_guide §5.2 the header states what the file owns, so it is now narrower than the file. Fix: widen the first line to action admissibility (own-action `at`, the implied turn mark, `wield`). Add §7c (Equipment and switching) to the See line, since that section defines why a selector row cannot start a switch. Add a one-line "why" above `validate_action`: a `wield` is not checked against `attacks` because weapon identity resolves in the mod-wide equipment pass, which sees the sets, not in this per-graph check.

### 🟢 Nits
S10-HD-02 — crates/foundation/src/data_descriptors/types/behavior/recursive.rs:87-88 — live text: `/// Lowering-only stance rest exits, excluding generated breakOn rows.` — Re-verified against §7c Stances and attacks, which uses "lowering-only" for fields authors never write but the runtime reads (`pose`, `queue`, `atDefault`, `passes`). So the term fits and this is NOT wrong. It is incomplete: `rest_exits` is a runtime-read field, consumed by the stuck-rest check at crates/scripting-core/src/runtime/attack_availability.rs:207 (`for (rest, targets) in &envelope.rest_exits`). An agent could treat it as dead scaffolding. Downgraded from 🟡. Fix: add "read by the attack-availability stuck-rest check".

S10-HD-04 — crates/foundation/src/data_descriptors/types/behavior/attack_turn_marks.rs:132-134 — live text: `let ActionVerb::Attack { name: fired, .. } = action else { return Ok(()); };` — A silent early return with no "why". Fix: add "a wield fires no attack, so it cannot disagree with a mark".

S10-HD-05 — crates/foundation/src/data_descriptors/types/behavior.rs:141-142 — live text: `/// The authored object shape of [`ActionVerb`]. The enum keeps one variant` / `/// per verb, while authors write the attack's fields side by side.` — The raw shape now carries two verbs' keys (`attack`, `wield`, `at`, `atDefault`). Fix: "authors write a verb's fields side by side; exactly one of `attack` or `wield` names it".

### Withdrawn
S10-HD-01 (was 🟡) — behavior.rs:102 `/// Switch to a carried weapon; absent `at` uses the default swap event.` WITHDRAWN. The brief's Decisions say the hand swaps "at the `swap` event, or the event `at` names, of the clip of the `wield` activity" (index.md "Switching is explicit"). They also say "a default `swap` the clip lacks stays silent". `swap` is the named default event, so the comment is accurate. The wording in crates/ai/src/clip_clock/wield.rs:58-60 ("silent swap default") agrees with it.

## Coverage
All changed lines of every path were read through the baseline diff (`git diff cfbcaad14..26a1227f.. -- <paths>`). Wider ranges are listed below. No overlay exists.

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| types/behavior.rs (543 lines) | +79/−25 | 0 | full diff; 1-12, 76-225 |
| behavior/attack_turn_marks.rs (290) | +3/−1 | 0 | full diff; 110-150 |
| behavior/clip_timed_actions.rs (434) | +109/−4 | 0 | full diff; 1-80, 110-370 (impl and tests) |
| behavior/recursive.rs (2695) | +11/−26 | 0 | full diff; 76-92, 340-360, 455-525 |
| behavior_lints.rs | +1/−0 | 0 | full diff (one test-literal field) |
| combat.rs | +2/−0 | 0 | full diff (mod and re-export) |
| combat/projectile_attack.rs (122) | +122/−0 | 0 | complete file; also `default_mode_index` and `mode_index` in combat.rs:545-565, to confirm that a `None` index means "no modes" |
| foundation/src/lib.rs | +3/−2 | 0 | full diff (re-exports) |

Required context read in full:
- context/lib/index.md 1-216
- development_guide.md 1-454 (§5 in full)
- testing_guide.md 1-272
- context_style_guide.md 1-214
- entity_model.md §1 (9-18), §2 (21-118, including Weapon mounts and Equipment sets), §4 (159-184), §7c (321-433, in full)
- scripting.md §2 (33-135), §11 (690-763), §12 (765-864)
- brief index.md 1-425
- research.md 1-265
- plan.md 1-625
- proof-map.md 1-168

Targeted passages read (not whole sections, because the S10 scope never touches them):
- scripting.md line 844
- resource_management.md §7 Sockets, line 514
- networking.md lines 375 and 1456

Producers and consumers read outside scope:
- crates/foundation/src/brain.rs 160-330. `WIELDS_INPUT_PREFIX` is defined at :177 and used at :276 and :308.
- crates/scripting-core/src/runtime/attack_availability/references.rs 40-75. It strips `CARRIES_INPUT_PREFIX` and `WIELDS_INPUT_PREFIX` to check against listed weapons.
- crates/scripting-core/src/runtime/attack_availability.rs 195-225
- crates/scripting-core/src/data_descriptors/behavior_lowering/expand.rs 125-160
- crates/ai/src/clip_clock/wield.rs 1-80
- `resolve_projectile_attack_mode` consumers by grep: ai brain_programs/projectile_attacks.rs:98, scripting-core attack_availability.rs:34, equipment_checks.rs:96

## Reading gaps
- networking.md and resource_management.md were read only at the passages named above. Nothing in the S10 scope (descriptor types, no wire or socket code) crosses their other sections.
- Test bodies in clip_timed_actions.rs 370-434 were read from the diff, not run.
- Nothing else is unread.

## What's done well
- `action_name` and `action_marker` reject a supplied null, so `{"wield":..,"attack":null}` cannot slip past the exactly-one rule. The comment explains this, and a test pins it.
- `projectile_attack.rs` gives one resolver to both load validation and AI binding. Its doc explains that a `None` index means "no modes", which holds because `default_mode_index` falls to 0 whenever modes exist.
- Wield is handled explicitly in every touched `ActionVerb` match, with no wildcard arms. Position-goal and selector-row rejection are both tested.
- The selector-row error text ("a selector row cannot start a switch") matches the brief's wording.

## Self-check
Every finding quotes live on-disk text I read this session. I verified HD-01 against the brief and withdrew it. I re-graded HD-02 against the §7c term of art. I added HD-05 on re-read. I ran no tests or builds, so there is no runtime evidence. The only file I wrote is this report.
