# coop--remote-spawn-first-motion

Brief · compact · reads: `context/lib/networking.md` §Snapshot envelope, §Current contract (Join baseline budget), §Version gates, §Testing the conditioned link · `context/lib/entity_model.md` §5 · read at 545ac7ad

## Problem
Owner playtest, from a connected client seat. Basis: observed defect. When another player fires a projectile, the client sees it appear ahead of the shooter's drawn muzzle. It sits still for about 40–250 ms, scaling with round trip, then flies, often with a forward lurch. Cause: the host sends no record for a new entity until the client acks its first baseline, and the client draws that single sample at once, though its tick is ahead of the render tick. Every mid-session spawn has this shape; projectiles show it most. When done, a remote entity spawned mid-session on a connected client first appears at its spawn pose when the render tick reaches its spawn. It moves continuously from that frame, also when its first record is lost. The host seat and single-player are unchanged.

## Decisions
- **A changed in-flight entity is resent as a full baseline.** While its first baseline awaits acknowledgement, each snapshot after the entity's baseline id moves carries its current state as a `FullBaseline`, and the flight then names that send. A full baseline updates a mapped entity in place and spawns an unmapped one, so a resend also heals a lost first record. A delta naming an unacked baseline would only trigger repair.
- **An unchanged in-flight entity is never resent.** This keeps the purpose of `plans/done/coop--networked-by-default` Decision 10: a static backlog window is not re-sent every round trip. Promotion rewrites "A sent baseline stays in flight until acknowledged" (networking.md §Join baseline budget) and that plan's AC 13 to name unchanged baselines.
- **No freeze replaces the lossy-link bound.** `plans/done/coop--lossy-link-delivery` P15 accepted a new entity frozen until its first delta and bounded only what a lost ack adds. This brief removes the freeze, so its tests measure frozen snapshots, never record kinds. The ignored finding `reordered_baseline_with_a_lost_ack_sends_the_baseline_once` describes the extra round trip this brief removes, so it becomes a passing no-freeze test.
- **Resends never wait on the join budget.** The budget paces first sends of pending backlog, and deltas and forced refreshes already skip it. A resend costs what the entity's delta costs once acked, since both record kinds share one payload path.
- **A late-mapped remote entity presents from its first sample's tick.** An interpolated remote entity first mapped after the client's render clock names a tick presents nothing until the render tick reaches its first sample's tick, then emerges at that pose. It stays mapped meanwhile; only drawing waits. A projectile thus leaves the delayed shooter's muzzle. Entities a level's first records map before the clock names a tick keep today's held baseline pose, so a joiner's first view is unchanged. Join backlog admitted later pops in up to one interpolation delay later than today, the delay every remote already carries.
- **An entity retired before it presents never draws.** Tombstones still apply on receipt. A projectile whose contact tombstone lands while it is hidden shows only its impact flash, at its last received pose.
- **Scope is every mid-session spawn.** Owner decision: projectiles, enemies, remote pawns. The local pawn, movers and bound presentation entities sit outside remote interpolation and are unchanged.
- **Placement.** Resend policy is host replication encode in `postretro-net`. The presentation gate is client sampling in `postretro-netcode`. Records keep their existing kinds and layout, so `WIRE_VERSION` and `SNAPSHOT_VERSION` hold (networking.md §Version gates).
- **Non-goals.**
  - Host-seat muzzle lead. The host draws a client's shot from the live eye while the avatar runs `PRESENTATION_DELAY_TICKS` behind: a lead, not a freeze, and not what the owner saw.
  - Observer fire-cue timing. The cue sound plays on arrival, ahead of the delayed visual, as it already does against the delayed avatar.
  - Presenting despawns at the render tick. A drawn flight can vanish short of its contact today, and this brief leaves that timing unchanged. Fixing it needs the contact pose on the tombstone and deferred retirement: a follow-up brief.
  - Shooter-side combat feedback: `coop--predicted-combat-feedback` owns it.

## Acceptance

### Automated
Motion before acknowledgement (replication unit tests):
- [ ] An entity whose first baseline is unacknowledged and that moves appears in the next snapshot at its current state. One that does not move appears in no snapshot until acknowledgement or repair.
- [ ] With the first-baseline snapshot lost and no acknowledgement yet, a moving entity spawns on the client from its next resend.
- [ ] A moving new entity has no frozen snapshot under a single lost acknowledgement, nor under a reordered baseline snapshot with a split acknowledgement.
- [ ] Resends do not count against the join budget: a snapshot carrying them admits the same pending first sends as one without.
- [ ] A resend's encoded bytes equal the bytes of the delta the same entity state produces once acknowledged.
- [ ] Regression guard: `coop--networked-by-default` AC 13 still holds for its bound-presentation fixture: budget respected, static backlog never re-sent.
- [ ] Once acknowledged, the entity returns to one delta per change, with no duplicate record in any snapshot.

Presentation from spawn (conditioned-link harness, host spawns a constant-velocity projectile, ~100 ms round trip, acknowledgements delayed by the link):
- [ ] The observer draws nothing for the projectile on any frame whose render tick precedes its first sample's tick.
- [ ] On the first frame the render tick reaches it, the projectile draws within tolerance of its spawn pose.
- [ ] From that frame to contact, presented position advances on every rendered frame, and no frame's step exceeds twice the median step.
- [ ] Same three rows with the first-baseline snapshot dropped: hidden, then continuous, with no second stall.
- [ ] A mid-session enemy spawn on a moving path meets the same hidden-then-continuous rows.
- [ ] A projectile whose contact tombstone arrives while it is hidden never draws a body and shows its impact flash at its contact point, not its spawn pose.
- [ ] Entities mapped by a level's first records before the render clock names a tick draw at their baseline pose from their first frame, as today.

### Manual
- [ ] Client seat, dev lag proxy at 100 ms, then the 45/60/5 preset, then Off: a teammate's and the host's slow projectile emerge at the drawn muzzle and fly with no pause or lurch.
- [ ] Host seat watching a client's shot: unchanged.
- [ ] Joining mid-fight under the 45/60/5 preset: no world entity blinks out at reveal, and later backlog appears without a frozen pose.
- [ ] Measure and report: per-client snapshot bytes before and after, with a horde of projectiles spawned under the 45/60/5 preset.

## Path
- Host: the skip in `ServerReplication::encode_for_client_with_sequence` (`crates/net/src/replication/encode.rs`). Compare `EntityState::baseline_id` with `BaselineFlight::sent_baseline_id`; on resend emit `entity_record(.., None)`. Do not move the flight's `sent_sequence` on each resend. The `apply_ack` retain closure keeps a flight while the ack trails that sequence, so an entity changing every snapshot would never close. Any acked baseline for the entity should end its flight and hand it to deltas.
- Client: the gate's seat is `ClientReplication::sample_into_registry`. The render clock starts at the first finite `InterpolationDelayState::render_server_tick`. A mapped entity with no pose still draws at its spawn Transform today, so the gate needs real hiding: registry visibility, or deferring `RemoteEntityMaterialize`. Either must cover everything the entity presents.
- Tests whose assertion changes: `join_budget_flight_waits_for_qualifying_sequence_then_repends_latest_after_loss`; `lost_ack_delays_a_new_entitys_first_delta_by_at_most_one_snapshot` and `reordered_baseline_with_a_lost_ack_sends_the_baseline_once` (`relay_latency_cost_test`). The interpolation hold tests pin the buffer contract and stay. Projectile presentation tests ack synchronously (`ack_current_entity_baseline`); the new harness rows must delay acknowledgement. Precedents: `predict_reconcile_relay_harness`, `enemy_replication_harness_test`, the in-memory conditioner (networking.md §Testing the conditioned link).
- Rival: let a `Delta` spawn an unmapped entity, so the host drops the in-flight skip outright. It changes what a record kind means and how repair works; the full-baseline resend reaches the same result without that (`research.md`).
- First slice: the net unit test that a moved in-flight entity is resent. It falsifies the host half cheaply. Then the harness's presented-pose rows.
- `crates/netcode/src/client.rs` and `crates/net/src/replication.rs` are far past ~800 lines. Put the gate's state in its own module rather than growing `sample_into_registry`.

## Open questions
- Does `InterpolationDelayState` reset across level change, relevel and demotion? If not, key "before the clock names a tick" on the current level life. — **delegated**
- Hiding mechanism: registry visibility or deferred materialization. — **delegated**
