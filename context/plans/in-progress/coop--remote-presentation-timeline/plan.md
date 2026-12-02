# coop--remote-presentation-timeline — plan of record

mode: resumable
status: approved
read at: 33060f52

Brief read at 545ac7ad. No file under `crates/net`, `crates/netcode`, `crates/entities` or the cited `crates/postretro` seams changed between 545ac7ad and 33060f52. Every symbol cited by Decisions and Path was re-opened at 33060f52 and exists with the cited behaviour: the in-flight skip (`encode.rs` `encode_for_client_with_sequence`), the one-path `entity_record`, sequence-gated flight closing (`ServerReplication::apply_ack`), in-place mapped `apply_full_baseline`, on-receipt `apply_mesh_animation_state` for non-avatar meshes in `apply_components_to`, the avatar `queue_correction` precedent, `sample_into_registry` with no hide state, `set_presentation_transform` / `interpolated_transform` in `postretro-entities`, `WeaponCue` without a tick, and `HostProjectilePresentations::advance` gating on `endpoint_ready`.

## Corrections
- Wire format: `damaged_pawns` is "bounded by the session's seat count". `postretro-net` cannot depend on `postretro-foundation`, where `SESSION_PLAYER_CAPACITY` (= `MAX_CLIENTS + 1` = 9) lives. Planning around it with a net-side `MAX_WEAPON_CUE_DAMAGED_PAWNS = 9` that `WeaponCue::is_valid` enforces, plus a netcode drift guard asserting it equals `SESSION_PLAYER_CAPACITY`. Same meaning: a list past the seat count is rejected.
- Load AC's "transport's per-tick allowance" is `ConnectionConfig::available_bytes_per_tick` (60 000 bytes, `crates/net/src/transport.rs`). The load run asserts against that constant.
- `WIRE_VERSION` is 43 at 545ac7ad and at 33060f52; this brief moves it to 44. `SNAPSHOT_VERSION` holds at 27.
- Path: "Keep the flight's `sent_sequence` at its first send" → closing on an acked send no longer reads any sequence (`acked ≥ first send's baseline id` closes), so the sequence only gates the uncovered re-pend. That gate reads the latest send's sequence (`BaselineFlight::last_sent_sequence`), so an ack between the first send and a still-unacked resend does not re-pend the entity and re-send it through the budget. Same meaning: any acked send closes; an entity that changes every snapshot never stays in flight.
- Brief AC 4's "reordered baseline snapshot with a split acknowledgement" is `reordered_baseline_with_a_split_ack_leaves_no_frozen_snapshot` (formerly the ignored finding `reordered_baseline_with_a_lost_ack_sends_the_baseline_once`); the run asserts its baseline snapshot arrived after the next one.
- AC 14 "a marched splash shot names its march-resolution tick" → `SplashMarch::deciding_tick`: the contact tick for a host contact, or for a declared point the tick the march cursor first covered it (capped at the contact tick), never the later release tick. That is the tick the drawn body reaches the blast, which is what O17/O23 need; same meaning.
- Research §Cue matching: "the whole struct is unique" holds because every projectile activation launches one flight today. `HostProjectilePresentations::presentation_for_shot` keys on the whole shot id; a future multi-projectile shot would need a per-projectile key.
- "Player pawn" for `damaged_pawns` is an entity with `PlayerMovementComponent` and no `BrainComponent` (`sim::player_life::is_player_pawn`); damage is the health chokepoint's own verdict (`apply_damage_with_context` returned true), never re-derived geometry.

## Delegated answers
- **Held-cue store bound** — 256 unmatched cues per client. A cue is held at most one interpolation delay (`MAX_DELAY_MICROS` 250 ms) plus the render clock's snap bound (`RENDER_TARGET_SNAP_TICKS`, 30 ticks ≈ 0.5 s), ≈ 45 ticks; 256 covers ≈ 5.7 unmatched cues per tick sustained, about four times a 30-enemy horde firing once a second (two cues per shot). The load run reports peak occupancy and early releases against it. Matched cues wait on their projectile and are bounded by the mapped-projectile count, not this bound.
- **Sequencing with E17** — E17 is claimed (`in-progress/`) but has no `plan.md`, branch or code. This brief builds the registry's drawn flag and presentation surface in `postretro-entities` beside `interpolated_transform`, keeping every reader's current pose; E17 later adds its render-only correction behind the same surface. Whichever lands second rebases onto the other's registry edits.

## Hot paths and constraints
- Host encode (per snapshot, per client): the resend check is one `HashMap` lookup per in-flight entity; no extra allocation beyond the record it emits.
- Client presentation stage (per frame): the gate, held-cue store, retiring set and enemy animation queue reuse retained buffers; no per-frame allocation on a frame with no arrivals. Every store has a stated bound and a reset path (level unload, demotion, despawn).
- Draw readers: the presentation surface adds one flag check per entity; no new allocation or GPU work. Hiding a follow light uploads the same removal a despawn sends.

## AC-to-proof

Automated rows are numbered in brief order. Test names are proposed and may be refined at implementation; the row's assertion is fixed.

| AC | Proof | Status |
|---|---|---|
| 1 moved in-flight entity resent next snapshot; still one sends nothing | `net` unit: `in_flight_entity_that_moves_is_resent_as_full_baseline_and_still_one_is_not` | achievable as stated |
| 2 lost first baseline, moving entity spawns from next resend | netcode client apply unit: `lost_first_baseline_spawns_from_next_resend` | achievable as stated |
| 3 any ack closes flight (O2); overtaking resend spawns and closes (O3) | `net` unit `first_send_ack_after_resends_closes_flight_and_sends_delta`; relay test `resend_overtaking_original_spawns_and_closes_flight` | achievable as stated |
| 4 no frozen snapshot under one lost ack, nor reordered baseline + split ack | `relay_latency_cost_test`: rework `lost_ack_delays_…` and un-ignore `reordered_baseline_with_a_lost_ack_…` as no-freeze assertions; reordered run asserts arrival order | achievable as stated |
| 5 resends do not draw the join budget | `net` unit: `resends_do_not_count_against_join_budget` | achievable as stated |
| 6 resend payload equals post-ack delta but for kind and ids | `net` unit: `resend_record_matches_post_ack_delta_except_kind_and_ids` | achievable as stated |
| 7 regression guard: `coop--networked-by-default` AC 13 | existing bound-presentation budget test kept green | achievable as stated |
| 8 bound presentation record and mover resend in place | netcode unit: `bound_record_and_mover_take_in_flight_resend_in_place` | achievable as stated |
| 9 change once then still: one resend only (O9) | `net` unit: `in_flight_entity_changing_once_is_resent_once` | achievable as stated |
| 10 after ack, one delta per change, no duplicate record | `net` unit: `acked_entity_returns_to_one_delta_per_change` | achievable as stated |
| 11 own pawn resends reconcile in place, no re-arm/cut/ring clear | netcode relay: `own_pawn_resends_reconcile_without_rearm_or_cut` | achievable as stated |
| 12 `SNAPSHOT_VERSION` unchanged, no record field; `WIRE_VERSION` +1, old peer refused | `net` handshake/wire tests: `snapshot_version_unchanged_by_cue_tick`, `pre_cue_tick_wire_version_peer_is_refused` | achievable as stated |
| 13 impact cue names projectile id iff projectile, lists damaged pawns; activate carries neither | netcode/postretro producer tests at `finish_hit_declaration` and `publish_observer_weapon_cues` | achievable as stated |
| 14 cue tick round-trip and per-producer tick rules (O17, O35) | `net` round-trip; producer tests for client/host/enemy/trap projectile on even, odd, multi-tick-frame first tick; splash march; hitscan; late client HIT; first sample ≥ cue tick never pre-contact | achievable as stated |
| 15 nothing drawn before first sample's tick | presentation harness (fixed ~100 ms RTT, delayed acks, production render clock): `observer_draws_nothing_before_first_sample_tick` | achievable as stated |
| 16 hidden: no body, trail, light, ghost, capsule, status; via surface only; sprites unblended | harness + per-reader unit tests through the surface; source-scan test that no drawn-flag accessor exists outside the surface | achievable as stated |
| 17 first drawn frame within one frame of travel; first sample within one tick of host spawn pose | harness: `projectile_emerges_at_sampled_pose_near_first_sample` | achievable as stated |
| 18 render tick past first sample by > a frame: sampled or held emergence (O7) | harness/unit: `late_first_sample_emerges_sampled_or_held` | achievable as stated |
| 19 first baseline dropped: hidden until resend tick, then continuous (O4) | harness with scripted drop: `dropped_first_baseline_emerges_from_resend_without_second_stall` | achievable as stated |
| 20 mid-session enemy: hidden-then-continuous, clip starts on emergence | harness; extend `conditioned_link_delivers_and_materializes_enemy_before_spawn_windup_expires` | achievable as stated |
| 21 second client's pawn: hidden-then-continuous, capsule/locomotion on emergence | harness with two clients | achievable as stated |
| 22 hidden entity acked on its apply frame; host flight closes one RTT after send | harness: `hidden_entity_acks_on_apply_frame` | achievable as stated |
| 23 opening-window entities draw at once: first join (pre-clock), relevel, re-promotion, overtaken first snapshot (O1, O8) | netcode/postretro tests across both resets; production sampling and `client_sample_interpolation_at` read one marker | achievable as stated |
| 24 mover, bound record, local pawn never gated | netcode unit: `gate_never_hides_mover_bound_record_or_local_pawn` | achievable as stated |
| 25 activate cue at fire tick; hitscan impact at hit tick | end-of-life harness (100 ms and 0 ms runs) | achievable as stated |
| 26 tick-then-arrival order; activate before impact; snap release keeps all (O29) | held-cue store unit + named-drain test | achievable as stated |
| 27 passed-tick and pre-clock cues present on arrival once (O27, O28) | held-cue store unit | achievable as stated |
| 28 starvation: no early release; snap releases once (O30) | held-cue store unit driven by `InterpolationDelayState` | achievable as stated |
| 29 anchor resolves on presentation frame (O31) | frame-loop test: shooter maps, despawns, or stays hidden between arrival and tick | achievable as stated |
| 30 local-pawn contact presents on arrival with held activate first; incoming projectile retires that frame; teammate contact on render tick (O32, O37) | end-of-life harness | achievable as stated |
| 31 enemy splash damaging local pawn presents on arrival (O43) | harness or producer + store unit | achievable as stated |
| 32 local-pawn hit with hidden or unmapped projectile (O36) | store/retirement unit | achievable as stated |
| 33 pellet cue touching local pawn presents whole, one named event (O38) | store unit + named-drain test | achievable as stated |
| 34 firing client's own effects predicted, flash once, no own cue/record | extend existing client-weapon predicted-contact tests | achievable as stated |
| 35 enemy states at render tick; pain+death due together → death; pre-clock on arrival; reset/despawn clears (O33, O34) | netcode unit on enemy animation queue | achievable as stated |
| 36 local pawn, mover, non-AI mesh take state on receipt | netcode unit | achievable as stated |
| 37 enemy attack state and fire cue on one frame or state ≤ one snapshot later (O40) | lossless relay test | achievable as stated |
| 38 enemy mapped in opening window shows first state on mapping frame (O45) | netcode unit across relevel and re-promotion | achievable as stated |
| 39 enemy tombstone while death queued: drawn until tombstone tick, no hit/interaction/AI read (O39) | netcode unit + reader test | achievable as stated |
| 40 drawn body advances each frame, never past plane, retires on reaching it; step ≤ 2× median | end-of-life harness, both runs | achievable as stated |
| 41 flash, burst, sound, named events on retirement frame at contact, one flash (O12) | end-of-life harness + frame-loop drains | achievable as stated |
| 42 tombstone before drawn contact acked on receipt, body flies on (O13) | 0 ms harness run | achievable as stated |
| 43 contact before tombstone: hidden, mapped, resends spawn nothing, tombstone no flash (O14) | 100 ms harness run + unit for resend/repair while retired | achievable as stated |
| 44 cue before first record: nothing on arrival, flies and retires together (O15) | retirement unit | achievable as stated |
| 45 projectile unmapped at cue tick: burst+sound, no flash; later record never drawn (O19) | retirement unit | achievable as stated |
| 46 contact cue while hidden emerges and flies (O5); contact tick ≤ first sample tick retires on that frame at contact (O18) | retirement unit, three O18 shapes | achievable as stated |
| 47 cue after tombstone matches retiring body (O20) | retirement unit | achievable as stated |
| 48 contact tombstone without cue flies to newest sample and flashes; later cue adds burst+sound, no second flash (O21) | retirement unit | achievable as stated |
| 49 dropped client HIT: retires at cue tick or plane, never past plane after cue (O22) | relay harness with scripted HIT drop | achievable as stated |
| 50 range expiry: to last pose, unflashed, never short, no extrapolation after tombstone (O16) | retirement unit; rework `same_tick_enemy_projectile_events_…` reason-0 assertion | achievable as stated |
| 51 client/host/enemy/trap shots match by whole shot id; no cross-match | retirement unit over `WireShotId` index | achievable as stated |
| 52 client splash flashes once at blast, observers and host (O23) | host-seat + observer tests | achievable as stated |
| 53 zero-normal contact clamps and retires (O26) | retirement unit | achievable as stated |
| 54 full store: earliest-tick presents; none dropped; activate never after impact; matched never early (O25, O41, O44) | held-cue store unit | achievable as stated |
| 55 every store holds no entry past its end, stays bounded; unload/demotion clear, demotion despawns retiring bodies (O19, O24) | resource-bound unit per store + demotion test | achievable as stated |
| 56 host stops drawing client shot body and trail at contact; replication retains; flash/burst/sound as today | `projectile_presentation` host-seat unit | achievable as stated |
| 57 no-contact retirement reaches nominal end, early empty declaration and late FIRE | `projectile_presentation` host-seat unit | achievable as stated |
| 58 load: 45/60/5 horde, envelope ≤ `available_bytes_per_tick`; report peak, held-cue peak and early releases | `#[ignore]` measurement harness; figure recorded here | achievable as stated (measure and report beside the pass condition) |
| 59 client seat manual at 100 ms, 45/60/5, Off | owner, in-engine | manual |
| 60 host seat watching client shot | owner, in-engine | manual |
| 61 joining mid-fight under 45/60/5 | owner, in-engine | manual |
| 62 measure and report per-client snapshot bytes before/after | owner, in-engine; row 58's harness figure offered as supporting data | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Host resend: in-flight entity whose baseline id moved since its last send is resent as `FullBaseline` outside the budget; `BaselineFlight` records the last sent id; any acked baseline ≥ the first send closes the flight; lost-ack re-pend kept. Rework pinned net tests and the lossy-link pair. ACs 1–11 | integrating executor | — | done: `postretro-net` 353 pass (`replication::tests::baseline_resend_tests::*`, reworked `join_budget_flight_resends_moved_state_then_repends_latest_after_loss`, `join_budget_older_baseline_ack_closes_flight_and_deltas_to_newer_state`); netcode lib 1147 pass (`client::late_baseline_tests::baseline_resend::*`, `relay_latency_cost_test::{lost_ack_leaves_a_moving_new_entity_no_frozen_snapshot, reordered_baseline_with_a_split_ack_leaves_no_frozen_snapshot, own_pawn_resends_reconcile_without_rearm_or_cut}`). `postretro` crate suite deferred to preflight |
| 2 | Wire: `WeaponCue` gains `tick`, `projectile`, `damaged_pawns`; validation and bound; `WIRE_VERSION` 44 with old-peer refusal; producers stamp tick (in-tick counter + 2), projectile id and damaged pawns. ACs 12–14 | delegated worker, integrated by executor | — | done: `netcode::observer_cue_tick`; `publish_host_tick_cues`; `TickEvents.shot_damaged_pawns`; `HitDeclarationResult.damaged_pawns`; `presentation_for_shot`. Proof: `postretro-net` 355 pass (`weapon_cue_tick_projectile_and_damaged_pawns_round_trip_and_bound`, `cue_tick_refuses_wire_43_peers_and_keeps_snapshot_version`); netcode `ingest_hit_harness_test::observer_cue_tests::*` 8 pass (drift guard, fire tick, late HIT O35, even/odd contact, march O23, host/enemy/trap, O17 first snapshot, retired lookup); sim `shot_damaged_pawns_tests::*` 3 pass (direct, none on NPC/wall, splash O43); postretro `named_drains host_activations weapon_observ observer_cue frame_loop` 176 pass. Host's own hitscan victims share the tested `host_tick_cues` path without a dedicated test |
| 3 | Registry drawn flag and presentation surface in `postretro-entities`; move every draw reader in research O6/O6a onto it keeping its pose (mesh, sprite copies, trails, follow lights incl. removal upload, ghosts, status, capsule markers, overlay anchor); source-scan guard. AC 16 (reader half) | integrating executor (reader migration delegated) | — | done: `EntityRegistry::{set_drawn, presentation}`, `PresentationSurface`; readers on the surface: mesh (+attachments, capture), sprite bodies, light bridge (zeroed pack without reclaim, generation-forced repack, zero brightness, skipped in map-light view), emitter bridge (no emission or backlog while hidden), status emitters (ticks keep running), ghost membership (undrawn entries drop without fade), capsule marker, damaged-enemy overlay and revive markers (suppressed, entry kept), mover collector. Proof: `postretro-entities` 3 pass incl. source scan `drawn_flag_column_is_read_only_in_the_registry_and_its_surface`; `postretro --features dev-tools` reader filters 427 pass; netcode `remote_entity_positions overlay` 25 pass |
| 4 | Client presentation gate module in `postretro-netcode`: opening-window marker re-armed by both resets; emergence at first sample's tick; shared by production sampling and `client_sample_interpolation_at`; gate excludes local pawn, movers, bound records. ACs 15, 17, 18, 23, 24 (unit half) | integrating executor | 3 | done: `client/presentation_gate.rs` (`PresentationGate`: opening window Armed→Open→Closed, re-armed by `reset_for_level_unload` and `reset_for_demotion`; gated entities undrawn via `set_drawn` until the render tick reaches their first sample); both sampling entry points share `sample_into_registry`. Proof: netcode lib 1162 pass, incl. `presentation_gate::tests::*` (3) and `client::late_baseline_tests::presentation_gate::*` (4: hidden until first sample then sampled emergence; window draws at once on first join, newer snapshot, after unload and demotion; mover/bound/local pawn never gated; tombstone of a hidden entity) |
| 5 | Presentation harness: fixed-delay relay link with delayed acks and production render-clock sampling; one fixture spawns a constant-velocity projectile into a wall; enemy and second-client variants. ACs 15–24 | integrating executor | 1, 4 | start of life done: `RelayHarness::sample_remotes` runs `client_sample_interpolation` each frame on `fixed_delay_link` (45 ms each way, acks on the link). Proof: `remote_presentation_harness_test::*` 3 pass (AC 15/17 hidden-then-continuous with first sample within one tick of spawn; AC 19 dropped first baseline; AC 22 acked on apply frame while hidden, first Delta ≤ 10 frames after first FullBaseline), each failing with the gate disabled; `client::late_baseline_tests::presentation_gate::{late_first_sample_emerges_held_then_moves_on_next_sample (AC 18), remote_pawn_mapped_after_window_is_hidden_until_its_first_sample (AC 21, unit: the relay harness carries one client)}`. Open: AC 20 enemy rows land with Task 8; wall fixture lands with Task 7 |
| 6 | Held-cue store and presentation stage: tick-ordered hold, arrival/pre-clock/passed-tick release, bound 256 with earliest-tick release, local-pawn rule, late anchor resolution; frame-loop wiring before burst, sound and named drains; resets. ACs 25–34, 54, 55 (cue half) | integrating executor | 2, 4 | store done: `client/held_cues.rs` (`HeldCues`, bound `MAX_HELD_UNMATCHED_CUES` = 256, cleared by both resets); `ClientReplication::{hold_observer_weapon_cues, release_observer_weapon_cues}`; `App::release_observer_weapon_cues` runs right after `net_sample_remote_interpolation` and materializes on the release frame. Proof: `client::held_cues::tests::*` 5 pass (O29 order, O27/O28/O30, O32/O38/O43 local-pawn, O25/O44 bound); netcode lib 1172 pass; `postretro` checks. Open: matched-projectile holding (Task 7), end-to-end harness rows 25, 29–31, 34 |
| 7 | Projectile end of life: `WireShotId` index, match, clamp plane, retirement on plane or first sample ≥ cue tick, tombstone acked on receipt, retiring set, presented-impact record, `apply_despawn` flash routing, no-cue path to newest sample. ACs 40–53, 55 (retiring half) | integrating executor | 5, 6 | |
| 8 | Host enemy animation queue at render tick and enemy removal at tombstone tick (presentation only, no hit/interaction/AI read); first state on emergence or mapping frame. ACs 20 (clip half), 35–39 | integrating executor | 4, 7 | |
| 9 | Host seat: `HostProjectilePresentations` stops drawing a client shot at its contact while `endpoint_ready` gates the tombstone; no-contact flight runs to nominal end before endpoint publication; client splash flashes once at blast. ACs 52 (host half), 56, 57 | integrating executor (may be delegated) | 3 | |
| 10 | Load run and resource bounds: `#[ignore]` 45/60/5 horde measurement, store bound tests, demotion despawn. ACs 55, 58 | integrating executor | 6, 7, 8 | |
| 11 | Preflight, review panel and fix loop; report results | integrating executor | 1–10 | |
