# coop--remote-spawn-first-motion

Brief · compact · reads: `context/lib/networking.md` §Snapshot envelope, §Current contract (Join baseline budget), §Version gates, §Testing the conditioned link · `context/lib/entity_model.md` §5 · read at 545ac7ad

## Problem
Owner playtest, from a connected client seat. Basis: observed defect. When another player fires a projectile, the client sees it appear ahead of the shooter's drawn muzzle. It sits still for about 40–250 ms, scaling with round trip, then flies, often with a forward lurch. Cause: the host sends no record for a new entity until the client acks its first baseline, and the client draws that single sample at once, though its tick is ahead of the render tick. Every mid-session spawn has this shape; projectiles show it most. When done, a remote entity spawned mid-session on a connected client first appears when the render tick reaches its first update, so a projectile leaves the shooter's drawn muzzle. It moves continuously from that frame, also when its first record is lost. The host seat and single-player are unchanged.

## Decisions
- **A changed in-flight entity is resent as a full baseline.** While its first baseline awaits acknowledgement, each snapshot after the entity's baseline id moves carries its current state as a `FullBaseline`. It is not resent again until its baseline id moves again. A full baseline updates a mapped entity in place and spawns an unmapped one, so a resend also heals a lost first record.
- **An unchanged in-flight entity is never resent.** This keeps the purpose of `plans/done/coop--networked-by-default` Decision 10: a static backlog window is not re-sent every round trip. Promotion rewrites "A sent baseline stays in flight until acknowledged" (networking.md §Join baseline budget) to name unchanged baselines.
- **No freeze replaces the lossy-link bound.** `plans/done/coop--lossy-link-delivery` P15 accepted a new entity frozen until its first delta and bounded only what a lost ack adds. This brief removes the freeze.
- **Resends never wait on the join budget.** The budget paces first sends of pending backlog, and deltas and forced refreshes already skip it. A resend costs what the entity's delta costs once acked, since both record kinds share one payload path.
- **A late-mapped remote entity presents from its first sample's tick.** An interpolated remote entity first mapped after its participation epoch's opening window presents nothing until the render tick reaches its first sample's tick. It stays mapped meanwhile, so records and tombstones still apply. A projectile thus leaves the delayed shooter's muzzle. Backlog admitted after the window pops in up to one interpolation delay later than today, the delay every remote already carries.
- **A participation epoch's opening window presents at once.** The window lasts until the render tick reaches the tick of the epoch's first accepted snapshot, and covers the frames before the render clock names a tick. An entity mapped inside it keeps today's held baseline pose: first join, relevel and re-promotion alike, an overtaken first snapshot and early backlog included. Time sync survives level change, as `E25--map-transitions` U4's predicted seamless crossing needs, so gating from a level's first frame would pop its placements in after the swap.
- **A hidden entity is materialized but neither posed nor drawn.** It materializes on its first record as today, so its descriptor provenance, visual spawn tick and impact flash stay intact. While hidden, the gate skips its presentation pose write, so its Transform holds the last received pose, and every presentation reader skips it. Both alternatives misplace or lose the flash (research §Observer cues and despawn).
- **An entity retired before it presents never draws.** Tombstones still apply on receipt. A projectile whose contact tombstone lands while it is hidden shows only its impact flash, at its last received pose. The host retains a terminal projectile pose until acknowledged, so that is its contact pose whenever it arrived.
- **Emergence measures received poses.** An entity emerges at the pose sampled at the render tick from what the client received, never a back-filled spawn pose; under a lost first record that is one snapshot of travel further along. A lone sample already behind the render tick emerges held and moves on the next sample, as any starved remote does.
- **Scope is every mid-session spawn.** Owner decision: projectiles, enemies, remote pawns. The local pawn, movers and bound presentation entities sit outside the presentation gate and keep today's presentation; a resend updates each in place.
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
- [ ] An in-flight entity that changes once and then holds still is resent in the next snapshot only; later snapshots carry no record for it until acknowledgement (research O9).
- [ ] Once acknowledged, the entity returns to one delta per change, with no duplicate record in any snapshot.
- [ ] A connecting client's own pawn that moves during its first round trip takes resends; each reconciles in place, with no second arming, no camera cut and no command-ring clear.
- [ ] `WIRE_VERSION` and `SNAPSHOT_VERSION` equal their values at 545ac7ad, and no record kind or field is added.

Presentation from spawn (conditioned-link harness sampling through the production render clock, host spawns a constant-velocity projectile, fixed ~100 ms round trip with no jitter or random loss, acknowledgements delayed by the link):
- [ ] The observer draws nothing for the projectile on any frame whose render tick precedes its first sample's tick.
- [ ] While hidden, the projectile contributes no body, no trail particle and no dynamic light, and a hidden enemy shows no status presentation; each starts on its emergence frame (research O6).
- [ ] On the first frame the render tick reaches it, the projectile draws at its pose sampled at the render tick, within one frame of travel of its first sample's pose; that first sample lies within one server tick of travel of the host's pose at its spawn tick.
- [ ] When the render tick passes the first sample's tick by more than a frame, the entity emerges at its pose sampled at the render tick, or, with one sample buffered, held at it until the next arrives (research O7).
- [ ] From its emergence frame to contact, presented position advances on every rendered frame, and no frame's step exceeds twice the median step.
- [ ] With the first-baseline snapshot dropped: hidden until the render tick reaches the first resend's tick, then drawn at its pose sampled at the render tick, within one frame of travel of that resend's pose, and continuous to contact, with no second stall (research O4).
- [ ] A mid-session enemy spawn on a moving path meets the same hidden-then-continuous rows.
- [ ] A remote pawn first mapped mid-session (a second client joining) meets the same hidden-then-continuous rows, and its capsule and locomotion presentation start on its emergence frame.
- [ ] A projectile whose contact tombstone arrives while it is hidden never draws a body and shows its impact flash at its last received pose, which is the host's terminal contact pose, also when the snapshot carrying that pose was lost; never its first sample when a later one arrived (research O5, O10).
- [ ] A hidden entity is mapped and acked in the frame its first record applies: in the conditioned-link run, the host closes its flight one round trip after the first send, not one interpolation delay later.
- [ ] Entities mapped inside a participation epoch's opening window draw at their baseline pose from their first frame: on first join, including before the render clock names a tick; after a relevel and after a re-promotion without reload, though the clock already names a tick there; and from an overtaken first snapshot (research O1, O8).
- [ ] A mover, a bound presentation record and the local pawn first mapped after the opening window present on their mapping frame as today; the gate never hides them.
- [ ] The presentation gate holds no entry for an entity once it presents, retires or loses its mapping, and none survives level unload or demotion (testing_guide.md §Resource bounds).
- [ ] Outside the single-projectile preamble: a conditioned-link harness run under the 45/60/5 preset with a horde of projectiles spawned mid-session, where no per-client snapshot's full encoded envelope exceeds the transport's per-tick allowance; the report names the measured peak beside it.

### Manual
- [ ] Client seat, dev lag proxy at 100 ms, then the 45/60/5 preset, then Off: a teammate's and the host's slow projectile emerge at the drawn muzzle and fly with no pause or lurch.
- [ ] Host seat watching a client's shot: unchanged.
- [ ] Joining mid-fight under the 45/60/5 preset: no world entity blinks out at reveal, and later backlog appears without a frozen pose.
- [ ] Measure and report: per-client snapshot bytes before and after, with a horde of projectiles spawned under the 45/60/5 preset.

## Path
- Host: the skip in `ServerReplication::encode_for_client_with_sequence` (`crates/net/src/replication/encode.rs`). Compare `EntityState::baseline_id` with `BaselineFlight::sent_baseline_id`; on resend emit `entity_record(.., None)`. Keep the flight's `sent_sequence` at its first send: any acked baseline for the entity should end the flight (research §Flight closing).
- Client: the gate's seat is `ClientReplication::sample_into_registry`, where a hidden entity skips `set_presentation_transform`. Today a mapped entity with no pose still draws at its spawn Transform, and the engine has no hide flag or component. How the readers in research O6 learn an entity is hidden — a marker component each checks, or a query to the gate — is the executor's choice. Materialization seams: `materialize_armed_remote_projectile` and its descriptor siblings in `remote_materialize`. Production sampling and the test-only `client_sample_interpolation_at` must read the same opening window, re-armed by both replication resets (O1).
- Tests whose assertion changes: research §Tests that pin today's behaviour and §Lossy-link commitment. The ignored lossy-link finding becomes a passing no-freeze test. The interpolation hold tests pin the buffer contract and stay.
- Harness: projectile presentation tests ack synchronously (`ack_current_entity_baseline`), and the relay harness does not sample remotes. The presentation rows need delayed acknowledgement and production render-clock sampling on a fixed-delay link (`fixed_delay_link` precedent). Precedents: `predict_reconcile_relay_harness`, `enemy_replication_harness_test`.
- Rival: let a `Delta` spawn an unmapped entity, so the host drops the in-flight skip outright. It changes what a record kind means and how repair works; the full-baseline resend reaches the same result without that (`research.md`).
- First slice: the net unit test that a moved in-flight entity is resent. It falsifies the host half cheaply. Then the harness's presented-pose rows.
- `crates/netcode/src/client.rs` and `crates/net/src/replication.rs` are far past ~800 lines. Put the gate's state in its own module rather than growing `sample_into_registry`, and clear it beside `clear_identity_state` and the level-unload and demotion resets.

## Open questions
None.
