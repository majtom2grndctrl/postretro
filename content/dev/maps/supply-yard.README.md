# Supply Yard

Dev map for everything a player takes, spends and buys: items, ammo, charge,
money, prices, weapon slots and the shop menu, alone and with two machines. It
opens from the menu: LEVEL SELECT, Development tests, Supply Yard. Build it
first, from the workspace root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/supply-yard.map -o content/dev/maps/supply-yard.prl
cargo run -p postretro-cli -- run --install-root . content/dev/maps/supply-yard.prl
```

The `.prl` is a local build artifact; do not commit it.

You play `player_yard`: a pistol, four weapon slots, and armour in place of the
shield. `scripts/supply-yard-items.ts` declares it, the items and what is for
sale; `scripts/supply-yard.ts` is the level script.

## Reading the screen

- **Left:** cash, shells, plasma, keys, weapons carried and slots, and armour.
- **Under the reticle:** what E would do now: `Use`, or an item with its price.
  `CAN'T AFFORD` shows beside a price you cannot pay. A `Hold` line shows when
  holding E for a second would trade the weapon in your hand.
- **Lower right:** ammo, or a charge bar with the plasma rifle in hand.
- **Top:** the room you are in and what to try there.

Stand-ins for item models: a red cube is a medkit, a slab is armour, a grenade is
shells, a blue cube is plasma, an explosive charge is cash, a baton is the key.

## Rooms

Eleven small rooms in a loop, and a closet that opens. You start facing the
clinic (east).

- **Start.** Walk over the plasma rifle. Empty it: the charge bar drains, waits a
  moment and fills again, in hand or not.
- **Clinic.** At full health and armour, walk over the medkit and the slab: both
  stay. Step on the red pad, which takes armour before health, and try again.
  Each comes back after five seconds.
- **Ammo.** Shells once, and a crate by the south wall that is never empty: stand
  on it and the count climbs to 250 and stops. The plasma cube stays while your
  charge is full, so fire the rifle first.
- **Cash.** Three stacks of 100 along the south wall, and one in the corner that
  comes back after ten seconds.
- **Pile.** A shotgun, a rocket launcher and an SMG, close together. Turn from one
  to the next without moving: the prompt names the one nearest the reticle, and E
  takes that one. With four weapons the prompt changes to the trade. Tap E:
  nothing is taken. Hold E: the weapon in hand drops and the other is in hand.
- **Key.** North of the pile. Take the key: the west wall opens and two enemies
  come through.
- **Shelf and machine.** Look at the armour: 100 cash. Look at the launcher: 5000
  and `CAN'T AFFORD`. E on the launcher buzzes and takes nothing. E on the armour
  pays. With yours full the prompt stays, and E buzzes and costs nothing. E at
  the lit machine sells 8 shells for 50.
- **Delivery.** The lit button puts cash on the floor by the south wall. A second
  press adds nothing until it is taken.
- **Shop.** E at the counter opens the menu. The shells button goes dark at 250
  shells or under 50 cash. Any other purchase that is refused buzzes.
- **Vault door.** E at the lit panel pays 300 and the door rises. With less, it
  buzzes. Once paid for, the panel does nothing.
- **Vault.** A medkit, armour, and a rifle for each player. With four weapons,
  hold E for the rifle.

## The vault and the run

Once paid for, the vault stays open for the run. LEVEL SELECT starts no run, so
start one in the yard: in the runs menu, where NEW GAME is, press New Supply Yard
run. It takes slot 3.

1. Pay at the vault's panel, go back to the menu, and press Continue on slot 3.
   The door rises by itself as the level loads, and the panel does nothing. Your
   cash is still less the price.
2. Press New Supply Yard run again. The door is shut and for sale.

## Two machines

```bash
cargo run -p postretro-cli -- run --install-root . content/dev/maps/supply-yard.prl --host
POSTRETRO_NET_LAG=75 cargo run -p postretro-cli -- run --install-root . content/dev/maps/supply-yard.prl --connect 127.0.0.1:27015
```

On two computers, use the host's address in place of `127.0.0.1`.
`POSTRETRO_NET_LAG=75` on the client adds 75 ms each way, a 150 ms round trip.
Try each of these from both seats:

- **Plasma rifle, and the vault's rifle.** Each player takes their own. It goes from
  the taker's screen alone, and the other still sees it and can take it.
- **Medkit, armour, shells.** The first to touch takes it, and it goes from both
  screens. On the client it goes about 150 ms after the touch, and never comes
  back without its timer.
- **Cash.** One of you takes a stack and both counts rise by 100.
- **Pile.** Both look at the same weapon and press together. One of you gets it, and
  the other gets nothing. The client's prompt follows their look about 150 ms late.
- **Trade.** The client fills four slots and trades. The weapon they put down lies
  there once, on both screens.
- **Shelf.** Both look at the armour and press together. One pays. The other keeps
  their cash and hears the buzzer.
- **Shop.** The client opens the menu: it opens on their screen alone. Each press
  there is one sale.
- **Vault door.** Either pays and it opens for both. Press together with 300 each:
  one of you pays.
- **Plasma.** The client fires the rifle dry. The bar drains smoothly, fills after
  a moment, and does not jump.
- **Revive.** Drop a weapon (G) by the red pad, then fill your four slots again.
  The other player steps on the pad until they go down there. Hold E beside them:
  they stand up, and no weapon changes hands.
