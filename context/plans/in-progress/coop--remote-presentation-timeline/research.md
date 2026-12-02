# coop--remote-presentation-timeline — research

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

- Every applied record writes the newest received pose into the registry Transform, and `sample_into_registry`'s `set_presentation_transform` writes the same component. A flash read from that Transform therefore lands at the drawn pose. Under this brief the flash point comes from the matched contact, or from the newest buffered sample when no cue matched, never from the registry Transform.
- The flash kind comes from the entity's `DescriptorProvenance`, set by `materialize_armed_remote_projectile`. Deferring `RemoteEntityMaterialize` while hidden would defer that provenance and shift the visuals' spawn tick. This is why a hidden entity materializes on arrival.

## End of flight

- **Today.** Tombstones apply on receipt (`apply_despawn`). The host publishes a projectile's tombstone only after every recipient acks its end pose (`endpoint_ready`), so the client already holds that pose as its newest sample when the tombstone arrives. The gap between the drawn contact and the tombstone is about RTT plus snapshot quantization minus the render buffer (≈ 50 ms + 2·jitter). On LAN that gap is negative, so the body vanishes short. At ≈ 100 ms RTT it is positive, so the body extrapolates into the wall for up to `MAX_EXTRAPOLATION_MICROS`, then snaps back. The reason-1 flash reads the registry Transform, which `set_presentation_transform` overwrites with the presented pose, so it lands at the drawn pose on every link, contrary to networking.md's "last applied Transform". Burst and impact sound fire on cue arrival, 50–85 ms ahead of the drawn contact.
- **Cue matching.** Client shots (`spawn_remote`), host, enemy and trap shots (`mirror_gameplay_projectile_with_descriptor_class`) all carry `WireProjectilePresentation::shot_id`, and each publishes an Impact cue with one `Contacts` contact under the same id: `finish_hit_declaration` for client shots, `projectile_impact_emissions` → `publish_observer_weapon_cues` for the rest. `WireShotId` holds the shooter's never-recycled network id, so the whole struct is unique. Projectiles never pierce or ricochet; multi-contact cues are hitscan only.
- **Cue arrival.** Cues ride reliable Input and apply in their arrival frame: burst after `net_sample_remote_interpolation`, sound in the Audio stage, named events through the named drains. A cue can precede the first record; it follows the tombstone only after several lost resends. A tombstone never precedes the first record. Today the cue carries no tick, so every cue presents on arrival, ahead of the drawn shooter and the drawn contact; this brief adds the host tick of its event.
- **Flash routes.** The flash comes from the tombstone (`apply_despawn` → `spawn_retired_projectile_presentation_flashes`); burst, sound and named events come from the cue. Firing both at retirement needs the tombstone path to skip a cue-retired projectile.
- **Splash.** A client's splash shot publishes its cue at the blast, but its marched flight ends at `MarchRelease::flight_end` with reason 0 and no flash. Host, enemy and trap splash projectiles (`FollowGameplay`) retire with the contact reason and flash.
- **Host-seat hide.** A host presentation entity's body, trail and light are host-local; snapshots carry its Transform and frozen facts only. Hiding it moves no baseline, so `endpoint_ready` gates the tombstone unchanged. Particles already emitted live out their age.
- **Host seat.** A client's straight-line flight jumps to its contact at HIT intake and fires flash, burst and sound together, then stays drawn on the wall, trail running, until `endpoint_ready`. On expiry the client's empty declaration retires the open shot about `INPUT_BUFFER_TARGET` ticks before the host flight reaches its end, and the flight ends where it stands; a late-admitted FIRE adds its lateness.
- **Range.** No distance cull exists on any path. `reference_plasma_bolt` has range 96 m against speed × lifetime 200 m, so it stops mid-air at 96 m, unflashed, on every seat; the rocket is lifetime-bound at 120 m. That is content, outside this brief.

## Tests that pin today's behaviour

- `join_budget_flight_waits_for_qualifying_sequence_then_repends_latest_after_loss` asserts an empty snapshot for a moved in-flight entity. It changes.
- `join_budget_older_baseline_ack_cannot_hide_newer_state_or_release_newer_flight` asserts an empty snapshot for a moved in-flight entity. It changes to carry the resend.
- `conditioned_link_delivers_and_materializes_enemy_before_spawn_windup_expires` asserts a drawable mesh on mapping, inside the spawn attack windup. It keeps passing, since materialization stays on arrival, but a mesh on mapping no longer means drawn. It must also assert the enemy draws from its emergence frame.
- `target_older_than_oldest_holds_oldest`, `transform_only_entity_without_transform_history_holds_on_starvation` pin the buffer contract; the gate sits above it.
- `same_tick_enemy_projectile_events_replicate_interpolate_and_retire_independently` and helper `ack_current_entity_baseline` ack synchronously and sample only between two samples; they never see either start term. Its reason-0 tombstone assertion (entity gone on apply) changes with the no-contact path.
- `remote_projectile_visual_is_hidden_from_firer_visible_to_observer_and_retires` asserts the observer visual is gone on tombstone apply and the flash comes from the retired Transform. It changes.
- `client_frame_bursts_observed_impact_cues_once_in_their_arrival_frame` pins burst on arrival. It changes: every cue now presents at its tick.
- Generic despawn tests (`despawn_drops_mapping_and_is_idempotent`, `despawn_forgets_interpolation_buffer`, `host_despawned_enemy_is_removed_and_interp_forgotten_on_client`) stay: only projectile presentations defer.
- networking.md's `Despawn.reason == 1` paragraph ("retires it … at the last applied Transform") and §Presentation events' burst route are rewritten at promotion.

## Lossy-link commitment

`plans/done/coop--lossy-link-delivery` AC P15 bounds a new entity's freeze to one snapshot past a single lost ack; the freeze itself was accepted. `relay_latency_cost_test` measures it:
- `lost_ack_delays_a_new_entitys_first_delta_by_at_most_one_snapshot` uses a moving entity and asserts one `FullBaseline` per run.
- `reordered_baseline_with_a_lost_ack_sends_the_baseline_once` (ignored finding): a reordered baseline snapshot plus a split ack closes the flight uncovered, the host re-sends, and the entity freezes another round trip.

Under this brief a moving entity's repeated `FullBaseline` is the fix, so both measure frozen snapshots instead.

## Rejected rivals

- **A `Delta` spawns an unmapped entity.** A delta already carries the full component set and metadata, so the host could drop the in-flight skip. It changes what a record kind means and how repair works. The full-baseline resend gets the same result with no change in meaning.
- **Launch velocity on `WireProjectilePresentation`** so one sample extrapolates. Projectile-only, moves `SNAPSHOT_VERSION`, and still draws the body ahead of the muzzle.
- **A terminal flag or contact pose on the tombstone.** Gives the client the end before the render tick reaches it, but moves `SNAPSHOT_VERSION`. The impact cue already carries the contact for every projectile kind; its new tick moves only `WIRE_VERSION`.
- **Keep the cue unchanged.** No version bump, but a cue that beats its projectile's first record fires burst and sound on arrival, ahead of the drawn contact, and fire and hitscan cues stay ahead of the drawn shooter. Rejected by the owner.
- **A tick plus a projectile-or-hitscan kind on impact cues only.** Once every cue carries a tick, matching a mapped projectile already tells the two apart, and fire cues gain the same alignment.
- **Stamp the end-pose snapshot's tick.** The cue is built inside the fixed tick, before that snapshot is stamped; holding cues to the snapshot couples them to send cadence. The host tick of the contact plus the first-sample-at-or-after rule reaches the same contact.
- **Retire at the terminal sample's tick.** The client does not know a sample is terminal until the cue or tombstone, and a step-back at HIT intake or a marched flight's end can lie past the contact; a spatial clamp at the contact plane covers both.
- **Every despawn at the render tick.** Symmetric with the start gate, but gibs, pickups and departing pawns have non-drawing readers; a separate brief, which can reuse the drawn state at the presented pose.
- **Per-reader hidden checks.** Each reader consults a marker or the gate. `E17--mover-relative-rider-presentation` rejected a hand-kept reader list for the presented pose; a later reader would draw a hidden body.
- **Every reader through the blended presented pose.** One seat, but sprites skip the blend on purpose; routing them through it changes single-player and host sprite draws. The presentation surface carries visibility without changing the pose each reader takes.

## Flight closing

`apply_ack` keeps a flight while the ack's sequence trails `BaselineFlight::sent_sequence`. Moving that sequence to each resend would keep an entity that changes every snapshot in flight forever, on `FullBaseline`s for its whole life. Any acked baseline for the entity should close the flight.

## Ordering pins

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| O1 | Epoch boundary across level unload and demotion | Both resets keep the client's latest accepted sequence and reset InterpolationDelayState; time sync keeps its estimate, so the next frame names a render tick before the new epoch's first snapshot arrives | The opening window is a marker both resets re-arm, never "no snapshot accepted yet" and never "clock not yet named"; it ends when the render tick reaches the first accepted snapshot's tick; production sampling and client_sample_interpolation_at read the same marker and the same render tick |
| O2 | Ack of the first send lands after newer resends | Host sends FullBaseline b0 at S0, resends b1, b2 at S1, S2; ack (S0, b0) arrives after S2 | Flight closes on that ack; next snapshot carries Delta b0→current; no further FullBaseline; the ack of b2 then ends the delta |
| O3 | Resend overtakes the original | S0 (b0) delayed; S1 resend (b1) arrives first | Client maps from S1, drops S0 as an older snapshot for a mapped id, acks b1; first sample tick is S1's; host closes on that ack and sends deltas |
| O4 | First-baseline snapshot lost | Spawn at Ts, FullBaseline at T0 ≥ Ts lost, resend at T0+2 arrives | Hidden until render tick reaches T0+2; emerges at the resend's pose; continuous after |
| O5 | Contact cue while hidden | Projectile hidden; its matched impact cue lands before the render tick reaches its first sample | It emerges at its first sample's tick, flies to the contact, and retires there with flash, burst and sound; nothing fires earlier |
| O6 | Readers of a hidden entity | Mapped and materialized, render tick before first sample | Body, trail emitter, dynamic light, status presentation and capsule marker read nothing from it; all start on its emergence frame |
| O6a | Readers that bypass the presented pose today | Hidden entity mapped and materialized; sprite-bodied projectile, trail, follow light, ghost, status, capsule marker | Mesh bodies, mesh follow lights and non-sprite ghosts read `interpolated_transform`. Sprite display copies, trail emitters, sprite follow lights, billboard ghosts, status presentation and the remote capsule marker read `Transform` directly; sprites skip the blend on purpose. Each moves onto the registry's presentation surface, keeping the pose it reads today. The damaged-enemy overlay anchor also reads `Transform`. The light bridge keeps packed lights across frames, so hiding a light needs the same removal upload a despawn sends, or a body hidden at its contact keeps its follow light at the wall |
| O7 | Render tick passes the first sample within one frame | Snap, hitch, or a first sample that arrives already behind the render tick | With two or more samples buffered, emerges at the pose sampled at the render tick; with one, stays hidden until the second arrives (owner ruling: emerging held was the residual pause), unless a newer snapshot omitted it as unchanged, when it emerges held |
| O8 | Epoch's first snapshot overtaken or lost | Epoch snapshots S0, S1; S1 arrives first; S0 arrives later and applies its first baselines as late baselines; or S0 is lost | Overtaken: entities S0 or S1 maps inside the opening window draw at their baseline pose from their first frame. Lost: S0's entities re-pend and arrive as backlog; inside the window they draw at once, after it they present from their first sample's tick |
| O9 | In-flight entity moves once, then stays still | FullBaseline b0 at S0; entity changes before S1, unchanged through S2, S3; no ack yet | S1 carries a FullBaseline at b1; S2 and S3 carry no record for it; the first qualifying ack then closes the flight as O2 does |
| O10 | Terminal pose resend lost while in flight | Projectile in flight; contact at Tc; the snapshot carrying its terminal-pose FullBaseline is lost; entity unchanged afterwards | No resend while unchanged; the next qualifying ack closes the flight uncovered; the terminal pose arrives as a Delta (or a re-pended FullBaseline if nothing was acked); the tombstone follows only after its ack; the flash lands at the contact pose |
| O11 | U4 seamless commit, teammate's first B record after the opening window | Commit unloads A by U4's path and re-arms the window; held-aside snapshots apply; the teammate's B pawn maps from a later snapshot and is gated | U4's carried teammate presentation holds until that record emerges, not until it maps; a teammate mapped inside the window hands over on its mapping frame |
| O12 | Matched cue, drawn body short of contact | Cue arrives about one way after contact; render tick still D behind | Cue's burst, sound and named events held; flight clamped at the contact plane; all fire with the flash on the frame the drawn body reaches it |
| O13 | Tombstone before drawn contact (low RTT) | Terminal pose and tombstone both land before the render tick reaches the contact | Tombstone acked on receipt; entity kept under a retiring entry with its buffer; retires at the contact; one flash |
| O14 | Drawn contact before tombstone (≈100 ms RTT) | Render tick reaches the contact; tombstone still an ack round trip away; a resend for the id may still arrive | Entity hidden, sampling stopped, mapping kept; a resend or repair spawns nothing; the tombstone clears the mapping with no flash |
| O15 | Projectile cue before the first record | Cue lands while the id is unmapped (first snapshot lost, deferred, or overtaken); the projectile maps before the render tick reaches the cue's tick | Held: nothing fires on arrival; the projectile flies to the contact and retires there with flash, burst and sound together |
| O16 | No contact | Range or lifetime expiry, reason-0 tombstone, no projectile cue | Draws to the newest sample, which is the host's retained end pose, and retires there unflashed; no extrapolation past it after the tombstone |
| O17 | Cue tick against the end-pose snapshot | The contact is set on an odd tick, on the first tick of a host frame that runs several fixed ticks, or at march resolution before the release publishes the cue | The cue names the host tick of the contact; the snapshot carrying the end pose may be stamped later; the client retires when the drawn body reaches the plane or the render tick reaches the first received sample at or after the cue's tick, so never short of the contact. The cue's tick is the stamp a snapshot serialized right after the event's fixed tick would carry: the in-tick counter plus two, the same stamp the event's state first rides |
| O18 | Emergence and contact on one frame | The render tick snaps past both ticks; or the first record is already the end pose; or a budget-deferred first record's tick is at or after the cue's contact tick | Retires on the frame the render tick reaches the contact, hidden or not: flash, burst and sound fire there at the contact, once; the body draws on no frame away from the contact |
| O19 | Impact presented before its projectile maps | Render tick reaches the cue's tick with the id unmapped; the first record arrives afterwards | Burst, sound and named events fired at the contact without a flash; the record maps hidden and is never drawn or flashed; its tombstone clears it. The record of presented shot ids that makes this possible lives until the projectile's tombstone |
| O20 | Cue after the tombstone, body still flying | Tombstone applied, body retiring toward its contact; its cue lands afterwards | The cue matches the retiring body by whole shot id; the body clamps at the contact and retires there with flash, burst and sound together, once |
| O21 | Contact tombstone with no matched cue | Reason-1 tombstone lands; the cue is still being resent, or never arrives | The body flies to its newest sample, the contact pose, and flashes there; a cue matched later fires its burst and sound on arrival; no second flash |
| O22 | Cue after the drawn body crossed the contact plane | A client shot's HIT is lost and resent; host samples overshoot the wall, then step back at HIT intake; the drawn body passes the plane before the cue lands | Retires on the frame the cue is known and the plane or tick condition holds; no frame after the cue draws the body past the plane; frames before it may |
| O23 | Splash march resolves before its declaration binds | The host march finds its contact and publishes the flight's end; the declaration binds later and releases the blast; or the release finds the flight standing past the blast | Host and observers flash once, at the blast point, on the frame the blast presents (host: release; observer: drawn contact); never at the flight's end pose, never twice |
| O24 | Demotion while a body retires | Tombstone applied and body still flying toward its contact (O13), or hidden awaiting its tombstone (O14), or a cue held; the client demotes without a level unload | Every retiring body is despawned from the registry, not only forgotten; held cues are dropped unfired; after re-promotion nothing from the old epoch draws or fires |
| O25 | Held-cue store at its bound | Store full of unmatched cues; another cue arrives | The earliest-tick cue among the held and the arriving ones presents; no cue is dropped unfired; a shot's activate cue never presents after its impact; matched cues are not counted and never released early |
| O26 | Contact with a zero normal | A client's declared normal falls outside tolerance; the host keeps the point and sends a zero normal | The clamp plane passes through the contact point, normal to the flight's direction, as for every contact; the body retires there with flash, burst and sound |
| O27 | Cue tick already passed on arrival | A reliable resend after an outage, or a render-tick snap past held ticks | Presents on its arrival frame, once; never dropped as stale |
| O28 | Cue before the render clock | First join; a cue arrives before time sync names a render tick | Presents on arrival, as remote avatar states and opening-window entities do |
| O29 | Cues sharing a tick | A hitscan shot's activate and impact cues share tick and shot id; or many cues land on one tick | Both kept; present in tick order, then arrival order; scripts see `activate` before `impact`; ghost attribution reads the activate cue first |
| O30 | Render tick holds | Snapshot starvation, or an estimate step-back past the snap bound, while cues keep arriving | Held cues wait; the render clock's snap bound ends every hold, and the held cues whose tick it passes present on that frame; never dropped |
| O31 | Anchor resolved late | A cue held for several frames; its shooter moved, despawned or is still hidden | Anchor and shooter resolve on the presentation frame; a cue never waits for a hidden shooter to emerge; names and payloads match today's |
| O32 | Contact on the local pawn | An enemy projectile or remote hitscan hits the local player; its damage applies on arrival | The impact presents on arrival with the damage, with flash for a mapped projectile; the shot's held activate cue presents with it; the incoming projectile draws on no later frame |
| O33 | Pain and death due together | A slew or hitch brings an enemy pain and death state due on one frame | Death applies; the pain is skipped, as for remote players (moved from `coop--predicted-combat-feedback` P10) |
| O34 | Queued enemy states across a reset | Enemy states still queued when a level reset, demotion or despawn lands | The reset or demotion clears every enemy queue, and a despawn drops its entity's queue; nothing queued before applies afterwards (moved from `coop--predicted-combat-feedback` P24), including to an entity materialized after the reset |
| O35 | Late client hitscan HIT | A client's hitscan HIT reaches the host late | Its impact cue's tick is the HIT ingestion tick, so its sparks present after the drawn fire by that lateness; accepted |
| O36 | Local-pawn contact before its projectile emerges | An enemy or trap projectile hits the local pawn while its projectile is hidden or still unmapped | The local-pawn rule wins over O5 and O15: the impact presents on arrival, with a flash only when the projectile is mapped; a hidden projectile retires on that frame and never emerges; an unmapped one's id enters the presented-impact record, so its first record maps undrawn and unflashed; the tombstone adds no flash |
| O37 | Local-pawn hit and its health on separate channels | The impact cue rides reliable Input; the local pawn's health rides a snapshot; loss, jitter or a resend lands one first | The cue presents on its own arrival frame and never waits for the health change, nor the health for the cue |
| O38 | Multi-contact cue touching the local pawn | A pellet hitscan puts some contacts on the local pawn and the rest elsewhere | The whole cue presents on arrival with its shot's held activate cue; a cue is never split across frames, and its named impact event fires once |
| O39 | Death state and removal close together | A policy removes a killed enemy sooner than the interpolation delay, or a second hit gibs a fresh corpse | The tombstone is acked on receipt; the enemy stays drawn, presentation only, until the render tick reaches the tombstone's tick; its death state applies at its own tick first, so the clip starts and plays until removal |
| O40 | Enemy state and cue on one host tick | An enemy enters its attack state and fires on one tick; or a killing impact and the death state share a tick | The state queues at the stamp of the first received snapshot carrying it, never earlier than the cue's tick: the clip never leads its cue, and on a lossless link trails it by at most one snapshot interval |
| O41 | Matched cue at the bound or arriving stale | Store full, or a matched cue's tick already passed | A matched cue is never released early; a stale matched cue retires its projectile at the contact under the render-tick-past rule, with flash, burst and sound together |
| O43 | Splash on the local pawn from a world contact | An enemy splash projectile strikes the floor beside the local pawn; its blast damages it | The cue lists the local pawn among its damaged pawns and presents on arrival with the damage, as a direct hit does |
| O44 | Arriving cue earliest at the bound | Store full; the arriving cue's tick precedes every held cue's | The arriving cue presents on its arrival frame; tick order holds |
| O45 | Enemy state inside a named-clock opening window | Relevel or re-promotion; an enemy maps inside the window | Its first record's state applies on its mapping frame with its baseline pose; later states queue |
| O46 | Emergence offset against the sampled flight | A player's shot emerges with its launch point behind and beside its sampled pose; the sampled flight advances each frame | The emergence frame draws at the launch point; the drawn pose moves forward along the flight on every frame the sampled flight advances, each step at most twice that frame's sampled step; the offset reaches zero by the frame the sampled flight has travelled max(120 ms of flight, 1.1 × the starting offset's length) |
| O47 | Contact inside the blend | Point-blank shot: its contact becomes known (client: matched cue; host: contact point) while the offset is non-zero | From that frame the remaining offset collapses with the sampled flight's remaining travel to the contact plane (O62), so it is zero on the frame the sampled flight reaches the plane and the shot retires there: same frame and flash point as without the offset. Owner ruling: the ball reaches the wall. The retirement frame draws no body on either seat, so the ruling is met as zero offset by retirement, with each earlier frame's body behind its sampled pose along the flight and its offset shrinking in proportion to the sampled flight's remaining travel to the plane; a cue matched only a frame before the drawn contact (lossy, O22) leaves the last drawn frame short by its remaining offset. That stretch is exempt from the twice-the-sampled-step bound; it still moves forward and never crosses the plane. A contact known with the sampled flight already at the plane zeroes the offset on the retirement frame. A contact due at or before emergence (O18) retires before any offset is seeded |
| O48 | No drawn shooter at emergence | The shooter is unmapped, still gated, despawned, the local pawn, or not a player pawn (enemy, trap) | No offset is seeded; the shot draws at its sampled pose as the no-drawn-shooter emergence row states |
| O49 | Implausible starting offset | The shooter teleported or respawned, or its drawn pose and the shot disagree past the bound | No offset is seeded when the offset is non-finite, under 1 cm, or longer than its bound (6 m covers the measured 45/60/5 worst case of about 4 m) |
| O50 | Offset readers | The offset is non-zero; client retirement, the clamp plane, host serialization and the host's marched cursor read the flight; draw paths read the surface | Only surface reads include the offset; `Transform` stays the sampled pose on the client and the authoritative flight on the host |
| O51 | Starvation or snap during the blend | After emergence the render tick holds at the newest sample, or snaps forward | The blend is parameterised by the sampled flight's travel since emergence, so the offset holds while the flight holds and never steps backward; a snap advances it with the flight |
| O52 | Offset lifetime | Retirement, tombstone sweep, despawn, identity clear, level unload or demotion mid-blend; on the host, the contact undraw, the path finishing (range or lifetime end, a refused or dropped march), flight removal or `despawn_all`; a later spawn reuses the slot | The shot's offset ends with its presentation state and the registry offset is zero; a new spawn starts at zero |
| O53 | One-sample emergence of a player's shot | A newer snapshot omitted it as unchanged, so it emerges held on one buffered sample (O7 permits only this); its second sample arrives frames later. Or its first two samples coincide | No offset is seeded: no flight direction or speed exists on its emergence frame. It draws at its sampled pose and gains no offset when its second sample arrives. No drawn pose is non-finite |
| O54 | Launch point not behind the shot | The muzzle is obstructed so the shot launches from the eye; or the shooter backs away under the host seat's delay; the launch point lies level with or ahead of the sampled pose along the flight, possibly past the wall's contact plane | No offset is seeded unless the launch point lies behind the sampled pose along the flight. A seeded offset therefore never carries the drawn pose further along the flight than its sampled pose, so no drawn frame crosses the clamp plane and none steps backward |
| O55 | Offset through every surface pose read | The offset is non-zero; draw paths read the pose through the surface's generic component read, its kind iterator, its blended read or its offset read | Every pose a draw path takes from the surface includes the offset: the mesh body and its cull pose, the sprite body, trail origin, follow light, billboard ghost and overlay anchor. No draw path reads a pose through the surface that leaves it out; the generic component read and the kind iterator refuse `Transform` rather than hand one out |
| O56 | Host seat, render rate apart from tick rate | A client's model-bodied shot blends between ticks by alpha while a sprite-bodied one draws its raw pose; frames run several to a tick, or one frame runs several ticks | Each reader's drawn pose moves with its own pose: the offset blends with the transform it rides, so a mesh body and its follow light draw the alpha blend of pose plus offset and a sprite body, trail and follow light draw the raw pose plus the raw offset. Each starts at the launch point on its first drawn frame, moves on no frame its own pose holds, and steps at most twice its own pose's step that frame |
| O57 | Launch point on the seed frame | Host: the fixed tick restores each client pawn's authoritative pose and spawns and steps the flight; `host_present_client_pawns` then writes the pose drawn `PRESENTATION_DELAY_TICKS` behind. Client: remote sampling and the pose-input pass write the avatar's pose and aim. The shooter strafes, turns or crouches | The launch point reads the shooter's pose, stance eye height and aim as drawn that frame (aim yaw from its presented rotation and its drawn aim pitch, never its lower-body travel heading), after both writers and before ghost links and every collector; s0 is the flight's pose on that frame. On the host it never reads the authoritative pose the tick ran on |
| O58 | Teleport between the drawn avatar and the fire | The shooter fires within the presentation delay after a teleport, respawn or launch of under the offset bound; its drawn avatar still stands at the source | No offset is seeded when the shooter's drawn pose and its pose at the fire lie in different teleport generations (the fire read on the observing seat's own clock: the client the shot's first-sample tick, the host the flight's spawn tick minus one; the wire `start_tick` is in the shooter's clock); the shot draws at its sampled pose and never slides across the teleport |
| O59 | Shooter and shot emerge on one frame | A pawn mapped mid-session fires at once; its first sample's tick and its shot's coincide | The shot seeds from the shooter's drawn pose that frame, whatever order the gate visits the two in |
| O60 | Player's shot mapped inside the opening window | First join, relevel or re-promotion; a teammate's shot maps inside the window | No offset: it never leaves the gate and draws its baseline pose from its mapping frame, as every window entity does (O8) |
| O61 | Shooter changes mid-blend | After the seed the shooter turns, moves, teleports, respawns, is hidden or despawns | The offset is fixed at the seed and never re-reads the shooter; the shot's drawn path is the one it takes with the shooter standing still |
| O62 | Contact known inside the blend, far or before the seed | A player's shot's contact becomes known while its offset is non-zero, with the contact plane beyond the travel O46 pins; or it is known before the seed (client: a cue matched while hidden; host: a HIT ingested in the ticks before the seed frame) | The collapse never slows convergence: the weight is the smaller of the O46 weight and the collapse weight, so the offset is zero by the travel O46 pins or by the contact plane, whichever comes first. A contact known before the seed collapses from the seed frame, with the seed's full weight at zero travel. No weight is non-finite |
| O63 | Offset previous and current per seat | Client: the presented pose is written with previous equal to current, and no tick shifts it. Host: each tick shifts previous and steps current, and the first drawn frame already has them apart | The client writes the offset's previous equal to its current, as its presented pose does, so a mesh body draws pose plus offset at every frame alpha. The host seeds previous and current so that each, added to its own transform, is the launch point, and shifts the offset's previous with the transform's |
| O64 | Host blend pose and the seed tick | Host renders several frames per tick; the offset's current pairs with the flight's raw pose and its previous with the shifted pose | The host's travel p reads the flight's own raw pose, updated in the frame pass after the ticks; a model-bodied shot draws at its launch point through the rest of its seed tick, as a sprite body holds each tick, and moves once its own blended pose passes the flight's pose at the end of the seed tick; "the sampled flight" in the host-seat rows is that raw pose |
| O65 | Blend input on both seats | Each frame the blend reads a pose to measure travel while the surface already returns pose plus offset | p reads the raw Transform, never a surface read: on the client the sampled pose the gate presented this frame, on the host the flight's raw pose (O64); "the surface pose s" in the Blend means that raw pose |

## Client epoch and own pawn

- **Participation epoch on the client.** `NetClient` holds the epoch; `drain_snapshots` strips the frame and `drain_control` drops markers, so netcode never sees one. Every boundary passes a replication reset: Holding retires the epoch and runs `demote_client_state`, and a level change demotes before it unloads. `latest_sequence` survives resets, so it cannot mark the boundary; the opening window re-arms in the resets instead.
- **First join before the clock.** The client sends no time-sync probe until its epoch is active, so the render clock can be unnamed for up to the probe interval plus one round trip. Entities mapped then fall inside the opening window.
- **Own-pawn resend apply.** A mapped FullBaseline and a delta both run `maybe_arm_local_pawn` and `capture_local_reconcile`. `armed_local_pawn` surfaces on every applied local record, so "no second arming" means `ClientPrediction::arm` is a no-op for the same pawn: ring, first-record flag and teleport adoptions untouched. A FullBaseline also clears a pending reason-3 repair; the joiner gate re-enters it without sending.

## Emergence offset

Owner ruling after the play test: a player's projectile observed on another seat starts beside its drawn shooter. Read from the drawing code after the play test; the diagnosis measured the gap it closes.

- **The gap.** Every seat launches from eye ∘ placement ∘ `muzzleOffset` (`crates/sim/src/weapon/mod.rs`, `muzzle_world_origin`, `resolve_muzzle_launch_origin`). For the reference plasma rifle that is 1.94 m ahead, 0.59 m right and 0.21 m below the eye (`content/dev/scripts/reference-projectiles.ts`). An odd fire tick adds one tick of flight (0.667 m) before the first record, and the host steps a client's shot once on its spawn tick, another 0.667 m.
- **Why not the drawn barrel.** No player third-person weapon bake (`content/dev/models/cyberpunk_weapons/*/exo_red.gltf`) has a `muzzle` node, and `muzzleOffset` is viewmodel mesh-local, not bake space. Adding the node needs a Blender rebake. The anchor below swaps for the barrel later without touching the blend.
- **Launch point.** The shooter's drawn eye (its presentation-surface pose raised by its eye height for its drawn stance) plus a fixed held-gun offset in its drawn aim frame (aim yaw from the presented rotation and the drawn aim pitch, clamped 1 mrad inside vertical so a straight-up or straight-down aim keeps its yaw, not the lower-body travel heading): about 0.5 m forward, 0.25 m right, 0.3 m down, an engine constant tuned in play. The drawn eye height is not presented today: the wire carries `capsule_eye_height` and the interpolation sample drops it, and the host holds only the live eye; both need it at the drawn tick (O57). The client sets a remote avatar's pose and animation in `net_sample_remote_interpolation` and its aim inputs in `update_client_presentation_pose_inputs`; the host sets a client avatar's delayed pose, aim and pitch in `host_present_client_pawns`. The frame slot after `host_present_client_pawns` and before `update_ghost_links` sees both seats' final avatar poses and precedes every reader but the client overlay anchor (which runs earlier and anchors only damaged enemies, never an offset carrier): ghost links, the emitter bridge's trail emission, the light bridge, particle collection and mesh collection.
- **Shooter.** Client: `WireProjectilePresentation::shot_id.pawn`, eligible when mapped, drawn (`presentation().draws`), a remote player and not the local pawn. Host seat: `StraightLine` flights only (client shots), shooter from the shot id's pawn through the allocator; `FollowGameplay` flights and gameplay projectiles are untouched. Seeding runs in the frame pass, never inside the host's fixed tick, where client pawns carry their live poses (O57).
- **Where the offset lives.** Not in `Transform`: on the host the flight's `Transform` accumulates the flight and is serialized, and the marched cursor reads it; on the client `retire` reads it. The registry gains an emergence-offset column beside the drawn flag ("presentation offset" already names the local pawn's reconcile smoothing), zeroed on spawn and despawn, with one setter. `PresentationSurface::interpolated_transform` adds it, and a new by-value `PresentationSurface::transform` returns the raw pose plus the offset; the surface's generic component read and kind iterator refuse `Transform`, so no draw path can read a pose without it. The surface readers that read `Transform` today move onto that read: mesh render, particle render, emitter bridge, light bridge, billboard ghosts, runtime movers and netcode's remote positions (research O6a lists them).
- **Blend.** Seeded on the first frame the shot draws from the sampled pose s0, the flight direction d (client: the first two buffered samples at or after the shot's first-sample tick, the segment it draws on, so a later snap-back in the buffer cannot reverse d; a shot that emerged on one sample, which O7 permits, seeds nothing, O53; host: the flight's direction and speed), and o = launch point − s0, only when o·d < 0 (O54). L = max(1.1·|o|, |v|·0.120 s). Each frame, from the raw pose s (O65): p = max(p_prev, (s − s0)·d), w = 1 − p/L; at w ≤ 0 the offset is zero and the entry ends; otherwise offset = w·o. Since o·d < 0, the drawn pose never runs ahead of the sampled flight along d, so it never crosses the clamp plane. Once a contact is known at travel p_c, with the weight w_k at travel p_k on that frame, w = min(1 − p/L, w_k·(p_c − p)/(p_c − p_k)) thereafter, zero once p ≥ p_c; a contact known before the seed uses p_k = 0, w_k = 1 (O47, O62). The host also knows the flight's nominal path end (origin + d·min(range, speed·lifetime)) and collapses onto that plane from the seed with p_k = 0, w_k = 1, so a shot whose path is shorter than L still converges by its end; w is the minimum of the uncollapsed weight and every collapse, and a later contact's collapse starts from that frame's weight, so w never rises. The client cannot know the path end: a client-seen shot whose path ends inside its blend holds its offset until retirement (no authored player projectile does; they fly 96–128 m). The registry offset carries a previous and current value blended by the same alpha as the transform it rides (O56, O63): the client writes previous equal to current, as its presented pose does; the host seeds both so each, added to its own transform, is the launch point, and shifts the offset's previous when its transform's previous shifts. This guarantees the emergence frame draws at the launch point, forward motion whenever the flight advances, a step at most |Δs|·(1 + |o|/L) ≤ 1.91·|Δs|, and convergence by max(120 ms, 1.1·|o|/|v|) of flight.
- **Stores.** Client: blend state rides the per-projectile presentation state the client already keys by network id, seeded on the gate's emergence frame and ended with that state on convergence, `retire`, identity clear and both resets; no separate store or bound. Host: a per-flight field on `StraightLine`, ended on convergence (including when its path finishes, which covers a refused or dropped march frozen short of its end), at each `set_drawn(false)`, on flight removal and in `despawn_all`; a flight whose path already finished never seeds. Pure blend math in its own netcode module, shared by both.
