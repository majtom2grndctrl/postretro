# C — wire, host, client, observer presentation

HEAD d2d8949e. Read-only source and git reading; nothing built or run. Paths are under `crates/` unless they start with `context/`.
Short names: `net/`=net/src, `nc/`=netcode/src, `pr/`=postretro/src, `sim/`=sim/src. A `~` line is a few lines off at worst; grep the symbol.

## 1. Verdict table

| # | Claim (source) | Verdict | Evidence / current fact | Supports |
|---|---|---|---|---|
| 1 | `WIRE_VERSION` 48, `SNAPSHOT_VERSION` 30 "at read" (index Wire format; research Wire) | **STALE** | 51 (net/handshake.rs:85) and 32 (net/wire.rs:425). E21 lands **52 / 33**. The stat-driven brief already took 51 (switch-declaration durations, snapshot held at 32). | Wire format (numbers only; the rule "+1 each" HOLDS) |
| 2 | Tuning epoch 20 (research) | **STALE** | 22 (combat-model/src/carried_loadout.rs:133). "Epoch stays" still HOLDS: `clips` is not in the payload. | Wire format |
| 3 | No message variant → application protocol stays | HOLDS | `PROTOCOL_ID` "PRLH" (net/handshake.rs:23). Layout-only changes have moved only `WIRE_VERSION` (wire 47 moved the protocol because it appended a message; context/lib/networking.md §Version gates, ~:1500-1513). | Wire format |
| 4 | Pawn record = transform, `PlayerMovementState`, `WireMeshAnimationState{current_state}`, flagged `active_weapon_archetype`; NPC `npc_equipment`; on FullBaseline and Delta | HOLDS, incomplete | net/wire.rs RawEntityRecord :453, weapon :510-514, npc :519-521; typed FullBaseline :617, Delta :638; net/wire/components.rs:380. New since the brief: `rays_pass` :526, `takes_up_space` :529 on every record. | Action record |
| 5 | An action on a non-pawn class is refused "as misplaced active-weapon metadata is" | HOLDS (precedent exists) | `MalformedActiveWeaponMetadata` net/wire.rs:740, `ActiveWeaponMetadataWithoutMovement` :744, `validate_active_weapon_metadata` net/wire/records.rs ~:245-270. The test is "carries a `PlayerMovementState` payload", not class; NPC equipment is the class-based one (nc/client/attachments.rs:125). | Acceptance, Wire |
| 6 | Host runs no `Raising` for a client's pawn; `PendingLower`/`RaiseGate` hold the mirror | HOLDS | nc/host_switch_timing.rs:15-33, `repoint` :199. | Action record |
| 7 | "`PendingLower` and `RaiseGate` … hold what the host knows of a remote switch" (Path) | **HOLDS, insufficient** | They hold **client** ticks only. No host tick for the lower's start or the repoint exists anywhere. The record filler must add it (§3b). | Path |
| 8 | After the stat-driven brief the host has the declared lower and raise | HOLDS | `ClientSwitchDeclaration.{lower_ms,raise_ms}`, clamped to `MAX_EQUIP_MS` (host_switch_timing.rs ~:275). | Action record |
| 9 | `Lowering` never exits on expiry; a remote pawn holds until its repoint | HOLDS | sim/sim/weapon_stage/state.rs:45, :351-369. | Action record |
| 10 | Fire cancels `ShellLoading`, not `Reloading` | HOLDS | state.rs:45; on the host only through `advance_weapon_activation_with_shell_preemption` (sim/weapon/execution.rs:264): immediate-first-shot, uncharged, resources accepted, no cooldown. Otherwise `InitiationRejected`. | Local/client rules |
| 11 | Record says nothing today of reload/lower/raise; archetype flip is the only trace | HOLDS | nc/replication/capture.rs ~:117, ~:256. | Action record |
| 12 | Snapshots leave every second tick | HOLDS | nc/host.rs:24,31. | – |
| 13 | Client applies a pawn's archetype and mount on receipt; NPC equipment is queued | HOLDS | nc/client/attachments.rs:51 → nc/snapshot_apply.rs:234; NPC :259 and nc/lib.rs:1980. | Placing a recorded action |
| 14 | A client's own body mounts the replicated weapon | HOLDS | `apply_local_weapon_attachments` nc/weapon_mounts.rs ~:254. | Local body row |
| 15 | Cue is reliable, stamped with host tick, skips the owner, no late-join replay | HOLDS | net/wire.rs:275-292; nc/weapon_cues.rs:130, :147, :271. The *client* holds cues to their tick (nc/client.rs:964, :985). | Another-pawn row |
| 16 | A cue names no weapon | HOLDS | `WeaponCue` net/wire.rs:281-292. | Non-goal |
| 17 | `ReplicatedWeaponProjection` is owner-private, per slot, no duration | HOLDS | sim/weapon/client_pull.rs:12, :24, :74. Also carries `overheat_at`, `overheated`, `cell_capacity`. | Action record |
| 18 | "Local view, connected client: … the record, about one round trip late" | HOLDS | Client never predicts reload (sim/weapon/activation_prediction.rs:81). | Decision |
| 19 | "predicted shots, never a reconcile replay" | HOLDS | Replay is movement only (pr/frame_loop/mod.rs ~:628-634). | Decision |
| 20 | "On the owning client, the reliable switch and activation outcomes settle whether a cut was accepted; the acked command tick does not" (Path) | HOLDS for **whether**, not for **which shell** | Accept/refuse is always sent for an applied declaration (host_switch_timing.rs:85). No outcome carries a host tick (net/wire.rs:1048-1077). See §2.1. | Decision (final cut) |
| 21 | "a shot cut" is learnable from the accept | HOLDS, needs wiring | `ActivationRecords::outcome` returns **`None`** on `InitiationAccepted` (pr/client_weapon/reconcile.rs:150-156), so the app never sees it today. | Path |
| 22 | Host plays a remote pawn's reload edges at that pawn, unfiltered | HOLDS | `tick_events.reload` via `append_tick_weapon_script_events` pr/frame_loop/mod.rs:1190. | Reload keys |
| 23 | "On the host: that pawn's shot events" | HOLDS, **untimed** | Shot events reach the per-frame `pending_weapon_script_events` with no tick (frame_loop:1190). The clip needs a per-tick stamped queue. | Host seat row |
| 24 | Client derives NPC rate from its own descriptor | HOLDS | nc/client/remote_presentation.rs:537, sites :176, :252. | NPC wield |
| 25 | `enemy_presentation.rs` already holds a mount change to the presented tick; pawns need the same | HOLDS, **not reusable as is** | `take_due` drops older due values (:73) and dedupes equal ones (:39). P28 "in order", P26 history and per-pawn ticks need more (§3g). | Path |
| 26 | Placing uses "the tick it presents that pawn on" | HOLDS | Client `presented_state_tick` nc/client/remote_presentation.rs:773; host `presented_client_pawn_state_tick` nc/host_presentation.rs:342. **Units differ by one from record/cue stamps on the host seat** (§3f). | Placing a recorded action |
| 27 | Co-op rows run on the `coop--host-switch-timing` harness | HOLDS, **with gaps** | pr/host_activations/conditioned_tests.rs + dir. Uses the real `host_replicate`, but no render clock, cues, mount queue or host-seat presentation (§3i). | Acceptance |
| 28 | Death/downed/respawn cancels an activation only | not re-verified here | UNVERIFIED in this area (weapon-state area). | Lifecycle |
| 29 | Doc markers "decided, not yet built" at the listed places | HOLDS | networking.md:375, :703; entity_model.md:60 (muzzle list), :69, :71, :367; rendering_pipeline.md:1447; resource_management.md:572; audio.md:113 (mid-paragraph). `entity_model.md:60` is **not** named as such in "At landing". | Landing |
| 30 | `loop`/`collect`/sampling facts | out of area | – | – |

Branches: every remote branch is at wire 51 / snapshot 32 / epoch 22, except `claude/exciting-sagan-0vypvy` (older, wire 50). None bumps past main. I could not see open PRs, only branches. `context/plans/ready/E16--melee/index.md:375` plans the next bump *after* this one.

## 2. False or shaky Decision premises

**No Decision premise is false.** One is not implementable from what the messages say today, and three need a pinned reading.

**2.1 Shaky.** "A cut the host accepts, by a switch or by a shot that cancels a shell, is final: neither the record it cut **nor a shell the host began before it processed that input** restarts the clip."
- The first half is easy (same start tick). The second needs "did shell n+1 begin before the host processed my input?". No accept carries a host tick: `InitiationAccepted{token,weapon}` (net/wire.rs:1050), `ServerSwitchAccepted{declaration_id,slot}` (net/wire.rs:1255). Accepts ride reliable Input and records ride unreliable snapshots, so arrival order proves nothing. The brief itself lists this as "Not verified".
- *Switch cut:* solvable with existing data. A stale reload record names the **outgoing** weapon, and the P30 rule (record weapon ≠ weapon in hand → nothing shows) hides it. It resurfaces only on a switch *back* to that weapon with a stale snapshot still arriving.
- *Shot cut of a shell:* same weapon, so P30 does not help. Existing data gives an inference: the host never starts a reload without a press, and a cancelled per-shell reload needs a fresh press. So after an accepted shot at command tick f, treat every reload record on that weapon as cut until the client has made a newer reload press r > f **and** the carrying snapshot's `last_processed_client_tick` ≥ r. Residual gap: the acked tick runs ahead of an input held in a lane (`nc/command_queue/switch_lane.rs`), so a stale shell record can slip through when r is acked but unapplied.
- **Recommendation:** add a host tick (snapshot-stamp units) to `InitiationAccepted` and `ServerSwitchAccepted`. Rule: a record with `start < accept.tick` is cut, one with `start >= accept.tick` plays. It is a layout change under the `WIRE_VERSION` bump E21 already takes. No variant, no protocol change. It does add wire surface the brief's "Wire format" does not list, so the orchestrator should record it as a deviation or ask.

**2.2 Needs a pin.** "a predicted switch, or a shot that cancels a shell, outranks the reload record from the press **until the host accepts or refuses that input**" (P25).
- Every *applied* switch is answered. A start that is dropped at intake or cleared by demotion/level unload gets no outcome. Pending cuts must therefore also clear on level install, pawn change and participation change, and should carry an age bound. `ActivationRecords` already caps at 64 and ages only *terminal* records (reconcile.rs:46).

**2.3 Needs a pin.** "the start tick in the unit of the snapshot's server tick".
- In-tick counter c → snapshot/cue stamp **c+2** (`observer_cue_tick`, nc/host.rs:40; pr/main.rs:4966). The host seat's `presented_client_pawn_*_tick` returns **c+1** for the pose of tick c (nc/host_presentation.rs:318-358), although its doc says "snapshot-stamp units". Comparing them directly presents every host-seat action, mount and shot one tick late.

**2.4 Needs a pin.** "it is state … a cleared record ends the action" on the owning client.
- The owner receives metadata-only deltas (cursor resends) with **no components**. `maybe_surface_active_weapon_attachment` returns early without a `PlayerMovementState` payload (nc/client/attachments.rs:60-65). The action must use the same guard, or a cursor resend reads as "cleared" and ends the clip.

## 3. Seam map

### (a) Wire
- Add beside `active_weapon_archetype` in: `RawEntityRecord` (net/wire.rs:453), typed `EntityRecord` (:592) and its conversions, net/wire/records.rs (FullBaseline :16-29, Delta :42-56, despawn :74-75 → `MetadataOnDespawn`), new error variants beside :740-744.
- Host tracker: `EntitySnapshot` net/replication.rs ~:90, `EntityState` ~:153. **net/replication/ingest.rs has four sites:** the equality guard, the unchanged arm, the changed arm, the insert arm. Miss the guard and a new action never mints a baseline, so it is lost or never resent.
- net/replication/encode.rs: despawn literal ~:95-125; recipient metadata ~:352-430 (weapon metadata only when the record carries movement).
- Exhaustive literals to touch: about 40 files name `active_weapon_archetype:`. Heaviest: nc/client.rs 19, net/wire.rs 15, nc/remote_materialize.rs 11, net/replication/encode.rs 8, net/replication.rs 7, nc/lib.rs 7. `WireMeshAnimationState {` literals: ai/src/ai_tests.rs 2, net/wire.rs 3, nc/client.rs 1, nc/client/enemy_presentation_tests.rs 1, nc/enemy_replication_harness_test.rs 1, capture.rs :201.
- `WireMeshAnimationState` derives **`Eq`** (components.rs:380); an `f32` scale breaks it. Dirty detection is value equality, so a NaN scale would mint a baseline every tick: sanitise on the host. Client clamp: `WEAPON_SPEED_RANGE = (0.1, 10.0)` (foundation/src/data_descriptors/types/combat/weapon_speed.rs:12). nc/lib.rs:940 returns `true` for this payload in a finiteness check. Per Acceptance a bad scale must be **clamped, not refused**, so leave that arm and clamp where applied.
- **Tests that pin exact versions and will fail:** net/handshake.rs:1845-1846 (`== 51`, `== 32`), nc/state_slots/defense_slots_test.rs:212 (`== 51`). The rest are `>=`/`>`. xtask/src/surface_gates.rs:365 compares to `main` but is `#[ignore]`. Add a `PRE_ACTION_*` pair in the style of handshake.rs:1434, :1460.
- Docs: append one paragraph at the end of networking.md §Version gates (~:1513).

### (b) Host mirror and record filler
`nc/host_switch_timing.rs` flow, all under `HostSwitchTiming{lower, raise, deferred_begin}` (:29; `Debug, Default`, not `Copy`):

| Case | What happens | Record |
|---|---|---|
| Normal begin | `apply`: `repoint_tick = client_tick + steps − 1`; `begin_wieldable_lower(outgoing, lower_ms)` | `putAway`, start = this host tick, duration `lower_ms` |
| Reload completes this tick | `deferred_begin`; lower begins after the machine, same tick (sim/sim/mod.rs:322) | same start tick |
| Re-target mid-lower | predecessor refused; **`repoint_tick` kept**, new declaration (its `raise_ms`) taken; `begin_wieldable_lower` is called again but retains the running timer (sim/sim/weapon_stage.rs:32) | keeps the first start and duration: read the component's `state_total_ms`, never the new `declaration.lower_ms` |
| Repoint | active slot set, `RaiseGate{repoint_tick, fire_tick}`, accept sent **here** | `draw`, start = this host tick, duration declared `raise_ms`, until resolved client cursor reaches `fire_tick` |
| Same slot | accepted, nothing changes | unchanged |
| `Resync` | immediate repoint, `raise=None`, activation cancelled | none (then the new weapon's own reload, if any) |
| Refused | `refuse` (:101) may clear a running raise; `abandon` (:122) ends the lower | clears. A refusal at the begin leaves the reload running; one after the lower began (re-target refused, target lost) does not bring it back, since beginning the lower abandoned it |
| Drop / pickup | `repair` (:137), before commands and in `host_settle_switches` (:449) | clears / new weapon |
| 0 ms lower | `wieldable_equip_ticks(0) = 1` (sim/sim/reload.rs:122), so the repoint is the same client tick, but the lower can still park behind older lanes | record nothing (0 ms) |

- The raise gate is **never cleared on expiry**. Compare `HostCommandQueues::resolved_cursor(client)` (nc/command_queue.rs:1015) with `fire_tick`. A stalled client therefore holds the draw record past its duration; clients hold the last frame, which matches the brief.
- Suggested storage: `{lower_began, lower_ms, raise_began, raise_ms}` in snapshot-stamp units. `apply`/`repoint` have no host tick. Either thread one into `host_resolve_remote_commands_with_switches` (:394, called pr/main.rs:5356) or let the filler detect the transition once per tick. `ClientCommandState.host_tick` (nc/command_queue.rs ~:230) is a per-client counter, **not** the snapshot tick.
- Reload for any pawn, and the host pawn's own lower/raise: from `WeaponComponent.state`. Start = now − elapsed. **Back-derive, don't latch on activation:** a holstered reload keeps a paused timer (P33). Precedence: lower, then open raise gate, then reload.
- **Fill per fixed tick**, after `host_settle_switches` (frame_loop:1113) and player events (:1146), beside `host_record_client_pawn_poses` (:1230), before `host_advance_fixed_sim_tick` (:1241). Per-frame filling is wrong: a catch-up frame runs several ticks per `host_replicate`. Make it one netcode function so the harness can call it. Capture reads the stored value.
- **P30 trap:** `prepare_remote_pawn_command` (pr/main.rs:5457) uses the **command's `firing_slot`**, not the host's active slot. If the client holds B while the host's active slot is A, a reload press reloads **B**. The record must describe the host's *active* weapon, since it is valid only beside `active_weapon_archetype`; when the resync lands, B's record appears with a back-derived start.

### (c) Owning client
Per-frame order (pr/main.rs:3725 `net_poll_and_apply`): Control/Input drain → switch outcomes (:4413) → activation outcomes (:4422) → snapshots → then fixed ticks: `client_equip_tick` (frame_loop:646) → `predict_client_weapon_command` (:673) → remote sampling (:1286) → cue release (:1287) → weapon edges (:1307). **An outcome that arrives in the same frame as a record is applied first.**

| Row | Distinguishable today? | By what |
|---|---|---|
| P9 accept | Switch: yes. Shot cutting a shell: only with the §2.1 rule or tick | accept is matched by token/declaration id; `InitiationAccepted` must stop returning `None` |
| P25 pending | Yes | `has_pending_switch_declarations` (nc/client_switch.rs:91) / live activation record with no outcome |
| P10 refused while lowering | Yes | `CurrentSwitchResolution::Refused{rollback_slot,…}` with the local weapon still `Lowering` |
| P27 refused after repoint | Yes | same, with the local active slot already the target |
| P23 shots in a magazine reload | Yes | `InitiationRejected` per shot; the client knows the reload style locally, so a magazine record is never cut by a shot at all |
| P23 refused switch (`blockDuringReload`) | Yes | `Refused` |
| P30 | Yes | record's archetype ≠ weapon in hand. Two slots with the **same archetype** need `ReplicatedWeaponProjection::agreed_slot` |

- "Is this shot a cut?" = the client's displayed action is a per-shell reload on that weapon, **or** the client has no record yet and the weapon is per-shell (P25: "a reload record that first arrives in that time"). Treat every shot on a per-shell weapon as a pending cut until answered.
- A superseded declaration resolves to `None` (client_switch.rs:116-160): only the newest in the chain changes the view. Active-slot resync declarations use the same chain; exclude them from "cuts".
- **HUD meter:** `player.reloadProgress` is projected by `TimedSlotTargets` (nc/state_slots/timed_slot_targets.rs), on a private `timeline: Option<f64>` (:27, :90-106) slewed toward `estimated_server_tick − rtt/2`, hold cap 16 ticks (:15). The procedural dip uses a **different** clock, `HostReloadClock` (pr/viewmodel/motion/host_reload_clock.rs), paced by a measured rate. For "meter ends with the clip or the dip", expose that `timeline` and place record, clip and dip on it. Advancing the clip by frame dt from receipt will drift from the meter.
- Before the record existed the dip had no duration; with a record it should stop estimating.

### (d) Ordering an outcome against a shell
See §2.1. Recommended: host tick on the two accepts.

### (e, f) Clocks
- **Client:** `client_sample_interpolation` nc/lib.rs:1918. Until time sync's first echo, `estimated_server_tick()` is `None`: enemy states all apply, poses hold. After that the clock snaps once, then slews and never rewinds. Per pawn: `presented_state_tick(entity)` (remote_presentation.rs:773), `None` for the local pawn, unsampled pawns and before the clock. `None` = the brief's "measure from the carrying snapshot".
- **Host seat:** delay 2 ticks; `present_client_pawns` runs late (frame_loop:1769), after serialization, and poses are restored at :455. Mount and clip changes must be applied there or just before it, and must not leak into authoritative reads. Capture reads inventory, not the mesh, so a delayed mount does not reach the wire.
- **Phase:** a timer begun on tick T has already elapsed one dt at the end of T. For all three kinds, elapsed at presented stamp p = `(p − start + 1)·dt`. P29's "begins T, ends T+29" at 500 ms/60 Hz agrees.
- Snapshot stamps have one parity, so an archetype flip can carry a stamp one tick after the true repoint, more after loss. When a `draw` record rides along, use **its start tick** for the mount change, or `draw` starts a tick before the mount. With raise 0, resync or drop an observer has snapshot-tick precision only; the host seat knows the exact tick.
- **Cues:** `release_observer_weapon_cues` nc/client.rs:985 presents at render tick ≥ cue tick; early before the clock, when the shot hits the local pawn, or on store overflow. `ObserverWeaponCueDelivery` (nc/weapon_cues.rs:290) **drops the cue's `tick`**; add it, since P8, P20 and P26 all compare it.
- Cue release (:1287) must run **after** the pawn mount/action queue has been drained for the frame.
- **Host-seat shots:** stamp each remote shot event with `observer_cue_tick(counter)` in the tick loop and hold it to the pawn's presented tick; leave the sound immediate. pr/model_glow also reads these events immediately.

### (g) Mounts
- Sole writer: `update_weapon_mount_attachments` nc/weapon_mounts.rs:42. Callers: `synchronize_weapon_owner_attachments` :185 (host; pr/main.rs:4886, once per frame in `net_serialize_and_send`, so several switches in one frame **coalesce to the last**), `synchronize_weapon_attachment_for_pawn` :215 (single player), `apply_local_weapon_attachments` ~:254, nc/snapshot_apply.rs:234.
- `WeaponOwners.attachment_dirty` (nc/command_queue.rs:114) is a set with no tick and no weapon. The host-seat queue needs `(tick, archetype)` pushed per tick, in the filler.
- Client: `maybe_surface_active_weapon_attachment` takes no server tick; pass it from nc/client.rs:1608 and :1738.
- Pawn queue requirements beyond `TickQueue`: per-pawn presented tick; ordered delivery of two changes due together (P28); a short **history** of `(tick, archetype)` after presentation, for cues older than the drawn weapon (P26); clearing on unload, forget and pawn change (`EnemyPresentation::clear` :123, `forget` :130, `forget_enemy` :330).
- `local_active_weapon_archetype` (nc/client.rs:1074) and `observed_active_weapon_archetype` (:1083) are receipt-time values. Harness selection asserts use the latter; keep it receipt-time and add a presented one.
- Readers that will see the delay: pr/scripting/frame_systems mesh_render.rs, ghost_render.rs, model_glow (`weapon_in_hand` in shots.rs takes the drawn attachment). For glow the delay *improves* attribution of on-time cues.

### (h) NPC rate scale
- Multiply the resolved `stride_playback_target` in **both** twins: sim/sim/pose_inputs.rs ~:150 (`update_brain_animation_playback_rates`) and nc/client/remote_presentation.rs:537.
- **Trap 1:** the client twin returns early when `remote_enemy_walk_playback` has no entry. `remote_enemy_stride_reference` (nc/snapshot_apply.rs:329) gives `None` for an NPC with no strided state and no fixed `playbackRate`. Such an NPC would silently ignore the scale.
- **Trap 2:** the state queue is `TickQueue<String>`: an equal name is dropped, so a scale-only change is lost. Queue `{state, scale}`; `Queued` derives `Eq`.
- **Trap 3:** late join and pre-clock paths carry a bare name too: `defer_initial_enemy_state` :200, `apply_all_enemy_states` :232, `queue_correction` nc/client.rs:313, `apply_mesh_animation_state` :3013.
- Order is right already: due state applies at remote_presentation.rs:161, the rate at :176.

### (i) Harness
- pr/host_activations/conditioned_tests.rs (`Fixture`) and `conditioned_tests/`. Constructors in switch_timing_fixture.rs: `with_switch_timing(lower, raise, link)` :105, `with_slot_timings` :129, `with_switch_setup` :156, `with_host_timed_apart` :210, `seed_origin_reload` :632. Links: `LinkConfig::perfect()`, `mandated_link()`, and the lossy set in switch_timing_reload_dip.rs.
- Runs the shipped `host_replicate` through `publish_receive_snapshots` (receive_alternate.rs:582). **A third peer is supported**: `attach_conditioned_observer` :265, `receive_switch_observer` :451.
- **Missing, to be added:** observer render clock (drive `client_sample_interpolation_at`, nc/lib.rs:2002), cue publish and release, host-seat pose recording/presentation, `synchronize_weapon_owner_attachments`, the record filler call. It stamps `self.tick` directly rather than `counter+2`: stamp the filler to match.
- Late join: the observer attaches at setup. I found no helper that attaches a peer mid-run; late_join.rs is about the *owner's* late tuning, and life_states/late_baseline_tests.rs:13 is the nearest model.

### (j) See-through, glow, heat
- Records gained only `rays_pass` and `takes_up_space`. No glow or heat rides the wire. `MeshAttachment` now names its weapon; glow and visual heat key on (holder, weapon) and on the drawn attachments. No see-through code reads pawn records.

### Gates
- Allocation counters: nc/lib.rs:129, nc/rider_rebase_tests.rs:375, nc/client_tuning_install_tests.rs:621, pr/model_glow_tests.rs:654. Queues and filler must not allocate on an unchanged tick (`String` archetypes: compare before cloning).
- xtask stance_gates.rs greps net/ and netcode/ for forbidden behaviour-draw identifiers.
- `NetEndpoint::Host` is destructured in ~25 places in pr/main.rs; most use `..`.

## 4. Unknowns (UNVERIFIED)
- P30's exact path (which weapon the host reloads while slots disagree) is read, not run. Write that test first.
- Open pull requests: only branches were visible.
- No mid-run third-peer join helper found; absence is by grep only.
- Death/downed/respawn effect on weapon state: left to the weapon-state area.
- The size of the §2.1 residual gap on a real lossy link: not measured.
