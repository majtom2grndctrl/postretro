# Integration playtest

One sitting that covers draft PRs 781–786 and 789, plus `main` through the
0.4.0 release, on the branch `claude/compassionate-hamilton-n2iy4m`. Delete
this folder once the PRs have landed.

The script is `playtest.py` here. It builds one engine with every feature, bakes
each map once, opens the game for each step, and records pass, fail or skip with
your note in `target/playtest/results.md`.

## Before you start

- Check out the branch. Every older `.prl` must be rebuilt; `setup` does that.
- Python 3 on `PATH`. Close other cargo builds.
- TrenchBroom 2026.2 for part 4. A second machine for part 6.

PowerShell, from the repository root (the same commands work in zsh):

```powershell
$P = "context/plans/in-progress/integration-playtest/playtest.py"
```

In zsh, write `P=context/plans/in-progress/integration-playtest/playtest.py`.
`python $P --dry-run <command>` prints what a command would run.

## 1. Build and bake (unattended)

```powershell
python $P setup
```

One build, then one bake at a time. `setup --all` adds the optional maps,
among them the Stress Test, whose bake took over 25 minutes on a 4-core cloud
machine. A failed bake is a finding: the log is in
`target/playtest/`.

`setup` also writes `content/dev/maps/playtest-groups.map` with the map CLI, so
a map that fails to appear is a finding against PR 786. `postretro map check`
runs on it and should report no errors. The `playtest-*` files it puts in
`content/dev/maps/` are scratch: do not commit them, and delete them before
running the test suite again.

## 2. Automated (unattended, needs the GPU)

```powershell
python $P auto
```

Loads every map headless for two seconds, then takes the scripted-run captures.
All rows should say `ok`. Look at the pictures:

```powershell
python $P open-captures
```

The `scripted-capture` pictures should show the scene at the start and after one
second, with particles, lights and fog as in play.

Optional, a few minutes: the GPU tests that the cloud run could not reach.

```powershell
$env:POSTRETRO_REQUIRE_GPU = "1"
cargo test -p postretro-engine --features dev-tools,capture,observability --test "scripted_*" -- --ignored
Remove-Item Env:POSTRETRO_REQUIRE_GPU
```

## 3. Solo play

```powershell
python $P session
```

It walks the steps below in order, prints what to check, and launches the right
map. Stopping is safe: run `session` again and it resumes at the first step
without a pass or fail. `step <id>` repeats one.

| Step | PR | What it checks |
|---|---|---|
| `entry` | 784 | A classic level entry still reads as one |
| `seam` | 784 | Level seam pair |
| `logo` | 784 | Logo size across boot and load |
| `play` | 783 | Ordinary play, captures against play, bone socket |
| `glow` | main | Model glow after the merge |
| `blocking` | 782 | Invisible walls |
| `slopes`, `reload` | 781 | Slope feel, enemies, script reload |
| `groups` | 785 | Copies of a door and a trap stay independent |
| `niche`, `doorgap` | 789 | Small openings and door gaps |
| `mirror` | 783 | Optional; needs `setup --all` |

Keys: WASD, Space, Left Shift (hold to run, tap to dash), C crouch, E use,
G drop, R reload, wheel or number keys for weapons, Esc menu, Shift+Esc quit.
Alt+Shift: B blocking volumes, L cycle level, backquote diagnostics.

For `doorgap`, also read the `setup` output: the `mover-pins` bake should print
one door-gap warning, for `mp_c6_door`, and no other map in the list should.

## 4. TrenchBroom

```powershell
python $P trenchbroom
python $P step tb-groups
python $P step tb-cli
python $P step tb-volume
```

`trenchbroom` installs this checkout's game definition into TrenchBroom. If it
refuses because your SDK install owns the game folder, add `--force`, and run
the install again from the SDK afterwards.

## 5. Release engine

```powershell
python $P release
```

A second, release-profile build. Quit the game when done.

## 6. Two machines

Both on the same commit. On the client, `python $P setup --maps spawner-test`
builds everything and bakes one small map; then copy the other `.prl` files from
the host's `content/dev/maps/`. Do not bake those again: a mismatch refuses the
join. Allow UDP 27015 through the host's firewall.

```powershell
# Host
python $P host
# Client
python $P join 192.168.1.20 --lag
```

Each walks four maps: barriers, slopes, scoped switches, joins and level change.

## Covered elsewhere or left out

- **Automated rows** of every brief: the full suite passed on this branch
  (23,702 tests, no failures) with no GPU, so GPU-gated tests skipped.
- **E25 manual rows 1–4** belong to later checkpoints, not to PR 784.
- **E26 phases 4 and later** (prefabs) and E22's map tool step are not built.
  Renaming a waypoint in one of several copies with the CLI is therefore still
  judged across the whole map.
- **789, your door study map** lives in your game repository. Rebuild it and
  look for four glows from its spawn and from (1024, 330, 24) facing south.

## Known limits, not failures

- Drops can pass a low wall on slopes; items rest only on ground up to 50°.
- Nothing warns about a blocking volume over a seam arrival.
- An enemy has no route off a face that ends at a low curb.
- A captured billboard has no tint; a capture's animation clock is one tick
  early.
- A client loading a level the host cancels carries on loading.
- On a client, weapons carried by others show their glow at rest.
