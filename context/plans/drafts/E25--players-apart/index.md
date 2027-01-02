# E25--players-apart

Brief · draft, a starting point for `/draft-session`, which it has not been through · Epic 25 · reads: `context/lib/boot_sequence.md` §4, §8 · `context/lib/entity_model.md` §7e, §7f · `context/lib/networking.md` · `context/lib/rendering_pipeline.md` §4 (Seam windows) · comes after `ready/E25--seam-double-back`, `ready/E25--map-state-and-resets` and U4 (`drafts/E25--map-transitions`) · evidence: `research.md`

## Problem

Requested capability (owner, 2027-01-01). Co-op players go everywhere together: when one crosses a seam the whole party goes, and turning back needs everyone to agree. The engine draws and simulates one level at a time (`boot_sequence.md` §8). When this is done, co-op players may be in different maps at once, each playing in theirs, and a player who crosses pulls nobody along.

## Decisions

Only what the owner has settled.

- **The host keeps a guest's map in memory to track where the guest is** (owner, 2027-01-01).
- **Until this is built everyone crosses together** (owner, 2027-01-01).
- **Keeping the map left loaded folds in here** (owner, 2027-01-02). It was the second half of `ready/E25--seam-double-back`. What was agreed for it, its five seconds included, is in `research.md`, to take from or drop.

## What is known

- **Tracking a guest is not enough for them to play.** The host resolves enemies, hits, doors, triggers and scripts for everyone. So a guest alone in a map needs the host to run that map, or needs a rule about authority that the engine does not have.
- **The host never draws a map it is not in.** It needs that map's collision, navigation, entities and scripts, and none of its textures or lighting. The kept map of `research.md` is the reverse: all loaded data, most of its work in the lighting, and nothing running.
- **A level can already run undrawn.** A headless run loads one and ticks it with no GPU (`docs/agent-runs.md`), though with no second level beside it.
- **Replication assumes one level.** Nothing filters it by relevance, and an armed ghost link has to survive any filter added later (`networking.md`, *Ghosts constrain future relevance*).
- **Map memory says that no time passes in a map nobody is in** (`entity_model.md` §7f). A map with one player in it runs.

## Open questions

- Who runs a map that only a guest is in? Recommended: the host, as it does everything else. — owner — **blocks build**
- What does a second running map cost the host each tick? Measure it before any design: two levels ticked in one process with nothing drawn, on the horde and stress pairs, on the Mac and the PC. — **blocks build**
- How many maps may run at once, and what happens when one more would not fit? — owner — **blocks build**
- What do scripts see? Each level has its own script VM, while slots, the mod's reactions and player queries are shared. `players()` may have to mean those in this map. — owner — **blocks build**
- What happens to the rules that move everyone: the party crossing by the home end, everyone-or-no-one for turning back, `loadLevel`, `restartLevel`, resets and checkpoints? — owner — **blocks build**
- Is a loaded map that does not run still worth keeping? If the map left goes on running while a player is in it, only the last player out would gain. — owner — **blocks build**
