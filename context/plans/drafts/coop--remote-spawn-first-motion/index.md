# coop--remote-spawn-first-motion

Brief · compact · reads: `context/lib/networking.md` §Snapshot envelope, §Current contract (Join baseline budget), §Version gates, §Testing the conditioned link · `context/lib/entity_model.md` §5 · read at 545ac7ad

## Problem
Owner playtest, from a connected client seat. Basis: observed defect. When another player fires a projectile, the client sees it appear ahead of the shooter's drawn muzzle. It sits still for about 40–250 ms, scaling with round trip, then flies, often with a forward lurch. Cause: the host sends no record for a new entity until the client acks its first baseline, and the client draws that single sample at once, though its tick is ahead of the render tick. Every mid-session spawn has this shape; projectiles show it most. When done, a remote entity spawned mid-session on a connected client first appears when the render tick reaches its first update, so a projectile leaves the shooter's drawn muzzle. It moves continuously from that frame, also when its first record is lost. The host seat and single-player are unchanged.

## Decisions
- **A changed in-flight entity is resent as a full baseline.** While its first baseline awaits acknowledgement, each snapshot after the entity's baseline id moves carries its current state as a `FullBaseline`. It is not resent again until its baseline id moves again. A full baseline updates a mapped entity in place and spawns an unmapped one, so a resend also heals a lost first record.
- **An unchanged in-flight entity is never resent.** This keeps the purpose of `plans/done/coop--networked-by-default` Decision 10: a static backlog window is not re-sent every round trip. Promotion rewrites "A sent baseline stays in flight until acknowledged" (networking.md §Join baseline budget) to name unchanged baselines.
- **No freeze replaces the lossy-link bound.** `plans/done/coop--lossy-link-delivery` P15 accepted a new entity frozen until its first delta and bounded only what a lost ack adds. This brief removes the freeze.
- **Resends never wait on the join budget.** The budget paces first sends of pending backlog, and deltas and forced refreshes already skip it. A resend costs what the entity's delta costs once acked, since both record kinds share one payload path.
- **A late-mapped remote entity presents from its first sample's tick.** An interpolated remote entity first mapped after its participation epoch's first accepted snapshot presents nothing until the render tick reaches its first sample's tick, then emerges at that pose. It stays mapped meanwhile; only drawing waits. A projectile thus leaves the delayed shooter's muzzle. Join backlog admitted later pops in up to one interpolation delay later than today, the delay every remote already carries.
- **A participation epoch's first snapshot presents at once.** Entities the first accepted snapshot of a participation epoch maps keep today's held baseline pose, on first join, relevel and re-promotion alike. Time sync survives level change and must, for `E25--map-transitions` U4's predicted seamless crossing; gating a whole new level would pop the next map's seam placements in after the swap.
- **An entity retired before it presents never draws.** Tombstones still apply on receipt. A projectile whose contact tombstone lands while it is hidden shows only its impact flash, at its last received pose. The host retains a terminal projectile pose until acknowledged, so that is its contact pose whenever it arrived.
- **Emergence and flash measure received poses.** An entity emerges at the pose sampled at the render tick from what the client received, never a back-filled spawn pose; under a lost first record that is one snapshot of travel further along.
- **Scope is every mid-session spawn.** Owner decision: projectiles, enemies, remote pawns. The local pawn, movers and bound presentation entities sit outside the presentation gate and keep today's presentation, but take resends like any entity. A resent own-pawn baseline reconciles as a delta would.
- **Placement.** Resend policy is host replication encode in `postretro-net`. The presentation gate is client sampling in `postretro-netcode`. Records keep their existing kinds and layout, so `WIRE_VERSION` and `SNAPSHOT_VERSION` hold (networking.md §Version gates).
- **Non-goals.**
  - Host-seat muzzle lead. The host draws a client's shot from the live eye while the avatar runs `PRESENTATION_DELAY_TICKS` behind: a lead, not a freeze, and not what the owner saw.
  - Observer fire-cue timing. The cue sound plays on arrival, ahead of the delayed visual, as it already does against the delayed avatar.
  - Presenting despawns at the render tick. A drawn flight can vanish short of its contact today, and this brief leaves that timing unchanged. Fixing it needs the contact pose on the tombstone and deferred retirement: a follow-up brief.
  - The shooter's own predicted flight. The host never sends a shooter its own projectile, so neither half reaches it.

## Acceptance

### Automated
Motion before acknowledgement (host replication unit tests unless noted):
- [ ] An entity whose first baseline is unacknowledged and that moves appears in the next snapshot at its current state. One that does not move appears in no snapshot until acknowledgement or repair.
- [ ] With the first-baseline snapshot lost and no acknowledgement yet, a moving entity spawns on the client from its next resend (client replication apply).
- [ ] An entity that changes every snapshot leaves flight on the first acknowledgement of any of its sends, even while newer resends are unacknowledged: the next snapshot carries a Delta from the acknowledged baseline (research O2). A resend that overtakes the original spawns the entity and closes its flight the same way (O3).
- [ ] A moving new entity has no frozen snapshot under a single lost acknowledgement, nor under a reordered baseline snapshot with a split acknowledgement; the reordered run asserts its baseline snapshot arrived after a newer one.
- [ ] Resends do not count against the join budget: a snapshot carrying them admits the same pending first sends as one without.
- [ ] A resend carries the same components, metadata, projectile presentation and binding as the delta the same entity state produces once acknowledged. The two records differ only in record kind and baseline id fields.
- [ ] Regression guard: `coop--networked-by-default` AC 13 still holds for its bound-presentation fixture: budget respected, static backlog never re-sent.
- [ ] A bound presentation record and a mover whose state changes while their first baseline is in flight take the resend in place: same binding, no respawn, acked like any record.
- [ ] Once acknowledged, the entity returns to one delta per change, with no duplicate record in any snapshot.
- [ ] A connecting client's own pawn that moves during its first round trip takes resends; each reconciles in place, with no second arming, no camera cut and no command-ring clear.
- [ ] `WIRE_VERSION` and `SNAPSHOT_VERSION` equal their values at 545ac7ad, and no record kind or field is added.

Presentation from spawn (conditioned-link harness sampling through the production render clock, host spawns a constant-velocity projectile, fixed ~100 ms round trip with no jitter or random loss, acknowledgements delayed by the link):
- [ ] The observer draws nothing for the projectile on any frame whose render tick precedes its first sample's tick.
- [ ] While hidden, the projectile contributes no body, no trail particle and no dynamic light, and a hidden enemy shows no status presentation; each starts on its emergence frame (research O6).
- [ ] On the first frame the render tick reaches it, the projectile draws within one server tick of travel of its spawn pose (its first sample's pose).
- [ ] When the render tick passes the first sample's tick by more than a frame, the entity emerges at its pose sampled at the render tick (research O7).
- [ ] From that frame to contact, presented position advances on every rendered frame, and no frame's step exceeds twice the median step.
- [ ] With the first-baseline snapshot dropped: hidden until the render tick reaches the first resend's tick, then drawn at that resend's pose and continuous to contact, with no second stall (research O4).
- [ ] A mid-session enemy spawn on a moving path meets the same hidden-then-continuous rows.
- [ ] A remote pawn first mapped mid-session (a second client joining) meets the same hidden-then-continuous rows, and its capsule and locomotion presentation start on its emergence frame.
- [ ] A projectile whose contact tombstone arrives while it is hidden never draws a body and shows its impact flash at its last received pose: the newest resend it received, never its first sample when a later one arrived (research O5).
- [ ] Entities the first accepted snapshot of a participation epoch maps draw at their baseline pose from their first frame, on first join and after a relevel alike, though the render clock already names a tick at relevel (research O1).
- [ ] The presentation gate holds no entry for an entity once it presents, retires or loses its mapping, and none survives level unload or demotion (testing_guide.md §Resource bounds).
- [ ] In the horde run, no per-client snapshot's full encoded envelope exceeds the transport's per-tick allowance; the report names the measured peak beside it.

### Manual
- [ ] Client seat, dev lag proxy at 100 ms, then the 45/60/5 preset, then Off: a teammate's and the host's slow projectile emerge at the drawn muzzle and fly with no pause or lurch.
- [ ] Host seat watching a client's shot: unchanged.
- [ ] Joining mid-fight under the 45/60/5 preset: no world entity blinks out at reveal, and later backlog appears without a frozen pose.
- [ ] Measure and report: per-client snapshot bytes before and after, with a horde of projectiles spawned under the 45/60/5 preset.

## Path
- Host: the skip in `ServerReplication::encode_for_client_with_sequence` (`crates/net/src/replication/encode.rs`). Compare `EntityState::baseline_id` with `BaselineFlight::sent_baseline_id`; on resend emit `entity_record(.., None)`. Keep the flight's `sent_sequence` at its first send: any acked baseline for the entity should end the flight (research §Flight closing).
- Client: the gate's seat is `ClientReplication::sample_into_registry`. Today a mapped entity with no pose still draws at its spawn Transform, and no registry visibility exists, so the gate needs real hiding across every reader (research O6). Production sampling and the test-only `client_sample_interpolation_at` must agree on when the clock is named (O1).
- Tests whose assertion changes: `join_budget_flight_waits_for_qualifying_sequence_then_repends_latest_after_loss`, `join_budget_older_baseline_ack_cannot_hide_newer_state_or_release_newer_flight`, `lost_ack_delays_a_new_entitys_first_delta_by_at_most_one_snapshot`, `reordered_baseline_with_a_lost_ack_sends_the_baseline_once` (ignored finding; becomes a passing no-freeze test), and `conditioned_link_delivers_and_materializes_enemy_before_spawn_windup_expires`. The lossy-link pair measures frozen snapshots, never record kinds. The interpolation hold tests pin the buffer contract and stay.
- Harness: projectile presentation tests ack synchronously (`ack_current_entity_baseline`), and the relay harness does not sample remotes. The presentation rows need delayed acknowledgement and production render-clock sampling on a fixed-delay link (`fixed_delay_link` precedent). Precedents: `predict_reconcile_relay_harness`, `enemy_replication_harness_test`.
- Rival: let a `Delta` spawn an unmapped entity, so the host drops the in-flight skip outright. It changes what a record kind means and how repair works; the full-baseline resend reaches the same result without that (`research.md`).
- First slice: the net unit test that a moved in-flight entity is resent. It falsifies the host half cheaply. Then the harness's presented-pose rows.
- `crates/netcode/src/client.rs` and `crates/net/src/replication.rs` are far past ~800 lines. Put the gate's state in its own module rather than growing `sample_into_registry`, and clear it beside `clear_identity_state` and the level-unload and demotion resets.

## Open questions
- Hiding mechanism: registry visibility or deferred materialization. Either must keep the impact flash and its pose (research §Observer cues and despawn). — **delegated**
