# wieldable-pickup-drop

Manual E16 fixture for world wieldable acquisition and drop.

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/wieldable-pickup-drop.map -o content/dev/maps/wieldable-pickup-drop.prl
cargo run -p xtask -- run content/dev/maps/wieldable-pickup-drop.prl
```

The player starts with the reference shotgun in slot 1 and pistol in slot 2.
Both are touchable, visible when dropped, and retain their weapon state. The dev
loadout fills all ten weapon slots, so a weapon must go before another fits.

1. Walk forward over the first SMG. It uses `auto` mode, and with no slot free it
   stays. Select a weapon you can spare, such as **9**, press **G**, and step back
   over the SMG: it disappears and fills the empty slot.
2. Drop one more, such as **8**, and continue to the second weapon, a shotgun. It
   uses `press` mode. It remains in the world until you press **E** while in range.
3. Press **2** to select the pistol, then **G** to drop it. The world mesh
   appears in front of the player. Step away and walk back into its radius to
   re-acquire it through `auto` mode.
4. Press **1** to select the shotgun, then **G**. Its dropped mesh remains
   until you stand in range and press **E**, exercising `press` re-acquisition.

For a co-op check, run the same PRL with `--host` on one machine and connect a
second client. Both map pickups and dropped weapons should appear once, vanish
after host-authoritative acquisition, and leave no duplicate held world item.
