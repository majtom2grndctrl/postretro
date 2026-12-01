# coop--remote-spawn-first-motion — research

Read at 545ac7ad. Derivation behind the brief; the brief carries the decisions.

## Mechanism

A presentation term and a send term stack on a connected client observing a mid-session spawn. The host seat has neither.

- **Presentation term (first sample ahead of the render tick).** `apply_full_baseline` spawns an unmapped entity at its first Transform and `apply_components_to` records one interpolation sample at the snapshot's server tick T. The client draws remotes at R ≈ E − D. `ClientReplication::sample_into_registry` → `EntityBuffer::sample_at(R)` returns `HeldOldest` while R ≤ T, so the body sits at its T pose, ahead of the delayed shooter. With no buffered pose the entity keeps its spawn Transform and still draws.
- **Send term (in-flight skip).** `encode_for_client_with_sequence` skips every entity in `ClientReplicationState::in_flight_baselines`. `apply_ack` closes the flight only when an ack at or after `BaselineFlight::sent_sequence` lands. Until then no second sample exists; once R passes T, `extrapolate_or_hold` holds (`HeldNewest`): one sample has no velocity.

Stationary time ≈ max(D − L, G). D is the interpolation delay, L the first record's arrival lag, G the ack round trip rounded up to a snapshot. Motion resumes with a forward jump when G > D − L.

| Link | Estimate | Dominant term |
|---|---|---|
| LAN | ≈ 40–67 ms | presentation |
| 100 ms RTT | ≈ 100–150 ms, then jump | send |
| `POSTRETRO_NET_LAG=45,60,5` | ≈ 130–250 ms, visible lurch | send |

Estimates are reasoned from source, not measured. Governing constants: `SERVER_TICK_MICROS`, `SNAPSHOT_TICK_INTERVAL`, `MIN_DELAY_MICROS`, `MAX_DELAY_MICROS`, `JITTER_MULTIPLIER`, `MAX_EXTRAPOLATION_MICROS` (does not help: one sample cannot extrapolate).

A lost first-baseline snapshot leaves the entity unspawned until a qualifying ack re-pends it (`apply_ack` retain closure), then the same gap repeats.

## Why a full-baseline resend works on the client

- `encode.rs::entity_record` builds `FullBaseline` and `Delta` through one path: the same metadata, projectile presentation facts, binding and full component set. A resend costs what the entity's post-ack delta costs.
- `apply_full_baseline` on a mapped, live entity updates components in place, no respawn; on an unmapped id it spawns. Either way `apply_components_to` records a sample at the snapshot tick.
- `apply_delta` ignores `baseline_ref` and applies whenever the client holds any baseline. With none held it queues repair (`REFRESH_REASON_UNKNOWN_BASELINE`), and the host drops that repair while the flight is open: it emits refreshes only for entities with an acked baseline. A delta therefore cannot heal a lost first record.

## Commitment touched

`plans/done/coop--networked-by-default` Decision 10 and AC 13: a sent baseline is not re-sent while in flight, "otherwise every snapshot inside one round trip re-sends the same window." Its fixture is the bound presentation records of `stress-env-volumes-baseline` (lights, emitters, fog), static at join. Resending only entities whose baseline id moved since their send keeps that purpose. networking.md §Join baseline budget already says the budget is not a total byte cap, and deltas and forced refreshes never wait on it.

## Seats

```mermaid
flowchart TD
  subgraph HOST["Host fixed tick"]
    H0["Host input intake: ServerReplication::apply_ack"]
    H2["sim tick: authorized shot or host gameplay projectile"]
    H3["HostProjectilePresentations::spawn_remote / mirror_local_gameplay_projectile"]
    H4["HostProjectilePresentations::advance"]
  end
  subgraph ENCODE["host_replicate every SNAPSHOT_TICK_INTERVAL"]
    E2{"encode_for_client_with_sequence: acked baseline?"}
    E3["none, not in flight: FullBaseline, in_flight_baselines.insert"]
    E4["in flight: SKIPPED until qualifying ack"]
    E5["acked and changed: Delta"]
  end
  subgraph CLIENT["Observer client frame"]
    C2["apply_full_baseline: spawn at sample T"]
    C3["interp.record sample T"]
    C4["AckMessage on reliable Input"]
    C6["InterpolationDelayState::render_server_tick R = E - D"]
    C7["sample_into_registry -> EntityBuffer::sample_at R"]
    C9["R at or before oldest: HeldOldest"]
    C10["one sample, R past it: extrapolate_or_hold HeldNewest"]
    C11["bracketed: Interpolated"]
  end
  H0 --> H2 --> H3 --> H4 --> E2
  E2 -->|"first send"| E3
  E2 -->|"in flight"| E4
  E2 -->|"acked"| E5
  E3 --> C2 --> C3 --> C6 --> C7
  C2 --> C4 -->|"one-way later"| H0
  C7 -->|"first sample in the future"| C9
  C7 -->|"awaiting post-ack record"| C10
  C7 -->|"second sample arrived"| C11
```

Client seat, worked example at RTT ≈ 100 ms (D ≈ 7 ticks, L ≈ 3.5):

```mermaid
sequenceDiagram
  autonumber
  participant RE as Host encode
  participant NET as Wire
  participant CA as Client apply
  participant IB as Client render, R = E - D
  RE->>NET: tick T FullBaseline b0, flight open
  RE->>RE: ticks T+2 to T+6 entity skipped
  NET->>CA: arrives at E about T+3.5
  CA->>IB: spawn at pose T, one sample
  Note over IB: R about T-3.5, HeldOldest, drawn ahead of the delayed shooter
  CA->>NET: ack b0
  Note over IB: R reaches T, one sample, HeldNewest, still stationary
  NET->>RE: ack lands about T+6.5, flight closed
  RE->>NET: tick T+8 Delta b0 to b8
  NET->>CA: arrives about T+11.5
  Note over IB: R about T+4.5 bracketed by T and T+8, moves with a forward jump
```

Host seat: `spawn_remote` and `advance` run in the same tick and `EntityRegistry::spawn` seeds previous = current, so the flight moves from its first frame. The shot leaves the live eye while the avatar draws `PRESENTATION_DELAY_TICKS` behind: a lead, not a freeze. A marched splash flight holds on its FIRE tick only (`SplashMarch::step`), one tick. Agent-read, not re-verified this session.

## Observer cues and despawn

Observer fire and impact cues carry sound and impact bursts, never the flight (`spawn_observer_impact_bursts`). The fire cue plays on arrival, already ahead of the delayed avatar. Tombstones apply on receipt (`EntityRecord::Despawn` → `apply_despawn`); a reason-1 despawn materializes the impact flash at the registry Transform.

- Every applied record writes the newest received pose into the registry Transform, and `sample_into_registry`'s `set_presentation_transform` writes the same component. Hiding while sampling continues would put the flash at a sampled pose, not the last received one. This is why the gate skips the pose write.
- `apply_despawn` emits the flash only for an entity carrying `DescriptorProvenance` from `materialize_armed_remote_projectile`. Deferring `RemoteEntityMaterialize` while hidden would defer that provenance, so a tombstone on a hidden, unmaterialized projectile would show none, and the visuals' spawn tick would shift. This is why a hidden entity materializes on arrival.

## Tests that pin today's behaviour

- `join_budget_flight_waits_for_qualifying_sequence_then_repends_latest_after_loss` asserts an empty snapshot for a moved in-flight entity. It changes.
- `join_budget_older_baseline_ack_cannot_hide_newer_state_or_release_newer_flight` asserts an empty snapshot for a moved in-flight entity. It changes to carry the resend.
- `conditioned_link_delivers_and_materializes_enemy_before_spawn_windup_expires` asserts a drawable mesh on mapping, inside the spawn attack windup. It keeps passing, since materialization stays on arrival, but a mesh on mapping no longer means drawn. It must also assert the enemy draws from its emergence frame.
- `target_older_than_oldest_holds_oldest`, `transform_only_entity_without_transform_history_holds_on_starvation` pin the buffer contract; the gate sits above it.
- `same_tick_enemy_projectile_events_replicate_interpolate_and_retire_independently` and helper `ack_current_entity_baseline` ack synchronously and sample only between two samples; they never see either term.

## Lossy-link commitment

`plans/done/coop--lossy-link-delivery` AC P15 bounds a new entity's freeze to one snapshot past a single lost ack; the freeze itself was accepted. `relay_latency_cost_test` measures it:
- `lost_ack_delays_a_new_entitys_first_delta_by_at_most_one_snapshot` uses a moving entity and asserts one `FullBaseline` per run.
- `reordered_baseline_with_a_lost_ack_sends_the_baseline_once` (ignored finding): a reordered baseline snapshot plus a split ack closes the flight uncovered, the host re-sends, and the entity freezes another round trip.

Under this brief a moving entity's repeated `FullBaseline` is the fix, so both measure frozen snapshots instead.

## Rejected rivals

- **A `Delta` spawns an unmapped entity.** A delta already carries the full component set and metadata, so the host could drop the in-flight skip. It changes what a record kind means and how repair works. The full-baseline resend gets the same result with no change in meaning.
- **Launch velocity on `WireProjectilePresentation`** so one sample extrapolates. Projectile-only, moves `SNAPSHOT_VERSION`, and still draws the body ahead of the muzzle.
- **Both ends of life on the render timeline.** The tombstone applies on receipt, and `apply_despawn` takes the flash from the registry Transform, so a drawn remote flight likely vanishes short of the wall today. Deferring retirement needs the contact pose on the tombstone. The spawn end is fixable on its own, so the end is a follow-up brief.

## Flight closing

`apply_ack` keeps a flight while the ack's sequence trails `BaselineFlight::sent_sequence`. Moving that sequence to each resend would keep an entity that changes every snapshot in flight forever, on `FullBaseline`s for its whole life. Any acked baseline for the entity should close the flight.

## Ordering pins

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| O1 | Epoch boundary across level unload and demotion | Both resets keep the client's latest accepted sequence and reset InterpolationDelayState; time sync keeps its estimate, so the next frame names a render tick before the new epoch's first snapshot arrives | The opening window is a marker both resets re-arm, never "no snapshot accepted yet" and never "clock not yet named"; it ends when the render tick reaches the first accepted snapshot's tick; production sampling and client_sample_interpolation_at read the same marker and the same render tick |
| O2 | Ack of the first send lands after newer resends | Host sends FullBaseline b0 at S0, resends b1, b2 at S1, S2; ack (S0, b0) arrives after S2 | Flight closes on that ack; next snapshot carries Delta b0→current; no further FullBaseline; the ack of b2 then ends the delta |
| O3 | Resend overtakes the original | S0 (b0) delayed; S1 resend (b1) arrives first | Client maps from S1, drops S0 as an older snapshot for a mapped id, acks b1; first sample tick is S1's; host closes on that ack and sends deltas |
| O4 | First-baseline snapshot lost | Spawn at Ts, FullBaseline at T0 ≥ Ts lost, resend at T0+2 arrives | Hidden until render tick reaches T0+2; emerges at the resend's pose; continuous after |
| O5 | Contact tombstone while hidden | Projectile hidden; resends arrive; tombstone lands before render tick reaches the first sample | No body drawn on any frame; flash at the last received pose; a flight under one snapshot flashes at its only sample |
| O6 | Readers of a hidden entity | Mapped and materialized, render tick before first sample | Body, trail emitter, dynamic light, status presentation and capsule marker read nothing from it; all start on its emergence frame |
| O7 | Render tick passes the first sample within one frame | Snap, hitch, or a first sample that arrives already behind the render tick | With two or more samples buffered, emerges at the pose sampled at the render tick; with one, emerges held at it and moves on the next sample's arrival |
| O8 | Epoch's first snapshot overtaken or lost | Epoch snapshots S0, S1; S1 arrives first; S0 arrives later and applies its first baselines as late baselines; or S0 is lost | Overtaken: entities S0 or S1 maps inside the opening window draw at their baseline pose from their first frame. Lost: S0's entities re-pend and arrive as backlog; inside the window they draw at once, after it they present from their first sample's tick |
| O9 | In-flight entity moves once, then stays still | FullBaseline b0 at S0; entity changes before S1, unchanged through S2, S3; no ack yet | S1 carries a FullBaseline at b1; S2 and S3 carry no record for it; the first qualifying ack then closes the flight as O2 does |
| O10 | Terminal pose resend lost while in flight | Projectile in flight; contact at Tc; the snapshot carrying its terminal-pose FullBaseline is lost; entity unchanged afterwards | No resend while unchanged; the next qualifying ack closes the flight uncovered; the terminal pose arrives as a Delta (or a re-pended FullBaseline if nothing was acked); the tombstone follows only after its ack; the flash lands at the contact pose |
| O11 | U4 seamless commit, teammate's first B record after the opening window | Commit unloads A by U4's path and re-arms the window; held-aside snapshots apply; the teammate's B pawn maps from a later snapshot and is gated | U4's carried teammate presentation holds until that record emerges, not until it maps; a teammate mapped inside the window hands over on its mapping frame |

## Client epoch and own pawn

- **Participation epoch on the client.** `NetClient` holds the epoch; `drain_snapshots` strips the frame and `drain_control` drops markers, so netcode never sees one. Every boundary passes a replication reset: Holding retires the epoch and runs `demote_client_state`, and a level change demotes before it unloads. `latest_sequence` survives resets, so it cannot mark the boundary; the opening window re-arms in the resets instead.
- **First join before the clock.** The client sends no time-sync probe until its epoch is active, so the render clock can be unnamed for up to the probe interval plus one round trip. Entities mapped then fall inside the opening window.
- **Own-pawn resend apply.** A mapped FullBaseline and a delta both run `maybe_arm_local_pawn` and `capture_local_reconcile`. `armed_local_pawn` surfaces on every applied local record, so "no second arming" means `ClientPrediction::arm` is a no-op for the same pawn: ring, first-record flag and teleport adoptions untouched. A FullBaseline also clears a pending reason-3 repair; the joiner gate re-enters it without sending.
