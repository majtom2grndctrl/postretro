# E22--group-scoped-names: research

Read at dc8f0319. `E26--map-cli-authoring` read at 5bd28c85, on its own branch.

## Where names are looked up

| Reference | Symbol | On a repeated name today |
|---|---|---|
| `path`, `next` | `validate_kinematic_waypoints`, `resolve_kinematic_path` | Build fails, used or not |
| The same, walked again by the nav bake and the mover light gate | `path_waypoints` | Not reached |
| The same, at level load | `validate_kinematic_geometry`, `resolve_kinematic_waypoint_chain` | Load fails |
| The same, at mover spawn | `waypoint_index_map`, `resolve_waypoint_chain` | Spawn fails |
| `carrier`, authored or synthesized from the group | `resolve_carried_light_links` | Warns; light unbound |
| `teleport_destination` names | `TeleporterParser::extract` | Build fails |
| `level_seam` name | `SeamParser::extract` | Build fails; kept |
| `go_to_path_node`, `goToPathNode` | `apply_mover_command`, over one mover's `waypoint_names` | Skips with a warning |
| `target_tag` | `apply_direct_trigger_command`, over registry tags | Reaches all, by design |

`synthesize_grouped_light_carriers` writes the mover's *name* onto the light, and the later pass matches that name across the map. So a copied group's light goes unbound though its group knew the mover. `done/E22--group-recognition` accepted that cost when duplicate mover names counted as broken authoring. Copied doors make them normal.

Mover identity on the net and in gameplay is `mover_id`. The name is otherwise read by diagnostics and by capture scenes (`capture/forced_movers.rs`, first match).

## Why direct members come before nested groups
Two rules were rejected.

| Rule | Fails on |
|---|---|
| Nearest group's whole contents, then outward | An ungrouped lift using `start` beside a placed door using `start`: at map level both match |
| Direct members at every level, then anywhere in the map | A door whose waypoints sit in a nested group, copied twice: nothing direct matches, and the map holds two |

The chosen rule passes both. If a name is unique in the map, every level that holds it holds one, so old maps resolve the same.

## Content today
- No dev map repeats a waypoint or destination name. Several repeat a mover name, most of them blank.
- `campaign-test` groups `campaign_plus_bridge_crusher_up`; its `next` is ungrouped. This is the one authored path that crosses a group edge.
- No dev map uses a layer.
- `sh-streaming-hinted-door.prl` is the one compiled level in git. Its map has no mover, switch or trigger, so neither section change touches it.

## Precedent
- Source's `func_instance` renames entities per instance by prefix or postfix, and leaves a name that starts with `@` alone (developer.valvesoftware.com/wiki/Func_instance). Local by default, global by mark. PostRetro tags are shared by default, so the mark goes on the local case.
- MESS, for Half-Life maps, has the author write `{_tb_group}` inside a name, replaced per linked copy (pwitvoet.github.io/mess). It warns that the ids change. TrenchBroom also re-mints ids of groups nested in linked copies (`assign_assembly_addresses`).

## Rivals
- **The map tool generates unique names for each placed prefab.** Helps placed prefabs only, not TrenchBroom's Duplicate. Linked copies share every unprotected key, so each generated name would also have to be protected.
- **Protected keys filled in by hand.** For one door: the mover's `path`, each waypoint's `name` and `next`, then the tag on the door and on the switch. One missed edit wires two copies together, and nothing reports it.
- **Build nothing; E26 protects the keys.** The same cost, moved to the arguments of `place`.

- **The compiler resolves every `target_tag`, scoped or not.** One dispatch path and no scope byte. It works today: movers come only from the mover section, traps, spawners and pools only from their own map classes, and no run-time code retags them. It would end late binding for tags, change every existing trigger, and move the unaccepted-command warning out of level install, for no gain to the Problem.

## Attack pools
`AttackPoolChecker` fails the build when two pools share any `_tags` tag, because a trigger or script reaching it would address both. `target_scope` answers that for triggers only. Lifting the refusal would also leave each copy's pool enrolling every copy's enemies, since `member_tag` is not scoped. A pool stays a scoped target so that the key reaches every kind a command reaches.

## Spelling
The door's `switch`, in each form.

```
// Proposed
target_tag=door  target_scope=group

// A mark inside the tag. One key, but a second grammar in a plain string, and
// `refs` and `--with-refs` in the map tool would have to learn it.
target_tag=./door

// A second key that names one target. Matches `carrier`, but a double door needs
// two switches, and traps, spawners and pools have no `name` key.
target=door

// A flag. Shorter, but says nothing about what is limited, and has no room for a
// third reach.
group_only=1
```

`target_scope` has no listed value for the whole map: absence means it, as the owner asked for override keys (2026-10-26, portal granularity).

## What this changes for E26 phase 4
For that plan's own branch to take up; nothing here edits it.
- **Flattening changes what names mean.** Phase 4 flattens groups inside a prefab. Two door leaves in inner groups, each with its own `open`, become two direct matches, and the build fails. Its rule for a light's mover ("flattening never changes which mover a light rides") needs to cover every lookup here, `target_scope` included.
- **Destination names and tags need no protecting.** Its decision "Names inside a prefab are written as they are" says to protect a `teleport_destination` name and a tag meant for one instance. With this brief neither is needed; the tag case takes `target_scope`.
- **Container verbs can rewire.** Phase 1's `group`, `put` and `ungroup` report a light whose mover they change. A path or a scoped switch can change the same way.
- **`check` relays the new warnings** with no work: they are the compiler's.
