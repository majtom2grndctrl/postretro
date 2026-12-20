# S06 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none). Second pass: every reading gap from the first pass closed; findings re-verified against live text.

## Verdict
approve_after_fixes. The three new files are clean: the doc comments in `wield.rs` match the live callers (`npc_equipment.rs::apply_switches`, `weapon_controller/lifecycle.rs::begin_tick`, `switching.rs::settle_switch`, registry `finish_npc_equipment_lower`) and the brief's Decisions (swap at the owning activity's event, timer fallback, explicit-`at` warns once, default `swap` silent, down/held fall back to timer). No dead code, TODO, hot-path waste or misleading in-scope comment. The warning pass runs once per entity (`entry.clips_checked`), so its per-variant `format!` is not hot. Findings are one adjacent drift (the shared warning function's docs omit the wield pass it now runs), one ephemeral plan ID in a test header, and two missing-"why" nits.

## Code findings
### 🟢 Nits
S06-HD-03 — crates/ai/src/clip_clock/wield_tests.rs:99,108 — live text: `for (change_rate, expected) in [(false, 24), (true, 16)]` and `scene.set_rate(enemy, if change_rate && tick > 12 { 1.5 } else { 0.5 })`. The expected reach ticks 24/16 and the switch tick 12 are unexplained constants; the arithmetic (swap at 0.2 s, rate 0.5 then 1.5, DT = 1/60) cannot be read off. Same file :184 passes owner depth `1` expecting `Unavailable` with no note that depth 1 holds no Wield activity. Fix: one comment with the arithmetic and one on depth 1.

S06-HD-04 — crates/ai/src/clip_clock/wield.rs:90-94 — live text: `let clip = clips.get_by_name(&mesh.model).and_then(|model| model.state_clip(declared.clip_index, &declared.clip));` then `None if variant != TravelVariant::Base => continue,`. This duplicates the attack warner's loop (`clip_clock.rs` ~740-757) but drops its two "why" comments ("Read by index or by name, so a runtime spawn bound before its indices fill is checked as it will draw" and "A variant whose clip does not resolve is never drawn: the base clip plays in its place"). A reader of `wield.rs` alone cannot tell why an unresolved variant is skipped silently. Class/mesh/state lookup (wield.rs:74-81) is also a verbatim copy of clip_clock.rs ~727-734. Fix: restore the two comments; optionally share the lookup.

## Comment drift
🟡 S06-HD-01 — crates/ai/src/clip_clock.rs:707-714 (adjacent, baseline-changed) — live text: "Warn once per entity class and drawn state for every clip-timed attack its clip cannot time: the clip did not resolve, or lacks the event. Checks each activity whose own action fires `at` an event … The attack then fires as without `at`." Line 723 now begins the body with `wield::warn_unclipped_wields(graph, registry, clips, entity, warned);`, so the function also warns for explicit `wield` events (text "wield event `x` cannot time the swap; the switch uses its lower timer"). The doc says the function is attack-only. Same gap: crates/ai/src/brain_programs.rs:185 "Check each newly bound entity's clip-timed attacks once its clips bind, warning for a clip that cannot time one", and the clip_clock.rs header (lines 1-5: "...the clip-timed attack's once-per-entry moment, `brain.animationDone`, and a stance release's exit"), which names no wield read although `pub(crate) use wield::{WieldEvent, wield_event}` is now a clip-clock export. Not yet wrong code, but an agent routed by those docs will not find the wield warning or read. Fix: add "and each explicit `wield` event ([`wield::warn_unclipped_wields`])" to both docs; add the wield read to the header. Kept.

🟢 S06-HD-02 — crates/ai/src/clip_clock/queue_stage_timing_tests.rs:1 — live text: "// E-34: effects are applied either before the full tick's AI stage or in its after-AI callback." `E-34` is a research.md ordering-pin ID (research.md:125, index.md:284,286), a plan-folder identifier that moves to `done/`; it is the only such ID in any `crates/**/*.rs` file (grep `E-[0-9]`). Fix: state the behavior ("a lower ending on the death tick swaps before the sweep cancels") or cite `entity_model.md` §7c. Kept.

Verified fine (live text read): wield.rs:22-26 (retained source cleared on exit/re-entry/retarget/down-held/flinch; swap clears via `finish_npc_equipment_lower`: `switch.source = None`); wield.rs:47-48 (held/down cleared in `begin_tick` before the read); wield.rs:59-61 (default swap silent, explicit-only collection); headers on all three files; test headers; queue_stage assertion messages (":94 swap reads the body at the AI stage", ":106", ":173", ":199") match research E-34/E-35 and brief rows A036/A038; wield test 5 expects exactly two warnings (`draw`, `draw_left`, class `brute` from fixture `CLASS`).

## Cross-scope observations (not S06 findings; for the coordinator)
- entity_model.md:426 (§7c Equipment and switching, cited by wield.rs's header) still reads "Decided, not yet built (`ready/E10--npc-equipment-sets/`)", and lines 71, 175 and index.md:104 carry the same status. Verified live: `context/plans/ready/` no longer holds E10 (it is `in-progress/`), so the path is dead, and context_style_guide.md:203 says the durable library never links to plans. plan.md:225 defers durable-context updates to the owner's "land the plane", and brief index.md:116-122 lists them as "Docs amended at promotion". Withdrawn as a finding for this slice: it is an open landing item, not drift introduced by S06 code. Flag it so the landing step also removes the dead plan path.
- docs/changelog.md `## Unreleased` has no line for equipment sets, gear, `wield`, `npcs().equip/wield` or the wire/snapshot version bump (grep for equip/wield/gear/holster returns nothing), though the checklist asks for one when a game developer would notice. Whole-feature item, not in S06's lines; belongs to the landing step.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/clip_clock/queue_stage_timing_tests.rs | +211/-0 | +0/-0 | 1-211 (all) |
| crates/ai/src/clip_clock/wield.rs | +129/-0 | +0/-0 | 1-129 (all) |
| crates/ai/src/clip_clock/wield_tests.rs | +252/-0 | +0/-0 | 1-252 (all) |

Required context read completely this pass: context/lib/index.md 1-216; testing_guide.md 1-272; context_style_guide.md 1-214; development_guide.md 1-454 (two chunks, 1-230 and 230-454); entity_model.md §7c 321-436 (lines 321-376, 377-425, and 426-431 earlier; line 426 paragraph rest and 432-436 seen in the earlier grep window); brief index.md 1-425; research.md 1-265; plan.md 1-625 (1-210, 210-420, 418-625); proof-map.md 1-168.
Fixtures read outside scope: npc_equipment_runtime_tests.rs 1-185 and 515-560 (`switch_graph`, `switch_scene`, `hand`, `phase`, `tick_run`, `life_states`); queue_resource_tests.rs 1-195 (`full_tick`, `full_tick_with_after_ai_effect`, `command`, `queued_scene`); clip_timed_test_fixtures.rs 1-100 and 305-470 (`ClipSpec`, `one_shot`, `looping`, `unresolved`, `Scene::spawn/brain/switch/set_rate`, `loop_pass_ticks`); clip_timed_tests.rs 1-70; lib.rs 56-70 (global allocator).
Producers/consumers read: npc_equipment.rs 1-150; weapon_controller/lifecycle.rs 170-235; weapon_controller/switching.rs 100-230; entities registry/npc_equipment/switching.rs 95-160; clip_clock.rs 1-60, 546-575, 640-775; brain_programs.rs 175-225; lib.rs 625-650.

## Reading gaps
None for the named scope and required context. Out-of-scope code read only in the windows listed above (the rest of those files, and entity_model.md §7c lines 432-436 and the other sections, were not read in full because the scope does not cross them). No tests were run, so no runtime evidence is claimed for any assertion.

## What's done well
- `wield_event` is read-only and its doc states the retention and once-only latch contract in one place, matching the caller.
- Tests assert no allocation and no clock mutation on the read, and cover explicit and default swaps in one loop.
- The warn-once test proves per class/state/event dedupe across entities and silence for the default swap.

## Self-check
Every finding quotes live on-disk text read in this session. Findings re-verified: HD-01 kept (🟡), HD-02 kept (🟢), HD-03 kept (🟢), HD-04 added after re-reading the attack warner against wield.rs, the first-pass §7c open question converted to a cross-scope landing observation with the dead path verified. Full breadth checklist re-run: completeness (changelog gap noted as cross-scope; no TODOs in scope), correctness (frame order and renderer boundary untouched, no unsafe, no unwrap outside tests), architecture (no scope creep; wield pass correctly split from the attack path), tests (names follow `<subject>_<verb>_<expected>`; no float equality arithmetic; the one `ClipClock` equality compares an untouched clone), code quality (log tag `[AI]` present; headers fit §5.2). No tests, Cargo or builds were executed.
