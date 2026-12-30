# Research — E26--map-cli-existing-projects

Read and run at c561de2f, debug build of `postretro-cli`, on maps made for the purpose. Nothing here was opened in TrenchBroom.

## Reproductions

| Report item | Run | Result | Cause |
|---|---|---|---|
| 1 Values lost | Two unlabelled groups named `prefab:gate@kit` with their own door and destination names, beside a labelled prefab; `update-prefabs --overwrite` | Both take the prefab's names. The report gives the lost value where the instance marks the key, and only the prefab's where it does not | `own_values` returns unless both labels are equal, though `Pairs::pair_entities` paired the entities by place or keys. `Keeps::Protected` also needs the instance to protect the key |
| 2 No adoption | `extract --name gate`, `place gate` | Both refuse: a map holds instances, no file | `refuse_name` over `Holders`. Its reason is the pivot: a new prefab with another would shift them all |
| 3 Bulk edits | `set class:light --all` | Lights in instances change, one warning each instance | No negation in `Term`. `find 'members:prefab:*'` lists exactly those lights |
| 4 Fractions | `rotate` and `place` at 90, yaw 87.3 | `-0 177 0`; waypoints gain `angle "90"` | `edit::facing::turned` ports TrenchBroom's `EntityRotation.cpp` |
| 4, later | Prefab changed after that `place` | Yaw 87.3: edited, left alone. Yaw 87: outdated, rebuilt | The digest turns back 177 to 87. `done/E26--map-cli-authoring/plan.md` lists it as a known limit |
| 5 Float noise | `face set rotation=90` | `4.371139006309477e-08`, `-0.999999999999999`; back at 0 the axes are clean | `set_rotation` takes the difference in `f32` radians, as TrenchBroom does |
| 6 Wrong note | `update-prefabs --overwrite` on a Valve map | The Standard-map note at yaw 87.3, none at 87 | `Source::as_rebuilt` fails on the facing; `Told::notes` words every failure as alignment. Same text in `extract/says.rs` |
| 7 Conflict | Two branches each add a light and group it, at the file's end | Git conflicts inside the group and inside the light, interleaving keys of the two | Both write at one place |
| 7 Silent | One branch groups a light mid-file, the other adds at the end | Git merges cleanly; two groups hold `_tb_id 3`; `check` reports `shared-id` | `GroupIds::next` is highest plus one, as TrenchBroom's |
| 7 Renumbered | `diff` of a map of four groups and the same map with their `_tb_id`s reversed | Eight changes: each group renamed, each light in another group | `pair_containers` joins free groups on `_tb_id` first, by the read surface's accepted design. Right for `diff`, since TrenchBroom keeps ids; wrong for a merge of generated maps |
| 7 Link ids | Two copies of a map, each given a recipe that opens `l = group --name sconce`, with different lights | One `_tb_linked_group_id` on both | `GroupIds::link` hashes the map's text and the line's words |
| 7 Loose brushes | Each side pushes one wall's top, by 32 and by 64; `diff` of each against the base | Each reads as the wall removed and a taller one added, so by object both would stay | A push changes the bounds a brush pairs by |
| 7 Loose brushes, moved | Two of three alike columns moved by 64 and 128 | Each reads as removed and added, clear of its old place | `diff` reads brushes as moved only when one step carries every one of a shape |
| 7 No driver | `.gitattributes` names a driver the clone has not configured | Plain text merge, exit 0, no message | Git's contract |
| 7 Both add a file | Two branches add one file of the same name | The index holds no stage 1, so no base. The tool reads an empty file as no map, exit 2 | Git's contract |
| 7 Merged twice | Two branches each merge the other and settle one conflict differently, then merge. The driver refuses by leaving `ours` | Exit 0, one side's value, no conflict. With `merge.<driver>.recursive binary` it conflicts | Git makes the base by running the driver on the older commits, and takes the file a refusal left |
| 7 Merged twice, undone | Two branches merge each other with no conflict; one then undoes a change and removes an added object; they merge again, with `merge.<driver>.recursive binary` | Exit 0, both undone edits gone, the driver never called. Right without the line, and with a second driver for inner merges that settles a conflict by the base's value; that one also ends the run above in a conflict | `binary` makes the oldest common version the base, so an undo equals it |
| 7 Class changed | An unlabelled `light` given the class `light_spot`, in place | One removed, one added | `diff`'s pairing by place includes the class |
| 7 Layers renumbered | A layer put before two others, ids shifted | Each old layer reads as renamed, the last as added | `diff` pairs a layer on its id alone |
| 7 Settled on the old value | Two branches merge each other and clash; one settles on the base's own value, the other on a new one; they merge again, with the second driver | Exit 0, the new value, no conflict | A base that holds its own value for a conflict looks like no change |
| 7 New texture | One branch adds a texture file and edits the map, the other edits the map; a driver that lists the textures | The new file is not there while the driver runs, in a merge and in a rebase. After a refusal it is | Git writes the merged files once every driver has run |
| 7 Texture not there | `move` of a brush with offsets, and of a room that holds a current instance, with the texture file away | Offsets all 0; the instance reads as edited once the file is back | An unknown size counts as 1, and a carry wraps by it |
| 7 No driver, `*.map -merge` | The line committed, a fresh clone with no setup, both sides edit one map, both add another, one adds a texture | Git stops, exit 1, `ours` in each map, the texture on disk, each version in the index. A map one side changed merges by itself. A rebase stops alike | Git never merges such a file as text |
| 7 The same, merged twice | Two branches merged each other, then one undoes a change | Git stops, and gives the oldest version as the base; `git merge-base --all` lists two. Where the undo restores the oldest file byte for byte, git takes the other side unasked | Git compares whole files first |
| 7 Line ends | `*.map -merge` with `core.autocrlf true`, git stops | CRLF in the file, LF in the index, nobody's edit between. `git hash-object` compares the two rightly | The line leaves git's line-end conversion on |
| 7 Which base | A rebase of several commits; a cherry-pick; branches that merged each other | In a rebase or cherry-pick the index holds the picked commit's parent. In a merge of such branches it holds a version older than each common one, where both changed the map. `git merge-base --all` lists the common ones | Git replays one commit at a time |
| 7 No file in a common version | One side added or renamed the map before the branches merged each other | One version that `git merge-base --all` lists has no file of that name | Git follows renames in the index alone |
| 7 Other stops | `git stash pop`, `git rebase --autostash`, `git merge --squash`, `git revert` | Each leaves the versions in the index and `ours` in the file. Only `revert` leaves a mark that names its commit; a squash names its commits in the squash message | Git's contract |
| 7 Past the line, as text | A branch without the line merges one that has it; `git rebase --apply`, `git am`, a merge of several branches at once | Exit 0, merged as text, two groups on one id | Git reads the line from the branch checked out, and these ways do not ask it |
| 7 Past the line, whole | `git merge -X ours`, `-X theirs`; `git commit -a` during a stop | Exit 0, one side's whole map | Git's contract for a file it does not merge as text |
| 7 A stopped map read | `find`, `check` and `changes` while git is stopped over the map | It reads as sound, and `changes` says "no changes since HEAD". Without the line git's marks made it unreadable | The file holds `ours` whole |
| 7 Texture renamed away | One branch renames a prefab's texture, the other moves an instance; git stops | `ours` reads as edited. With the old file put back it reads as current | The other side's removal is on disk too |
| 7 Staged too soon | `git add` during a stop, then `git checkout -m -- <map>` | The stop is back, with `ours` in the file. `git update-index --unresolve <map>` brings it back and leaves the file as edited | The index remembers what a `git add` settled |
| 7 Versions to files | `git checkout-index --temp --stage=all -- <map>` | Three files with git's own bytes, no redirect. A `>` in Windows PowerShell 5.1 writes UTF-16 (known, not run), which the tool refuses | The shell's encoding |
| 1 Value dropped | An instance's unprotected `light 777` over a prefab's 300, `update-prefabs --overwrite` | "edited; rebuilt", neither value named | The report gives no dropped value where nothing protects the key |
| 8 After a merge | `set` one key of a light, then add another key to it as a merge would | The next read says the write is missing or reverted | A record compares an entity by all its keys |
| 4 `extract` | An instance turned by 90 holds 177.3; `extract --overwrite` | 87 in the prefab file, 177 in the map | `edit::facing::turned` rounds there too |
| 8 Warning | Revert the file, read twice | Warns each time | By decision, `done/E26--map-cli-entity-edits` |

Classes declaring no facing key: `light`, `light_dynamic`, `ai_attack_pool`, `kinematic_waypoint`, `map_note`, `fog_lamp`, `fog_tube`. A light with none is already left alone.

An `unprotect` inside an instance the tool placed reads as edited today, and an update leaves it alone.

## Field evidence

From the game project, on 0.5.0. Its counts, not checked here.

- **Instances.** 682 in 15 maps, up to 242 in one, beside up to 3,300 brushes, named by its own scripts with a whole number a person raises by hand. All carry `_tb_transformation` and a link id. 442 hold entities, 1,191 in all, none with a `label`; 344 of those carry protected keys, in 77 instances.
- **Matching.** With each instance's motion undone, class and place matched every entity to one in the prefab's source. Class and order matched 1,182, so order is the weaker rule. Its maps are written by scripts, so places are exact; the tool allows half a unit.
- **Looks.** A worldspawn key picks a texture and light set for a whole map. In six maps, 54 prefabs hold one name and number with different textures. A prefab file holds one look, so the maps of another look stay as they are.
- **Merges.** Two in its history had both sides change one map, both from a generator. Agents that edit one map on two branches are expected, not yet seen there. New objects mid-file renumbered up to 347 of 356 unmoved groups. Of 1,158 and 650 conflict hunks, 63 and 172 held map content. In one, git left two pairs of groups on shared ids outside every conflict. One spotlight had its cone changed on one side and its `angles` on the other.

## The paving workflow

Works today. The game project's script and one written here both read a region with `measure --json`, write a recipe and `apply` it. `docs/map-agent-guide.md` says a recipe has no loops, "write those in whatever makes the recipe", and shows no such script.

| Form | A run with nothing resized |
|---|---|
| `remove group:paving`, then a new group | The group moves to the file's end, out of its layer, under the next free `_tb_id`. Unchanged only where it stood last already |
| `remove members:paving --all`, then `--into group:paving` | File byte for byte the same. Refuses, exit 1, while the group is empty or missing |

`clone --count` keeps a recipe short: 1,040 slabs took 27 lines and 0.5 s in a debug build. One `brush box` a slab grows faster than the slabs do: 0.3 s for 250, 0.8 s for 500, 2.0 s for 1,000. The game project's 2,081 lines took about 10 s.

What the trial had to find out, for the guide:

- `remove members:` refuses on a missing or empty group, so the script asks `find` first and leaves the line out.
- Slabs laid on the world grid, not from the space's corner, keep their place when it is resized.
- `find` with `not:members:<name>` lists what stands in the way without the slabs.
- An L-shaped region measures as its outer box. A region is resized by pushing the brush that `show` names. A locked one refuses the paving.

A new face takes the scale most of the map's faces of its texture hold, and `clone` carries the first slab's texture along. With a 128-pixel texture and slabs 52 units apart, a scale edit outside the group, or a row begun one slab lower, changed the texture of every old slab. With `face set members:paving scale=1 offset=0 --all` as the last line neither changed any, in Valve and in Standard. In Valve, `scale=1` alone cured neither.

A paving group that was ungrouped looks to the script like a first run: each slab then stands twice, exit 0, no warning.

An author's edit inside the group goes at the next run, and the report lists it, unmarked. The last recipe run on a copy tells: `diff` of map and copy finds nothing with the layout untouched, or in another spelling, and lists the edit after a slab is retextured or removed or a light added inside. `--dry-run` does not tell, since it lists an untouched slab as removed and added. Not tried on a map TrenchBroom itself has saved.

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

**Merging inside a named group.** A plain group both sides changed could conflict whole, as an edited instance does. It is simpler, and refuses two branches that each add a lamp to one room.

**Finding the entity.** Class and order, the report's first idea, needs no frame but fails where an instance lists its classes in another order. Class and place needs the instance's frame, which a rebuild has.

**Which instances take the lenient rule.** Every instance that lacks a mark would undo an author's `unprotect`. A flag on `update-prefabs` leaves the choice to an agent that cannot see the loss. The version tells the two apart: the tool's own is a letter and eight hex digits.

**Adopting the rest.** `--adopt` could rewrite every map in one run. It does not: `extract` tests two files before writing either, and `update-prefabs` already plans many maps, reports each instance and leaves the doubtful alone.

**Ending the warning.** A flag on a read (`find --accept`) hides a change of state in a read. Dropping the record once git has the file committed ties the tool to git and would hide a bad commit.

**Branches.** Ids that differ, as a hash of the map and the run, cure the silent merge alone. Git still conflicts at the file's end; `group#12` becomes `group#48213`; and TrenchBroom's own groups still count from the highest. A verb that repairs a shared id after the merge cannot know whose members are whose.

**How merge meets git.** Several driver setups, and a stop with `merge` after it, were tried with stand-ins that merge by key (§Reproductions).

```sh
git config merge.postretro-map.driver 'postretro map merge %O %A %B -o %A --path %P'   # a driver: git calls merge
postretro map merge maps/keep.map                                                      # chosen: git stops, merge runs after
```

- A driver alone refuses in the merge git makes of two common versions, and git takes the file it left as the base. One choice goes in silence.
- With `recursive binary`, git takes an older version as the base and skips the driver. An undo goes in silence.
- With a second driver for those bases, which settles a conflict by the base's value, a side that settled on that value reads as unchanged. It goes in silence.
- Each driver runs before the other side's textures are on disk and needs setup in each clone. Without it git merges as text and says nothing.

After a stop, `merge` can ask git for every common version. Against each in turn, the histories tried (settled two ways, settled on the old value, a change undone, an added object removed) each come out unlike and so conflict; one with nothing touched since merges. It costs a command for each map both sides changed.

**Which file is `ours`.** Taken from git, an edit made since the stop had to refuse, and a conflict could be settled only in three files taken out of git, or for all objects at once. Taken from disk, an edit is part of `ours`, and what both sides hold alike is no conflict, against every common version. The cost is that a half-edited map merges, so the report lists what differs from git's `ours`.

**A group moved on one side and added to on the other.** A refusal is safer, and stops one `update-prefabs` over a project wherever a branch moved a room. A whole move is known by its motion, which places the added part too.

**What merge works on.** Loose objects throughout is simpler, and wrong for instances: `place` gives each a link of its own, so no linked-copy test catches a brush left behind, and two branches that update to different versions conflict on every group name. Replaying `diff` as operations on the edit path would inherit the lock and link tests, but has the same fault, and an operation has no place for "taken from the other side".
