"""The scripted-run capture maps for videos in slow motion, and for a crowd of
particles, one builder each.

Imported by `gen_scripted_run_fixtures.py`, which is the script to run, beside
`scripted_run_maps.py`, which holds the others.
"""

from scripted_run_brushwork import Map
from scripted_run_maps import DARK, ENABLED, FOG


def slow():
    m = Map(
        "scripted-run-slow",
        """
Scripted-run capture fixture: things in even motion, for videos in slow motion.
The gallery, y 0 to 192: two traps fire along +x, one after the other. The rocket is
  a green sprite with a blue light, flies level and is spent after 3 m. The first
  ends in the open. The second meets the far wall, with a red flash. All along
  their way a ghost link draws them a second time, 60 units up. A camera by the left
  wall, facing -y, sees the flight side on. The player spawns facing the near wall,
  where a green panel that camera does not see shows how their eye moves.
The stage, y 208 to 496, seen from x 8, z 64, facing +x: a red block that slides, a
  magenta enemy that walks to and fro, and one blue particle that rises.
The closet, y 512 to 576, holds the level's one baked light. Crawl holes join the
three, out of every view, so the level has portals and streams.
""",
        "Tests: scripted_run_video_rocket.rs,\nscripted_run_video_poses.rs.",
        **DARK,
    )
    crawl = (0, 24, 0, 64)
    grey = {wall: "grey" for wall in ("far", "right")}
    m.shell("gallery", (0, 0, 0), (320, 192, 160), holes={"left": crawl}, textures=grey)
    m.shell("stage", (0, 208, 0), (256, 496, 160), holes={"right": crawl, "left": crawl})
    m.shell("closet", (0, 512, 0), (96, 576, 96), holes={"right": crawl})
    m.solid("landmark", (0, 56, 52), (8, 72, 68), "green")
    m.entity("player_spawn", origin="64 64 24", angles="0 180 0", entity_class="croucher")
    # A trap that starts with the level fires after its phase, then on each interval.
    for x, tag, phase in ((100, "spent", 0), (240, "striking", 500)):
        m.entity(
            "projectile_trap", origin=f"{x} 64 60", angles="0 0 0", weapon="trap_launcher",
            start_on_spawn=1, phase_ms=phase, interval_ms=60000, _tags=tag,
        )
    m.volume(
        "ghost_link", "flight", (64, 40, 44), (320, 88, 76), name="flight", landmark="flight_from",
        target="flight_to", enabled_on_spawn=1, ghost_style="plain",
    )
    for end, z in (("from", 40), ("to", 100)):
        m.entity("teleport_destination", origin=f"192 64 {z}", name=f"flight_{end}", angles="0 0 0")
    m.volume(
        "kinematic_mover", "slider", (136, 248, 104), (152, 264, 120), "red",
        name="slider", path="slider_a", speed=3, move_mode="ping_pong", start_on_spawn=1, _tags="slider",
    )
    m.entity("kinematic_waypoint", origin="144 256 112", name="slider_a", next="slider_b")
    m.entity("kinematic_waypoint", origin="144 440 112", name="slider_b")
    m.entity("walker", origin="128 440 4", angles="0 -90 0", _tags="walker", **ENABLED)
    m.entity("riser", origin="96 296 8")
    m.light("48 352 100", 400, 300, "light_dynamic")
    m.light("48 544 72", 100, 60)
    # The bake only prepares the textures of models that the map itself places.
    m.prop("72 552 24", "actor")
    return m


def history():
    m = Map(
        "scripted-run-history",
        """
Scripted-run capture fixture: one view of everything whose picture owes something
to the frames drawn before it, or to a clock. The map has no player_spawn.
The hall, x 0 to 1800, y 0 to 480, z 0 to 200, seen from x 8, y 240, z 72, facing
+x and a little down, 60 degrees wide:
  two mirror pools side by side, the right one 8 units lower,
  a red block sliding above the right pool, which mirrors it,
  blue particles of one burst, rising between the pools,
  a green fog volume, high on the left, that thickens over 0.8 s,
  a glow panel in its emissive volume, high in the middle, that brightens with it,
  a grey panel, high on the right, which a trap hits: a flash widens on it for 1.5 s,
  on the left, 12 m off, an enemy whose clip changes on its own, first without a
  fade and then with one,
  at the far end, more than 40 m off, the same enemy again, and one that walks to
  and fro on its right.
The closet, y -72 to -8, holds the level's one baked light and joins the hall by a
crawl hole out of view, so the level has a portal and streams.
""",
        "Tests: scripted_run_video_history.rs.",
        data_script="../scripts/scripted-run/history.luau",
        **DARK,
    )
    crawl = (0, 24, 0, 64)
    m.shell(
        "hall", (0, 0, 0), (1800, 480, 200), holes={"right": crawl}, textures={"floor": "black"},
        pools=[(140, 300, 40, 220, -42), (140, 300, 260, 440, -34)],
    )
    m.shell("closet", (0, -72, 0), (96, -8, 96), holes={"left": crawl})
    m.solid("glow panel", (500, 216, 130), (508, 264, 170), "glow")
    m.solid("flash panel", (420, 20, 110), (428, 140, 190), "grey")
    m.volume("fluid_volume", "right pool", (140, 40, -42), (300, 220, -10), fluid="mirror")
    m.volume("fluid_volume", "left pool", (140, 260, -34), (300, 440, -2), fluid="mirror")
    m.volume(
        "kinematic_mover", "slider", (412, 152, 52), (428, 168, 68), "red",
        name="slider", path="slider_a", speed=3, move_mode="ping_pong", start_on_spawn=1, _tags="slider",
    )
    m.entity("kinematic_waypoint", origin="420 160 60", name="slider_a", next="slider_b")
    m.entity("kinematic_waypoint", origin="420 60 60", name="slider_b")
    m.entity("sparks", origin="330 280 8")
    m.volume("fog_volume", "fog", (280, 330, 100), (360, 430, 150), density=0, **FOG, tint="0 255 0", _tags="fog")
    m.volume("emissive_volume", "glow volume", (492, 212, 126), (512, 268, 174), _tags="glow")
    m.entity(
        "projectile_trap", origin="380 80 150", angles="0 0 0", weapon="flare_launcher",
        start_on_spawn=1, phase_ms=0, interval_ms=60000,
    )
    facing = {"angles": "0 180 0"}
    m.entity("switcher", origin="480 400 4", **facing, _tags="near", **ENABLED)
    m.entity("pacer", origin="1640 230 4", angles="0 -90 0", _tags="pacer", **ENABLED)
    m.entity("switcher", origin="1640 400 4", **facing, _tags="far", **ENABLED)
    m.light("330 280 100", 200, 120, "light_dynamic")
    m.light("430 400 120", 200, 140, "light_dynamic")
    m.light("1560 240 150", 400, 350, "light_dynamic")
    m.light("48 -40 72", 100, 60)
    # The bake only prepares the textures of models that the map itself places.
    m.prop("72 -48 24", "actor")
    return m


def trigger():
    m = Map(
        "scripted-run-trigger",
        """
Scripted-run capture fixture: one rocket that sets off a script, beside a player who
acts and an enemy that lives on.
The range, y 0 to 256: the player spawns facing +x, a launcher in hand. The fuse
  stands 2.7 m ahead: a one-hit NPC whose death runs the reaction. Behind it an
  enemy walks to and fro.
The stage, y 400 to 656, seen from x 8, y 528, z 64, facing +x, starts and ends what
  the reaction does. South to north: a white light that turns red and pulses for
  good, a green fog volume with no density until then, and a white light that plays
  one animation, which ends between two ticks, and is blue from then on.
The closet between them holds the level's one baked light, and keeps the flash of the
rocket, which reaches 8 m, off the stage. Crawl holes join the three, so the level
has portals and streams.
""",
        "Tests: scripted_run_video_light.rs,\nscripted_run_video_frames.rs.",
        data_script="../scripts/scripted-run/trigger.luau",
        **DARK,
    )
    crawl = (0, 24, 0, 64)
    m.shell("range", (0, 0, 0), (320, 256, 160), holes={"left": crawl}, textures={"far": "grey"})
    m.shell("closet", (0, 272, 0), (96, 384, 96), holes={"right": crawl, "left": crawl})
    m.shell("stage", (0, 400, 0), (256, 656, 128), holes={"right": crawl}, textures={"far": "grey"})
    m.entity("player_spawn", origin="32 64 24", angles="0 0 0", entity_class="rocketeer")
    m.entity("fuse", origin="140 64 0", angles="0 180 0", _tags="fuse trigger", **ENABLED)
    m.entity("walker", origin="250 230 4", angles="0 -90 0", _tags="walker", **ENABLED)
    m.light("200 128 140", 200, 200, "light_dynamic")
    m.light("216 432 64", 200, 70, "light_dynamic", _tags="started")
    m.volume("fog_volume", "fog", (120, 508, 40), (200, 548, 88), density=0, **FOG, tint="0 255 0", _tags="fog")
    m.light("216 624 64", 200, 70, "light_dynamic", _tags="finite")
    m.light("48 328 72", 100, 60)
    # The bake only prepares the textures of models that the map itself places.
    m.prop("72 328 24", "actor")
    return m


def crowd(name, has_player):
    m = Map(
        name,
        """
Scripted-run capture fixture: one burst of more colliding particles than a tick may
trace, in the middle of the first room, y 0 to 128. Those that keep their collision
stay on its walls. Those that lose it go through, some into the empty second room,
y 144 to 272. The closet, y 288, holds the level's one baked light. Crawl holes join
the three, so the level has portals and streams.
"""
        + ("The player stands in the first room, facing +x.\n" if has_player else "The map has no player_spawn.\n"),
        "Tests: scripted_run_crowd.rs.",
        **DARK,
    )
    crawl = (0, 24, 0, 64)
    m.shell("crowded", (0, 0, 0), (160, 128, 128), holes={"left": crawl})
    m.shell("beyond", (0, 144, 0), (160, 272, 128), holes={"right": crawl, "left": crawl})
    m.shell("closet", (0, 288, 0), (96, 352, 96), holes={"right": crawl})
    if has_player:
        m.entity("player_spawn", origin="32 64 24", angles="0 0 0")
    m.entity("crowd", origin="96 64 64")
    m.light("48 320 72", 100, 60)
    return m


def crowd_with_player():
    return crowd("scripted-run-crowd", True)


def crowd_alone():
    return crowd("scripted-run-crowd-alone", False)


MAPS = (slow, history, trigger, crowd_with_player, crowd_alone)
