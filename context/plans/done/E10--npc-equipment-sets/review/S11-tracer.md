# S11 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths; `git diff 26a1227..HEAD -- crates/net/src` is empty).

## Verdict
**approve.** I traced one record from end to end:
1. Host capture (`capture_npc_equipment`) reads the registry's carried state.
2. `ingest_tick` compares it by value and decides whether the entity needs a new baseline.
3. `entity_record` builds the raw wire record.
4. The record goes through the bitcode codec.
5. `RawEntityRecord::validate` checks it.
6. The client's whole-snapshot class gate reads it.

At every step the consumer gets the shape and order it expects:
- **Absent versus empty.** Absent and empty stay different from capture to the typed record, because the field is an `Option<WireNpcEquipment>` throughout. A change between the two counts as a change and gives the entity a new baseline.
- **Change at a fixed pose.** An equipment change with no pose change still gives the entity a new baseline.
- **Every send carries the latest equipment.** That holds for the in-flight first full record (resent while it is in flight), for deltas after an ack, and for a late joiner's first full record.
- **Despawns.** A despawn record is rejected if it carries the presence flag, or any equipment field with the flag off.
- **Versions.** `WIRE_VERSION` is 48 and `SNAPSHOT_VERSION` is 30.
- **Extracted code.** `ingest_tick` moved to `ingest.rs` and `validate` moved to `records.rs` unchanged, apart from the new equipment lines.
- **Order and duplicates.** Capture sorts by byte order (`as_bytes().cmp`) and then dedups. The validator requires strictly ascending byte order. The two therefore agree on order and on duplicates.

**Wielded ⊆ carried: confirmed from source.** This matters because a record whose wielded name is not in its carried list makes every client reject the whole snapshot.
- **Writers.** `NpcCarriedEquipment.items` is private. Only three registry functions write `wielded_weapon`:
  - `install_npc_equipment`
  - `replace_npc_equipment_items`
  - `finish_npc_equipment_lower`, which writes the switch target
  - Source: crates/entities/src/registry/npc_equipment.rs:117-199; npc_equipment/switching.rs:118-131. A grep for `wielded_weapon =` outside tests finds no other writer.
- **Every caller derives wielded from the carried list it installs:**
  - Spawn: crates/sim/src/scripting/builtins/npc_equipment.rs:68-74 and 95.
  - Equip: crates/sim/src/sim/npc_equipment.rs:113-124.
  - Reload refresh: crates/scripting-core/src/refresh_plan/equipment.rs:64-70 and 95.
- **A switch target must be carried when the switch is admitted:**
  - Wield step: `carries` check at crates/sim/src/sim/npc_equipment.rs:51.
  - Graph wield: `carries` check at crates/ai/src/weapon_controller/switching.rs:170.
- **Both carried-list replacements cancel the switch before replacing:**
  - Equip: crates/sim/src/sim/npc_equipment.rs:169-170.
  - Reload refresh: refresh_plan/equipment.rs:145-146.
  - So a target cannot outlive the carried list that admitted it.
- **Corpse raise** (`reset_npc_equipment_weapons`, npc_lifecycle.rs:229 → switching.rs:146-153) clears the switch and leaves items untouched.
- **Reload deletion.** A weapon whose descriptor a reload deletes stays carried by name. That matches brief rows 74 and 342.
- **Conclusion.** The invariant holds by construction on every mutation path. It is maintained by callers, not enforced by the storage API. I found no sequence that breaks it.

## Code findings

### 🟢 Nits

**S11-CT-01** — crates/net/src/replication/encode.rs:316-317

Live text: `has_npc_equipment: entity.npc_equipment.is_some(),` / `npc_equipment: entity.npc_equipment.clone().unwrap_or_default(),`

The mismatch:
- In the same function, `MovementAuthority::for_recipient` (encode.rs:388-395) drops `entity_class` when the components carry no finite `Transform`. The equipment field is stamped anyway.
- The client gate `snapshot_has_valid_npc_equipment_classes` (crates/netcode/src/client/attachments.rs:137-145) rejects the whole snapshot when `npc_equipment.is_some()` and the class is not `descriptor:`. A class of `None` counts as not `descriptor:`.
- Capture's own gate (crates/netcode/src/replication/capture.rs:266) checks the class from `descriptor_entity_class`. That function never looks at the Transform (crates/netcode/src/descriptor_class.rs:85-125).

Hypothetical sequence:
1. A descriptor NPC with declared equipment is captured with no Transform payload.
2. The encoder sends a record with no class and with equipment present.
3. Net `validate` accepts the record.
4. Every client drops every snapshot until that entity changes.

Expected: the encoder never stamps what the receiver rejects. Its own comment on `entity_class` (encode.rs:362-364) states that rule: it is gated "so production never stamps a class the validator would reject."

Reachability: current producers cannot reach this.
- `collect_payloads` always emits the Transform when the registry entity has one (capture.rs:145-156).
- A host-replicated descriptor entity is skipped before presentation binding (crates/netcode/src/replication.rs:308-312). An NPC therefore never takes the bound, component-empty path at capture.rs:65-69.
- A non-finite Transform already fails net `validate` (`NonFiniteTransform`).

Fix (defensive): gate `has_npc_equipment` and `npc_equipment` on `authority.has_entity_class`. That keeps the encoder registry-blind and leaves the `descriptor:` prefix check with netcode.

## Comment drift

**🟢 S11-CD-01** — crates/net/src/wire.rs:418-419

Live text: `/// Bumped to 29 for the envelope's per-recipient input-playout record.` followed by `pub const SNAPSHOT_VERSION: u16 = 30;`

The doc keeps a history line for every bump, and the bump to 30 has none. `handshake.rs:78` does record it ("NPC carried identities advance it to 48 (`SNAPSHOT_VERSION` 30)").

Fix: add "Bumped to 30 for the optional NPC carried-equipment identities on entity records."

No other drift in scope. Outside S11's paths: `context/lib/networking.md:375` and `:1456` still say "decided, not yet built". Their own slice should decide whether that changes.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/net/src/handshake.rs | +2/−1 | 0 | diff hunk; 60-80 |
| crates/net/src/harness.rs | +2/−0 | 0 | diff hunk |
| crates/net/src/replication.rs | +11/−105 | 0 | full diff (removed `ingest_tick` compared with `ingest.rs`); 25-164 |
| crates/net/src/replication/assist_facts_tests.rs | +1/−0 | 0 | diff hunk |
| crates/net/src/replication/encode.rs | +4/−0 | 0 | 1-419 (whole file) |
| crates/net/src/replication/ingest.rs | +115/−0 | 0 | 1-115 (whole file) |
| crates/net/src/replication/npc_equipment_tests.rs | +60/−0 | 0 | 1-60 (whole file) |
| crates/net/src/wire.rs | +25/−254 | 0 | full diff (removed validate block compared line for line with `records.rs`); 380-425; 886-926 |
| crates/net/src/wire/assist_tests.rs | +2/−0 | 0 | diff hunk |
| crates/net/src/wire/npc_equipment.rs | +185/−0 | 0 | 1-185 (whole file) |
| crates/net/src/wire/records.rs | +262/−0 | 0 | 1-262 (whole file) |

Required context read:
- `context/lib/index.md`, `development_guide.md` and `testing_guide.md`, all in full.
- `networking.md` 353-381 (§Snapshot apply ordering and the metadata gates) and 1440-1460 (§Version gates, tail).
- E10 `index.md` in full (1-425).
- `research.md` §Replication in full (41-48).
- `plan.md`: header, 1-18, 55-80 (contract items 2-8 and the proof harnesses), 199-216 (task table), 436-456, 458-476, 490-500, 512-518. That covers every entry about wire, replication or capture.
- `proof-map.md` rows A102 and A106.

Producers and consumers read outside scope:
- crates/netcode/src/replication/capture.rs 1-170 and 259-296
- crates/netcode/src/replication.rs 296-320
- crates/netcode/src/descriptor_class.rs 12-13, 47-125
- crates/netcode/src/client/attachments.rs 125-170
- crates/netcode/src/client.rs 1205-1225, plus grep for `npc_equipment`
- crates/entities/src/registry/npc_equipment.rs 1-347 (whole file)
- crates/entities/src/registry/npc_equipment/switching.rs 1-321 (whole file)
- crates/entities/src/registry/npc_equipment/requests.rs 1-75 (whole file)
- crates/entities/src/registry/npc_lifecycle.rs 215-240
- crates/sim/src/scripting/builtins/npc_equipment.rs 1-157 (whole file)
- crates/sim/src/sim/npc_equipment.rs 1-174 (whole file)
- crates/scripting-core/src/refresh_plan/equipment.rs 1-227 (whole file)
- crates/ai/src/weapon_controller/switching.rs 1-197 (whole file)

## Reading gaps
- `entity_model.md` §2, §4 and §7c; `scripting.md` §2, §11, §12 and hot reload; `resource_management.md` §7. Not read, because the wire and ingest flow does not cross them. The brief's Decisions carry what the flow needs from them.
- `networking.md` outside the ranges listed.
- `plan.md` resume-state and progress entries not listed above, and `research.md` outside §Replication. They have no wire, replication or capture content.
- `replication.rs` and `wire.rs` outside the changed hunks and the ranges listed. This is unchanged code the flow only passes through.
- The netcode client apply path after `snapshot_has_valid_npc_equipment_classes`, and `maybe_surface_npc_equipment` past line 170. These belong to S12.
- I did not check whether the registry can remove an entity's Transform after spawn. S11-CT-01's "unreachable" conclusion rests on capture.rs:145 emitting the Transform whenever the component exists.

## What's done well
- Dirty detection compares `Option<WireNpcEquipment>` by value. Empty versus absent becomes a baseline change with no special case, and the test at npc_equipment_tests.rs:50-59 proves it.
- One `entity_record` builds both full baselines and deltas, so equipment rides in-flight resends, held deltas and late-join baselines through a single path.
- The ascending-order check uses a strict `<` on bytes, which rejects both out-of-order and duplicate names. Capture's byte sort plus dedup produces exactly what the validator accepts.
- The despawn rejection covers both an unflagged payload (`carries_npc_equipment_fields`) and a flag with nothing in it.
- The wielded-in-carried invariant holds on every writer, and each carried-list replacement cancels the switch first. Reload deletion keeps names carried, as brief rows 74 and 342 require.
- Both moves preserved the old code exactly, apart from the new equipment lines.

## Self-check
- I checked every finding and invariant claim against the live code at HEAD e9f3cdbd3. Line numbers come from Read output.
- I confirmed the wielded-in-carried invariant by reading every writer of `wielded_weapon` and every caller of the registry's install, replace and switch functions outside tests.
- S11-CT-01 says plainly that current producers cannot reach it, and why.
- I ran no tests, builds or Cargo commands, so I claim no runtime evidence.
- Read-only mode: this report is returned for the coordinator to save; I wrote no file.
