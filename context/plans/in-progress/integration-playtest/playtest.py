#!/usr/bin/env python3
"""One-sitting playtest of the integration branch. See TEST-PLAN.md.

    python context/plans/in-progress/integration-playtest/playtest.py setup
    python context/plans/in-progress/integration-playtest/playtest.py auto
    python context/plans/in-progress/integration-playtest/playtest.py session

Runs one build or bake at a time, and stops only the processes it started.
Standard library only.
"""

import argparse
import datetime
import json
import os
import re
import shutil
import signal
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
MAPS = ROOT / "content" / "dev" / "maps"
OUT = ROOT / "target" / "playtest"
RESULTS = OUT / "results.md"
EXE = ".exe" if os.name == "nt" else ""
BIN = ROOT / "target" / "debug"
ENGINE = BIN / ("postretro-engine" + EXE)
TOOL = BIN / ("postretro" + EXE)
PRL_BUILD = BIN / ("prl-build" + EXE)
ENGINE_FEATURES = "dev-tools,observability,capture"
NICHE_MAP = ROOT / "context/plans/in-progress/portal-area-cut-retirement/niche-repro.map"

REQUIRED_MAPS = [
    "campaign-test", "combat-demo", "movement-feel",
    "seam-pair-a", "seam-pair-b",
    "slope-course", "blocking-volumes-test", "mover-pins",
    "glossy-reflections-test", "scripted-capture", "emissive-volumes-demo",
    "spawner-test", "e24-environment-test", "anim-demo",
    "playtest-groups", "playtest-niche",
]
# The Stress Test bake takes far longer than all the others together.
OPTIONAL_MAPS = ["stress-warren-hallway-inspection", "reflection-lake-test",
                 "kinematic-platform", "ghost-links"]

DRY = False


def say(text=""):
    print(text, flush=True)


def shown(cmd):
    return " ".join('"%s"' % c if " " in c or "[" in c else c for c in cmd)


def rel(path):
    try:
        return Path(path).relative_to(ROOT).as_posix()
    except ValueError:
        return str(path)


def run(cmd, log=None, env=None, check=True):
    """Run to completion from the repository root."""
    cmd = [str(c) for c in cmd]
    say("$ " + shown(cmd))
    if DRY:
        return 0
    merged = dict(os.environ, **(env or {}))
    if log:
        with open(log, "w", encoding="utf-8", errors="replace") as handle:
            code = subprocess.call(cmd, cwd=ROOT, env=merged, stdout=handle,
                                   stderr=subprocess.STDOUT)
    else:
        code = subprocess.call(cmd, cwd=ROOT, env=merged)
    if code != 0 and check:
        sys.exit("FAILED (exit %d)%s" % (code, ": see " + rel(log) if log else ""))
    return code


def stop_tree(child):
    """Stop a process this script started, and its children."""
    if child.poll() is not None:
        return
    if os.name == "nt":
        subprocess.call(["taskkill", "/T", "/F", "/PID", str(child.pid)],
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        os.killpg(child.pid, signal.SIGTERM)
    child.wait()


def launch(args, env=None):
    """Open a windowed engine through `postretro run` and wait for it to close."""
    cmd = [str(TOOL), "run", "--install-root", "."] + [str(a) for a in args]
    prefix = "".join("%s=%s " % kv for kv in (env or {}).items())
    say("$ " + prefix + shown(cmd))
    if DRY:
        return
    merged = dict(os.environ, **(env or {}))
    merged.setdefault("RUST_LOG", "info")
    log = OUT / "engine-last.log"
    with open(log, "w", encoding="utf-8", errors="replace") as handle:
        child = subprocess.Popen(cmd, cwd=ROOT, env=merged, stdout=handle,
                                 stderr=subprocess.STDOUT,
                                 start_new_session=os.name != "nt")
        try:
            code = child.wait()
        finally:
            stop_tree(child)
    say("Engine closed (exit %s). Log: %s" % (code, rel(log)))


def prl(name):
    return "content/dev/maps/%s.prl" % name


# ---------------------------------------------------------------- setup

def build():
    run(["cargo", "build", "-p", "postretro-engine", "--features", ENGINE_FEATURES])
    run(["cargo", "build", "-p", "postretro-level-compiler", "--bin", "prl-build"])
    run(["cargo", "build", "-p", "postretro-script-compiler", "--bin", "scripts-build"])
    run(["cargo", "build", "-p", "postretro-cli"])


def stage_groups_map():
    """Write content/dev/maps/playtest-groups.map with the map CLI itself."""
    name = "content/dev/maps/playtest-groups.map"
    target = ROOT / name
    if target.exists():
        say("%s exists, kept (delete it to start over)" % name)
        return
    if not DRY:
        shutil.copyfile(HERE / "playtest-groups.ts", MAPS / "playtest-groups.ts")

    def cli(verb, *args):
        run([TOOL, "map"] + verb.split() + [name] + list(args))

    floor, wall = "DebugTextures/debug_floor_grey", "DebugTextures/debug_ceiling_grey"
    cli("new")
    cli("brush room", "0,0,0..1280,768,256", "--wall", "16", "--texture", floor)
    cli("set", "class:worldspawn", "data_script=playtest-groups.ts")
    cli("add", "player_spawn", "--origin", "96,384,40")
    cli("add", "light", "--origin", "640,384,224", "light=220", "_falloff_range=1400", "_color=255 255 255")

    cli("group", "--name", "blast_door")
    into = ["--into", "group:blast_door"]
    cli("brush box", "240,112,0..272,176,96", "--texture", "DebugTextures/debug_ceiling_red", *into)
    cli("add", "kinematic_mover", "brush[240,112,0..272,176,96]", "name=door",
        "path=closed", "speed=1", "move_mode=once", "start_on_spawn=0", "_tags=door", *into)
    cli("add", "kinematic_waypoint", "--origin", "256,144,48", "name=closed", "next=open", *into)
    cli("add", "kinematic_waypoint", "--origin", "256,144,144", "name=open", *into)
    cli("add", "light_dynamic", "--origin", "256,208,112", "light=250",
        "_falloff_range=200", "_color=80 200 255", *into)
    cli("brush box", "240,240,32..272,256,64", "--texture", "DebugTextures/debug_ceiling_yellow", *into)
    cli("add", "switch", "brush[240,240,32..272,256,64]", "target_tag=door",
        "target_scope=group", "command=start", "fire_mode=multiple", "rearm_ms=250", *into)

    cli("group", "--name", "dart_trap")
    into = ["--into", "group:dart_trap"]
    cli("brush box", "224,480,0..288,544,8", "--texture", "DebugTextures/debug_ceiling_purple", *into)
    cli("add", "trigger_volume", "brush[224,480,0..288,544,8]", "activation=touch",
        "fire_mode=multiple", "rearm_ms=1000", "_tags=plate", *into)
    cli("add", "projectile_trap", "--origin", "256,640,48", "angles=0 90 0",
        "weapon=enemy_rifle", "_tags=launcher", *into)
    cli("add", "light", "--origin", "256,576,160", "light=250", "_falloff_range=220",
        "_color=255 64 32", "_start_inactive=1", "_tags=warning", *into)

    # One plain copy and one linked copy of each group.
    # By id: every copy keeps its group's name. #1 is the door, #2 the trap.
    for group in ("group#1", "group#2"):
        cli("clone", group, "--by", "384,0,0")
        cli("clone", group, "--by", "768,0,0", "--linked")
    run([TOOL, "map", "check", name], check=False)


def stage_maps():
    stage_groups_map()
    if not DRY:
        shutil.copyfile(NICHE_MAP, MAPS / "playtest-niche.map")


def bake(names):
    failed = []
    for name in names:
        source = "content/dev/maps/%s.map" % name
        log = OUT / ("bake-%s.log" % name)
        if run([PRL_BUILD, source, "-o", prl(name), "--no-tui"], log=log, check=False):
            failed.append(name)
            continue
        if not DRY:
            text = log.read_text(encoding="utf-8", errors="replace")
            found = re.findall(r"^.*(?:Warnings:\s*\d+|Door gap).*$", text, re.M)
            for line in found[-4:]:
                say("    " + line.strip()[:200])
    if failed:
        say("BAKE FAILED: %s (logs in %s)" % (", ".join(failed), rel(OUT)))
    return failed


def cmd_setup(args):
    if not args.no_build:
        build()
    stage_maps()
    failed = bake(args.maps or REQUIRED_MAPS + (OPTIONAL_MAPS if args.all else []))
    if failed:
        sys.exit(1)


# ---------------------------------------------------------------- automated

def headless(name, spec, env=None):
    path = OUT / ("%s.json" % name)
    if not DRY:
        path.write_text(json.dumps(spec, indent=2), encoding="utf-8")
    return run([ENGINE, "--headless", rel(path)], log=OUT / (name + ".log"),
               env=env, check=False)


def cmd_auto(args):
    """Every map loads and ticks; then the captures, if there is a GPU."""
    summary = []
    for name in REQUIRED_MAPS:
        spec = {"map": prl(name), "ticks": 120,
                "dump": {"cap": 0, "events": False, "slots": False}}
        code = headless("smoke-" + name, spec, env={"RUST_LOG": "warn"})
        summary.append((name, "ok" if code == 0 else "FAILED"))
    if not args.no_gpu:
        if not DRY:
            (OUT / "captures").mkdir(parents=True, exist_ok=True)
        for spec in sorted((HERE / "runspecs").glob("*.json")):
            code = run([ENGINE, "--headless", rel(spec)],
                       log=OUT / (spec.stem + ".log"), check=False)
            summary.append((spec.stem, "ok" if code == 0 else "FAILED"))
    say()
    for name, state in summary:
        say("  %-36s %s" % (name, state))
    say("Logs and pictures: %s and target/" % rel(OUT))


# ---------------------------------------------------------------- manual steps

# (id, PR, title, how to launch, what to check)
#   launch: None = no engine; list = arguments for `postretro run`
STEPS = [
    ("entry", "784", "Level entry: boot, menu, reload, quit", [], [
        "Boot shows the menu over a complete backdrop (no pop-in or half-lit frame).",
        "LEVEL SELECT: Moody Vibe, Combat Arena (and Stress Test, if baked) each appear complete: no camera jump, no enemy mid-move, no lurch.",
        "(Stress Test, `setup --all`) the longest pause is on the first shown frame. Is it noticeable?",
        "Holding move/fire/jump while loading does nothing, then behaves normally.",
        "Loading screen is the logo (same size as the boot splash) with a thin dev progress bar.",
        "In Combat + Emissive press Alt+Shift+L: the reload also arrives complete.",
        "Quit to menu (Esc) and start another level.",
    ]),
    ("seam", "784", "Level seam pair", [prl("seam-pair-a")], [
        "Go through the seam door A to B and back: it still shows a loading screen, and each side arrives complete.",
    ]),
    ("logo", "784", "Loading logo on the glossy map", [prl("glossy-reflections-test")], [
        "The logo does not change size between boot and level loading.",
    ]),
    ("play", "783", "Ordinary play still works, and matches the captures", [prl("e24-environment-test")], [
        "Move, fight, reload, switch weapons; movers and a level change behave as before.",
        "Compare target/playtest/captures/*.png with play at the same spots: emissive (1 s), spawner (4 s), e24 (4 s). Run `open-captures`.",
        "Bone socket: anim-demo-tick-*.png shows the magenta marker in the grunt's right hand (image left).",
    ]),
    ("glow", "main", "Model glow (merged with capture and settling)", [prl("combat-demo")], [
        "Fire the rifles: heat glow builds and cools; plasma vents glow; no glow is stuck or missing on the first shown frame.",
        "Lights that follow a glow (rocket, plasma bolts) pulse with it. Repeat after Alt+Shift+L and after minimising and restoring.",
    ]),
    ("blocking", "782", "Blocking volumes", [prl("blocking-volumes-test")], [
        "Alt+Shift+B: outlines red, purple and green, each easy to tell apart.",
        "Bay 1 (red) holds you, shots pass. Bay 2 (green) lets you through. Bay 3 (purple) holds you, the enemy walks out.",
        "Run, dash, jump, slide at them: never through. Corner and diagonal never slip.",
        "Vault-height volume: no vault (block beside it vaults). Flat top: a jump lands on it.",
        "Pit: drop (G) against the west cell keeps the weapon; from 1 m back it lands on your side; east cell drop is retrievable.",
        "Enemy room: the enemy goes round the west end, never through. No enemy stands still near a corner.",
    ]),
    ("slopes", "781", "Slope course", [prl("slope-course")], [
        "Ramps to 50 deg feel flat; 55-69 slows and reads as effort; 70 slips; 71+ slides. Bob and run animation match.",
        "Uphill jumps and dashes feel right; compare dashing up 50 and 55.",
        "Crests and ramp tops: no launch. All stairs run without a stall. 50 cm ledge steps up, 55 cm does not.",
        "Chase room: two enemies take the 60 deg ramp, the brute goes the 30 deg way (its bursts of speed are its authored leap).",
    ]),
    ("reload", "781", "Slope retune by script reload", [prl("slope-course")], [
        "Lead the brute round. When prompted here, the script raises its climbAngle to 60: it takes the 60 deg ramp without a respawn.",
    ]),
    ("groups", "785", "Map groups: three doors, three dart traps", [prl("playtest-groups")], [
        "South side: each yellow switch (E) moves only its own red door, and the blue light rides that door.",
        "North side: each purple plate fires only its own dart and lights only its own red lamp.",
        "Restart the level (Esc menu) and repeat: still one copy per switch and plate.",
    ]),
    ("niche", "789", "Small openings", [prl("playtest-niche")], [
        "All four niches in the south wall draw lit, never the background colour, from the spawn and from closer and oblique views.",
    ]),
    ("doorgap", "789", "Door gap on mover-pins", [prl("mover-pins")], [
        "Station c6 (west of the OPEN switch): the closed door's 1 unit gap at floor and lintel shows the floor/wall beyond, not background colour.",
        "The mover still opens and auto-closes without pushing into you.",
    ]),
    ("mirror", "783", "(optional) Mirror shadow timing", [prl("reflection-lake-test")], [
        "Options: reflection VERY HIGH. In still water your shadow from a baked light does not lag behind you.",
    ]),
    ("tb-groups", "785", "TrenchBroom: copy groups yourself", None, [
        "Run `trenchbroom` first. Open content/dev/maps/playtest-groups.map.",
        "Duplicate a blast_door group, then Create Linked Duplicate of it; edit the linked one; save.",
        "Duplicate a dart_trap group the same two ways; save.",
        "Run `rebake playtest-groups`, then `step groups`: every copy drives only its own door/trap.",
        "`target_scope` is a dropdown on switch and trigger_volume.",
    ]),
    ("tb-cli", "786", "TrenchBroom: maps the map CLI wrote", None, [
        "playtest-groups.map (written wholly by `postretro map`) opens under Postretro with no notices; groups and linked copies look right.",
        "Save with no edit: only the // Generator: line changes (compare with `git diff --no-index` against a copy).",
        "Editing one linked copy changes the others it is linked to.",
        "New Map preselects the Valve format.",
        "Before phase 4: on a linked lamp, protect `light` in every copy, change it in one, save; the others keep their values.",
    ]),
    ("tb-volume", "782", "TrenchBroom: blocking_volume class", None, [
        "Open blocking-volumes-test.map: volumes draw see-through; `blocks` offers players and npcs. Do not save.",
    ]),
]

COOP = [
    ("coop-volumes", "782", "Co-op against barriers", "blocking-volumes-test", [
        "Client runs and dashes into bay 1, bay 3, corner, diagonal: clean stop, no rubber-banding. Bay 2 does not tug.",
    ]),
    ("coop-slopes", "781", "Co-op on slopes (client is the climber)", "slope-course", [
        "No rubber-banding on ramps, stairs, curbs. Client: full speed to 60, half at 70, climbs 71, slips at 75. Host still stops at 69.",
    ]),
    ("coop-groups", "785", "Co-op scoped switches", "playtest-groups", [
        "Client presses a switch: only that door moves, on both machines.",
    ]),
    ("coop-levels", "784/783", "Co-op joins and level changes", "campaign-test", [
        "Client joins at the right pose; host changes level and the client follows with no wrong placement.",
        "Each sees the other's body and weapon; the client's own first-person weapon draws and glows.",
    ]),
]


def record(step_id, pr, title):
    if DRY:
        return
    answer = input("Result [p]ass / [f]ail / [s]kip, then a note: ").strip()
    verdict = {"p": "PASS", "f": "FAIL", "s": "SKIP"}.get(answer[:1].lower(), "SKIP")
    note = answer[1:].strip(" :-,")
    with open(RESULTS, "a", encoding="utf-8") as handle:
        stamp = datetime.datetime.now().strftime("%m-%d %H:%M")
        handle.write("- %s **%s** `%s` (PR %s) %s %s\n" % (stamp, verdict, step_id, pr, title, note))


def banner(step_id, pr, title, checks):
    say()
    say("=== %s (PR %s): %s" % (step_id, pr, title))
    for check in checks:
        say("  [ ] " + check)


def with_brute_retune():
    """Raise the brute's climbAngle on request, and always put the file back."""
    script = ROOT / "content/dev/scripts/slope-course.ts"
    original = script.read_bytes()
    changed = original.replace(b"climbAngle: 35", b"climbAngle: 60")
    if changed == original:
        say("climbAngle: 35 not found in %s; edit it by hand" % rel(script))
    if DRY:
        return
    cmd = [str(TOOL), "run", "--install-root", ".", prl("slope-course")]
    say("$ " + shown(cmd))
    with open(OUT / "engine-last.log", "w", encoding="utf-8", errors="replace") as handle:
        child = subprocess.Popen(cmd, cwd=ROOT, stdout=handle, stderr=subprocess.STDOUT,
                                 start_new_session=os.name != "nt")
        try:
            input("When the brute is on its way round, press Enter to set climbAngle 60...")
            script.write_bytes(changed)
            say("Saved. Watch the brute, then close the game.")
            child.wait()
        finally:
            script.write_bytes(original)
            stop_tree(child)


def do_step(step):
    step_id, pr, title, args, checks = step
    banner(step_id, pr, title, checks)
    if args is not None:
        if args and not DRY and not (ROOT / args[0]).exists():
            say("Missing %s: run `setup --all` or `rebake <name>`." % args[0])
            return
        if not DRY:
            input("Press Enter to launch (close the game when done)...")
        if step_id == "reload":
            with_brute_retune()
        else:
            launch(args)
    record(step_id, pr, title)


def done_steps():
    if not RESULTS.exists():
        return set()
    text = RESULTS.read_text(encoding="utf-8")
    return set(re.findall(r"\*\*(?:PASS|FAIL)\*\* `([^`]+)`", text))


def cmd_session(args):
    done = set() if args.again else done_steps()
    for step in STEPS:
        if step[0] in done:
            continue
        do_step(step)
    say()
    say("Solo steps done. Then: release, and host/join for co-op.")


def cmd_step(args):
    steps = {s[0]: s for s in STEPS}
    if args.id not in steps:
        sys.exit("Unknown step. One of: " + ", ".join(steps))
    do_step(steps[args.id])


def cmd_list(args):
    for step_id, pr, title, _, checks in STEPS:
        banner(step_id, pr, title, checks)
    for step_id, pr, title, _, checks in COOP:
        banner(step_id, pr, title + " [two machines]", checks)


def cmd_coop(args):
    host = args.command == "host"
    for step_id, pr, title, name, checks in COOP:
        banner(step_id, pr, title, checks)
        if not DRY:
            answer = input("Enter to %s this map, s to skip: " % args.command).strip()
            if answer.lower() == "s":
                continue
        extra = ["--host"] if host else ["--connect", "%s:27015" % args.address]
        env = {"POSTRETRO_NET_LAG": "75"} if not host and args.lag else None
        launch([prl(name)] + extra, env=env)
        record(step_id + "-" + args.command, pr, title)


def cmd_release(args):
    run(["cargo", "build", "--release", "-p", "postretro-engine"])
    run(["cargo", "run", "--release", "-p", "postretro-script-compiler", "--bin", "scripts-build",
         "--", "--in", "content/dev/start-script.ts", "--out", "content/dev/start-script.js"])
    banner("release", "784", "Release engine", [
        "Loading screen shows the logo and NO progress bar; levels from the menu still arrive complete.",
    ])
    engine = ROOT / "target" / "release" / ("postretro-engine" + EXE)
    launch(["--engine", rel(engine)])
    record("release", "784", "Release engine")


def cmd_trenchbroom(args):
    cmd = [TOOL, "trenchbroom", "install", "--install-root", "."]
    if args.force:
        cmd.append("--force")
    run(cmd)


def cmd_rebake(args):
    bake([args.map])


def cmd_open_captures(args):
    for folder in (OUT / "captures",):
        say(str(folder))
        if not DRY and folder.exists():
            if os.name == "nt":
                os.startfile(folder)  # noqa: B606
            else:
                subprocess.call(["open" if sys.platform == "darwin" else "xdg-open", str(folder)])


def main():
    global DRY
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--dry-run", action="store_true", help="print commands, run nothing")
    sub = parser.add_subparsers(dest="command", required=True)
    setup = sub.add_parser("setup", help="build once, write the test maps, bake")
    setup.add_argument("--all", action="store_true", help="also bake the optional maps")
    setup.add_argument("--no-build", action="store_true")
    setup.add_argument("--maps", nargs="+", help="bake only these")
    setup.set_defaults(func=cmd_setup)
    auto = sub.add_parser("auto", help="headless load of every map, then captures")
    auto.add_argument("--no-gpu", action="store_true", help="skip the captures")
    auto.set_defaults(func=cmd_auto)
    session = sub.add_parser("session", help="walk the solo steps not yet judged")
    session.add_argument("--again", action="store_true")
    session.set_defaults(func=cmd_session)
    step = sub.add_parser("step", help="one solo step")
    step.add_argument("id")
    step.set_defaults(func=cmd_step)
    sub.add_parser("list", help="every check").set_defaults(func=cmd_list)
    host = sub.add_parser("host", help="co-op steps as host")
    host.set_defaults(func=cmd_coop)
    join = sub.add_parser("join", help="co-op steps as client")
    join.add_argument("address", help="the host's IP address")
    join.add_argument("--lag", action="store_true", help="add 75 ms each way")
    join.set_defaults(func=cmd_coop)
    sub.add_parser("release", help="release-engine check").set_defaults(func=cmd_release)
    tb = sub.add_parser("trenchbroom", help="install the TrenchBroom game from this checkout")
    tb.add_argument("--force", action="store_true")
    tb.set_defaults(func=cmd_trenchbroom)
    rebake = sub.add_parser("rebake", help="bake one map again")
    rebake.add_argument("map")
    rebake.set_defaults(func=cmd_rebake)
    sub.add_parser("open-captures").set_defaults(func=cmd_open_captures)

    args = parser.parse_args()
    DRY = args.dry_run
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(errors="replace")
    OUT.mkdir(parents=True, exist_ok=True)
    try:
        args.func(args)
    except KeyboardInterrupt:
        sys.exit("\nStopped.")


if __name__ == "__main__":
    main()
