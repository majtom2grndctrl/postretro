# S11 — Review Panel Summary

**Panel:** contract verifier, correctness tracer, adversarial tester (Opus, read-only) + hygiene/drift (Sonnet). Fresh independent agents in the cloud session; each closed its required-context gaps on a second pass (verifier excepted: complete on first pass).
**Target:** `cfbcaad14..26a1227f8` S11 wire schema and ingest — 11 paths, 1,029 changed lines; no post-baseline overlay.
**Verdict:** request changes — stale version pins fail deterministically; the rest are proof and comment items.

Reports: [verifier](S11-verifier.md), [tracer](S11-tracer.md), [adversarial](S11-adversarial.md), [hygiene/drift](S11-hygiene_drift.md).

## Code findings

### 🔴 S11-CV-01 (= S11-HD-06 = S11-AT-02) — version pins still assert wire 47 / snapshot 29 (verifier + breadth + adversarial, 3×)

`WIRE_VERSION` is 48 (`crates/net/src/handshake.rs:79`) and `SNAPSHOT_VERSION` 30 (`crates/net/src/wire.rs:419`), but four deterministic assertions still pin the old values:

- `crates/net/src/handshake.rs:1758-1759` — `server_message_vocabulary_is_pinned_with_its_version_constants`
- `crates/net/src/transport.rs:3434-3439` — `admission_refuses_prlb_to_prlg_or_wire_32_to_46_and_admits_prlh_47` (+ comment 3420-3433)
- `crates/net/src/transport/protocol_gate_tests.rs:162` (+ message at :212)
- `crates/netcode/src/state_slots/defense_slots_test.rs:212` — outside every slice; same root cause.

Coordinator confirmed all four in live source. No recorded focused filter selected them; preflight would fail. No Decision/Acceptance change.

### 🟡 S11-AT-03 — no test proves a wire-47 peer is refused (adversarial, 1×)

Every earlier bump has a refusal test (e.g. `input_playout_refuses_wire_45_peers_and_bumps_snapshot_version`, `handshake.rs:1447`). `wire/npc_equipment.rs:170-184` asserts only `WIRE_VERSION > 47`. Add the handshake refusal test and the wire-47 admission case; tighten `:171` to `== 48`.

### 🟢 S11-CT-01 (= S11-AT-01) — encoder stamps NPC equipment on a record whose class it dropped (tracer + adversarial, 2×)

`crates/net/src/replication/encode.rs:316-317`. Unreachable from current producers (both lenses traced why); hardening only. Gate the field on `authority.has_entity_class`, matching the rule `encode.rs:362-364` states for the class.

## Comment drift

- 🟡 S11-CD-01 (= CV-02 = HD-01, 4×) — `wire.rs:417-419` bump history lacks "Bumped to 30".
- 🟡 S11-HD-02 — `replication/ingest.rs:37-39` dirty-detection rationale omits `npc_equipment`.
- 🟢 S11-HD-03 — `wire.rs:698-700` `MetadataOnDespawn` doc omits NPC equipment.
- 🟢 S11-HD-04 — `replication/npc_equipment_tests.rs:1` header lacks a `See:` line.
- 🟢 S11-HD-05 — `wire.rs:509-511` raw field docs omit the consistency rules.

## Open questions and landing items (no code change now)

- Verifier: `sorted_unique` accepts an empty-string entry in the carried or worn lists; sibling identities reject present-but-empty names. No producer emits one. Kept as an owner-visible note, not a finding.
- Tracer/adversarial: wielded ∈ carried holds on every writer by construction (tracer read every writer), but storage does not enforce it. A debug-only check is optional hardening; not dispatched.
- Landing doc pass: `context/lib/networking.md:375` and `:1456` "decided, not yet built"; add the wire 48 / snapshot 30 Version-gates paragraph.

## Reconciliation

The tracer's no-pin-finding verdict does not overrule three lenses' concrete deterministic failure; pins sit outside its named flow. All lenses agree the extractions (`records.rs`, `ingest.rs`) are exact moves plus the equipment lines (breadth diffed all 254 deleted lines).
