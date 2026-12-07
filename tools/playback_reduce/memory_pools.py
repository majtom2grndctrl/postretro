"""Memory mode's pool block: per pool and part over a group of windows, with
slack read against each part's own physical bytes. `memory_summary` calls it.
"""

from .common import is_int, nearest_rank


def p50(values):
    return nearest_rank(values, 50)


def pool_key(pool):
    ident = pool.get("pool") or {}
    return (ident.get("kind"), ident.get("section"))


def room_summary(room):
    """A row's free room without its run listing."""
    if not isinstance(room, dict):
        return None
    return {k: v for k, v in room.items() if k not in ("runs", "listed_all")}


SPARE_NOTE = ("the spare layer a repack moves through: never free and never live, so it "
              "holds no slack")


def room_layout(row):
    room = row.get("room")
    return room.get("layout") if isinstance(room, dict) else None


def held_room(row):
    """Room a layered part holds for demand not yet placed: not free, so
    never slack. Other layouts hold none."""
    room = row.get("room")
    if room_layout(row) == "layers" and is_int(room.get("held_room_bytes")):
        return room["held_room_bytes"]
    return 0


def slack_figures(rows):
    """A part's slack at its last window and its least slack over every
    window, in the pool's own physical bytes.

    Slack is capacity less live less held room. The least slack takes each
    window's tighter reading: capacity less high-water, or less live and held
    room at the close. A spare part has none. A window with no high-water is
    left out of the least slack and counted, never read as 0."""
    last = rows[-1]
    if room_layout(last) == "spare":
        return {"slack_bytes": None, "slack_min_bytes": None, "slack_note": SPARE_NOTE}
    capacity = last.get("capacity_bytes") or 0
    least = [(r.get("capacity_bytes") or 0)
             - max(r["high_water_bytes"], (r.get("live_bytes") or 0) + held_room(r))
             for r in rows if is_int(r.get("high_water_bytes"))]
    return {
        "slack_bytes": capacity - (last.get("live_bytes") or 0) - held_room(last),
        "slack_min_bytes": min(least) if least else None,
        "slack_note": None,
    }


def pools_block(windows):
    """Per pool and part, over `windows` (each holding a snapshot). A part's
    last figures are read at the last window that lists it, named, so a pool
    gone from later windows never reads as the group's last window."""
    order, seen = [], {}
    for window in windows:
        for pool in window["snapshot"].get("pools") or []:
            key = pool_key(pool)
            if key not in seen:
                seen[key] = []
                order.append(key)
            seen[key].append((window["window_index"], pool))
    last_index = windows[-1]["window_index"] if windows else None
    out = []
    for key in order:
        entries = seen[key]
        pools = [pool for _, pool in entries]
        parts, part_order = {}, []
        for index, pool in entries:
            for row in pool.get("rows") or []:
                part = row.get("part")
                if part not in parts:
                    parts[part] = []
                    part_order.append(part)
                parts[part].append((index, row))
        part_blocks = []
        for part in part_order:
            rows = [row for _, row in parts[part]]
            at_index, last = parts[part][-1]
            high_waters = [r["high_water_bytes"] for r in rows
                           if is_int(r.get("high_water_bytes"))]
            block = {
                "part": part,
                "windows": len(rows),
                "at_window_index": at_index,
                "at_last_window": at_index == last_index,
                "capacity_bytes": last.get("capacity_bytes"),
                "capacity_max_bytes": max(r.get("capacity_bytes") or 0 for r in rows),
                "live_p50_bytes": p50([r.get("live_bytes") or 0 for r in rows]),
                "live_bytes": last.get("live_bytes"),
                "reserved_bytes": last.get("reserved_bytes"),
                "high_water_max_bytes": max(high_waters) if high_waters else None,
                "high_water_missing_windows": len(rows) - len(high_waters),
                "mandatory": last.get("mandatory"),
                "room": room_summary(last.get("room")),
            }
            block.update(slack_figures(rows))
            part_blocks.append(block)
        out.append({
            "pool": pools[-1].get("pool"),
            "family": pools[-1].get("family"),
            "windows": len(pools),
            "parts": part_blocks,
            "retiring_max_bytes": max(p.get("retiring_bytes") or 0 for p in pools),
            "footprint_high_water_max_bytes": max(p.get("footprint_high_water_bytes") or 0
                                                  for p in pools),
        })
    return out
