# Research — E26--map-cli-existing-projects

Read and run at c561de2f, debug build of `postretro-cli`, on maps made for the purpose. Nothing here was opened in TrenchBroom.

## Reproductions

| Report item | Run | Result | Cause |
|---|---|---|---|
| 1 Values lost | Two unlabelled groups named `prefab:gate@kit` with their own door and destination names, beside a labelled prefab; `update-prefabs --overwrite` | Both take the prefab's names. The note gives the prefab's value, never the lost one | `own_values` returns unless both labels are equal, though `Pairs::pair_entities` paired the entities by place or keys. `Keeps::Protected` also needs the instance to protect the key |
| 2 No adoption | `extract --name gate`, `place gate` | Both refuse: a map holds instances, no file | `refuse_name` over `Holders`. Its reason is the pivot: a new prefab with another would shift them all |
| 3 Bulk edits | `set class:light --all` | Lights in instances change, one warning each instance | No negation in `Term`. `find 'members:prefab:*'` lists exactly those lights |
| 4 Fractions | `rotate` and `place` at 90, yaw 87.3 | `-0 177 0`; waypoints gain `angle "90"` | `edit::facing::turned` ports TrenchBroom's `EntityRotation.cpp` |
| 4, later | Prefab changed after that `place` | Yaw 87.3: edited, left alone. Yaw 87: outdated, rebuilt | The digest turns back 177 to 87. `done/E26--map-cli-authoring/plan.md` lists it as a known limit |
| 5 Float noise | `face set rotation=90` | `4.371139006309477e-08`, `-0.999999999999999`; back at 0 the axes are clean | `set_rotation` takes the difference in `f32` radians, as TrenchBroom does |
| 6 Wrong note | `update-prefabs --overwrite` on a Valve map | The Standard-map note at yaw 87.3, none at 87 | `Source::as_rebuilt` fails on the facing; `Told::notes` words every failure as alignment. Same text in `extract/says.rs` |
| 7 Conflict | Two branches each add a light and group it, at the file's end | Git conflicts inside the group and inside the light, interleaving keys of the two | Both write at one place |
| 7 Silent | One branch groups a light mid-file, the other adds at the end | Git merges cleanly; two groups hold `_tb_id 3`; `check` reports `shared-id` | `GroupIds::next` is highest plus one, as TrenchBroom's |
| 8 Warning | Revert the file, read twice | Warns each time | By decision, `done/E26--map-cli-entity-edits` |

Classes declaring no facing key: `light`, `light_dynamic`, `ai_attack_pool`, `kinematic_waypoint`, `map_note`, `fog_lamp`, `fog_tube`. A light with none is already left alone.

## The paving workflow

Works today. A 25-line script read a region of 1000 by 400 with `measure --json`, wrote a recipe of 59 slabs in running bond with cut edge pieces, and `apply` wrote it in under 0.1 s. The recipe's first line on a second run was `remove group:paving`; the run reported the map unchanged. `docs/map-agent-guide.md` says a recipe has no loops, "write those in whatever makes the recipe", and shows no such script.

Not covered: an author's edit inside the group goes at the next run, with no refusal.

## Rivals

**Leaving instances out**

```sh
set maps/a.map class:light 'not:members:prefab:*' --all …   # chosen: one general term
set maps/a.map class:light 'not in:prefab' --all …          # the report's: a space in a term, and in: names a region
set maps/a.map class:light --outside-prefabs --all …        # one case, on every verb that selects
```

**Making the first file**

```sh
extract maps/a.map 'group#12' --adopt                       # chosen
extract maps/a.map 'group#12' --name gate --pivot 32,8,0    # allowed at last, but a wrong pivot shifts every instance
adopt gate maps/                                            # one verb for all: picks the model instance itself
```

**Adopting the rest.** `--adopt` could rewrite every map in one run. It does not: `extract` tests two files before writing either, and `update-prefabs` already plans many maps, reports each instance and leaves the doubtful alone.

**Ending the warning.** A flag on a read (`find --accept`) hides a change of state in a read. Dropping the record once git has the file committed ties the tool to git and would hide a bad commit.

**Branches.** Ids that differ, as a hash of the map and the run, cure the silent merge alone. Git still conflicts at the file's end; `group#12` becomes `group#48213`; and TrenchBroom's own groups still count from the highest. A verb that repairs a shared id after the merge cannot know whose members are whose.

**What merge works on.** Loose objects throughout is simpler, and wrong for instances: `place` gives each a link of its own, so no linked-copy test catches a brush left behind, and two branches that update to different versions conflict on every group name. Replaying `diff` as operations on the edit path would inherit the lock and link tests, but has the same fault, and an operation has no place for "taken from the other side".
