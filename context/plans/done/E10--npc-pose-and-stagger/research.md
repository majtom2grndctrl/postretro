# Research — E10--npc-pose-and-stagger

Source read at ead7ca2c0.

## Lineage

- `drafts/E10--enemy-stagger` (deleted; last text in git before `242cbfa6b`) put stagger in the engine: a `stagger` block with a damage threshold and a cooldown, an accumulator on the brain, and an engine-written `@state.staggered` pulse. `done/E10--enemy-stances-and-telegraphs` replaced the accumulator with `damageInActivity`. This brief supersedes the rest: the engine sets no threshold and writes no flag. Its commitment window lives on as an authored activity with its own exit.
- References to it in `plans/done/` are history and stay. The one live reference, in `coop--predicted-combat-feedback`, now names this brief.
- `done/E10--npc-weapon-mounts/research.md` §Handed to the pose brief gave this brief pose ownership, the final aiming rule, contact strikes under a reaction, revival and lasting script poses.

## Owner rulings

2026-11-23, in the weapon-mounts rounds:
- The brain owns a living enemy's drawn state. A foreign switch is the whole of today's flinch. Death ends the ownership; revival drops a running flinch.
- An entry onto an activity that draws nothing does not end a flinch.
- Any failed own switch is not aiming. A mesh with no animation block fires from the eye.
- The rounds disagreed on the redraw tick. Round 4 let a shot fire on it; the final combined review said a redraw tick is not aiming. This brief takes the later ruling, so every redraw follows one rule.

2026-12-24, in this session:
- The engine owns no poise. Poise is demo content for the knockdown.
- A knockdown differs from `down` in that hits keep draining health.
- Bosses and champions are content. The engine exposes vocabulary for them.
- The interrupting rules belong to the activity. Marker statuses trigger it, and `enterActivity` and `inActivity` stay out.
- The field is `staggered`. The owner weighed `disabled` for it, and for `down`. `disabled: true` on an activity reads as an activity switched off, and UI widgets already use the word that way. `down` is shared with players and the revive flow, and names a body whose brain has stopped, which is what sets it apart from `staggered`.

2026-12-24, at detail review. The owner asked for a zoom-out on what PostRetro is, and for the answers it gave to be applied:
- Rows during a flinch. Closing all of an activity's own rows was the first answer, as a release does. It breaks the rule that no animation latches an authored row, and it shuts an enemy's retreat exactly while it is under fire. Only rows into attacks wait.
- Script switches on a staggered enemy. Leaving the endless get-up to the author was the first answer. A hurt clip on each hit is an obvious policy to pair with poise, and an agent working without eyes would not see the failure. Its result is broken rather than a matter of taste, so the engine rules it out.
- Facing uses the field that ships, with a default, instead of a separate rule.
- A posed closet enemy keeps its gate open and is held by the marker. Exempting closed gates from the flinch rule would bring back the frozen last frame there.
- A marker that outlives `down` stays, as every status does.

2026-12-24, before promotion:
- The recipe goes on `movement-feel`, not `combat-demo`. `combat-demo` is outdated, and it is the menu's background level because it is small. `movement-feel` has a messy fight and room to run around.
- Load warns about a staggered activity with no way out. The check joins the unreachable-activity lint, which is structural too. It misses a row whose guard never passes. It catches the likeliest slip in the recipe, which keeps its exits off `"*"`: a forgotten exit row on the knockdown.

## What the source says today

- `clip_clock::stagger` returns early unless an activity on the path has `stagger_to`, which lowering sets on releases and recovers alone. Elsewhere a foreign switch only sets `Interruption::Foreign`, and nothing redraws until the brain's next own draw.
- The flinch cap is `DEFAULT_RECOVERY_MS`, 600, in game time from the first switch.
- `apply` advances a burst whatever activity the enemy is in. Only `outcome.flinched`, a quiescent enemy or an invalidated one cancels it. So a plain entry leaves it firing.
- Compute retains a target only while `engages_active` holds. Otherwise each decide re-notices through awareness meters, which need sight. A flat knockdown at the root would lose a target behind cover.
- `heading::resolve` faces the target when an enemy holds and retains one (`committed_aim`). Keeping the target alone would make a seated enemy turn.
- A closed aggro gate forces the graph to `initial` on each run.
- Animation state replicates by name. Clients evaluate no graph.
- Shipped content calls `playAnim` only on killed enemies, and `setAnimationState` only on meshes without a brain. No shipped script depends on the old behavior.
- A status applied inside a fixed tick is readable at once, so later pellets see it. One applier counts once a tick. A target at zero health takes none, a settled death clears all, and a save records none. An enemy in `down` has not settled, so it keeps them.
- A `"*"` row into the current activity is skipped, and an entered activity's own rows start on the next evaluation.
- Per-entity state is written by impact policies and reactions. The graph reads it and cannot clear it. An unset name reads 0.
- The brute clip library has `falling`, `death` and `hit_reaction`. It now also has `knocked_back`, `sit_dazed`, `get_up` and `reveal_hold`. The dev scripts still need to declare states for those four clips.

## Earlier patterns this replaces

- The state flag: a policy sets `state("staggered")` to 1 and a `"*"` row reads it (`docs/scripting-reference.md`). It still works. Nothing clears a `setState` flag when the activity ends, so the row fires again until another hit resets it. A marker status expires by itself. The recipe's marker replaces it as the documented way.
- The overlay: `done/E16--impact-policy-substrate` and `done/E16--impact-death-lifecycle` kept a modder's stagger in per-entity state and drew it with `playAnim("falter")`. The clip now ends as a flinch while the flag may still read staggered. An activity and one marker give one answer.
- `scripting.md` §10.3 says `setAnimationState` never decides transitions. That stays true. On a living enemy the brain now wins over it.

## Surface rivals

**A. Name an activity (the first draft).** It departs from `scripting.md` §11, where a policy writes a field, a guard reads it, "and neither names the other".

```ts
{ when: broken, do: [target.enterActivity("knockdown")] }
```

One place to write it. A reader of the policy sees what happens. It mirrors `setLifeState` and `inLifeState`. The policy must know the enemy's activity names, and a class without that name warns.

**B. Send a signal; the graph answers.**

```ts
{ when: broken, do: [target.signal("poiseBroken")] }
// in the enemy's graph
transitions: { "*": [{ to: "knockdown", on: "poiseBroken" }] }
```

The enemy decides its own answer, so one shared policy suits a grunt that falls and a boss that only staggers. An enemy can ignore it, or answer from some activities and not others. The price is a second name to keep in step, a new row field, and a silent nothing when no row listens. It also needs its own rules for rows on decide ticks and for interrupting a burst, since a row does not cancel one today.

A can grow into B later: a signal is a new effect beside the request.

**C. Declare stagger kinds.**

```ts
behavior: { reactions: { knockdown: { animations: [...], durationMs: 2000, interrupts: true } } }
```

A list of points on an axis the graph already spans. It repeats timing, motion and exits that activities own.

**D. A life state.** `setLifeState("knocked")`. A life state's body is living, `down` or `corpse`; `down` stops the brain, and a living one changes nothing about what the enemy does. The owner chose an activity.

**E. The activity carries the rule; any route may enter it (chosen).**

```ts
const broken = defineStatus({ damage: 0, tickMs: 100, durationMs: 2000 }); // ships today
// a hit:          target.applyStatus(broken)
// a level script: npcs({ tag: "boss" }).applyStatus(broken)
// the graph:
knockdown: { staggered: true, layers: { /* fall, sit, rise */ } },
"*": [{ to: "knockdown", when: hasStatus(broken) }],
```

Under A, a graph row into `knockdown` gets none of the interrupting, target keeping or facing that a request gets, so one activity behaves two ways. Here it behaves one way, and the trigger is vocabulary that ships. `target.hasStatus(broken)` also gates poise. Costs: a row waits for a decide tick, up to about 67 ms; a row cannot restart the activity it is in; the marker is a second name to keep in step; and saves carry no statuses, so a trigger applied just before a save is lost. A request can be added later without a break.

**F. Separate fields** for cutting attacks, keeping the target and holding the facing. Every listed use wants all three, and `facing` already overrides the one a boss roar changes. One field is easier to get right, and separate ones can be added later. The cost is the name: a roar must call itself staggered.

## Use cases the vocabulary must cover

| Case | How a mod writes it |
|---|---|
| Poise that breaks | the recipe |
| Poise that refills over time | a marker status refreshed on each hit: if it has lapsed by the next hit, the policy restarts the total |
| Stagger after enough damage in one activity | `damageInActivity` or `breakOn`, as today |
| A boss that roars at half health | a policy on `healthAfter`, once, guarded by a state |
| A champion that cannot be staggered in one phase | leave the marker's row out of that phase: key it by activity instead of `"*"` |
| A knockdown that ends early under heavy fire | a `damageInActivity` row out of `knockdown` |
| A finisher on a fallen enemy | a policy row on `target.hasStatus(broken)` |
| Enemies held in a pose until a reveal | a marker with no duration, cleared by the script, with the aggro gate open; with it closed, the graph's `initial` |

## Ordering pins

NM pins come from `done/E10--npc-weapon-mounts`, adjusted to the redraw-tick ruling above.

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| NM-8 | A flinch on a tick a burst shot is due, or a clip moment is reached, with the near path blocked | clock begin: the foreign switch closes the moment and starts the flinch → proposal gated on no flinch → apply cancels the burst → weapon advance | nothing is tested or counted: the burst's owed shots are cancelled unspent, the moment fires nothing, `attacksHeldInActivity` is unchanged |
| NM-12 | A script reaction's clip plays through while the NPC stays in one activity, with no own switch due | reaction drawn → its clip plays through in clip time at its drawn rate (a looping or unresolved one at the default recovery in game time from the first switch; a later reaction moves the end to its own, never past that cap) → apply redraws the tracked state → next fire tick | until the redraw, the enemy is not aiming; from the tick after the redraw, a due shot fires from the muzzle posed on the tracked state. Every brain redraws, firing or not |
| NM-18 | A non-looping reaction whose clip, at its drawn rate, outlasts the default recovery, on a living enemy with no flinch route | foreign switch seen at clock begin → interruption timed → the default recovery passes in game time before the clip ends → redraw | the brain redraws at the default recovery, cutting the reaction short as an impact flinch's is; a due shot before then launches nothing, and the next fires from the muzzle |
| NM-19 | An enemy with no flinch route, on a one-shot clip whose activity leaves on `animationDone`, given a one-shot reaction mid-clip and no own switch after | reaction drawn → reaction plays through in clip time → reaction-end redraw restarts clip time → clip plays through | `animationDone` reads true one clip length after the redraw, not one clip length after the state's start; the existing test `the_enemys_own_switch_back_onto_its_clip_restarts_clip_time` changes with this contract |
| NM-20 | A reaction lands on a dormant enemy between its 2 Hz runs | foreign switch → skipped ticks, no clock begin → dormant run: the clock begins, then sees the switch and starts the interruption → later runs → the end is reached → redraw | the interruption times from the run that first sees the switch; the redraw lands on the first run at or past its end, so a dormant enemy may hold the reaction's last frame up to one dormant interval longer; an enemy that moves up to every-tick runs meanwhile redraws on the first tick past the end |
| NM-21 | A save taken while an interruption runs on a living enemy with no flinch route, then restored | foreign switch → interruption timing → save → restore → clock begin advances the interruption → its end → redraw | the interruption survives the restore with the clip clock's other simulation state: for a reaction drawn at its authored rate, the redraw lands on the tick an unsaved run's does, and no shot launches before it |
| NM-22 | A downed enemy killed while a flinch ran, revived by a deferred health recovery | death: AI skips the brain → recovery: rest switch through `resume_recovered_brain_presentation` → first AI run | the flinch running at death is dropped, the rest switch counts as the brain's own, graph state carries over, and the first run draws the tracked state and fires once its gates pass |
| NM-23 | An activity entry onto an activity that draws no animation while a reaction is drawn | entry (clears the tracked state) → flinch keeps running → its end → default state drawn | ineligible until the flinch ends, unlike other entries; then the mesh draws its default state and shots fire from the eye as a missing muzzle |
| NM-24 | A foreign switch back onto the state the clock tracks: a script setAnimationState naming the tracked state while a reaction is drawn, or a reaction switched off and back between two AI ticks | foreign switch seen at clock begin, the mesh drawing the tracked state from its clip's start while the clock keeps its time → fire ticks → the flinch's end → the brain's redraw | a flinch like any foreign switch: no shot launches until its end, though the mesh draws the tracked state's name; from the tick after the redraw, the clock's clip time and the drawn clip's agree, and the next shot's muzzle sits on the drawn gun |
| NM-27 | A failed own switch's record, then: the brain's next own switch onto the state the mesh kept, an entry into an activity drawing no animation, or a save and restore | own switch fails (mesh keeps A, clock tracks B, record set) → re-entry drawing A (switch finds A drawn) / entry with no animation / save → restore → fire ticks | the record clears on the brain's next own switch that succeeds or finds the mesh already drawing its state, which then draws that state from its clip's start so the clock and the drawn clip agree, as NM-24; it clears on an entry into an activity drawing no animation, which then fires from the eye as a missing muzzle; it survives a save and restore, so a restored enemy fires on the tick an unsaved run does |
| ES-1 | A contact attack comes due, or its clip moment passes, during a flinch in an activity with no route | foreign switch at clock begin → proposal gated → flinch ends → redraw | no strike during the flinch and none late. An attack with no clip moment proposes again once the flinch has ended |
| ES-2 | An attack is due on the tick a flinch ends, in an activity with no route | end due → proposal still gated → apply redraws → next tick | nothing fires on the redraw tick; the next tick fires. With a route, the end is an entry, and an entry tick may fire |
| ES-3 | An enemy mid-attack enters a staggered activity | row passes → path seated → old attack cancelled → apply | the burst's owed shots are never fired or spent, including one due that tick; an unreached moment never strikes; no whiff cooldown starts; the turn is free that tick. Cooldowns already running go on. A weapon switch already lowering finishes on its own timer; an airborne enemy lands first and then draws the activity |
| ES-4 | The target leaves sight for longer than the awareness drain while the enemy is staggered; or dies or disconnects | entry → sight lost → decides → exit | the target is kept through lost sight, and `hasTarget` stays true. A target that is gone is lost as in any engaging activity |
| ES-5 | Several pellets of one shot hit; the first breaks poise | pellet 1: state 0, marker live → pellet 2: `hasStatus` reads true | the later pellets change neither poise nor the activity, and all their damage lands |
| ES-6 | A marker is applied or refreshed while the enemy is in the activity its `"*"` row names | marker live → `"*"` row skipped as the current activity → own and nested rows | no restart. The authored rows decide: in the example, `rise` returns to `fall` |
| ES-7 | One hit runs `playAnim` and applies the marker, in either order | foreign switch and marker → clock begin sees the switch → flinch starts → next decide enters | the enemy may flinch until its next decide; the entry then clears the flinch and draws the activity from its start |
| ES-8 | A marker, then death or a body life state before the next decide | marker → AI skips the enemy → revive | a target at zero health takes no new marker, and a settled death clears a live one. An enemy that comes back before its death settles, from `down` or by a heal on the killing hit, keeps its marker and is knocked down if it is still live. Statuses work so today, and a recipe that wants otherwise clears its marker |
| ES-9 | A marker is live, and another `"*"` row is true, such as a lost-target exit | in `knockdown`: marker row skipped as current → the other row wins → in `idle`: marker row wins → again | the enemy flips on every decide until the marker expires. Author error, allowed; the recipe avoids it by keying the other exits by activity, as `stance-surface.ts` does. The dev enemies that use the `"*"` form need the same change before they take the recipe |
| ES-10 | A flinch on an enemy in motion, in an activity with no flinch route | foreign switch → steering stops → the stride or travel variant changes under the flinch → flinch ends → redraw | the change draws nothing and does not end the flinch or make the enemy aiming. The redraw draws the state for the stride the enemy has then |
| ES-11 | An earlier enemy's contact hit runs a reaction on this enemy after it has decided to strike or while its burst is due, in the same tick | decision made: strike or shot due → the other enemy's hit → foreign switch → this enemy's turn to act | the flinch holds from that moment: the strike does not land and starts no cooldown, a clip moment is spent, and the burst cancels with the due shot unspent. On an activity's entry tick the entry draws over the reaction, as today |
| ES-12 | An enemy comes back by a delayed heal, an immediate heal or a life-state change, with a death clip or another switch made while it was dead | dead: switches made, AI skips the enemy → revive → first run: redraw → next tick | the old flinch is dropped, and no switch made while it was dead starts one. The first run redraws and fires nothing; the next tick may fire. This reading also governs the redraw tick in NM-21, NM-22 and NM-23 |
| ES-13 | One hit flinches and launches an enemy | flinch starts → the airborne clip comes due under it → the flinch ends in the air, or the enemy lands first | the airborne clip does not end the flinch. A flinch that ends in the air redraws the airborne clip, and landing draws the activity's own state; one that outlasts the flight redraws the activity's state. Nothing fires until the tick after the last of these redraws |
| ES-14 | A new reaction lands on the tick a running flinch reaches its end, before the AI runs or from another enemy's strike in the same tick | time advances: end due → foreign switch seen → redraw, or a later end | at its 600 ms limit the running flinch still ends: the redraw lands over the new reaction, which starts no flinch. At its clip's end, before the limit, the new reaction moves the end to its own. A switch after the redraw starts a new flinch with its own 600 ms |
| ES-15 | A flinch on an enemy whose aggro gate is closed, and one running when its gate closes or opens | foreign switch → no row runs while the gate is closed → end due between decides → redraw | the flinch ends on its own time whatever the gate does, and on any tick the enemy runs, not only a decide. A gate closing that moves the enemy to its initial activity ends the flinch as any entry does |
| ES-16 | A marker applied to a dormant enemy | marker live → no decide for up to 2 s → the marker expires before that decide, or before the one after | the graph reads only what is live on a decide. A marker that ends first does nothing, and one that ends soon after entry may skip the example's later stages. A marker with no duration always lands. An enemy that becomes perceived returns to the normal decide rate at once |
| ES-17 | One hit applies the marker and launches the enemy | marker and launch → entry within a decide draws the activity → the airborne clip takes over after its usual delay → landing | the enemy is staggered from the entry, in the air too. The marker and the stages run on in flight, and landing draws the stage the graph is in then, from its start. It refines ES-3, whose landing clause is for an enemy already showing the airborne clip |
| ES-18 | An enemy holding a turn whose token has a refresh enters a staggered activity | turn released before this tick's grants → refresh counted → another enemy asks | the holder's turn ends that tick, including one kept only by its cooldown. The token frees for others when its refresh ends, that same tick when it has none |
| ES-19 | The aggro gate closes during a knockdown, then opens while the marker is live | gate closes: target dropped, graph to its initial activity → gate opens → next decide reads the marker | the enemy leaves the activity at once and, if the marker is still live when the gate opens, is knocked down afresh from its first stage |
| ES-20 | A flinch lands on a decide tick whose row into an attack is true, or runs across later decides | clock begin: flinch starts → rows read in order, a row into an attack skipped as one on cooldown is → a later true row may win → flinch ends, redraw → next decide | the attack is entered no earlier than the first decide after the redraw. A row at any level is a row into an attack when the enemy could attack from where it leads, by an attack of the entered activity or of one around it, whatever a selector reads then; when it leads into a stance's hold or release; or when it enters a mark the enemy is not already under, as a hand-written windup's does. Any other true row enters at once and ends the flinch, one that leaves an attacking activity included. A release or recover keeps its own rows closed, as today |
| ES-21 | A script names the state the enemy already draws, with or without a reaction showing | the request changes nothing on the mesh → clock begin sees no switch | no flinch starts, and a running one keeps its end. NM-24 is another case: there the mesh draws a reaction, and the request switches it |
| ES-22 | A script switch aimed at a staggered enemy: on the tick a marker lands, during the activity, on the killing hit, and with a life-state change in one policy | switch before the entry → entry → switches during → zero health or a body life state → switch | before the entry it is a flinch, which the entry ends (NM-23 where the activity draws nothing). During the activity it is ignored: no draw, no flinch, no change to clip time. At zero health, in a body life state or with a despawn queued, the brain has stopped and owns nothing, so it draws. In a policy that does both at positive health, the life-state change or the despawn must come first |
| ES-23 | A staggered activity nested in an activity that offers an attack, or is marked for one | entry: attack cancelled, turn released → outer activity still offers the attack or names the mark → later ticks | the outer attack neither fires nor requests a turn, and the outer mark holds none, until the enemy leaves the staggered activity. Its first request after that waits in line as any new one |
| ES-24 | A flinch lands between decides on an enemy in a stance's rest that has asked for a turn, or was granted one it has not used | request standing → flinch starts → this tick's grants → next decide: the row waits | the request ends on the tick the flinch is seen, and no turn is granted to it. A turn granted before the flinch ends unused by the next decide and owes its refresh, as an interrupted attack does. An enemy whose request was withdrawn keeps its place in line and asks again after the redraw |
| ES-25 | One policy on the killing hit heals the enemy and plays a reaction, in either order | reaction → heal: the switch was made at zero health; heal → reaction: it was made on a living enemy → first run | made before the heal, it is dropped and the first run redraws, as in ES-12. Made after it, it is a flinch like any other: it stays drawn to its own end, and the redraw comes then. On a staggered enemy the later one is ignored, as in ES-22 |
| ES-26 | A flinch outlasts a stance's drawn hold time, or a row's time in activity | flinch starts → activity time runs on; the hold keeps its turn → flinch ends, redraw → next decide | activity time counts the flinch, as it counts everything else, and only clip time restarts. A hold whose time has passed releases on the first decide after the redraw, so its pose may show for only one decide interval. A longer tell after a hurt clip is the author's: break the stance instead |
| ES-27 | A non-looping reaction whose clip is one frame long, or shorter than a tick | flinch starts → its end is already due, or due next tick → redraw | still a flinch: the burst cancels, and nothing fires through the redraw tick. The pose may never be seen. A held pose needs a looping state, which ends at 600 ms |
| ES-28 | An enemy enters a staggered activity that authors no `facing` while moving sideways, or in a knockback flight during which it was turning to its target | entry → heading reads the velocity or the launch's yaw → steering stops, or landing | travel facing as it ships: a moving enemy may turn toward its travel for the entry tick only, and one in flight turns to the yaw it had when the launch began. Both then hold. It never turns toward the target |

## Not verified

- Nothing was built or run for this draft.

## Validation history

`/validate-plan` returned Reshape on the request half (2026-12-24), and found the flinch and pose half sound. The first draft tied the interrupting rules to a new `enterActivity` call and missed marker statuses. The owner took the reviewer's alternative, rival E.

A second `/validate-plan` returned Direction sound (2026-12-24). It found that the example looped for an enemy with no target (ES-9). It asked for rival F, and for a reason the flinch is not tunable. All three are written in. An engine rule that ends the `"*"` walk at a true row into the current activity was weighed for the loop: it changes a general graph rule, and the enemy would still pop from sitting to idle.

The first detail review (2026-12-24) found three Blockers: an attack offered around a staggered activity, a flinch cut short by a row into an attack, and a marker that outlives `down`. All are settled in Decisions, Acceptance and the pins.

The second (2026-12-24) found no Blocker, which is the review's stop rule. It corrected one fact: a placed enemy may start with its aggro gate closed.
