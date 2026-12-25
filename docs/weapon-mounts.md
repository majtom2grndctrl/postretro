# Rigid Weapon Mount Workflow

Use this deterministic workflow to fit a rigid weapon to one character's hand
socket. The reference pose is `idle_aiming` at time `0`.

A fitted weapon is a bake for one rig. It lives in the weapon's folder, named
for the rig it fits:

```text
<weapon folder>/<rig>.gltf
<weapon folder>/<rig>.bin
```

`<rig>` is the character model's folder name. exo_red's rifle bake is
`content/base/models/rifle/exo_red.gltf`, beside the rifle's
first-person viewmodel `model.gltf`. The bake has its own buffer and shares the
folder's textures. Characters on one rig share one bake. A bake never replaces
or edits the viewmodel, its buffer or its textures.

The examples below fit a rifle to exo_red. The weapon's exported glTF
serves as the raw source. These paths describe assets you author in your own
project; the SDK supplies tools, not these models. Run `bin/postretro` commands
from the SDK root, with paths adjusted to your project.

## 1. Bake grip and scale only, to a scratch folder

`prop_to_gltf.py` writes its textures into its output folder, so it would
overwrite the viewmodel's textures if pointed at the weapon folder. Always export
to a scratch folder outside your content, named `<rig>.gltf` so the buffer comes
out as `<rig>.bin`.

First make a grip/scale-only bake from the raw source. Do not supply a rotation
or mount axes at this stage.

```bash
blender --background --python tools/prop_to_gltf.py -- \
  --input content/base/models/rifle/model.gltf \
  --output scratch/rifle/exo_red.gltf \
  --grip 0.025 -0.068 0.082 \
  --scale 0.62
```

`--grip` moves the weapon origin to the hand grip, and `--scale` applies the
uniform size conversion. Scale must be finite and greater than zero; reflected
negative-scale bakes are unsupported in this workflow. Record these values so
the emitted rebake command can regenerate the same file from the raw source.

## 2. Declare the source axes and solve once

The first author must declare the raw-source glTF barrel and up axes once.
They are directions in the **raw-source frame**, before the corrective rotation
is baked. They are not axes copied from the grip/scale-only output.

```bash
bin/postretro solve-weapon-mount content/base/models/exo_red/model.gltf \
  --weapon scratch/rifle/exo_red.gltf \
  --mount-joint hand_r \
  --barrel 0 0 -1 \
  --up 0 1 0 \
  --raw-source content/base/models/rifle/model.gltf \
  --out scratch/rifle/exo_red.gltf \
  --grip 0.025 -0.068 0.082 \
  --scale 0.62
```

`--mount-joint hand_r` selects the joint/socket on the character skeleton. It
is unrelated to `prop_to_gltf.py --socket NAME=NODE`, which writes named prop
attachment-point metadata in the weapon glTF's `extras`; use the latter only
when the prop needs attachments such as `--socket muzzle=BarrelTip`.

When barrel/up axes are declared, the solve output is a trusted declared-axis
path. If they are absent, the tool can inspect the mesh as a geometry assist,
but its output is `UNVERIFIED`; a low-confidence detection remains
`UNVERIFIED` and should not replace an author declaration. The assist command
omits `--mount-axes`, so rebaking it does not turn detected axes into trusted
metadata. A later geometry-only check remains `UNVERIFIED`.

## 3. Run the emitted Blender command

`solve-weapon-mount` prints a Blender command; it does not run Blender itself.
Copy and run that command. It applies the printed `--rotate-euler` and writes
the final asset's mesh-node metadata:

```text
extras.mount = { barrel, up, euler }
```

The persisted barrel/up values remain raw-source-frame declarations. The
persisted Euler is the rotation applied during the final bake.

## 4. Copy the bake into the weapon folder

Copy only the glTF and its buffer. Leave the scratch folder's textures behind.

```bash
cp scratch/rifle/exo_red.gltf scratch/rifle/exo_red.bin \
  content/base/models/rifle/
```

The bake's image references must name textures the weapon folder already holds.

## 5. Check the final bake

Normally, verify the copied asset without re-supplying axes or Euler values:

```bash
bin/postretro solve-weapon-mount content/base/models/exo_red/model.gltf \
  --weapon content/base/models/rifle/exo_red.gltf \
  --mount-joint hand_r \
  --check
```

A declared bake reports `VERIFIED: mount check passed.` A bake checked without
declared axes reports `UNVERIFIED` even when it passes.

The check measures the barrel against the holder model's +Z, the front every
placed model and player body shares, so a holder that does not front +Z fails
`barrel·+Z`. It measures orientation only. Judge scale and grip by eye, in a
third-person or observer view.

For a declared asset, the check composes `extras.mount.euler` into the
raw-source axes to recover the baked-frame directions. That is why the Euler
metadata is required. `--barrel`, `--up`, and `--current-euler` are only
first-author override/fallback inputs for pre-metadata assets; they are not
part of the normal check command. When supplied, CLI axes and Euler override
stale persisted values. A declared solve still computes the full from-raw
Euler; its emitted rebake persists that newly solved Euler and any CLI axis
override.

The sampled socket direction axes must form an orthonormal, positive-determinant
rotation. Fix reflected rig transforms or shear caused by hierarchical
non-uniform scale instead of solving against that invalid frame.

## 6. Declare the mount on the character

A character, player or NPC, names its bakes in `components.mesh.mounts`, one
entry per weapon or gear item it may carry
(see [NPCs carry weapons the same way](#npcs-carry-weapons-the-same-way)). `item` is the weapon's `defineEntity` value, as in
`inventory.loadout`; `attachments` maps sockets to bakes, like
`mesh.attachments`. A weapon built into the character's body takes
`{ item, muzzleSocket: "<body socket>" }` instead: it names no `attachments` and
mounts nothing. A weapon can also supply a `holstered` map alongside or instead
of `attachments`; `muzzleSocket` excludes both maps. Gear uses a `defineGear`
handle as `item` and requires `attachments`.

```typescript
import { defineEntity } from "postretro";
import { referencePistolEntity as pistol } from "./reference-pistol";
import { referenceRifleEntity as rifle } from "./reference-rifle";

export const playerEntity = defineEntity({
  canonicalName: "player",
  components: {
    mesh: {
      model: "models/exo_red/model.gltf",
      mounts: [
        { item: rifle, attachments: { hand_r: "models/cyberpunk_weapons/rifle/exo_red.gltf" } },
        { item: pistol, attachments: { hand_r: "models/cyberpunk_weapons/pistol/exo_red.gltf" } },
      ],
    },
    inventory: { loadout: [rifle, pistol] },
  },
});
```

While a weapon is active, its entry's sockets replace `mesh.attachments` on the
same sockets; when the weapon leaves, those sockets return to the base. A weapon
keeps only its first-person `viewmodel`; it has no third-person model of its
own. Load rules and warnings: [Character weapon mounts](scripting-reference.md#character-weapon-mounts).

## Viewmodel muzzle offset

For a projectile weapon, read its viewmodel's rigid `"muzzle"` socket to get a
paste-ready descriptor value:

```bash
bin/postretro solve-weapon-mount --read-muzzle-offset \
  content/base/models/rifle/model.gltf
```

The tool prints `muzzleOffset: [x, y, z]`. Copy the array into the weapon
descriptor. It is the socket's composed rigid rest translation in
mesh-node-local metres, with the same authored scale as the viewmodel vertices.
There is no coordinate conversion or import-time rescaling.

This author-time read is separate from the skinned character mount solver. It
requires a rigid rest socket on the viewmodel and reports an error if `"muzzle"`
is absent or is a skinned joint. A viewmodel that [plays
clips](scripting-reference.md#weapon-clips) is skinned, so read a rigid model of
the same weapon instead, with the same origin and scale; its pickup model usually
is one. The offset stays where you set it while a clip moves the weapon.

The runtime does not look up this socket; only the copied `muzzleOffset`
participates in projectile simulation, so a third-person mount never moves where
a player's shot starts. (An NPC's shot does start at its mounted muzzle; see
[Where an NPC's shot starts](#where-an-npcs-shot-starts).)

## Pose and character limits

A rigid bake is exact only at the solve pose. A wrist-reorienting animation
(for example, Limitator's `reloading`) needs a skinned weapon rather than a
single rigid bake.

A rigid bake fits only rigs whose hand frames match its solve, so each rig gets
its own bake of each weapon, named `<rig>.gltf` for the character model's folder
name under `content/base/models/`. A rifle held by two characters on different
rigs has two bakes in its folder, such as `content/base/models/rifle/exo_red.gltf`
and `content/base/models/rifle/trooper.gltf`. A folder whose raw source lives
outside your project holds bakes only.

## NPCs carry weapons the same way

An NPC's equipment chooses what it carries; its `components.mesh.mounts`
chooses how those items fit this rig. A set shared by two rigs uses each rig's
own bakes. See [NPC equipment sets](scripting-reference.md#npc-equipment-sets)
for set selection, guards and switching.

The drawn list composes in this order, later winning each shared socket:

1. Base `mesh.attachments`.
2. Carried weapons other than the one in hand, using their `holstered` maps.
3. The wielded weapon's `attachments`.
4. Worn gear's `attachments`.

An item neither carried nor worn draws nothing. A holstered weapon without a
`holstered` map draws nothing; a weapon with only `holstered` draws nothing in
hand and fires from the eye. Two weapons can use different models on `hand_r`:
only the wielded one draws there. Two weapons in one set cannot put different
holstered models on the same socket, and two worn gear items in one set cannot
put different models on one socket. Those conflicts fail load. Different sockets
or the same model on a shared socket load.

Gear wins even over a weapon. Covering one of its set's hand or holster sockets
warns at load; the weapon still fires from its own posed muzzle, resolved from
its mount table rather than the drawn list. Correct such overlaps in your bakes.
A gear entry cannot name `muzzleSocket` or `holstered` alone; `holstered` beside
its `attachments` warns and is ignored.

This equipment module builds on projectile weapons authored in `./weapons`:

```typescript
import { defineEntity, defineEquipment, defineGear } from "postretro";
import { rifle, pistol } from "./weapons";

export const visor = defineGear();
export const trooperKit = defineEquipment({ weapons: [rifle, pistol], gear: [visor] });
export const trooper = defineEntity({
  canonicalName: "trooper",
  components: {
    mesh: {
      model: "models/trooper/model.gltf",
      animations: { idle: { clip: "idle_aiming", loop: true } },
      defaultState: "idle",
      mounts: [
        { item: rifle, attachments: { hand_r: "models/rifle/trooper.gltf" },
          holstered: { spine_upper: "models/rifle/trooper_back.gltf" } },
        { item: pistol, attachments: { hand_r: "models/pistol/trooper.gltf" } },
        { item: visor, attachments: { head: "models/visor/trooper.gltf" } },
      ],
    },
    equipment: [{ set: trooperKit }],
    behavior: {
      initial: "idle", moveSpeed: 3,
      activities: { idle: { animation: "idle", motion: "hold" } }, transitions: {},
    },
  },
});
```

This starts with the rifle in hand and the visor worn. A wield step to the
pistol moves the rifle to `spine_upper`; the pistol has no holstered prop.
A weapon's attack modes share its one mount entry. Built-in weapons never use
the hand or holsters: they remain ready while carried, even during a switch.
Without equipment sets an NPC carries its attack weapons, with at most one
non-built-in weapon; naming more fails load. Player pawns ignore `holstered`
and draw only their active weapon's `attachments`.

## Where an NPC's shot starts

An NPC's shot leaves its fired weapon's **muzzle**, posed on the clip it is
playing, not the top of its head. Every peer draws the same mounted gun; the
shot's start is a host decision.

- **A mounted bake** carries a rigid node named `muzzle` at the barrel tip,
  tagged in the glTF as `extras.socket = "muzzle"`. Add it when you export the
  bake, as for the cyberpunk viewmodels:

  ```bash
  blender --background --python tools/prop_to_gltf.py -- \
    --input content/mymod/models/rifle/model.gltf \
    --output scratch/rifle/trooper.gltf \
    --grip 0.025 -0.068 0.082 --scale 0.62 \
    --socket muzzle=BarrelTip
  ```

  `BarrelTip` is the name of an empty or node you placed at the tip in the
  source; keep it at the tip through any rebake. `solve-weapon-mount` keeps the
  socket and tells you nothing about it: its `--check` proves orientation only.
  **Moving the `muzzle` node moves where the NPC's shots start and which cover
  blocks them**, so re-test an NPC's shots behind low cover after any bake edit.
- **A weapon built into the body** (a cannon fused to an arm) names a body
  socket instead of a bake:

  ```typescript
  import { armCannon } from "./weapons";

  const mounts = [{ item: armCannon, muzzleSocket: "cannon_tip" }];
  ```

  Its shots leave that posed socket, a skin joint you tag in the model like any
  other socket, and the entry mounts nothing. Carrying this weapon makes it
  available on that rig without wielding it. `wields(armCannon)` reads true,
  and a wield request for it starts nothing.
- **Several `muzzle` sockets.** If one entry mounts several bakes and more than
  one carries a `muzzle`, the shot leaves the first in socket-name order and the
  load warns.

`muzzleSocket` cannot appear beside `attachments` or `holstered`.

A pawn ignores `muzzleSocket`: players fire from their first-person placement
plus `muzzleOffset`, whatever their entry says, and the entry mounts nothing.

## Cover near the gun

An NPC does not fire into cover at its gun. Before a shot leaves, the engine
sweeps the shot's radius along two legs: from the NPC's body (its eye) to the
muzzle, then from the muzzle toward the target's aim point for the first 2 m
(less if the target is nearer: the leg then stops about one shot radius short
of the aim point, so a ledge just beside a point-blank target does not hold the
shot). If something that stops shots blocks either leg, the NPC **holds the
shot** rather than launching it into the lip; a fence does not block one. A
burst checks every shot; an attack with no clip moment counts once per hold, not
once per tick. A held shot counts in `brain.attacksHeldInActivity`, which a
behavior row can read to move on. An obstacle past 2 m does not hold anything,
unless it is glass between the NPC's eye and its target (below): the shot flies
and hits it, which is how a player ducks behind a column and makes the NPC waste
shots. The target's line of sight (`brain.targetVisible`) is the eye's verdict and is separate:
`targetVisible` can read true while every shot is held.

**Glass holds an attack at any distance.** When the NPC sees its target through
a surface that passes sight and stops shots, as glass does by default (see
[Fences, Grates and Glass](level_design.md#fences-grates-and-glass)), it holds
the attack, a contact strike included, however far off the glass is. These holds
count in `brain.attacksHeldInActivity` as cover at the gun does. A burst already
under way fires on into glass past the near path. An attack's hold ends when a
shot of it launches or a contact strike of it lands, so its next hold counts
again.

## When data is missing

Each warning prints once per level load, naming the character and item (and set
where relevant); an entry no set lists warns once per mod load and on each hot
reload instead.
The NPC still works; the missing piece draws or launches as described.

| Problem | What happens |
|---|---|
| A `mounts` table with no entry for a set weapon (or attack weapon without sets) | Warns; mounts nothing for it; its shots leave from the eye. |
| A set's gear item without an entry | Warns; draws nothing for it. |
| An entry no set lists, on an NPC with equipment sets | Warns; never mounts. |
| An entry socket the character's model lacks | Nothing draws there; warns; that weapon's shots leave from the eye, unless another socket of the entry carries a `muzzle`. |
| An entry model the level did not load | Nothing draws there; warns; that weapon's shots leave from the eye, unless another socket of the entry carries a `muzzle`. |
| No loaded bake carries a `muzzle` socket | Warns; the weapon's shots leave from the eye. |
| Several bakes carry a `muzzle` socket | Warns, naming the one the shots use. |
| A `muzzleSocket` the body model lacks | Warns; shots leave from the eye. |

A character with no `mounts` table at all logs nothing and fires from the eye.
