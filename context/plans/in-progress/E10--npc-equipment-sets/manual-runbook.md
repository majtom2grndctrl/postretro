# E10 owner proof runbook

M01–M03 are outstanding owner checks and block landing. CPU tests and a successful bake do not certify these rendered results. Record observations below against the final reviewed build.

## Prepare this checkout

Run from the E10 workspace root. Build the required sibling helpers before launching; the content CLI compiles nothing. These are maintainer commands, not SDK-bundle instructions.

```sh
CARGO_INCREMENTAL=0 cargo build --offline --features dev-tools -p postretro-engine -p postretro-cli -p postretro-script-compiler -p postretro-sim -p postretro-level-compiler --bin postretro-engine --bin postretro --bin scripts-build --bin gen-script-types --bin prl-build
target/debug/prl-build content/dev/maps/npc-equipment-test.map -o content/dev/maps/npc-equipment-test.prl --fail-on-leak --no-tui
target/debug/postretro run --install-root . content/dev/maps/npc-equipment-test.prl --windowed --app-name e10-equipment-host
```

Complete any first-launch prompts. The distinct test app names below keep this run's settings and saves separate from ordinary play; retain them until proof is recorded. Restart the level for a fresh loadout if an NPC dies or moves too close to show the distance-triggered draw.

## M01: keyed placements and equip

The same `equipment_surface_grunt` class appears twice: squad A at editor `(576,256,16)` starts on `rifleKit`; squad B at `(576,512,16)` starts on `plasmaKit`, with the visor and armor40 over base0. The rifle and the plasma share the limitator hand bake, so they look alike in hand; a carried rifle that is not in hand shows on the back. The visor is a cyan band over the eyes.

Inspect both hands and squad B's head. Turn around at spawn to find the three repeatable west-wall Use switches. From lower to higher editor Y they are Rearm, Draw Rifle, Disarm. Disarm then Rearm gives a repeatable gear/hand change; Rearm alone keeps an already carried gun in hand. Wait at least 250 ms between uses. Record which switch fired, the before/after hand and visor, and any misplaced or stale prop. A projectile/mount-data assertion does not replace this visual check.

## M02: graph draw clip

Disarm squad B, then Rearm while farther than 12 m from it. The newly equipped plasma is initially in hand; the graph enters `drawRifle`, playing the limitator `reloading` clip with `swap` stamped at 1000 ms. Observe immediately before, at and after that event: the plasma leaves the hand as the rifle leaves the back and appears in hand; since the two look alike, watch the back empty. No rendered frame may show both hand guns or neither. The incoming rifle then raises for 180 ms.

The Draw Rifle Use switch equips `plasmaKit`, then starts the scripted timer path (350 ms lower); a squad B already holding the rifle shows no change. So use the distance-triggered graph draw for this row's clip-event observation. Record video or frame observations around the event if practical.

## M03: host and two clients at 150 ms RTT

Use identical built content on all three processes. Start the host in one terminal without impairment:

```sh
target/debug/postretro run --install-root . content/dev/maps/npc-equipment-test.prl --windowed --app-name e10-equipment-host --host 27015
```

Start client 1 and client 2 in separate terminals. Condition only each client endpoint: 75 ms in each direction gives 150 ms added RTT; jitter and loss are pinned to 0. Do not also condition the host.

```sh
POSTRETRO_NET_LAG=75,0,0 target/debug/postretro run --install-root . content/dev/maps/npc-equipment-test.prl --windowed --app-name e10-equipment-client1 --connect 127.0.0.1:27015
POSTRETRO_NET_LAG=75,0,0 target/debug/postretro run --install-root . content/dev/maps/npc-equipment-test.prl --windowed --app-name e10-equipment-client2 --connect 127.0.0.1:27015
```

Each command owns its terminal until its process exits. On different computers, use the host's IPv4 address instead of 127.0.0.1. Confirm the log reports the enabled lag proxy and inspect measured RTT in the diagnostics Network tab; record the actual value.

On both clients inspect keyed spawn, Disarm→Rearm, a timer-based Draw Rifle and the graph clip draw. Compare current hand, slung gun and visor with the host before and after each change. Join client 2 after one equip to check its initial materialization, then repeat the equip with both present. The packet can arrive later, but the presented models must agree with the host's state at the snapshot they display. Record any double/empty hand, stale visor, wrong rig bake or disagreement. Exit all three processes when finished.

## Record

| Row | Build SHA, platform and roles | Conditions and observations | Result |
|---|---|---|---|
| M01 | pending | keyed hands/visor; Disarm→Rearm | outstanding |
| M02 | pending | graph reloading swap at 1000 ms; no double/empty hand | outstanding |
| M03 | pending | host+2clients;75,0,0 on clients only; measured RTT; spawn/equip/switch | outstanding |

Return these results to this chat. A passing result clears only its manual row; final landing still waits for the owner's explicit “land the plane.”
