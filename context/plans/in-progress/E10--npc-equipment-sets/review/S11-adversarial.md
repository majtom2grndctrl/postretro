# S11 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (overlay on these paths: none; `git diff --stat 26a1227..HEAD -- crates/net/src` is empty).

## Verdict
**approve.**

Wire schema, validation and ingest hold under every ordering and boundary probe I could tie to code:
- **Codec cases:** absent vs present-empty; flag and payload mismatch; unsorted or duplicated lists, compared by bytes over UTF-8; wielded name missing from the carried list; tombstones carrying the flag or any payload.
- **Ingest:** equality dirtying at a fixed pose; resending the latest state after a loss; a change while the first baseline is in flight; late join; Some→Some(empty)→None transitions.
- **Version gate:** wire 48 / snapshot 30.
- **Extractions:** `records.rs` and `ingest.rs` are exact moves of the old bodies plus only the new equipment lines (checked by mechanical diff against `cfbcaad14`).

The one code item is a hardening nit. The encoder stamps NPC equipment independently of the class it actually sends. Net does not validate class, so a mismatch would show up only as a netcode whole-snapshot rejection with no ack, which stalls replication. No production producer path was found that triggers it.

## Code findings

### 🟢 Nits
**S11-AT-01 — `crates/net/src/replication/encode.rs:316-317`**
`has_npc_equipment: entity.npc_equipment.is_some(), npc_equipment: entity.npc_equipment.clone().unwrap_or_default(),`

- **Sequence:**
  1. `ingest_tick` receives an `EntitySnapshot` with `entity_class: Some("descriptor:grunt")`, `npc_equipment: Some(kit)` and components lacking a finite `Transform`. Examples: a presentation-bound record, or one with only `MeshAnimationState`.
  2. `MovementAuthority::for_recipient` (`encode.rs:371-395`) drops the class (`has_entity_class=false`), but `entity_record` still stamps the equipment flag and lists.
  3. `RawEntityRecord::validate` accepts it: `validate_npc_equipment` checks structure only (`wire/npc_equipment.rs:21-48`).
  4. The client's `snapshot_has_valid_npc_equipment_classes` (`crates/netcode/src/client/attachments.rs:125-147`) returns false. `apply_snapshot_with_presentation` returns `ApplyOutcome::default()` (`client.rs:1215-1217`), so nothing is acked.
  5. The baseline is unchanged, so the host re-encodes the identical record every snapshot (`encode.rs:154-167`). Replication of every entity to that client is frozen while the state persists.
- **Expected:** the producer never stamps metadata the receiver rejects. `encode.rs:362-363` states this for class: "Gated on the finite-`Transform` check `validate` enforces on receipt so production never stamps a class the validator would reject."
- **Actual:** equipment is ungated.
- **Reachability:** none found. `capture_npc_equipment` (`crates/netcode/src/replication/capture.rs:260-296`) emits equipment only for `descriptor:` classes and sorts and dedups both lists with byte order. NPC actors always carry a Transform. Bound identities are map lights, fog, emitters and emissive volumes, never NPCs.
- **Proposed fix:** stamp the field only when `authority.has_entity_class` is true (`has_npc_equipment: authority.has_entity_class && entity.npc_equipment.is_some()`, with the default otherwise). Optionally, debug-check that the wielded name is in the carried list, the same precedent as the class normalization.

## Comment drift
- **🟢 S11-CD-01 — `crates/net/src/wire.rs:415-416`.** The doc history ends "Bumped to 29 for the envelope's per-recipient input-playout record." above `pub const SNAPSHOT_VERSION: u16 = 30;`. The bump to 30 has no history line; every earlier bump has one. `handshake.rs:78` does record it ("NPC carried identities advance it to 48 (`SNAPSHOT_VERSION` 30).").

Other comments in scope checked and accurate:
- `wire/npc_equipment.rs:1-2,7-8,46`
- `wire.rs` `RawEntityRecord.has_npc_equipment` doc and `ValidationError::InvalidNpcEquipmentMetadata` doc
- `replication.rs` `EntitySnapshot.npc_equipment` doc
- `ingest.rs` header and arm comments
- `records.rs` header and despawn comment

## Probes run (all hold unless noted)
1. **Absent vs present-empty.**
   - Encode: the flag comes from `Option` (`encode.rs:316`).
   - Validate: `has=false` with non-default fields is rejected (`npc_equipment.rs:24-29`).
   - Ingest: Some(default)→None bumps the baseline (`ingest.rs:25`; test `npc_equipment_tests.rs:50-59`).
   - Client: the cache keys on `Option`, so a None delta clears to the legacy composition (`attachments.rs:161-163`).
2. **Ordering and duplicates.** `windows(2)` with strict `<` on `as_bytes()` rejects unsorted lists and every duplicate, adjacent or not, because the list must be strictly ascending. Byte order equals code-point order for UTF-8. The producer sorts with the same comparator (`capture.rs:284-287`).
3. **Hand membership.**
   - An empty wielded name skips the check.
   - A non-empty name is checked with `contains`.
   - A built-in-only set gives an empty wielded name (brief line 266). All producers choose the wielded weapon from the carried list (see open questions).
4. **Tombstones.** `carries_npc_equipment_fields()` (flag OR non-default payload) is in the `MetadataOnDespawn` disjunction (`records.rs:74`). The encoder's tombstones stamp the default (`encode.rs:122-123`).
5. **Change and delivery:**
   - Change while the first baseline is in flight: resent as a FullBaseline with current state (`encode.rs:140-146,175-181`).
   - Change after an ack: Delta with the full lists.
   - Loss, then no further change: the held baseline differs, so the host keeps sending.
   - Revert A→B(lost)→A: a fresh id (B≠A in the equality check) carries A.
   - Late join: pending FullBaseline.
   - Bytes counted against the join budget with the real codec (`encode.rs:228`).
6. **Two snapshots in one frame, or out of order** (consumer exit): older snapshots are dropped except first-identity late baselines (`client.rs:1440-1480`). A metadata-only delta at the held id re-surfaces identical equipment (`client.rs:1655-1680`), which is harmless.
7. **Re-appearance after a tombstone in the next tick:** the tombstone is cleared and the entity goes through the `None` arm with a fresh baseline (`ingest.rs:19-20,61-78`). The client cache is cleared on identity retirement (`client.rs:2283-2330`).
8. **Version gate:**
   - Wire 47→48 and snapshot 29→30 match the brief's Wire format.
   - `RawSnapshotMessage::validate` checks the version first (`wire.rs:892-897`).
   - The test fabricates v29 on a current-layout message, which proves only the version check. Handshake refusal of a 47 peer is the generic WIRE_VERSION gate.
9. **Whole-snapshot rejection for structural errors:** follows from `collect::<Result<Vec<_>,_>>()` (`wire.rs:911-915`). The net tests assert at record level only, which is a proof-precision note, not a defect.

## Open questions
- **Hand-membership guard.** "Wielded is in carried" has no registry-level enforcement. `install_npc_equipment` and `replace_npc_equipment_items` (`crates/entities/src/registry/npc_equipment.rs:117-199`) accept any `NpcEquipmentItems`. Production writers hold the rule by convention:
  - spawn: `crates/sim/src/scripting/builtins/npc_equipment.rs:68-74,95`
  - equip: `crates/sim/src/sim/npc_equipment.rs:113-125`, cancelling the switch first at `:169-170`
  - reload: `crates/scripting-core/src/refresh_plan/equipment.rs:64-70,95,145-146`, cancelling first
  - hand swap: `crates/entities/src/registry/npc_equipment/switching.rs:125`, where the target was admitted as carried at `begin_npc_equipment_switch`

  A future writer that breaks the rule would trigger the same stall as AT-01 on every client. Should net's encoder, or capture, carry a debug-only invariant check?
- **Docs not amended.** `context/lib/networking.md:375` ("NPC carried equipment (decided, not yet built)") and `:1456` ("Decided, not yet built: ... bumping `WIRE_VERSION` and `SNAPSHOT_VERSION`") are unamended, with no wire 48 / snapshot 30 history entry. The brief's "Docs amended at promotion" lists `networking.md`. This is outside S11's paths; it is flagged for the docs or hygiene slice.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/net/src/handshake.rs | +2/−1 | 0 | diff hunk (lines 75-82) |
| crates/net/src/harness.rs | +2/−0 | 0 | diff hunk (~701-708) |
| crates/net/src/replication.rs | +11/−105 | 0 | full diff; test helpers 734-735, 795, 829 |
| crates/net/src/replication/assist_facts_tests.rs | +1/−0 | 0 | diff hunk |
| crates/net/src/replication/encode.rs | +4/−0 | 0 | 1-419 (full) |
| crates/net/src/replication/ingest.rs | +115/−0 | 0 | 1-115 (full) + mechanical diff vs old body |
| crates/net/src/replication/npc_equipment_tests.rs | +60/−0 | 0 | 1-60 (full) |
| crates/net/src/wire.rs | +25/−254 | 0 | full diff; 380-430, 470-640, 886-926 |
| crates/net/src/wire/assist_tests.rs | +2/−0 | 0 | diff hunk |
| crates/net/src/wire/npc_equipment.rs | +185/−0 | 0 | 1-185 (full) |
| crates/net/src/wire/records.rs | +262/−0 | 0 | 1-262 (full) + mechanical diff vs old body |

**Required context read:**
- `context/lib/index.md` 1-216
- `development_guide.md` 1-454
- `testing_guide.md` 1-272
- `networking.md` 51-120 and 337-381, plus grep of §Version gates (1313-1457)
- Brief `index.md` 1-135, 200-244, 355-425, plus grep across the whole file
- `proof-map.md` 109-168
- `research.md` and `plan.md`: grep only (research §Replication lines 41-45; plan Shared contract 7, line 60)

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

## Reading gaps
- `entity_model.md` §2/§4/§7c, `scripting.md` §2/§11/§12 and hot reload, and `resource_management.md` §7: not read, because the wire/ingest flow does not cross them.
- `networking.md` §Version gates 1313-1457: read via grep only.
- Brief `index.md` 136-199 (scripting-surface example) and 245-354 (acceptance rows outside Replication): grep only.
- `research.md` and `plan.md`: grep only, beyond the wire-relevant lines cited.
- `client.rs` regions other than those listed.

## What's done well
- Strict-ascending byte comparison rejects ordering and duplicates in one pass, and the producer sorts with the identical comparator.
- Presence-flag consistency is checked before structure, and tombstones reject both the flag and any stray payload even when unflagged.
- Equipment joins the dirty-equality condition, so a hand swap at a fixed pose advances the baseline and goes through the existing resend, repair and late-join machinery with no new delivery state.
- Netcode does the class check atomically before any mutation, using the literal `descriptor:` prefix, which matches capture.
- The extractions to `records.rs` and `ingest.rs` are exact moves.

## Self-check
- Every finding cites live file:line with quoted text, checked against HEAD e9f3cdbd3.
- AT-01 is labelled hardening with no reachable production trigger found. Its sequence is grounded at the `ServerReplication` API level and in the consumer's no-ack rejection path.
- CD-01 was verified by reading `wire.rs` 380-416.
- No already-resolved finding is re-reported.
- No owner contract (Decisions or Acceptance) is challenged.
- I ran no tests and no Cargo, and edited no files. This report could not be written to the requested path because of my read-only constraint; the coordinator should save it.
