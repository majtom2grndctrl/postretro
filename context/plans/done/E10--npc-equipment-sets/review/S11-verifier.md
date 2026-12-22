# S11 — Verifier

Reviewer: independent verifier lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths; `git diff 26a1227f8..HEAD -- crates/net` is empty).

## Verdict
**approve_after_fixes.** I checked the NPC carried-equipment wire contract layer by layer:
- **Brief (Wire format) vs `networking.md` §Snapshot apply ordering gates:** agree.
- **Wire type and raw record pair:** `has_npc_equipment` + `WireNpcEquipment`.
- **Validation (`validate_npc_equipment`):**
  - a false flag with any payload is rejected;
  - lists must be strictly ascending by UTF-8 bytes, which also rejects duplicates;
  - a wielded name must be in the carried list, and empty means none;
  - a tombstone carrying the flag or any payload is rejected.
- **Typed records:** `FullBaseline` and `Delta` both carry `Option<WireNpcEquipment>`, and a failure short-circuits the whole `RawSnapshotMessage::validate`.
- **Host tracker:** the equipment is in ingest's equality check, so a change advances the baseline at a fixed pose, and encode stamps presence from `is_some()`.
- **Consumers outside the slice:** netcode capture emits only for `descriptor:` classes and sorts/dedups; the whole-snapshot gate checks the literal `descriptor:` prefix; apply maps empty to `None`.

All of these agree. The `records.rs` and `ingest.rs` extractions match the base bodies line for line apart from the added equipment lines (mechanical diff).

The one break is the version-gate layer. `WIRE_VERSION` 48 and `SNAPSHOT_VERSION` 30 shipped, but three version-pin tests in the net crate still assert 47/29 and admit a PRLH/47 peer. The recorded proof never ran them (NET5 is the `npc_equipment` filter only), so the full suite and preflight will be red. The fix is mechanical and changes no Decision or Acceptance row.

## Code findings
### 🔴 Must fix
**S11-CV-01 — crates/net/src/handshake.rs:1758-1759; consumers crates/net/src/transport.rs:3434-3439 and crates/net/src/transport/protocol_gate_tests.rs:162,197-212.**

The two layers that disagree:
- Declaration: `pub const WIRE_VERSION: u32 = 48;` (handshake.rs:79) and `pub const SNAPSHOT_VERSION: u16 = 30;` (wire.rs:419).
- Pins: `assert_eq!(WIRE_VERSION, 47);` / `assert_eq!(crate::wire::SNAPSHOT_VERSION, 29);` in `server_vocabulary_tests::server_message_vocabulary_is_pinned_with_its_version_constants`.
- Also `wire_version: 47, ... assert_eq!(protocol_version(), current);` in `admission_refuses_prlb_to_prlg_or_wire_32_to_46_and_admits_prlh_47`.
- Also `assert_eq!(transport_protocol_id(), (0x_5052_4C48_u64 << 32) | 47);` and "the matching PRLH / 47 client connects" in `netcode_handshake_refuses_stale_protocol_clients_and_connects_a_matching_one`.

What happens: run `cargo test -p postretro-net --lib`. Expected: the pins move with the bump, as every earlier bump did. Actual: all three tests fail on their first assertion. The transport test would also treat a wire-47 peer as admissible, which the bump now refuses.

None of the three changed in the baseline diff or since (verified with `git diff`). The focused evidence (NET5 = net `npc_equipment`, 5 tests; earlier wire124/replication72) never selected them.

Proposed fix:
- Move the handshake pins to 48/30.
- In transport.rs, set `current` to wire 48, add wire 47 as a refused case, and rename the test and its comment to "wire_32_to_47 … admits_prlh_48".
- In protocol_gate_tests.rs, assert `| 48`, add a stale `PRLH_47` client, and update the message.

### 🟢 Nits
None beyond the comment drift below.

## Comment drift
🟢 **S11-CV-02 — crates/net/src/wire.rs:417-419.**
- Live text: `/// Bumped to 28 for the rays-pass bit on entity records.` / `/// Bumped to 29 for the envelope's per-recipient input-playout record.` / `pub const SNAPSHOT_VERSION: u16 = 30;`
- The constant's bump history stops at 29 while the value is 30. handshake.rs:78 does record "NPC carried identities advance it to 48 (`SNAPSHOT_VERSION` 30)", so the two version docs disagree.
- Fix: add `/// Bumped to 30 for optional NPC carried-equipment identities on entity records.`

Out of scope, noted only: `context/lib/networking.md:375` and `:1456` still read "decided, not yet built". The plan defers durable-context updates to landing, so this is not a finding for this slice.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/net/src/handshake.rs | +2/−1 | 0/0 | diff hunk; 55-100; 1680-1761; grep for every version literal |
| crates/net/src/harness.rs | +2/−0 | 0/0 | diff hunk (701-708) |
| crates/net/src/replication.rs | +11/−105 | 0/0 | every diff hunk; ingest extraction diffed mechanically against base |
| crates/net/src/replication/assist_facts_tests.rs | +1/−0 | 0/0 | diff hunk |
| crates/net/src/replication/encode.rs | +4/−0 | 0/0 | 1-418 (complete) |
| crates/net/src/replication/ingest.rs | +115/−0 | 0/0 | 1-115 (complete) |
| crates/net/src/replication/npc_equipment_tests.rs | +60/−0 | 0/0 | 1-60 (complete) |
| crates/net/src/wire.rs | +25/−254 | 0/0 | every diff hunk; 380-639; 700-939; records extraction diffed mechanically against base |
| crates/net/src/wire/assist_tests.rs | +2/−0 | 0/0 | diff hunk |
| crates/net/src/wire/npc_equipment.rs | +185/−0 | 0/0 | 1-185 (complete) |
| crates/net/src/wire/records.rs | +262/−0 | 0/0 | 1-262 (complete) |

**Required context read completely:** `context/lib/index.md`, `development_guide.md`, `testing_guide.md`; E10 `index.md`, `research.md` and `plan.md` (1-626).

**Required context read in part:** `networking.md` §Wire/codec invariants (51-120), §Game-logic-owned apply invariant / Snapshot apply ordering and its metadata gates (337-381), §Version gates through §Current contract / Join baseline budget (1313-1501); `proof-map.md` 1-60 plus a grep of the remainder (NET5 key, A101-A106).

**Producers and consumers read outside the slice:**
- netcode/src/replication/capture.rs:230-297
- netcode/src/client/attachments.rs:120-199
- netcode/src/snapshot_apply.rs:195-225
- grep of entities registry/npc_equipment.rs wielded writers
- entities registry/npc_equipment/switching.rs:100-140
- scripting-core refresh_plan/equipment.rs:55-110
- sim scripting/builtins/npc_equipment.rs:55-100
- sim/sim/npc_equipment.rs:100-130
- net/src/transport.rs:3420-3600
- net/src/transport/protocol_gate_tests.rs:160-215 plus a grep
- xtask/src/surface_gates.rs:295-370

## Reading gaps
- **Unchanged parts of large scoped files:** handshake.rs outside the ranges listed, replication.rs outside its hunks, and wire.rs outside the ranges listed. They are unchanged and outside the contract; I located the version literals by grep instead.
- **Context sections not read:** `entity_model.md` §2/§4/§7c, `scripting.md` §2/§11/§12, `resource_management.md` §7, and the rest of `networking.md`. My named surface does not cross them.
- **`proof-map.md` 61-168:** only greps were read; rows for other slices.
- **Open question (not a finding):** `sorted_unique` accepts an empty-string entry in `carried_weapons` or `worn_gear` (e.g. `[""]`). The sibling identities `entity_class` and `active_weapon_archetype` reject a present-but-empty name. The brief lists canonical names, and no producer emits an empty one. If the owner wants the stricter sibling rule, it is a one-line check.
- **Producer invariant relied on, not proved here:** capture does not itself enforce wielded ∈ carried, so the host relies on every writer keeping it. The writers I read (spawn, equip apply, reload refresh, swap) do keep it. A violation would make every client reject every snapshot. That belongs to S12.

## What's done well
- Absent and present-but-empty are kept distinct end to end: raw flag, typed `Option`, `ingest` equality, encode, and a test for each.
- Validation has one helper, shared by both live record kinds and the tombstone check, and covers each payload field separately.
- Class legality stays out of the registry-blind net crate, as the brief requires. The netcode gate checks the literal `descriptor:` prefix before anything changes.
- The extractions are clean, behavior-preserving moves.

## Self-check
- Every finding quotes live text at the cited lines.
- I confirmed the stale pins exist identically at baseline 26a1227f8 and at HEAD.
- The claim that focused runs never selected the pin tests rests on the recorded filter keys (NET5, wire124, replication72).
- I re-read every scoped added line and checked the extractions mechanically.
- No tests, Cargo builds or edits were run; my judgments come from reading the source. I did not write the report file (read-only session).
