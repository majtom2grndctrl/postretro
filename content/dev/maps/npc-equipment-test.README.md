# NPC equipment fixture

`npc-equipment-test.map` places two `equipment_surface_grunt` NPCs: squad A starts with `rifleKit`; squad B starts with `plasmaKit`, including the visor and 40 armor capacity. Between them, further back, squad C is an `equipment_surface_quickdraw`: the same grunt and kit at `weaponSpeed.switch` 2. The TS/Luau declarations live in `../scripts/equipment-surface.ts` and its `.luau` twin. The full descriptor/reaction IR is checked through both mod-init runtimes.

From the workspace root, bake and launch with the standard dev tools:

```sh
CARGO_INCREMENTAL=0 cargo run -p postretro-level-compiler -- content/dev/maps/npc-equipment-test.map -o content/dev/maps/npc-equipment-test.prl --fail-on-leak --no-tui
CARGO_INCREMENTAL=0 cargo run -p xtask -- run --features dev-tools -- content/dev/maps/npc-equipment-test.prl
```

Turn around at the player spawn to reach the three west-wall use switches. Each acts on squads B and C together. From lower to higher map Y:

- **Rearm plasma squads** equips `plasmaKit`. A weapon still carried stays in hand.
- **Draw plasma squad rifles** equips `plasmaKit`, then draws the rifle through the scripted switch timers. It works on a disarmed squad too; with the rifle already in hand it changes nothing.
- **Disarm plasma squads** equips the explicit weight-zero empty set, removing their weapons and visors.

Disarm then rearm gives a repeatable gear/capacity change. The switches can be reused after 250 ms. Restart the map if a subject dies.

A plasma carrier that has noticed a player more than 12 m away enters `drawRifle`. Noticing takes about a second at the level's start. The `reloading` clip then swaps the hand at its `swap` event at 1,000 ms, then the incoming weapon raises. Squad C plays the clip at twice the rate and swaps at 500 ms. The script switch uses the weapon timers instead. The rifle has one bake for the hand and one, `limitator_back`, solved flat against the back; the plasma rifle reuses the hand bake, so both guns look alike in hand and the back shows which one is drawn. The visor is fitted to the limitator head. These are fixture props, not finished art.

A successful bake or data test does not establish the rendered or conditioned co-op acceptance rows; those remain owner checks in the E10 plan.

The room has three separated player spawns for a host and two clients. The
[owner proof runbook](../../../context/plans/done/E10--npc-equipment-sets/manual-runbook.md)
records the exact build/launch commands, repeatable graph-draw sequence and
client-only 75 ms per direction impairment for 150 ms RTT. M01–M03 remain
outstanding until the owner records the rendered results.
