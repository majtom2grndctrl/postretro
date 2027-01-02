# Postretro — Level Design Reference

Levels are made in **TrenchBroom** and compiled to `.prl` files that the engine loads. You don't need to know Rust or touch the engine source — just author your map, run `prl-build`, and play.

---

## Getting Started

### Setting Up TrenchBroom

The SDK ships a TrenchBroom game in `sdk/TrenchBroom/`: a game configuration, the entity definitions `postretro.fgd`, and the editor models under `assets/`. `postretro trenchbroom install` sets it up in TrenchBroom for your project. Run the install's `postretro` from your project root, or from anywhere inside the project. The command below is written from the SDK bundle's root:

```bash
bin/postretro trenchbroom install
```

From your own project's repository, give the full path to the install's `bin/postretro`, such as `/opt/postretro-sdk/bin/postretro trenchbroom install`, or put the install's `bin/` on your `PATH` and run `postretro trenchbroom install`. The command reads the `[trenchbroom]` table of your `postretro.toml` and writes TrenchBroom's games folder:

- **The game,** named `Postretro` unless you name it: the game configuration with your mod's folder as its search path, an entity definitions file carrying Postretro's classes and your own, and the editor models.
- **The game path,** set to your project's `content/` folder, so TrenchBroom finds your mod's textures under `<content-root>/textures/`.

Then restart TrenchBroom: it reads its games only when it starts. Choose your game when you create a map. TrenchBroom offers the Valve map format first, which keeps textures in place on sloped and turned faces; Standard compiles too, and both can coexist in one file. `bin/postretro map new maps/hall.map` writes an empty map without TrenchBroom, also in the Valve format. TrenchBroom writes the game's name into the map's first line, `// Game: Postretro`, and reopens the map with the same game.

**Run it again** after you install a newer SDK, and after you change `[trenchbroom]` in `postretro.toml`. A run that would change nothing writes nothing and says so. The entity definitions and editor models are links to their sources, so an FGD you edit reaches TrenchBroom without another run: choose File > Reload Entity Definitions in TrenchBroom. Where your system refuses a link, as Windows does without Developer Mode, the install copies the file instead and lists the copies. A copy does not follow its source: run the install again after the source changes. `--dry-run` prints every write the run would make and writes nothing.

```bash
bin/postretro trenchbroom install --dry-run
```

**The `[trenchbroom]` table.** Every key is optional:

```toml
[trenchbroom]
game = "My Game"
definitions = ["tools/my_game.fgd"]

[trenchbroom.face_defaults]
scale = [2, 2]
offset = [0, 0]
rotation = 0
```

| Key | Default | What it does |
|-----|---------|-------------|
| `game` | `Postretro` | The game's name in TrenchBroom, and in each map's `// Game:` line. It is a display name: changing it moves no player's saves. TrenchBroom's folder for it keeps the name's ASCII letters, digits, `-` and `_`, so `My Game!` lives in `MyGame`. A name TrenchBroom ships a game under, such as `Quake`, is refused. |
| `definitions` | none | Your own FGD files, as paths from the project root with `/`. Their classes join Postretro's in TrenchBroom's entity browser, and `postretro map` checks their keys and turns their entities as it does Postretro's. See "Labels and your own entity classes" below. |
| `face_defaults` | TrenchBroom's | What a new brush face takes: `scale` (two numbers, neither zero), `offset` (two numbers) and `rotation` (degrees). A face `postretro map` makes first takes the scale the map already uses for its texture; see "New-face alignment" in `docs/map-agent-guide.md`. |

`postretro.toml` refuses a key it does not know, naming it and the key it is closest to, so a misspelling never falls back to a default without a word.

**Renaming your game.** Change `game` and run the install again. It moves the game to the new name's folder and removes the old name's game path. The old folder's compilation and engine profiles stay there and are not carried over, and going back to the old name is refused, since the folder holds files but no marker of this project's install: run it with `--force`. A map headed with the old name then opens TrenchBroom's game dialog: choose your game there, or change the map's first line, `// Game: <old name>`, to the new name in a text editor while TrenchBroom has it closed.

**Two projects on one machine** each need their own `game`. The install refuses a games folder that holds another project's game, naming both projects, and refuses a name another game in TrenchBroom's games folder already declares, or a game TrenchBroom ships. A folder you set up by hand, before this command existed, is refused too. `--force` takes over only another project's folder or one set up by hand: it replaces the install's own entries (`GameConfig.cfg`, `postretro.fgd`, `assets/` and linked FGDs) and keeps the compilation and engine profiles TrenchBroom keeps there. A name another folder declares, or a game TrenchBroom ships, needs another `game`; `--force` does not override it.

**TrenchBroom's folder.** The install writes to `~/Library/Application Support/TrenchBroom` on macOS, `%APPDATA%\TrenchBroom` on Windows and `~/.TrenchBroom` on Linux. For a portable TrenchBroom, name its folder with `--trenchbroom-dir <folder>`. While TrenchBroom runs, the install still writes, then warns: restart TrenchBroom, and if the game path did not take, run the install again.

Throughout this document `<content-root>` means the mod folder itself, not its `textures/` subdirectory: `content/<mod>` for the `mod` the bundle's `postretro.toml` names (its generated `README.md` shows the exact path), and for whatever `mod` your `postretro.toml` names in your own project.

**Loading only the FGD.** A map opened under another game, with `sdk/TrenchBroom/postretro.fgd` loaded as its entity definitions and the texture path pointed at `<content-root>/textures/`, still has every Postretro entity. It lacks what the game configuration adds: see-through volumes (see [See-Through Volumes](#see-through-volumes)) and a texture browser that hides specular, normal and other sibling maps.

**Labels and your own entity classes.** Every entity but `worldspawn` has a `label` key: a stable name you give it, which `postretro map` commands print and select it by (`docs/map-agent-guide.md` describes them). It is not the scripting `name`, and the compiler drops it, so it never reaches the game. Classes get the key from the `MapLabel` base in `postretro.fgd`. Put your own classes in an FGD file of your own, list it under `definitions` in `[trenchbroom]`, and run `bin/postretro trenchbroom install` again; never edit `postretro.fgd`, which the next SDK replaces. Inherit `MapLabel` on each class: `@PointClass base(MapLabel) = …` for a class with no other base, or add it to an existing list, as in `base(EntitySpawn, MapLabel)`.

### Compiling Your Map

The level compiler is `bin/prl-build` in an SDK bundle. Run it from your project root:

```bash
bin/prl-build <content-root>/maps/input.map \
  --baked-root baked --cache-dir .build-caches/prl-cache \
  -o <content-root>/maps/output.prl
```

**Common options:**

| Flag | Default | What it does |
|------|---------|-------------|
| `-o <PATH>` | same as input, `.prl` extension | Where to write the compiled file |
| `--baked-root <DIR>` | derived from the map's location | The directory that **contains** `materials/` — where the compiled texture sidecars go. Point it at your project's `baked/`. See below. |
| `--core-root <DIR>` | `core` | The engine's own `core/` folder, whose sprites bake beside your mod's. The default is right when you build from the SDK bundle's root; elsewhere, point it at your install's `core/`. |
| `--cache-dir <DIR>` | `.build-caches/prl-cache` beside the map | Disposable compiler scratch. Name it, or it lands among your `.map` sources. |
| `--lightmap-density <METERS>` | `0.025` | Lightmap pixel size. Higher values = chunkier shadows, faster compile. Try `0.1` for drafts. The worldspawn key `_lightmap_density` (meters per texel, smaller = finer) sets the same thing per map; the flag overrides it. |
| `--sh-probe-spacing <METERS>` | `1.0` | How dense the indirect lighting probes are. `2.0` is fine for large open areas. |
| `--bake-fidelity <low\|high>` | `low` | How fully movers re-bake their bounced light in an everyday build. `low` is fast and re-bakes one bounce per pose; `high` re-bakes each mover's `light_bounces`, as a shipped map does. Not allowed beside `--release`, which always bakes `high`. See Movers: Lighting. |
| `--mover-payload-max-size <SIZE>` | `256MiB` | The most memory the compiler may hold for the movers' baked indirect lighting blocks, counted as it works. Past it the build stops with an error naming the movers; it never drops or coarsens their lighting. The Build Summary reports how much of it the blocks hold. The memory check before baking charges the full cap, three times over while the lighting is assembled, so raising it can make that check refuse instead. Accepts a byte count or a size such as `512MiB`. See Compilation Errors. |
| `--reflection-probe-tile <N>` | `128` | How sharp water and glossy reflections are: the size, in texels, of the picture each reflection probe takes, `128`, `256` or `512`. Each step up sharpens every reflection in the map and costs about four times the compile time and video memory. Everyday and `--release` builds both use it. See [Fluid reflections](#fluid-reflections). |
| `--no-glossy-reflections` | off | Give no glossy face a reflection probe, so only water reflects. See [Glossy reflections](#glossy-reflections). |
| `--cache-max-size <SIZE>` | `4GiB` | How much disk the build cache may keep. See [The build cache](#the-build-cache). Accepts a byte count or a size such as `8GiB`. |
| `--reflection-probe-cache-max-size <SIZE>` | `8GiB` | How much disk the reflection probes' own part of the build cache may keep, on top of `--cache-max-size`. See [The build cache](#the-build-cache). |
| `--no-cache` | off | Build cold: neither read nor write the cache. See [The build cache](#the-build-cache). |
| `--release` | off | Build the map to ship: every lighting stage bakes fresh, the cache is neither read nor written, and movers bake at `high`. Slow. Texture sidecars already in `baked/` are reused. `bin/postretro dist` passes it for you. |
| `--fail-on-leak` | off | Fail the build when the void outside the map reaches a point entity, or when the compiler cannot tell because its probe of the void lands in a brush. Without it a leak only warns. See [Map Sealing](#map-sealing). |
| `-v`, `--verbose` | off | Prints each compilation step — useful when something goes wrong |

**`--baked-root` is worth getting right.** It names the directory that *contains* `materials/` — `baked`, not `baked/materials` — and the engine takes a flag of the same name meaning the same thing. If the compiler writes its texture sidecars somewhere the engine does not read them, nothing fails: the engine substitutes a placeholder for every world material and logs a warning, so the level loads with every surface flat grey. `bin/postretro run` points the engine at the right directory for you, and `bin/postretro dist` points the compiler at it. The only time you supply it yourself is a direct `prl-build` call like the one above. See [docs/external-projects.md](external-projects.md).

**Unit scale:** 1 map unit = 0.0254 m (one inch). A standard player-height room is roughly 72–80 units tall.

**Overlapping brushes** are ordinary. Where two coplanar faces overlap, which texture shows follows the faces' content, not their order in the file, so moving one brush can flip the winner. When the two textures differ, the compiler warns and names the mismatch; give both faces the same texture to settle it. An opaque face always wins over a see-through one (see [Fences, Grates and Glass](#fences-grates-and-glass)).

#### Reading a build

An everyday build reuses what the last build baked and re-bakes only the lighting your edit can reach. The result matches a build from scratch byte for byte; only the time differs. (One exception: a `low` build can reuse a mover's cached `high` lighting; see Movers: Lighting.) In a terminal `prl-build` shows a live view with a progress bar; piped or redirected, it prints progress lines instead. Both end with the same **Build Summary**.

**The progress bar** has three segments, left to right:

| Segment | Glyph | Means |
|---------|-------|-------|
| Cached | `▓` | Reused from the cache, or proven to need no work |
| Fresh | `█` | Computed by this build: what your edit cost |
| Pending | `░` | Not done yet |

The segments differ by shape as well as colour, so the bar still reads with colour off (`NO_COLOR`) or pasted into a message, and even one fresh unit in a million gets a cell. The counts beside it read cached, fresh and total in SI: `999` is exact, `12.3k` is about 12,300, `1.20M` about 1.2 million. The time estimate follows fresh work alone and reads `--` until some lands. In the step list, a step that was entirely cached shows `▓` where a finished step shows `✓`. A narrow terminal drops the labels first, then the counts, then the percentage.

**The Build Summary after an edit.** A stage row adds how much of its work was cached and how much was fresh:

```
  Lightmap Bake     4.00s   97% cached      3 fresh of 100
```

The spacing in these examples is illustrative; real rows are padded to the widest name. The Lightmap Bake row counts shadow-test tiles, while its cost line under **Re-traced because of** counts texels, so the two units differ.

Below the total, **Fresh compute** is the time spent in stages that computed anything, and **Fully cached** names the stages that computed nothing (up to five; past that it gives a count). Then, when Lightmap Bake or SH Bake re-traced light, **Re-traced because of:** says what the edit cost and why:

```
Re-traced because of:
  Lightmap Bake: 1.05k texels re-traced
    changed brush: entity 0 'worldspawn' brush 7
  SH Bake: 12 samples and 41.2k rays re-traced
    changed light: entity 3 'light' at origin "0 0 0"
    changed brush: entity 0 'worldspawn' brush 7
    re-partition: 14 faces re-cut (in 7 unedited brushes)
      re-cut brush: entity 0 'worldspawn' brush 0
      ...
      and 2 more
```

A `changed light` or `changed brush` is one you added, moved or edited, named by its entity's position in the `.map` (worldspawn is `0`) and the brush's position within that entity. A `re-partition` line means your edit moved one of the lines the compiler divides the map along, so faces of brushes you never touched were cut differently and re-baked; the `re-cut brush` lines name up to five of them. A `baked whole` line means an edit changed so much of what one light sees that re-checking it piece by piece would cost more than baking that light from scratch, so the compiler baked it fresh. The result is identical either way; only the time differs. You'll see it after moving a large block, after a re-save whose brushes split differently, or after editing the fixture a light sits in. A `baked whole` line that says the light's embedded-emitter flag flipped means your edit changed whether the light sits inside a brush; it names the brushes that did it. The last lines of the summary report the cache: what this build used against its budget, and how much lighting re-traced because the cache had to delete this map's records to stay within it.

**Which edits cost the most:**

- **An edit inside many lights' reach.** Every light whose `_falloff_range` reaches the edit re-traces the light passing near it. Moving a brush in a room full of lamps costs more than in a dim corridor.
- **An edit that moves a dividing line.** The summary's `re-partition` line: faces in brushes you didn't touch are re-cut and re-baked. Moving a large wall that divides rooms is the usual cause; a re-save that writes a brush's sides in another order can do it too.
- **Re-tinting or dimming a light** re-bakes only that light, and reuses its lightmap shadows. A `light_area` with no `_falloff_range` works its reach out from its brightness, so it reuses its shadows only while the reach stays within one of a fixed set of steps, each spanning a doubling of brightness; a change that crosses a step re-bakes it as a moved light does.
- **An edit that moves or adds many lights at once, or moves the sun.** A moved or added light re-bakes in full, and the sun lights the whole map. Editing a linked group changes every copy, so it costs its lights and brushes once per copy.
- **Re-saving rotated linked group copies.** TrenchBroom can rewrite the origin of a light inside a rotated copy at slightly lower precision. A light that moves re-bakes, and the summary names it under `changed light`.
- **Any brush, texture or light edit on a map with movers** re-bakes every mover's bounced light, because a mover's bounce reads the whole level's. `--bake-fidelity low`, the default, keeps that to one bounce per pose; `light_bounces` sets it per mover (see Movers: Lighting).

#### The build cache

The cache lives in the directory `--cache-dir` names: `.build-caches/prl-cache` in a project. It is disposable: delete it whenever you like, and the next build starts cold. It may keep 4 GiB by default; `--cache-max-size` changes that. When it passes its budget, a build deletes what no map's last build used, oldest first, then, only if it must, the oldest lighting records, which costs that map one full re-bake of its indirect lighting on its next build. A map whose lighting records cannot fit in the budget re-bakes its indirect lighting in full on every build and warns, naming the map and suggesting you raise `--cache-max-size`. `--no-cache` builds cold without touching the cache, and `--release` always does.

Reflection probes have their own part of the cache, 8 GiB by default; `--reflection-probe-cache-max-size` changes that, and it does not count against `--cache-max-size`. After an edit, only the probes the edit can reach capture again, and the result still matches a build from scratch. A light edit re-lights each reached probe from what its rays hit last time, without tracing them again, and a brush edit re-traces only the rays it crosses. Every probe keeps those records while the budget has room; past it, the build warns once with how many probes went without, and those capture in full whenever an edit reaches them. Undoing an edit costs about as much as making it. Changing `--reflection-probe-tile` captures every probe again; changing it back reuses the earlier captures while the cache still holds them. With `-v`, a `[cache] reflection_probes` line counts the probes reused, re-lit, partly re-traced and captured in full.

### Entity facing

An entity faces the direction of its TrenchBroom arrow: the yaw of its `angle`
key, or the middle value of `angles` (`"pitch yaw roll"`). This holds for
everything that has a front: a `player_spawn` looks along the arrow, and a
`prop_mesh`, an enemy, a pickup, or the enemies an `entity_spawner` releases
turn their model's front along it, and a `projectile_trap` fires along it. An entity with no angle key faces yaw `0`.
When an `entity_spawner` releases several copies, they line up side by side
to the left of its arrow, starting at the spawner.

Set only the yaw for characters and pickups. Pitch and roll tilt a `prop_mesh`,
but an enemy keeps only its yaw once it starts turning, and a player start
ignores roll. Lights use `angles` as a direction instead; see their keys below.

---

## Player Spawns

A `player_spawn` is a place a player can start, not a player by itself. However
many a map has, one player gets one body. Quake's `info_player_start` (and its
other `info_player_*` variants) is not read; use `player_spawn`, or the player
starts in the free-fly camera.

- **Where the player stands.** Rest the spawn's box on the floor, as
  TrenchBroom does when you drop it there. The bottom of the box is where the
  player's feet stand, whatever size your mod makes the player: 24 units below
  the spawn's origin. A box floating above the floor starts the player in the
  air, and they drop. A box sunk into the floor is an error in the map, not
  something the engine fixes.
- **Who starts where.** In single player, and for the host of a co-op game, the
  player starts at the first `player_spawn` in the map that is not marked
  `coop_only` and whose `entity_class` is registered. Each player who joins a
  co-op game takes the first spawn in map order that nobody is using. A spawn
  whose `entity_class` is not registered is skipped for everyone. When every
  spawn is taken, joiners share them and the engine logs a warning, so give a
  co-op map one spawn per player.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `angle` / `angles` | yaw, or pitch yaw roll | `0` | The direction the player looks (see Entity facing). |
| `coop_only` | 0/1 | `0` | `1` keeps this spawn for co-op joiners: the first player never starts here. If every spawn is marked, the first player takes the first one and the engine logs a warning. |
| `entity_class` | string | `player` | The registered entity the player is spawned as. |
| `checkpoint` | string | empty | The checkpoint this spawn belongs to. Spawns sharing a name are that checkpoint's arrival set. Spawns without it are the level-start set. |

Spawns appear in the map file in the order you placed them. TrenchBroom keeps
that order, but if a co-op spawn must never be the first player's, mark it
`coop_only` rather than relying on its position.

### Checkpoint spawns

A level's script saves a checkpoint with `checkpoint("bridge")` (see
[Characters, runs and checkpoints](scripting-reference.md#characters-runs-and-checkpoints)).
Give the spawns players should use from then on `checkpoint bridge`:

- **At a level start**, players arrive at spawns with no `checkpoint` key.
  Keyed spawns are skipped. If every spawn in the level has a key, the level
  start uses all of them and the engine logs a warning.
- **Once `checkpoint("bridge")` fires**, players who respawn and players who
  join late use the `bridge` spawns until the next level start.
- **Continue on a run saved at `bridge`** arrives at the `bridge` spawns. In
  co-op each player takes a different one of them while one is free, by the
  same rule as joiners.
- **A checkpoint name no spawn carries** falls back to the level-start spawns
  and logs a warning.
- **A level seam's name** is a set name too: after a crossing, and Continue
  from one, players use the spawns keyed with the seam's name. With none keyed,
  the level-start spawns apply with no warning (see [Level Seams](#level-seams)).

Place at least as many spawns in a checkpoint's set as the game's player count.

---

## Lights

### `light` — Point Light

Radiates light in all directions from a single point.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `light` | integer | `300` | Brightness |
| `_color` | RGB | `255 255 255` | Light color |
| `_falloff_range` | integer | **required** | How far the light reaches, in map units. The compiler will error if this is missing. |
| `_light_size` | float | `~9.84` (≈0.25 m) | Emitter radius in map units (inches), like `_falloff_range`, driving bake-time soft shadows (wider = softer penumbra). Leave blank for the soft default (~0.25 m). `0` gives the crispest edge the lightmap allows: a baked (lightmap) shadow edge ramps over about one lightmap texel, so it never shows texel stair-steps. For crisper contact shadows, use a finer lightmap density (worldspawn `_lightmap_density`, or `--lightmap-density`). Keep the emitter clear of walls: when more than a sliver of a light's emitter reaches into a surface (the light sits noticeably closer to it than its `_light_size`), the compiler warns (naming the entity and the share of the emitter inside geometry), the light comes out dimmer by about that share, and its lightmap takes longer to bake. Move the light off the surface or shrink `_light_size`. Point/spot only — ignored on `light_sun`. Bake-only (not stored at runtime). |
| `delay` | 0/1/2 | `0` | Falloff shape: `0` = linear, `1` = inverse (1/x), `2` = inverse squared (1/x²) |
| `style` | integer | `0` | Preset flicker/pulse animation — see the style table below |
| `_phase` | float | `0.0` | Shifts the animation cycle (0.0–1.0). Set different values on nearby lights sharing the same style so they don't all pulse together. |
| `brightness_curve` | curve | — | Custom brightness animation — see Custom Animation Curves below |
| `color_curve` | curve | — | Custom color animation (only on `_bake_only 1` or `_animated 1` lights) |
| `direction_curve` | curve | — | Custom spotlight aim animation (spotlights only) |
| `period_ms` | float | — | Cycle length in milliseconds. Required when using any `*_curve` key. |
| `_curve_phase` | float | `0.0` | Phase offset for curve-animated lights (0.0–1.0). Works the same as `_phase` but for the curve path. |
| `_start_inactive` | 0/1 | `0` | `1` = the light starts dark at map load. Scripts can toggle it on at runtime. Only meaningful on animated lights. |
| `_dynamic` | 0/1 | `0` | `1` = dynamic light (runs at runtime, not baked). Use for lights that change during gameplay. |
| `_bake_only` | 0/1 | `0` | `1` = contributes to the baked lightmap and SH volume only; no runtime presence. Good for ambient fill that doesn't need to affect gameplay. |

**Static vs. dynamic:** By default, lights are baked into the lightmap and indirect lighting volume at compile time — they're essentially free at runtime and cast soft baked shadows (penumbra width controlled by `_light_size`/`_angular_diameter`; `0` gives the crispest edge the lightmap allows, about one texel wide, and a finer lightmap density (worldspawn `_lightmap_density`, or `--lightmap-density`) makes it crisper still). Set `_dynamic 1` if you need a light to move, change intensity during play, or be spawned by a script.

**Bounce colour.** Baked indirect light takes each static-world texture's average diffuse colour, so repainting a texture changes the colour it spills onto its surroundings. A texel "renders as glow" when the texture has an `_e` (emissive) map with non-zero colour there, whatever its glow strength (see Emissive Maps under Textures); glow texels are left out when non-glowing texels remain, and a fully glowing texture uses its full average. A face with no diffuse texture bounces neutral mid-grey. Only static world faces bounce colour: movers, fluids and models do not. Emissive textures still need a separate light entity to light a scene.

**Bounce fill.** `_bounce_fill` on `worldspawn` sets how much light keeps bouncing after its first bounce off a surface, from `0` to `1` (default `1.0`). At `0` the baked indirect light is a single bounce: light that has bounced once off a lit surface still spills through openings, but a room reachable only by light bouncing twice or more stays dark. At `1` it is the full physical fill, so light reflected out of a lit room carries on into the rooms around it; values between blend the two. It is a map key, not a compiler flag, so the look travels with the map. A value outside `0`–`1`, or one that is not a number, warns and uses the default.

**Keep static lights out of solid.** A static `light` or `light_spot` whose origin sits inside a brush is dropped at compile time, and the compiler warns, naming the entity. It lights nothing, has no runtime presence, and won't match `getMapEntities("light", …)`. A light flush against a brush face is kept, not dropped, but a default-size emitter then sits half inside the wall and the compiler warns about it (see `_light_size` above): keep it clear of surfaces or shrink `_light_size`. If you see the dropped-light warning, move the light into open space. A light inside a see-through brush, such as a grate, is kept (see [Fences, Grates and Glass](#fences-grates-and-glass)). Dynamic lights and `light_sun` are never dropped this way.

---

### `light_spot` — Spotlight

A cone-shaped light that points in a specific direction. Inherits all keys from `light`, plus:

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `_cone` | integer | `30` | Inner cone angle in degrees — the full-brightness region |
| `_cone2` | integer | `45` | Outer cone angle in degrees — the edge where brightness fades to zero |
| `angles` | angles | `"0 0 0"` | Direction as `"pitch yaw roll"` (e.g. `"-90 0 0"` points straight down) |

---

### `light_sun` — Directional Light

A single directional light that hits everything from the same angle, like sunlight or a distant area light. Its position in the map doesn't matter — only direction.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `angles` | angles | `"-90 0 0"` | Direction as `"pitch yaw roll"` in degrees |
| `_angular_diameter` | float | `0.5` | Angular size of the sun disc in degrees, driving bake-time soft shadows (wider = softer penumbra). Leave blank for the soft default. `0` gives parallel rays and the crispest edge the lightmap allows: a baked (lightmap) shadow edge ramps over about one lightmap texel, so it never shows texel stair-steps. For crisper contact shadows, use a finer lightmap density (worldspawn `_lightmap_density`, or `--lightmap-density`). `_light_size` does not apply to directional lights. Bake-only. |

All shared `light` keys (`light`, `_color`, `_falloff_range`, `delay`, `style`, `_phase`, `brightness_curve`, `color_curve`, `direction_curve`, `period_ms`, `_curve_phase`, `_start_inactive`, `_dynamic`, `_bake_only`, `_animated`) apply. (`_falloff_range` and `_light_size` aside, `light_sun` ignores distance falloff and emitter radius.)

In a level with a sky, the sun comes in through the faces that wear it. See
[Skies](#skies).

---

### `light_area` — Area Light

A glowing surface that lights the room as one soft panel: a ceiling skylight, a light table, a strip light. A grid of point lights leaves hot spots on nearby walls and costs bake time per copy; an area light lights evenly, and its shadows soften the way a large panel's do.

**Building one:**

1. Build the fixture from brushes, for example a concrete frame and a glass pane.
2. Paint the faces that should give off light with a texture that has an `_e` map (see [Emissive Maps](#emissive-maps)). Paint the rest with ordinary textures.
3. Select every brush of the fixture and tie them to `light_area` (**Entity > Tie to Entity**, or `T`).

**How it behaves:**

- **Only the glowing faces emit.** A side emits when its texture has an `_e` map and it is visible. A face half buried in a wall, or covered by another brush, emits from its visible part only. Overlapping glowing brushes emit their shared area once, and a panel built from four brushes lights the room exactly as one brush would.
- **One-sided.** Each glowing face emits from its front only. A surface level with the face or behind it gets no light from it, including the fixture's own faces.
- **The brushes are solid world.** They block movement and cast shadows like worldspawn brushes, so a frame shades the room as a real frame would, and one glowing face can shade another of the same light. A brush wearing a fence or glass texture casts none; its holes do not dim the light its `_e` faces give.
- **At least one glowing face.** A `light_area` with no visible `_e` face stops the compile, naming the entity. Slivers too thin to matter do not count.
- **Brightness is per area.** A bigger panel gives more light. Far from a 1 m² panel (about 40 × 40 units), on its axis, `light 300` matches a `light 300` point light with `delay 2`; close in, the panel is dimmer and softer, which is the point.
- **Reach is worked out for you.** The light fades smoothly to nothing at a distance set by its brightness and size, with no visible edge: a 1 m² panel at `light 300` reaches about 16 m (630 units). Double `light` and it reaches about 1.4 times as far. Set `_falloff_range` to choose the reach yourself, measured from the panel.
- **Always baked.** It lights the lightmap, the indirect lighting, characters and movers, and its light bounces like any static light's (see Bounce fill above). There is no dynamic area light.
- **Diffuse only.** An area light draws no specular highlight and casts no real-time shadow from characters or movers; they are lit by its baked light.

**The glow.** Every glowing face draws its `_e` colour × `_glow` × `_color`. A white pane on a red light glows red. `_glow` is separate from `light`, so a dim glow can pair with strong light, or the reverse. The texture's `materials.toml` strength does not apply to these faces, and the glow shows even on a texture whose strength is `0`. No [`emissive_volume`](#emissive-volumes) reaches them: they glow with their light. When a script animates the light, the faces brighten, dim and change colour with the room, on the same frame.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `light` | integer | `300` | Brightness per square metre of glowing face. `0` lights nothing, but the faces still glow and follow the light; a negative value stops the compile. |
| `_color` | RGB | `255 255 255` | Colour of its light and of its faces' glow. |
| `_falloff_range` | integer | worked out | Reach in map units, measured from the panel. Leave blank to have the compiler work it out from brightness and size. |
| `_glow` | float | `4` | How brightly the faces glow, independent of `light`. Above `64` reads `64` and warns; a negative value stops the compile. |
| `brightness_curve`, `color_curve`, `period_ms`, `_curve_phase` | curve | — | Custom animation, as on `light` (see Custom animation curves below). `color_curve` needs `_bake_only`, `_animated` or `_start_inactive`. |
| `_animated` | 0/1 | `0` | `1` reserves the animated bake so a mod-wide script can animate the light. A light the map's own script animates is reserved for you. |
| `_start_inactive` | 0/1 | `0` | `1` = the light starts dark, faces and room together, until a script lights it. On an area light this reserves the animated bake by itself. |
| `_bake_only` | 0/1 | `0` | `1` = baked only; no runtime presence, and scripts cannot find it. With `_start_inactive 1` it stops the compile: nothing could ever light it. |
| `_tags` | string | `""` | Space-delimited tags. Scripts find lights by tag. |

**Keys from other lights.** Changing another light to `light_area` in TrenchBroom keeps its keys. These do nothing on an area light, and each warns once, naming the entity and the key: `delay`, `_light_size`, `_phase`, `_angular_diameter`, `carrier`, `_cast_entity_shadows`, `_cone`, `_cone2`, `angle`, `angles`, `mangle`, `target`.

**Keys that stop the compile.** Each names the entity and the key: `_shadow_type sdf`, `direction_curve`, any `style` other than `0` (use `brightness_curve` instead), a negative `light`, and `_bake_only 1` together with `_start_inactive 1`.

**`light 0`.** The light lights nothing, and the compile warns so. Its faces still glow at `_glow` × `_color` and follow the light: they start dark with `_start_inactive 1`, and brighten, dim and change colour when a script animates it. A fade or colour change that runs once and stops leaves them at its last brightness and colour, as it leaves a lit light's room; clearing the animation afterwards, or starting another one, returns them to `_glow` × `_color` first, so a second fade starts from full glow rather than where the first one stopped. Water reflections show them at their average glow, even while the light is dark.

**Scripts** see an area light as a light of type `"Area"`, at the centre of its glowing faces. `pulse`, `fade`, `flicker` and `colorShift` work; `sweep` has no direction to turn and is refused. See [LightComponent](scripting-reference.md#lightcomponent).

**Examples.** The engine's source repository (not the SDK bundle) has two: `content/dev/maps/area-light-panel.map`, a room lit by one ceiling panel, and `content/dev/maps/area-lights-demo.map`, two skylights pulsed by the map's script (`content/dev/scripts/area-lights-demo.ts`). Each panel is a frame brush and a glass brush whose underside alone carries a glowing texture.

---

### Animated Lights

#### Preset styles

The `style` key picks a named flicker or pulse animation from a built-in table. These come straight from classic Quake and feel great for torches, strobes, and fluorescent lights.

| `style` | Name | Cycle length |
|---------|------|-------------|
| 0 | Constant (no animation) | — |
| 1 | Flicker | 2.3 s |
| 2 | Slow strong pulse | 5.0 s |
| 3 | Candle (first variety) | 3.3 s |
| 4 | Fast strobe | 1.2 s |
| 5 | Gentle pulse | 3.3 s |
| 6 | Flicker (second variety) | 1.7 s |
| 7 | Candle (second variety) | 2.7 s |
| 8 | Candle (third variety) | 4.1 s |
| 9 | Slow strobe | 1.6 s |
| 10 | Fluorescent flicker | 2.4 s |
| 11 | Slow pulse, no black | 3.7 s |

Use `_phase` to desync lights that share the same style. For example, two `style 1` flicker lights with `_phase 0.0` and `_phase 0.5` will be out of sync by half a cycle.

#### Custom animation curves

If the presets aren't enough, you can author your own timing using keyframes. Each keyframe is `time_ms:value` separated by spaces. The compiler resamples them into a smooth curve using Catmull-Rom interpolation.

**Example — a 1-second fade in/out:**
```
brightness_curve "0:0.1 500:1.0 1000:0.1"
period_ms "1000"
```

**Example — color shift (bake_only or animated static lights only):**
```
color_curve "0:255 0 0  500:255 255 255  1000:255 0 0"
period_ms "1000"
```

Use `_curve_phase` to offset curve-animated lights from each other, same as `_phase` works for style presets.

If you set both `brightness_curve` and `style`, the curve wins and `style` is ignored (you'll see a warning in the compiler output).

---

## Fog Volumes

Fog is volumetric: the engine marches a ray through each fog region and adds in-scattered light along the way. Three entities place fog, and they share most of their keys.

| Entity | Kind | Shape | Use it for |
|--------|------|-------|-----------|
| `fog_volume` | brush | Ellipsoid (axis-aligned brush) or the brush's own convex hull (any other brush) | Rooms, corridors, large or oddly shaped regions |
| `fog_lamp` | point | Sphere | A halo around a light, a puff of smoke |
| `fog_tube` | point | Capsule, with a tilt | Strip lights, beams, steam from a pipe |

**Sixteen fog entities per map, all three types combined.** The compiler skips any beyond the sixteenth and logs a warning naming the entity type. Entities are counted in the order they appear in the `.map` file.

Fog has no color key. Its color comes from the level's baked lighting. To shift the hue, use `tint` (see the Appearance table below).

### Placing a `fog_volume`

1. Draw a convex brush covering the area you want to fog.
2. Select it and use **Entity > Tie to Entity** (or press `T`) to bind it to `fog_volume`.
3. Set properties in the Entity Inspector. Only the brush's shape matters; the texture on its faces does not.

The compiler picks the fog's shape from the brush's faces:

| Brush | Fog shape | Keys that apply |
|-------|-----------|-----------------|
| **Axis-aligned.** Every face normal points along ±X, ±Y, or ±Z (a box, within about 1°). | An ellipsoid inscribed in the brush's bounding box. Dense in the middle, fading toward the surface. | `falloff`. `edge_softness` is ignored. |
| **Anything else.** Any face is tilted. | The brush's own convex volume, with a hard or softened boundary at each face. | `edge_softness`. `falloff` is ignored. |

An axis-aligned `fog_volume` may own several brushes; their bounding boxes are merged into one. A tilted one must own exactly one brush and at most 16 faces, or the compiler stops with an error. To fog a space with a compound shape, use several `fog_volume` entities.

For a plain sphere or capsule, `fog_lamp` and `fog_tube` are easier to place and come with tuned defaults.

### Placing a `fog_lamp` or `fog_tube`

Place the point entity where you want the fog centered. `radius` (and `height` for a tube) size it, in map units. TrenchBroom shows a unit-sized model scaled to match.

A `fog_tube` is a capsule along its local up axis. `yaw` turns it around the vertical axis first; `pitch` then tilts it around the resulting horizontal axis. Both are in degrees. With both at `0` the tube stands upright.

The engine bounds each point-entity volume by an axis-aligned box that encloses the shape, and the fade is measured inside that box. A `fog_lamp` with `radial_falloff` above `0` fades to nothing at the sphere's surface. A `fog_tube` is an approximation: its fade is measured to the corner of its bounding box, so density at the box faces is not zero and a tilted tube can look boxy. Raise `radial_falloff` to hide the box.

### Keys

Keys you do not set take the defaults below. A value that cannot be read as a number is silently replaced by the default, so check the compiler log if a key seems to have no effect.

#### Density and shape

| Key | Entities | Type | Default | Range | What it does |
|-----|----------|------|---------|-------|--------------|
| `density` | all | float | `0.5` (`fog_tube`: `0.3`) | `0` and up | How opaque the fog is. `0` is invisible; values above `1` are very heavy. |
| `falloff` | `fog_volume` (axis-aligned) | float | `2.0` | `0` and up | Fade exponent from the center to the surface. `0` = uniform density with a hard edge; higher = denser core, softer edge. |
| `radial_falloff` | `fog_lamp`, `fog_tube` | float | `2.0` (`fog_tube`: `1.5`) | `0` and up | Same exponent as `falloff`, for the point entities. `0` fills the whole bounding box evenly. |
| `edge_softness` | `fog_volume` (tilted) | float | `1.0` | `0` and up | Width of the fade band just inside each face, in **meters** (1 m ≈ 39 map units). `0` = hard cutoff at the face. |
| `radius` | `fog_lamp`, `fog_tube` | float | `64` (`fog_tube`: `32`) | above `0` | Sphere or capsule radius, in map units. Zero or negative is a compile error. |
| `height` | `fog_tube` | float | `128` | above `0` | Capsule length tip to tip, in map units. Zero or negative is a compile error. |
| `pitch` | `fog_tube` | float | `0` | any | Tilt, in degrees, around the horizontal axis after yaw. |
| `yaw` | `fog_tube` | float | `0` | any | Turn, in degrees, around the vertical axis. |

#### Light and scatter

| Key | Entities | Type | Default | Range | What it does |
|-----|----------|------|---------|-------|--------------|
| `glow` | all | float | `0.6` | `0`–`1` | How much the fog lights up near light sources. `0` = the fog still blocks the view but takes no light, so it stays dark even under bright lights; `1` = it picks up the full light color. Raise for misty glow, lower for thick opaque smoke. |
| `light_range` | all | float | `1.0` | above `0` | Scales how far dynamic lights reach inside this fog. `1.0` = same reach as open air, `2.0` = double, `0.5` = half. Zero or negative is raised to `0.001` with a warning. |
| `scatter_bias` | all | float | `0` | `0`–`100` | Makes the fog brighten when you look toward baked light. `0` = flat haze, `100` = strongest directional glow. Out-of-range values clamp, with a warning. |
| `ambient_scatter` | all | float | `1.0` | `0`–`1` | How much baked ambient light shows in the fog. `0` = only dynamic lights show, `1` = full ambient. Out-of-range values clamp, with a warning. |
| `min_brightness` | all | float | `0.0` | `0` and up | A floor on the fog's scattered light, so it stays at least this bright in unlit areas. `0` = no floor. The floor is applied before `tint`, so it takes the fog's color. |

#### Appearance

| Key | Type | Default | Range | What it does |
|-----|------|---------|-------|--------------|
| `tint` | color | `255 255 255` | `0`–`255` per channel | Multiplies the scattered light color. White = no change. A value that is not three whole numbers in range falls back to white. |
| `saturation` | float | `1.0` | `0` and up | `0` = greyscale, `1` = natural, above `1` = boosted. Applied before `tint`. |

#### Scripting

| Key | Entities | Type | Default | What it does |
|-----|----------|------|---------|--------------|
| `_tags` | all | string | `""` | Space-delimited tags. Scripts find fog by tag. Not visible in-game. |

### Changing fog from scripts

Scripts reach fog by tag and can change `density`, `glow`, `edge_softness`, `falloff` (the value of `falloff` or `radial_falloff`, whichever the entity uses), `tint`, `saturation`, `min_brightness`, and `light_range` while the level runs. The shape, `scatter_bias`, and `ambient_scatter` are baked at compile time and cannot change. Scripts name these fields in camelCase (`edgeSoftness`, `minBrightness`, `lightRange`). Ranges and clamping are in the [`FogVolumeComponent` reference](scripting-reference.md#fogvolumecomponent).

Changing `edge_softness` on an axis-aligned `fog_volume` or on a point entity does nothing visible, and neither does changing `falloff` on a tilted `fog_volume`; the shape ignores that value.

### How overlapping fog combines

Fog entities may overlap freely.

- **Densities add.** Two volumes in the same space are denser together than either alone. Use this for layered effects, such as ground mist under a higher haze.
- **Glow takes the highest value** among the overlapping volumes.
- **Everything else is a density-weighted average** at each point: `tint`, `saturation`, `min_brightness`, `light_range`, `scatter_bias`, and `ambient_scatter`. A thin volume overlapping a thick one barely changes the thick one's color.

### Fog Resolution — `fog_pixel_scale`

The fog pass renders at reduced resolution for performance and to keep the chunky pixelated look. A `worldspawn` key sets the scale for every fog volume in the map:

| Key | Type | Default | Range | What it does |
|-----|------|---------|-------|--------------|
| `fog_pixel_scale` | integer | `4` | `1`–`8` | Downscale factor for the fog render target. `1` = full resolution, `4` = quarter resolution, `8` = coarsest. Coarser is faster but blockier near edges. Values above `8` clamp to `8`; `0`, negative, or unset use `4`. |

Set it on the `worldspawn` entity, not on individual fog entities.

### Tips

- **Let the lighting color the fog.** Fog takes its color from the baked lighting around it. Leave `tint` white and nudge it only to shift the hue.
- **Soften the box.** A rectangular `fog_volume` is an ellipsoid already, so raise `falloff` to make the core denser and the edge fainter. For a `fog_lamp` or `fog_tube`, raise `radial_falloff` toward `2`–`3`.
- **Thick smoke versus misty glow.** Thick opaque smoke: high `density`, low `glow`. Misty glow around lights: moderate `density`, high `glow`.
- **Fog in the dark.** Set `min_brightness` to give fog a faint visible body in unlit rooms.
- **Keep volumes inside the space you mean them for.** Walls do not stop fog; it fills its whole volume. A volume that crosses a wall also fogs the space on the other side.
- **Mind the sixteen-entity cap.** A few well-placed large volumes beat many small ones.

---

## Emissive Volumes

An `emissive_volume` brush scales and tints the glow of the faces inside it, and gives scripts a handle to pulse, fade, flicker, dim or recolour that glow. It works on faces whose texture already glows: one with an `_e` map (see [Emissive Maps](#emissive-maps)). Its brushes never render, collide or bake.

### Placing an `emissive_volume`

1. Draw a brush around the glowing faces: a thin slab over a sign's face is enough.
2. Tie it to `emissive_volume` (**Entity > Tie to Entity**, or `T`). An entity may own several brushes.
3. Set its keys. Only the brush's shape matters; its texture does not.

Membership is decided per final face: each piece of world surface the compiler produces joins the volume whose brush holds that piece's centre. A face lying in the plane of a volume brush's side counts as inside, so a slab flush on a wall catches the wall's faces too; keep the slab clear of faces you do not mean.

- **Split faces:** the compiler cuts a brush side where other brushes and room boundaries meet it. A glowing brush side that spans two volumes splits between them, each piece following the volume around it. The later cuts for the lightmap atlas never split a face's membership.
- **Overlaps:** a face inside several volumes belongs to the smallest (by brush volume); two of the same size go to the later one in the map. A volume nested inside another keeps its faces whichever comes first.
- **A volume with no glowing face warns**, naming the entity, including one a smaller volume has emptied. It still compiles, and scripts can still address it.
- **At most 256 volumes per map.** The 257th stops the compile, naming the count.
- **Every world face needs a triangle once a volume holds a face.** A degenerate brush anywhere in the map, one with a face the compiler cannot draw, then stops the compile, naming a volume, the face's texture and its brush. Remove or rebuild that brush; with no volume holding faces, the map compiles as before.
- **Static world faces only.** Movers and fluids glow at their texture strength alone; a volume never reaches them, nor models.
- **Not area-light faces.** A [`light_area`](#light_area--area-light)'s glowing faces glow with their light, so a volume never claims them, even a smaller one nested around them. A volume holding only area-light faces warns as empty.

### Keys

| Key | Type | Default | What it does |
|-----|------|---------|--------------|
| `emissive_min` | float | `0` | The glow multiplier at scripted brightness `0`. |
| `emissive_max` | float | `1` | The glow multiplier at scripted brightness `1`, and with no script. |
| `emissive_color` | color | `255 255 255` | Tints the glow. Each channel is read as linear, `0`–`255`. |
| `_tags` | string | `""` | Space-delimited tags. Scripts find volumes by tag. |

A face's glow is its texture's `_e` colour × its texture strength × (`emissive_min` + brightness × (`emissive_max` − `emissive_min`)) × `emissive_color`. Brightness is a script's value in `0`–`1`; it is `1` until a script writes one, so an unscripted volume glows at `emissive_max` in `emissive_color`. A volume at the defaults changes nothing.

Bad keys never stop the compile; each warns, naming the key. A negative value reads `0`, a value that is not a number reads its default, and a value above `64` reads `64`. Then a minimum above the maximum swaps with it. A malformed `emissive_color` reads white.

### Changing glow from scripts

Scripts own brightness and colour; the map owns the range. `getMapEntities("emissive", { tag })` returns each volume, whose `pulse`, `fade` and `flicker` animate brightness in `0`–`1`, unlike lights and fog, whose methods take absolute values. `setEmissiveBrightness` holds a brightness and stops any running animation; `setEmissiveColor` recolours without touching brightness or its animation. No script can push a face past `emissive_max` or tint it brighter than white. See [Emissive primitives](scripting-reference.md#emissive-primitives).

Reflections capture each volume's unscripted look: its faces at `emissive_max` in `emissive_color`. A script that dims a sign does not dim its reflection.

---

## Particle Emitters

A `billboard_emitter` throws a particle effect your mod's scripts declare with
`defineParticles`: smoke from a vent, sparks from a broken cable, embers over a fire.
The effect holds the look, the rate and the motion. The map says which effect, where,
which way up and how much.

| Key | Type | Default | What it does |
|-----|------|---------|--------------|
| `particles` | string | `""` | The effect's name, as `defineParticles` gives it. Empty draws nothing. |
| `rate_scale` | float | `1` | Multiplies the effect's rates, up to 1000 times. `0` is stopped until a script starts it. |
| `angles` | angles | `0 0 0` | Turns the emitter. Particles leave by the entity's top, so roll it 90 to blow sideways. |
| `_tags` | string | `""` | Space-delimited tags, for a reaction's `setEmitterRate`. |

At level load the log warns of an emitter that names no effect, or one no script
declares, with its place in the map. It also names each key left from before effects,
such as `rate` or `sprite`, and none of them does anything.

The effect's name is not checked when the map compiles, and changing an effect needs
no rebuild. [Particle effects](particles.md) shows how to write one.

---

## Environment Volumes: Fluids, Gravity and Push

Three non-solid brush entities change what a region does to the player:

| Entity | Key | Use it for |
|--------|-----|-----------|
| `fluid_volume` | `fluid` | Water, sludge or any other fluid to swim in. A pool, a channel, a block of water floating in mid-air. |
| `gravity_volume` | `gravity` | A region with its own gravity: a low-gravity room, a weightless chamber. |
| `push_volume` | `push` | A steady force in any direction: an updraft, a wind, a current. |

Each also takes `priority` (see How overlapping volumes combine).

### Placing a volume

1. Draw a convex brush covering the region.
2. Select it and use **Entity > Tie to Entity** (or press `T`) to bind it to the volume entity.
3. Set its key in the Entity Inspector.

Each brush is one convex piece of the volume. One entity may own several brushes, and together they make one volume. Volumes may be any convex shape, at any height: a fluid block can float in mid-air with nothing under it.

**Volumes are never solid.** They draw nothing except a fluid's surface, never block movement or shots, never seal the map, and change nothing about lighting, visibility or navigation. A volume that crosses a wall works on both sides of it, so keep each volume inside the space you mean it for. For an invisible wall, use a [`blocking_volume`](#invisible-walls-blocking-volumes).

**Volumes cannot move.** They are baked into the level when it compiles. A volume cannot be part of a `kinematic_mover`, and scripts cannot move, switch off or retune one.

### Keys

| Key | Entity | Type | Default | What it does |
|-----|--------|------|---------|--------------|
| `fluid` | `fluid_volume` | string | **required** | The name of a fluid your mod declares with `defineFluid`, such as `water`. The mod's declaration sets how thick the fluid is, the screen tint and sound muffling while your view is inside, the surface opacity, how strongly the surface reflects (`surfaceReflectivity`), and the splash sounds (see [Fluids and swimming](scripting-reference.md#fluids-and-swimming)). A name the mod does not declare loads as dry, with a warning naming the entity and the fluid. |
| `gravity` | `gravity_volume` | float | **required** | Gravity inside the volume, in **m/s²**, signed like worldspawn `initialGravity`: negative pulls down. `-20.32` is the level default, `-6` is low gravity, `0` is weightless, and a positive value pulls up. It replaces the level's gravity inside the volume. A script's `setGravity` changes the level's gravity everywhere else, never inside a gravity volume, and `getGravity` returns the level's gravity even inside one. |
| `push` | `push_volume` | three floats | **required** | An acceleration in **m/s²**, in map axes (X, Y, Z, with Z up, as TrenchBroom shows them). `0 0 25` is an updraft, `8 0 0` a wind toward +X, `0 6 0` a current toward +Y. A push never changes which way is down. |
| `force` | `push_volume` | float | `1` | How hard the push shoves the player, who feels `push` × `force`. `push` keeps its direction and look: a current's surface drifts, and particles flow, the same at any force. `0` makes a decorative current that pushes nothing; above `1` shoves harder than it looks. Any finite number from `0` up. |
| `priority` | all three | integer | `0` | Which volume wins where volumes that set the same key overlap. Higher wins. |

`gravity` and `push` are in metres per second squared, not map units. The level default is −20.32 m/s², about twice Earth's 9.81: shooter jumps use exaggerated gravity so they land quickly.

A blank `fluid`, `gravity` or `push`, a `gravity` with more than one number, a `push` without exactly three numbers, a negative, infinite or non-numeric `force`, or a volume entity with no brush fails the build, and the error names the entity.

### How overlapping volumes combine

Volumes may overlap freely. Each key resolves on its own, among the volumes that set it:

1. The highest `priority` wins.
2. On a tie, the smallest volume wins. Size is the total volume of the entity's brushes. A pool inside a room needs no priority to win over the room.
3. On an exact tie, the entity that comes first in the `.map` file wins.

Where no volume sets a key, the level's own value applies: worldspawn `initialGravity` (or whatever a script last set with `setGravity`), no push, and no fluid.

Because each key resolves separately, volumes that set different keys combine. A water pool inside a low-gravity room is wet, and it has low gravity. Gravity and push apply at the player's position. A fluid applies wherever it covers part of the player's body from feet to head, and how deep the player is counts only the winning fluid's brushes.

Push is one winner, never a sum, and `force` goes with its winning push: where volumes overlap, the player feels the winning volume's `push` × its own `force`, never a mix of two volumes. That gives you two patterns:

- **A calm pocket.** Put a `push_volume` with `push` `0 0 0` inside a wind, at a higher `priority`. Nothing pushes inside the pocket.
- **Lift and drift together.** A shaft that should both lift and drift sideways is one `push_volume` carrying the combined vector, such as `4 0 15`.

A brush that needs several keys is several entities on the same brush shape. A current is a `fluid_volume` with a matching `push_volume` on top of it; a swimmer in it drifts with the push, and the fluid's surface drifts with it, at the speed the push alone carries a swimmer at `force` 1. A bending river is one `fluid_volume` under several `push_volume` entities, one per stretch: a push is one vector per entity, so each stretch needs its own, and the surface drifts along each, exactly where its push is. The surface drifts only where the push holds the water 2 mm below the surface: a current must reach within 2 mm of the waterline, and a push from above must dip at least 2 mm into the water. A current sunk wholly beneath the waterline carries swimmers but leaves the surface still, and a push whose bottom rests on the waterline, such as a wind over the water, moves no water. A vertical push (an updraft or a down-current) has nothing along a level surface, so the surface looks still from above.

### What the player feels

- **Fluids.** A player whose descriptor has a `movement.swim` block swims once deep enough, and can jump out from the surface. A player without one walks along the bottom.
- **Gravity.** The player falls, jumps and swims under the volume's gravity. Leaving the volume brings the level's gravity back at once.
- **Push.** The player feels `push` × `force`: `force` `0` pushes nothing, and the lift-off and the steady drift scale with it. The terminal speed below is the player's own and does not change with `force`. A sideways push makes a standing player drift at a steady speed, and walls stop the drift. Airborne, the drift carries on after leaving the volume until you land. An upward push stronger than gravity lifts a standing player off the ground, and the rise levels off at the player's terminal fall speed. A weaker upward push only makes jumps floatier.

Enemies take only a volume's gravity, and only when it pulls down: in a volume whose gravity pulls up, an enemy behaves as if weightless. Enemies ignore push, do not swim, and walk along the bottom of a fluid. Projectiles are not affected by any volume.

### Fluid surfaces

The compiler draws a fluid's surface from its brush faces, using each face's texture. The surface is translucent and visible from both above and below. It moves in whole texels on its texture's own grid, so a fluid has the grain of a wall at the same texture scale: still water shimmers and rings, and a current drifts the way it pushes. Scale the texture down for finer water.

- A face flush against solid world draws nothing, so a pool sunk into the floor shows only its top. A face partly against solid world draws only its open part. A see-through brush hides no water: a face flush against a glass tank wall draws.
- A face shared by two brushes of the same `fluid_volume` draws nothing.
- **Build one pool as one entity.** A pool made from two `fluid_volume` entities draws a surface where they meet. Give one entity several brushes instead.

### Fluid reflections

Every up-facing fluid surface reflects the room around it, with no authoring: after a rebuild the compiler derives a reflection probe for each pool, fitted to the room the pool sees. A pool sunk below the floor reflects the room, not the pit. How strongly a fluid reflects is its declaration's `surfaceReflectivity` (see [Fluids and swimming](scripting-reference.md#fluids-and-swimming)). Sloped and side faces do not reflect. Seen from below the surface, nothing reflects.

When the fitted box is wrong, draw a `reflection_volume` brush around the room. It is an invisible, compiler-only brush entity: it does not render, collide or change the lighting. It claims glossy floors, walls and ceilings inside it too (see [Glossy reflections](#glossy-reflections)).

| Key | Type | Default | What it does |
|-----|------|---------|--------------|
| `_capture_offset` | two floats | none | Moves the capture point, the spot the room is photographed from, in **map units** on the map's horizontal axes: `32 -16`. It starts in the middle of the lowest water inside the box, 2 mm above the surface. Use it to step clear of a pillar standing in the water there. Its height cannot be moved. For glossy faces the point starts 2 mm in front of the glossy plane, and the offset moves it within that plane: on a wall, only its part along the wall applies. |

- **The box is the reflection's room and its reach.** The reflection projects onto the box's walls, and the box claims the up-facing fluid surfaces inside it. A surface binds the smallest box that contains the centre of its area. On a tie, the entity that comes first in the `.map` file wins. A surface no box claims keeps its derived probe.
- **Offset errors.** An offset with three numbers (the third would be vertical), one that is not two numbers, or one that moves the capture point outside the box fails the build, and the error names the entity.
- **Too many boxes.** Reflection probes stream in as the player moves, so a level can hold more than 256 water probes. The limit applies per place: the water probes the player can see from any one spot, plus those pinned there, must fit within 256. `reflection_volume` boxes past that limit refuse the build. Derived probes past it are dropped with a warning instead, the ones over the least water first. A level built without cell visibility keeps a single limit of 256 probes for the whole level.
- **Keep the camera inside the level.** Reflections load around the spot the camera stands in. A camera outside the level's sealed hull, such as a vista shot looking in from beyond the walls, can show water and glossy faces without their reflections. Wrap a hull around vista and exterior shots, so the camera always stands inside the level.
- **Warnings.** A box with no water inside, or whose water smaller boxes all claim, draws nothing and warns. A capture point inside solid, inside a fluid or outside the level drops its probe with a warning naming the entity. A capture point within 1 cm of a wall moves 1 cm clear of it; it drops with a warning if that move would leave its box or its water, or if walls stand within 1 cm on both sides of it. Derived probes drop the same way, and their water then reflects nothing: draw a `reflection_volume` there. A pillar standing in the water where the capture point would land does not drop it: the point moves onto the water beside the pillar, which then blocks much of the view, so use an offset to step clear. A box holding water at more than one height warns, naming the heights, and captures above the lowest. A capture point that sees less than half of its probe's water warns, naming the probe; the water it cannot see reflects nothing. Move the point with `_capture_offset`, or give the hidden water its own box.

**Small decor near water.** The probe photographs the room from one point, so small brushes near the water, such as pillars, posts, trim, crates and steps, would show there blurred or at the wrong angle. The compiler leaves them out of the probe, and they reflect through screen-space reflections instead, which show them with true parallax. What counts as small scales with the water's width, so a pillar that counts as small beside a lake may not beside a fountain. Walls, floors and ceilings stay in the probe, and so does anything hanging over the water, like a dock or a footbridge, whose underside the reflection shows. A see-through brush, such as a grate or glass, is never in the probe. At reflection quality **Low** there are no screen-space reflections, so left-out decor does not reflect at all.

To force brushes in or out, select them and use **Create Brush Entity → `func_group`**, then set `_reflection_capture` on it. `switch` takes the same key.

| Key | Values | Default | What it does |
|-----|--------|---------|--------------|
| `_reflection_capture` | `auto`, `always`, `never` | `auto` | `auto` follows the rule above. `always` keeps every brush of the entity in the probe; use it when a left-out or `never` brush, such as a short wall between two openings, lets the reflection show what lies behind it, or when the probe's box reaches past a left-out or `never` wall and the reflection shows what lies beyond. `never` leaves the brush out of the probe except where the probe would otherwise see through the level: an outer wall with only the exterior behind it, or a brush buried in solid, still shows its own surface. No value puts a see-through brush in the probe. Any other value warns, naming the entity, and acts as `auto`. |

Worldspawn brushes always follow the rule. A TrenchBroom group or layer cannot carry the key: TrenchBroom drops it when it saves, so the compiler ignores it there with a warning. Use a `func_group` brush entity instead.

**Sharpness.** Each probe takes its picture at 128 × 128 texels by default. `--reflection-probe-tile 256` or `512` sharpens every reflection in the map; each step up costs about four times the compile time and video memory. Iterate at the default and ship sharper: a recipe in `postretro.toml` may name the flag, and `bin/postretro dist` bakes the shipped map at that size (see [docs/distribution.md](distribution.md)). When `prl-build` opens its setup screen, its **Reflection probe tile** field sets the same thing.

### Tips

- **Sink pools into the floor.** Cut a pit into the world brushwork and fill it with the fluid brush. Leave the surface a little below the rim so swimmers can climb out with a jump, or by climbing over the edge when the player descriptor has a `movement.vault` block.
- **Mind the depth.** A player starts swimming only once the fluid covers the share of their body that the player descriptor's `enterDepth` names; at `0.5`, about waist deep. Shallower is wading.
- **Push is acceleration.** `8` is a firm wind; `25` up is enough to lift a player against the default gravity. Start small and tune by feel.
- **Keep volumes clear of walls you don't mean.** Like fog, a volume does not stop at a wall.

---

## Invisible Walls: Blocking Volumes

A `blocking_volume` is an invisible wall for players and enemies. Use it where the level needs an edge you do not want to draw: behind a railing, along a rooftop, across a gap enemies must not cross.

### Placing a `blocking_volume`

1. Draw a brush where the wall should stand. Any convex shape works, and a thin brush stops as well as a thick one.
2. Select it and use **Entity > Tie to Entity** (or press `T`) to bind it to `blocking_volume`. One entity may own several brushes, which act as one wall.
3. Set `blocks` in the Entity Inspector, or leave it blank to stop everyone.

**Run it to the ceiling,** or well above the highest a player can get by jumping and dashing. A player who gets on top of one can stand there and walk over it. A [vault](scripting-reference.md#movementvault) never climbs onto one.

The texture does not matter. TrenchBroom draws the brush see-through, and the game draws nothing.

| Key | Type | Default | What it does |
|-----|------|---------|--------------|
| `blocks` | blank, `players` or `npcs` | blank | Whom it stops. Blank stops players and enemies. `players` lets enemies through. `npcs` stops enemies and any allies, and lets players through. |

Any other value fails the build, and so does an entity with no brush. The error names the entity.

### What it stops

- **Every move.** Walking, jumping, dashing, sliding and knockback all end at it as at a wall. A teleporter never puts a player inside one that stops players; the player stays where they are.
- **Enemy routes.** Enemies walk round one that stops them. If it closes the only way, they have no route. They get no route along its top either, but a floor or walkway you draw above it keeps its routes. A free-standing post narrower than the map's `nav_cell_size` (0.25 m by default, about 10 units) can be missed, as a drawn one can: enemies still bump into it, but do not plan a way round.
- **Dropped items.** An item a player drops never lands past one that stops players. It lands on the near side, or stays in hand when there is no room.
- **Downed enemies, not dead ones.** A downed enemy stays on top of one, and a dead one falls through. If your enemies get up again, lay them down in a `down` life state: a corpse that rises inside a volume is stuck there. See [NPC life states](scripting-reference.md#npc-life-states).

Shots, blasts, melee hits, sight, light and sound all pass as if it were not there.

### What to watch for

- **It does not seal the map.** A gap closed only by a volume still leaks (see [Map Sealing](#map-sealing)).
- **Keep movers out of it.** A mover holds or backs off rather than carry or push someone into one that stops them, as it does at a wall, so a lift or door can stay stuck there. A `crush` mover does not hold, and can carry its riders through. The build warns when a mover's path crosses a volume, whomever it stops.
- **It cannot move or switch off.** It cannot be part of a `kinematic_mover`, and scripts cannot change it. For a barrier that opens, use a door.
- **Keep spawns and arrivals clear.** The build warns when a `player_spawn`, or the point a classic teleporter delivers to, is inside one that stops players. It checks only the teleporter's point, so leave room around it for the player's body.
- **Keep enemies clear.** An enemy placed or spawned inside one that stops it cannot move. The game's log warns, naming the enemy and the spot in TrenchBroom coordinates.
- **Do not lay one over stairs as a ramp.** Players step up stairs without help, and a volume that stops enemies takes their route off the stairs.
- **Co-op.** As with any change to a map, everyone needs the same build of it.

**Draw a wall instead** when players should see what stops them, when it should stop shots or hide something, or when it must seal the map. In the open, give players a visible reason to stop, such as a railing, and stand the volume behind it.

To see the volumes while you play, turn on their outlines (see [Runtime Diagnostics](diagnostics.md)).

---

## Movers

A `kinematic_mover` is a brush entity that slides along a path of `kinematic_waypoint` points, spins, or both: doors, lifts, platforms, carousels. This section covers what a mover does to a player in its way, then to enemies and their corpses, and then to baked lighting.

A mover's `path` names its first waypoint, and each waypoint's `next` names the one after it. To place the same door or lift many times, group it with its waypoints and copy the group: see [Copying a Group](#copying-a-group).

### Pinned players

A mover never presses a player into the world or into another mover, unless its `block_policy` is `crush`. A player is **pinned** when the mover's next move would do that:

- **A rider**, standing on the mover or vaulting onto it, whom the mover would carry into a ceiling, a wall or another mover.
- **Any other player** the mover pushes, with a wall, a door jamb or another mover behind them.

### Block policy

`block_policy` picks what the mover does to a player in its way:

| `block_policy` | Player in its path | Player pinned |
|----------------|--------------------|---------------|
| `displace` (default) | Pushes them along. | Holds, then carries on the tick the player is clear. |
| `stop` | Holds while it touches them, then carries on. | Holds, then carries on. |
| `reverse` | Backs off along its path. | Backs off if its path heads into the player and the way back is clear. Otherwise holds. |
| `crush` | Pushes them along. | Keeps moving and deals `crush_damage` every `crush_interval_ms`. Never yields. |

- **Holding** stops the mover's travel and its spin together.
- **A rider on a `stop` or `reverse` mover** (or just after jumping off it) is not an obstruction to it. A rider the mover would carry into a ceiling, wall or another mover, in any direction, is pinned. A rider may stand right up to a ceiling; a move that would carry them into it pins.
- **`reverse` holds instead of backing off** when the mover has no path to back along, when its spin causes the pin, when the pin is off its heading (such as a player pressed sideways to the path), when it is still at its start, or when backing off would pin someone else.
- **A hold keeps its plan.** A `once` door finishes its run once the player is clear. A mover sent to a path node by a script still goes there. An expiring `auto_close_ms` still sends a held door closed, and the closing door holds for the player the same way.
- **A `reverse` back-off is a new course.** It drops a scripted `goToPathNode` target and heads for the other end.
- **A `once` mover that backs off to its start** ends unstarted: its trigger's `start` runs it again, and a `reverse` command on it at its start sends it out along its path (opens it). An `auto_close_ms` countdown that expires on such a parked mover does nothing.
- **A mover sent home** by `auto_close_ms`, or by a script's `goToPathNode` to its first waypoint, ends unstarted as well, in either move mode. A trigger with `fire_mode` `multiple` opens an auto-closing door every time.
- **Dead players' bodies count.** A body left under a default `once` lift holds it until the body is gone.
- **`crush` never yields**, even at `crush_damage` `0`: then it moves through the player and leaves them inside it, unharmed. It also crushes a rider carried sideways into a wall and a player squeezed between it and another mover.
- **`crush_damage_type`** names the damage type a crusher deals, by the name the mod registers in `defineMod({ damageTypes })`: in TypeScript, the name of its `const` binding. Empty deals the mod's `defaultDamageType`. A name the mod does not register warns once per load and crushes as the default.

The rules above also apply to enemies. The next section lists where an enemy or a corpse differs from a player.

### Enemies and corpses

Enemies treat movers as solid ground and solid walls, as a player does. A rider is carried, a `displace` mover pushes an enemy that is not pinned, and a closed door stops one, whatever textures it wears.

| `block_policy` | Enemy in its path | Enemy pinned | Corpse |
|----------------|-------------------|--------------|--------|
| `displace` | Pushes them clear. | Holds. The enemy steps out of the mover's course, then the mover carries on. | Pushes it along; never holds. |
| `stop` | Holds while it touches them. | Holds. The enemy steps out, then the mover carries on. | Never holds. |
| `reverse` | Backs off along its path. | Backs off if its path heads into the enemy and the way back is clear. Otherwise holds. The enemy steps out of its course. | Never backs off. |
| `crush` | Pushes them along, with no damage. | Keeps moving and damages the enemy. | Keeps moving and keeps damaging it while it is pinned or engulfed. |

- **Only `crush` damages.** No other block policy hurts an enemy or leaves one embedded in the mover while there is a clear spot to move it to.
- **`crush` needs a pin.** A `crush` mover damages an enemy only when it presses the enemy against static geometry or another mover, or when it engulfs the enemy. An enemy carried through open air, or pushed along with open floor ahead of it, takes nothing. Damage continues after the enemy dies.
- **A pinned enemy walks clear.** When a non-`crush` mover pins a living enemy, the engine moves the enemy out of the mover's course, whatever the enemy's behavior is doing, and its behavior resumes once it is clear. An enemy that returns to the doorway afterwards holds the door again, as a player standing there does.
- **No clear spot.** If the enemy has nowhere to go, or does not get out in time, the mover passes through it and leaves it unharmed.
- **A rider never stops its own mover.** An enemy standing on a `stop` or `reverse` mover does not hold it.
- **Corpses ride and never block.** A corpse is an enemy at zero health, or one with a despawn already queued. It falls under gravity, rides lifts and is pushed by movers, but it never stops, backs off or holds a mover, and a pin against it does not hold a mover either. `crush` still damages it. What happens to the corpse is your policy: removal, gibbing or revival.
- **A corpse pinned in a closing door** ends up inside the door or pushed out of it, depending on how thick the door is and what is behind it. A door thinner than a corpse can push it out the far side. Do not rely on a corpse staying in the door.
- **Revived inside a mover.** An enemy that gets up inside a mover is pushed out the first tick the mover would push it, and a mover that still pins it holds as for any living enemy.

#### Gibbing a crushed corpse

A crush hit raises an impact on a living enemy or a corpse alike, so a script can gib what a crusher kills. Give the crusher its own damage type: set `crush_damage_type` to the name your mod registers for it, which is the name of its `const` binding in the script. The script side is in [Gibbing a crushed corpse](scripting-reference.md#gibbing-a-crushed-corpse).

#### Making an enemy crush-immune

An enemy is crush-immune when its health and every defense layer resist the crush damage type at `0`. Declare `resist: { crush: 0 }` on its `health`, and on each entry in `layers`. It takes no damage, and the crusher passes through it rather than stopping. An immune enemy left under a crusher is pushed out on the first tick the crusher no longer pins it. If the crusher engulfs it completely, it stays inside until the crusher moves off. See [Attaching layers to health](scripting-reference.md#attaching-layers-to-health).

#### Slopes in enemy routes

The map records how steep its ground is, and each enemy decides from its own slopes which of it to climb. Changing an enemy's slopes needs no rebuild.

- **A face no taller than a step counts as level.** Curbs, stairs and bevels up to `nav_step_height` never turn an enemy away, however steep. A taller face counts its full angle, even where the compiler cuts it into short pieces.
- **`nav_max_slope` is the map's ceiling**, a `worldspawn` key in degrees, `70` by default. No enemy routes over a steeper face, whatever its own slopes allow. Raise it for an enemy that climbs steeper, or lower it to keep every enemy off steep ground.
- **A ramp joins the floors it touches.** It joins at its foot, its head, and along its sides where they stand within a step of the ground beside them. Leave no lip taller than a step at its foot or head.
- **Give a steep ramp some length.** One whose run, measured flat, is shorter than a nav cell (`nav_cell_size`, 0.25 m by default) can be missed.

#### Doors and lifts in enemy routes

Enemies plan around doors and lifts. This needs data that `prl-build` writes into the map, so **rebuild the map** after you add or change a mover. A map built before this existed loads without door or lift routing and logs one warning asking you to rebuild. On such a map a lift still carries an enemy standing on it, and a door still blocks enemies by collision, but enemies do not route through doors or lifts and do not ride lifts on purpose.

- **A docked door closes a route.** Any mover that is not a spinner and rests at a waypoint gates the route through its doorway, whatever its block policy and textures, but only while it is docked: resting at one of its waypoints, whether in a timed wait, after a finished run, after a `goToPathNode` hold, or never started. Enemies detour around it, or hold if there is no other way. The brain fact `targetReachable` reads `false` while a docked door cuts the only route (see [Doors and `targetReachable`](scripting-reference.md#doors-and-targetreachable)).
- **A mover in motion gates nothing.** A mover stopped between waypoints, or passing a waypoint without waiting there (`wait_ms` of `0`), does not change enemy routes. It affects enemies by collision and block policy alone. A sweeper or crusher that rests at a waypoint gates its route there like a door.
- **A hollow doorway stays open.** Only a door that fills the way an enemy would need blocks the route. A mover with a doorway through it does not.
- **Enemies do not call lifts.** They never press a use control, step on a trigger to start a mover, or open a door. A lift that moves only when a player starts it, or one a script has stopped or parked, is never ridden: enemies plan no ride on it. A lift that never started, or that a script has stopped at a dock, can still be walked across while it is docked flush with both floors.
- **Enemies ride lifts that move on their own.** A `ping_pong` lift that is started, and is not held by a script or an `auto_close_ms` countdown, offers a route between its two ends. An enemy walks onto it while it is docked, stays on through the wait, rides it, and steps off at the far end. The same holds for a room that rises into place. A lift must also rest at each stop to be ridden: a `wait_ms` of 34 or more (the threshold is two fixed ticks, about 33.33 ms), or a `Once` mode that ends each leg docked. A started lift with a shorter wait, such as `wait_ms 33`, never docks long enough to be ridden and is plain ground to enemies: they are carried on it but never ride it or plan a route through it. A lift is routed and ridden only if the map bakes a link for it: at a dock, the deck must sit within the agent's step height of the landing floor, and its edge must lie within the agent radius plus about two and a half nav cells of the landing. A lift docked lower or further away than that gets no link, so enemies neither route over it nor ride it. An enemy riding a lift does not walk off it mid-shaft, and a lift that leaves before an enemy steps on does not draw it into the shaft.
- **Spinners get no routes.** A mover with a spin axis set, even one only a script spins, gives enemies no door or lift route, because it has no single pose to plan around. Collision and block policy still apply to it.

A closed opaque door stops an enemy's movement, its line of sight and its shots. It also stops players' shots and blasts, for the host and every connected player alike. An open gap lets all of them through. A see-through door stops movement, and its textures decide the rest.

### See-through movers

A mover brush that wears a cutout or glass texture on any side is see-through, as a world brush is (see [Fences, Grates and Glass](#fences-grates-and-glass)). A gate, a portcullis, a grate lift and a sliding glass door are all built this way, with no key to set. At rest and in motion, such a brush:

- **Draws by its class.** A cutout texture's holes are cut away, and a glass texture blends over what is behind it.
- **Passes shots and sight by its class.** Both pass a cutout texture. Glass stops shots and lets enemies see through it. The `shots` and `sight` keys change either rule, as on a world brush.
- **Seals no doorway, hides no room and blocks no light,** its opaque sides included. The room behind a shut gate still draws, light passes the gate as if it were not there, and it casts no shadow.
- **Stops every body.** Movement stops at every class, and a docked gate closes an enemy's route as any door does.

**Each brush of a mover is judged alone.** So an opaque frame around a glass or cutout panel works: build the frame from brushes of its own, opaque on every side. They stop shots, sight and light, and the panel follows its own class. A door seals its doorway only where its opaque brushes alone cover it.

**A mover's brushes hide none of each other's faces,** unlike [world brushes](#fences-grates-and-glass): where they touch or overlap, their faces still draw. So build a door's pane as one brush, and keep no two faces that point the same way on top of each other in one plane.

**A projectile passes a gate only where it meets faces that pass shots.** An opaque-textured side stops shots even on a see-through brush, so a wide projectile that touches a gate's opaque trim stops there.

### Blocked event and sound

`blocked_event` names a reaction to fire, and `blocked_sound` a sound to play, when the mover first reacts: a `stop` or `reverse` mover meeting a player or enemy on its heading, or any non-`crush` mover first holding or backing off for a pinned player. A hold fires once for as long as it lasts, even if its cause changes from a contact to a pin. Once the hold ends (a script stops the mover, it finishes its run, or the player moves clear), the next one fires again.

- A `reverse` mover fires on every back-off, since a back-off is not a hold. A ping-pong `reverse` mover that keeps meeting a player fires each time.
- A script command that restarts a `stop` mover held by an unpinned contact (a `blocked_event` reaction calling `start()`) fires the event again on the next tick. A mover held for a pinned player does not.

### Choosing a response

Outside `crush`, the engine guarantees only that a mover never leaves a player stuck inside it or the world. How the mover responds is yours to author:

- **Wait for the player.** The default: `displace` holds, then carries on.
- **Back off.** Use `reverse`.
- **Anything a script can do.** Name a reaction in `blocked_event`. It can run the door's `reverse()` to back it off the player, play a sound or show a message. A command never moves a held mover into the player: a course back into them holds again.
- **Close no matter what.** Use `crush`.

**Co-op.** Any player can hold a default door open by standing in it. A door that must close, such as one sealing an arena, needs `crush`. On a remote player's screen a held mover may move for a moment, then settle back where the host holds it.

**Headroom.** A lift whose rider is too tall for the gap above its stop just waits, with the rider under the ceiling. A rider who crouches or steps off lets it carry on. The first time a mover holds or backs off for a pinned rider (a rider carried sideways into a wall included), the engine logs one `[Mover]` warning giving the mover's numeric id and its current position in TrenchBroom coordinates; it does not repeat for that mover until the level loads again. Raise the ceiling, lower the stop, or use `crush`.

### Lighting

A mover changes the baked lighting around it as it travels. The compiler bakes what each mover does to the level's baked light with the mover at a series of **poses** along its path: one at each end, its first and last waypoint, and more between them, about one probe spacing apart. As the mover travels, the engine blends between the two poses either side of it. Close an opaque door and the light that spilled through the doorway fades out, the dark room behind it stays dark, and a character behind the door goes dark. Open it again and the light ramps back in with the door's travel. Raising a room out of the floor works the same way: its interior stops taking the arena's light as its walls rise.

What follows the mover:

- Baked light from static and animated lights on characters, props and the mover's own faces.
- Bounced light from static lights, on every surface, on fog and on water.
- How the lighting sees past the mover, so light no longer leaks through a closed opaque door.

What does not, yet:

- Lightmaps on static walls and floors. A character on the floor behind a closed sliding wall goes dark, but the lightmapped floor under them stays lit by the same light.
- Bounced light from animated lights.
- Water reflections, which show the level with every mover absent: a pool behind a closed door still mirrors the lit doorway.
- Exact lighting between poses. Between two poses the lighting blends, so a change the mover makes spreads over about one pose spacing of travel. A mover that stops partway along its path shows the blend of the poses either side, not a bake at that exact spot.
- Spinning. A mover with a `spin_axis` changes no lighting.

A mover brush that wears a cutout or glass texture changes no lighting either, by design: light passes a shut gate or glass door (see [See-through movers](#see-through-movers)).

Movers in co-op light the same on every machine, with nothing extra sent over the network. A mover that changes no lighting adds nothing to the compiled map. **Rebuild the map** after you change a mover, its path or the level around it.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `light_ramp_start` | float | `0` | Fraction of the path, from `0` (first waypoint) to `1` (last waypoint), where the lighting starts to change. Until the mover passes it, the first waypoint's lighting holds. |
| `light_ramp_end` | float | `1` | Fraction of the path where the lighting finishes changing. Past it, the last waypoint's lighting holds. Must be greater than `light_ramp_start`. |
| `light_bounces` | integer | every bounce | How many bounces of static light the compiler re-bakes with this mover in place. `0` re-bakes no bounce. Leave it off to re-bake every bounce the level bakes; a larger number does the same. `--bake-fidelity low` re-bakes at most `1`. |
| `light_poses` | integer | automatic: one per probe spacing (2 to 16), plus geometry poses where the mover meets each probe | How many evenly spaced poses the compiler bakes along the path, counting both ends. `2` bakes only the two ends. Leave it off and the compiler places poses itself, including geometry poses wherever the mover's brushes reach a probe; a number you set places exactly that many evenly spaced poses and no geometry poses, and may go past 16. A pose that would park a face or seam of the mover right where it crosses a lighting probe moves the least distance needed to clear it. A face that runs along a row of probes, just off them, gets a warning instead (see **A face running along probes** below). |

**How many poses.** Without `light_poses`, a mover bakes one even pose per probe spacing of path length, plus one: ⌈L ÷ s⌉ + 1, where L is the length of its whole path and s is the level's probe spacing (`--sh-probe-spacing`, 1 m by default; 1 m is about 39 map units). It bakes at least 2 and at most 16 even poses. A door that slides 128 units (about 3.25 m) bakes 5 even poses at the default spacing. The poses sit evenly by distance along the path, wherever its middle waypoints fall, and the ends always sit on the first and last waypoint. A path with no length bakes its two ends, both in the same place.

It then adds poses where the lighting changes sharply. The bake treats a probe as enclosed while the mover's opaque brushes fully contain it. Wherever the mover starts or stops enclosing a probe, the compiler adds a pose just outside and one just inside that point of travel, so a surface the mover carries past a probe changes its lighting as the surface passes, not spread over the whole step between even poses. These extra poses where the mover meets probes are its **geometry poses**. A slab that moves straight through a row of probes adds about four geometry poses per row it crosses. Geometry poses are never cut to fit a count, and the Build Summary shows each mover's even and geometry counts. An even pose that lands right beside a geometry pose merges into it, so the Build Summary's even count can be lower than ⌈L ÷ s⌉ + 1. Their cost counts against `--working-set-max-size` like any other pose.

A path that would need more than 16 even poses bakes 16, spread over the whole trip further apart, so its lighting changes blend over more travel. The compiler warns, naming the mover, how far apart its poses ended up and `light_poses`. Set `light_poses` to choose the count yourself: higher for a long lift whose lighting you want to follow closely, or `2` for a mover whose lighting only matters at its ends. A count you set turns off the geometry poses, so it trades lighting accuracy for bake time. More poses cost bake time. Where a pose adds nothing over the blend of the poses either side of it, the compiler leaves most of it out of the compiled map, so poses over steady lighting cost little space.

`light_poses` must be a whole number, `2` or more; `0`, `1`, a negative, fractional or non-numeric value stops the build with an error naming the mover. So does a count past 16777217, the most poses a path can tell apart. If the poses of every mover with `light_poses` set together need more memory than `--working-set-max-size` allows, the build stops too, naming those movers, the largest first. Once the compiler has placed every mover's poses, geometry poses included, it checks them all together the same way. The compiler never bakes fewer poses than you set. To return to the automatic count, remove the key or leave its value empty.

**A face running along probes.** When a face of a mover runs within a few millimetres of a row of lighting probes without passing through them, such as a sliding wall whose front slides just in front of a probe layer, the compiler warns once for that mover. Poses along that stretch bake part of the mover's solid into those probes, whether you set `light_poses` or not, and the compiler leaves them where they are. The warning names the mover, how many probes the face runs along, the nearest one's position and its distance from the face, and the stretch of the path. Move that face off the probe layer, either way, by at least the distance the warning gives (about 3 mm, an eighth of a map unit; one map unit is plenty). The position is in engine metres, with y up: in map units, x is −z ÷ 0.0254, y is −x ÷ 0.0254 and z is y ÷ 0.0254.

**Shaping the ramp.** Most movers need no ramp: the poses already place each change where it happens along the path. The ramp overrides that. Until the mover passes `light_ramp_start`, the first waypoint's lighting holds, whatever the poses there would show. Past `light_ramp_end`, the last waypoint's lighting holds. Between the two, the lighting runs from the first waypoint's through the poses baked inside that stretch to the last waypoint's. A mover whose first-waypoint lighting should hold until late in its travel might use `light_ramp_start` `0.8`. The ramp measures distance along the whole path. Both keys must lie between `0` and `1`, with the start below the end. Anything else, or a value that is not a number, stops the build with an error naming the mover.

**Bake cost.** Re-baking bounced light is the expensive part. At `high` fidelity (below), each end of each mover's path costs about as much as baking the level's whole bounced lighting once, however small the mover. Each pose between the ends re-bakes only the region around the mover's path, so it costs less than an end, but a long path has many. A map with a few movers can take several times longer to compile than the same map without them, and a large map with many movers far longer. After the first build, editing one mover re-bakes only that mover, and changing its `light_poses` or moving one of its middle waypoints keeps the bake of its two ends. Editing a static light or static geometry re-bakes every mover's bounce. You have two levers: bake fidelity for the whole build, and `light_bounces` per mover.

**Bake fidelity.** `--bake-fidelity` sets how fully movers re-bake their bounced light:

- `low`, the default for everyday builds, re-bakes only the first bounce at every pose, as if every mover had `light_bounces 1`, and keeps the later bounces from the level with the mover absent. It is much faster, and it is a preview. Where a mover's lighting depends on light bouncing more than once, such as the dark side of a closed door or the inside of a sealed room, `low` can read noticeably brighter or darker than the shipped map.
- `high` re-bakes each mover's `light_bounces`, exactly as the shipped map will. Build with it before judging a mover's bounce lighting.
- `--release` always bakes `high`. Naming `--bake-fidelity` beside `--release` stops the build with an error, so a shipped map never bakes `low`.

A `low` build reuses a mover's `high` bake from the cache while the level has not changed since it: no brush, texture or light edit anywhere, since a mover's bounce reads the whole level's lighting. After one `high` build, `low` rebuilds of an unchanged level keep `high` lighting on every mover; the first edit re-bakes every mover at `low`. When `prl-build` opens its setup screen, its **Mover bounce fidelity** field sets the same thing, and the **Production** build mode always bakes `high`.

**`light_bounces`.** Pick it per mover:

- Leave it off for a mover whose bounce you can see: a door sealing a lit room from a dark one, or a room that rises in the middle of a lit space.
- `1` keeps the first bounce, light bouncing once off the mover and the surfaces around it, which is most of what you see, for less than half the cost.
- `0` skips bounce for that mover entirely, at either fidelity. Its direct light and how the lighting sees past it still follow the mover, but the bounce around it stays as if the mover were absent, so a closed door can still let a faint glow of bounced light through. Use it for small or out-of-the-way movers.

`light_bounces` must be a whole number, `0` or more; a negative, fractional or non-numeric value stops the build with an error naming the mover, as does one too large to count. To return to the default, remove the key or leave its value empty.

**What the Build Summary shows.** A build that re-bakes mover lighting prints a mover fidelity block: the build's fidelity, how many movers it shows short of `high`, and one line per mover with:

- its pose count, split into even poses and geometry poses: `N pose(s) (E even, G geometry)`;
- `high`, or `low, approximate` with how many of its poses baked fewer bounces than its `light_bounces`. A mover reads `high` whenever it looks as it would in a `high` build: reused from a cached `high` bake, or at `light_bounces` `1` or `0`;
- an estimate of how long its bounced light takes to bake in a `--release` build, `none` at `light_bounces 0`, or `—` while the compiler has no record of how long this level's bounced lighting took to bake;
- for a mover with poses between its ends, how many of the lighting states baked at those poses the compiler left out because they matched the blend of their neighbours.

The Build Summary's `Mover lighting` lines also name each mover that blocks a light only partway along its path, not at either end, with a count of those lights. That light still follows the mover.

---

## NPC Equipment

An NPC archetype can declare named equipment sets: carried weapons, worn gear
and capacity overrides for its defense layers. Choose a set with the
`equipment` string key on an enemy placement or an `entity_spawner`. The
spawner's choice applies to every copy it releases. Names match the set's
TypeScript binding, such as `rifleKit`, or its explicit Luau name.

| `equipment` value | Result |
|---|---|
| A declared set name | Uses that set, even if its weight is `0`. |
| Unset | Each NPC independently draws from its archetype's weighted list at spawn. Weight defaults to `1`; weight `0` never draws. |
| An unknown name | Warns and draws instead. An unknown spawner choice warns once per level load, rather than once per copy. |
| Any name on an archetype without sets | Warns and keeps the weapons its attacks name. |

For example, give two placements of your `grunt` archetype `equipment rifleKit`
and `equipment patrolKit` to choose different weapons and armor without making
two archetypes. These are names you author in your project, not bundled assets.
Maps select sets; scripts declare their contents and weights. A same-map restart
returns each NPC to its keyed or drawn spawn equipment.

An NPC holds one carried weapon in hand. Other carried weapons draw only if
their rig declares `holstered` mounts; worn gear draws over weapon mounts on a
shared socket. Built-in weapons, such as an arm cannon, remain ready while
carried. An attack never switches to a holstered weapon automatically. Scripted
`equip` and `wield` steps apply at the next tick's start, including for an NPC
out of sight; switch timers continue every game tick.

See [NPC equipment sets](scripting-reference.md#npc-equipment-sets) for the
declarations, behavior guards and runtime changes, and
[weapon mounts](weapon-mounts.md#npcs-carry-weapons-the-same-way) for rig setup.

---

## Enemies Out of Sight

Enemies no player can perceive run their AI at a lower rate, so a map can hold hundreds of them without slowing the game. An enemy counts as perceived when it stands in a cell a player's cell can see, or within the level's AI wake lead of one. Every player counts, host and clients alike, including dead or downed ones. An unperceived enemy with no target runs its whole AI tick twice a second and checks for targets every 2 s. A perceived or engaged enemy decides 15 times a second and moves every tick, so play in view is unchanged. One that wakes moves up on that tick without catching up movement, so it never jumps.

Things that still reach an unseen enemy every tick: lifts carry it, doors push it, and damage, an opened aggro gate or a target wakes it.

### Keys

| Key | On | Effect |
|-----|-----|--------|
| `ai_wake_lead` | `worldspawn` | Metres past each player's cell in which enemies still count as perceived. Default 16. A value above the level's baked visibility reach is capped to it, with a warning. `0` keeps only the cells players can see. A negative or non-finite value fails the build. |
| `always_active` | an enemy placement | `1` keeps this enemy at full rate even when no player can perceive it; `0` lets it go dormant even if its archetype sets `alwaysActive`. Leave it unset to follow the archetype. Any other value fails the build. Enemies a spawner releases always follow the archetype. |

### Tips

- **Give escorts, racers and scripted walkers `always_active 1`.** An unseen dormant enemy steps in half-second strides, so it can reach a trigger a fraction of a second late. One with `always_active` crosses it on time. It costs full rate for that enemy only.
- **Monster closets need nothing special.** A closet enemy stays dormant until a player can perceive it, then wakes at once.
- **Doors do not hide enemies.** Perception ignores doors, so a closed door never puts an enemy to sleep early.
- **Ghost links count as sight.** Enemies seen through an armed ghost link stay perceived.
- **An enemy in view that moves in half-second strides marks a visibility gap.** The same spot will show lighting or probe problems too, because enemies use the visibility the lighting uses. Fix the level's visibility there; there is no separate AI visibility bake.

## Teleporters

A `trigger_teleport` brush sends a player who walks into it to a
`teleport_destination` point: either exactly there (`classic`), or carried
relative to a pair of points with their offset, view and momentum kept
(`seamless`), for shifts between copies of a room. Scripts turn teleporters on
and off. Keys, room-copy layout, firing rules and scripting are in
[docs/teleporters.md](teleporters.md).

---

## Level Seams

A `level_seam` brush joins two maps: a player who walks into it crosses into the
next map at the same place relative to the seam, facing and moving the same
way, with their gear. Build the crossing in both maps with one shared seam
`name`, and set each seam's `target` to the other map's catalog id. Keys,
landmarks, what crosses, seam checkpoints and scripting are in
[docs/level-seams.md](level-seams.md).

---

## Ghost Links

A `ghost_link` brush over one copy of a room makes what is inside it — players,
monsters, projectiles and tagged movers that are allowed to ghost — also draw
as translucent ghosts at the matching spot in another copy, with their sounds
echoing there if its style says so. It reuses `teleport_destination` points for
the mapping. Keys, styles, ghost audio and scripting are in
[docs/ghost-links.md](ghost-links.md).

---

## Triggers and Switches

A `trigger_volume` is an invisible brush that acts when a player walks into it, or
when they press `use` in it with `activation` `use`. A `switch` is a solid brush a
player presses. Both send their `command` to everything that carries their
`target_tag`, and run the reactions named in `on_fire` and `on_exit`.

| Key | Meaning |
|---|---|
| `fire_mode` | `once`, the default, works a single time. `multiple` works every time. |
| `rearm_ms` | With `multiple`, milliseconds before it works again. Default `0`. |

**A refused press counts.** A `once` trigger is used up by its first press, even when
that player was short of the price and got nothing. Set `fire_mode` to `multiple` on
a vending machine, a paid door and a shop counter. Recipes for all three are in
[items-and-shops.md](items-and-shops.md).

---

## Projectile Traps

A `projectile_trap` point entity fires a projectile weapon from its origin along
its arrow. It has no model, no collision and no health: place it where the
shot should leave, such as just inside a wall slot, facing the room.

| Key | Meaning |
|---|---|
| `weapon` | Canonical name of a projectile weapon descriptor. |
| `angle` / `angles` / `mangle` | Facing. `angle` `-1` fires straight up, `-2` straight down. |
| `interval_ms` | Time between repeats once started. Default `1000`. Rounded up to whole ticks, at least one. |
| `phase_ms` | Delay from a start to the first shot. Default `0`, which fires on the start. |
| `start_on_spawn` | `1` starts it repeating when the level loads. |
| `_tags` | Tags a trigger or script addresses it by. |

The weapon fires exactly as it does for anyone else: its shot pattern, its
recovery and its sounds. A trap never runs out of ammo, overheats or reloads.
A weapon that is not a projectile weapon, a weapon whose primary action
charges, an unknown name, a bad timing value, or a `start_on_spawn` other than
`0`/`1` (or `false`/`true`) leaves the trap inert, and the level load warns
once.

A trap fires once per `fire`. A `fire` that arrives while the weapon is still
firing or recovering is ignored, not queued. `start` repeats on a fixed rhythm
that never drifts; a repeat that lands while the weapon is still recovering is
skipped and the next one stays on time. `stop` ends the repeats and lets a
shot pattern already under way finish.

Trap shots belong to no one: an enemy they hit takes the damage without
turning toward the trap, and no player gets credit. In co-op every player
sees and hears them, and only the host fires them.

**Without a script**, point a `trigger_volume` or `switch` at the trap's tag
and set its `command`: `fire` shoots once each time a player enters, `start`
and `stop` switch the repeats. One trigger can drive movers, traps, spawners
and attack pools sharing a tag; each takes only the commands it understands
(movers `start`, `stop`, `reverse`, `go_to_path_node`; traps `fire`, `start`,
`stop`; spawners `fire`, one batch each; item points `fire`; attack pools
`start`, `stop`). A tag that only reaches things that ignore the command warns at
level load. Set
`target_scope` to `group` to keep the tag inside the trigger's own map group (see
[Copying a Group](#copying-a-group)). Triggers
act when a player enters; to stop a trap when the player leaves, use a second
trigger or a script. Scripting:
[scripting-reference.md](scripting-reference.md#projectile-trap-members).

---

## Items

An item is an entity whose script gives it a `touchable` block: a medkit, a box
of shells, a shotgun. An `item_spawn` point entity names one and hands it out.

- **No items yet?** [Placing your first item](#placing-your-first-item) goes from an
  empty map to a medkit on the floor.
- **Recipes** for shops, paid doors, weapons that restock and more are in
  [items-and-shops.md](items-and-shops.md).
- **Keys and once-only rewards** need care: a player can quit at any moment. See
  [What quitting keeps](items-and-shops.md#what-quitting-keeps).

| Key | Meaning |
|---|---|
| `item` | Canonical name of the item, such as `medkit`. |
| `start_empty` | `1` leaves the point empty until something fires it. Default `0`. |
| `respawn_ms` | Milliseconds from a take to the item's return. `0` is never. Blank takes the mod's rule. |
| `per_player` | `1` lets every player take the item once; it stays for the others. `0` gives it to whoever comes first. Blank takes the mod's rule. |
| `keep_taken` | `1` remembers a take for the whole run: the item is still gone after `restartLevel` and when players return to the level. `0` brings it back. Blank takes the mod's rule. |
| `on_taken` | Name of a reaction to run each time the item is taken. |
| `price` | What the item costs: a whole number, at least 1. Blank is free, and the load warns when `price_resource` is set beside it. |
| `price_resource` | Name of the resource the price is in, such as `cash`. A `price` needs one. |
| `_tags` | Tags a trigger or script addresses it by. Each item it makes carries them too. |
| `angles` | Facing of the item. |

The mod's rule is [`itemSpawns`](scripting-reference.md#item-points). With none,
a taken item never returns and the first player gets it. A key that only its taker
held is the exception, once they have
[left for good](scripting-reference.md#item-points).

**Or place the item itself.** A point entity whose classname is the item's name
works the same way: it is there when the level starts, and it reads the same
keys but `item` and `start_empty`. Use an `item_spawn` for a
point that waits empty, and for one that a script finds by its map group: an
item placed by its own classname belongs to none.

**Without a script**, point a `trigger_volume` or `switch` at the point's tag and
set its `command` to `fire`. Each fire puts a fresh item on an empty point, also
while it waits out its `respawn_ms`, and does nothing while the item is still
there. On a `per_player` point a fire lets everyone who took the item have it
again. Until then it is gone from their own screen only.

Nobody takes an item that would do nothing for them: a player at full health
walks over a medkit and leaves it there. A weapon that a player drops belongs to
no point and never returns to one.

**Continue** leaves most taken items gone: those that give health, ammo, armor, a
weapon or a saved slot, and those that had a price. One that gives nothing a save
holds, such as a key that only opens a door, is back beside its shut door. Set
`keep_taken` on a key whose door stays open for the run. See
[What a save remembers of items](scripting-reference.md#what-a-save-remembers-of-items).
A point keeps its takes in players' saves as long as its item and its place in the
map stay the same.

**To sell an item**, give its point a `price` and a `price_resource`. A player buys
it by looking at it and pressing `use`, even if the item is one that is otherwise
picked up by walking over it. Put it where a player can look straight at it, such as
on a shelf: `use` passes it by when it is more than 20 degrees off their line of
sight. A player short of the price, or with no use for the item, pays nothing and
it stays. On a `per_player` point each player pays for their own. A weapon that was
bought and then dropped is free to whoever finds it.

The level load warns once about a point whose `item` is unknown, is an enemy, or
has no `touchable` block, or whose `price` is no whole number of at least 1 or names
no resource of the mod, and the point stays empty. An enemy that players can
pick up is still an enemy: none of these keys does anything on one, and the load
says so.

### Placing your first item

The map places an item that a script has declared. So first declare a `medkit`, and a
player who can pick it up:
[From no item to one in your level](scripting-reference.md#from-no-item-to-one-in-your-level)
has both, ready to paste. Then:

1. **Make a room,** unless you have a map. These commands write a sealed room with a
   light and a place to start. Run them from your project root, with your mod's folder
   for `<mod-root>`:

   ```bash
   bin/postretro map new <mod-root>/maps/first.map
   bin/postretro map brush room <mod-root>/maps/first.map 0,0,0..512,512,192 --wall 16 --texture concrete/wall_03
   bin/postretro map add <mod-root>/maps/first.map player_spawn --origin 64,64,24
   bin/postretro map add <mod-root>/maps/first.map light --origin 256,256,144 light=300 _falloff_range=512
   ```

   Name a texture of your own after `--texture`. Without one the walls show a
   placeholder, and the map still builds.

2. **Add the item's point.** In TrenchBroom, place an `item_spawn` from the entity
   browser on the floor, and set its `item` key to `medkit`. Or from the command line:

   ```bash
   bin/postretro map add <mod-root>/maps/first.map item_spawn --origin 256,256,16 item=medkit
   ```

   `item` is the item's `canonicalName`, spelled the same.

3. **Compile the map:**

   ```bash
   bin/prl-build <mod-root>/maps/first.map \
     --baked-root baked --cache-dir .build-caches/prl-cache \
     -o <mod-root>/maps/first.prl
   ```

4. **Play it:**

   ```bash
   bin/postretro run <mod-root>/maps/first.prl
   ```

   The medkit lies in the middle of the room. Walk over it at full health and it
   stays, since it would do nothing for you.

The script can change while the game runs, and a saved change shows at once. A change
to the map needs steps 3 and 4 again.

**Nothing there?** Look in the log for a warning that names the point. The usual
causes are an `item` that does not match a `canonicalName`, and an item missing from
`entities` in `defineMod`.

**Flying, not walking?** Your mod has no entity named `player`, so the level gave you a
free camera. Add the one from the script half.

---

## Attack Pools

An `ai_attack_pool` point entity gives an arena its own attack budget: while it
runs, the enemies it assigned take turns under a budget profile your mod
declares (`attackBudgets`, see
[scripting-reference.md](scripting-reference.md#attack-tokens-and-budgets)),
instead of the default pool every other enemy shares. Where it sits does not
matter; triggers and scripts reach it by its tag, as they reach a relay.

| Key | Meaning |
|---|---|
| `member_tag` | Required. One tag, no spaces. The tag its members carry: map-placed enemies' `_tags`, or a spawner's `spawned_tags`. |
| `budget_profile` | The profile its members take turns under. Blank means `default`. |
| `_tags` | Tags a trigger or script addresses it by. |

- **Starting** a pool assigns every enemy carrying its `member_tag`. While it
  runs, an enemy a spawner releases with the tag joins as it spawns. Starting a
  pool that is already running assigns its current tag holders again, so one
  trigger returns a group from a "frenzy" pool to "calm".
- **Stopping** it returns its members to the default pool.
- Each enemy is in one pool at a time, and the latest start wins: start a
  "frenzy" pool over a "calm" pool's guards to escalate them without stopping
  "calm". Stopping "frenzy" sends them to the default pool, not back to
  "calm". An enemy spawned with tags matching two running pools joins the one
  started latest. Retagging an enemy later moves no one.
- Pools run side by side, so co-op players in two arenas each fight under their
  own arena's budget. No pool runs when a level starts.
- Only the host runs pools; clients never see them.

**Without a script**, point a `trigger_volume` or `switch` at the pool's tag
with `command` `start` or `stop`. A trigger's start acts before that tick's
attacks are decided. Scripting:
[scripting-reference.md](scripting-reference.md#attack-pool-members).

```
{
"classname" "ai_attack_pool"
"origin" "0 0 0"
"_tags" "arena"
"member_tag" "arena_guard"
"budget_profile" "arena"
}
```

An empty `member_tag`, or two pools sharing a `_tags` tag, fails the build
naming the entities. A `budget_profile` your mod does not declare warns when the
level loads and uses `default`.

---

## Copying a Group

Build a door, a lift, a trap or a teleporter once, group it in TrenchBroom, and copy the group as often as you like. Each copy keeps to its own parts, with no key changed. A plain duplicate and a linked duplicate build alike. Pick a linked duplicate when an edit to one copy should reach them all, and a plain one when each copy will go its own way.

A TrenchBroom group is called a **map group** here and in scripts. Layers are not map groups: moving a door to another layer rewires nothing.

### A door to copy

Everything the door needs, in one group named `blast_door`:

| Entity | Keys |
|---|---|
| `kinematic_mover` | `name` `door`, `path` `closed`, `move_mode` `once`, `start_on_spawn` `0`, `_tags` `door` |
| `kinematic_waypoint` | `name` `closed`, `next` `open` |
| `kinematic_waypoint` | `name` `open` |
| `light_dynamic` | Its light keys, with `carrier` left blank |
| `switch` | `target_tag` `door`, `target_scope` `group`, `command` `start` |

Copy the group three times and you have three doors. Each switch opens its own door, each door travels between its own waypoints, and each light rides its own door. A dynamic light with a blank `carrier` rides the mover in its group when the group directly holds exactly one, and that mover has a `name`. With two movers in the group, set `carrier` to the one you mean.

### Which entity a name means

These keys name another entity, and each takes the **closest match**:

| Key | On | Names |
|---|---|---|
| `path` | `kinematic_mover` | The first waypoint |
| `next` | `kinematic_waypoint` | The next waypoint |
| `carrier` | `light_dynamic`, `light_dynamic_spot` | The mover the light rides |
| `target`, `landmark` | `trigger_teleport`, `ghost_link` | A `teleport_destination` |
| `landmark` | `level_seam` | A `teleport_destination` |

The `seam` key of a `level_seam_prefetch` also names an entity, a `level_seam`, but not by closest match: it takes the seam's `name`, which is unique in the whole map, wherever either sits.

The search starts in the group that holds the entity with the key, and goes outward one group at a time until it reaches the whole map. At each step it looks first at what sits directly there, then at what sits in groups inside it. The first of these with a match decides.

- **Names can repeat from group to group.** Placing a door whose waypoint is `start` does not disturb a lift outside any group that uses its own `start`.
- **A key can still name something outside its group,** as long as nothing closer has that name.
- **`next` is looked up from its waypoint,** not from the mover, so a path that enters a group carries on inside it.
- **Two equally close matches are ambiguous.** For a waypoint or a destination the build fails and names each match with its group. For `carrier` it warns, and the light stays where you placed it. Names that no key refers to can repeat freely.
- **Within one mover's path, every waypoint needs its own name.** The `go_to_path_node` command and a script's `goToPathNode` find a waypoint by its name in that path.

To join two copies, as a teleporter between two rooms does, give the far point a name the near copy does not use. See [Names and map groups](teleporters.md#names-and-map-groups).

### Keeping a switch to its own copy

Tags are shared on purpose: a `target_tag` reaches every entity in the map that carries the tag, so by default one copy's switch opens every copy's door. Set `target_scope` to `group` on the `switch` or `trigger_volume` to keep it inside its own group.

- It reaches every mover, projectile trap, spawner and attack pool carrying the tag in the group that holds the switch, and in groups inside that one. Tag both leaves of a double door and it opens both.
- It never reaches outside that group. Group the switch together with what it drives: one grouped only with its own trim, beside the door's group, has nothing to reach, and the build fails.

### Naming a group

Name the group before you copy it. The build looks out for a copy that is wired to another copy by mistake, and it knows two groups as copies when they share a name or are linked duplicates of each other. TrenchBroom calls a new group `Unnamed`, which counts as no name, as a blank does. So the build cannot help with plain duplicates of an `Unnamed` group, or with a plain duplicate you rename afterwards. A group is never a copy of one it sits inside.

Scripts find a group by the same name: see [getMapGroups](scripting-reference.md#getmapgroups).

### What the build checks

| What it finds | Result | Fix |
|---|---|---|
| A `path`, `next` or `carrier` that lands in another copy, because its own copy lost the waypoint or mover | Warns and names both groups. With two or more other copies equally close, a lost waypoint is ambiguous and the build fails | Put the missing part back |
| A `landmark` that lands in another copy | Fails and names both groups | Put the missing `teleport_destination` back. A `target` may land in another copy: joining two is its job |
| Two equally close waypoints, or two equally close destinations | Fails and names both | Rename one, or group each with what refers to it |
| Two equally close movers for a `carrier` | Warns; the light does not move | Rename one, or group the light with its mover |
| A path that reaches two waypoints with one name | Fails | Rename one |
| Two `level_seam_prefetch` brushes naming one seam, as a copied group makes | Fails | Keep one region per seam, outside the copied group |
| A waypoint no mover's path reaches | Warns | Fix the `path` or `next` meant to reach it, or delete it |
| `target_scope` `group` with no target carrying the tag in the group | Fails and names the switch, the tag and the group | Tag the target, or move it into the group |
| `target_scope` `group` on an entity in no group | Warns and reaches the whole map | Group it with what it drives |
| `target_scope` with no `target_tag`, or with a value other than `group` | Fails | Set the tag, or leave `target_scope` unset |
| A grouped switch or `trigger_volume` without `target_scope` whose tag reaches targets both in a group around it and in a copy of that group | Warns and names both groups | Set `target_scope` to `group`. If it should drive every copy, move it out of the group |

### Prefabs: one group for many maps

A linked duplicate stays in its map. To use a fixture in several maps, make a prefab of it: a map file of its own, `prefabs/<name>.prefab.map`, beside your mod's `maps/` folder. The map's origin is the prefab's pivot.

1. Build the fixture once and group it. `bin/postretro map extract <map> group:<group> --name <name> --pivot <x,y,z>` saves the group as a prefab, and your group becomes its first copy, an **instance**.
2. `bin/postretro map place <map> <name> --at <x,y,z>` puts another instance in any map.
3. To change them all, open the prefab file in TrenchBroom as you would a map, change it and save. Close your maps, run `bin/postretro map update-prefabs <name> <maps folder>`, open them again and rebuild.

An instance is a group named `prefab:<name>@<version>`, with everything the prefab holds inside. So a map builds without the prefab file, and an instance keeps its old look until you update it.

- **Leave the group's name alone.** The tool finds an instance by it. Move or turn the group as you like.
- **To let copies differ, protect a key.** In the prefab file, give the entity a `label` that no other entity there has, then protect the key, say a lamp's `light`. Each instance keeps its own value through every update.
- **A change inside an instance stays there.** An update leaves an instance you changed as it is and says so. `extract --overwrite` saves your change to the prefab, and `update-prefabs --overwrite` throws it away.
- **An instance made in TrenchBroom works too.** Duplicate one, linked or not, or copy and paste it into another map of the mod in the same format.
- **Scripts use the prefab's name alone:** `getMapGroups("wall_lamp")` finds every instance of `wall_lamp`. A prefab brings no script with it.

`bin/postretro map check` warns of each instance that is out of date, changed or missing its prefab. See "Prefabs" in `docs/map-agent-guide.md` for every command and state.

### What copies still share

- **Reactions and events.** `on_fire`, `on_exit`, a mover's `open_event` and the like run a reaction by name, the same one for every copy.
- **Other tags.** `ghost_tags`, `member_tag` and `spawned_tags` reach every copy. So does a tag in a script, unless the script asks one map group for its members.
- **Names that must stay unique.** A group that holds a `level_seam` fails the build once copied, since a seam's `name` is unique in its map. So does one that holds a `level_seam_prefetch`, whether or not its seam is in the group: each copy names the same seam, and a seam has one region. So does one that holds a tagged `ai_attack_pool`, since two pools cannot share a `_tags` tag. Give each copy its own.

A `command` cannot reach a light, a fog volume or a glow. To light a lamp from each copy's own button, use a level script: one loop over `getMapGroups` wires every copy, those you add later included. A script finds lights placed in the map, not the light a prop carries, so put a map light beside a lit prop, in the same group.

---

## SH Probe Protection Volumes

Adaptive SH probe density is enabled by default. The compiler stores each
4×4×4 base-irradiance brick at L0 (all valid probes), L1 (its eight corners),
or L2 (one mean) according to the composed-lighting error classifier. Direct
SH-delta id 41 also uses adaptive 4×4×4 brick classification; animated/scripted
delta sections ids 27 and 45 remain uniform L0.

To keep a specific map on the uniform L0 grid, set `_sh_coarsen` to `0` on
`worldspawn`. The compiler skips both base-density and direct-delta
classification for that map. `_sh_density_fidelity` on `worldspawn` scales the
base-density classifier's error gates (default `1.0`): smaller positive values
retain more L0 data, while larger values permit more L1/L2 storage. Invalid
values fall back to the default. The `--sh-density-fidelity` compiler flag
overrides the worldspawn value for a bake.

`sh_protect_volume` is an invisible brush entity that forces every intersecting
4×4×4 probe brick to L0 (full valid-probe density) in both the stored base
irradiance and coarsened direct-delta data. Use it where coarsened lighting
changes would be noticeable, such as around a small hero prop, a sharp
lighting transition, or a gameplay focal point.

Create brushwork around the area, then tie it to
`sh_protect_volume`. The compiler converts the brush hull to a world-space
AABB. The brush does not render, collide, become a trigger, or enter the
static world geometry.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `dilation` | float | `0` | Expands the resolved AABB on all six faces, in world/engine meters. Negative values are a compile error. |

The base-density and direct-delta classifiers force every intersecting 4×4×4
probe brick to L0 before they smooth density seams. A brush authored flush to
a brick edge can miss because bricks intersect against their probe-span bounds
rather than an outer cell boundary. When a volume hugs an edge, set `dilation`
to roughly half a probe cell or more.

---

## SH Streaming Hints

These invisible compiler-only brush entities influence how baked SH lighting is
clustered and kept warm. They do **not** create geometry, collision, triggers,
runtime entities or door behavior. Only `stream_split_volume` changes cells, and
only by keeping a cut the compiler would otherwise undo. Each entity must own
exactly one finite, positive-volume convex brush; invalid brushes or regions
that match no portal/cell are compiler errors.

### `stream_split_volume`

Use this around a doorway or portal where early SH warm-up is useful. The brush
must pass through positive portal area and have interior on both sides of the
portal plane. It can sit on any cut the compiler makes (see
[Cells and Portals](#cells-and-portals)), even one the compiler would undo
without it. The volume keeps that cut and forces a cluster boundary across it.
It does this for every cut it crosses, so draw it thin, across the one opening
you mean. A volume that crosses no cut fails the build, naming the volume. The
volume never adds a cut. When the near-side cluster is visible, the runtime
planner prefers warming the far side even if an opaque door currently blocks
render visibility.

This is best-effort lighting preparation, not a door gate: opening a door
before the asynchronous install and SH compose finish still uses the normal
ambient-floor miss fallback.

### `stream_resident_volume`

Use this around lighting that should remain warm, such as a focal room or
transition. Every cluster containing a runtime cell whose AABB overlaps the
brush by positive volume is pinned. Pins are never pressure-suppressed or
selected as eviction victims, so they raise the level's mandatory SH memory
(the probe memory the level must always keep loaded). Build Summary reports it
as "SH mandatory memory" and warns when it is too high; many or large pins raise
it, so pin only what must stay warm. Lightmaps in pinned cells stay loaded too,
so pins also raise what Build Summary reports as "Lightmap pool memory".

### `stream_priority_region`

Set `_stream_priority` to an integer from `0` through `3`; blank and `0` mean
no priority hint. Positive values take the maximum where regions overlap and
rank only optional split warm-up and nearby prefetch work, ahead of distance
from the camera, including which of it yields under pressure.
They never outrank visible or pinned demand. Use priority to retain the more
important of several otherwise-safe optional regions, not to increase the GPU
pool budget or guarantee a pop-free cold doorway.

---

## See-Through Volumes

TrenchBroom draws a brush entity see-through when it is a region of effect
and not ordinary solid brushwork, so you can see into a fog, fluid, trigger
or region volume. A fluid is one of these: the game draws its surface, but
you need to see what is in the pool. Solid world brushwork (the world itself,
groups, movers, switches and `light_area` brushes) draws solid as before.
This comes from the tags in the SDK's game configuration, so it needs the
Postretro game installed in TrenchBroom (see
[Setting Up TrenchBroom](#setting-up-trenchbroom)). It applies to volumes
already in your maps. It changes only the editor's view: for brushes the player
sees through, see [Fences, Grates and Glass](#fences-grates-and-glass).

**A see-through volume still takes your clicks.** Click an object inside one
and you select the volume, not the object. To click through, open the **View**
menu and untick the volume's tag: its brushes hide, and clicks reach what is
inside. Tick it again to bring them back.

| Tag | Brush entities |
|-----|----------------|
| Region | `map_region` |
| Volume | every class ending in `_volume`: blocking, fog, fluid, gravity, push, trigger, emissive, reflection, SH protection, and the two streaming volumes |
| Teleporter | `trigger_teleport` |
| Seam | `level_seam` |
| Seam prefetch | `level_seam_prefetch` |
| Ghost link | `ghost_link` |
| Lightmap scale region | `lightmap_scale_region` |
| Streaming priority region | `stream_priority_region` |

### Regions and notes

Two entities mark up a map for tools and never reach the game. The compiler
ignores both: the level looks and plays the same with or without them.

- **`map_region`** (brush) names a space, such as a room. Draw a brush around
  the space, tie it to `map_region`, and set `name`. One region may own
  several brushes, for an L-shaped room. Regions may overlap walls, floors
  and each other. Set `locked` to Yes to mark a region as yours alone: map
  tooling is to leave everything inside it untouched. A room-sized region
  takes every click in its room, so untick the **Region** tag in the View
  menu while you build.
- **`map_note`** (point) holds a note in its `text` key, for tools that read
  the map. Drop it where the change belongs: "widen this doorway".

---

## Skies

A sky shows through faces that wear a sky texture. [Skies](skies.md) takes you
from no sky to one that answers a switch; this section is the mapping side.

**Put a sky on a brush.** Make a texture, such as `textures/sky/rooftop.png`,
and give it a sky in `content/<mod>/materials.toml`:

```toml
["sky/rooftop"]
sky = "rooftop"
```

The name is one your mod's `skies.ts` or `skies.luau` lists. Paint the texture
on the faces that should show sky. Such a face is a wall: it stops movement,
shots and sight, and it seals the level. In place of its texture it draws the
sky as seen through it. Recompile after you change which faces wear it.

- A sky texture is never see-through, whatever its alpha, and `sky` wins over
  its other `materials.toml` keys, with a warning.
- **Split a brush that wears both a sky and a fence or glass texture.** A
  see-through texture makes the whole brush see-through, so it seals nothing
  and no sunlight enters through its sky side. The build warns.
- Movers never show a sky: they draw the texture's own PNG.
- A sky the mod does not list, or one the build drops, draws the texture's own
  PNG as a wall that blocks the sun.

**The sun.** A `light_sun` shines in through sky faces: a ray that reaches one
is lit, whatever stands beyond it. Every other light meets a wall there, and a
sky face takes no light of its own. The sky lights nothing: baked bounce light
and baked reflections see it as black.

- A sun with `_shadow_type sdf` never comes in by a sky. The build warns.
- A scripted sun changes baked light only in a level that shows a sky and has
  some static light.
- Characters cast no shadow in sunlight.
- Sunlight is baked: clouds don't shade the ground, and a blackout doesn't
  darken a room. Move an ordinary light in the same reaction.

**Where you put it matters.** A sky is measured from the centre of the bounds
of all the faces that wear it, so its parallax and its overhead order maps
centre there. Keep one sky's faces around the space that sees them. The build
warns when they reach past where a layer's parallax stops (see
[Skies](scripting-reference.md#skies-postretrosky)).

**Water and floors.** Mirroring water and on-screen reflections show the live
sky, a few degrees off on a wet floor, most under a low sky.

**Seams.** Roof a `seamless` seam with something solid. A sky seen through one
jumps at the crossing, and a script step still waiting when the level changes
never runs.

---

## Textures

Textures are PNG files under `content/<mod>/textures/<collection>/<name>.png`. TrenchBroom requires this one-level subdirectory structure.

### Material System

The engine reads the first part of a texture name (up to the first `_`) to decide what material it is. This controls footstep sounds, bullet impacts, and decals.

| Prefix | Material |
|--------|----------|
| `metal` | Metal |
| `concrete` | Concrete |
| `grate` | Grate |
| `glass` | Glass |
| `wood` | Wood |

If the engine doesn't recognize a prefix, it falls back to a default material and logs a warning.

The prefix never decides how strongly a texture glows: that is its `materials.toml` entry (see Emissive Maps below). Nor does it make a texture see-through: a `glass_` texture is opaque until you declare it (see [Fences, Grates and Glass](#fences-grates-and-glass)).

### Specular Maps

You can add a specular intensity map alongside any diffuse texture by naming it `{diffuse}_s.png`. It must be the same resolution as the diffuse.

- **Format:** grayscale PNG, R8Unorm, linear color space
- **Effect:** controls the brightness of light highlights on the surface

Example: `wall.png` → diffuse; `wall_s.png` → specular intensity.

You can auto-generate `_s` maps using the included tool, which applies sensible defaults by material prefix (`metal_` = shiny, `concrete_` = matte, `wood_` = moderate):

```bash
uv venv && source .venv/bin/activate && uv pip install Pillow
python3 tools/gen_specular.py --input <content-root>/textures --recursive
```

### Normal Maps

A normal map tilts the surface texel by texel, so light catches seams, rivets and grooves the geometry does not have. Name it `{diffuse}_n.png`, at the diffuse's resolution.

- **Format:** RGB PNG, linear color space. Each texel is a direction; mid-gray red and green with full blue, `(128, 128, 255)`, is flat.
- **Red** tilts the surface toward the texture's right edge. **Green** tilts it toward the texture's **bottom** edge.
- **Check which way green points.** Many tools, and every glTF export, point green toward the top of the image ("OpenGL" style). Invert the green channel of such a map before you use it. A "DirectX" style map is already right. With green the wrong way, relief looks lit from below: bumps read as dents.

The same map gives the same relief on a brush face and on a model (see Model Materials below). `tools/texture-tool` writes a normal map alongside the other maps it generates (see Surface Depth below).

#### Relief on chunky textures

On a low-resolution texture, a panel seam or a bevel is narrower than one texel, and a normal map can only tilt whole texels. Tilt a texel fully for a seam that covers a third of it and the seam draws as wide as the texel. Leave it flat and the seam is gone.

Do what a pixel artist does with a line thinner than a pixel: let the texel show it faintly.

1. Draw the relief on a canvas several times the texture's resolution; 8× works well. Give each seam and bevel its true width, a fraction of a texel.
2. Make the normal map at that size.
3. Scale it down to the texture's resolution with area averaging (a box filter), never nearest-neighbour.

Each texel ends up with the average tilt of everything inside it. A seam half a texel wide, lying along the line between two texels, becomes a tilt of 10–15° on each of them, where a full bevel would be 45°. Keep those pale texels: sharpening the map, or raising its contrast after scaling down, undoes the effect.

### Highlight Sharpness and Tint

Two more optional siblings shape the highlight texel by texel, so one texture can mix matte stone with polished inlay, or white-glinting marble with bronze trim:

- `{diffuse}_p.png` — **smoothness**: how tight each texel's highlight is.
- `{diffuse}_t.png` — **tint**: how much each texel's highlight takes the colour of its diffuse.

Example: `metal_panel.png` → diffuse; `metal_panel_s.png` → highlight brightness; `metal_panel_p.png` → sharpness; `metal_panel_t.png` → tint.

Use either on its own or both together. Neither replaces `_s.png`: `_s` still sets how bright the highlight is, and without one the surface draws no highlight at all.

#### Smoothness: `_p.png`

Black is the broadest highlight, white the sharpest. The compiler stores your byte as is, except that 0 is stored as 1 (it shades the same, since bytes 0–24 all give exponent 1). The engine turns the byte into a highlight size:

r = 1 − p/255, exponent = 2/r⁴ − 2, clamped to 1–8192

| `_p` byte | Highlight exponent | Reads as |
|-----------|--------------------|----------|
| 0–24 | 1 | Broadest; a soft sheen across the whole face |
| 64 | about 4 | Rough stone |
| 128 | about 30 | Satin |
| 160 | about 100 | Polished |
| 192 | about 535 | Glossy |
| 224–255 | 8192 | Mirror-tight pinpoint |

Every byte from 224 up shades at the cap. A highlight that tight is already as small as one texel can show.

Without a `_p.png`, the texture keeps its **prefix's** highlight size, exactly as before. These are the bytes that match each prefix, if you want a `_p` map that starts from the prefix's look:

| Prefix | Exponent without `_p` | Matching `_p` byte |
|--------|-----------------------|--------------------|
| `concrete` | 4 | 61 |
| `grate` | 8 | 84 |
| `wood` | 16 | 108 |
| anything else | 32 | 129 |
| `metal` | 64 | 149 |
| `glass` | 96 | 159 |

#### Tint: `_t.png`

A texture **without** `_t.png` glints the way it always has: the highlight is multiplied by the diffuse colour, so a dark green marble glints dark green.

A texture **with** `_t.png` takes its highlight colour per texel instead:

- **0 (black)**: a white highlight, as bright as `_s` says, on any diffuse.
- **255 (white)**: the diffuse's **hue at full brightness**. A dark bronze and a bright bronze glint identically, so you can darken a metal's diffuse without dimming its glint.
- **In between**: a blend from white to that hue.
- A grey, white or black diffuse texel has no hue, so it glints white at any tint.

Tint changes only the highlight. The diffuse never changes, however you paint `_t`. That is deliberate: a surface must still read correctly where no reflection is drawn.

A texture with `_t.png` and no `_p.png` keeps its prefix's highlight size.

#### Rules for `_p` and `_t`

Each of these **fails the compile**:

- **Linear color space.** No `sRGB` chunk, no `iCCP` chunk, `gAMA` ≈ 1.0, the same rule as `_s.png`, `_n.png` and `_h.png`. A color PNG compiles: the compiler reads the red channel of any color type. A packed ORM (occlusion, roughness, metallic) export has ambient occlusion in its red channel, not roughness, so split the channels first.
- **Same dimensions as the diffuse**, and as `_s.png`, `_h.png` and each other when those exist. They are packed into one texture with the specular and height maps, so they have to line up texel for texel.

A texture with `_p` or `_t` compiles a specular texture four bytes per texel instead of one or two. Only textures that use them pay for it. TrenchBroom's texture browser hides `_p` and `_t` files, like the other sibling maps.

Both the compiler and TrenchBroom recognize sibling maps by the end of the file name, ignoring case. So don't give a diffuse texture a name ending in `_p` or `_t` (or `_s`, `_n`, `_e`, `_h`): TrenchBroom hides it from the browser, and the compiler treats it as a sibling map (a colour-tagged `_p` or `_t` file fails the compile).

They apply to world brushes, `kinematic_mover` brushes and [models](#model-materials). Sprites and fluids ignore both.

No tool generates either map: sharpness and tint are artistic choices that no prefix rule can guess.

#### Converting from PBR roughness and metallic

If your texture tool exports PBR maps (Material Maker, Substance and most others do), convert them per texel:

- **`_p` is one minus roughness.** Invert the roughness map: `_p` byte = 255 − roughness byte. Unity's *Smoothness* is already this quantity; copy it as is.
- **`_t` is metallic.** Copy the metallic map unchanged.

The roughness here is the usual glTF "perceptual" roughness, which is what those tools write. Export both as linear grayscale at the diffuse's size. Many editors tag exports as sRGB by default, which fails the compile; turn that off or strip the tag.

There is no metallic darkening of the diffuse. In PBR a fully metallic surface has no diffuse at all. Here it keeps its diffuse, so if a converted metal looks too flat, darken its diffuse by hand: with `_t` its glint keeps its colour. The tint's hue comes from the diffuse's channel ratios (albedo divided by its brightest channel), so a diffuse darkened to a byte or two per channel quantizes the hue, and gold can read yellow. Keep a darkened diffuse comfortably above black.

#### Pixel and smooth highlights

By default, every highlight on world brushes and movers takes its shape from one point at the centre of each texel. Highlights sit still on the texture grid as the camera moves, with the same soft seams between texels that texture reads have. Shadows still cut a highlight on exactly the line they cut the lit surface, even through the middle of a texel. This applies to every texture, including ones without `_p` or `_t`: a glossy prefix such as `metal` shows texel-sized highlight blocks.

A mod can choose `"smooth"` highlights instead, through its `render.specular.style` setting (see [scripting-reference.md](scripting-reference.md), *Render profile*). Smooth evaluates every pixel, so a highlight is a round spot that slides across the surface as the camera moves. With smooth, a very sharp `_p` texel's highlight is a small dot moving inside the texel: author for the style your mod ships with. Players cannot change this; it is the mod's look.

#### Glossy reflections

World brush faces with a glossy material reflect the room around them: floors, walls, ceilings and slopes alike. A material is glossy when some texel has `_s` above 0 and a `_p` byte of 85 or more (exponent above 8). A texture with no `_p.png` never reflects, whatever its prefix, so rough PBR conversions stay matte. A `translucent` texture never reflects either.

- **Per texel.** A texel reflects only where it passes both tests, so grout or worn patches can stay matte on a polished texture. Its `_p` sets the blur, and the reflection fades in from exponent 8 to full strength at 16 (bytes 85 to about 108). `_s` scales it.
- **Strength comes from `_t`.** An untinted texel reflects 4% head-on, more only at grazing angles; `_t` 255 reflects fully. The reflection takes the colour the highlight takes (see Tint above).
- **Placed for you.** After a rebuild the compiler places reflection probes over glossy faces with no authoring, as it does for water. To choose the box and capture point yourself, draw a `reflection_volume` around the room (see [Fluid reflections](#fluid-reflections)). It makes one probe for each way the glossy faces inside it face: the floor, each wall, the ceiling, each slope. A box keeping more than 6 probes warns.
- **Fades with distance.** A glossy face's reflection starts to fade 18 m from the camera and is gone by 24 m.
- **What shows.** The probe captures the static room and its lighting, and switched lights stay live in it. Movers, characters, projectiles, dynamic lights and see-through brushes are not in the probe; on glossy floors at reflection quality Medium and above, screen-space reflections show what is on screen. Small decor on a glossy floor is left out of the probe as it is near water, and `_reflection_capture` works the same way. Probes on walls, ceilings and slopes keep every brush.
- **Probes never blend.** Where two probes meet, the reflection jumps. Put probe boundaries behind walls or pillars, never across open floor.
- **Budget.** Every glossy surface adds probes, compile time and video memory. Choose which surfaces reflect through their materials. Glossy probes have a per-place limit too: the glossy probes the player can see within 24 m of any one spot, plus those pinned there, must fit within 1024. Past it the compiler drops the ones over the least area first, with a warning. A level built without cell visibility shares its single limit of 256 with water, and water keeps its probes first.
- **Keep the camera inside the level.** As with water, a camera outside the level's hull can show glossy faces without their reflections (see [Fluid reflections](#fluid-reflections)).
- **Turning it off.** Players turn reflections off with reflection quality Off. Building with `prl-build --no-glossy-reflections` gives no glossy face a probe: only water reflects.

Glossy reflections apply to world brushes only. `kinematic_mover` brushes, models and sprites never reflect.

### Surface Depth (Height Maps)

Add a height map next to any diffuse texture and its surface gets real relief: cobblestones stand proud of their mortar, panel seams sink in, rivets and studs rise, plank gaps read as gaps. The effect is strongest at shallow viewing angles, which is exactly where a flat texture normally gives itself away.

Name it `{diffuse}_h.png`. That's the whole workflow — the compiler finds it by suffix. There is no material file to edit and no map key to set, and you don't need an `_s.png` alongside it; a height map on its own is fine. (A helper that generates one is below, but nothing requires you to use it.)

Example: `cobble.png` → diffuse; `cobble_h.png` → height.

**Mid-gray is the brush face. Darker sinks into it, lighter rises out of it.**

| Shade | Value | Where the surface appears |
|-------|-------|---------------------------|
| Black | `#000000` (0) | Sunk the material's full depth below the face |
| Dark gray | `#404040` (64) | Sunk about half the depth (exactly half for even terrace counts) |
| **Mid-gray** | **`#808080` (128)** | **Exactly on the brush face** |
| Light gray | `#C0C0C0` (192) | Raised about half the depth (exactly half for even terrace counts) |
| White | `#FFFFFF` (255) | Raised the full depth above the face, once terraced |

The scale is linear between rows. White sits at 127/128 of the depth before terracing, and every prefix's terracing carries it up to the full depth. The half-depth rows land exactly on a terrace only when the prefix has an even terrace count. With an odd count, such as `grate` and the default prefix (3 terraces per direction), an exact half step snaps up: `#404040` sinks one third and `#C0C0C0` rises two thirds.

Paint flat areas exactly `#808080` — Photoshop's and GIMP's 50% gray. The engine snaps 127 to flat too. A map with nothing lighter than mid-gray only carves, and pays nothing for raise.

Requirements — each of these **fails the compile**. None of them is a warning you can ignore:

- **Linear color space.** No `sRGB` chunk, no `iCCP` chunk, `gAMA` ≈ 1.0. Same rule as `_s.png` and `_n.png`. A gamma curve on a height map warps the depth. Re-export as linear PNG if your editor tags files by default.
- **Same dimensions as the diffuse.** No scaling, no half-res height maps.
- **Same dimensions as `_s.png`, if you have one.** Specular and height are packed into one texture in the compiled output (with `_p` and `_t`, when present), so they have to line up texel for texel.

#### How far it reaches

Depth character comes from the **material prefix** — the same first-token-before-the-underscore rule the Material System table above uses. You control it by naming the texture, not by tuning the PNG:

| Prefix | Depth (each direction) |
|--------|-------|
| `concrete` | Deepest — the cobblestone and pavement case this is built for |
| `grate` | Moderate |
| `wood` | Shallow (same as `metal`) — plank gaps |
| `metal` | Shallow — panel seams and rivets |
| `glass` | **Flat.** Deliberately. Shallow when the texture is declared [`translucent`](#fences-grates-and-glass) |
| anything else | Moderate, so a `_h.png` on an unrecognized prefix still shows up |

The compiler does not know about prefixes — it bakes any `_h.png` it finds. So the `_h.png` of a `glass_` texture you have not declared `translucent` compiles cleanly, makes that material's compiled surface texture twice the size it needed to be, and is then ignored at render time. Don't ship one.

The map's shades decide *where* the surface sits high or low. The prefix decides *how far*: how deep black sinks, how high white rises, and how many flat terraces each direction snaps to. Depth applies in each direction, so a full-range `concrete` map spans twice its depth from deepest mortar to highest stone. Depth is counted in the texture's own texels — six each way at most, for `concrete` — so it follows the texture's pixel grid, not a fixed distance.

#### Raised texels and the true surface

Height maps never change collision. The player walks on the brush face — the mid-gray level — whatever the map shows. Sunk texels sit below that face, where feet never reach. Raised texels draw *above* it, but the effect cannot change the brush's real shape. Raising therefore costs three things sinking never does:

- **Edges stay straight.** Raised texels never poke past their face's outline. At a ledge lip or outside corner, raised stones look sliced flat along the edge.
- **Walls cut raised floors.** Where floor meets wall, the wall hides any part of a raised floor stone that should stand in front of it.
- **Objects sink into raised texels.** Feet, props, pickups and projectiles draw against the true face. On a strongly raised floor they read as sitting slightly *into* the stones, not on top.

None of this changes how a room plays, only how it reads. Keep strong raises off floors that props and players stand on, and away from ledge lips and trim edges. Sink seams instead. Save raising for studs, rivets, wall brick, and surfaces the player looks at rather than stands on.

The effect applies to static world brushes and to `kinematic_mover` brushes. It does not apply to `prop_mesh` glTF models.

#### Generating one

`tools/texture-tool` writes `{stem}_h.png` alongside the diffuse, specular and normal maps in the same run. It derives height from diffuse luminance and places the diffuse's average brightness on mid-gray, so the result both rises and sinks. Its terrace boundaries follow the diffuse's own edges:

`texture-tool` is the one exception to the bundle's "no toolchain needed"
rule. Unlike the prebuilt helpers in `bin/`, it ships as Rust *source* under
`tools/`, so building it needs the Rust toolchain (rustup/cargo), which you
install yourself. If you have no toolchain you cannot run `texture-tool`:

```bash
cargo run --release --manifest-path tools/texture-tool/Cargo.toml -- \
  process --src cobble-source.png --stem concrete_cobble_01 \
  --out-dir <content-root>/textures/street \
  --tileable --spec-profile polished-stone \
  --height-strength 1.6 --height-quantize-levels 6
```

`--height-strength` scales the relief (above `1.0` exaggerates it, below flattens it; each spec profile has its own default). `--height-quantize-levels` sets how many terraces, split evenly above and below mid-gray — **lower means fewer, flatter, chunkier plateaus**, which is the retro read the effect is tuned for. Left out, it follows the stem's prefix: `concrete` 12, `metal` and `wood` 4, `grate` and anything else 6. That is twice the engine's own terraces per direction, so every terrace lands exactly on one of the engine's plateaus. A lower count still lands on plateaus when half of it divides the prefix's count: `concrete` (6 each way) also suits 4 or 6. Other counts can put a terrace on a half step, where raised sides render one terrace taller than sunk sides. The tool writes untagged linear PNGs at the diffuse's exact dimensions, so its output satisfies the rules above by construction. See `tools/texture-tool/README.md` for the full flag list and the per-profile defaults.

#### The player's setting

Players get a **SURFACE DEPTH** setting in the graphics options, `On` by default. `On` draws the depth out to ten times each material's own fade distance: 100 m at the usual 10 m, and 140 m for `concrete`, whose own is 14 m. `Off` renders exactly as the engine did before the feature existed and skips the per-pixel march; it is there for machines that can't afford it. There is nothing between: a shorter reach saves almost nothing, and a height map is never drawn shallower to save time.

The holes of a fence ignore the reach. They keep their depth until their texels are too small on screen to show it; then holes that the fence's own walls hide are drawn shut. The cracks in glass follow the reach, at the usual 10 m. See [Fences, Grates and Glass](#fences-grates-and-glass).

Full depth holds for three quarters of the reach, then flattens over the last quarter. Small texels flatten sooner, because relief finer than a pixel crawls as the camera moves: depth starts to go at about 1.2 texels to a screen pixel and is gone by about 2.8. A wall seen at a slant crowds more texels into each pixel, so it flattens nearer. So far-off depth shows most on large texels and on walls faced head-on.

Don't build a room whose readability depends on the depth: someone will be playing with it off.

### Emissive Maps

A `{diffuse}_e.png` beside a texture makes it glow: the forward pass adds the map's colour, times the texture's glow strength, on top of the lit surface. It must be the same resolution as the diffuse.

- **Format:** RGB colour PNG, authored as ordinary sRGB colour. Black means no glow. Keep alpha opaque; it is reserved.
- **Where:** world brushes, movers, fluids and [models](#model-materials) can glow.
- **Per placement:** an [`emissive_volume`](#emissive-volumes) scales and tints the glow of the world faces inside it, and lets scripts animate it.
- **Effect:** self-illumination only. Glow lights nothing around it — place a light entity for that, or tie the glowing brushes to a [`light_area`](#light_area--area-light), which lights the room from them — but bright glow blooms. A glowing pixel blooms once its linear luminance (`_e` colour × strength) passes `1.0`.

Example: `sign.png` → diffuse; `sign_e.png` → glow colour.

`tools/gen_emissive.py` makes a starting `_e` from a diffuse, keeping only the bright texels. Every texture takes the same default cutoff (`0.75` luminance); pass `--cutoff` to keep more of a sign's pattern:

```bash
uv venv && source .venv/bin/activate && uv pip install Pillow
python3 tools/gen_emissive.py --input <content-root>/textures/signs --cutoff 0.35
```

#### Glow strength: `materials.toml`

A texture's glow strength is content, set in one file per mod: `content/<mod>/materials.toml`, beside the mod's `textures/` and `maps/`. Only the map compiler reads it; recompile the map after editing it. The same file makes a texture glass and sets what it stops: see [Fences, Grates and Glass](#fences-grates-and-glass).

```toml
# Keys are texture names as TrenchBroom shows them: "collection/name".
["signs/bar_sign"]
emissive = 4.0

# An inline table works too.
"signs/exit" = { emissive = 2 }
```

- **Defaults:** a texture with an `_e` map and no entry glows at `1.0`. A texture with no `_e` map glows at `0`, whatever its entry says.
- **Keys:** name the texture as TrenchBroom shows it, `collection/name`. Case does not matter, `\` reads as `/`, and a leading `textures/` is ignored. A key reaches every face whose map names that texture, however its case or slashes are written. A bare name such as `bar_sign` matches nothing, since maps name textures with their collection as TrenchBroom does; it warns, naming the file and line, and is ignored. Two keys that name the same texture warn once, and the later one wins.
- **Values:** `emissive` is a number. A negative value reads `0`; a value above `64` reads `64`; each warns.
- **Mistakes never stop the compile.** Each warns, naming the file and line: a syntax error (every texture takes its defaults, so nothing is glass), an unknown key (ignored), a value that is not a number (that texture takes its default), and `emissive` for a texture with no `_e` map (ignored; the entry's other keys still apply).

**Migrating `neon_` textures.** Older builds gave every `neon_`-prefixed texture a glow strength of `4.0`; the prefix is gone, and a former `neon_` name now reads as an unknown prefix. `tools/migrate_neon_prefix.py` keeps those looks: it renames each `neon_x` texture and its sibling maps (`neon_x_e`, `_s`, `_n`, `_h`) to `x`, rewrites the references in your maps, and writes `emissive = 4.0` into `materials.toml` for each one with an `_e` map. It lists what it would do and writes nothing unless you pass `--apply`. It refuses, writing nothing, on a name collision or when the new name would start with another material's prefix (`neon_metal_x`), so rename those by hand. It needs Python 3.11 or later and nothing else.

```bash
python3 tools/migrate_neon_prefix.py content/<mod>
python3 tools/migrate_neon_prefix.py content/<mod> --apply
```

### Fences, Grates and Glass

A brush the player sees through needs no entity and no map key: its texture decides. Every texture on a world brush or a [mover's](#see-through-movers) is one of three classes:

| Class | How a texture gets it | Draws | Shots | Sight |
|-------|-----------------------|-------|-------|-------|
| Opaque | The default | Solid | Stop | Stops |
| Cutout: fences, grates | Its diffuse has holes: at least one texel with alpha 127 or less, of 255 | Solid, with every such texel cut away | Pass | Passes |
| Translucent: glass | `surface = "translucent"` in `materials.toml` | Blended over what is behind it, by its alpha | Stop | Passes |

So a fence is a PNG with transparent holes, and nothing else to set. Glass is a PNG with partial alpha **and** an entry in `content/<mod>/materials.toml`, which names textures as [Glow strength](#glow-strength-materialstoml) describes:

```toml
# Glass. Class must be declared: alpha alone never makes a texture translucent.
["windows/glass_cracked"]
surface = "translucent"     # "opaque" | "translucent"; absent: opaque, or cutout if the alpha has holes

# A perforated plate: cut by its alpha, but too solid to shoot through.
["grates/metal_perforated"]
shots = "stop"              # "pass" | "stop"; default: cutout pass, translucent stop

# Frosted glass enemies cannot see through.
["windows/glass_frosted"]
surface = "translucent"
sight = "stop"              # "pass" | "stop"; default: pass for both see-through classes

# A texture whose alpha holes should be ignored.
["trim/metal_edge"]
surface = "opaque"
```

- **`shots`** covers hitscan, projectiles, blasts and melee swings, a player's or an enemy's. **`sight`** covers what enemies see. Either rule holds for the whole face: a shot through a fence never hits a bar.
- **Bodies stop at every class.** Players and enemies walk on a grate and collide with a fence, and a dropped item rests on a grate.
- **Enemies see the player through glass but hold their attacks,** and take no firing spot behind it (see `brain.targetVisible` in [scripting-reference.md](scripting-reference.md)).
- **Glass keeps its highlights and its glow.** `_s` highlights and `_e` glow draw at full strength however clear the texel, so etching or a neon line can sit on glass you barely see.
- **Mistakes warn.** Partial alpha with no hole and no `surface` key compiles opaque. A value a key does not list, `surface = "cutout"` included, reads as the key left out. `shots` or `sight` on an opaque texture is ignored.
- **The Build Summary lists each see-through texture:** its class, what set it, its `shots` and `sight`, and how many world and mover brushes wear it.

**One see-through side makes the whole brush see-through.** This holds for worldspawn, `func_group`, `switch`, `light_area` and `kinematic_mover` brushes; a switch keeps its use trigger and reach. An opaque-textured side of the brush still draws solid and stops shots and sight, but the brush as a whole:

- **Seals nothing.** Opaque brushes must close the map behind it. See [Map Sealing](#map-sealing).
- **Casts no shadow,** its opaque sides included. Baked and dynamic light pass it as if it were not there, though light still falls on its faces.
- **Shows in no baked reflection.** It is missing from reflections on glossy walls, and from water and glossy floors at reflection quality Low.
- **Hides no solid or water face it touches.** The floor under a grate still draws.

**Where world brushes meet:**

- The part of a see-through brush inside a solid one draws nothing.
- A see-through face level with an opaque face, facing the same way, yields to it: the opaque one draws, and the build warns, naming both textures. Move the see-through brush so the two do not share a plane.
- Two touching brushes that each wear one same texture all over show no face between them. Brushes of different textures show both faces.

**Trim a thin fence.** A thin brush's top and ends each show only a sliver of the texture, and where the brush stands decides whether that sliver is bar or hole. Left alone, a railing's top can break into floating patches and its ends can vanish.

- Put an opaque texture on the top and on both ends. The brush stays see-through, as above.
- Size the brush, or shift the texture, so that each end falls on a bar.
- For bars that look thick, add a height map. Without one the holes show no inner walls, and the far side's inner face never draws.

**Depth in holes and cracks.** Add a [height map](#surface-depth-height-maps) and the holes of a fence show inner walls. The compiler sinks every cut texel to full depth, so you need not paint the holes black. How deep follows the name's prefix, so name cracked glass `glass_…`: a translucent `glass_` texture with a height map takes a shallow depth, and any other `glass_` texture stays flat. A player who turns Surface Depth off sees the same holes, without the inner walls.

Deep holes close when seen at a slant: from standing height, a grate floor shows what is under it only for the first few metres, then its inner walls fill every hole. For a grate to see through from farther off, use wider holes, a texture whose prefix carves less, or no height map.

Far off, where several texels share a pixel, such a hole is drawn shut in one even shade between the bars and the shadowed walls, so a distant grate does not flicker. This happens only where the grate's own walls would hide what is behind the hole from that angle:

- Seen square on, or at any angle that shows through, holes stay open however far off they are.
- A grate with no height map has no walls, so it is never filled.
- Holes that join up right across the tile, such as the gaps between vertical bars, are filled only at a slant across the bars, never along them. If they join up in both directions, they are never filled.
- Paint every bar texel higher than the holes. One black texel on a bar counts as the lowest bar, and then no hole is ever filled.

**What is not supported:**

- Shadows through a fence's holes: a see-through brush casts none at all.
- Reflections on glass, or of glass, whatever its `_s` and `_p` maps. A fence can be glossy. At reflection quality Medium and above, water and glossy floors reflect it with its holes.
- Glass that breaks, bends the view or tints light.
- See-through models and fluids: a class covers world and mover brushes only.
- Holes in TrenchBroom's view, or in the pictures `postretro map render` draws.
- A spawn point or teleport destination wholly inside a see-through world brush. Inside one thicker than the body, the engine treats the body as standing in the open.

### Model Materials

A model takes the same sibling maps a world texture does, so a character, a weapon and a wall painted from the same files look alike. Put each map beside the model's base-color PNG, named after it:

```
models/guard/
  scene.gltf
  body.png        base color, named by the glTF material
  body_n.png      normal map
  body_s.png      highlight brightness
  body_p.png      highlight sharpness
  body_t.png      highlight tint
  body_e.png      glow
```

Each map follows the rules in its section above: the same resolution as the base color, and linear color space for every map but `_e`. Use any subset. As on a wall, a material with no `_s.png` draws no highlight at all.

**Only sibling files count.** The engine does not read the normal, metallic-roughness, emissive or specular textures a glTF material names. To use a map that came with a model, save it as a sibling:

| The model's map | Sibling | Change |
|---|---|---|
| Normal | `_n.png` | Invert the green channel (see Normal Maps above) |
| Roughness | `_p.png` | Invert it (see Converting from PBR roughness and metallic above) |
| Metallic | `_t.png` | None |
| Emissive | `_e.png` | None |
| Specular | `_s.png` | Keep one channel, as grayscale |

**Starting from a painted texture.** For a model with only a flat-painted base color, `tools/gen_model_material_maps.py` writes a starting set: highlight maps from the paint's colors, glow from its small bright details, and relief along its panel lines.

```bash
uv venv && source .venv/bin/activate && uv pip install numpy Pillow
python3 tools/gen_model_material_maps.py <content-root>/models/guard/body.png
```

Pass `--no-normal` for a texture too detailed for drawn panel lines, and `--shaded` for one with painted shading or photo detail. Each run replaces the texture's whole set: it overwrites `_s`, `_p` and `_t`, and deletes any sibling it does not write — an `_e` when nothing glows, an `_n` with `--no-normal`, a `_t` with `--shaded` — even one you painted by hand. Run it first, then repaint any map it gets wrong, then bake.

**How models differ from walls:**

- **No tangents needed.** The engine works out each model's normal-map directions from its UVs, so export without tangents. One case needs care: where a model mirrors its UVs, so its left and right halves share one part of the texture, split the UVs along the mirror seam. An unsplit seam leaves the relief skewed on the row of triangles that touch it.
- **Highlight size without `_p.png`** is the default material's. A model's texture name carries no material prefix.
- **No Surface Depth.** A model ignores an `_h.png`.
- **Which lights glint.** A model shows a highlight only from a static light that is also casting the model's real-time shadow, as a door or platform does. At most ten lights do that at once, the nearest and most relevant first. A `_dynamic 1` light, an animated light and an area light light a model but never glint on it.
- **The weapon in the player's hand** takes its highlights from the lights that reach the player, and its glow blooms like any other.

#### Glow strength

A model's glow strength is a number named `emissive` in its glTF material's `extras`, the model's counterpart to `materials.toml`:

```json
"materials": [
  {
    "name": "Visor",
    "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
    "extras": { "emissive": 4.0 }
  }
]
```

In Blender, add a custom property named `emissive` to the material and export with custom properties included.

- **Defaults:** a material with an `_e` map and no value glows at `1.0`. A material with no `_e` map glows at `0`, whatever its value says.
- **Values:** a negative value reads `0`; a value above `64` reads `64`; a value that is not a number reads the default. Each logs a warning naming the model and the material.

#### Animated glow

The strength above is steady. To make a model pulse, flicker, change color or show a weapon's heat, declare a `glow` on its entity in script; it multiplies this strength. See [Model glow](scripting-reference.md#model-glow). A model placed with `prop_mesh` has no script entity, so it glows steadily. For a flickering lamp, give the lamp its own entity with `defineEntity`.

#### Baking model textures

The engine reads a model's maps from baked `.prm` sidecars, never from the PNGs. Map compilation bakes them for every `prop_mesh` model placed in the map. For any other model (a weapon, an enemy a script spawns), or to prepare a model without compiling a map, run:

```bash
bin/postretro bake-model-textures <scene.gltf>
```

**Bake again after you add, change or remove a sibling map.** The sidecar is named for the content of the whole set, so a changed set looks for a file that does not exist yet, and the model draws with a placeholder texture until you bake. A sibling the bake rejects does the same to its whole material, base color included: one whose size differs from the base color's, or a linear map saved with an sRGB tag. The bake names the file and what to change.

The helper writes `.prm` sidecars under your project's `baked/materials/`. Those files are runtime-required output, but they are regenerable and safe to delete whenever the source model or texture changes.

---

## Map Sealing

Your map must be a sealed, airtight box of brushes. The compiler flood-fills outward from outside the map and marks any reachable leaf as exterior — those leaves produce no geometry.

A **leak** is a gap in your brush hull. The flood pours through it and drops the faces of every room it reaches, so a room that leaks loses its walls.

**The build warns** for each point entity the flood reaches, naming its class and origin in map units:

```
[Compiler] Leak: entity 4 'light' at origin "128 640 64" is reachable from outside the map, so the faces around it are dropped. Run `postretro map leaks` on the map for its path out.
```

**A see-through brush seals nothing.** Glass in a window or a grate over a shaft leaves the opening open to the flood, even when another side of the brush is opaque, so close the map behind it with opaque brushes. A new texture alone can open a leak this way. When a leak's way out crosses a see-through brush, the warning names the brush and its texture (see [Fences, Grates and Glass](#fences-grates-and-glass)).

The build still succeeds. Pass `--fail-on-leak` to make a leak fail it, as a release check would.

**Checking a whole map.** `bin/postretro map check <map>` lists what is wrong with a map before you ship it or hand it on: leaks, entities that lack a key the engine needs, names that nothing answers to, missing textures, prefab instances that are out of date and the compiler's own warnings. It takes a folder of maps too. See `docs/map-agent-guide.md` for its rules.

**Finding the hole.** `bin/postretro map leaks <map>` reports each leaking entity with its path out, from the entity to the outside. It also names any see-through brush on the way. A room with no entity in it can leak without a warning; test it with `--from x,y,z`, a point inside the room in map units. `--pointfile` also writes the first path to `<map>.pts` beside the map. In TrenchBroom, choose File > Load Point File and open it: a line runs from the entity out through the hole. Seal the hole, save, and run `leaks` again; File > Unload Point File clears the line. See `docs/map-agent-guide.md` for its options and exit statuses.

`leaks` finds openings to the void, not faces the compiler dropped for another reason. A map it calls sealed can still lose a face.

---

## Cells and Portals

The compiler cuts your map's open space into cells: convex pieces joined by portals, the openings where a cut crosses open space. The engine draws what the camera can see through portals, streams baked lighting by cell, and slows enemies in cells no player can see (see [Enemies Out of Sight](#enemies-out-of-sight)). So how your map divides sets how much work each view costs.

The compiler first cuts open space in three places:

- **Large walls.** Along the planes of a wall's faces, which run on through its doorways and windows. Past each free end of a wall, so the space it hides falls in cells of its own. Small props and pillars never cut. A see-through brush never cuts or closes a doorway either, so a window hides nothing of the room behind it.
- **Doors.** Across every doorway a closed opaque door seals. A gate or glass door seals none, so it cuts nothing. A door with a glass panel cuts only along its opaque brushes.
- **The grid.** On grid lines every 1024 units, counted from the world origin along X and Y, whatever grid size TrenchBroom shows. Open space wider than one grid square is cut on these lines, so a cell in open space is about a square wide. The compiler skips a line that would leave a piece narrower than a quarter square, run along inside a wall, or cross mostly solid brushwork, so a cell can be wider there. The grid never cuts by height.

In open space more than three squares (3072 units) across, the grid cuts before the walls do, on lines that run almost wholly through open space. A wall standing in such a space then bounds cells only near itself, so some of the space it hides still draws. Rooms and arenas narrower than that are cut at their walls first.

Then the compiler undoes each cut whose two sides see each other almost everywhere, such as where a wall's plane runs on across open floor. A cut stays when:

- an opaque door seals it;
- a [`stream_split_volume`](#stream_split_volume) crosses it;
- undoing it would leave a cell whose open space is wider than one grid square.

So portals end up across sealed doorways, where a wall hides most of one side from the other, and on grid lines through open space wider than a square.

**Hang a door flush.** A closed opaque door hides the room behind it only when it meets or overlaps its frame, the floor and the other leaf on every side. Through any gap you can see the room, so the engine draws it, however thin the gap. When a mover fills its doorway but for a gap of up to about 4 units with a clear view straight through, the compiler warns and names each gap. It checks the mover where it stands at its first waypoint, the only place a closed door hides anything. It gives no warning when any gap is wider, which it reads as meant to be open, or when you can see through the mover itself, such as a portcullis. Nor does it warn about a mover wearing a see-through texture, or one that meets a see-through brush: see [Fences, Grates and Glass](#fences-grates-and-glass).

---

## Merging Brushes

Maps written by a script often build a wall or floor from many small brushes: a generator that lays a floor as a grid of tiles leaves hundreds of brushes where a handful would do. The compiler cuts cells at a wall built from many brushes much as it does at a wall built from one (see [Cells and Portals](#cells-and-portals)), so merging barely changes cells and portals. On one generated level of about 6,600 brushes, merging left about 3,900, and interior cells and portals each fell by about 4%. Merging still leaves far fewer brushes to edit.

`merge-brushes` joins such brushes for you, in the `.map` file itself:

```bash
bin/postretro map merge-brushes <content-root>/maps/<name>.map
```

On Windows, use `bin\postretro.exe`. The command needs only the map file. It prints how many brushes it merged away:

```
content/mymod/maps/arena.map: 412 brushes -> 268 (144 merged away)
  func_group: 31
  worldspawn: 113
Wrote content/mymod/maps/arena.map. Reopen it in TrenchBroom before saving there.
```

**Nothing you can see changes.** Two brushes merge only when together they are exactly one convex brush, and every face they share a plane on has the same texture with the same alignment, rotation and scale. The brushes do not have to be boxes: two halves of a ramp merge as well as two halves of a wall. Where the textures differ, or the result would not be convex, the brushes stay as they are.

**What it leaves alone:**

- Every brush entity other than worldspawn and groups. The brushes of a `fog_volume`, `fluid_volume`, `trigger_volume` or `kinematic_mover` each mean something on their own.
- Brushes in different entities. A brush in one group never merges with a brush in another group or in worldspawn. A TrenchBroom layer counts as a group here, so brushes in different layers never merge either.
- A group the file does not place clearly: two groups share one group id, or groups contain each other. TrenchBroom does not write such a file, but a script or a hand edit can. The command leaves those groups alone rather than guess, along with every copy of a linked group involved, and reports the brushes:

  ```
    12 brushes left alone: in linked groups whose copies differ or nest, or in groups the file does not resolve (duplicate group id, parent loop)
  ```
- The rest of the file. Comments, key order, the way numbers are written and line endings stay as they were. TrenchBroom's own `// brush N` comments are renumbered, as TrenchBroom itself would on its next save.

**Options:**

| Flag | What it does |
|------|--------------|
| `--check` | Change nothing. Report what would merge, and exit with status 1 if anything would. |
| `--linked-groups` | Also merge inside linked groups. See below. |
| `--json` | Print one JSON object, for scripts: the report, or the error when the command fails. The report's `warnings` list holds the warnings described under [Working alongside TrenchBroom](#working-alongside-trenchbroom). A failing command still prints its message as usual. |

The command exits with status 0 when it is done, 1 when it refuses or `--check` finds something to merge, and 2 for bad arguments or a file it cannot read as a map. It refuses a read-only file.

### Working alongside TrenchBroom

TrenchBroom does not notice when a map changes on disk. If the map is open while you run the command, TrenchBroom's next save puts the old brushes back. So:

1. Save the map and close it in TrenchBroom.
2. Commit it, so you can see exactly what the command changes and undo it.
3. Run `merge-brushes`.
4. Review the diff, then reopen the map.

Running the command again on a merged map changes nothing.

The command warns you when this goes wrong, and still runs:

- **TrenchBroom is running.** A write warns that TrenchBroom does not reload the map, so a save from it would undo the merge. Where the command cannot tell whether TrenchBroom is running, it prints a note saying so instead.
- **A save lost an earlier write.** When a TrenchBroom save has put back part of the last `postretro map` write, such as brushes an earlier merge removed, the command warns first and names each object lost. The warning repeats on every `postretro map` command until the map is written again. Redo any change you still want.

With `--json`, both appear in the report's `warnings` list as well as in the command's messages.

### Linked groups

The copies of a linked group must stay identical, or TrenchBroom stops treating them as linked. By default the command skips every linked group and tells you how many brushes that left:

```
  linked groups: skipped 60 brushes under 3 link ids; --linked-groups would merge away 40
```

With `--linked-groups`, a merge is made only when every copy of the group can make the same merge, and it is then made in all of them. Copies that have already drifted apart are reported and left alone, and so is a linked group inside another when the two are linked separately. A group that is simply part of a linked group merges with it.

### Shadow masks on merged faces

Each lit face can hold precise shadows for the highlights of up to four lights. Merging makes faces larger, so a merged face can fall within reach of more than four. The compiler then drops the lowest-ranked light from that face's owners and logs that a light `lost its specular mask channel` on that face: that light then casts no highlight on that face. This message is info-level, not a warning: it appears only with `-v` (`--verbose`) and does not count in the warning tally. Faces are cut per brush side and interior pocket, so which lights own a face can shift on any surface lit by more than four lights; four per face is the limit. On the level measured above, merging added two such drops. If you see one where it matters, split that brush again in TrenchBroom, or shorten a light's `_falloff_range`.

---

## Compilation Errors

| Error | Cause | Fix |
|-------|-------|-----|
| Missing `_falloff_range` on light | Every point/spot light requires `_falloff_range` (renamed from `_fade`; no alias) | Add `_falloff_range` to every `light` and `light_spot` |
| `period_ms` missing | A `*_curve` key is present but no cycle length | Add `period_ms` to the same entity |
| Lightmap atlas layer overflow | Too many surfaces at the current texel density, or a `_lightmap_scale` region too fine | Raise `--lightmap-density` (coarser texels), lower the region's `_lightmap_scale`, or split the map |
| Animated block count exceeds the block-table cap | More faces lie within animated lights' reach than the animated lightmap can hold | Shrink animated lights' `_falloff_range`, make some of them static, or split the map |
| `Leak: entity N '<class>' at origin "x y z" is reachable from outside the map` (a warning; an error under `--fail-on-leak`) | Gap in the brush hull, or a see-through brush in it | Run `bin/postretro map leaks <map> --pointfile` and load the point file in TrenchBroom to find the hole. See [Map Sealing](#map-sealing). |
| `Door gap: closed, kinematic_mover '<name>' leaves a narrow gap you can see straight through` (a warning) | A closed door stops a few units short of its frame, the floor or the other leaf, so the room behind it keeps drawing. The message gives each gap's width, side and position in map units | Extend the door or its frame until they meet, or overlap them. See [Cells and Portals](#cells-and-portals) |
| … `blocking_volume` … `blocks` must be `players` or `npcs`, or blank to stop both | `blocks` holds any other value, such as `player` or `all` | Use `players` or `npcs`, or clear the key to stop everyone |
| … `blocking_volume` … has no brushes | The entity owns no brush, so it would stop nobody | Tie a brush to it, or delete it |
| `ai_attack_pool` has an empty `member_tag` | An attack pool names no members | Set `member_tag` to the tag its enemies carry |
| … `ai_attack_pool` … share `_tags` … | Two attack pools carry the same tag, so a trigger on it would reach both | Give each pool its own tag |
| `ai_attack_pool` has a `member_tag` with whitespace | A member tag is one tag, so a space-separated list matches nothing | Set `member_tag` to a single tag with no spaces |
| … is ambiguous; these are equally close … (or … path reaches an ambiguous waypoint name …) | Two waypoints or destinations with the name are equally close to the entity that names them | Rename one, or group each with what refers to it. See [Copying a Group](#copying-a-group) |
| … `landmark` … is not in its own copy … | A copied group lost the `teleport_destination` its `landmark` names, and the closest one left is in another copy | Put the point back in the copy the error names first |
| … states `target_scope` `group`, but … holds no … tagged … | Nothing in the switch's or trigger's own group carries its `target_tag` | Tag the target, move it into the group, or leave `target_scope` unset to reach the whole map |
| `light_ramp_start` and `light_ramp_end` must satisfy … | A mover's ramp keys are out of order or outside `0`–`1` | Keep both between `0` and `1` with the start below the end, or remove them (see Movers: Lighting) |
| `light_ramp_start` (or `light_ramp_end`) value … is not a valid float, or … is not finite | A mover's ramp key is not a number, or is `nan` or `inf` | Write a number between `0` and `1`, or remove the key |
| `light_bounces` must be an integer of at least 0 | A mover's `light_bounces` is negative, fractional or not a number | Use a whole number, `0` or more, or remove the key or leave it empty |
| `light_bounces` … is too large | A mover's `light_bounces` is past 4294967295 | Use a smaller whole number: any count past the level's bounces already re-bakes them all |
| `light_poses` must be an integer of at least 2 | A mover's `light_poses` is `0`, `1`, negative, fractional or not a number | Use a whole number, `2` or more, or remove the key or leave it empty for the automatic count |
| `light_poses` … is too large | A mover's `light_poses` is past 16777217, the most poses a path can place; past it, neighbouring poses would fall on the same point of travel | Lower `light_poses` |
| … `light_poses` pose … within the band of a face or seam of the mover crossing it … | Two or more of the poses you set fall where one face of the mover passes through a lighting probe, or one falls there right next to an end of the path, so no pose can move clear of it without passing its neighbour | Set a lower `light_poses` so the poses lie further apart, set it to `2` to bake only the ends, or remove it for automatic placement |
| `--release` always bakes high fidelity; remove `--bake-fidelity` or `--release` | The build names both flags | Drop `--bake-fidelity` to ship, or drop `--release` for an everyday build |
| `--bake-fidelity` must be `low` or `high` | Any other value after `--bake-fidelity` | Use `low` or `high`, or leave the flag off for `low` |
| `--reflection-probe-tile must be one of 128, 256, 512` | Any other value after `--reflection-probe-tile` | Use `128`, `256` or `512`, or leave the flag off for `128` |
| mover poses' working set refused before the SH base gate … | The poses of every mover with `light_poses` set together, or every mover's placed poses with geometry poses included, need more memory than `--working-set-max-size` allows (16 GiB by default), before the rest of the lighting bake is counted. The error names those movers, the largest first, with each one's pose count and bytes | Lower `light_poses` on the named movers (a set count also places no geometry poses), or raise `--working-set-max-size` if the machine has the memory |
| SH base working-set gate refused before patch shading: estimated peak … exceeds budget … | The indirect lighting bake, including every pose of every mover, needs more memory than `--working-set-max-size` allows (16 GiB by default). On a map with movers it charges `--mover-payload-max-size` in full, three times over while the movers' lighting is assembled, and the error says so | Raise `--working-set-max-size` if the machine has the memory. Movers with many poses add to it, so a smaller `light_poses` on a long mover also helps. A `--mover-payload-max-size` raised past what the movers need costs three times the raise here; lower it to the Build Summary's block bytes plus headroom |
| MoverProbeChannel (id 57): the bounce and depth blocks would hold … past --mover-payload-max-size … | The movers' baked indirect lighting needs more memory than `--mover-payload-max-size` allows (256 MiB by default). The error names the mover whose lighting would pass the cap and the movers before it | Use `light_bounces 0` on the largest movers, fewer or smaller movers, or raise `--mover-payload-max-size`. Everyday builds bake one bounce per pose and `--release` bakes every bounce, so a shipped build can need more than an everyday one. Raising the cap raises the memory the SH base working-set gate predicts by three times the raise |
| Probes carry closed-pose depth, past the probe depth tile range | Movers reach into the lighting of more probes than the level can track | Use fewer movers, or move them where they block less of the level's light |
| PNG color-space validation failed | An `_s.png`, `_n.png`, `_h.png`, `_p.png` or `_t.png` carries an `sRGB` or `iCCP` chunk, or a `gAMA` that isn't ≈ 1.0 | Re-export the named files as linear PNG with no color-management metadata. The error lists every offending path |
| `_h.png` dimensions must match diffuse | A height map is a different resolution from its diffuse texture | Re-export the height map at the diffuse's exact dimensions |
| `_h.png` and `_s.png` share one specular slot and must have identical dimensions | A height map and its specular sibling disagree | Match them. The two are packed into one texture and cannot be resized independently |
| `_p.png` dimensions must match diffuse / `_t.png` dimensions must match diffuse | A smoothness or tint map is a different resolution from its diffuse texture | Re-export it at the diffuse's exact dimensions |
| `_p.png` and `_s.png` (or `_h.png`, `_t.png`) share one specular slot and must have identical dimensions | A smoothness or tint map disagrees with another sibling that is packed into the same slot (`_s`, `_h`, or each other) | Match all of them. They are packed into one texture and cannot be resized independently |
