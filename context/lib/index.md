# Postretro – Architecture Index

> **Use as a router:** pick 2–3 linked docs for the task, don't load everything.
> **Source of truth for:** product definition, architectural principles, and where contracts live.
> **Not for:** implementation details (load the specific doc instead).
> **Pre-stable note:** refactors may introduce breaking changes; update all call sites and related tests in the same change.

## Agent Router (Task → Minimal Docs)

- **Engineering conventions / code style** → `development_guide.md`
- **Crate layering / where new code goes / dependency direction** → `development_guide.md` §Workspace
- **Build and run commands / standard build configuration / which cargo profile and features to use** → `development_guide.md` §Build and run
- **Adding an engine command-line flag / `--help` text / unknown-flag rejection / flag registry `cli_flags`** → `development_guide.md` §Build and run (Command-line flags)
- **Worktree builds / where a worktree's `target/` goes / disk budget for parallel builds / A/B binaries from another commit** → `development_guide.md` §Worktree builds
- **Crate dependency graph / blast radius / what depends on X** → `crate-graph.md` (generated); live queries via `cargo run -p xtask -- crate-graph --rdeps <crate>`
- **Context file writing / updates** → `context_style_guide.md`
- **Testing** → `testing_guide.md`
- **Asserting on log output / log capture in tests** → `testing_guide.md` §3 · entry point `crates/test-log-capture`
- **Rendering pipeline / lighting** → `rendering_pipeline.md`
- **SH probe streaming / cluster residency / id-51 reach and lead L / cell-demand stage / read scheduling / streaming diagnostics and miss buckets / bounded SH pool / SH mandatory bound / whole-load SH bodies / `--whole-load-sh`** → `rendering_pipeline.md` §Cluster SH residency · ids 49/50/51, whole-load bodies: `build_pipeline.md` §PRL section IDs
- **Probe depth visibility / Chebyshev weight and its floor / direction-aware probe visibility / probe depth tiles (id 59) / moment-texel tile reference / runtime tile-reference rewrite / probe-weight IP rules (Square Enix '372)** → `rendering_pipeline.md` §4 (Probe depth moments, Direction-aware probe visibility) · format, bake and selection: `build_pipeline.md` §PRL section IDs · IP: `context/research/gi-rtx-lite/ip-check.md` §Piece 2
- **Lightmap/shadowmask residency / cell blocks / lightmap pool / bounded lightmap pool / lightmap pool bound / mask pool / vertex block table / lightmap miss policy / `POSTRETRO_LIGHTMAP_STREAMING` / shared SH+lightmap read issuer and drain budget** → `rendering_pipeline.md` §4 (Lightmap cell-block residency) · ids 22/42/51/58: `build_pipeline.md` §PRL section IDs
- **Frame capture / offscreen readback / headless (surfaceless) rendering** → `rendering_pipeline.md` §7.8
- **Render resolution / HiDPI / scene extent vs surface extent / integer upscale / native UI layer / covers-HUD effect switches** → `rendering_pipeline.md` §7.8 · `player_options.md` §4 · `ui.md` §5
- **Projectile visuals / emissive billboards / flipbook sprite bodies / mover-attached dynamic lights / impact-flash light / animated light radius** → `rendering_pipeline.md` §4, §7.4 · `resource_management.md` §6
- **PRL format / level compiler / runtime portal vis** → `build_pipeline.md` §PRL Compilation
- **Portal walk cost bound / bounded-region walk / seeded mirror entry / visible-set superset contract (what consumers may assume)** → `rendering_pipeline.md` §2
- **Cell→cell coupling relation (id 46) / audio occlusion foundation / per-player id-51 step for AI tick tiers, network relevance and VFX culling / no-PVS rule** → `build_pipeline.md` §PRL section IDs
- **Brush roles / which brushes participate in the BSP / occluder tier / which brushes shape cells and portals / cell ceiling and cell-grid pitch / grid first / occluder-tier collapse** → `build_pipeline.md` §Compiler pipeline · pitch per source format: §Source-format neutrality
- **Bake stage ordering / what a compiler stage may depend on / where atlas preparation runs / compile working-set budget / lightmap bake scale** → `build_pipeline.md` §Compiler pipeline
- **Bake ray tracing / BVH ray queries / watertight hit test and its tolerance τ / occluder cache / tracer epoch** → `build_pipeline.md` §Ray traversal
- **Lightmap exact skips / reach cull / coverage proof and hole warnings / destructible or openable static geometry versus bake culls** → `build_pipeline.md` §Compiler pipeline step 12 (Exact skips)
- **Mover lighting analysis / mover light gate / what baked light a mover blocks / mover-lighting Build Summary block / mover probe channel, mover state lighting, light ramp keys, closed-pose depth and live tiles (id 57) / mid-travel poses, `light_poses`, geometry knots, enclosed mid poses and edge copy / mover bake fidelity, `--bake-fidelity` / mover receiver backface ramp / mover probe channel memory, `--mover-payload-max-size`** → `build_pipeline.md` §Compiler pipeline step 12 (Mover light gate, Mover probe channel) · memos and `--bake-fidelity`: §Build Cache (Bake fidelity, CLI flags) · channel memory and its cap: step 12 (Mover probe channel, *Memory*), §CLI flags · runtime compose, t′ block and backface ramp: `rendering_pipeline.md` §4 (Mover state lighting) · residency, streamed id-57 payloads and ledger rows: `resource_management.md` §8.2 · modder keys (`light_bounces`, `light_poses`, `light_ramp_*`) and `--bake-fidelity`: `docs/level_design.md` Movers → Lighting, Common options
- **Build cache / warm vs cold builds / why a stage re-baked / cache disk footprint / stage epochs and keys** → `build_pipeline.md` §Build Cache
- **Local-edit warm builds / stable geometry identity / world probe lattice / diff-patched cache entries / SH ray-hit records / cache entry compression / cached vs fresh progress / Build Summary cost lines and re-partitions** → `build_pipeline.md` §Build Cache (Local-edit locality, Entry format), §Ray traversal (Answer contract), §Progress reporting, controls, and logging · author reading guide: `docs/level_design.md` §Compiling Your Map
- **Reflection-probe build cache / per-probe entries, hit-face summaries, primary-ray records and filings / probe re-shade and record judge / probe cache budget `--reflection-probe-cache-max-size` / probe tile size `--reflection-probe-tile`** → `build_pipeline.md` §Build Cache (Local-edit locality: Reflection-probe locality; Eviction; CLI flags) · tile size and facings: `resource_management.md` §5
- **Audio / spatial sound / positional sound events / descriptor sound fields / reverb zones** → `audio.md` · emitter token: `scripting.md` §12
- **Entity model / game objects / sprites** → `entity_model.md`
- **Particles / particle pool / what belongs in the registry versus outside it / emitter parameters at spawn** → `entity_model.md` §1, §8 · billboard draw: `rendering_pipeline.md` §7.4
- **Enemy AI / behavior state graph / transition guards / brain component** → `entity_model.md` §7c · `scripting.md` §11
- **Hierarchical enemy behavior / statecharts / nested activities / layers / committed attack phases** → `entity_model.md` §7c · `scripting.md` §11
- **Enemy combat pacing / attack budget / attack tokens / turns / refresh / `ai_attack_pool` / strafe and reposition / activity facing** → `entity_model.md` §7c (Engaged motion, Attack budget) · `scripting.md` §2 (Attack token declarations), §11 (attack turn facts), §12 (Entity addressing) · `build_pipeline.md` §Custom FGD
- **Enemy stances / poses / queued attack rows / typed attack handles** → `entity_model.md` §7c (Stances and attacks) · `scripting.md` §2 (Attack and stance declarations)
- **NPC tick tiers / engaged, idle and dormant / decide ticks / awareness meters / `alwaysActive` / `tacticalRange` / `ai_wake_lead` / replan budget** → `entity_model.md` §7c (Tick tiers) · dormant carry: `movement.md` §6 (Moving bases) · id-51 step: `build_pipeline.md` §PRL section IDs (Id-51 consumers)
- **Clip-timed attacks / clip events / `action.at` / `animationDone` / enemy clip time on the game tick** → `entity_model.md` §7c (Clip-timed attacks) · event format and converter: `resource_management.md` §7 (Clip events)
- **Build pipeline / FGD / TrenchBroom** → `build_pipeline.md`
- **Distribution / packaging a runnable build / `dist` payload layout / launcher / `.dist-incomplete` / which levels ship** → `build_pipeline.md` §Distribution packaging
- **SDK bundle / shipping the engine and content tools / why the SDK ships no game content / `content/dev` as engine-developer fixtures / the starter mod / `sdk-dist` / `sdk-check` (bundle acceptance outside the repository)** → `build_pipeline.md` §Distribution packaging (§SDK bundle)
- **Engine release / CI release workflow / version tags / release notes / `docs/changelog.md` / which platforms ship / why Linux is not shipped / unsigned bundles** → `build_pipeline.md` §Distribution packaging (§SDK release) · `.github/workflows/release.yml`
- **`postretro` CLI / binary and package names (`postretro`, `postretro-engine`) / `postretro.toml` project marker / project discovery / helper-binary resolution / why `xtask` cannot ship** → `build_pipeline.md` §Distribution packaging (§The project marker, §Why the tool is not xtask)
- **Player-data directory / where `settings.toml` and saves live / `--app-name` / per-game user directories** → `build_pipeline.md` §Distribution packaging (§Player-data directory) · `player_options.md` §2
- **Authoring launch against a project / `postretro run` / `--core-root` / `--install-root` / who supplies `--baked-root` and `--cache-dir`** → `build_pipeline.md` §Distribution packaging (§Authoring launch) · `ui.md` §5 · `docs/external-projects.md` (author-facing)
- **Where `.prm` sidecars live / materials-root derivation / mod root shape / `--baked-root` / game content in a repo outside the engine install** → `build_pipeline.md` §Baked texture mips
- **Editing a `.map` in place / `postretro map` / `merge-brushes` / lossless map parsing / byte-preserving edits / merging brushes / linked groups and tool edits / `// brush N` comments / `--json` report and exit status / map read verbs / descriptors and selectors / the `label` key / region membership / `render --marks` and its legend / edit verbs (`set`, `unset`, `add`, `remove`, `move`) / locked regions and `--force-lock` / map references and `--with-refs` / lost-write record / FGD key types** → `build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Custom FGD · entry `crates/tool/src/map/` · planned verbs, edit model and build order: `context/research/map-editor-cli.md` (draft)
- **Input format adapters / adding a new map source format / what Quake or TrenchBroom vocabulary may cross into shared compiler stages** → `build_pipeline.md` §Source-format neutrality
- **Input handling / gamepad / triggers / active pad / device family (glyph family by vendor id)** → `input.md`
- **Remapping / rebinding / key bindings / author default bindings / manifest `input` block / command relevance / tap-hold activators / controls panel / rebind capture / UI nav from the binding table / console menu conventions (restore focus, hold-to-repeat, nested groups, tabs, scroll, glyphs, text-entry shortcuts)** → `player_options.md` §6 · `input.md` §2, §5, §7 · `ui.md` §4, §4.1
- **Game saves / character, world and run slots / Continue and New game / `persist: "run"` / checkpoints / durable ledger document / save verbs** → `scripting.md` §5, §10.4 · `networking.md` §Session-state ledger · checkpoint spawns: `entity_model.md` §7b
- **Player options / settings persistence / mouse sensitivity / invert-Y / view_feel_scale** → `player_options.md`
- **Window modes / fullscreen / exclusive display mode / mode confirm / `--windowed`** → `player_options.md` §7 · `boot_sequence.md` §1 (Window mode) · `ui.md` §4.1
- **Accessibility preferences / OS preference seeding / `accessibility.*` slots / reduce motion / per-field settings fallback** → `player_options.md` §5, §2
- **Accessibility panel / `ui.openAccessibility` / accessibility field actions / missing-entry warning / first-launch panel hold** → `ui.md` §4.1 · `input.md` §5 · `boot_sequence.md` §First-launch hold
- **Area lights / polygon area light / `light_area` / `_glow` / brush-entity emitter / glow that follows its light / windowed reach / area-light reach tier** → `build_pipeline.md` §Custom FGD, §Compiler pipeline (Area lights), §Build Cache (Area-light reach tiers) · `rendering_pipeline.md` §4 (Static specular ownership, Promoted static lights), §7.3 (Area glow, glow table, PRL id 62) · `resource_management.md` §4.5 · `scripting.md` §12 (Entity addressing)
- **World static specular / which lights draw specular / shadowmask owners per face / unowned-means-no-specular** → `rendering_pipeline.md` §4 (Static specular ownership) · bake and format: `build_pipeline.md` §PRL (ShadowmaskAtlas ownership)
- **Specular highlight shape / texel-centre highlight / `render.specular.style` / per-texel smoothness and specular tint / `_p.png`, `_t.png` / PBR roughness and metallic conversion / mover register cliff and its screen** → `rendering_pipeline.md` §4 (Texel-centre highlight), §7.3 (Mover register cliff) · `resource_management.md` §4.7 · `scripting.md` §2 (Mod render profile) · slot format: `build_pipeline.md` §Baked texture mips · modder rules: `docs/level_design.md` Highlight Sharpness and Tint
- **Animated lightmap compact atlas / block table / section 25 paging / lightmap-family memory meter** → `rendering_pipeline.md` §7.1 (Animated lightmap compose), §7.8 (Lightmap-family byte meter) · format: `build_pipeline.md` §PRL section IDs
- **Emissive strength / `materials.toml` / `emissive_volume` / scripted glow / neon prefix retirement** → `resource_management.md` §4.5 · `build_pipeline.md` §Custom FGD, §Compiler pipeline step 9, §PRL section IDs · `scripting.md` §10.2a · forward volume table: `rendering_pipeline.md` §7.3 · flash clamp: `rendering_pipeline.md` §7.8 (Photosensitivity limiter) · co-op: `networking.md` §Presentation state
- **Photosensitivity / flash limiter / strobe safety** → `rendering_pipeline.md` §7.8 (Photosensitivity limiter)
- **Screen reader / assistive technology / accessibility snapshot / hidden-window adapter boot** → `ui.md` §4.2 · `boot_sequence.md` §Window visibility
- **Theme variants / high contrast / text scale / contrast diagnostic / focus visuals** → `ui.md` §1, §2
- **Captions / subtitles / sound-direction cues / mono audio / bus volume options** → `audio.md` §1 (Mixer bus tree), §5
- **Damage direction indicator / player damage bearing** → `networking.md` §Presentation events vs. replicated state
- **Impact burst / spark burst / observer impact cue / which peer spawns the burst / when an observer cue presents** → `networking.md` §Presentation events vs. replicated state
- **Remote presentation timeline / when a remote entity first draws / opening window / emergence offset / where a remote player's projectile first draws / held-gun launch point / projectile retirement at the drawn contact / host enemy animation and removal timing / in-flight baseline resends** → `networking.md` §Time sync, §Wire/codec invariants (Snapshot envelope), §Current contract (Join baseline budget) · observer cue tick per producer: §Message family · drawn flag, presentation surface, offset storage: `entity_model.md` §5
- **UI layer / HUD / widgets / theming / UI state binding / repeated rows (`forEach`)** → `ui.md`
- **Engine-owned assets / `core/` tree / built-in UI descriptors / splash image / where engine assets live vs. mod content** → `ui.md` §5 · `build_pipeline.md` §Distribution packaging
- **Resource management / textures / materials** → `resource_management.md`
- **Surface Depth / height maps / `_h.png` / texel-space parallax / per-texel surface carve / two-channel surface map** → `resource_management.md` §4.6 · `rendering_pipeline.md` §7.3 · bake and `.prm` format: `build_pipeline.md` §Baked texture mips
- **Texture memory accounting / per-slot or per-mip byte cost / what a level's textures cost** → `build_pipeline.md` §Baked texture mips (Byte accounting)
- **3D model / glTF import (scale, pivot, material format, shared clip libraries, Mixamo licence)** → `resource_management.md` §7
- **Scripting / primitives / SDK types / scripting crate boundaries / VM compile firewall** → `scripting.md`
- **SDK API style / typed handles vs strings / naming authoring options** → `scripting.md` §1 (Authoring API style)
- **Session players / player counts and statuses / `session.players` display list / per-tag occupancy (`occupancy.tag`) / all-players condition** → `scripting.md` §5 (Session players, Occupancy) · roster: `networking.md` §Session-state ledger · repeated rows: `ui.md` §1.1
- **Reaction dispatch model / event sources / dispatch scopes / reaction parameters / array bodies / where `wait` tails land, source classes and tail clocks** → `scripting.md` §12
- **System reactions / system steps in a sequence** → `scripting.md` §10.4
- **Per-player events / `players().on` / discrete `assistReceived` / `assistGiven` sources / reacting to one player's state in co-op / presenting on that player's machine** → `scripting.md` §12 (Player events) · delivery: `networking.md` §Presentation events vs. replicated state
- **Entity addressing / map members (`getMapEntities`) vs. groups (`npcs`, `players`) vs. subject tokens / per-member `.on` sources / spawned-NPC tags** → `scripting.md` §12 (Entity addressing)
- **Riders on movers / remote rider rebase / mover correction smoothing / presented mover pose / rider foot probes** → `networking.md` §Host-side remote-pawn presentation, §Snapshot apply ordering · `entity_model.md` §5 (Per-Entity Transform Interpolation) · local eye: `movement.md` §6 (Moving bases)
- **Client mover clock / predicted-tick clock / mover jitter on a client / lead control / client time scale / host input depth and adaptive target** → `networking.md` §Current contract (Predicted-tick clock), §Host input command queue (Lead control) · what the time-sync estimate still times: §Time sync · fixed-tick accumulator: `rendering_pipeline.md` §1
- **Netcode / multiplayer / co-op / replication / transport / wire format** → `networking.md` · simulated lag, dev lag proxy, `POSTRETRO_NET_LAG`, Network tab: §Testing the conditioned link
- **What reaches clients in co-op / networked-by-default classification / display copies / host-only light, fog, emitter changes as replicated state / join baseline budget / trigger presentation `audience`** → `networking.md` §Current contract · §Presentation events vs. replicated state · `scripting.md` §12 (Entity addressing)
- **Live introspection channel / observe-live / localhost debug socket / reading a running session's state over a socket** → `networking.md` §Not netcode: the live introspection channel
- **Joining a session / admission vs content parity / slot lifecycle / revealed term and revealed holds / host level change / host same-map restart and `Relevel` level life / what gates vs what replicates** → `networking.md` §Admission and content parity · §Slot lifecycle · §What gates, and what replicates instead
- **Leaving or ending a session / `leaveSession` / `endSession` / host-side endings / final character on close / role moving to single-player / client saves keeping their own world** → `networking.md` §Slot lifecycle (Leaving and ending a session), §Role model · verbs and warnings: `scripting.md` §10.4 · saves: `scripting.md` §5
- **Spawn-pose hint / a joining client's first view / spawn reservation before promotion / host-named loads and the client's frontend menu on join / backdrop vs played level** → `networking.md` §Slot lifecycle (Spawn-pose hint, The host names the next map, A host restart is a relevel) · `boot_sequence.md` §1 (Presented pose, `--connect` client) · host resolver `crates/postretro/src/spawn_pose.rs`
- **First-person weapon placement / viewmodel offset / where a weapon sits in view / placement vs view-feel / FP vs TP weapon vantage** → `networking.md` §Weapon placement is content
- **Third-person weapon mount / `mesh.mounts` / `muzzleSocket` / NPC carried weapons / weapon on a character's hand / per-rig weapon bakes and their file naming / retired `thirdPersonModel` / missing-mount warnings and `mesh` load rules** → `resource_management.md` §7 (Sockets, One bake per weapon and rig) · `entity_model.md` §Components (Weapon mounts, Weapon vocabulary) · peer resolution: `networking.md` §Weapon placement is content
- **Projectile fire origin / muzzle point / where a shot spawns / camera-eye vs barrel** → `networking.md` §Weapon placement is content (Fire origin composes on placement)
- **NPC shot origin / NPC muzzle / gun near-path gate / held shots, `attacksHeldInActivity` / fire only while aiming / reaction withholding an enemy's fire** → `entity_model.md` §Components (Weapon vocabulary, Weapon mounts), §7c (Sight sees movers, Clip-timed attacks) · `scripting.md` §11, §10.3 · bake `muzzle` socket: `resource_management.md` §7 · co-op: `networking.md` §Weapon placement is content
- **Weapon descriptor vocabulary / one canonical weapon type / no player-vs-enemy weapon kind / wield restriction as attribute** → `entity_model.md` §Components (Weapon vocabulary)
- **Remote fire rate under lag / activation start lane / client-tick cadence admission / starts, use, or drop lost to the playout trim** → `networking.md` §Combat authority · §Host input command queue
- **Weapon switch ordering / switch lane / switch declaration client tick (`WIRE_VERSION` 26) / switches riding Input (PRLC, `WIRE_VERSION` 33) / input applied in client-tick order after a stall / host and client active slot diverged (spawn active slot, active-slot re-sync)** → `networking.md` §Combat authority · §Host input command queue · §Version gates
- **Attack modes / persistent firing modes / `defineAttackMode` / mode selection and its commands / per-instance selection / modes vs augments** → `entity_model.md` §Components (Attack modes) · relevance: `input.md` §2 · authoring: `scripting.md` §2 (Attack-mode declarations) · co-op and version gate: `networking.md` §Combat authority, §Version gates
- **Weapon resources / ammo vs heat vs cell / overheat lockout / cell regen / holstered weapons cooling / weapon-resource HUD slots** → `entity_model.md` §Components (Weapon resources) · connected-client prediction: `networking.md` §Combat authority
- **Dynamic weapon accuracy / spread / bloom / recoil-as-accuracy-loss / movement inaccuracy / crosshair spread ring** → `entity_model.md` §Components (Weapon vocabulary — Dynamic accuracy) · `networking.md` §engine-randomness carve-out
- **Splash / AoE / area damage / blast radius / distance falloff / rocket explosion** → `entity_model.md` §Components (Splash / area effects)
- **Movers blocking shots and sight / mover-aware line of sight / client splash march and on-path credit** → `networking.md` §Combat authority, §World-LOS-only validation · `entity_model.md` §Components (Splash), §7c (Sight sees movers)
- **Damage types / defense layers / shields / armor / resist / points dealt / `grantLayer` / reaction body order** → `scripting.md` §2 (Damage type and defense layer declarations), §5 (Defense layer slots), §10.5, §10.8, §11 (Defense layers), §12 (Body order) · `entity_model.md` §Components (Defense layers and damage types) · co-op: `networking.md` §What gates, and what replicates instead
- **Status effects / damage over time / burn, shock, corrode / damaging fluids, lava, slime / script damage running impact policies** → `scripting.md` §2 (Impact-policy evaluation, Status declarations) · `entity_model.md` §Components (Status effects) · co-op: `networking.md` §What gates, and what replicates instead
- **Knockback / hit impulses / rocket jumping** → `entity_model.md` §Components (Knockback) · `movement.md` §6 · `networking.md` §Game-logic-owned apply invariant
- **Game / mod author docs (human-facing, not agent context)** → `docs/` — every command there must be runnable from an SDK bundle alone; `cargo run -p xtask -- …` never appears in it, and no command names `content/dev`, which the bundle does not ship
- **Game content in an author's own repository, outside an engine install (human-facing walkthrough)** → `docs/external-projects.md`; the contract behind it is `build_pipeline.md` §Baked texture mips and §Distribution packaging
- **Collision (world/entity)** → `entity_model.md` §7
- **Radial entity query / one-to-many overlap / all entities within radius / non-ray query family** → `entity_model.md` §7 (Radial entity overlap)
- **Navigation / navmesh / pathfinding representation / mover gates and lift links / enemies on movers / lift rides** → `build_pipeline.md` §Navigation bake · agent mover contact, pins, corpses on movers and dock state: `movement.md` §6
- **Multi-threaded AI pathfinding readiness / scheduling blocker** → `ai_pathfinding_mt_readiness.md`
- **Player life states / capability profiles / zero-HP policy / `setLifeState` / `respawn` / impact `source.inLifeState` / `source.setLifeState` / rejoin and reload remap** → `scripting.md` §12; elapsed/HUD clock: §5 · movement/posture: `movement.md` §2, §6 · host profile tables/replay: `networking.md` §What gates, and what replicates instead
- **NPC life states / enemy death, down and corpse stages / gibs / `defaultNpcLifeStates` / `target.setLifeState`, `target.inLifeState` / `entersLifeState` entry events, `npcEvents` / when a death settles / `progress` kill timing / stateless revive refusal / undeclared-death warning / corpse hit rules (`shots`, `splash`) / corpse budget, `corpses.budget`, `corpse_budget` / `keep_corpse` / rays-pass bit** → `scripting.md` §12 (NPC life states, Spawned NPCs and `progress`) · `entity_model.md` §7c (Life states and corpses) · `movement.md` §6 · co-op: `networking.md` §Combat authority · `corpse_budget` and id 52: `build_pipeline.md` §Custom FGD, §PRL section IDs
- **Revive / teammate assist / `assistable` / `assist` command, its engine default and relevance / assist accumulator and completion order / assist progress slots and HUD bars / helper-bar prediction / interaction-pair scope (`assist.helper`, `assist.target`) / per-pair authored values** → `scripting.md` §12 (Assist), §11, §5 · `input.md` §2 · `entity_model.md` §5 · co-op: `networking.md` §What gates, and what replicates instead, §Host input command queue, §Version gates · `ui.md` §3
- **Player movement / movement states / FPS feel / slide camera dip and FOV / sustained view pose (`viewFeel.pose`) / ledge focus** → `movement.md` (§1 for view feel)
- **Vault / mantle / ledge probe and its cast bound / vault path / leaving water by a ledge / vault camera pose (`pose.vault`, ledge focus)** → `movement.md` §4 (Vault), §1 · wire and correction band: `networking.md` §Snapshot apply ordering
- **Fire blocked by movement state / vault fire gate / vault entry cancelling a burst or charge / `charge.interruptedBy` / held presses and releases over a vault** → `movement.md` §4 (Vault, Firing) · host-remote ordering: `networking.md` §Combat authority · charge vocabulary: `entity_model.md` §Components (Weapon vocabulary)
- **Water / swimming / fluid, gravity and push volumes / push `force` / environment resolution / fluid surfaces, their motion, drift, wave, depth fog and reflections / fluid screen-space reflections (SSR), the screen march and `reflection_quality` tiers / planar water reflection, mirror view, one-plane selection and mirror crop / reflection live lighting and its per-probe sums pass / fluid baked light per vertex, install-time SH-lattice grid and its vertex cap / reflection probes and `reflection_volume` / probe capture exclusion and the `_reflection_capture` override / underwater tint and muffle** → `entity_model.md` §7 (Environment Volumes) · `movement.md` §4 (Environment resolution, Swim), §6 (Regional gravity and push, Steady drift) · authoring, face splitting, probe capture and ids 52–54: `build_pipeline.md` §Custom FGD, §Compiler pipeline, §PRL section IDs · `rendering_pipeline.md` §7.3a, §7.8 · reflection tier option: `player_options.md` §4 · probe records: `resource_management.md` §5 · `audio.md` §1 · co-op: `networking.md` §What gates, and what replicates instead · probe streaming: next entry
- **Reflection-probe streaming / probe pools per class (water, world-face) / slot ceilings / per-cell fit and pool bound / cell→probe relation / level-id→slot map / probe demand, capacity order, hysteresis and settle / install fade / reflection distance and its fade / miss draws unbound / exterior poses and `undemanded_without_cell` / probe-streaming IP rules / `POSTRETRO_REFLECTION_PROBE_STREAMING` / probe byte meter and ledger rows** → `rendering_pipeline.md` §4 (Reflection-probe residency), §7.3a (Probe streaming), §7.8 (Probe byte meter), §10 (Probe reader budgets) · pools, fit, sizing and modes: `resource_management.md` §5.3 · reflection distance: §5.4 · id 54 v4, the fit stage and the pool-memory Build Summary line: `build_pipeline.md` §PRL section IDs, §Compiler pipeline step 14 · settle answer: `boot_sequence.md` §1 (Settling)
- **Glossy world reflections / glossy overlay pass / `_s` as reflection mask / glossy floor screen-space layer, scene-colour chain and highlight-free colour / forward's static-diffuse output / coplanar-mover guard / on by default, `--no-glossy-reflections` opt-out, glossy test maps and reflection art direction** → `rendering_pipeline.md` §7.3a (Glossy world faces), §10 (Glossy layouts), §13 · opt-in, placement, capture, fit, reflection distance, opt-out, fixtures and art direction: `resource_management.md` §5.4 · residency and sums: §5.3 · id 54 v4 and the flag: `build_pipeline.md` §PRL section IDs, §Build Cache (CLI flags)
- **Teleporters / teleport / `trigger_teleport` / `teleport_destination` / classic vs seamless teleport / arm-disarm teleporter / `teleport` event / teleport reconcile, yaw stamp and observer cut / arrival sound** → `movement.md` §6 (Teleport) · `entity_model.md` §7 (Environment Volumes) · script surface: `scripting.md` §12 · co-op: `networking.md` §Current contract, §Snapshot apply ordering (incl. Joiner gate), §Host input command queue, §Host-side remote-pawn presentation · FGD and ids 51/55: `build_pipeline.md` §Custom FGD, §PRL section IDs · `audio.md` §4
- **Ghost links / seeing another room copy / ghost styles / descriptor `ghost` / ghost bus and `setGhostAudio` / `postretro/audio` / ghost draw order and ghost depth / ghost photosensitivity limit** → `entity_model.md` §7d · draw, sort and limiter: `rendering_pipeline.md` §7.9, §7.8 · `audio.md` §1 (Ghost bus) · replication and future relevance: `networking.md` §Current contract · `scripting.md` §2, §7, §12 · FGD and id 56: `build_pipeline.md` §Custom FGD, §PRL section IDs
- **Map-tooling markers / `map_region` / `map_note` / locked regions / see-through volumes in TrenchBroom / game config brush tags** → `build_pipeline.md` §Custom FGD, §Compiler pipeline step 1 · author-facing: `docs/level_design.md` §See-Through Volumes
- **Level seams / landmark level change / `level_seam` / seam arrival and arrival harvest / seam latch / `arrive` event / seam checkpoint and seam spawn set** → `entity_model.md` §7e · harvest order: `boot_sequence.md` §4 · co-op entry and ledger: `networking.md` §Slot lifecycle, §Session-state ledger · compile and id 61: `build_pipeline.md`
- **Projectile traps / `projectile_trap` / trap `fire` `start` `stop` / trap timing and latched requests / no-attacker trap shots / trigger `fire` command and command-to-kind vocabulary** → `entity_model.md` §Components (ProjectileTrap, Weapon vocabulary) · `scripting.md` §12 (Entity addressing) · FGD, trigger commands and id 44: `build_pipeline.md` §Custom FGD, §PRL section IDs · co-op: `networking.md` §Current contract
- **Entity facing / map yaw / `angle` `angles` `mangle` / model front vs view forward / `rotation_quat` vs `model_rotation_quat` / player body front and the body seam / `BodyFrame`** → `entity_model.md` §4 (Facing convention) · `build_pipeline.md` §Supported Map Formats · root-only yaw rest difference on a clip library: `resource_management.md` §7
- **Frame timing / game loop** → `rendering_pipeline.md` §1 · `entity_model.md` §5
- **CPU profiling / per-stage CPU timing / Tracy / GPU pass timing / Metal System Trace when timestamps are unsupported / perf measurement confounders / timed runs beside bakes / diagnostic env vars vs features** → `rendering_pipeline.md` §12 · `development_guide.md` §6.4
- **Camera-route playback / pose files / `generate-camera-route` / route recording / `--present-mode` / playback record and frame marks / playback trace reducer** → `rendering_pipeline.md` §12 (Camera-Route Playback) · drain-cap seed `POSTRETRO_PLAY_DRAIN_CAP_MIB`: `rendering_pipeline.md` §4 · seed rule: `development_guide.md` §6.4
- **Memory accounting / what uses GPU and host memory / memory ledger, `unclaimed` and `unattributed` / pool slack in physical bytes / Metal `currentAllocatedSize` / memory window event / memory measurement verb** → `rendering_pipeline.md` §12 (Memory Accounting) · `unsafe` exception: `development_guide.md` §3.5 · live section: `networking.md` §Not netcode: the live introspection channel
- **Telemetry / `POSTRETRO_TELEMETRY` / typed event envelope / `run_start` and `run_end` / running level / live `events` verb and telemetry ring / log capture for agents / telemetry reducer** → `development_guide.md` §6.5 · live verb: `networking.md` §Not netcode: the live introspection channel · test hub: `testing_guide.md` §3 (Telemetry assertions)
- **Boot / startup / splash / level-load sequence / mod loading** → `boot_sequence.md`
- **Settling / level reveal / settle chokepoint and timeout / presented pose / first complete frame** → `boot_sequence.md` §1 (Settling) · streamed settle sets: `rendering_pipeline.md` §4 · co-op reveal: `networking.md` §Slot lifecycle
- **Level-load timing / log line C / dispatch, bundle, commit-frame, prep-kind and unload marks / where load time goes** → `boot_sequence.md` §Startup timing vocabulary
- **Staged level load / staged parse hand-outs / engine load pool / prep checks / upload thread / commit frame and counted fallbacks / load state machine, generations, cancellation and retirement / load failure route / uncaptured wgpu errors during a load / loading beside a running level** → `boot_sequence.md` §2, §3, §4 · per-load renderer sets, install pipelines, off-main set build: `rendering_pipeline.md` §3 · shared model cache: `resource_management.md` §8.2
- **Loading screen / loading tree pools / `loading.progress` / phase-weighted level-load progress / supersede keeps the tree / mod `uiImages` / lazy loading-only images (decode on tree choice, release at load end, level-tree promotion)** → `boot_sequence.md` §1 (Loading screen), §2 · `ui.md` §5
- **Full-window tree background / `Tree.background` / cover-fit image beneath a UI tree** → `ui.md` §1
- **Experimental spikes / build-to-learn specs** → `experimental_spikes.md`
- **3rd party library docs** → use `context7` tool (wgpu, winit, kira, glam).

---

## 1. Product Definition

**Retro-inspired FPS engine** — a hybrid of new and old. Doom/Quake boomer shooter with a cyberpunk aesthetic. Monster closets and scripted reveals are first-class set-pieces rather than engine-fighting workarounds, making for theatrical gameplay experiences. Inspired by retro look and feel but game design is a meaningful iteration beyond games of the period.

**Aesthetic:** Low-poly 3D environments + blocky pixelated textures; with modern embellishments like baked volumetric indirect lighting (octahedral irradiance probe volumes), normal-mapped surfaces, dynamic direct lighting, and billboard sprite volumetrics that react to light.

**Architectural northstar:** Lean, wgpu-driven pipeline — not a resource heavy modern engine with retro filters. Near-instant boot, tiny binary, and _some_ retro filters, but used sparingly.

### 1.1 Targets and altitude

Design inputs for every renderer, baker, and netcode decision, not stretch goals.

- **Pre-RTX.** No dependence on hardware ray-tracing APIs. Lightweight ray work is in bounds when bounded and either offline in the baker, a cheap runtime trace against baked structures (BVH, SDF, probe volumes), or a screen-space march against the current frame's depth on gated fragments under a fixed step budget. Each screen-space use needs owner sign-off; fluid reflections are the first, and up-facing glossy world faces the second (`rendering_pipeline.md` §7.3a). Mac/Metal is a perf target.
- **Ambitious perf inside that era.** Bake over compute. Bound every bake and pass to where the player can be and see: no probes or texels in the void outside the hull, no bake rays through solid geometry or past a light's reach. Measure, don't assume.
- **2 GB VRAM.** A loaded level's resident GPU memory fits 2 GB. Every large allocation draws on that one pool.
- **Smooth PvE co-op.** Prediction, reconciliation, and interpolation done well, validated at realistic latency. PvP, live service, and full lag compensation stay non-goals (§4).
- **Altitude.** Destination clear → build the full shape in strides. Cut breadth before correctness or performance (`development_guide.md` §1.3).

---

## 2. Architectural Principles

| Principle | Invariant |
|-----------|-----------|
| **Renderer owns GPU** | All wgpu calls live in the renderer module. Other subsystems never touch wgpu types. |
| **Baked over computed** | Spatial data and indirect lighting are baked offline; portal traversal normally computes visibility per frame from baked portal geometry. Defined fallback cases use per-cell AABB frustum culling; an over-budget walk falls back too, bounded to frustum-culled sets that drive drawing and fog reach. Direct light may be baked (static lightmaps; baked layers for movers) or evaluated at runtime — whether a light is authored static (baked) or dynamic (runtime) is an **authoring choice, not an engine rule**. The one engine invariant: a physical light's contribution must never be **double-counted on a given receiver** — overlapping static and dynamic light must not over-brighten the same fragment. Lighting techniques compose additively in the forward pass. |
| **Physical bake, stylized runtime** | Bake-time light transport may be physical: area emitters, soft shadows, coloured multi-bounce, energy conservation. Runtime shading stays a closed retro material vocabulary, never PBR (`rendering_pipeline.md` §13). Glossy world faces borrow PBR specular's image-based half, with no BRDF, roughness or metallic input. An input only the compiler reads widens transport, not that vocabulary. |
| **Defaults for novices, controls for experts** | Every author-facing control ships a default that looks right untouched; experienced authors opt into range. Look and mood live with the map or its assets, never in compiler flags — flags trade bake quality for time. |
| **Designers over structure** | Code structure never blocks a designer. If the engine can make a placement work, it does; load errors are for placements that cannot work. |
| **Subsystem boundaries** | Renderer, audio, input, game logic are distinct modules with explicit contracts. |
| **Frame ordering** | Input → Game logic → Audio → Render → Present. Later stages depend on earlier ones. |
| **No `unsafe`** | The crate stack provides safe APIs. If `unsafe` appears necessary, stop and consult the project owner. |
| **Primitive surface is a contract** | Engine parameters exposed as scripting primitives carry API contracts. Changing semantics, valid ranges, or clamping behavior requires updating the scripting surface — SDK types, validation rules, and reaction constructors — in the same pass. |

---

## 3. Baked Data Strategy

Single authoring pipeline today: TrenchBroom `.map` → `prl-build` → `.prl`. Engine loads `.prl` as the sole runtime map format. One input format is a content decision, not an architectural one — the compiler's `format/` adapter translates source vocabulary to canonical engine terms so a second front end can target PRL without touching a shared stage. See `build_pipeline.md` §Source-format neutrality.

prl-build uses a BSP tree as a compiler intermediate to produce cells, portal geometry, and per-cell draw chunks. The runtime consumes cells, a cell locator, portals, and BVH arrays; it does not load or walk BSP nodes for rendering or visibility. Portal traversal normally computes visibility; solid-cell, exterior-camera, and no-portals cases fall back to per-cell AABB frustum culling, as does an over-budget walk — bounded frustum-culled sets, one for drawing and one for fog reach. Designed to subsume all baked data in engine-native coordinates. See `build_pipeline.md`.

### PRL baked data

| Data | Source |
|------|--------|
| Geometry | prl-build (brush-volume BSP → brush-side projection → pack) |
| BSP tree | prl-build (compile-time scaffolding only; not emitted as runtime spatial sections) |
| Visibility | prl-build (portal generation — runtime traverses portal graph each frame) |
| Cell locator | prl-build (compiler BSP-derived point-to-cell decision tree) |
| Light entities | FGD entities parsed and translated to canonical format at compile time |
| Indirect lighting | DDGI-style octahedral irradiance probe atlas, with per-probe depth moments and sparse per-direction depth tiles, baked from canonical lights |
| Fog volumes | FGD fog entities + `FogCellMasks` over runtime cells |
| Acoustic zones | FGD brush entities intended to resolve through runtime cells for reverb |
| Reflection probes | prl-build: probes derived per up-facing fluid surface and, unless `--no-glossy-reflections`, per coplanar glossy world-face group, overridden by `reflection_volume` brushes, captured at compile time into colour and distance tiles, fit per camera cell and streamed per class at runtime |

Full detail (section inventory, SectionId registry): `build_pipeline.md`.

---

## 4. Non-Goals

- General-purpose game engine
- General-purpose / extensible ECS framework — archetype storage, query planner, system scheduler, modder-defined component types. Internal storage *is* data-oriented (dense per-kind component columns); the component *vocabulary* is engine-closed. See `entity_model.md` §1.
- Deferred rendering
- Runtime level compilation
- General-purpose multiplayer — deterministic lockstep / rollback, competitive PvP, matchmaking, anti-cheat, peer-to-peer topologies, full server-rewind lag compensation. Authoritative client-server **co-op** is in scope.
