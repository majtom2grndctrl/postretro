# Persistent firing modes — grounding

Read at `ecc6adc` (main), after weapon activations, activation start-lane/cadence, and switch-lane work landed. Re-read at 822965ec9 and 56d149ae: those sections list what changed; rows below are corrected where they differ. Mode selection in `index.md` is proposed work.

## Existing seams

| Seam | Read source and observed contract |
|---|---|
| Authoring | `crates/foundation/src/data_descriptors/types/combat.rs`: `WeaponDescriptor` has required `primary` and optional `secondary`. `types/activation.rs`: `WeaponActivationDescriptor` carries trigger (`press`/`hold`), recovery, steps (shot/wait), optional charge, sounds, and `emits` cue aliases. `ShotScaleDescriptor` axes: damage, range, projectile speed/radius/size, knockback speed, resource cost. An unused `FireMode { Semi, Auto }` enum in `combat.rs` survives only in `#[cfg(test)]` helpers; it is not a descriptor field. |
| Expression scope | `crates/foundation/src/weapon_activation/compiled.rs`: `ActivationScope` resolves only the readonly `charge` input; no state-store reads or writes. Expressions produce scale axes only; they cannot pick steps, trigger, or lane. No authorable selector exists today short of placing two fixed actions on primary and secondary. |
| Program bounds | `crates/foundation/src/weapon_activation.rs`: `MAX_ACTIVATION_STEPS`, `MAX_ACTIVATION_SHOTS`, `MAX_ACTIVATION_WAIT_TICKS`. `compiled.rs`: `MAX_ACTIVATION_IR_DEPTH`, `MAX_ACTIVATION_IR_NODES`. These apply per program, so per mode. |
| Instance | `crates/entities/src/components/weapon.rs`: `WeaponComponent` owns shared resource/recovery, primary/secondary descriptors, serde-skipped `WeaponActivationPrograms`, and press latches. `cancel_activation` resets only the cursor. `refresh_from_descriptor` cancels before installing replacement programs. No selected-mode state exists. |
| Restore | `crates/entities/src/registry.rs`: `Component for WeaponComponent::into_value` and `EntityRegistry::set_component_value` call `ensure_activation_programs`, which installs only when caches are absent. It does not refresh installed caches. `WeaponActivationPrograms` compares equal unconditionally. |
| Execution | `crates/foundation/src/weapon_activation.rs`: `ActivationCursor` stores token (start tick + lane), step, ordinal, phase, due tick, charge. It holds no program or action identity. `crates/sim/src/weapon/execution.rs`: `advance_weapon_activation_with_shell_preemption` re-resolves `action_program` and `action_descriptor` from the cursor's lane every tick. Swapping primary's program mid-execution would retarget the live cursor; the proposed capture must fix that seam. |
| Reload priority | `crates/sim/src/sim/weapon_stage/machine.rs`: `tick_weapon_machine_phases` consumes fresh reload and cancels activation before the fire path. `tick_weapon_machine` hardcodes secondary unpressed; only `tick_weapon_machine_activation` passes real secondary input. |
| Prediction | `crates/sim/src/weapon/activation_prediction.rs`: `advance_predicted_weapon_tick` runs the shared execution path forward with fresh reload cancellation. Client weapon prediction has no rewind or replay; host outcomes correct recovery only. `WeaponActivationCheckpoint::capture`/`restore` (`execution.rs`) is used only by `crates/ai/src/weapon_controller.rs` to roll back a failed effect materialization. |
| Input | `crates/postretro/src/input/activation.rs`: `ActivationInputCapture` latches render-rate edges, favors secondary on simultaneous fresh starts, correlates release/cancel to the active token, and turns `suspend` into a pending cancel. |
| Relevance | `context/lib/input.md` §2: alt-fire is relevant only from a secondary activation, derived by exhaustive match. A selector-role secondary is not an activation; relevance must count it or alt-fire is unbound. |
| Edge intake | `crates/netcode/src/activation_edges.rs`: `ActivationEdges` retains starts (`observe_start`, `due_start`, `LaneRefusal`) and release/cancel edges under `MAX_RETAINED_ACTIVATION_EDGES` and `RETENTION_TICKS`. Built around execution tokens and cadence (`command_queue/activation_cadence.rs`). |
| Press lane | `context/lib/networking.md` §Host input command queue: reload, use and drop ride in-band rising-edge lanes observed before stale-drop and trim, delivered once, in client-tick order with activation starts (`PressEdges`, `PressGate` in `crates/netcode/`). §Switches keep the client's order records the Control lane's gap: a switch arriving after input stamped later cannot reorder it. |
| Switch lane | Re-read at 822965ec9. `ClientSwitchDeclaration { declaration_id, slot, client_tick, kind }` (`crates/net/src/wire.rs`) rides reliable-ordered Input since PRLC / `WIRE_VERSION` 33, answered by `SwitchAccepted` / `SwitchRefused` on Input. Host intake `host_retain_switch_declaration` (`host_switch.rs`), retention `SwitchLane` (`command_queue/switch_lane.rs`, 64 retained, 120-tick lead). `switch_gate` joins `order_gate` and start delivery (`activation_admission.rs`), so starts and presses stamped at or after a retained switch wait for it; only overflow or the forced wait release escapes. Client rollback chain: `PendingSwitchDeclaration`, `resolve_switch_outcome` (`client_switch.rs`). The Control-lane gap the first draft cited no longer exists. |
| Correction | `crates/postretro/src/client_weapon/reconcile.rs`: `ActivationRecords` binds local weapon identity to host identity on initiation acceptance, ignores mismatched host IDs, retains per-token shots, and limits recovery correction to the latest request per local instance. |
| Host tuning | `crates/combat-model/src/carried_loadout.rs`: `WieldableTuningPayload` carries host primary/secondary programs; `TuningPayload::new` strips owner-local sounds. Payload carries no active slot or magazine. `TUNING_PAYLOAD_EPOCH` versions it. |
| Owner state | `crates/netcode/src/state_slots.rs`: magazine, heat, cell, reload, cooldown reach the owner as owner-private snapshot slots keyed by host wieldable (`WeaponSlotProjection`), repaired by baseline refresh. No reliable per-weapon state acknowledgement exists. Admission sends no authoritative active slot; the client defaults to the first occupied slot. |
| Drop | `crates/sim/src/sim/touch.rs`: `drop_wieldables` moves the same entity after a successful physical drop, cancels activation, clears latches and reload feedback, retains resources/recovery. `acquire_wieldable` reuses that entity id. On a connected client, `materialize_net_local_wieldable_inventory_from_tuning` (`crates/sim/src/scripting/builtins/net_descriptor.rs`) spawns a fresh local instance when a slot's canonical name changes, so per-instance state reaches the client only through tuning or owner-private slots. |
| Level carry | `CarriedState` carries health, reserve, canonical weapon names, magazines, active slot. `crates/sim/src/scripting/builtins/wieldable_inventory.rs` spawns fresh instances and restores magazines. `crates/netcode/src/seat.rs` `carried_fields` destructures `CarriedState` exhaustively, so a new field fails to compile until the ledger handles it. `entity_model.md` §Weapon resources states the loadout keeps magazines only. |
| Lifecycle | Death: `sweep_deaths` → `cancel_owned_weapon_activations` cancels every owned wieldable. Disconnect: `on_slot_closed_with_fallback` despawns inventory wieldables after `harvest_pawn`. Hot reload: `plan_weapon_replace` (`crates/scripting-core/src/refresh_plan.rs`) calls `refresh_from_descriptor`; host tuning (`apply_net_wieldable_tuning`) and the AI controller also call it. |
| HUD facts | `crates/sim/src/scripting_systems/ui_proxy.rs`: `publish_local_weapon_state` writes local `player.weapon.*`, spread, charge, and resource facts on every role (`ReplicationScope::None`). Resource and reload facts are owner-private replicated on a connected client. |
| Sounds | `crates/postretro/src/sound_events/descriptors.rs`: `weapon_emission_sound` resolves frozen shot sounds, then action sounds, then the canonical-name table. Emitter is the pawn (`entity_emitter`), not the weapon. Observer cues ride reliable Input-channel `WeaponCuesMessage`; `WeaponCueKind` is `{ Activate, Impact }` only. No non-shot weapon cue reaches observers today, so a selection cue plays for the owner only. |
| Condition algebra | `crates/foundation/src/ir/mod.rs`: `IrType` and `IrValue` are number and bool only; `ir/scope.rs` gives String/Enum slots no IR projection, by design (`plans/done/M14--behavior-ir-substrate`, `plans/done/E18--ir-valued-reactions`). SDK `read()` overloads accept number and boolean refs only. HUD branches on enum/string slots through UI-only `stateEquals` (`sdk/lib/ui/state.ts`; `content/dev/scripts/hud.ts` on `player.weaponResource`). |
| AI | Enemies drive primary only (`crates/ai/src/weapon_controller.rs`). No rule picks a mode for an AI-wielded modal weapon. Read again at `bb7323fc5`: §Enemy weapons. |
| Versions | `WIRE_VERSION` (`crates/net/src/handshake.rs`), `SNAPSHOT_VERSION` (`crates/net/src/wire.rs`), `TUNING_PAYLOAD_EPOCH`, `StateSchema::fingerprint`. History: `networking.md` §Version gates. |

## Enemy weapons

Read at `bb7323fc5`, after the owner widened the brief to enemy weapons (2026-11-23).

| Seam | Read source and observed contract |
|---|---|
| Controller | `crates/ai/src/weapon_controller.rs`: `AiWeaponControllers` holds `ActorWeapons` per enemy, its `weapons` keyed by canonical weapon name, each a full `WeaponComponent` (resource, recovery, activation cursor) plus the initiating `attack_name`. `sync` derives the set from resolved attacks and rebuilds only when the graph `Arc` or `descriptor_generation` changes. |
| Start | `advance_actor` takes a `WeaponAttackRequest { canonical_weapon, attack_name }`, no mode. It starts only when the weapon has no cursor, sets `input.initiation` on `ActivationLane::Primary`, and hard-codes secondary unpressed. A request for another weapon cancels the active one's execution. A refused start fires nothing and clears `attack_name`. Shots launch with `range: shot.activation.values.range`, the base scaled by the step's `range` scale. |
| Resolution | `crates/ai/src/brain_programs.rs`: `resolve_projectile_attacks` maps each graph attack naming a weapon to a `ResolvedProjectileAttack`, sharing one `Arc<WeaponDescriptor>` per weapon across attacks. Hitscan or missing weapons disable the attack with a warn-once. `ResolvedProjectileAttack::range` returns the weapon's `range`; `cooldown_ms` returns `primary.recovery_ms`. |
| Gate and cooldown | `crates/ai/src/compute.rs`: the fire proposal rejects a weapon attack when the target is past `range()`, and records `cooldown_ms()` as the attack's cooldown; a whiffed release reads the same value. Attack cooldown is per attack name, not per weapon. |
| Authoring | `AttackParams.weapon: Option<String>` (`crates/foundation/src/data_descriptors/types/behavior.rs`). `validate_attacks` (`types/behavior/recursive.rs`) rejects `damage`, `maxRange`, `queueRange`, `cooldownMs` and `damageType` on a weapon attack. The SDK passes attacks through (`sdk/lib/data_script/attacks.ts`, `.luau`). |
| Content | `content/dev/scripts/enemy-rifle.ts`: `enemy_rifle_burst` (6 damage, 12 m, `press`, three shots 120 ms apart, 1000 ms recovery) and `enemy_rifle_long` (10 damage, 20 m, `hold`, one shot, 750 ms recovery) share sounds, projectile and credit source. `enemy_rifle` (10 damage, 12 m) is the traps' single shot. `content/dev/scripts/limitator.ts`: `shoot` and `spray` name `enemy_rifle_burst`, `longshot` names `enemy_rifle_long`. `rifle-squads.ts` spreads the limitator. Other call sites: `content/dev/start-script.ts`, `crates/ai/src/clip_timed_shipped_tests.rs`, `crates/scripting-core/src/staged_manifest/surface_example_tests.rs`. |

Consequences for a modal enemy rifle:
- The burst and the long shot differ in damage, range, trigger, steps and recovery. Steps, trigger and recovery are per-action today; damage and the flight range ride shot scales. Only the reach gate needs a per-mode number.
- One weapon means one recovery for all three attacks. Today `longshot`'s rifle recovers separately from the bursts'.

## Re-read at 822965ec9

| Seam | Observed at HEAD |
|---|---|
| Press lane | `PressEdges` (`command_queue/press_edges.rs`) holds only use and drop edges, in hard-coded lanes (struct fields, the `observe` array, `deliver`, `fronts`). Reload is a separate level lane (`pending_reload_presses`) through the same `oldest_due_press` / `deliver_presses` path. `PressGate`'s comment admits any client-stamped input the host must apply in order. |
| Owner outcomes | `ActivationOutcome` (`InitiationAccepted`, `InitiationRejected`, `ExecutionAccepted`, `Cancelled`, `Completed`) rides `ServerMessage::ActivationOutcomes` on Input. |
| Versions | `WIRE_VERSION` 46, `SNAPSHOT_VERSION` 29, `TUNING_PAYLOAD_EPOCH` 19. |
| Carried state | `CarriedState` now also carries `life_state` and defense `layers`; `carried_fields` in `seat.rs` still destructures every field. |
| Per-player values | `PlayerSlot` (`scripting-core/src/player_slots.rs`), one lookup `player_slot_value`, bounded at 32 (`entity_scope.rs`). `every_catalog_per_player_slot_has_a_per_pawn_source_of_its_type` panics on a non-number, non-bool slot, so a string mode cannot be a per-player value. `player.weaponResource` is an Enum published locally on every role (`ReplicationScope::None`), the precedent for a local HUD string. |
| Interning | Not built: `IrType` and `IrValue` are number and bool, and nothing in `foundation/src/ir/` interns an identity. `scripting.md` §11 records the rule as decided. |
| Player events | `players().on(becomes(cond), [reactions])` in `defineMod({ playerEvents })`; `becomes` takes a `BoolRef`. |
| HUD | `stateEquals` branches on string and enum slots (`hud.ts` on `player.weaponResource`, `player.lifeState`). `publish_local_weapon_state` writes `player.weapon.current`, `.pending`, `.switching`, `player.spread`, `player.weaponCharging`, `player.weaponChargeProgress`, `player.weaponResource`. |
| Relevance | `RelevanceFacts.secondary`, filled by `registry_facts` and `tuning_facts` (`app/bindings.rs`) from `secondary.is_some()`. |
| Capture | Holds: `ActivationCursor` carries no action identity; `advance_weapon_activation_with_shell_preemption` re-resolves the lane's program every tick and cancels when none resolves. |
| NPC start | `WeaponAttackRequest { canonical_weapon, attack_name, clip_moment }`. A switch to another weapon dry-runs the start (`WeaponActivationCheckpoint`) and withholds it unless the shot would launch. A request for the running weapon does not restart it. |
| NPC cooldown | Per attack name. Fire and skipped shots set it from the executed activation's recovery (`commit_attack_fire`, `commit_skipped_shot`); only the whiffed-release path reads `ResolvedProjectileAttack::cooldown_ms`, the weapon's `primary.recovery_ms`. |
| Press acknowledgement | `last_processed_client_tick` (`crates/net/src/replication.rs`) is the resolved-command cursor. Presses are delivered after their tick resolves when held behind older starts, a live execution or retained switches (`activation_admission.rs`), so the echo does not prove a press applied. Owner-private weapon values describe only the host's active weapon, correlated by host wieldable slot (`state_slots/owner_source.rs`). |
| Recovery slot | `WEAPON_COOLDOWN_SLOT` (`netcode/src/state_slots.rs`) and `reconcile_client_weapon_cooldown_from_slot_table` predict and correct cooldown; no second hold exists. |
| Binding names | `crates/script-compiler/src/lib.rs` inserts binding names for `defineDefenseLayer` and `defineAttackToken`; `defineAttackMode` joins that list. |
| NPC charge release | `AiWeaponControllers::advance_actor` times an explicit charge release from the weapon's own installed primary program, not the executing action. |
| Disconnect | Disconnect harvests the pawn into the seat's carried state (`harvest_pawn`, `seat.rs`, reading each slot's canonical name and magazine), then despawns the pawn, which cascades to every inventory wieldable. No instance survives disconnect; only the harvest carries state to a rejoin into the held seat. |
| Damage type | `WeaponDescriptor.damage_type` (`combat.rs`) is one optional handle typing every hit the weapon deals, hitscan, projectile and splash; absent, the mod's default. Statuses come from impact policies run on typed hits (`entity_model.md` §Components, Status effects). |
| Commands | `Command` (`postretro/src/input/commands.rs`) has `select_wieldable_1`…`_10`, `cycle_wieldable_next`, `cycle_wieldable_previous`, `toggle_last_wieldable`. Mod-defined commands (`<mod_id>.<name>`) are reserved, not built (`input.md` §2). Life-state capabilities are separate per verb: `fire`, `switch_weapon`, `reload`, … (`LifeStateProfile`, `foundation/src/movement/life_state.rs`). |
| Elemental content | `damage-triangle.ts` declares `arc_rifle` (shock) and `acid_rifle` (corrosive) as reference-rifle copies; `start-script.ts` registers them; `e16_content_tests.rs` and the `e16-luau-mod` fixture name them. No map places them. |
| NPC mounts | Muzzle resolves per canonical weapon (`npc_muzzle_mount`); the near-path gate reads the muzzle and projectile radius, not range. Each content pair has two `mesh.mounts` entries on one model; `npc_muzzle_tests.rs` asserts the rifle pair shares it. |

| Weapon | Damage | Range | Trigger | Steps | Recovery |
|---|---|---|---|---|---|
| `enemy_rifle_burst` | 6 | 12 | press | 3 shots, 120 ms apart | 1000 |
| `enemy_rifle_long` | 10 | 20 | hold | 1 shot | 750 |
| `arm_cannon_burst` | 8 | 14 | press | 3 shots, 150 ms apart | 1200 |
| `arm_cannon` | 14 | 20 | press | 1 shot | 1500 |

`enemy_rifle` (10, 12 m) is the traps' single shot; no attack names it. No NPC weapon declares `secondary`. Call sites: `limitator.ts`, `rifle-squads.ts` (by spread), `arm-cannon.ts`, `mounts-surface.ts` / `.luau`, `start-script.ts`; tests in `clip_timed_shipped_tests.rs`, `npc_muzzle_tests.rs`, `weapon_mount_content_tests.rs`, `data_descriptors/tests/mounts.rs`, `surface_example_tests.rs`.

## Re-read at 56d149ae

Between 822965ec9 and 56d149ae only `done/configure-command` touched a seam this brief reads; every other source file named here is unchanged. configure-command landed first, so this brief's example moved to `configureCommand`, discharging the 2026-12-08 ruling below.

| Seam | Observed at HEAD |
|---|---|
| Manifest input | `input.commands` is a list of entries built by `configureCommand(command, settings)` or written raw; the map form is retired and warns as a non-list (`input.md` §2 Author validation). List order is manifest order in both runtimes; a command listed again replaces its earlier entry. An empty device-class list leaves that command unbound there (`docs/scripting-reference.md`, `player_options.md` §6). |
| Command IDs | `configureCommand` types its first argument as `CommandId`, registered from `COMMAND_IDS` (`sim/src/scripting/primitives/manifest.rs`); a drift guard beside `Command::ALL` (`postretro/src/input/commands.rs`) fails when the two differ. |
| List bound | `MAX_AUTHORED_LIST_LEN` 4096 (`data_descriptors/input_block.rs`); twelve new commands stay far below it. |

## Owner rulings, 2026-12-07
- One brief. The player case was the brief's reason; players must not fall behind NPCs, and "NPC" covers enemies, friendlies and companions.
- Modes are `defineAttackMode` handles attached in the weapon's parameters, replacing inline mode objects that needed type casts. Handles are shared across weapons, need no `defineMod` registration, and an NPC attack names one.
- Reach varies by a relative `rangeScale` on the mode, so a shared mode stays reusable; the NPC reach gate reads it.
- One recovery per gun across its modes; the migrated NPCs' pacing is re-tuned by hand.
- Helpers are the `attackMode` family: `attackMode.cycle()`, `attackMode.select(m)`, `attackMode.is(m)`; the command is `attack_mode_cycle` (replaced after review round 1).
- After validation: a selection applies on its press, busy or idle, so no pending target exists; the carried mode is saved character data and a wire field; the client owns selection and the host converges to it, as with weapon switches.
- After review round 1: elemental switching (shock, corrosive) was always in scope, so a mode may set `damageType`. A mode has identity (its handle) and an index (its list position); index commands, shaped like `select_wieldable_N`, let an author map modes to inputs, such as one D-pad direction per element, replacing `attack_mode_cycle` with next and previous cycle commands; the bound drops to 10 so every mode has one. `modeSwitchMs` stays, as a game-design choice games make differently. `Fire`, not weapon switching, gates selection. A start captures the mode's whole contribution. The mode rides the disconnect harvest and reaches a client with an acquired instance. Interning appends within a session. Equal declarations of one name are one mode. The dev HUD shows the label. `defineAttack`'s `weapon` becomes a handle here.
- After review round 2: the mouse wheel stays with weapon switching, so the mode cycle commands are digital presses with no wheel default. Per-slot host data names the instance, and a client adopts the host's mode only when it changes. The owner alone gates selection on life state. Release ends a switch hold. A no-op selector press is fully inert. Observers hear no selection cue, as with weapon switches. A mode may set its own projectile and splash, so one gun can switch between hitscan and a straight-flying projectile; a dev selector rifle with semi, burst, auto and a projectile mode is the playtest's selector consumer.
- Owner API review, 2026-12-08: the example's manifest sets defaults for both device classes, since keyboard and mouse and gamepad are equal; the weapon names no keys or verbs; the alt-fire route is optional per weapon; scripts read the mode and never select it. Replacing the manifest's `input.commands` map with a `bindCommand()` function is a separate brief; this brief keeps the map form, and whichever lands second rewrites the other's example.

Recovery is set per shot (`advance_weapon_activation_with_shell_preemption` writes `cooldown_remaining_ms` from the executing program's `recovery_ms` on each accepted shot), so a burst in flight after a selection would overwrite a raised recovery. `modeSwitchMs` is therefore a hold on new starts beside recovery, not a raise of it.

## Validation history
`/validate-plan` at 5f8b7e213 returned Reshape (narrow), 2026-12-07. Held: shared mode handles, instance-owned selection, capture at start, the press lane, NPC attacks naming a mode, the migration. Findings for the owner:
- Apply-on-press is the unstated rival to "a busy press waits": capture already keeps live work on its action, so a selection could apply on its press tick, removing the pending target, its discard list and the divergence from "blocked presses are consumed", and the risk that host and owner disagree on the first idle tick when the host holds starts for cadence. Cost: cue and delay start at the press.
- False premise: the carried loadout is not host-local. A character save holds the whole carried loadout (`scripting.md` §5), and `CarriedLoadoutWire` carries it in the join seed, level starts, checkpoints and `FinalCharacter` (`networking.md` §Session-state ledger).
- Unstated divergence: weapon switches follow "the client owns selection, so the host converges to it, never the reverse" (`networking.md` §Combat authority); this brief made the host authoritative with refusal.
- Path's strongest rival named a shape the owner had already ruled out.
Locks the verdict rests on: one brief for players and NPCs; NPC attacks naming a mode handle; `attackMode.is` pulling in interning and the per-player value. The owner accepted all three findings the same day (§Owner rulings), and Path's rival was replaced.

Since that verdict the Problem gained elemental switching (per-mode damage type, index commands) and per-mode projectiles. Re-run `/validate-plan` before promotion (`draft-brief` §Working open questions).

`/validate-plan` at c13caa11 returned Direction sound, 2026-12-09. Gap closed the same day: the brief bypassed the `effective()` seam (`EffectiveStats` already holds `range`, `primary`, `resolution`, `projectile`, `splash`, `damage_type`; execution reads `weapon.effective()`, the NPC reach gate reads `ResolvedProjectileAttack::range` raw). A Decision now resolves the mode inside `effective()`, with augments composing after it. Also recorded: the cost to `drafts/descriptor-instance-overrides`, whose motivating pair retires here, and two Path rivals. Locks restated by the reviewer: one brief for players and NPCs; per-mode projectile and damage type; apply-on-press, client-owned selection and `modeSwitchMs`.

## Owner rulings, 2026-12-09
After review round 3, on the owner items:
- The stat seam stays: the brief routes the raw readers (`freeze_weapon_shot`, `action_program`, `action_descriptor`, the NPC reach gate, traps) through it. The owner framed this in product terms, one weapon with toggleable attack modes and input flexible per game; both options met that, so the seam choice was the drafter's.
- An empty `modes` list and an `attackMode.cycle()` route with nothing to cycle install inert, not fail: one base weapon serves genre staples with and without modes. The drafter added that alt-fire is relevant only when a route can act, so an inert route leaves no dead binding in the controls panel.
- The mode `icon` field is dropped: icons are UI content chosen by UI logic, not engine facts.
- A meaning-preserving compaction is approved. The header's status moved here; the `FireMode` retirement moved to Path; repeated non-goals and capture statements were cut; duplicate Acceptance clauses were merged; the example's `defineMod` gained its missing `entities`.

Derivation moved out of Decisions in the compaction, kept for the record:
- A mode may serve any number of weapons, as a placement does (`defineWeaponPlacement`), so it needs no `defineMod` registration; a shared mode may sit at different indices on different weapons.
- A selection press consumes a fresh start on its tick as secondary already wins simultaneous starts; selecting is gated on `Fire` because it operates the weapon in hand.
- A new holder of a dropped weapon is bound only by recovery, since the hold ends with the inventory.
- Adopting a host mode only on an instance change means the first start after switching to a weapon picked up in another mode predicts it, and a tuning resend never undoes a pending selection (O16, O17).
- The press lane's properties (observed before trim, delivered once, in client-tick order with starts and switches) are `networking.md` §Host input command queue's, unchanged.

## Owner rulings, after review round 4 (2026-12-09)
- Index commands stay relevant at N or more modes, so a one-mode weapon binds `select_attack_mode_1`; a silenced-or-not pistol is the genre case the owner named for small mode lists.
- Relevance counts NPC weapons, as reload does; author docs show hiding the mode commands with `configureCommand(…, { show: false })` in a game whose only modal weapons are NPCs'.
- The residual length is accepted: the excess is review-earned Acceptance rows and Path's raw-reader inventory.
- Bloom: projectile shots should be able to bloom when the designer wants, depending on the projectile. Today projectiles never sample the spread cone (`entity_model.md` §Components, Dynamic accuracy), and bloom grows only on hitscan (`execution.rs`, `apply_bloom_shot` gated on resolution).
- Projectile bloom is a separate item, generalized fire bloom (roadmap, Weapon Feel): a mode's projectile follows its projectile's accuracy, none today, and inherits the opt-in once built.

## Existing lifecycle

This diagram shows read call sites, before the proposed selector. It identifies where one mode ID must remain bound; it does not claim the new behavior exists.

```mermaid
sequenceDiagram
    participant Capture as Render input capture
    participant Tick as Real fixed command
    participant Machine as Weapon machine
    participant Program as Installed lane program
    participant Owner as Owner outcome records
    Capture->>Capture: observe latches presses/releases
    Capture->>Tick: command emits initiation and correlated edges
    Tick->>Machine: advance_weapon_activation consumes request
    Machine->>Program: action_program resolves primary/secondary
    Machine->>Machine: start_activation creates charge/execution cursor
    Machine->>Program: later ticks resolve cursor lane again
    Program->>Machine: due shot resolves scales and resource verdict
    Machine->>Owner: retained resolved shot binds token and local instance
    Owner->>Owner: host outcome validates bound host identity
    Owner->>Machine: matching cursor charge or latest recovery correction
    Capture->>Tick: suspend sends correlated cancel
    Tick->>Machine: cancellation ends future execution
```

Cancellation/resource policy: `context/lib/entity_model.md` §Weapon activations, `networking.md` §Combat authority.

## Proposed invariants

| Invariant | Seams to preserve | Proof |
|---|---|---|
| Selection belongs to one instance and owner lifetime | Component, drop, client re-materialization, inventory carry, host request binding, correction | Instance lifetime; Co-op convergence |
| Captured activation identity stays fixed | Start, charge release, due-shot lookup, prediction/correction, delayed impacts | Captured execution; Co-op convergence; NPC attacks |
| Selection cannot create resource/recovery state | Selector gate, reload priority, primary gate, cancellation | Input composition; Apply on press and delay |
| A selection queues nothing and fires nothing | Apply on the press tick in every weapon state; the switch hold beside per-shot recovery | Apply on press and delay; Captured execution |
| Every selector press applies at most once | Render latch, fixed intake, press-lane delivery, the resulting mode on the wire, owner convergence | Input composition; Co-op convergence; Bounds and delivery |
| A carried mode survives every carry path | Carried loadout, join-seed check, character save, restore fallback | Instance lifetime |
| Feedback describes that same selection | HUD publication, owner cue, host acknowledgement | Per-player value and presentation |

## Ordering pins

Review round 1 at 7d7f503b9 (O1–O10); owner rulings after it (O11–O13); review round 2 at 98b86f2b1 (O14–O21); owner rulings after it (O18, O22). Each row has an Acceptance row citing it.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| O1 | A selection pressed during a burst the host started late | the host resolves the press's tick, snapshots, then applies the press when the burst's clock reaches it (`press_stamped_mid_burst_waits_until_the_late_bursts_clock_reaches_it`) | the owner keeps its predicted mode through every snapshot until one reflects the applied press; HUD and next start never return to the earlier mode |
| O2 | A switch between weapons in different modes, no selection pending | owner repoints; host snapshots describe the outgoing weapon until the host processes the switch | a host value repairs only the instance it describes; the incoming weapon keeps its own mode on the owner |
| O3 | Trigger held; selection into a mode whose primary is hold or press | selection and the tick's start decision on one tick | the selection applies before that tick's start decision on host and owner; a held trigger starts a hold mode on the first tick its gates allow; a press mode starts nothing until a fresh press |
| O4 | Selection and switch on one tick, lower time 0 and positive; selection during lowering | switch begin, possible repoint, selection on one tick | host and owner change the same instance, the one that tick fired from; the other keeps its mode; cue and HUD follow that instance |
| O5 | Selection and drop pressed on one tick | the drop stage precedes the weapon stage | the dropped instance carries the selected mode; whoever picks it up holds it in that mode; the owner's next weapon keeps its own |
| O6 | Selection pressed within the playout lead before a level transition, checkpoint or session end | host carries before applying the press; the participation epoch drops the press | the next level starts each slot at the host's carried mode on host and owner; the owner's pending selection clears at the participation change; a selection applied on the exit tick is the one carried |
| O7 | Selection during a primary charge, then release, in co-op | the host applies the press at once (a charge waits on nothing); the release arrives later | the release fires the charge's captured action on host and owner |
| O8 | An NPC attack in one mode requested while the same weapon runs another attack's burst | a request on a live execution of the same weapon (no cancel, unlike today's two-weapon request) | nothing starts until the burst ends; its remaining shots count for the attack that started it; the waiting attack fires its own mode after the shared recovery |
| O9 | Switch to a weapon in burst; switch between two weapons in burst; empty hand or modeless weapon | the per-player value re-tenanted at the host's repoint | `becomes` fires once at the repoint; between two weapons in burst, nothing; an empty hand or modeless weapon reads false for every mode |
| O10 | More selection presses than the lane retains, before the host drains them | overflow drops the newest silently | host and owner agree within a round trip on the host's mode; the next press converges the host |
| O11 | `modeSwitchMs` authored under one tick | press, then the next tick's start | the press's tick holds; a start is admitted on the next tick |
| O12 | A second selection applied during a hold | press A, press B inside A's hold, then a start | starts wait until `modeSwitchMs` after press B; recovery is untouched |
| O13 | A press the host applies after its tick resolved, behind a burst | owner holds from the press's client tick; host applies the press late | host and owner admit the next start on the same client tick, counted from the press's client tick |
| O14 | An alt-fire selector pressed during a fire-blocking vault and held past the vault's end | the selection applies on the press; the vault's press hold remembers the same press and replays it on the first open tick | the press selects once; the gate's opening neither selects again nor starts anything until alt-fire is released and pressed again, on host and owner |
| O15 | Several selector inputs reach one fixed tick: next and previous, an index command with a cycle, alt-fire's route with a command; and none | the owner applies them in one fixed order and the command carries one resulting mode | host and owner end on that mode; the owner's cue and switch hold count one change against the mode the tick began in, as the host does, so a tick that returns to its starting mode plays no cue and holds nothing; a tick with no selector input sends no selection |
| O16 | A connected client drops a weapon in one mode and, on the same tick, picks up another instance of the same weapon, in another mode, into the slot it left | drop then use in one resolution; the slot names the same canonical weapon before and after | the client's slot takes the picked-up instance's host mode; its first start after switching to it fires that mode with no correction |
| O17 | A tuning payload resent while the owner's selection is pending: the host applied an earlier press, or changed another tuning field | the host builds the payload from its applied modes before it processes the owner's latest press | a same-canonical instance keeps the owner's predicted mode and its live execution; only an acquired instance takes the payload's mode |
| O18 | A selection with a positive switch delay and a drop on one tick; another player picks the weapon up and fires inside the delay | the hold is stamped in the first holder's client ticks; the drop removes the weapon from that holder's inventory | release ends the hold; the new holder's first start waits only on recovery, on the host and in the new holder's prediction alike |
| O19 | A client joins after a host hot reload removed one mode and added another | host interning kept the removed mode's number; the joiner learns its numbers from the host after the reload | every number the joiner sends names, on the host, the mode it chose |
| O20 | A selection the host has not applied when its owner disconnects | the harvest reads the host's applied modes; the client's pending press leaves with its records | the rejoin into the held seat starts each slot at the harvested mode on host and owner, with no pending owner prediction |
| O21 | Alt-fire held after it made a selection, then a switch to a weapon whose secondary is a hold activation | the latch is set on the selection; the switch repoints while alt-fire stays held | the held alt-fire stays inert on the incoming weapon until released, on host and owner |
| O22 | A selection pressed at client tick T while the pawn may fire; the host downs the pawn at T+1 and applies the press later, behind a burst | the owner gated the press at T; the host applies the carried result after the downing | the host applies the selection; host and owner settle on that mode |
| O23 | A shot captured in a mode with a reach scale, with no selection; a burst or charge shot due after a selection into a mode with another reach scale, projectile or damage type | each due shot recomputes its scale base from the live instance (`execution.rs`, `shot_scale_inputs`), and `resolve_activation_shot_owned` lays the captured values over a snapshot that still carries the instance's applied mode, then reads effective stats (`weapon/mod.rs`, `tick_resolved_component`) | effective stats over a captured shot yield the capture: the reach scale applies once, and the applied mode's reach, projectile, splash and damage type never replace the started mode's, on host and owner |
| O24 | An NPC burst in a mode whose reach scale, damage type or projectile differs from the weapon's; also another attack on the same weapon, in another mode, requested during that burst | the start resolves the attack's mode; each later due shot recomputes its scale base from the live NPC component (`execution.rs`, `shot_scale_inputs`) and freezes from it (`weapon_controller.rs`, `freeze_weapon_shot`), and the NPC component keeps no selection | every shot of the burst carries the started attack's mode's reach scale, damage type and projectile, as its first does; the waiting attack's mode reaches none of them |
| O25 | A connected client starts a primary in a mode whose primary charges, on a weapon whose own primary does not, and the reverse; also a selection at client tick T and that start at T+1 delivered in one host resolution behind a burst | the host fixes each delivered command's start aim from the weapon's lane action (`host_activations.rs`, `action_charges`), in one pass over the resolution's commands before the simulation applies any of them (`main.rs`, `guard_initiation`) | the host judges the start's action by the mode it starts in, after every earlier press in that resolution: a charged action fires along its release command's aim and an uncharged one along its own command's aim, as on the owner |
| O26 | A connected client fires a projectile mode of a hitscan weapon, and the host finds it empty or refuses the start | the host's remote start gates and its refused-projectile correction read the weapon's resolution and projectile (`weapon_stage/commands/remote.rs`, `projectile_fire_intended`) | the host judges the mode's resolution: the owner gets the prompt correction a refused projectile fire sends, as for a projectile weapon, on every refusal and empty shot |
| O27 | A host hot reload removes the mode a connected owner's weapon is in, with no selection pending; and with a selection into a still-listed mode pending | the host falls back to the default and resends tuning; the owner's instance keeps its canonical name, so it is retuned in place rather than acquired, and O17 keeps a same-canonical instance's predicted mode | host and owner both fall back to the default with one warning each, and the owner's next start fires the default; a pending selection into a still-listed mode applies on both |

## Build-time size flags

Affected seams lead into large files: `entities/src/components/weapon.rs`, `foundation/src/data_descriptors/types/combat.rs`, and `netcode/src/client.rs`. Split the responsibility actually extended before adding behavior. Do not turn this brief into a general decomposition project.

General entity save/load is a non-goal in `context/lib/entity_model.md`. Component serde and the in-memory carried-loadout mechanism exist; neither establishes a disk save-game feature.
