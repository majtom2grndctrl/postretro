# S11 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay. There is no overlay on these paths: `git diff --stat 26a1227..HEAD -- crates/net/src` is empty. This is revision 2: it closes the owner-contract reading gaps the coordinator asked about and adds a cross-crate check of the version pins.

## Verdict
**request_changes.**

The wire schema, validation and ingest code paths hold under every ordering and boundary probe I ran (listed below). The extracted `records.rs` and `ingest.rs` match the old bodies exactly, apart from the new equipment lines.

The version bump is incomplete, though. Four test assertions still pin wire 47 and snapshot 29 against the live constants 48 and 30:
- one is in S11's own `handshake.rs`, the test that exists to move these pins with every bump;
- three are in files that never changed, so no review slice covers them.

These are fixed-value assertions, not timing-dependent, so they will fail at the final preflight. No focused filter recorded in `plan.md` selected them; Task 12 readiness was compile-only. The bump also lacks the per-bump test showing a wire-47 peer is refused, which every earlier bump has.

**Neither problem changes the owner contract.** Wire 47→48 and snapshot 29→30 are exactly what the brief and `plan.md` contract 7 require.

## Code findings

### 🔴 Must fix
**S11-AT-02 — `crates/net/src/handshake.rs:1758-1759` (in scope), with the same root cause at three out-of-slice sites.** Four assertions disagree with the bumped constants.

| Site | Live assertion | Live value | Result |
|---|---|---|---|
| `crates/net/src/handshake.rs:1758-1759`, in `server_vocabulary_tests::server_message_vocabulary_is_pinned_with_its_version_constants` | `assert_eq!(WIRE_VERSION, 47);` and `assert_eq!(crate::wire::SNAPSHOT_VERSION, 29);` | 48 (`handshake.rs:79`), 30 (`wire.rs:419`) | Both fail |
| `crates/net/src/transport/protocol_gate_tests.rs:162`, in `netcode_handshake_refuses_stale_protocol_clients_and_connects_a_matching_one` | `assert_eq!(transport_protocol_id(), (0x_5052_4C48_u64 << 32) \| 47);` | `transport_protocol_id()` is `(PROTOCOL_ID << 32) \| WIRE_VERSION` (`handshake.rs:82-84`), so `… \| 48` | Fails before the socket check runs |
| `crates/net/src/transport.rs:3434-3439`, in `admission_refuses_prlb_to_prlg_or_wire_32_to_46_and_admits_prlh_47` | builds `current = ProtocolVersion { app_protocol_id: 0x_5052_4C48, wire_version: 47 }`, then `assert_eq!(protocol_version(), current);` | `protocol_version()` returns wire 48 (`handshake.rs:86-91`) | Fails |
| `crates/netcode/src/state_slots/defense_slots_test.rs:212`, in `registering_a_layer_changes_fingerprint_not_wire_version` | `assert_eq!(postretro_net::handshake::WIRE_VERSION, 47);` | 48 | Fails |

- **Sequence:** run the net and netcode library tests, as the final preflight will. All four assertions are deterministic and none of the four tests is `#[ignore]`.
- **Why nothing caught it:** `handshake.rs` is in S11's diff, but only line 79 changed. `git blame` attributes lines 1755-1760 to `8fc56ec`, before the baseline. The other three files are unchanged since `cfbcaad14` and appear in no review slice (`scope.json`).
- **Expected vs actual:** the pin test's own comment says whoever bumps a constant "moves these pins with the bump". The bump to 48/30 left them at 47/29.
- **Proposed fix:**
  - Pin 48 and 30 at `handshake.rs:1758-1759`.
  - Change `| 47` to `| 48` at `protocol_gate_tests.rs:162`. Its message at `:212` says "PRLH / 47 client"; update that text to 48.
  - In the `transport.rs` admission test, set `current` to wire 48 and add a `wire_version: 47 → false` case. Rename the test and update its comment at `:3420-3433`, which says "admits a PRLH / 47 one" and lists refusals up to wire 46.
  - Pin 48 at `defense_slots_test.rs:212`.
  - Then run the four named tests, confirming the matched counts are nonzero.

### 🟡 Should fix
**S11-AT-03 — no proof that a wire-47 peer is refused; the closest test, `crates/net/src/wire/npc_equipment.rs:170-184`, does not show it.**
- The test `npc_equipment_version_gate_refuses_previous_snapshot_epoch` asserts only `assert!(crate::handshake::WIRE_VERSION > 47);`. It then rewrites `snapshot.version = 29` on a message with the current layout, which exercises only the version check in `RawSnapshotMessage::validate` (`wire.rs:892-897`).
- The refusal itself does hold structurally: `validate_handshake` requires exact equality (`handshake.rs:96-105`), and the transport id includes the wire version.
- But every earlier layout bump has a direct test showing the previous wire version is refused. Examples: `input_playout_refuses_wire_45_peers_and_bumps_snapshot_version` at `handshake.rs:1447`, `rays_pass_refuses_wire_44_peers` at `:1381`, and the per-version cases in the `transport.rs` admission test.
- `networking.md` §Version gates states "Peers at N are refused at handshake" for each bump. This bump has neither test.
- **Proposed fix:**
  - Add `npc_equipment_refuses_wire_47_peers_and_bumps_snapshot_version` in `handshake.rs`. It should check `validate_handshake` in both directions and that `transport_protocol_id()` differs from the wire-47 value, following the `:1447` precedent.
  - Add the wire-47 admission case under AT-02.
  - Optionally tighten `npc_equipment.rs:171` to `assert_eq!(…, 48)`.

### 🟢 Nits
**S11-AT-01 — `crates/net/src/replication/encode.rs:316-317`: the encoder sends the equipment field whether or not it sends the class.**
- Live code: `has_npc_equipment: entity.npc_equipment.is_some(), npc_equipment: entity.npc_equipment.clone().unwrap_or_default(),`
- **Sequence:**
  1. `ingest_tick` receives an `EntitySnapshot` with `entity_class: Some("descriptor:grunt")`, `npc_equipment: Some(kit)`, and no finite Transform among its components.
  2. `MovementAuthority::for_recipient` (`encode.rs:371-395`) drops the class, but `entity_record` still sends the equipment flag and lists.
  3. Net validation accepts the record: `validate_npc_equipment` checks structure only and never looks at the class.
  4. `snapshot_has_valid_npc_equipment_classes` (`crates/netcode/src/client/attachments.rs:125-147`) then fails the snapshot. `apply_snapshot_with_presentation` (`client.rs:1215-1217`) returns an empty outcome with no ack.
  5. The host re-encodes the same record every snapshot (`encode.rs:154-167`), so replication to that client freezes.
- **Expected:** the producer never sends what the receiver rejects. `encode.rs:362-363` states this rule for the class itself.
- **Reachability:** I found no production path that triggers this. `capture.rs:260-296` returns equipment only for `descriptor:` classes and sorts and dedups both lists. NPCs always carry a Transform.
- **Proposed fix:** send the field only when `authority.has_entity_class` is true.

## Comment drift
- **🟢 S11-CD-01 — `crates/net/src/wire.rs:415-416`.** The version history ends with "Bumped to 29 for the envelope's per-recipient input-playout record." directly above `pub const SNAPSHOT_VERSION: u16 = 30;`. The line for the bump to 30 is missing. `handshake.rs:78` does record it.
- **🟡 S11-CD-02, folded into AT-02.** The comment at `crates/net/src/transport.rs:3420-3433` and the assertion message at `crates/net/src/transport/protocol_gate_tests.rs:212` ("the matching PRLH / 47 client connects") both describe wire 47 as current.

All other comments in scope are accurate:
- `wire/npc_equipment.rs:1-2, 7-8, 46`
- the `RawEntityRecord` field docs and `InvalidNpcEquipmentMetadata` docs
- `EntitySnapshot.npc_equipment`
- `ingest.rs` and `records.rs`
- `handshake.rs:78`

## Owner-contract coverage (added in revision 2)
I read brief `index.md` 136-199 and 245-354, `research.md` end to end, `plan.md` end to end, and `networking.md` 1313-1457. Below are the requirements those add on the wire/ingest path, each re-probed against live code.

- **Brief Wire format (`index.md:233-238`):**
  - The structure rules hold: presence flag, empty wielded name means no hand, byte-sorted unique lists, wielded name must be carried.
  - The class rule is enforced in netcode, as the brief prescribes.
  - The version bumps match.
  - The version-pin tests do not move with the bump (AT-02), and the old-peer refusal is untested (AT-03).
- **A018 / `index.md:266`, built-in-only set with an empty wielded name:** the validator skips the hand-membership check when the wielded name is empty (`npc_equipment.rs:39-42`), so carried `["arm_cannon"]` with wielded `""` is accepted. Producers choose wielded only from non-built-in weapons (`builtins/npc_equipment.rs:68-74`).
- **A099 / `index.md:355`, a deleted holstered weapon still listed on the record:** names are opaque and the validator never resolves them, so the record carries them unchanged.
- **E-4 / E-11 / A101 / A102 (`index.md:359-360`), change at a fixed pose, loss, late join and relevance re-entry:**
  - Equipment is part of the dirty-equality condition (`ingest.rs:25`).
  - The latest state is resent until acked (`encode.rs:154-167`), and a change while the first baseline is in flight is resent (`encode.rs:140-146`).
  - A late join gets a pending FullBaseline.
  - "No snapshot stamped before the apply tick carries the new lists" depends on when S12 captures; that path is outside this slice.
- **E-16 / `index.md:298`, outgoing weapon shown as wielded until the swap tick:** whichever state was captured last is sent, so correctness again depends on the S12 capture timing.
- **A106 / `index.md:364`, whole-snapshot rejection:**
  - Structural cases: `RawSnapshotMessage::validate` collects all records into one `Result` (`wire.rs:911-915`), so any bad record rejects the whole snapshot.
  - Class cases: the netcode gate runs before any client mutation (`client.rs:1215`).
  - The net tests assert at record level only. That is a precision note, not a defect.
- **Join-budget limits, `plan.md` contract 8 ("Bound metadata by authored sets/carried item counts and report snapshot cost; this brief introduces no new arbitrary content limit"):**
  - Pending baselines are measured with the real codec against `JOIN_BASELINE_BUDGET_BYTES = 16 * 1024` (`replication.rs:43`; `encode.rs:221-244`). The first record is exempt by existing design.
  - `capacity.md:12-16` records 117–122 bytes per record with equipment against 98–100 bytes without, and two join carriers in both configurations.
  - The design adds no list cap. That matches the owner contract, so it is not a finding.
- **`networking.md:375` and `:1456`:** both still say "decided, not yet built", and §Version gates has no 48/30 entry. The brief's "Docs amended at promotion" lists `networking.md`. This is outside S11 and is listed under open questions.
- **`research.md` §Replication and `plan.md` contract 7 ("Check the literal prefix"):** capture (`capture.rs:266`) and the client gate (`attachments.rs:140`, `:158`) both use the literal `descriptor:` prefix. They agree.

## Version-pin audit across crates (added in revision 2)
I searched `crates/` for 47, 29, 48 and 30 next to `WIRE_VERSION`, `SNAPSHOT_VERSION`, `transport_protocol_id`, `protocol_version` and `wire_version`.
- **Disagree with 48/30:** the four sites in AT-02.
- **Consistent (inequalities):**
  - `handshake.rs` lines 994, 1023, 1039, 1053, 1069, 1086 and 1107–1485
  - `wire.rs` lines 1373-1374, 3903-3904, 4282, 4337, 4429, 4445, 4462, 4534 and 4565
  - `netcode` `lib.rs:6865-6869` and `projectile_presentation.rs:1903-1904`
  - `npc_equipment.rs:171` (weak; see AT-03)
- **Historical "field introduced at 47" comments, correct as written:** `wire.rs:1014` and `:1284`.
- **Intentional, flagged for awareness only:** `crates/xtask/src/surface_gates.rs:346-364` `wire_version_matches_main` is `#[ignore]`, labelled as a branch-scoped gate, and will report a difference whenever it is run against `main`. That is by design.
- **Envelope builders use the constant** rather than a literal: `encode.rs:265`, `harness.rs:685`, and several netcode harnesses.

## Probes run (all hold unless noted)
1. **Absent vs present-empty.** The flag comes from the `Option` at encode (`encode.rs:316`). An unflagged record with non-default fields is rejected (`npc_equipment.rs:24-29`). Some(default) → None advances the baseline (`ingest.rs:25`; test `npc_equipment_tests.rs:50-59`). The client cache keys on the `Option` (`attachments.rs:161-163`).
2. **Ordering and duplicates.** Strict ascending order on `as_bytes()` via `windows(2)` rejects every duplicate and every misordering. The producer sorts with the identical comparator (`capture.rs:284-287`).
3. **Hand membership.** An empty wielded name skips the check, and a non-empty one is checked with `contains`. All production writers choose wielded from carried (see open questions).
4. **Tombstones.** `carries_npc_equipment_fields()` is part of the `MetadataOnDespawn` disjunction (`records.rs:74`). Encoder tombstones send the default (`encode.rs:122-123`).
5. **Delivery and repair:**
   - in-flight resend (`encode.rs:140-146`, `:175-181`);
   - Delta after an ack;
   - loss followed by no change;
   - the A→B(lost)→A revert;
   - late join;
   - real-codec budget (`encode.rs:228`).
6. **Two snapshots per frame or out of order (consumer exit).** Older snapshots are dropped except first-identity late baselines (`client.rs:1440-1480`). A held-id delta re-surfaces identical equipment (`client.rs:1655-1680`).
7. **Re-appearance after a tombstone.** The entity is re-tracked through the `None` arm with a fresh baseline (`ingest.rs:19-20`, `:61-78`). The client cache is retired (`client.rs:2283-2330`).
8. **Version gate.** Snapshot validation checks the version first. The handshake requires an exact match. The constants and their pin tests disagree (AT-02), and the refusal proof is missing (AT-03).
9. **Join budget.** See Owner-contract coverage.

## Open questions
- **Hand-membership guard.** The rule that the wielded weapon is carried is held only by convention. `install_npc_equipment` and `replace_npc_equipment_items` (`crates/entities/src/registry/npc_equipment.rs:117-199`) accept any items. The writers I checked all keep it:
  - spawn: `builtins/npc_equipment.rs:68-74`, `:95`
  - equip: `sim/npc_equipment.rs:113-125`, which cancels any switch first at `:169-170`
  - reload: `refresh_plan/equipment.rs:64-70`, `:95`, `:145-146`
  - swap: `switching.rs:125`, which only admits a carried target

  A single violation would stall replication to every client, as in AT-01. Should there be a debug-only invariant check?
- **Stale `networking.md` text.** `context/lib/networking.md:375` and `:1456` still read "decided, not yet built" and have no 48/30 history entry. This belongs to a docs or hygiene slice.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/net/src/handshake.rs | +2/−1 | 0 | 40-125, 1680-1761, plus grep of all version tests (289-1559) |
| crates/net/src/harness.rs | +2/−0 | 0 | diff hunk (~701-708) |
| crates/net/src/replication.rs | +11/−105 | 0 | full diff; 43; test helpers 734-735, 795, 829 |
| crates/net/src/replication/assist_facts_tests.rs | +1/−0 | 0 | diff hunk |
| crates/net/src/replication/encode.rs | +4/−0 | 0 | 1-419 (full) |
| crates/net/src/replication/ingest.rs | +115/−0 | 0 | 1-115 (full), plus mechanical diff vs the old body |
| crates/net/src/replication/npc_equipment_tests.rs | +60/−0 | 0 | 1-60 (full) |
| crates/net/src/wire.rs | +25/−254 | 0 | full diff; 380-430, 470-640, 886-926 |
| crates/net/src/wire/assist_tests.rs | +2/−0 | 0 | diff hunk |
| crates/net/src/wire/npc_equipment.rs | +185/−0 | 0 | 1-185 (full) |
| crates/net/src/wire/records.rs | +262/−0 | 0 | 1-262 (full), plus mechanical diff vs the old body |

**Required context read:**
- `context/lib/index.md` 1-216
- `development_guide.md` 1-454
- `testing_guide.md` 1-272
- `networking.md` 51-120, 337-381 and 1313-1457
- brief `index.md` 1-425, now complete
- `research.md` 1-265, complete
- `plan.md` 1-626, complete
- `proof-map.md` 109-168
- `capacity.md`, grep of 22 lines

**Producers and consumers read outside scope:**
- `crates/netcode/src/replication/capture.rs` 20-296
- `crates/netcode/src/descriptor_class.rs` 57-125
- `crates/netcode/src/client/attachments.rs` 1-195
- `crates/netcode/src/client.rs` 179-187, 1205-1225, 1431-1700, 2020-2082
- `crates/netcode/src/lib.rs` 1005-1030
- `crates/entities/src/registry/npc_equipment.rs` 1-205
- `crates/entities/src/registry/npc_equipment/switching.rs` 1-135
- `crates/sim/src/scripting/builtins/npc_equipment.rs` 50-110
- `crates/sim/src/scripting/builtins/npc_mounts.rs` 60-95
- `crates/sim/src/sim/npc_equipment.rs` 95-135
- `crates/scripting-core/src/refresh_plan/equipment.rs` 50-105

**Version-pin sites read:**
- `crates/net/src/transport/protocol_gate_tests.rs` 150-170, plus line 212 from grep
- `crates/net/src/transport.rs` 3420-3600
- `crates/netcode/src/state_slots/defense_slots_test.rs` 195-218
- `crates/xtask/src/surface_gates.rs` 320-375

## Reading gaps
- **Not read:** `entity_model.md` §2/§4/§7c, `scripting.md` §2/§11/§12 and its hot-reload section, and `resource_management.md` §7. The wire/ingest flow does not cross them.
- **Read only partly:**
  - `networking.md` outside 51-120, 337-381 and 1313-1457
  - `handshake.rs` 126-1679: each version test located by grep; bodies read only where cited
  - `transport.rs` outside 3420-3600
  - `client.rs` regions not listed above
- The brief, research and plan gaps from revision 1 are closed.

## What's done well
- The strict byte-order rule rejects bad ordering and duplicates in a single pass, and the producer sorts with the identical comparator.
- The presence flag is checked for consistency before list structure, and tombstones reject both the flag and any stray payload.
- Equipment joins the dirty-equality condition, so a hand swap at a fixed pose reuses the existing resend, repair and late-join machinery with no new delivery state.
- The netcode class check is atomic and runs before any mutation, using the literal `descriptor:` prefix that capture also uses.
- The `records.rs` and `ingest.rs` extractions are exact moves.
- The join-budget cost is measured with the production codec and reported in `capacity.md`.

## Self-check
- Every finding cites live file and line numbers with quoted text, checked at HEAD e9f3cdbd3.
- AT-02 rests on constant values read in source: `WIRE_VERSION = 48` at `handshake.rs:79`, `SNAPSHOT_VERSION = 30` at `wire.rs:419`, and `transport_protocol_id` and `protocol_version` at `handshake.rs:82-91`. I confirmed that none of the four tests is ignored, that the three out-of-slice files are unchanged since `cfbcaad14`, and that none appears in `scope.json`.
- I did not run any test. The claim that the four fail is inferred from reading the code, not observed. It is deterministic because each asserts equality between a compile-time constant and a different literal. The coordinator should confirm with the focused runs named in AT-02.
- AT-03 is a gap in test coverage; refusal itself holds structurally.
- AT-01 is a hardening nit with no reachable trigger found.
- I re-reported no already-resolved finding and propose no change to any Decision or Acceptance row.
- I ran no tests or Cargo and edited no files. My read-only constraint prevents saving this report to `review/S11-adversarial.md`; the coordinator saves it.
