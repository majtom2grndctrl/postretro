# coop--remote-presentation-timeline

Brief · resumable · reads: `context/lib/networking.md` §Snapshot envelope, §Presentation events vs. replicated state, §Current contract (Join baseline budget), §Version gates, §Testing the conditioned link · `context/lib/entity_model.md` §5 · read at 545ac7ad

## Problem
Owner playtest, co-op. Basis: observed defect. A teammate's projectile appears ahead of the shooter's drawn muzzle and sits still for about 40–250 ms before flying. At its end it vanishes short of the wall, or sinks into it and snaps back, and its flash, sparks and sound fire apart from its drawn contact. Cause: each end is presented on replication timing, not on the timeline it is drawn on. The host withholds a new entity's motion until the client acks its first baseline; the client draws that first sample at once though it is ahead of the render tick, and applies a projectile's tombstone on receipt. On the host seat, a client's shot stays drawn on the wall until every client acks it, and an expiring one stops short. When done, a remote entity spawned mid-session first appears when the render tick reaches its first update, so a projectile leaves the shooter's drawn muzzle and moves continuously, also when its first record is lost. A remote projectile ends where its drawn body reaches its contact, with flash, sparks and sound together there. On the host seat a client's shot leaves the wall when it hits and finishes its path when it expires.

## Decisions
### Start of life
- **A changed in-flight entity is resent as a full baseline.** While its first baseline awaits acknowledgement, each snapshot after the entity's baseline id moves carries its current state as a `FullBaseline`. It is not resent again until its baseline id moves again. A full baseline updates a mapped entity in place and spawns an unmapped one, so a resend also heals a lost first record.
- **An unchanged in-flight entity is never resent.** This keeps the purpose of `plans/done/coop--networked-by-default` Decision 10: a static backlog window is not re-sent every round trip. Promotion rewrites "A sent baseline stays in flight until acknowledged" (networking.md §Join baseline budget) to name unchanged baselines.
- **No freeze replaces the lossy-link bound.** `plans/done/coop--lossy-link-delivery` P15 accepted a new entity frozen until its first delta and bounded only what a lost ack adds. This brief removes the freeze.
- **Resends never wait on the join budget.** The budget paces first sends of pending backlog, and deltas and forced refreshes already skip it. A resend costs what the entity's delta costs once acked, since both record kinds share one payload path.
- **A late-mapped remote entity presents from its first sample's tick.** An interpolated remote entity first mapped after its participation epoch's opening window presents nothing until the render tick reaches its first sample's tick. It stays mapped meanwhile, so records and tombstones still apply. A projectile thus leaves the delayed shooter's muzzle. Backlog admitted after the window pops in up to one interpolation delay later than today, the delay every remote already carries.
- **A participation epoch's opening window presents at once.** The window lasts until the render tick reaches the tick of the epoch's first accepted snapshot, and covers the frames before the render clock names a tick. An entity mapped inside it keeps today's held baseline pose: first join, relevel and re-promotion alike, an overtaken first snapshot and early backlog included. Time sync survives level change, as `E25--map-transitions` U4's predicted seamless crossing needs, so gating from a level's first frame would pop its placements in after the swap.
- **A hidden entity is materialized but not drawn, and that state lives at the presented pose.** It materializes on its first record as today, so its descriptor provenance and visual spawn tick stay intact. Owner decision: whether an entity is drawn sits beside the registry's presented pose, the one pose every reader draws from (`in-progress/E17--mover-relative-rider-presentation` Decision 1, entity_model.md §5). It is entities-crate mechanism that client netcode sets, so every reader inherits it, later ones included, and a render-time despawn can reuse it.
- **Emergence measures received poses.** An entity emerges at the pose sampled at the render tick from what the client received, never a back-filled spawn pose; under a lost first record that is one snapshot of travel further along. A lone sample already behind the render tick emerges held and moves on the next sample, as any starved remote does.

### End of a projectile's life
- **A remote projectile ends where its drawn body reaches its contact.** The client matches the observer impact cue to the projectile presentation by its whole shot id, which names the shooter. It clamps the presented flight at the contact plane and retires the projectile on the first frame the drawn body reaches that plane or the render tick reaches the cue's contact tick, whichever comes first. A hidden projectile whose contact is known still emerges and flies to it.
- **Flash, sparks and sound fire together at the drawn contact.** A matched cue's burst, impact sound and named events wait for that retirement frame, and the impact flash fires there too. Exactly one flash fires per contact.
- **The tombstone confirms; it no longer retires a projectile.** A projectile presentation's tombstone is acked on receipt, and the entity stays drawn until its retirement. A body that reaches its contact first is hidden but stays mapped until its tombstone, so a resend or repair cannot spawn it again.
- **The observer impact cue carries its contact tick and kind.** Owner decision: the cue gains the host server tick its contact presents at and a projectile-or-hitscan flag. `WIRE_VERSION` moves; `SNAPSHOT_VERSION` holds, since cues ride Input (networking.md §Version gates). For a projectile the tick is the one whose snapshot carries its end pose.
- **Every projectile impact presents at its contact tick.** A projectile cue that matches no mapped projectile is held, bounded, until its projectile maps, which then flies to the contact, or until the render tick reaches the contact tick, when its burst and sound fire at the contact. Hitscan cues keep firing on arrival.
- **Without a contact, a projectile ends at its last received pose.** After its tombstone, it draws to its newest sample, the end pose the host retained until acknowledged, and retires there; it never extrapolates past that sample once the tombstone has landed. This covers range and lifetime expiry. Overshoot before a late tombstone remains only on this path.
- **Every projectile contact flashes.** Owner decision: a projectile that reaches a contact flashes its descriptor's impact light on every seat, whoever fired it. A client's splash shot now flashes at its blast, on the host and on clients, as host, enemy and trap splash shots already do. Promotion rewrites the marched flight's "ends unflashed".
- **On the host seat, a client's shot ends where it hits and finishes its path when it expires.** The host stops drawing a client shot's presentation on the frame it reaches its contact, trail included, while replication retains it until every client acks. A shot retired with no contact keeps advancing to its nominal end before its endpoint publishes, so an early empty declaration or a late-admitted FIRE no longer stops it short.

### Scope and placement
- **Scope.** Owner decision: start-of-life covers every mid-session spawn: projectiles, enemies, remote pawns. End-of-life covers remote projectile presentations only. The local pawn, movers and bound presentation entities sit outside the presentation gate and keep today's presentation; a resend updates each in place.
- **Placement.** Resend policy is host replication encode in `postretro-net`, and the cue's new fields are wire vocabulary there. The drawn state is entities-crate mechanism at the presented pose. The gate's policy, cue matching and retirement are client presentation in `postretro-netcode`, fired by the frame loop's presentation stage. Host-seat retirement is `HostProjectilePresentations`. Snapshot records keep their kinds and layout.
- **Non-goals.**
  - Host-seat muzzle lead. The host draws a client's shot from the live eye while the avatar runs `PRESENTATION_DELAY_TICKS` behind: a lead, not a freeze.
  - Observer fire-cue timing. The fire cue sound plays on arrival, ahead of the delayed visual, as it already does against the delayed avatar.
  - Every other despawn at the render tick. Gibs, pickups and departing pawns also vanish about one interpolation delay early, but deferring them touches non-drawing readers (hit prediction, interaction, `coop--predicted-combat-feedback`'s queued enemy states): a separate brief.
  - Weapon range caps and an expiry fizzle. A projectile that stops mid-air at its authored range, as the reference plasma bolt does, is content and a product choice: a separate change, owner-routed.
  - The shooter's own predicted flight. The host never sends a shooter its own projectile, so the client half never reaches it.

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
- [ ] `SNAPSHOT_VERSION` equals its value at 545ac7ad and no snapshot record kind or field is added; `WIRE_VERSION` advances once, for the impact cue's contact tick and kind, and a peer at the old version is refused at the handshake.
- [ ] An impact cue's contact tick and kind round-trip on the wire: a projectile cue names the tick whose snapshot carries its end pose, for client, host, enemy and trap shots alike, and a hitscan cue names the hitscan kind.

Presentation from spawn (conditioned-link harness sampling through the production render clock, host spawns a constant-velocity projectile, fixed ~100 ms round trip with no jitter or random loss, acknowledgements delayed by the link):
- [ ] The observer draws nothing for the projectile on any frame whose render tick precedes its first sample's tick.
- [ ] While hidden, the projectile contributes no body, no trail particle, no dynamic light and no ghost, and a hidden enemy shows no status presentation; each reads that through the registry's presented-pose state, not a check of its own, and starts on its emergence frame (research O6).
- [ ] On the first frame the render tick reaches it, the projectile draws at its pose sampled at the render tick, within one frame of travel of its first sample's pose; that first sample lies within one server tick of travel of the host's pose at its spawn tick.
- [ ] When the render tick passes the first sample's tick by more than a frame, the entity emerges at its pose sampled at the render tick, or, with one sample buffered, held at it until the next arrives (research O7).
- [ ] With the first-baseline snapshot dropped: hidden until the render tick reaches the first resend's tick, then drawn at its pose sampled at the render tick, within one frame of travel of that resend's pose, and continuous after, with no second stall (research O4).
- [ ] A mid-session enemy spawn on a moving path meets the same hidden-then-continuous rows.
- [ ] A remote pawn first mapped mid-session (a second client joining) meets the same hidden-then-continuous rows, and its capsule and locomotion presentation start on its emergence frame.
- [ ] A hidden entity is mapped and acked in the frame its first record applies: in the conditioned-link run, the host closes its flight one round trip after the first send, not one interpolation delay later.
- [ ] Entities mapped inside a participation epoch's opening window draw at their baseline pose from their first frame: on first join, including before the render clock names a tick; after a relevel and after a re-promotion without reload, though the clock already names a tick there; and from an overtaken first snapshot (research O1, O8).
- [ ] A mover, a bound presentation record and the local pawn first mapped after the opening window present on their mapping frame as today; the gate never hides them.

Projectile end of life (same harness, the projectile flies into a wall; once at ~100 ms round trip, where its tombstone lands after the drawn contact, and once at zero latency, where it lands before):
- [ ] From emergence to contact the drawn body advances on every rendered frame, never draws past the contact plane, and retires on the first frame it reaches it; no frame's step exceeds twice the median step.
- [ ] Flash, burst and impact sound fire on that retirement frame at the cue's contact point, none earlier, and the flash fires exactly once (research O12).
- [ ] A tombstone that lands before the drawn body reaches its contact is acked on receipt, and the body keeps flying to the contact (O13).
- [ ] A body that reaches its contact before its tombstone hides but stays mapped; a resend arriving meanwhile spawns nothing, and the tombstone then clears it with no second flash (O14).
- [ ] A projectile cue that arrives before the projectile's first record fires nothing on arrival; once mapped, the projectile emerges, flies to that contact and retires there with flash, burst and sound together. A projectile that never maps has its burst and sound fire at the contact when the render tick reaches the contact tick (O15).
- [ ] A cue that arrives with the render tick already past its contact tick retires the projectile at once, at the contact.
- [ ] A projectile whose contact cue lands while it is hidden emerges and flies to the contact before retiring (research O5).
- [ ] A projectile that expires at its range with no contact draws to its last received pose and retires there without a flash, never short of it, and never extrapolates past it once its tombstone has landed (O16).
- [ ] A client's shot, the host's shot, an enemy's projectile and a trap's projectile each retire at their drawn contact, matched by their whole shot id; two shooters' shots with equal lane and ordinal never cross-match.
- [ ] A client's splash shot flashes its impact light at its blast, on observing clients and on the host.
- [ ] A hitscan impact cue still bursts on its arrival frame, as today.
- [ ] The presentation gate, the retiring set and the held-cue store hold no entry for an entity once it presents, retires or loses its mapping, the held-cue store stays under its bound, and none survives level unload or demotion (testing_guide.md §Resource bounds).

Host seat (host watching a connected client's shot):
- [ ] The host stops drawing the shot's body and trail on the frame it reaches its contact, while the entity still replicates until every client acks; flash, burst and sound fire there as today.
- [ ] A shot retired with no contact advances to its nominal end before its endpoint publishes, with an early empty declaration and with a late-admitted FIRE alike.

Load:
- [ ] Outside the single-projectile preamble: a conditioned-link harness run under the 45/60/5 preset with a horde of projectiles spawned mid-session, where no per-client snapshot's full encoded envelope exceeds the transport's per-tick allowance; the report names the measured peak beside it.

### Manual
- [ ] Client seat, dev lag proxy at 100 ms, then the 45/60/5 preset, then Off: a teammate's and the host's slow projectile emerge at the drawn muzzle, fly with no pause or lurch, touch the wall, and flash, spark and sound together there.
- [ ] Host seat watching a client's shot: it leaves the wall the moment it hits, and an expiring one reaches the end of its path.
- [ ] Joining mid-fight under the 45/60/5 preset: no world entity blinks out at reveal, and later backlog appears without a frozen pose.
- [ ] Measure and report: per-client snapshot bytes before and after, with a horde of projectiles spawned under the 45/60/5 preset.

## Path
- Host encode: the skip in `ServerReplication::encode_for_client_with_sequence` (`crates/net/src/replication/encode.rs`). Compare `EntityState::baseline_id` with `BaselineFlight::sent_baseline_id`; on resend emit `entity_record(.., None)`. Keep the flight's `sent_sequence` at its first send: any acked baseline for the entity should end the flight (research §Flight closing).
- Client gate: its seat is `ClientReplication::sample_into_registry`. Today a mapped entity with no pose still draws at its spawn Transform, and the engine has no hide flag or component. The drawn state belongs at the presented-pose seat E17 names (`EntityRegistry::interpolated_transform`, `set_presentation_transform`); if E17 has not landed, this brief builds that seat and E17 extends it. Materialization seams: `materialize_armed_remote_projectile` and its descriptor siblings in `remote_materialize`. Production sampling and the test-only `client_sample_interpolation_at` must read the same opening window, re-armed by both replication resets (O1).
- Cue fields: `WeaponCue` (`crates/net/src/wire.rs`); producers `finish_hit_declaration` for client shots and `publish_observer_weapon_cues` for the rest. A client shot's contact tick is the host tick its flight endpoint is set.
- Client end: index `ClientReplication::projectile_presentations` by `WireShotId`; it has no reverse index today. Matched cues defer from their arrival frame to retirement inside the presentation stage, after `net_sample_remote_interpolation` and before the burst, impact sound and named drains; deferred cues need storage that lives across frames and clears with the other resets. `apply_despawn` must stop flashing a projectile retired by its cue (research §End of flight).
- Host seat: `HostProjectilePresentations::advance`. A contact flight's body stops drawing at its endpoint while `endpoint_ready` still gates the tombstone. A no-contact retirement keeps `advance_straight_line_visual` running to its nominal end before `begin_endpoint_publication`. A marched flight's contact publishes the contact reason.
- Tests whose assertion changes: research §Tests that pin today's behaviour and §Lossy-link commitment. The ignored lossy-link finding becomes a passing no-freeze test. The interpolation hold tests pin the buffer contract and stay.
- Harness: projectile presentation tests ack synchronously (`ack_current_entity_baseline`), and the relay harness does not sample remotes. The presentation rows need delayed acknowledgement and production render-clock sampling on a fixed-delay link (`fixed_delay_link` precedent). Precedents: `predict_reconcile_relay_harness`, `enemy_replication_harness_test`. One fixture flying a projectile into a wall serves both ends.
- Rival: let a `Delta` spawn an unmapped entity, so the host drops the in-flight skip outright. It changes what a record kind means and how repair works; the full-baseline resend reaches the same result without that (`research.md`). For the end, a terminal flag or contact pose on the tombstone moves `SNAPSHOT_VERSION`; the cue already carries the contact and now its tick.
- First slice: the net unit test that a moved in-flight entity is resent. It falsifies the host half cheaply. Then the harness's presented-pose rows, then the end rows on the same fixture.
- `crates/netcode/src/client.rs`, `crates/net/src/replication.rs` and `crates/netcode/src/projectile_presentation.rs` are far past ~800 lines. Put the gate, cue matching and retirement state in their own module rather than growing `sample_into_registry`, and clear it beside `clear_identity_state` and the level-unload and demotion resets.

## Open questions
- The held-cue store's bound and expiry. — **delegated**
- Sequencing with `E17--mover-relative-rider-presentation` (in progress) for the presented-pose seat. — **delegated**
