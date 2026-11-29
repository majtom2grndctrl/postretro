# Changelog

What changed in each SDK release, newest first. **Upgrading** lists the steps
someone holding the previous version's bundle takes.

## Unreleased

### Upgrading

Only the TrenchBroom game needs action: its editor models moved under
`sdk/TrenchBroom/assets/`. TrenchBroom's games folder is
`~/Library/Application Support/TrenchBroom/games/` on macOS and
`%AppData%\TrenchBroom\games\` on Windows.

1. **If you copied the game there** (a folder such as `Postretro` holding
   `GameConfig.cfg`, `postretro.fgd` and `models/`, or only some of them),
   delete that folder and copy the new bundle's whole `sdk/TrenchBroom/`
   folder there as `Postretro`. If you had changed `searchpath` in the old
   `GameConfig.cfg`, change it in the new one too.
2. **If you linked `Postretro` to the old bundle's `sdk/TrenchBroom/`**, point
   the link at the new bundle's. If the new bundle replaced the old one at the
   same path, the link already reaches it.
3. **If you loaded only `postretro.fgd` under another game**, your maps work as
   they are. To get see-through volumes and editor models, install the game as
   "Setting Up TrenchBroom" in `docs/level_design.md` describes. Then, with
   each map closed, change its first line from `// Game: <other game>` to
   `// Game: Postretro`.
4. **Check it.** Restart TrenchBroom and open a map. A `fog_lamp` draws as a
   small diamond, not a box, and the View menu lists the Region and Volume
   tags. If the entity browser has no `map_region`, the map still loads an old
   `postretro.fgd`: choose the new one under Entity Definitions in the Entity
   inspector.

### Added

- `postretro-tool map merge-brushes <map>` joins brushes into fewer convex
  brushes in the `.map` file without changing how the level looks; fewer
  brushes compile to fewer cells and portals. See "Merging Brushes" in
  `docs/level_design.md`.
- `map_region` (a named, optionally locked space) and `map_note` (a text note)
  mark up a map for tools. The compiler ignores both. See "Regions and notes"
  in `docs/level_design.md`.
- See-through volumes in TrenchBroom: fog, fluid, trigger and other region
  brush entities draw see-through, and each kind gets a View-menu toggle that
  hides it so clicks reach what is inside. See "See-Through Volumes" in
  `docs/level_design.md`.

### Changed

- The TrenchBroom game installs as the whole `sdk/TrenchBroom/` folder. Its
  editor models moved from `models/` to `assets/models/`, where TrenchBroom
  looks for them, so `fog_lamp` and `fog_tube` draw as models instead of boxes.
  See "Setting Up TrenchBroom" in `docs/level_design.md`.
- `dist` leaves `Thumbs.db`, `__pycache__`, `node_modules`, `.venv`, `*.pyc`
  and editor or merge backups (`*~`, `*.swp`, `*.orig`) out of player
  payloads, as it already did `.DS_Store`.

### Fixed

- `dist` no longer fails when it cannot finish deleting the payload it
  replaces. It warns and leaves the old tree beside the new payload as
  `.<package>.deleting-<number>`; the next run removes it. See
  `docs/distribution.md`.

## 0.1.0 — 2026-11-25

First SDK release.
