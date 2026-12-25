# E10--npc-pose-and-stagger

Brief · resumable · Epic 10 · reads: `context/lib/scripting.md` §1 §10.3 §11 §12, `context/lib/entity_model.md` §5 §7c, `context/lib/networking.md` §Current contract · read at ead7ca2c0

**Supersedes** the deleted `drafts/E10--enemy-stagger` and takes the pose work `done/E10--npc-weapon-mounts` handed on.

**Sequence:** needs no other brief. `E16--melee` (ready) builds swing windows in the same AI files. Whichever lands second adds the window rows marked **[melee]**.

## Problem

Owner-requested capability. A mod cannot author how a living enemy reacts to a hit beyond one short flinch. A script can switch an enemy's drawn animation, but its behavior graph never learns of it: the graph goes on from wherever it was, the gun falls silent, and the reaction can freeze on its last frame. A hit or a level script can already move a living enemy to another activity, through a marker status its graph reads. But the enemy keeps firing the burst it was in. Depending on where the activity sits in its graph, it also turns on the floor to face its target, or gives up a target it can no longer see. When this is done, a hit or a level script can put a living enemy into an activity its author wrote, such as a knockdown: it stops attacking, keeps taking damage, and gets up when its own graph says so. On any other living enemy, a script animation becomes a short flinch that always ends. Mods build poise, boss phases and champion rules from these pieces.

## Decisions

Placement: the engine owns who draws a living enemy, and what being staggered means. The mod owns when a reaction happens, what it looks like and how long it lasts (`scripting.md` §1). Everything runs on the host. Clients draw the replicated animation state, and no wire record changes.

**The pose has one owner**

- **The brain owns a living enemy's drawn state** (owner, 2026-11-23). Gameplay now reads the pose to place shots, so the pose needs one owner. A mesh without a brain keeps today's contract: the state a script sets stays drawn.
- **A switch the brain did not make is a flinch** (owner, 2026-11-23). `playAnim` and `setAnimationState` on a living enemy both count; naming the state already drawn does nothing, as today. A flinch is today's impact flinch (`entity_model.md` §7c, Release exit), widened from activities that route it to every activity but a staggered one: the enemy stands still, starts no attack, and a burst in flight cancels unspent.
- **During a flinch, a row into an attack waits; every other row still leaves at once.** An attack's telegraph counts as the attack, and a release or recover still takes its flinch route instead of its own rows. Rows into attacks already carry engine gates, and no animation may latch any other authored row (`entity_model.md` §7c), so an enemy under steady fire can still take its own way out.
- **A flinch always ends.** It ends when its clip has played through, or 600 ms of game time after its first switch, whichever is sooner. A flinch route is then taken as today; without one, the brain redraws its own state from the clip's start. Entering an activity that draws an animation ends it early. None of this is tunable: a softer reaction is the hit jolt, a longer one is an activity, and a script chooses whether to flinch an enemy at all.
- **Death ends the brain's ownership** (owner, 2026-11-23). A death clip stays drawn. An enemy that revives drops any flinch that was running.
- **The final aiming rule replaces the interim one** (`entity_model.md` §7c). An enemy is not aiming during a flinch, while a knockback's airborne clip shows, through the tick of any redraw, and after its own switch failed. The brain's own draw on entry, stride or travel variant is aiming. A mesh with no animation block, or an activity that draws none, has no pose and fires from the eye.
- **The same rule holds contact strikes** during a flinch.

**An activity can leave the enemy staggered**

- **A knockdown is an activity of a living enemy, not a life state** (owner, 2026-12-24). Hits on it keep draining health; that window of free hits is the point. `down` keeps its name and meaning: a body whose brain has stopped, for players and enemies alike.
- **An activity may declare `staggered: true`** (owner, 2026-12-24). The rules below belong to the activity, so they hold however it was entered: a hit, a level script, `breakOn` or a plain guard. It applies to everything nested inside, and defaults to false.
- **Entering it ends the attack in progress as a flinch does.** A burst cancels unspent, a release that had not struck counts as no whiff, turns are released, and an open swing window closes **[melee]**. `staggered` changes no other transition.
- **A staggered enemy never attacks.** Load rejects an attack, a stance or an attack mark anywhere within the activity; lifting that later breaks no mod. An attack or a mark on an activity around it does nothing until the enemy leaves.
- **Load warns about a staggered activity with no way out** (owner, 2026-12-24). An enemy stuck there cannot fight back until it dies, and an author who works without eyes would not see it. It is a warning because an enemy that never gets up is a valid design, and it judges only whether a row leads out, never whether its guard can pass.
- **It keeps its target.** A resting activity drops its target today, so ducking behind cover would end a knockdown early. Target death still works as it does in an engaging activity.
- **Its `facing` defaults to `"travel"`,** which holds the heading of a body that stands still. A `facing` authored on it or inside it wins, so a boss can roar at the player; one authored around it does not.
- **A script switch does nothing to a staggered enemy.** A flinch there would stand a seated body up and restart its get-up, so a hurt clip on every hit could hold it down for good.
- **Rows the author writes still outrank a stagger.** The engine holds no one in an activity against its own graph (`entity_model.md` §7c).
- **Marker statuses are the trigger; this brief adds none** (owner, 2026-12-24). A hit or a level script applies one and the graph's row reads it, so the policy never names an activity (`scripting.md` §11, per-entity state seam). The row keeps the graph's timing: it lands on the enemy's next decide (`entity_model.md` §7c, Tick tiers).
- **A lasting script pose becomes an activity.** The new flinch rule takes away a pose a script holds on a living enemy, and scripted reveals are first-class set pieces (`index.md` §1). A marker with no duration, cleared to release the enemy, gives it back. It needs the aggro gate open, because a closed gate runs no rows.
- **A save carries no statuses, and that is accepted here.** A knockdown restored from a save gets up early.

**What stays content**

- **Poise is a docs recipe, proven on a dev enemy** (owner, 2026-12-24). Whether it refills, resets or stops counting during a knockdown differs by game. The dev enemy is a champion copy of the cannon brute, on `movement-feel`: that map's running fight and open floor test the knockdown as play does.
- **Non-goals.**
  - Boss and champion features, an engine poise meter, bonus damage during a knockdown (owner, 2026-12-24). Mods build them from this vocabulary.
  - A call that names an activity to enter, or a read of the current one (owner, 2026-12-24). Add them if play shows the decide delay or the save gap matters.
  - A subtle flinch that never interrupts. `coop--predicted-combat-feedback` owns it as the hit jolt.
  - A collision body that shrinks with the pose. Hit zones already follow the drawn pose.
  - Clients predicting a reaction. It arrives with replicated animation state, as today.

### Scripting surface

```ts
const POISE_LIMIT = 60;
// A marker: no damage, and its duration is the window for free hits.
// Longer than the fall clip. Registered in `defineMod`'s `statuses`.
export const broken = defineStatus({ damage: 0, tickMs: 100, durationMs: 2000 });

// In the enemy's `behavior`:
const activities: BehaviorActivities = {
  // idle, engage, ...
  knockdown: {
    staggered: true,
    layers: {
      stages: {
        initial: "fall",
        activities: {
          fall: { animation: "knocked_back", motion: "hold" },
          sit: { animation: "sit_dazed", motion: "hold" }, // loops
          rise: { animation: "get_up", motion: "hold" },
        },
        transitions: {
          fall: [{ to: "sit", when: brain.animationDone }],
          sit: [{ to: "rise", when: hasStatus(broken).not() }],
          rise: [{ to: "fall", when: hasStatus(broken) }], // broken again
        },
      },
    },
  },
};
const transitions = {
  "*": [{ to: "knockdown", when: hasStatus(broken) }],
  engage: [{ to: "idle", when: brain.hasTarget.not() }], // not under "*": see below
  knockdown: [{ to: "engage", when: hasStatus(broken).not().and(brain.animationDone) }],
};

export const poise = defineImpactEvent({ tag: "champion" }, (impact) => {
  const target = impact.target;
  const standing = target.healthAfter.gt(0).and(target.hasStatus(broken).not());
  const total = target.state("poise").plus(impact.amount);
  return [
    { when: standing.and(total.lt(POISE_LIMIT)), do: [target.setState("poise", total)] },
    {
      when: standing.and(total.ge(POISE_LIMIT)),
      do: [target.setState("poise", 0), target.applyStatus(broken)],
    },
  ];
});

// A level script pulls the same trigger:
const bringDown = defineReaction("boss.bringDown", npcs({ tag: "boss" }).applyStatus(broken));
```

Only `staggered` is new. A `"*"` row still runs during a knockdown, as it does during every activity. If another one is true while the marker is live, the two trade the enemy back and forth on every decide, so the recipe keys its other exits by activity.

The dev cannon brute uses `content/dev/models/clip_libraries/mixamo_brute/library.gltf`. Declare mesh animation states for `knocked_back`, `sit_dazed` and `get_up` with matching clip names. Set `sit_dazed` to loop. The fall lasts 0.8 s, the seated loop 1.2 s and the rise 1.1 s. Declare `reveal_hold` as a looping state for the closet reveal. The model loader resolves the clips and checks their pose transitions. A Blender preview shows the motion. In-engine proof remains open. Rebuild them with `tools/mutant_stagger.py` as described in `tools/README.md`.

### Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| staggered | an activity field, Boolean | `"staggered"`, omitted when false | `staggered?: boolean` | `staggered: boolean?` | n/a |

A descriptor field between script and engine.

## Acceptance

Pins are in `research.md` §Ordering pins.

### Automated

#### A flinch always ends
- [ ] An idle enemy given `playAnim` stands still, then returns to its own animation when the reaction's clip has played through. `playAnim("death")` on a killed enemy stays drawn. (NM-12)
- [ ] A chasing or strafing enemy given `playAnim` stops, keeps the reaction drawn while it slows, fires nothing, and then draws the clip for how it is moving. (ES-10)
- [ ] A reaction longer than 600 ms, or one that loops, is cut at 600 ms of game time from the first switch. A second, different reaction moves the end to its own, never past the first's limit. One shorter than a tick still cancels a burst. (NM-12, NM-18, ES-27)
- [ ] An enemy given two reactions in turn, one on every tick, still redraws its own state each time 600 ms of flinch has passed. (ES-14)
- [ ] `setAnimationState` naming a looping state ends the same way on an enemy, and stays drawn on a mesh without a brain.
- [ ] After the redraw, `animationDone` turns true one clip length later, not one clip length after the activity began. (NM-19)
- [ ] The end holds for a dormant enemy, on time for one whose aggro gate is closed, across a save and restore, and for a script that switches the enemy back to its own state mid-reaction. (NM-20, NM-21, NM-24, ES-15)
- [ ] A script naming the state already drawn changes nothing: the enemy does not pause, its burst goes on, and a running flinch ends no later. (ES-21)
- [ ] An enemy flinched and launched by one hit shows the reaction, then the airborne clip if it is still in the air, then its own state. It fires nothing until it has landed and redrawn. (ES-13)
- [ ] An enemy killed during a flinch and later revived, by whatever route, leaves the death pose on its first tick back, does not flinch on it, and fires no earlier than the tick after. (NM-22, ES-12)
- [ ] A policy that heals an enemy on the killing hit and then plays a reaction shows the reaction as a flinch. With the two effects the other way round, the enemy goes straight back to its own animation. (ES-25)
- [ ] A flinch over an activity that routes flinches takes its route as before (regression guard).
#### Attacks under a flinch
- [ ] A flinch mid-burst, with and without a flinch route, fires nothing more, spends nothing more and leaves `attacksHeldInActivity` unchanged. After it ends the next attack fires from the muzzle. (NM-8)
- [ ] A flinch on an enemy about to attack plays out first, whether a plain row, a `"*"` row, a stance's rest or its hold leads there, and whether it leads to the attack, to a hand-written windup marked for it, or to a sibling inside an activity that attacks through a selector. A true row to anything else, such as a retreat or a marker's knockdown, still leaves on the next decide. (ES-20, ES-26)
- [ ] An enemy waiting in line for a turn when a flinch starts, on a decide tick or between two, is granted none until the flinch ends, and another waiting enemy gets it. (ES-24)
- [ ] A contact attack that comes due during a flinch does not strike, and one whose moment passes during it does not strike late. The same holds when the reaction comes from another enemy's strike earlier in the same tick. (ES-1, ES-11)
- [ ] On the tick of a redraw nothing fires; on the next, a due shot fires from the muzzle. On an entry tick it fires that tick. (ES-2)
- [ ] An enemy whose own animation switch failed fires nothing until a switch succeeds, and logs only the existing warning. A mesh with no animation block fires from the eye. (NM-27)
- [ ] An enemy that enters an activity with no animation and no attack during a flinch stays in the flinch and fires nothing until it ends. Then the mesh draws its default state, and an attack entered after it that draws none either fires from the eye. Load refuses such an activity, so the test builds its graph by hand. (NM-23)
#### A staggered activity
- [ ] The Scripting surface example type-checks and runs in both languages: hits build up, the enemy falls, sits, rises and re-engages. Its health drops by the full damage of every hit in between, and those hits neither lengthen the knockdown nor add to the poise total while the marker lasts.
- [ ] The same activity entered by a hit's marker, a level script's marker, a stance's `breakOn` and a guard on the enemy's own health behaves the same way each time.
- [ ] Entering it during each of these fires, spends and strikes nothing further, frees its turns for others, and starts no whiff cooldown: a stance, a release before its moment, a release whose moment passed without a hit and whose exit has not been read, a burst, a leap, a weapon switch, a knockback flight. (ES-3, ES-18)
- [ ] The control, inside an engaging activity and at the shipped decide rate: the same activity without `staggered` lets the burst finish, and with it the burst stops.
- [ ] A hit that breaks poise and launches the enemy gives one knockdown: it attacks nothing in the air, and on landing draws the stage it has reached. (ES-17)
- [ ] Entering it during an open swing window closes the window; victims already struck stay struck. **[melee]**
- [ ] The target stepping behind cover for longer than the awareness drain leaves the knockdown running with the same target, in a graph whose `"*"` row leaves on losing it. Without `staggered`, that row takes the enemy out. (ES-4)
- [ ] Once at rest, the enemy's facing does not change while the player circles it, whether the activity sits at the top of the graph or inside an engaging one. It does change when the activity authors `facing: "target"`, and does not when only an activity around it does. (ES-28)
- [ ] While the marker is still live, a true `"*"` row, a row of an activity around it, or its own `damageInActivity` row takes a staggered enemy out on the next decide. (ES-9)
- [ ] Several pellets of one shot, the first of which breaks poise, cause one knockdown, and none of the later ones adds to the total. (ES-5)
- [ ] A marker applied while the enemy is already in the activity does not restart it. Broken again while rising, the example's enemy falls again. (ES-6)
- [ ] A marker and a `playAnim` from one hit, in either order, end up drawing the activity. (ES-7)
- [ ] A marker applied by the hit that takes the enemy to zero health does nothing, and a settled death clears one applied earlier. An enemy revived from `down`, or healed on the killing hit, is knocked down if its earlier marker is still live. (ES-8)
- [ ] `playAnim` on every hit and `setAnimationState` from a level script leave a knockdown as it was: the same clips draw, and it ends on the same tick as one without them. A death clip on the killing hit still draws, and so does a clip played after a queued despawn. (ES-22)
- [ ] An activity holding an attack, a stance or an attack mark at any depth under `staggered: true` fails load in both languages, naming the activity and the field.
- [ ] A staggered activity that no row leads out of loads with one warning that names it. Its own row, a row of an activity around it, and a `"*"` row beside either each count as a way out. A row back into it, or one between its own stages, does not.
- [ ] A staggered activity inside one that offers an attack, or is marked for one: the enemy attacks nothing and holds no turn until it leaves. (ES-23)
- [ ] The example's marker, applied by a level script to an enemy a player perceives that has no target, or to one whose target disconnects mid-knockdown, gives one knockdown from fall to rise, and then `idle`. (ES-9)
- [ ] The example's enemy, saved while seated and restored, gets up through its rise and re-engages. Until then it does not attack or turn.
- [ ] A marker with no duration puts a dormant enemy in its activity within 2 s, and holds any enemy there until a level script clears it, with and without a target. Behind a closed aggro gate it has no effect until the gate opens. A timed marker that ends before the enemy's next decide does nothing. (ES-16, ES-19)
- [ ] Diff gate: no wire record gains a field, and the wire version is unchanged.

### Manual
- [ ] The champion on `movement-feel` reads clearly in the middle of the fight: the break is obvious, a burst it was firing stops, the free hits land on the seated body, and it gets up without a pop. The stock brutes there behave as before.
- [ ] A connected client under the dev lag profile sees the same knockdown.
- [ ] On `closet-reveal`, a champion holds an authored pose, set by a marker, until the reveal clears it. The residents placed with aggro off still wake as before.
- [ ] The scripting reference says a script animation on a living enemy is a flinch, and does nothing to a staggered one. It says how to hold an enemy in a pose: a marker, with the aggro gate open, because an enemy whose gate is closed ignores the marker. It and the SDK's comments use "stagger" only for an activity that declares `staggered`, apart from engine-only field names.
- [ ] Someone holding only the SDK bundle can follow the recipe in `docs/`.

## Path

- **First slice:** `staggered` on a root activity entered mid-burst by a marker, using the dev brute clips. It tests the riskiest claim, that one entry can clear every attack system cleanly.
- **Then in order,** each a checkpoint: flinch ownership and the aiming rule; the rest of `staggered` in both languages; the champion, recipe and docs.
- **Flinch seams:** `clip_clock::begin_tick` detects the switch, and `stagger` returns early without a route. `Interruption` and `npc_launch::classify` carry the interim rule. `apply` also sees switches made after compute. `RowSelection` and `TurnGate` already gate rows into attacks.
- **Stagger seams:** `AiWeaponControllers::cancel_actor` ends a burst; `apply` calls it only for a flinch today. `whiffed_release` already exempts a flinched release. `engages_active` gates target keeping, and `attack_turn` marks already count there. `heading::resolve` turns any holding enemy that keeps a target, unless `authored_facing` answers first. `action_for_path` and `path_mark` read outer activities too. `impact_effects::play_animation` serves scripts and the engine's own revive draw; only the script's is ignored under a stagger.
- **Free the word:** engine code calls the flinch a stagger (`clip_clock::stagger`, `Stagger`, `stagger_to`). Rename it to flinch first, behavior-preserving, in its own commit, or two meanings share one name.
- **Shape chosen:** the activity carries the rule and any row may enter it. **Strongest rival:** a hit names the activity to enter, and the entry carries the rule (`research.md` §Surface rivals).
- **Split first:** `clip_clock.rs`, `apply.rs` and `graph_eval.rs` pass 800 lines, and `compute.rs` reaches it. Put new tests in their own files, not `ai_tests.rs`.
- **Stale text:** the `hit_reaction` comment in `limitator.ts`; in `docs/scripting-reference.md`, the paragraph on withheld shots, the `breakOn` and flinch passages, and the `state("staggered")` example, which a marker replaces and the SDK's comments repeat.
- **Dev champion:** copy `cannonBruteEntity` by spread, as `damage-triangle.ts` copies the reference enemy, with enough health to outlive its first knockdown (the stock brute has 100, against the example's limit of 60). Its `"*"` exits move to the activities they leave, and its tag `champion` turns the poise policy on. The stock brute stays as it is.
- **Dev reveal:** add a champion to `closet-reveal.map` with its aggro gate open. Its pose uses the looping `reveal_hold` clip in a second staggered activity, on a marker with no duration. Both residents there start with `enabled_on_spawn` off and show the aggro wake, so leave them. `closet-reveal.ts` and its Luau twin must stay byte-identical on the wire.

## Open questions

None.
