# S11 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none). This is the second pass of this report. It closes the reading gaps the first pass disclosed.

## Verdict
request_changes. The extraction of `ingest_tick` and the record validators is faithful: a line-by-line compare of the 254 lines deleted from wire.rs against records.rs found only the intended NPC-equipment additions. The new wire and ingest code is small and clean. This pass found one stale version pin that makes an existing test contradict the new constants. `handshake.rs:1758-1759` still asserts `WIRE_VERSION == 47` and `SNAPSHOT_VERSION == 29`, while the constants are now 48 and 30. I could not run the test, so I claim no runtime result. The assertion text is plain, though, and cannot hold against the constants. Two comment drifts (S11-HD-01, S11-HD-02) remain 🟡 and three nits stand. The networking.md concern from pass one is withdrawn as a defect (see Comment drift).

## Code findings
### 🔴 Must fix
S11-HD-06 — crates/net/src/handshake.rs:1758-1759 — live text: `assert_eq!(WIRE_VERSION, 47);` and `assert_eq!(crate::wire::SNAPSHOT_VERSION, 29);`, inside `server_message_vocabulary_is_pinned_with_its_version_constants`. The same file now has `pub const WIRE_VERSION: u32 = 48;` (line 79) and wire.rs:419 has `SNAPSHOT_VERSION: u16 = 30`. The test's own comment (handshake.rs:1690-1693) says the pins move "with the bump". The diff changed the constant and the history doc in handshake.rs (+2/−1) but not these pins. Sequence: run `cargo test -p postretro-net` and that test asserts 47 against 48, so it fails. Expected: the pins read 48 and 30. Fix: update both literals. The adjacent same-defect line is crates/netcode/src/state_slots/defense_slots_test.rs:212, `assert_eq!(postretro_net::handshake::WIRE_VERSION, 47);` (netcode crate, outside this slice's path list; the coordinator should route it to the owning slice or fix both together). The new test at wire/npc_equipment.rs:171 (`assert!(WIRE_VERSION > 47)`) is consistent. The plan's recorded runs used filters (net wire/replication/`npc_equipment`) that would not select the handshake test, which explains why it was missed.

### 🟡 Should fix
S11-HD-01 — crates/net/src/wire.rs:410-419 — the bump-history doc ends at `/// Bumped to 29 for the envelope's per-recipient input-playout record.` directly above `pub const SNAPSHOT_VERSION: u16 = 30;`. Every earlier bump has a line, and handshake.rs:79 records the 30. Fix: add `/// Bumped to 30 for the optional NPC equipment identities on entity records.` Re-verified live.

S11-HD-02 — crates/net/src/replication/ingest.rs:37-39 — "Active-weapon identity is deliberately part of the condition above: equip changes must reach remote presentation even when pose is unchanged." The condition now also compares `npc_equipment` (line 25). This is the same rationale, applying to the new field, and it is unstated. The development guide §5.4 says to fix a stale comment in code being changed. Fix: "Active-weapon and NPC equipment identities are deliberately part of the condition above: ...". Re-verified live.

### 🟢 Nits
S11-HD-03 — crates/net/src/wire.rs:698-700 — the `MetadataOnDespawn` doc reads "Tombstones carry no movement authority, descriptor/weapon metadata, or projectile/presentation metadata." records.rs:74 now also rejects NPC equipment through this error (assist facts were already unlisted). Fix: add "NPC equipment". Re-verified.

S11-HD-04 — crates/net/src/replication/npc_equipment_tests.rs:1 — the file has the one line `// Equipment identity changes use the ordinary baseline delivery/repair contract.` and no governing-context line. Development guide §5.2 asks for two lines. Fix: add `// See: context/lib/networking.md`. Re-verified.

S11-HD-05 — crates/net/src/wire.rs:509-511 — `has_npc_equipment` has a one-line doc ("Optional current NPC item identities; absence differs from present empty lists.") and `npc_equipment` has none. The sibling `has_*` fields document their flag/payload rule. The rule is: a false flag requires the default payload; lists are byte-sorted and unique; the wielded name must be among the carried weapons (npc_equipment.rs:7-23, brief Wire format). The typed `npc_equipment` variants at wire.rs:601 and :621 are also undocumented, unlike their siblings. Fix: state the rule once on the raw field and cross-reference it from the typed variants. Kept.

## Comment drift
- Extraction fidelity (checked): all 254 lines removed from wire.rs, once blank lines are dropped, equal records.rs apart from `SNAPSHOT_VERSION: 29 → 30` (kept in wire.rs) and the additions `let npc_equipment = self.validate_npc_equipment()?;` (x2), `npc_equipment,` (x2) and `|| self.carries_npc_equipment_fields()` (x1). Doc comments, error variants and ordering are otherwise identical. Display text for existing errors is unchanged. The only new text is `"invalid NPC equipment metadata"`.
- networking.md (withdrawn as a defect). Pass one called networking.md:375 stale. After reading context_style_guide.md §Documentation Lifecycle ("mark what is not built yet"), the plan's landing stop (plan.md:225: "update durable context" only after the manual rows and "land the plane") and the brief's "Docs amended at promotion", I withdraw that. "(decided, not yet built)" at :375 is the sanctioned marker. Class legality is genuinely still unbuilt in the net crate, and npc_equipment.rs:46 says so accurately. Still pending for landing, not a finding: `networking.md:1456` ("Decided, not yet built: NPC equipment sets add the NPC carried-equipment record field, bumping `WIRE_VERSION` and `SNAPSHOT_VERSION`.") and the missing 48/30 paragraph after :1454 will be stale once the feature is built. The coordinator should confirm the landing step covers both.
- Checked and fine: ingest.rs header; records.rs header; npc_equipment.rs header (§Snapshot apply ordering exists at networking.md:353); handshake.rs:78-79 history line; the comment at npc_equipment.rs:46 ("Class legality belongs to netcode; this crate never resolves entity classes."); the test comment at npc_equipment_tests.rs:33; `EntitySnapshot::npc_equipment` doc (replication.rs:91); the replication.rs header (no mention of ingest placement needed).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/net/src/handshake.rs | +2/−1 | 0 | full diff; 60-82; 1683-1699, 1745-1760 (stale pins) |
| crates/net/src/harness.rs | +2/−0 | 0 | full diff (the one added literal pair) |
| crates/net/src/replication.rs | +11/−105 | 0 | full diff; 1-390 (header, EntitySnapshot/EntityState, ServerReplication, prune/forget helpers that ingest interacts with) |
| crates/net/src/replication/assist_facts_tests.rs | +1/−0 | 0 | full diff (one added literal) |
| crates/net/src/replication/encode.rs | +4/−0 | 0 | full diff; 85-145, 255-335 |
| crates/net/src/replication/ingest.rs | +115/−0 | 0 | 1-115 (complete) |
| crates/net/src/replication/npc_equipment_tests.rs | +60/−0 | 0 | 1-60 (complete) |
| crates/net/src/wire.rs | +25/−254 | 0 | full diff (added and deleted lines); 1-12, 28-67, 408-420, 440-800, 880-950 |
| crates/net/src/wire/assist_tests.rs | +2/−0 | 0 | full diff (two added literals) |
| crates/net/src/wire/npc_equipment.rs | +185/−0 | 0 | 1-185 (complete) |
| crates/net/src/wire/records.rs | +262/−0 | 0 | 1-262 (complete); deleted bodies diffed against it |

Required context read in full: context/lib/index.md 1-216; development_guide.md 1-454 (§5 Code Comments 368-409); testing_guide.md 1-272; context_style_guide.md 1-214; networking.md 51-120 (wire/codec invariants), 340-380 (apply ordering and metadata validity gates incl. :375), 1313-1456 (version gates); E10 index.md 1-425; research.md 1-265; plan.md 1-625; proof-map.md 1-168. Outside scope: handshake.rs test pins; netcode defense_slots_test.rs:212; xtask surface_gates.rs:339-366 (ignored branch gate, not affected).

## Reading gaps
None for the scoped lines and the code they interact with. Not read, by design: the remaining unchanged bulk of wire.rs (about lines 950-4648: other wire types and tests) and replication.rs 390-2588, which have no interaction with the new fields beyond the literal additions shown in the diffs. Netcode producer and apply consumers belong to other slices. networking.md was read for the sections named in the packet, not the whole 1500-line file.

## What's done well
- The dirty-detection extraction kept `npc_equipment` in all three `ingest_tick` branches, and the late-join/loss test covers the equality baseline.
- `carries_npc_equipment_fields` closes the "unflagged payload" hole on both live records and tombstones, and the extraction preserved the other validators byte-for-byte.
- Comments in the new files explain why (opaque names, class legality owned by netcode).

## Self-check
Every finding quotes live text I read at HEAD e9f3cdbd3. The one new 🔴 was cross-checked against both the handshake constant and the baseline commit (`git show 26a1227f8:crates/net/src/handshake.rs` has the same stale pins). The extraction compare was done mechanically (diff of deleted lines against records.rs, blank lines dropped) and read once by eye. No tests, Cargo or builds were run, so I claim no runtime evidence. The "test fails" statement in S11-HD-06 is derived from reading the assertion against the constants, not from execution. Pass-one claim about networking.md staleness is corrected above.
