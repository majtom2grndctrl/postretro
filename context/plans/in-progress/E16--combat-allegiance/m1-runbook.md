# M1 runbook — loopback co-op horde fight with a drone companion

> Manual row M1 of `index.md`: "Loopback co-op horde fight with a drone companion at 150 ms: shots pass the drone, no impact plays on it, and the betrayal reaction turns it on both players."

Two engine processes on one machine, host and client over loopback, on `content/dev/maps/allegiance-companion.map`. The automated rows already prove each piece of the gate. This run checks the feel at latency and that nothing draws on a protected body.

## What the content holds

- **Map.** The E10 horde shell. Two player starts at the west wall. A `mend_pistol` pickup lies 1 m in front of each start. Two `drone_companion`s stand between the starts and the wave lanes. Two `entity_spawner`s release six `e10_horde_enemy` each.
- **Switches** (west wall, press **Use**, default E): **green** fires `allegiance.wave`, one twelve-enemy wave. **Blue** fires `allegiance.betrayal`.
- **Drone companion.** A rifle trooper in the `drones` faction (`content/dev/scripts/drone-companion.ts`). It fires projectiles from a 3 m ring, since the lanes are too narrow for the trooper's 6 m one, and drops a target that dies, standing idle about a second before the next.
- **Dev rows** (`content/dev/start-script.ts`, copied from `scripts/mend-weapon.ts`):
  - drones → player `{ damage: 0 }`
  - player → drones `{ damage: 0, dispatch: [mend] }`
  - player → player `{ damage: 0, dispatch: [mend] }`
  - drones toward player at sentiment +1
- **What that means in play.** Bullets, rockets and blasts from either side land nothing and pass the body. A mend hit stops on a drone or a teammate, registers, and heals it through the `mending` policy. Monsters, in the default enemy faction, and drones are hostile to each other at full damage.
- **Betrayal.** `allegiance.betrayal` writes drones → player `{ damage: 1 }` and sentiment −1. It does not change player → drones, so after the betrayal player bullets still pass the drones. That matches the brief's example.

## Build (once per change, from the workspace root)

```bash
cargo build -p postretro-engine -p postretro-cli -p postretro-level-compiler -p postretro-script-compiler --features postretro-engine/dev-tools
cargo run -p postretro-level-compiler -- content/dev/maps/allegiance-companion.map -o content/dev/maps/allegiance-companion.prl
```

`dev-tools` builds in the lag proxy (`POSTRETRO_NET_LAG`) and the diagnostics panel's Network tab. Without it the lag variable is ignored. The level script and the dev manifest compile at engine startup through the `scripts-build` sidecar built above.

## One-time character setup

The dev mod declares `saves`, so a boot `--host` or `--connect` with no selected character ends or leaves its session. The log reads `--host refused: this mod needs a selected character` or `--connect refused: …`. Give each process its own player-data directory, so the two seats claim different characters. Create a character in each:

```bash
cargo run -p postretro-cli -- run --install-root .
cargo run -p postretro-cli -- run --install-root . --app-name postretro-dev-client
```

In each window choose **CHARACTERS**, then **CREATE** (or **SELECT** an existing one), and quit. The selection is saved with that app name's game saves.

## Run

```bash
# Terminal 1 — host, unconditioned.
RUST_LOG=info cargo run -p postretro-cli -- run --install-root . content/dev/maps/allegiance-companion.prl --host 27015

# Terminal 2 — client, conditioned. 75 ms each way through its proxy ≈ 150 ms round trip.
POSTRETRO_NET_LAG=75 RUST_LOG=info cargo run -p postretro-cli -- run --install-root . --app-name postretro-dev-client --connect 127.0.0.1:27015
```

- Condition the client only. Its proxy delays both directions, so 75 ms gives about 150 ms of RTT. Conditioning the host as well doubles it.
- Confirm the latency in the client's diagnostics panel → **Network** tab: measured RTT should read about 150 ms.
- If M1's "150 ms" means one-way rather than round trip, use `POSTRETRO_NET_LAG=150`, for about 300 ms of RTT.
- The client loads the host's level, so it takes no map argument.

## Steps and what to observe

Run every check from the **client's** screen, then repeat it from the host's. The client is the side that predicts under latency.

1. **Arm up.** Each player walks over the mend sidearm in front of their start. Keep the dev loadout's reference pistol, rifle and rocket in reach.
2. **Start the fight.** Press the green switch. Twelve horde enemies spawn in the east and north lanes. Some may hold past the baffles until a player shows; the drones idle meanwhile. Each drone acquires the nearest monster and fires. Monsters attack the drones and the players.
3. **Shots pass the drone.** Stand so a drone is between you and a monster. Fire the pistol, the rifle and a rocket through the drone.
   - Pass: each shot lands on the monster behind, with its damage number and damaged-enemy bar.
   - Pass: the drone shows no spark burst, no impact sound and no damage number.
   - Pass: the drone's health is unchanged.
   - Pass: a rocket passes the drone and bursts on what is behind it. Its blast does not hurt the drone.
   - Pass: the same holds on the host's screen for the client's shots.
   - Repeat with the drone moving and with you strafing. Prediction must still pass the drone at 150 ms.
4. **The drone's shots pass you.** Stand in a drone's firing lane while it shoots at a monster behind you.
   - Pass: its projectiles fly through you and hit the monster.
   - Pass: you take no damage, and no hit indicator or impact draws on you.
5. **Mend, both directions.** A mend sidearm hit stops on the drone and heals it, so an impact *does* play there by design. Do not use the mend sidearm for step 3. A mend hit on a wounded teammate heals them, and their own HUD shows it. Check the host healing the client and the client healing the host.
6. **Betrayal.** Stand each player near a different drone, then press the blue switch.
   - Pass: within a moment both drones turn from the monsters to the players.
   - Pass: their projectiles now stop on the players and damage them.
   - Pass: both the host's and the client's health drop, with the damage direction indicator showing on each.
   - Pass: player bullets still pass the drones. That is expected, as described under What the content holds.
7. **Reset.** The betrayal row lives with the run, so quit both processes and relaunch for a fresh table.

## Failure looks like

- A spark, impact sound or damage number on a drone from a bullet or rocket, on either screen. Or a drone's health dropping from player fire.
- A shot that stops on the drone in the client's prediction but lands on the monster on the host. Signs: a predicted impact draws on the drone on the client, or the monster loses health with no impact drawn. Either is a host/client pass mismatch.
- A rocket blast that hurts a drone, or a player standing near one.
- A drone acquiring a player before the betrayal, or after it acquiring only the host and never the client's pawn.
- A drone aiming at a corpse while live enemies, or players after the betrayal, stand in reach.
- A client's mend shot passing the host's pawn.
- After the betrayal, drone projectiles still passing through the players, or landing on the host only.
- Any `[Scripting]` warning naming `setFriendlyFire`, `setSentiment` or an undeclared faction when the blue switch fires.

Also capture the client log and the Network tab's RTT reading with any failure.
