# E21 weapon clips and hands: manual tests

What only a person can judge, in one sitting of about an hour: rows 61–65, row 51 on a real GPU, and two looks. Parts A to C need one machine. Part D needs two, or one machine running two processes. Write the result in the table at the end.

## Prepare

From the workspace root. The content CLI compiles nothing, so build its helpers first.

```sh
cargo build --features dev-tools -p postretro-engine -p postretro-cli -p postretro-script-compiler -p postretro-sim -p postretro-level-compiler --bin postretro-engine --bin postretro --bin scripts-build --bin gen-script-types --bin prl-build
cargo run -p postretro-level-compiler -- content/dev/maps/vault-test.map -o content/dev/maps/vault-test.prl --fail-on-leak --no-tui
cargo run -p postretro-level-compiler -- content/dev/maps/npc-equipment-test.map -o content/dev/maps/npc-equipment-test.prl --fail-on-leak --no-tui
cargo run -p postretro-level-compiler -- content/dev/maps/coop-presentation-test.map -o content/dev/maps/coop-presentation-test.prl --fail-on-leak --no-tui
cargo run -p postretro-cli -- bake-model-textures content/dev/models/cyberpunk_weapons/rifle/view.gltf
cargo run -p postretro-cli -- bake-model-textures content/dev/models/exo_red/arms.gltf
```

Weapons: `1` shotgun, `2` pistol, `3` rifle, `4` plasma, `5` rockets. `R` reloads, left mouse fires, `C` crouches, `Shift` held sprints, `Space` jumps, `E` uses.

The game logs only errors unless `RUST_LOG` says otherwise, so set it once in each terminal you play from. In PowerShell, write `$env:RUST_LOG = 'info'` instead.

```sh
export RUST_LOG=info
```

Read the log at every start. Any line with `[Weapon clips]` in it is a failure: the dev content should produce none.

## A. First person (rows 62 and 63)

```sh
cargo run -p postretro-cli -- run --install-root . content/dev/maps/vault-test.prl --windowed
```

### A1. Rifle and arms (62)

1. Press `3`. The rifle rises in both hands. **Fails if** the rifle pops into view, a hand arrives late, or a gap opens between a hand and its grip.
2. Stand still for ten seconds. The rifle idles and both hands stay closed on it. **Fails if** the pose jumps once every three seconds, where the clip loops.
3. Tap fire, then hold it. The slide works on every shot and the rifle kicks back. **Fails if** the hands slide along the rifle or the recoil looks doubled.
4. Fire a few rounds and press `R`. The magazine comes out, the left hand lets go and comes back with the new one, and it seats. The two sounds land as the magazine leaves and as it goes in; with a gamepad, it rumbles as it seats. **Fails if** a sound is early or late, or if the old magazine-out sound also plays the moment you press `R`.
5. Reload again while swinging the view hard, then while running and jumping. Hands stay on the grips. **Fails if** the rifle and arms drift apart.
6. Climb a ledge, once with the rifle at rest and once mid-reload. Rifle and arms go down and come back together. **Fails if** the arms stretch or stay behind.

### A2. Switching and shells (62)

1. Switch `3`, `2`, `3`. The pistol has no clips and no grips, so it moves as before and shows no arms. **Fails if** arms stay on screen with the pistol, or the rifle's lower or raise plays twice, once as a clip and once as a slide.
2. Switch away in the middle of a reload, then back. The reload stops at once and the rifle comes up whole. **Fails if** the magazine is still out.
3. Press `1` and empty four shells. Press `R`, let two go in, then fire. The shot cuts the reload. **Fails if** the dip stays, or a shell sound follows the shot.

### A3. Extreme grips and the elbow (63)

Leave the game running and edit `placement` in `content/dev/scripts/reference-rifle.ts`. Each save applies in a second or two. Reload the rifle once at each value:

| `positionFromCenter` | Expect |
|---|---|
| `{ right: 0.3, up: -0.45, forward: 0.6 }`, as shipped | Both hands on their grips throughout. |
| `{ right: 0.3, up: -0.45, forward: 1.1 }`, too far | Arms straighten toward the grips and stop short. |
| `{ right: 0.1, up: -0.3, forward: 0.25 }`, too close | Arms fold and stay in one piece. |
| `{ right: 0.6, up: -0.15, forward: 0.7 }`, across the body | The left arm reaches over. |

Watch the left elbow through each reload. **Fails if** an elbow flips from one side to the other, an arm twists through itself, or a mesh vanishes. If it flips at the shipped placement, the bend-plane rule does not hold and the arms need an authored pole. Restore the file afterwards.

**Look: the left wrist.** At the shipped placement, watch the left hand as the magazine goes in. The grip was re-authored after the owner rejected an 81–89° bend; it now peaks at 39°, 22° of that sideways. **Fails if** the wrist looks broken, or the thumb cuts through the magazine. The fix is in the art: turn `grip_l`, then retune `THUMB_L`, in `tools/build_dev_viewmodels.py`.

## B. An NPC on the draw (row 64)

```sh
cargo run -p postretro-cli -- run --install-root . content/dev/maps/npc-equipment-test.prl --windowed
```

Three NPCs face you. The left and right ones are ordinary. The middle one, further back, switches at twice the speed. It and the one on your left start with a plasma rifle in hand and a rifle on their back. They draw the rifle when they notice you, about a second after the level starts, and only while you are more than 12 m away, so stay where you start. The two guns look alike, so watch the back.

1. Watch those two as the level appears. To see it again, restart the level.
2. Both start the motion together. The middle one has the rifle in hand half a second into it, the other after a full second. The back empties at the same moment as the hand changes.

**Fails if** both draw at the same rate, a hand is empty or holds two guns on any frame, or the middle one changes guns while its arm is somewhere else in the motion than the ordinary one's.

## C. The body, and the docs

**Look: torso over a crouched walk.** Your own body shows in your shadow only, so judge this in part D on the partner, but decide it as its own question. The hips stay with the legs. So a reload over a crouched walk lifts the torso 10–30° out of the crouch, and a walking reload sways the shoulders about 21° where a plain walk sways them 7°. Decide whether that reads as a person working on a weapon, or as a torso that floats.

**Docs (65).** Run the bundle check, then open the bundle's own copy of the docs:

```sh
cargo run -p xtask -- sdk-check
```

Read "Weapon clips" and "First-person arms" in `docs/scripting-reference.md`, and "Weapon viewmodels and arms" in `docs/character-animation.md`. **Fails if** the check fails, a link or path leads nowhere, or you could not give a weapon of your own a reload from those pages alone.

**Captures (51).** The container this was built in has no GPU. This draws a capture taken mid-reload and compares two runs byte for byte:

```sh
POSTRETRO_REQUIRE_GPU=1 cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored
```

In PowerShell, set `$env:POSTRETRO_REQUIRE_GPU = '1'` first. **Fails if** any test fails, or if none ran.

## D. Co-op (row 61)

Both machines need this same build and content. The host runs clean; only the client is impaired, since conditioning both doubles it. `75,30,2` is a 75 ms delay each way, up to 30 ms of jitter and 2% loss, about 180 ms of round trip. The lag setting works only in a `dev-tools` build, as above.

On the host:

```sh
cargo run -p postretro-cli -- run --install-root . content/dev/maps/coop-presentation-test.prl --windowed --app-name e21-host --host 27015
```

On the client, with the host's IPv4 address, or `127.0.0.1` on one machine. In PowerShell, write `$env:POSTRETRO_NET_LAG = '75,30,2'` for the first line.

```sh
export POSTRETRO_NET_LAG=75,30,2
cargo run -p postretro-cli -- run --install-root . content/dev/maps/coop-presentation-test.prl --windowed --app-name e21-client --connect 127.0.0.1:27015
```

Check the client's log for `lag proxy seeded from POSTRETRO_NET_LAG`. Alt+Shift+` opens the Diagnostics panel, whose Network tab shows the measured round trip.

1. **Watch the partner.** One player holds the rifle and works through reload, fire, a switch away and a switch back, first standing, then running, crouch-walking and jumping. The other watches. Then swap, so each action is seen from the host and from the client. The legs never miss a step, the gun stays in the hand, and the magazine sound lands as the hand reaches the weapon. **Fails if** the legs freeze or restart, an action plays twice or never ends, or the gun leaves the hand.
2. **The torso look** from part C: a reload while crouch-walking, and one while walking.
3. **Your own late reload, on the client.** Press `R`. The clip starts a moment after the key and ends with the rounds in. Fire, draw and put-away start at once. **Fails if** the clip starts and jumps back, or a sound plays twice.
4. **A shell cut late, on the client.** Reload the shotgun and fire midway. **Fails if** the reload starts again after the shot.
5. **A late joiner.** Close the client. Start it again, and have the host fire a rocket and reload, a two and a half second reload, over and over while it joins. The client's first sight of the host is a body part-way through the reload. **Fails if** the reload starts from its beginning, or old sounds play all at once.
6. **The reload meter after a cut, on the client.** Cut a reload with a switch. The view shows the cut at once, while the HUD meter runs on until the host's news arrives, about one round trip. Decide whether that reads as lag or as a fault.
7. **Your own body, on the client.** Look at your shadow while you reload and switch. The body follows the host's record, so it trails first person by about a round trip. Decide whether it distracts.
8. **The gun changing hands, on the watching screen.** As the partner switches, the model in the hand may change one tick after the action does. **Fails if** you can see a wrong or missing gun at normal speed.

The body has no draw or put-away clips yet, so the rifle's borrow the reload at a fast rate. They show that the action plays and when; do not judge their motion.

## Results

| Row | Machines and build | What you saw | Result |
|---|---|---|---|
| 61 co-op | | | |
| 62 first person | | | |
| 63 grips and elbow | | | |
| 64 NPC draw | | | |
| 65 docs | | | |
| 51 captures | | | |
| Look: torso and sway | | | |
| Look: left wrist | | | |
