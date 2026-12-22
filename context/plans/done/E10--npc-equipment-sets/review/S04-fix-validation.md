# S04 NPC equipment graph-retarget fix gate

Date: 2026-12-17. Worktree `HEAD`: `76f7f755306a1a173cd71a91514771df87fafd46`.

## Red/green evidence

The fixed `crates/ai/src/npc_equipment.rs` bytes were backed up to `/private/tmp/S04-fixed-npc_equipment.rs` and review task-temp `.S04-npc_equipment.fixed.backup.rs` (SHA-256 `58407afa82a1a707838f464597e422f4696750176bbb70e286dddaba0517c84d`). Only the changed `settle_switch` caller argument was temporarily reverted to the HEAD expression `invalidated || timing == Some(WieldEvent::Unavailable)`. The regression test file was left unchanged.

Red command:

```sh
CARGO_INCREMENTAL=0 cargo test -p postretro-ai npc_equipment_runtime_graph_retarget_keeps_new_clip_owner_and_captured_lower -- --nocapture
```

Compilation succeeded. The single filtered test failed at `npc_equipment_runtime_tests.rs:378:18` with `the accepted draw owns its pending event`. This is the expected ownership assertion, not a compile failure.

The fixed bytes were restored immediately. Their SHA-256 matched the backup exactly. Both backups were removed after the match. No source/test edits were made during the green phase.

## Fixed-source checks

```sh
CARGO_INCREMENTAL=0 cargo check -p postretro-ai --tests
```

Passed (`dev` profile, 6.36s).

```sh
CARGO_INCREMENTAL=0 cargo test -p postretro-ai 'clip_timed::npc_equipment_runtime::' -- --nocapture
```

Passed: 20 tests, 0 failed. The requested alias filter `clip_timed_tests::npc_equipment_runtime::` was also tried but matched 0 tests, so it is not counted as validation; the actual test path reported by Rust is `ai_tests::clip_timed::npc_equipment_runtime::`.

```sh
CARGO_INCREMENTAL=0 cargo test -p postretro-ai npc_equipment_wield_clip_missing_event_owner_or_clip_uses_timer_fallback -- --nocapture
```

Passed: 1 test, 0 failed. This existing test is in `clip_clock/wield_tests.rs`, outside the NPC equipment runtime module.

`cargo fmt --check` completed with no output. `git -c core.fsmonitor=false diff --check` passed. No full suite, preflight, or commit ran. Final source hash for `npc_equipment.rs` is `58407afa82a1a707838f464597e422f4696750176bbb70e286dddaba0517c84d`. Disk had 17 GiB free at final check; primary usage was 22% remaining (78% used).
