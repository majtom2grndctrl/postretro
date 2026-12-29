# E16--melee: research

Read at 99c4208b8, and again at 7a1b43d7b for the facts marked **[timings]**, once `done/E16--stat-driven-weapon-timings` was merged. `done/E21--weapon-clips-and-hands` was a design with no code at that read, and `done/see-through-surfaces` was read as a plan only. Facts are named by symbol or doc section. Nothing here was run: no build, test or engine session.

Labels used below: **[timings]** rests on the stat-driven timings work, **[clips]** on the clips brief, unbuilt at that read, **[surfaces]** on the see-through plan.

## Verified facts

Hits and validation
- `apply_valid_hit_record` (netcode `lib.rs`) checks, in order: the target resolves, `shot_damage_eligible`, a finite point, static-world `line_of_sight` from `attacker_eye` (hitscan only), distance from that eye to the point within `shot.range * HIT_RANGE_TOLERANCE` (1.25), and `verdict_lands`. It never compares the point with the target's position and checks no facing.
- `networking.md` §World-LOS-only validation states that as a rule: the host validates a declared point against static world geometry only, never the target's live pose, because the client aims at a past pose and a live check would refuse honest shots.
- `ingest_hit_declaration` calls `open_shots.retire` as soon as the declaration binds, then reads `records.iter().take(pellet_count)`. Nothing refuses two records that name one target.
- `ShotVerdict` carries a shot id, `accept` and `hit_accepted`, the last true when at least one record applied.
- The client treats a verdict as terminal: `ClientPredictedShots::apply_verdict` (sim `weapon/mod.rs`) removes the shot's record on the first, and a later one finds nothing. Its hitmarker flag is one per shot, and nothing draws a hitmarker on any role.
- `PendingHitDeclarations::push_at` (netcode `shot_records.rs`) discards a declaration whose shot id already pends and reports it as taken, so no refusal is sent. `drain_ready` holds or releases by shot, not by tick.
- `prune_stale` ages an open shot from its `fire_tick` against a per-shot `timeout_budget_ticks`, 180 for hitscan. A strike may last 60 s, so a melee shot's age must count from its window's last tick, and a cut must be able to shorten it.
- Ready declarations are taken before a tick simulates and ingested in its projectile stage, after movement and ahead of the weapon commands that open a shot. So today a declaration for a strike's start tick is ingested one tick late, with the pawn already moved.
- A tick whose command is late resolves up to three times as Held, reporting the last client tick, then as Neutral with the last yaw frozen. The late command is then dropped. When more than eight commands pend, the trim keeps the newest two and the skipped ticks never resolve (`command_queue.rs`). A declaration must wait for its tick's real command, not a Held copy.
- `observe_activation` (`activation_admission.rs`) keeps a start's aim at intake, before a stale drop or trim can lose it.
- A client learns of a refused start from `InitiationRejected`, about a round trip later, and never of one dropped at intake (`networking.md`). A later start it already predicted is not cancelled.
- A player's eye is position plus live `eye_height`. The client sweeps from its presented pose, one pose for every tick a frame resolves. An NPC's eye is `enemy_eye` in the ai crate: the top centre of its health hitbox, else 0.9 of the nav agent's height, else its feet. An NPC weapon reads it only through its target's perception, so it is absent exactly when the target is gone.
- In a frame, `net_sample_remote_interpolation` runs before the client's fire path, so a client's sweep reads the bodies it draws.
- `HitRecord` is `target`, `point`, `zone`, `normal`. `HitDeclaration` is a `WireShotId` and the records. Neither carries a tick.
- Hitscan knockback direction is `point - shot.fire_origin` unless the shot holds a `projectile_direction`; `knockback_impulse(speed, upward_bias, direction)` (foundation `foundation_pods.rs`) blends toward world up and scales.
- `AuthorizedShot` (combat-model `shot_authority.rs`) freezes damage, range, pellet count, knockback, damage type, faction and life at FIRE. `MAX_OPEN_SHOT_AGE_TICKS` is 180.
- `networking.md` §Combat authority: no rewind and no position history; an early HIT for a future ordinal waits for its decision; pending declarations are bounded to 64 per client.

Starts and cadence
- `deliver_due_start` (netcode `command_queue/activation_admission.rs`) delivers the oldest retained start once its command tick resolved, no execution is live and `host_time_allows`. It returns `None`, holding the start, while `live.is_some()`. `client_half_refuses` and `lags_allowance` refuse at once.
- `ActivationCadence` keeps one record per firing slot with its `recovery_ticks`; `window_bound` is the admission bound `networking.md` states.
- `ActivationLane` is `Primary` or `Secondary`; `from_tag` refuses any other tag. `ShotId` is pawn, start tick, lane and ordinal.
- `InputCommand` (net `wire.rs`) holds `fire_button`, `secondary_button`, `reload` and `WireActivationInput { initiation, release, cancel, attack_mode_press }`. A third button has no field.
- `WIRE_VERSION` is 51 and `SNAPSHOT_VERSION` 32 at 7a1b43d7b; `TUNING_PAYLOAD_EPOCH` is 22.

Weapon machine
- `WieldableState` is `Idle`, `Charging`, `Executing`, `Reloading`, `ShellLoading`, `Lowering`, `Raising`. `entity_model.md` §Components (Weapon state): a new timed state is a variant, never a field.
- `ActivationStep` is `Shot` or `Wait { ticks }`; `MAX_ACTIVATION_STEPS` is 64 and `MAX_ACTIVATION_SHOTS` 16. `entity_model.md` §Components (Weapon activations): a start never interrupts an execution, and a blocked press is consumed.
- A weapon has one recovery clock: a start writes `weapon.cooldown_remaining_ms = program.recovery_ms` (sim `weapon/execution.rs`), whichever mode ran. `entity_model.md` §Components (Attack modes): selection belongs to the weapon instance, and one mode name is one mode game-wide.
- `run_local_weapon_command_inner` (sim `weapon_stage/commands/local.rs`) returns the default result when `Inventory::active_wieldable` is `None`. The client's `predict_with_liveness` and `predict_client_weapon_command` return early on the same condition, and `networking.md` §Ownership and identity maps states it as a rule: a pawn with no active inventory entry cannot fire host-side. A quick swing with empty hands diverges from that rule at all three sites.
- `holster_others` (netcode `activation_cadence.rs`) freezes the owed recovery of every slot but the one a command names. A command that names the gun would freeze the quick slot's.
- `Inventory` holds ten `wieldables`, `active_slot`, `switch_target`, `switch_origin` and `spawn_active_slot`. No slot lies outside the ten.
- `ResolutionMode` is `Hitscan` or `Projectile`. Most readers compare with `==` or `!=` (`weapon/mod.rs`, `weapon_stage/commands/remote.rs`, `traps/install.rs`, `weapon_validation.rs`); only a few `match`.
- `InstalledAttackMode` holds a mode's own `primary` and `secondary`, which replace the weapon's whole; `resolve` (entities `weapon/attack_modes.rs`) gives a mode's `range_scale` and `damage_type` over the weapon's values. `MAX_ATTACK_MODES` is 10.
- The owning client receives its weapons' applied modes in the payload. No pawn record or weapon cue tells another client a pawn's mode; a mode with its own projectile shows only as `<weapon>#<mode>` on the shot.
- `charge.interruptedBy` is a closed map whose one key is `vault` (`ChargeInterrupts`). The doc says later sources join that map.
- A switch abandons a magazine reload unless `blockDuringReload` refuses the switch (`may_switch` in `run_local_weapon_command_inner`).

Scripting names
- `scripting.md` §1, Handles over strings: a name shared across files or archetypes is a `define*` handle named by its binding; strings remain where a map or content resolves the name, animation states among them.
- `defineAttack`, `defineStance` and `defineAttackMode` (`sdk/lib/data_script/attacks.ts`) each take a declaration, or a name and a declaration; called without a name at run time they throw, since the TypeScript build inserts the binding's name. Luau always passes it.

NPC attacks
- `AttackParams` (foundation `types/behavior.rs`) is one struct for both kinds: `weapon` and `mode`, or `damage`, `max_range`, `queue_range`, `cooldown_ms`, `damage_type`. The SDK type forbids mixing them; `sound`, `draws`, `engagementRadius` and `standoffDistance` are legal on both.
- The attack gate in `compute.rs` needs a turn, a live selected target, `perception::fire_gate`, `within_attack_tolerance` (`ATTACK_FACING_TOLERANCE_RADIANS`, π/12) and the attack's cooldown. A contact attack then needs `distance <= max_range`; a weapon attack `distance <= resolved.range()`.
- `apply.rs` lands `AttackOutcome::Contact` on the selected target alone through `apply_contact_damage`, with `impulse: Vec3::ZERO`, source `ENEMY_ATTACK_SOURCE_ID` and the NPC as attacker.
- A weapon attack reads its weapon: `ResolvedProjectileAttack::range()` is the weapon's `range` times the mode's `range_scale`, and `cooldown_ms()` is the `recovery_ms` of the action the mode runs. `resolve_projectile_attacks` disables an attack whose weapon does not resolve as a projectile in that mode.
- `AttackParams::queue_distance` is `queue_range.or(max_range)`: `None` for a weapon attack, which queues at any distance. `validate_attacks` requires `queueRange >= maxRange`.
- `engagement_radius_for_action` is the attack's `engagement_radius`, else its `max_range`, else the graph's. `standoff_distance_for_action` is the attack's `standoff_distance`, else that radius.
- `whiffed_release` starts the cooldown of a release that struck nothing: `params.cooldown_ms` for a contact attack, the resolved weapon's for a weapon attack.
- `AiWeaponControllers::advance_actor` runs every NPC weapon. A weapon is ready when the NPC has no equipment, or carries it and it is built in, or it is wielded with no switch running. It `expect`s a projectile on every shot.
- `advance_actor` keeps one `active` weapon per NPC. A request for another cancels the running one, and an aim of `None` cancels all of them. `apply.rs` clears `weapon_aim` once the selected target is dead, quiescent or removed. A contact attack uses none of this, which is why `entity_model.md` §7c (Turns) can say melee and ranged attacks overlap.
- Turn arbitration cancels too: a turn that ends while its attack is executing cancels the execution (`attack_turns/lifecycle.rs`), and a turn ends on a target switch, an unavailable attack or changed draws. `advance_actor` drops a start while that weapon is still executing.
- `target_distance` is horizontal (`targeting.rs`). The queue check in `graph_eval/transitions.rs` compares it with `AttackParams::queue_distance`, and closes the row out of range even where the turn was granted last tick.
- An NPC archetype with no `canonicalName` loads, but no map or spawner can place it, so its built-in weapons never run. Lowering still meets it and has no name to use.
- `MeshDescriptor::is_builtin_weapon` (entities `types/mounts.rs`) is true only for an entry with `muzzle_socket` and no `attachments`. `entity_model.md` §Components: an entry with neither rejects load.
- `entity_model.md` §7c: an impact flinch over a release cancels its hit and any burst in flight; a repeating release strikes once per pass and a later pass skips the cooldown; a dormant run resolves each moment inside its step once.
- `entity_model.md` §7c, What behavior sees: `attacksHeldInActivity` counts each attack's hold once, ending on that attack's own launched shot. Decided, not yet built there: a surface that passes sight and stops shots holds every attack across it, contact strikes included, and a landed contact strike ends its own attack's hold.
- **[surfaces]** `done/see-through-surfaces`: the fire gate asks the shot rule beside sight. Its pin S34 holds a contact attack across a pane with one hold counted, and lets it land across a fence. S40 counts two holds for held, landed, held under one activity. S39 counts one hold for each moment a clip-timed attack whiffs.

Queries
- `entities_in_sphere` (sim `splash.rs`) walks every hittable candidate through `for_each_hittable_candidate`, clamps the centre to each `damageable_volume` box, and optionally drops a candidate whose nearest point fails `line_of_sight_combined`. It has no arc and no spatial index: cost is linear in hittable entities per call.
- `nearest_entity_hit_ignoring` (sim `scripting_systems/hit_zones.rs`) is zone-aware and returns the nearest hit only.
- In `tick.rs`, `projectile_stage::advance` runs ahead of the weapon commands.

Timing content
- `done/E10--clip-timed-attacks`: "Clips stay in the compatibility digest's named gap; a client-predicted use of events would have to close it first."
- `TuningPayload` (combat-model `carried_loadout.rs`) holds ten optional `WieldableTuningPayload` rows and pawn fields. The host resends it when its whole-struct compare changes. `strip_local_presentation` already removes presentation fields from a row.
- **[clips]** A clip event with `end` becomes a span; a view entry is `{ clip }` and a body entry `{ state }`; fitted actions stretch a clip to a latched duration; the action record carries a pawn's running fitted action; `WireMeshAnimationState` gains a rate scale for the NPC `wield` rule.

Speed
- **[timings]** `WeaponSpeedDescriptor` has `switch` and `reload`; `WEAPON_SPEED_RANGE` is (0.1, 10.0); `WeaponSpeedComponent` holds the evaluated values on the wielder.
- **[timings]** A switch declaration carries the latched lower and raise, and the host times from them without comparing.
- **[timings]** `composed_ms` divides a baseline by the speed to the nearest millisecond; an authored 0 stays 0 and any other duration is at least 1 ms.
- **[timings]** `SentTuning::take_due` (netcode `tuning_resend.rs`) spaces resends that change only `weapon_switch_speed` to one per `SWITCH_SPEED_RESEND_TICKS`; any other change to the payload goes at once.
- **[timings]** `HostSwitchTiming::start_refused` compares the start's weapon with the weapon being lowered or raised, so a start of any other weapon passes it.
- **[timings]** A hot reload re-evaluates speeds at its commit. A client's registry holds no speed; its own arrives in the payload.

Spacing
- `min_body_distance(a, b)` (physics `movement/body_spacing.rs`) owns the distance, centre to centre on the ground plane: the two capsule radii added, or the NPC's reach plus `BODY_CLEARANCE` (0.3 m), whichever is more. `spacingRadius` on a `behavior` raises that reach, so no one distance fits every NPC (`movement.md` §6, Body spacing). An NPC stops there and never pushes a player.
- `warn_unreachable_contact_attacks` (`brain_programs.rs`) warns, once per archetype, attack and descriptor generation, of a `max_range` that an authored `spacingRadius` keeps out of reach. It never fails load.

Input
- `input.md` §2, Layering: a new gameplay command ships with no engine default input, and each mod binds it in its `input` block.
- An author entry with an empty list for a device class unbinds the command there; an entry that omits the class keeps the engine default (test `a_keyboard_only_entry_keeps_gamepad_defaults_and_an_empty_gamepad_list_unbinds`, `author_layer_tests.rs`). `docs/scripting-reference.md` shows `configureCommand("cycle_wieldable_previous", { gamepad: [] })`.
- `right_shoulder` names `GilrsButton::RightTrigger` (`input_names.rs`), which the engine table gives `cycle_attack_mode_next` (`defaults.rs`). Keyboard `KeyV` has no default.
- `derived_relevance(command, facts)` (`relevance.rs`) is an exhaustive match over `Command` on `RelevanceFacts`; an irrelevant command is unbound and unlisted (`input.md` §2, Relevance). Shoot and alt-fire accept `press` only, because charge requires it (§2, Activators).
- `content/dev/scripts/input.ts` holds the dev mod's block, built with `configureCommand`; a binding is `{ input, activator }`.

Agent surfaces
- `docs/agent-runs.md`: `postretro run --headless spec.json` prints one JSON document; its `dump` keys choose sections (`slots`, `events`, `cell_visibility`), and the live channel's `dump` verb takes the same spec. The engine log goes to stderr and shows only errors unless `RUST_LOG` is set. `run_headless_inner` (`observability/driver.rs`) fills `MeshClipTables` at install through `model_clip_entry`, so a headless run holds placed models' clips. A weapon's viewmodel is not placed, so the `strikes` rows need the host's own clip resolution.
- A windowed level install preloads every declared weapon's first- and third-person model, held or not (`lifecycle_world_cpu.rs`).

Users of contact attacks
- TypeScript: `content/dev/scripts/reference-enemy.ts`, `stance-surface.ts`, `shadow-hunter.ts`, `positional-sound.ts`, `equipment-surface.ts`, `sdk/behaviors/reference/entities.ts`, and the type tests `e10-typed-attacks.ts`, `e10-equipment.ts`, `e16-attack-modes.ts`. Luau mirrors exist for the dev scripts and the SDK reference. `docs/scripting-reference.md` names `maxRange` and `cooldownMs` throughout.
- The dev brute's attacks each have their own damage, range and cooldown: one with `repeat: 3`, one with `at: false` and `motion: "chaseTarget"` and a 5000 ms cooldown, one `leap` with `queueRange` 50 m and 6000 ms.

## Source facts that shape the design
- **Built in.** A `mesh.mounts` entry is built in only with `muzzleSocket` and no `attachments`, and an entry with neither fails load. A body strike has no muzzle, so the `strike` form's weapon needs no entry at all.
- **One declaration.** A gun's shot takes one declaration and then retires. Several declarations for one swing change that rule.
- **Which fields a weapon attack reads.** It queues at any distance, takes its engagement radius from the graph and its cooldown from the weapon's recovery. The `strike` form restores the contact form's reads; a melee `weapon` gains reach defaults.
- **Modes share a recovery.** One weapon with a mode per strike cannot give each attack its own cooldown.
- **Versions.** `WIRE_VERSION` and `SNAPSHOT_VERSION` have both advanced since the clips brief was read.

## Derivation

### A strike on the existing machine
The start lane holds a start while any execution is live (`deliver_due_start`). A combo press that cut into a live swing would be delayed on the host and not on the client. So a strike needs no such cut: it is live until its chain opens, and the next strike is an ordinary start after that. The chain's end is only a deadline that decides whether that start is the next strike or the first. Both peers derive the strike from the client ticks of admitted starts, and a refused start ends the chain on both. The client hears of a refusal a round trip late, so at 250 ms of delay the next strike is already on its way. The host would read it as the first strike and run a different window from the one the client shows. So a start carries its strike's index, and the host refuses a mismatch.

A swing's hands-busy time is one number, `chain.startMs`, or the whole swing where no chain follows. The chain memory is weapon state: `entity_model.md` asks for a variant, and a lower already overwrites state, which resets the combo on a switch.

The early-press buffer is the one place this departs from the machine's rule that a blocked press is consumed. It stays on the client: the buffered press becomes a start stamped with the tick it begins, so the host sees an ordinary start.

### Strike handles and their names
A strike is shared: by two steps of a combo, by a blade and a second weapon, by a player's weapon and an NPC's attack. `scripting.md` §1 makes such a name a handle. Two scopes were weighed for the name:
- Game-wide, as a mode's. Two files that each bind `slash` would collide, and nothing needs the lookup: a step holds the handle, the wire carries lane and index, and the payload row is positional.
- Per weapon, refused on a clash. Two files that each export a `slash` could not serve one weapon, for a name nothing looks up.

Chosen: no registry and no uniqueness. Diagnostics and `strikes` rows carry the action and the step's position beside the name.

A last strike's `chain` is unread and not refused, so one handle can end one combo and continue another.

### Stances
A stance needs no new system. A mode already replaces an action whole, and an action holds the combo. Two things were missing. The held pose is what shows which stance is up, and no other client is told a pawn's mode. `defineStance` already names an NPC's pose before an attack, so the script word stays "attack mode".

The mode travels as a position in the weapon's list, as a strike does in its action: each peer resolves the weapon from its own content. A recorded strike carries its own mode, because a selection made mid-swing changes the applied one at once.

### A clip sets a gameplay duration
The clips brief keeps art out of balance and `clips` out of the payload. Melee has an owner ruling that a clip times a swing. Three ways to hold both:
- Digest the clips, as `done/E10--clip-timed-attacks` anticipates. A mismatched model becomes a refused join, and each peer still reads its own file.
- Send clip names and let the client read its own clip. Two files can disagree.
- Resolve numbers on the host and send those. Chosen. A client's clip is presentation again: it stretches to the host's duration like any fitted action.

An NPC's body clip stays host-only timing, as clip-timed attacks already are.

### Reading the resolved timing
An author's agent edits a clip and cannot see that a window moved. Three surfaces a bundle holder could use:
- A log line per strike at level install. The log shows only errors unless `RUST_LOG` is set, and a line is not a document a later run can diff.
- A CLI command that resolves a weapon against its model. It would duplicate the level install's binding outside the engine.
- A section of the run dump. Chosen: the headless run and the live channel already print one JSON document from installed state, and a section is a key beside `slots`.

A clip that lacks the span also warns once, since a silent fall back to milliseconds is the likeliest authoring mistake.

### Who fixes a swing's duration
The start declares the speed its client latched, in whole thousandths, and the host composes the swing from that integer, held to the authored range. This is the switch rule **[timings]** applied to a swing. Cadence admission then counts recovery at the declared speed, so a client that declares the top of the range starts ten swings where the host's own value allows one. The owner accepts that: co-op is PvE, anti-cheat is a non-goal, and any compare against the host's value refuses an honest swing made while a stat change is in transit.

One number is declared, not a duration per phase, so both peers run one composition function.

### A window longer than a tick
Three shapes for the declaration:
- One declaration when the window closes. It keeps the retire rule and delays every hit by the window.
- One shot id per window tick, the tick as ordinal. It keeps the retire rule and the wire, and breaks on a long window: the ordinal is a byte.
- One shot per strike that stays open, each declaration stamped with its contact tick. Chosen. A victim's damage leaves on the tick the client struck it, so melee waits no longer than a gunshot.

The swing sweeps as the view turns, so the attacker's yaw must be the one at the contact. The host's own pawn cannot always supply it: a stall trims commands or resolves ticks as Neutral with a frozen yaw, and then a live pawn would refuse a 45 degree hit as 87. A pose kept per resolved tick has the same holes. The yaw the client's command carried is at the host before the declaration, since input is reliable and ordered, and `observe_activation` already keeps a start's aim that way. It keeps one only for a command that carries a start, so a window's later ticks need their yaws kept too. Each is in the teleport frame the client sampled it in, so its stamp is kept beside it and `facing_in_teleport_frame` turns it, as `start_aim_in_registry` does for a start. Reach and sight still read the host's pawn.

The victim gets no check. The client drew it in the past and the host has only the present, which is the case §World-LOS-only validation rules on. The exposure is a gun's: the declared point is the client's, so a client can name any live body with a point inside its own reach and arc.

A declaration stamped in the window may reach the host after the host resolved the window's last tick. The shot stays open for `MAX_OPEN_SHOT_AGE_TICKS` past that tick, the budget an open shot already has, and the stamp decides. One verdict answers the swing, on its first declaration: the client closes its record on the first and reads no other.

### The sweep's shape
Reach is a distance in three dimensions from the wielder's body, the upright line from feet to eye, to the nearest point of the victim's body volume, so height counts with no extra rule. The eye alone was weighed and lost. An NPC's eye is the top of its hitbox, and it stands off by ground distance, so on a 45 degree slope the dev shadow hunter would plant 1.8 m from a player below it and reach 1.4 m. From the line, bodies that overlap in height have no gap to cross. The arc is a wedge about the wielder's yaw, not a cone about its aim: a level view still hits a low target inside reach, and an NPC needs no pitch. The hit zone comes from one ray along the full aim.

Static geometry and movers occlude by their shot rule, so a pane stops a swing and a fence does not **[surfaces]**. Bodies do not occlude, so a swing reaches the second row of a crowd.

### The lookup
Authors can place any number of NPCs, and each swinging NPC queries once per window tick. A linear walk makes a horde's cost quadratic. One lookup serves the sweep and splash.

Bodies move twice in a tick, and queries run after each. `simulate_started_tick_with_presentation_aim` (`tick.rs`) runs player movement, then projectiles with their splash, then NPC actions, then steering, then weapons. One build before the projectile stage holds every NPC where it stood before its steering step, so a player's swing at the edge of its reach would miss or hit wrongly. The contract is therefore the answer, not the build: a query returns what a walk would. Refreshing after each stage that moves bodies is one way to keep it.

### NPC conversion
One weapon with a mode per strike fails on the cooldown: a weapon has one recovery clock, so the brute's 5 s charge would block its jab. The attack therefore names a strike and its own `cooldownMs`, and lowering builds one weapon per attack, so each has its own clock and the runtime still has only the weapon path. `whiffed_release` and `cooldown_ms()` then read that weapon's recovery, which is the attack's `cooldownMs`.

A strike under an attack has no weapon to default from, so `reach` and `damage` are required there. `release` already owns the swing's animation and a graph already chains attacks, so `view`, `body`, `swingMs` and `chain` have nothing to do. A handle shared with a player's weapon may carry them; one that only attacks name cannot use them, which is why that case warns. It does not fail load, or dropping a strike from a blade would stop an unrelated NPC from loading.

The attack's `sound` stays the attack's on both forms. Moving it onto the strike would change `drafts/E10--coop-enemy-telegraph-sounds` for no gain here.

An attack with no clip moment keeps every start gate. At a clip moment the gates that read the target go: the swing is on screen, and the owner ruled that it hits everyone in reach. The see-through hold is not such a gate. It reads the surface between eye and target, and a swing that passed it would strike through glass.

A hold ends when a swing starts. The see-through plan says "a contact strike that lands"; a contact strike lands whenever it starts, and a sweep can start and hit no one, so the start is the event that matches a launched shot.

### Binding the command
The dev mod binds `right_shoulder`, which the engine table gives `cycle_attack_mode_next`. An omitted class keeps the engine default, so the dev block must author an empty gamepad list for that command, which the author layer supports. Relevance follows the pattern of reload: derived from a descriptor fact, here a player inventory that resolves a quick weapon. The warning reads the author layer, not the effective table, so a player's own rebind never raises or hides it.

### Reach and body spacing
Reach is measured to the body volume, so a strike lands across the spacing distance only when its reach plus the victim's radius covers it. A contact attack that falls short warns today and does not fail load, and a strike keeps that: `spacingRadius` is tuned per archetype, and raising it should not stop a mod from loading.

### The target an attack keeps
On every decide an engaged NPC re-ranks its target (`select_target_with_attacker_ledger`, called from `compute.rs`), attack or no attack. A nearer hostile past the switch margin, or an attacker past its tolerance, takes over. `arbitrate_attack_turns` then ends the turn and cancels the execution; a tell instead asks for a turn on the new target and carries on. So a wind-up aimed at one player can land on another, and a burst stops for no reason a player can see. Both were deliberate and pinned when built. The owner's rule replaces them: a tell is a promise about who is about to be hit. The leap already works this way, since it fixes its landing spot on entry.

The lock is the engine's and has no author switch. It ends with the attack, so a hurt NPC turns on its attacker at the next decide after it.

### An NPC's swing beside its gun
A contact attack lands in the brain and never touches the weapon controller, so an NPC claws while its rifle fires. Once strikes run as weapons, the controller's two rules would end that: a second weapon cancels the first, and a lost aim cancels both. The second also cuts a wide slam short when its first victim is the target it was aimed at, against the owner's ruling that a swing hits everyone in reach. A gun burst keeps both rules, since each of its shots needs a target to aim at.

## Rivals as code

### How a strike is named in a combo
Chosen: `defineStrike` handles in `steps`.

Rival, inline steps named by string:
```ts
steps: [
  activation.strike("slash", { arc: 100, swingMs: 400 }),
  activation.strike("overhead", { arc: 50, reach: 2.6, damage: 55 }),
]
```
A typo in a name, or a strike shared with an NPC attack, has nothing for the type checker to hold.

Rival, a `melee` block with a strike list:
```ts
weapon: {
  resolution: "melee", damage: 30, range: 2.2,
  melee: { strikes: [slash, slash, overhead] },
  primary: { trigger: "press", recoveryMs: 700, steps: [activation.shot()] },
}
```
It leaves `steps` meaning nothing on a melee weapon, and gives one list to a weapon whose `primary` and `secondary` should differ.

Rival, multipliers only, as a shot's `scale` is:
```ts
const overhead = defineStrike({ arc: 50, scale: { range: 1.18, damage: 1.83 }, swingMs: 600 });
```
An attack's strike has no weapon to scale from.

### Where a strike's clips are named
Chosen: `view` and `body` on the strike.

Rival, maps under the weapon's `clips`, keyed by strike name:
```ts
clips: {
  view: { strikes: { slash: { clip: "slash" }, overhead: { clip: "overhead" } } },
  body: { strikes: { slash: { state: "blade_slash" } } },
}
```
It keys by a string the handle exists to replace, and a shared strike repeats its clips in every weapon.

### The quick-melee slot
Chosen: `inventory.quickMelee`, beside `loadout`.

Rival, a component of its own:
```ts
components: { inventory: { loadout: [rifle] }, quickMelee: { weapon: fists } }
```
Rival, a flag on a loadout entry, which the owner's ruling excludes: the slot is outside the switch cycle.

### Knockback direction
Chosen: `direction: { right, up, forward }` in the wielder's yaw frame.

Rival, named presets:
```ts
knockback: { speed: 9, direction: "up" }   // "away" | "aim" | "up" | "toward"
```
Fewer mistakes, and no sideways sweep or diagonal launch.

### An NPC's body attack
Chosen: the attack names a strike and its `cooldownMs`.

Rival, one weapon with a mode per strike:
```ts
const slam = defineAttackMode({ primary: { trigger: "press", recoveryMs: 1800, steps: [slamStrike] } });
const bruteFists = defineEntity({ canonicalName: "brute_fists", components: { weapon: { resolution: "melee", /* … */ modes: [jab, slam] } } });
const slamAttack = defineAttack({ weapon: bruteFists, mode: slam });
```
The modes share the weapon's one recovery, so a slam's 1800 ms blocks the jab, and every mode name is game-wide.

Rival, SDK sugar over one authored weapon per attack:
```ts
const slamFist = meleeWeapon("brute_slam", { damage: 14, reach: 3, arc: 140, recoveryMs: 1800 });
const slamAttack = defineAttack({ weapon: slamFist });
```
It gives the same runtime as the chosen form and makes the author name and list a weapon entity for every punch.

Rival, inline melee on the attack, which the roadmap excludes: it is a contact attack under a new key.

Rival, the same authored form with no weapon behind it: the brain calls the shared sweep. The author sees no difference, and the controller's one-active-weapon rule never arises. An NPC may also carry a real melee weapon, so the weapon path must run strikes anyway, and two paths would each need the window, the speed and the cuts.

### The built-in weapon's name
Chosen: `<archetype>:<attack name>`. Attack names are unique inside one archetype only. The dev mod's `reference-enemy.ts` and `shadow-hunter.ts` each declare a `claw`, with 15 and 6 damage, and `arm-cannon.ts` and `limitator.ts` each a `shoot`.

Rival: `attack:<attack name>`. The two `claw`s would be one name for two weapons.

`canonicalName` is any string (`data_descriptors/js/entity.rs`), so nothing reserves the `:`. A mod entity that takes a built-in weapon's exact name meets the existing duplicate rule: a warning, and the later one wins.

## Scripting surface in Luau

```luau
local slash = defineStrike("slash", {
  arc = 100, swingMs = 400,
  window = { startMs = 120, endMs = 200 }, chain = { startMs = 260, endMs = 650 },
  view = { clip = "slash" }, body = { state = "blade_slash" },
})
local overhead = defineStrike("overhead", {
  arc = 50, reach = 2.6, damage = 55, swingMs = 600,
  window = { startMs = 250, endMs = 330 },
  knockback = { speed = 9, direction = { forward = 1, up = 0.6 } },
  view = { clip = "overhead" }, body = { state = "blade_overhead" },
})

local rising = defineStrike("rising", {
  arc = 60, swingMs = 350,
  window = { startMs = 90, endMs = 170 },
  view = { clip = "rising" }, body = { state = "blade_rising" },
})

local highStance = defineAttackMode("highStance", { label = "High" })
local lowStance = defineAttackMode("lowStance", {
  label = "Low",
  primary = { trigger = "press", recoveryMs = 500, steps = { rising } },
  clips = { view = { idle = { clip = "low_idle" } }, body = { idle = { state = "blade_low" } } },
})

local blade = defineEntity({
  canonicalName = "blade",
  components = {
    weapon = {
      resolution = "melee",
      damage = 30,
      range = 2.2,
      knockback = { speed = 3 },
      primary = { trigger = "press", recoveryMs = 700, steps = { slash, slash, overhead } },
      secondary = attackMode.cycle(),
      modes = { highStance, lowStance },
      viewmodel = "models/blade/view.gltf",
      clips = { view = { idle = { clip = "high_idle" } }, body = { idle = { state = "blade_high" } } },
    },
  },
})

local skills = defineStore("skills", {
  fury = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, network = "ownerPrivate" },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    --[[ movement, health, … ]]
    inventory = { loadout = { blade }, quickMelee = fists },
    weaponSpeed = { attack = read(skills.fury):plus(1) },
  },
})

local jab = defineStrike("jab", { arc = 90, reach = 2, damage = 8 })
local slam = defineStrike("slam", { arc = 140, reach = 3, damage = 14 })

local cock = defineStance("cock", { animation = "punch_windup", holdMs = { 400, 800 } })
local crouch = defineStance("crouch", { animation = "leap_windup", holdMs = 666 })

local jabAttack = defineAttack("jabAttack", {
  strike = jab, cooldownMs = 800,
  beginningStance = cock, release = { animation = "punch_strike" },
})
local leap = defineAttack("leap", {
  strike = slam, cooldownMs = 6000, queueRange = 50, standoffDistance = 1.5,
  beginningStance = crouch, release = { animation = "leap_strike", motion = "leap", speed = 14 },
})

local brute = defineEntity({
  canonicalName = "brute",
  components = {
    --[[ health, mesh, … ]]
    behavior = {
      initial = "chase",
      moveSpeed = 3,
      activities = { chase = { animation = "walk", motion = "chaseTarget" } },
      transitions = {
        chase = {
          { to = cock, when = brain.targetDistance:le(2) },
          { to = crouch, when = brain.targetDistance:le(50) },
        },
        cock = { { to = jabAttack }, { to = "chase", when = brain.targetDistance:gt(2) } },
        crouch = { { to = leap }, { to = "chase", when = brain.targetDistance:le(2) } },
      },
    },
  },
})

return defineMod({
  --[[ … ]]
  stores = { skills },
  entities = { blade, player, brute },
  input = {
    commands = {
      configureCommand("quick_melee", {
        label = "Melee", category = "COMBAT",
        keyboardMouse = { { input = "KeyV", activator = "press" } },
        gamepad = { { input = "right_shoulder", activator = "press" } },
      }),
      configureCommand("cycle_attack_mode_next", { gamepad = {} }),
    },
  },
})
```

## Pinned orderings
Acceptance rows cite these by id. "Start" is the tick a strike begins; ms are after the wielder's attack speed.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | The window's ticks | start; window 120 to 200 ms at 30, 60 and 240 Hz | The sweep runs on every tick whose span touches the window, the first and the last included, and on no other |
| P2 | A window that falls between ticks | window 3 to 5 ms at 60 Hz; the same strike at speed 10; a strike with no window | One sweep, on the tick that holds the window's start; a strike with no window sweeps on the start tick |
| P3 | A victim crosses the window | enters reach on the window's second tick; leaves before its first; stands in it throughout | Hit on the second tick; never hit; hit once, on the first |
| P4 | Two victims on one tick | near and far, both in reach and arc | Both hit, nearest first; the near one's impact policies settle before the far one's damage |
| P5 | One victim, many ticks | in reach on every tick of a five-tick window | One hit, on the first; the next strike of the combo may hit it again |
| P6 | Chain boundaries | press at `chain.startMs` less the buffer and one tick; inside the buffer; on the opening tick; on the last tick of `chain.endMs`; one tick later | Consumed; kept and started on the opening tick; started as the next strike; started as the next strike; started as the first strike if recovery ends within the buffer, else consumed |
| P7 | A combo's last strike | third strike of three ends; press | The first strike starts once `recoveryMs` from the third's start has passed |
| P8 | A stat change mid-combo | strike 1 starts at speed 1; speed becomes 2; strike 1's window and chain; strike 2 starts | Strike 1 keeps every tick it latched; strike 2 runs at 2 |
| P9 | A client's speed lags the host's | host speed 1 then 2, client starts at 1; host speed 2 then 1, client starts at 2, at once and two seconds later | Every swing is timed at the speed its start declared and admitted by cadence at that speed |
| P10 | A declared speed outside the range | client declares 30; declares 0.01 | Timed at 10; timed at 0.1 |
| P11 | A declaration ahead of its tick | client strikes on tick t; the declaration reaches the host before it resolves t; the host resolves t | Judged when t resolves: the arc by the yaw the client's command for t carried, reach and sight from the pawn resolved for t. A victim in the arc at t is hit though the attacker has since turned away |
| P12 | A declaration behind its tick | the client turns 54 degrees while nine commands wait; the host trims past t; the declaration stamped t arrives | Judged at once: the arc by the yaw the client's command for t carried, reach and sight from the live pawn. The victim is hit |
| P13 | The victim has moved | client struck a victim that has since run 6 m on the host; the declared point is in the attacker's reach and arc | Lands: the victim's pose is never compared |
| P14 | Repeated victim | two declarations for one swing name one victim; two records in one declaration do | One hit; the second is refused |
| P15 | A swing cut short | window open; switch, drop, death, a fire-blocking vault, or a hot reload of the weapon; later window ticks | Victims already struck stay struck; no later tick sweeps; a declaration stamped after the cut is refused, and one stamped before it that arrives after still lands; the combo resets |
| P16 | Declarations that arrive late | the host resolves the window's last tick; a declaration stamped inside the window arrives one second later; one stamped outside it; one stamped inside arrives after the shot's age budget | Lands; refused; refused |
| P17 | Quick melee over a reload | magazine reload half done; quick press; the swing ends | The reload is abandoned on the press tick with no progress kept; no reload resumes |
| P18 | Quick melee over a blocking reload | weapon with `blockDuringReload`; reload running; quick press | Consumed; the reload completes |
| P19 | Quick melee over a charge | charging; quick press; with `interruptedBy.quickMelee` false | The charge cancels with no shot and no debit, and the swing starts; with the key false the press is consumed |
| P20 | Quick melee and a switch | quick press while lowering; while raising, earlier than the buffer; while raising, inside it; on the raise's last tick | Consumed; consumed; kept, and started on the raise's last tick; started |
| P21 | Quick melee and the gun | quick swing live; fire pressed; the swing's live time ends; fire held | Fire is consumed while live; a held trigger fires on the first tick after it |
| P22 | Quick and primary on one tick | both pressed on a free tick | The quick swing starts; the primary press is consumed |
| P23 | An NPC swing's victims | chosen target in reach; an ally of the target also in reach; a same-faction NPC in reach under default rows | Target and ally hit once each; the same-faction NPC takes nothing and no event |
| P24 | The target steps away | clip moment arrives; the chosen target is past reach, or behind the NPC; a player bystander is in reach and arc; then the same with nobody in reach | The swing sweeps: the bystander is hit once, the target is not. With nobody in reach it strikes no one. The cooldown runs in both |
| P25 | An NPC flinch mid-window | span open; one victim struck; impact flinch; a second victim enters | The second is never struck; the first stays struck; the attack's cooldown runs |
| P26 | A repeating release | three passes, each with a span; one victim in reach throughout | Three hits, one per pass; the cooldown runs from the last |
| P27 | Speed on an NPC swing | release entered at speed 2; speed becomes 1 mid-clip | The span opens at its clip time over 2 and closes at its end over 2; the next entry runs at 1 |
| P28 | A clip changes under a weapon | a host descriptor reload points a strike's `view` at another clip of the loaded viewmodel, with a longer span; host and client are each mid-swing | Both swings are cut and both chains reset; the payload resends; the next swing uses the new numbers on both |
| P29 | Host and client hold different clips | client's `slash` clip is twice as long as the host's | Both end the swing and open the window on the host's ticks; the client's clip plays stretched |
| P30 | Reach across a pane, then a fence (S34) | NPC in reach of a player across a pane that passes sight and stops shots, no clip moment; then across a fence that passes shots | Pane: no swing, no damage, one hold counted. Fence: the swing starts and lands |
| P31 | Held, swung, held (S40) | one parent activity; held at the pane; the player steps into the open and a swing starts; held at the pane again | The parent counts two |
| P32 | A pane at a clip moment | release plays; at the moment the eye line to the target crosses the pane; a bystander stands in reach on the NPC's side; a second moment, same state | No swing at either moment and the bystander takes nothing; one hold counted per moment; the cooldown runs as for a whiff |
| P33 | Each attack's cooldown is its own | the brute's charge (5000 ms) swings, then its jab (800 ms) is offered; its leap (6000 ms) swings, then its slam is offered | The jab swings on its first clear tick, and the slam on its own; neither waits on the other attack's cooldown, and a second charge waits its 5000 ms |
| P34 | A strike beside a burst | an NPC's rifle burst is mid-way and its claw starts; then a multi-tick claw is mid-window and its burst starts | Both run to their ends: every shot of the burst leaves on its tick, and the claw sweeps every window tick |
| P35 | The target is gone mid-window | a five-tick window kills its chosen target on the first tick; a second player enters reach on the third; then the same with the target disconnecting; then the same with the target respawning on the second tick | The second player is hit on the third tick, once, in all three; the respawned target is not struck again by that swing; the cooldown runs from the start |
| P36 | Several declarations pending at once | one swing strikes A on tick t and B on tick t+1; both declarations reach the host before it resolves t; then the same with A's record refused | Each is judged at its own tick, and A and B are both hit. A's refusal leaves the shot open, and B is still hit |
| P37 | A kept press meets a cut | press inside the buffer; before the opening tick a fire-blocking vault, a death or a switch to a gun cuts the swing; the pawn is free again later than the buffer | No swing starts, and the gun does not fire |
| P38 | A pass that overlaps the last | three passes 150 ms apart, a point `hit`, window 0 to 200 ms; one victim in reach throughout | Each pass closes the last window and starts its own: three hits |
| P39 | A start already sent when its predecessor is refused | strike 2 is refused; strike 3's start left the client before the refusal arrived; then the same with no start in flight | Strike 3 is refused and retracted, and none of its declarations land; the next press runs the first strike on both. With none in flight, the next press runs the first strike on both |
| P40 | A better target mid-attack | an NPC engages A; during the tell, then during the release, then during the `recover` animation, B steps nearer and hurts it past its tolerance; once each for a swing, a gun burst and a telegraphed projectile | The attack stays on A to its end, and no burst or tell is cut; the first decide after it switches to B |
| P41 | The target is lost mid-attack | A disconnects during the tell; during a burst; B stands in reach | B is not taken up before the attack ends. The tell returns to its rest, and the burst ends, as today without a target |
| P42 | Two attacks overlap | a claw ends while the rifle burst runs on; B is the better target throughout | A is kept until the burst ends |
| P43 | One attack straight into the next | an NPC engages A; its recovery's exit row enters a second attack's tell, with no rest between; B is the better target from the first attack's release on; then the same row re-enters the first attack's tell | The NPC ranks targets between the two: the second attack's tell starts on B. A chain of attacks never carries one target past the attack that began on it |
| P44 | A teleport mid-window | a client's window is open as it crosses a teleporter that turns it 90 degrees; it strikes a victim ahead on the arrival tick, and another on the next tick of the same frame; each declaration arrives before its tick resolves, then after | All land: the kept yaw is turned into the pawn's teleport frame by its command's stamp, as a retained start's aim is. A knockback `direction` follows the turned yaw |
| P45 | A speed between thousandths | attack speed 1.1828; chain end 650 ms, 60 Hz; the client presses on its chain's last open tick | Both peers time the swing from the declared thousandths: the chain's last tick and every window tick are the same on both, and the start is admitted as the next strike |
| P46 | A stat change during a charge | press at speed 1; speed becomes 2 while charging; release | The strike runs at 1, the speed its start declared at the press, on both peers; the next strike runs at 2 |
| P47 | The target leaves before the moment | A disconnects after the release starts and before its clip moment; B stands in reach and arc; the same for a projectile attack | The swing starts at its moment and hits B once; the cooldown runs. The projectile attack fires nothing and whiffs into its cooldown |
| P48 | A stance changed mid-swing | a swing starts in the high stance; the low stance is selected before its window; a client joins before the swing ends; the swing ends; press | The swing keeps the high stance's strike to its end on host, owner, observer and joiner. All four then show the low pose, and the press runs the low stance's first strike after recovery |
| P49 | Speeds that change every tick | attack speed changes on each tick for two seconds; then attack and switch speed both do; then a weapon is picked up mid-run | One payload at once, then at most four a second, both speeds sharing one clock, ending on the last values; the pickup's payload goes at once |
| P50 | A target above | an NPC in its stance under a catwalk, a player 1 m away on the ground plane and 5 m up; then the player drops beside it; then, with the turn held and the release not begun, a player climbs out of range; then the same once a release timed by a clip moment has begun | No turn is taken and the stance holds; the swing starts on its first clear tick; the row closes, as leaving the range on the ground does today; the swing goes on and misses |
| P51 | A weapon switch between two weapons with modes | an observer sees a blade in its second mode; the pawn switches to a second weapon that applies its first; the snapshot that names the new weapon arrives before the presented tick reaches the switch; then the pawn switches back | The blade keeps its second mode's pose until the frame the mount changes, and the second weapon shows its first mode's pose from that frame. The blade returns in its second mode's pose. No frame draws one weapon in the other's mode |
| P52 | Quick melee and a stance change on one tick | a two-stance blade in hand with a `modeSwitchMs`, and a quick weapon that lists two modes; `quick_melee` and alt-fire pressed on one free tick; then `quick_melee` pressed again inside the blade's switch hold, once recovery allows; on a host and on a joined client | The quick swing starts and the blade changes stance, both on that tick. The second quick swing starts: the hold is the blade's alone. Both quick swings run the quick weapon's default mode, which no mode command changes |
| P53 | A stance changed and changed back inside a chain | strike 1 of three in the high stance; low, then high selected on separate ticks before its chain ends; press inside the chain; on a host and on a joined client | The chain ended at the first change: the press waits for recovery, and what it starts is the high stance's first strike, on both peers. Two selections on one tick that end in the high stance change nothing, and the chain stands |

## Not verified
- That a declaration always reaches the host before the host resolves its tick in steady state. The own-tick rule holds either way.
- Whether a headless run preloads viewmodels. The `strikes` rows and a host-timed strike need their clips there.
- That a relevant command with no input is listed in the controls panel today. The comment on `MIN_SLOTS` (`controls_panel.rs`) says an unbound command still offers binding slots; no test was read.
- Whether a weapon attack's later `repeat` pass is gated by the weapon's own recovery today.
- Payload growth from strike rows and the quick slot; the working estimate is 1 to 2 KB.
- NPC window ticks on the idle tier, between decide ticks.
