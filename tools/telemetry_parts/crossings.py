"""One summary a crossing: a run's `transition_*` events, joined per load.

A crossing is keyed by the generation of the load ahead of its seam. An event
that names no load joins by what stands around it: a wait belongs to the last
load for its seam that it saw, and a fallback to the wait it ended, or else to
the load of its seam that failed in the same running level. One that joins no
load is a crossing without one.

Events carry the time since the load's dispatch and since the wait opened, so a
file that begins in mid-crossing still gives every duration its events hold.
"""

from collections import OrderedDict

from telemetry_parts.common import check, check_rows, fmt_ms, is_int, is_number, table

KINDS = frozenset({
    "transition_prefetch", "transition_wait", "transition_fallback", "transition_swap",
})

SWAPPED = "swapped"
STOPPED = "swap stopped"
LOADING_SCREEN = "loading screen"
UNFINISHED = "unfinished"

SWAP_FIGURES = (
    "swap_frame_ms", "stepper_frames", "slowest_frame_ms", "slowest_stage", "late_spawns",
    "incomplete_entries", "stopped_by",
)


def validate(kind, payload):
    """Raise TypeError unless `payload` carries what the summary reads."""
    for name in ("seam", "from", "to"):
        check(isinstance(payload.get(name), str), f"{kind} {name} is not a string")
    generation = payload.get("generation")
    named = kind in ("transition_prefetch", "transition_swap")
    check(is_int(generation) or (generation is None and not named),
          f"{kind} generation is not an integer")
    if kind == "transition_prefetch":
        check(isinstance(payload.get("state"), str), "prefetch state is not a string")
        check(is_number(payload.get("since_dispatch_ms")), "since_dispatch_ms is not a number")
    elif kind == "transition_swap":
        since = payload.get("since_dispatch_ms")
        check(since is None or is_number(since), "since_dispatch_ms is not a number")
        for name in ("swap_frame_ms", "slowest_frame_ms"):
            check(is_number(payload.get(name)), f"{name} is not a number")
        for name in ("stepper_frames", "late_spawns", "incomplete_entries"):
            check(is_int(payload.get(name)), f"{name} is not an integer")
        if payload.get("slowest_stage") is not None:
            check_rows([payload["slowest_stage"]], "slowest_stage")
    else:
        holders = payload.get("holders")
        check(isinstance(holders, list), "holders is not a list")
        check(all(isinstance(h, dict) and isinstance(h.get("holder"), str) for h in holders),
              "a holder has no name")
        if kind == "transition_wait":
            check(isinstance(payload.get("state"), str), "wait state is not a string")
            check(is_number(payload.get("since_open_ms")), "since_open_ms is not a number")


class Wait:
    """One wait at a door, from its first event in the file to its last."""

    def __init__(self, payload, line, load):
        self.names = names_of(payload)
        self.line = line
        self.load = load
        self.opened = payload["state"] == "opened"
        self.ms = payload["since_open_ms"]
        self.ended = None
        self.fallback = None
        self.now = []
        self.holders = OrderedDict()
        # What held a wait this file only sees end held it nobody knows how long.
        self.hold(payload["holders"], None if payload["state"] == "ended" else 0.0)

    def hold(self, holders, ms=0.0):
        self.now = [(h["holder"], h.get("viewer"), h.get("map")) for h in holders]
        for holder in self.now:
            self.holders.setdefault(holder, ms)

    def add(self, payload):
        # An event is written as the holders change, so the last one's held
        # until this one.
        since = payload["since_open_ms"] - self.ms
        for holder in self.now:
            self.holders[holder] += since
        self.ms = payload["since_open_ms"]
        if payload["state"] == "ended":
            self.ended = payload.get("reason")
        self.hold(payload["holders"])

    def summary(self):
        return {
            "opened_in_file": self.opened,
            "ms": self.ms,
            "ended": self.ended,
            "holders": [
                {"holder": name, "viewer": viewer, "map": level, "ms": ms}
                for (name, viewer, level), ms in self.holders.items()
            ],
        }


def names_of(payload):
    return {name: payload[name] for name in ("seam", "from", "to")}


def level_of(env):
    return env["level"] and env["level"]["gen"]


class RunCrossings:
    """One run's crossings. Feed it the run's events in sequence."""

    def __init__(self, run_id):
        self.run = run_id
        self.loads = OrderedDict()
        self.loadless = []
        self.waits = []
        self.wait = None

    def add(self, env, line):
        payload = env["payload"]
        getattr(self, env["kind"])(payload, line, env)

    def load(self, generation, payload, line):
        if generation not in self.loads:
            self.loads[generation] = new_crossing(self.run, generation, payload, line)
        return self.loads[generation]

    def transition_prefetch(self, payload, line, env):
        generation, state = payload["generation"], payload["state"]
        crossing = self.load(generation, payload, line)
        load, since = crossing["load"], payload["since_dispatch_ms"]
        if state == "started":
            load["started_in_file"] = True
        elif state == "ready":
            load["ready_ms"] = since
        else:
            load["end"] = {"state": state, "reason": payload.get("reason")}
            load["ended_ms"] = since
            crossing["ended_in"] = level_of(env)
        if self.wait and self.wait.names["seam"] == payload["seam"]:
            self.wait.load = generation

    def transition_wait(self, payload, line, _env):
        generation = payload.get("generation")
        # The load may be another seam's, which this wait is not for.
        known = self.loads.get(generation)
        if known and known["seam"] != payload["seam"]:
            generation = None
        wait = self.wait
        if (wait is None or payload["state"] == "opened"
                or wait.names["seam"] != payload["seam"]):
            wait = Wait(payload, line, generation)
            self.waits.append(wait)
            if payload["state"] == "ended":
                wait.ended = payload.get("reason")
        else:
            wait.add(payload)
            if generation is not None:
                wait.load = generation
        self.wait = None if wait.ended else wait

    def transition_fallback(self, payload, line, env):
        fallback = {"reason": payload.get("reason"),
                    "load_goes_on": payload.get("generation") is not None}
        if fallback["load_goes_on"]:
            self.load(payload["generation"], payload, line)["fallback"] = fallback
            return
        seam = payload["seam"]
        last = self.waits[-1] if self.waits else None
        if (last and last.names["seam"] == seam and last.ended == "loading_screen"
                and last.fallback is None):
            last.fallback = fallback
            return
        failed = [c for c in self.loads.values()
                  if c["seam"] == seam and (c["load"]["end"] or {}).get("state") == "failed"
                  and c["ended_in"] == level_of(env) and c["fallback"] is None]
        crossing = failed[-1] if failed else self.without_a_load(payload, line)
        crossing["fallback"] = fallback

    def transition_swap(self, payload, line, _env):
        crossing = self.load(payload["generation"], payload, line)
        crossing["swap"] = {name: payload.get(name) for name in SWAP_FIGURES}
        crossing["load"]["ended_ms"] = payload.get("since_dispatch_ms")

    def without_a_load(self, names, line):
        crossing = new_crossing(self.run, None, names, line)
        self.loadless.append(crossing)
        return crossing

    def finish(self):
        """Every crossing, in the order the file first names them."""
        for wait in self.waits:
            if wait.load is None:
                crossing = self.without_a_load(wait.names, wait.line)
            else:
                crossing = self.load(wait.load, wait.names, wait.line)
            crossing["waits"].append(wait.summary())
            crossing["first_line"] = min(crossing["first_line"], wait.line)
            crossing["fallback"] = crossing["fallback"] or wait.fallback
        crossings = list(self.loads.values()) + self.loadless
        for crossing in crossings:
            del crossing["ended_in"]
            load = crossing["load"]
            ended = load.pop("ended_ms")
            if load["ready_ms"] is not None and ended is not None:
                load["held_ms"] = ended - load["ready_ms"]
            crossing["outcome"], crossing["reason"] = outcome(crossing)
        return sorted(crossings, key=lambda crossing: crossing["first_line"])


def new_crossing(run_id, generation, names, line):
    return {
        "run": run_id,
        "generation": generation,
        "first_line": line,
        **names_of(names),
        "outcome": None,
        "reason": None,
        "load": {"started_in_file": False, "ready_ms": None, "held_ms": None, "end": None,
                 "ended_ms": None},
        "waits": [],
        "fallback": None,
        "swap": None,
        "ended_in": None,
    }


def outcome(crossing):
    swap, fallback, end = crossing["swap"], crossing["fallback"], crossing["load"]["end"]
    if swap:
        return (STOPPED, swap["stopped_by"]) if swap["stopped_by"] else (SWAPPED, None)
    if fallback:
        return LOADING_SCREEN, fallback["reason"]
    if end:
        return end["state"], end["reason"]
    return UNFINISHED, None


# ------------------------------------------------------------------- text


def render(crossings):
    out = []
    for crossing in crossings:
        generation = crossing["generation"]
        load = "no load" if generation is None else f"gen {generation}"
        why = f" ({crossing['reason']})" if crossing["reason"] else ""
        out.append(f"  {crossing['run']}  {load}  `{crossing['seam']}`  {crossing['from']} -> "
                   f"{crossing['to']}  {crossing['outcome']}{why}")
        if generation is not None:
            out.append("    load: " + load_text(crossing))
        for wait in crossing["waits"]:
            out += render_wait(wait)
        if crossing["swap"]:
            out.append("    swap: " + swap_text(crossing["swap"]))
    return out


def load_text(crossing):
    load = crossing["load"]
    parts = [] if load["started_in_file"] else ["dispatched before this file's first event of it"]
    if load["ready_ms"] is not None:
        parts.append(f"ready {fmt_ms(load['ready_ms'])} ms after dispatch")
    else:
        parts.append("not seen ready")
    if load["held_ms"] is not None:
        parts.append(f"held {fmt_ms(load['held_ms'])} ms")
    end, fallback = load["end"], crossing["fallback"]
    if end:
        parts.append(f"{end['state']} ({end['reason']})")
    if fallback and not fallback["load_goes_on"]:
        parts.append("the level loaded afresh")
    return ", ".join(parts)


def render_wait(wait):
    ended = f"ended {wait['ended']}" if wait["ended"] else "still open at its last event"
    before = "" if wait["opened_in_file"] else ", opened before this file's first event of it"
    out = [f"    wait: {fmt_ms(wait['ms'])} ms, {ended}{before}; held by"]
    rows = []
    for holder in wait["holders"]:
        rows.append([holder["holder"], holder["viewer"] or "", holder["map"] or "",
                     fmt_ms(holder["ms"])])
    return out + table(["holder", "viewer", "sees out in", "ms"], rows, "      ")


def swap_text(swap):
    stage = swap["slowest_stage"]
    slowest = f" (slowest stage {stage['name']} {fmt_ms(stage['ms'])} ms)" if stage else ""
    return (f"swap frame {fmt_ms(swap['swap_frame_ms'])} ms, then {swap['stepper_frames']} "
            f"stepper frames, the slowest {fmt_ms(swap['slowest_frame_ms'])} ms{slowest}; "
            f"late spawns {swap['late_spawns']}, incomplete entries {swap['incomplete_entries']}")
