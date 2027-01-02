# E25--players-apart — research

## Keeping the map left loaded

The second half of `ready/E25--seam-double-back` until 2027-01-02, when the owner folded it in here. The owner had agreed it on 2027-01-01. It saves time and nothing else: no entity, door or script runs in the kept map. It is material for this brief, not a decision of it (`index.md`, Open questions).

Once two maps can run, the map left might simply go on running while a player is still in it. What follows assumes that it cannot.

In the rows below, the **window** is a seam's prefetch region and the rooms that open onto it. The record is the one `ready/E25--map-state-and-resets` keeps for each map.

**Decisions as agreed**

- **At a seamless swap the map left stays in memory, ready to go back to** (owner). It becomes the level loaded ahead for the seam the players arrived through. Nothing it still holds is read from disk or lit again. Going back keeps the other map the same way.
- **It goes once every player has been outside the seam's window for five seconds** (owner). The window is the prefetch region and the rooms that open onto it, and anyone coming back in starts the count again. Stepping out for a moment then costs no load. The count decides when a whole map is let go, and nothing else. No size asked for follows it, as the IP constraints ask (`rendering_pipeline.md` §4, Seam windows).
- **In all else it is a level loaded ahead like any other.** Whatever ends such a load ends this one at once, a growth the running map needs included. If players still want it, it loads again from disk, as today. A level loaded ahead that nobody has crossed from still goes with the last eye.
- **The running map's pools grow back while a kept map waits beside it,** where both fit. Today they wait for the map left to go, which a guest who lingers would now put off for good. Their size still follows the local eye's cell and a compiled bound.
- **Keeping a map saves time and never changes what players find.** Its entities, doors and triggers come back from its record through an ordinary commit, as they would after a load from disk (`entity_model.md` §7f). What waits is loaded data, lit as players would find it, and never its entities.
- **Every part of a running level says what becomes of it when that level goes back to waiting:** kept, put back, or made again. One that does not say fails a check. The unload table (`boot_sequence.md` §4) is the nearest thing, but an item missing from it passes. A part nobody thought of would show one visit's state in the next.

**Acceptance rows**

- Right after a swap the map left is the level loaded ahead, its file is not opened again, and no light is composed again but for what a turn of the view or a changed light asks. It goes five seconds after the last eye leaves the window, a guest's and a dead player's included. Back in just before that, it stays, and the count starts over. An open wait or a queued swap keeps it. A level loaded ahead on a first approach goes at once, as today.
- A guest sets off the swap alone, the host far away: the kept map waits for the guest to arrive. If they disconnect, or are not in ten seconds after they began to load, the five seconds begin. Time with the host's window hidden hardly counts towards the ten, as for a door wait.
- Every part of a level's renderer set, streaming sessions and load products says what becomes of it. Adding one that does not say fails the build or a test naming it.
- Each thing that ends a level loaded ahead ends a kept one: a level request, a second seam's turn, a new shadow tier, suspend, and a growth the running map needs. While a player's eye is still in the region, the seam loads the map again and the crossing works. A `loadLevel` or suspend while the swap is part-way leaves neither map behind. (K1)
- The same walk back, once with the map kept and once with it loaded from disk: the same entities, doors, lights, sounds and navigation, and the same first picture. A light that a script recoloured and one caught mid-fade are as the record says on the first frame drawn. (K2)
- A whole reset of the kept map, and `resetEntities` on it, fired from the running map: players go back to it reset.
- Video memory and system memory: after the swap no more than before it, apart from what the running map spawned. After ten round trips, the same as after one. Once it goes, the same as if the map had never been kept. A swap a guest set off while the host stood far away is included.
- With a guest lingering in the window and the host outside it, the running map's pools reach whole-map size where both fit. Where they do not, the kept map goes as soon as the running map needs the room. The size asked for changes only with the local eye's cell, with a map coming to wait or going, and with a growth the running map needs: never with what the kept map holds or asks for. When the five seconds run out and the kept map goes, the size asked for is the one the local eye's cell already gave.
- A texture, reflection or window-size setting changed while a map is kept: it comes back at the new setting.
- Manual: Measure and report, on the Mac and the PC, for every dev pair: time from a swap until the map just left can be crossed to, and the longest frame around the swap, with the map kept and with it reloaded. Split the time into loading, lighting and the script VM. Hypothesis: kept, it is ready within half a second of the swap's last frame on every pair, where the oversized pair takes about five seconds today, nearly all of it lighting, and no frame grows.

**Path**

- `Renderer::publish_level_set` already takes `PreviousLevelSet::KeepResident`, which only tests use. Production unloads the old set before it publishes, so that order changes.
- What a running level has used up must be made again or put by: *What a swap uses up*, below. `SessionStreaming::promote` has no way back, and `check_level_bundle` would open second sessions on a set that has some.
- Riskiest: the light. What play left composed is mostly what the record will restore, so keep it: putting lights back to authored first would stale those rows and compose them twice. What differs is a light in the seam, which starts over on a swap, and one a reset matched. `ShResidencyState::hold_compose` already speaks of a set that "left play".
- The way back also waits for the level script's VM. Build the next one before the swap, while the map still runs: at the capped share of each frame it is the longest wait left.

### Memory

- Before a swap with the local eye in the region, the running map's pools stand at window size, and so do the held map's. After it, the entered map stays at its window's size while the local eye is in its region (`ResizePolicy`, `entered`). So both maps already fit together at the swap, and keeping the old one asks for no more than that.
- Glossy targets belong to the published set alone. `KeepResident` releases them.
- A guest can set off a swap with the host's eye outside the region. The map left then stands at its full size, which the fit guard allowed beside the held one. The host arrives at a player start, outside the region, and the entered map wants its whole size back. `rendering_pipeline.md` §4 makes that wait for the map left to leave the ledger. Keeping it would put that off for as long as the guest stays, so the rule has to change.
- `LevelLoads` has one active load and `SessionStreaming` two places, running and beside. The kept map takes the one beside. A second seam's load supersedes it, as it does any load ahead.

### What a swap uses up

What a held level needs, and what is left of it once that level has run. Read by an agent, spot-checked: `publish_level_set`, `PreparedModel::parsed`, `ResizePolicy`, `build_held_script_vm`.

| Part | After running | To hold it again |
|---|---|---|
| Parsed world, script source, static collision | Whole; the unload drops it | Keep |
| Geometry, textures, materials, shadow maps | Whole in the GPU set | Keep the set (`KeepResident`) |
| Lightmap, mask, SH and probe pools, with their sessions | Valid, resident for the last view | Keep; the sessions need a way back from running to beside, which does not exist |
| Light buffers, animation descriptors, scripted samples, promoted weights, composed rows | Hold what play wrote | Bring to what the record restores. Any light whose value moves stales its rows (`rendering_pipeline.md` §4, Changing light). No reset to authored was found |
| Fog volumes, sprites, mirror targets | Rewritten each frame, or handed back | Nothing known |
| Mover start poses, entry points, first light, arrival cells | Dropped | Make again from the world. First light also needs the model list |
| Prepared models | Taken by the commit | The shared model cache carries their parse products while an entry lives |
| Decoded sounds | Taken by the commit | Put by, or decode again from disk |
| Script VM | Served its one run | Build again |
| Navigation, registry, light and fog bridges | Cleared | Built by the commit, as ever |

Generation numbers only rise, and a prefetch, a queued swap and stage retirement are all keyed by one. A kept map needs a new one. `reserve_lightmap_generation_floor` argues its safety from the old session ending before the commit, which no longer holds.

### Pinned orderings

| id | Scenario | Ordering | Expected |
|---|---|---|---|
| K1 | Swap part-way, the map left just kept | Swap frame → `loadLevel`, or suspend → the commit's last frame never comes | Both maps go; nothing of either stays in memory or in the load list |
| K2 | A light changed by play in the map left | Script recolours it → swap → held frames compose the kept map → swap back → first drawn frame | Lit as the record says in every frame drawn; no picture shows the authored or the stale light |
