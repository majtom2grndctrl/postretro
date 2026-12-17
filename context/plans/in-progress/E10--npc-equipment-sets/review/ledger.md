# E10 review ledger — cloud session (2026-12-17)

Coordinator's running state for S05–S28 and the seams. Lens reports beside this file are authoritative for evidence; this ledger tracks status, aggregation and fix routing.

## Process notes

- Reviewers: read-only `Explore` agents; depth on Opus, breadth on Sonnet (`.claude/skills/review-panel`). Packets from `build-packets.py`; reports Opus returns are saved verbatim from transcripts by `save-report.py`.
- First passes often skipped required context; every lens with a material gap was sent back to the same agent to close it before counting. Counted lenses have no gap beyond unrouted context their flow does not cross or unchanged code.
- Fixers: edit-only `general-purpose` agents per `.claude/skills/fix-review-findings`; assignments in scratch, rules in a shared preamble. Coordinator runs the single Cargo gate after edits land.

## Slice status

| Slice | Lenses | State |
|---|---|---|
| S05 | tracer (fresh, complete) + breadth (prior) | complete; fixes queued after C lands (same test file) |
| S06 | tracer, verifier, breadth | complete; fixes C + D dispatched; owner Q1 open |
| S07 | tracer (complete), breadth (complete), adversarial (gap closure) | test fix waits for owner Q2 |
| S08 | tracer, breadth | complete; fixes wait for owner Q2 (same test file as S07) |
| S09 | tracer (complete), breadth (complete), verifier + adversarial (gap closure) | fixes after remaining lenses |
| S10 | verifier, breadth | complete; fixes F1–F3 dispatched (brain.rs docs wait for S09) |
| S11 | verifier, tracer, adversarial, breadth | complete; summary written; fixes A + B dispatched |
| S12 | tracer, adversarial, breadth | complete; fixes queued |
| S13 | tracer, adversarial, breadth | complete; fixes queued (AT-01/AT-02 🟡 proof strength) |
| S14 | tracer, breadth | complete; fixes queued; owner Q3 to post |
| S15–S17 | wave 4 running; S16 breadth and S17 breadth saved | S16-HD-01 🔴 fixed by coordinator |
| S18–S28, SEAM1–3 | pending | |

## Findings routed to fixes

- S11-CV-01 🔴 (3×) stale version pins ×4 incl. netcode; S11-AT-03 🟡 refusal test; S11-CT-01 🟢 encoder gate; comment drift → A, B.
- S06-CV-01/CT-01 🔴 (2×) past-event shared one-shot wield holds lower forever (research.md:191 owner ruling) → C. S06 comments/test names → C, D.
- S10-CV-01..04, HD-02..05 (HD-01 withdrawn) → F1–F3. S09-CV-04 = S10-CV-04.
- Queued: S05-CT-01 (pre-AI trigger-bound equip variant + header), CT-02 (intermediate tick asserts, A033), CT-03 (absolute ticks), CT-04 (vacuous assert), stale anchors in proof-map.md/plan.md (L321→448, L361→488, L430→557).
- Queued: S07-CT-01 (test asserts opposite of entity_model.md:422; code conforms), S08-CT-01/HD-02 (escape row indistinguishable from fallback), S08-CT-04 (marked turn hides decide-release clause), S08-CT-05 (unloadable fixture), S08 comments, S07 transitions/availability comments.
- Queued: S09-CT-01 🟡 same-tick corpse→down/living resets weapons and drops switch before death settles (npc_lifecycle.rs:228); S09 comment drift (HD-01..11, CT-CD01..03, CV-02/03/05); S09-CV-01 / AT-04 blank `equipment` KVP warns instead of drawing (2×).

- S16-HD-01 = S16-CT-01 = S16-CV-01 🔴 (3×) build-side Luau mirror (`light_membership.rs`) lacked the `equipment`/`entityReferences` parts and the `defineGear`/`defineEquipment`/`carries`/`wields` exports; the runtime prelude has them, so every Luau data script would index nil at prl-build load. Coordinator verified against source and patched the three lists; gate: `light_membership` tests.
- Gate fix: fixer B's encoder class gate broke the netcode class-gate test's `None` case; test now patches the validated record after encoding; new net test `encoder_drops_npc_equipment_from_a_record_without_entity_class`.
- Fixer C landed (S06-CV-01/CT-01, CV-02/03, HD-03/04): past-event one-shot reads `Unavailable`; 2 wield tests + 2 runtime regressions. Anchor drift: `wield_tests.rs#L163` → L170 in plan.md:113/126, proof-map.md:80/93.

- Queued: S13-AT-01 🟡 (removal test never shows the in-hand rifle firing; AI-side cancel unobserved), S13-AT-02 🟡 (drop mounts equal spawn default; add held-time equip/wield), S13-AT-03..07 nits + comment drift.
- Queued: S15-CT-01 🟡 `refresh_npc_descriptors` (spawner.rs:115) replaces a cached entry without the install-time AI admission, so a reload that strips `behavior` makes a spawner release brainless props; keep the level entry unless the new one materializes an AI enemy, plus a refresh test. S15-CT-02/03 nits (warning repeats per recompose; legacy spawn marks a no-op mount change). S15-HD-01..08 (HD-02 no App-level drain test; HD-06 changelog → landing pass).
- Queued: S16-CT-02 (`defineGear` gets its own empty-args arm in binding_name_sugar.rs:35); S16-CT-03 = S16-CV-05 = S09-CV-01/AT-04 (4×) blank `equipment` KVP; S16-CT comment drift (binding_name_sugar.rs:1 order is inverted 🟡). Drift guard should also derive part keys/order from `DATA_SCRIPT_PART_SOURCES`.
- Queued: S16-CV-02 = S17-AT-01 🟡 (2× as findings; S17-CV open question concurs on the facts; index.md:354 A098 is literal: the wield action rejects a string in both runtimes, so conforming code changes no row) native `resolve_action` (behavior_lowering/mod.rs:275-291) accepts a bare string `wield`, against A098 (reject strings in both runtimes); root cause is TS lowering to a string while Luau keeps the handle. Fix: TS validates without lowering, native requires a handle; update reader tests at tests/equipment.rs:340-353.
- Queued: S16-CV-03 = S16-HD-02/04 (2×) hover docs; S16-CV-04 defineEquipment doc wording; CV-06 MountDescriptor union admits gear shapes load rejects; CV-07 lowered layer loses accessors + "a equipment".
- Gate fix: F3's `equipment_input` dedupe in attack_availability/references.rs dropped the empty-name rejection that `npc_equipment_wield_guard_load_checks_union_and_implicit_attack_weapons` pins (tests.rs:539). Reverted to the explicit strip with a why-comment.
- Queued: S16-HD-02..05 (hover docs lost on `MountDescriptor`/`ActionVerb`, precedence wording, missing equipment typedef docs, `validateWieldReferences` mutates) + comment drift (orphaned doc, spec pointers, `equipment.luau` See line).

- Queued: S20-HD-01 🟡 same-pose wildcard test cannot reach the branch (hold is unavailable first); HD-02 🟡 `Fixture::write` `health` → `store_marker`; HD-03..07 headers/whys/naming.

- Queued: S17-CV-01 🟡 non-numeric override capacity rejects via serde without naming the layer (equipment_lowering.rs:112; index.md:83 requires set + layer); S17-CV-02..04 nits (mount `item` message says weapon only; JS walk key order vs Luau; JS walk includes non-enumerable layer accessors — S17-AT-02 raises this to 🟡 with a type-checking TS set literal that QuickJS rejects and Luau loads (2×)); S17 comment drift ×4. S17-AT-03 = CV-03 key order; AT-04 🟢 pre-existing `index - 1` overflow at lua/behavior.rs:67 (moved code); AT-05 🟢 bare handle in `equipment: [kit]` message.
- Follow-up candidates (outside E10 rows): Luau `action.at = function` reads as omitted (pre-existing twin divergence); override capacity has no ceiling unlike base [0, 1e6] (owner note).

- Queued: S18-HD-01 🟡 vacuous `contains("at")`/`is_err()` asserts in equipment_sdk.rs; HD-02 🟡 primitive_dispatch.rs:43 gate comment + ctx.rs:59 doc; HD-03 🟡 weapon-only mount diagnostics (= S17-CV-02, 3× with AT drift) — reword producers in entities mounts.rs:131/138/179 + both mesh_mounts readers, update five pins; HD-04..09 nits. Landing pass must also rewrite entity_model.md:69 "Weapon mounts" and resource_management.md:514.

- Queued: S19-HD-01 🟡 nonexistent `scripting.md §2 (Hot reload)` pointers in combat/movement/presentation.rs (+ visual_deferral.rs, staged_commit.rs); HD-02 🟡 refresh_plan/equipment.rs reload rules undocumented; HD-03 🟡 reload/spawn item derivation duplicated without cross-reference; HD-04 🟡 combat.rs doc + entity_model.md:112 (landing) omit override clamp; HD-05..10 nits (one unmapped test at refresh_plan.rs:2327). Landing pass: context/lib must state the reload exceptions (never re-equip; add/remove at once; implicit repoint).

- Queued: S19-AT-01 🟡 reload rebuild routes worn override capacity through `literal_or`'s [0, 1e6] range (defense_layers.rs:98), so any reload cuts a >1e6 override that spawn/equip keep (A081); same on the addition fill. Fix: apply overrides after `refreshed` with spawn's unclamped conversion; regressions on unrelated-edit and addition paths. S19-AT comment drift = S19-HD-01/04.

- S19 tracer: approve; CT-01 🟢 missing-target warn on NpcEquipment arm; CD-01/02 = HD-04/HD-01. OQ-2 recorded as owner note (reload that adds equipment and edits a base literal capacity fills that layer).
- Queued: S22-HD-01 🟡 visual_deferral.rs:2 + siblings point at nonexistent `scripting.md (Hot reload)` → `boot_sequence.md §6 (Hot reload)`; HD-02 🟡 "until reload" → "until the next level load"; HD-03 🟡 move guard-read tests into entity_checks.rs; HD-04..07 nits (HD-07 brief path cross-refs: owner housekeeping).

## Owner questions (no Decision/Acceptance change made)

1. S06-CT-03 — knockback inside a `wield` activity keeps clip timing (the engine never leaves the activity on a launch). Decision index.md:36 ("while the NPC stays in that activity") is consistent; A279 ("left … by a flinch, a knockback or a row … swaps when the lower's timer expires") is not. Recommendation: treat a launch like a flinch for clip ownership.
2. S07-OD-01 — when an unavailable activity is left on a decide, do engine row gates (hold releaseAfter, release afterMoment) still apply? Code lifts them; no text settles it.
4. S19-AT + S19-CT OQ-1 (2×) — a reload that adds/removes `equipment` re-equips a settled corpse (`plan_equipment` has no settled check), while the Decision says it "equips each live instance" and "a corpse keeps its carried weapons … and worn gear"; runtime `equip` skips settled subjects. Does a corpse count as a live instance for the reload exceptions? (Related note: a reload-forced exit from a corpse refreshes weapons.)
3. Pending S09 lens follow-ups: S09-AT-01 (wield→equip burst cancel vs A-row index.md:278), S09-AT-02 (corpse entered outside a tick is unsettled at next tick's drain).

## Landing doc pass (build-brief land step)

- entity_model.md:71, 106, 114, 175, 426 and index.md:104 cite `ready/E10--…` / "decided, not yet built".
- networking.md:375, :1456 "decided, not yet built"; add wire 48 / snapshot 30 Version-gates paragraph.
- scripting.md:821, 844 describe equipment as unbuilt.
- docs/changelog.md `## Unreleased` lacks an equipment entry.
