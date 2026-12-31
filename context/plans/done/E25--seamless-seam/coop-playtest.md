# Two people through a seamless seam: Mac and Windows

What this checks: two people walk through a door between two maps. The **host**
sees no loading screen. The **guest** sees one, once, and comes out beside the
host.

You need a Mac, a Windows PC, both on the same home network, and two people.
Allow an hour, plus the first build on each machine.

You play everything twice. Round 1: the Mac hosts. Round 2: the Windows PC hosts.

---

## 1. Set up, once on each machine

Do this on **both** machines. Type commands in a terminal (Terminal on the Mac,
PowerShell on Windows), in the project's folder.

1. Get the same version of the project on both. Run this on both and compare:

   ```
   git rev-parse HEAD
   ```

   The two long codes must be the same, and `git status` must list no changed
   files on either. If the work is not committed yet, stop: commit and pull first.

2. Build the four maps, one command at a time. Each ends with a summary and no
   error:

   ```
   cargo run --release -p postretro-level-compiler --bin prl-build -- content/dev/maps/airlock-seam-a.map --no-tui -o content/dev/maps/airlock-seam-a.prl
   cargo run --release -p postretro-level-compiler --bin prl-build -- content/dev/maps/airlock-seam-b.map --no-tui -o content/dev/maps/airlock-seam-b.prl
   cargo run --release -p postretro-level-compiler --bin prl-build -- content/dev/maps/horde-seam-a.map --no-tui -o content/dev/maps/horde-seam-a.prl
   cargo run --release -p postretro-level-compiler --bin prl-build -- content/dev/maps/horde-seam-b.map --no-tui -o content/dev/maps/horde-seam-b.prl
   ```

3. Build and start the game once, alone, so the long first build is behind you:

   ```
   cargo run -p xtask -- run --features dev-tools -- content/dev/maps/airlock-seam-a.prl
   ```

   You stand in a room lit cool blue. To quit the game, now and later, hold Shift
   and press Escape.

4. Find each machine's network address and write it down.
   - Mac: `ipconfig getifaddr en0` (on a cable, try `en1`).
   - Windows: `ipconfig`, the line "IPv4 Address".

   It looks like `192.168.1.23`. Below, `HOST-ADDRESS` means the address of the
   machine that hosts in that round.

**Windows Firewall.** The first time the game hosts or joins, Windows may ask
whether to allow it on the network. Allow it on private networks. The Mac may ask
the same; allow it.

---

## 2. How to start a session

The host starts first and waits until it stands in the room. Then the guest starts.
Both save what the game prints to a file, so you can look at it afterwards.

**On the Mac**, first type this line, once in each terminal window:

```
export RUST_LOG=info
```

- Mac hosts:

  ```
  cargo run -p xtask -- run --features dev-tools -- content/dev/maps/airlock-seam-a.prl --host 2>&1 | tee mac-host.log
  ```

- Mac joins (Round 2):

  ```
  cargo run -p xtask -- run --features dev-tools -- --mod dev --connect HOST-ADDRESS 2>&1 | tee mac-guest.log
  ```

**On Windows**, first type this line, once in each PowerShell window:

```
$env:RUST_LOG = "info"
```

- Windows joins (Round 1):

  ```
  cargo run -p xtask -- run --features dev-tools -- --mod dev --connect HOST-ADDRESS 2>&1 | Tee-Object windows-guest.log
  ```

- Windows hosts (Round 2):

  ```
  cargo run -p xtask -- run --features dev-tools -- content/dev/maps/airlock-seam-a.prl --host 2>&1 | Tee-Object windows-host.log
  ```

PowerShell may print the game's lines in red, as if they were errors. They are
not.

**You are connected when** both of you stand in the cool blue room and see each
other. The host's log has a line with `spawned remote pawn`.

If the guest never gets in, see "If it goes wrong" at the end.

---

## 3. The walk: Round 1, the Mac hosts

The room has one door, on its far side. It opens when someone walks up to it and
shuts by itself about a second and a half after. Behind it is a small chamber,
the **airlock**, with a second door that stays shut. The airlock is the seam.

Do each step slowly the first time. Start again from section 2 whenever a step
asks for a "fresh start".

### Step 1. Together

1. Both walk to the door. It opens. Both walk into the airlock and stop in the
   middle, a step apart. Keep out of the doorway.
2. The door shuts behind you.

| Who | Should see |
|---|---|
| Host | **No loading screen, no black frame, no jump.** The chamber stays as it is. The other player disappears for a few seconds and then stands there again, where they stood |
| Guest | A loading screen, **once**. Then the same chamber, standing where they stood, facing the way they faced, with the host in sight |

3. When both are there, walk to the **other** door. It opens onto a room lit
   **warm**. Both walk in. Walk around each other for ten seconds: each sees the
   other move smoothly.

Log lines on the **host**, in this order:

```
[Loader] load … ahead of seam `airlock_seam`, `airlock-seam-a` to `airlock-seam-b`, started at …
[Loader] load … ahead of seam `airlock_seam`, `airlock-seam-a` to `airlock-seam-b`, ready at …
[Loader] seam `airlock_seam` crossing: 2 seat(s) arrive landmark-relative
[Swap] `airlock-seam-a` to `airlock-seam-b` through seam `airlock_seam`, load …
[Net] slot … accepted: spawned remote pawn …
```

- **`2 seat(s)`** is the one to check. It counts the players who were in the
  airlock. With `1`, somebody was left out.
- There must be exactly one `[Swap]` line for one crossing.
- There must be no line with `crosses behind a loading screen`.

On the **guest**, `PRL loaded successfully from` with `airlock-seam-b.prl` must
be there **once** for this crossing. The guest never has a `[Swap]` line.

### Step 2. Back again

Both walk out of the airlock into the warm room, wait until its door has shut,
then walk back into the airlock together and wait for the door to shut.

The same as Step 1, the other way: you end in the cool blue room. The host's
`[Swap]` line now says `airlock-seam-b` to `airlock-seam-a`.

### Step 3. The guest leads

Fresh start. The host stays at the far end of the first room. The guest goes into
the airlock alone and lets the door shut.

- Guest: loading screen, then stands in the airlock where they stood.
- Host: no loading screen, but they are somewhere else at once: the start of the
  warm room. That is right, since they were not in the airlock.
- Host log: `1 seat(s) arrive landmark-relative`.

### Step 4. The guest runs in

Fresh start. The host waits at the far end again. The guest **runs** through the
door and does not stop until the loading screen comes.

- Guest: comes out **in the airlock**, near where they were. If they come out at
  the start of the warm room instead, that is a fault: write it down.

### Step 5. The guest holds the door

Fresh start. The host stands in the middle of the airlock. The guest stands **in
the doorway**, so the door cannot shut, for ten seconds.

- Nothing happens for either player. The host can walk about.
- Host log: `seam … waits:` or `still waits:`, with `sees past the seam`.

Then the guest steps into the airlock. The door shuts and both cross, as in
Step 1. Host log: `seam … waited …ms: ready`.

### Step 6. The guest changes their mind

Fresh start. Both walk into the airlock. Before the door has shut, the guest walks
back out into the room and on, well away from the door.

- Host: crosses with no loading screen, alone.
- Guest: loading screen, then stands at the start of the warm room.
- Host log: `1 seat(s) arrive landmark-relative`.

### Step 7. The guest quits and comes back

Fresh start. Both go into the airlock and cross. **While the guest's loading
screen is up**, the guest quits the game. Then the guest joins again. If the
screen goes by too fast to do that, do this step in Step 8's maps.

- Host: plays on. Nothing stops or jumps. The other player is gone, then back.
- Guest: goes straight to the second map, not the first, and gets in.

### Step 8. A crowd in the next map

Start as in section 2, but use `content/dev/maps/horde-seam-a.prl` in place of
`airlock-seam-a.prl`. The seam here is a long hallway with two bends and no
doors, and the second map holds a lot of enemies.

1. From the start, walk on through the rooms until you reach a bent hallway.
   Go in together, walk to its middle, and stop out of sight of both ends.
2. The host crosses with no loading screen. The guest gets one.
3. The host waits for the guest in the hallway. Go out together and fight.
4. Let an enemy hurt each of you, then go back through the hallway together. Each
   keeps the health and ammunition they had, on both screens. An enemy that
   follows you into the hallway holds the crossing until it dies or leaves. The
   host's log then says `waits:` and names it.
5. Go through once more. In the second map, let the guest die and come back. They come back at a
   start of the second map, and both of you still see each other.

Host log: a `[Swap]` line from `horde-seam-a` to `horde-seam-b`. Its `late_spawns`
says how many things a player could have seen appear. Write the number down.

---

## 4. Round 2: Windows hosts

Quit the game on both machines. Do section 2 again with the roles swapped: Windows
hosts, the Mac joins. Then do Steps 1 to 8 again. Everything written above for
"host" and "guest" now holds for the other machine.

---

## 5. A bad connection, if there is time

On the guest's machine, set this before joining. It adds delay and drops one
packet in twenty.

- Mac: `export POSTRETRO_NET_LAG=75,30,5`
- Windows: `$env:POSTRETRO_NET_LAG = "75,30,5"`

Do Steps 1, 3 and 4 again. The guest's movement may look rougher. Everything else
stays the same: one loading screen, the same place, nobody lost.

Turn it off after:

- Mac: `unset POSTRETRO_NET_LAG`
- Windows: `Remove-Item Env:POSTRETRO_NET_LAG`

---

## 6. What to write down

For each step and each round: did both see what the table says, yes or no? Any of
these is a fault:

- The host sees a loading screen, a black frame or a jump in Step 1 or 2.
- The guest sees two loading screens for one crossing.
- Someone comes out in the wrong place, inside a wall, or inside the other player.
- One player cannot see the other after ten seconds.
- Someone's health or ammunition changed in the crossing.
- The game stops or quits.

Keep the four log files with the notes. Say which step it was and about when.

## If it goes wrong

| What you see | What to do |
|---|---|
| The guest stays at the menu or on a loading screen from the start | Check the address, and that both are on the same network. Allow the game in the firewall on the host |
| The log says `incompatible host` | The two versions differ. Do section 1 again on both |
| The log says `held for content parity` and goes on saying it | The two machines' maps differ. Build the four maps again on both |
| The log says `rebuild its map with prl-build` | Build that map again |
| The airlock door shuts and nothing happens for more than ten seconds | Look at the host's log for `waits:`. It says what the door waits for. Write it down |
| The host's log says `crosses behind a loading screen` | The words after it say why. Write them down: this is a fault in Step 1 |
