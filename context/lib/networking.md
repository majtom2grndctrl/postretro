# Networking

> **Read this when:** working on multiplayer, replication, the wire/codec format, the netcode transport, or the host/client role model.
> **Key invariant:** the transport crate is registry-blind — it moves typed snapshots and never mutates entity state. `postretro-netcode` is the sole replication path that touches the `EntityRegistry`.
> **Related:** [Architecture Index](./index.md) · [Entity Model](./entity_model.md) §6 · [Development Guide](./development_guide.md) §4.2 · [Scripting](./scripting.md) §11

---

Authoritative client-server co-op uses client-side prediction and reconciliation. General-purpose multiplayer is a non-goal (see `index.md` §4).

## Crate boundary and ownership

`postretro-net` (`crates/net/`) is transport-only: wire codec, polled transport, time sync, and the dev-only latency harness and lag proxy. `postretro-netcode` is the registry-owning gameplay replication layer. It owns wire-side replication and state-slot tracking. The dependency direction is `postretro-netcode → postretro-net`; neither crate depends on the engine.

`postretro-net` is **glam-free and postretro-free by construction.** Wire types use plain `[f32; N]` / `f32` / `bool` — never glam or engine types. The crate is never handed an `EntityRegistry` and has no notion of entities, components, or game state. It moves opaque, typed messages.

`postretro-netcode` owns the other half of the contract. That crate is the *only* code that touches the registry on behalf of replication, and it owns everything that must know both sides: the role model, the `NetworkId↔EntityId` maps, and the wire↔engine type conversions (the glam-aware `Transform`↔`WireTransform` translation, the `ComponentKind→u16` mapping). The split is deliberate: the transport crate stays reusable and engine-agnostic, while registry mutation stays in gameplay logic.

## Transport contract — polled, non-blocking

The transport is **synchronous and frame-polled** — no async runtime, no tokio, no spawned threads. One exception sits beneath it: a `dev-tools` build's lag proxy (§Testing the conditioned link) relays datagrams on its own threads between the transport's socket and the network, never touches renet state, and is joined when its endpoint drops. It builds on renet 2.0 + renet_netcode over a non-blocking `std::net::UdpSocket`. The crate pins `default-features = false` on both renet deps specifically to keep the dependency tree free of tokio/async-std/smol; `cargo tree` verifies the no-async-runtime invariant.

The caller advances the transport once per frame: it drives renet, drains the socket to `WouldBlock`, processes events, and flushes outbound packets — then returns. It never blocks. This honors the event-loop ownership invariant (`development_guide.md` §4.2): winit owns the loop, and the netcode poll slots into the frame's Game-logic stage without stalling it.

**Every frame, not every gameplay frame.** The poll is keyed on endpoint presence, not on boot state: a frame that runs no world — frontend, a level load in flight, a resumed splash — still advances the transport. Two things depend on that. A level install longer than the netcode timeout would otherwise drop every peer mid-load, and a client must be joinable before either peer has a level installed at all, which is the ordinary state between maps. A world-less poll does transport advance, keepalive, gate evaluation, and the reliable control drain — never snapshot apply, state-crossing detection, or a simulation tick, none of which mean anything without a world. One limit is honest and accepted: a suspension longer than the timeout drops peers regardless, because no frames run at all while suspended. The rule is only that no *running* frame leaves a live endpoint unpolled.

renet 2.0 separates two layers, and the transport wraps both: a **connection layer** (owns channels, produces/consumes opaque packet payloads) and a **netcode transport** (frames payloads and moves them over UDP; in `Unsecure` mode it encrypts nothing). The connection-layer packet I/O is also re-exposed directly so the in-memory harness can drive the same payloads without a socket.

## Channel model

Four channels, fixed layout, agreed by both peers (the layout is folded into the protocol gate, so it cannot drift between versions):

| Channel | Delivery | Carries |
|---------|----------|---------|
| Control | reliable-ordered | join traffic both ways: compatibility declarations, the revealed-level declaration and join seed client→server; level changes, divergence causes, holding markers, participation-start markers, the session roster, the replicated tuning payload and the final character server→client |
| Snapshot | unreliable | server snapshots: entity records, state-slot records, server tick metadata |
| Input | reliable-ordered | client input/activation commands, weapon-switch declarations, asks for a transaction or player request, HIT declarations, repair/acks and time sync; host activation outcomes, switch outcomes, shot verdicts, HIT refusals, time-sync echoes and observer weapon cues |
| Presentation | unreliable | participation-epoch-framed host presentation: disposable damage-number spawns, recoverable damaged-enemy rosters, and player-addressed presentation commands |

Reliability is matched to the data: control state and client→server repair/ack traffic must arrive ordered; snapshots are disposable because missing entity or state baselines are repaired by explicit refresh requests.
Resend is matched to it too. renet resends an unacked message on the first send at least one resend interval after its last, packs resends into that packet and drops duplicates by message id. The transport sends once per frame. Input resends at 10 ms, under one fixed tick with margin, so at 60 Hz a lost command rides the next frame's datagram, even when that frame runs a few ms short. Above about 100 Hz it rides a later poll, still within one fixed tick. At a resend of a full tick or more, a short frame would push the resend to every second datagram, after the host had already given up the lost tick. A single loss therefore costs gameplay traffic about a tick, not a resend stall. Every gameplay family rides Input for that reason, and one ordered stream keeps switches, starts and presses in the client's order. Control resends at 100 ms: nothing on it needs faster, and a joiner's pawn holds no inventory until the tuning payload installs, so a lost slice at a slower resend would leave the player unarmed for the whole stall. Control's ordering is what keeps a tuning payload from landing after the demotion or level change that retires it.
The fast Input resend costs upstream: an unacked message is re-sent on every poll at least 10 ms after its last send until acked, so client upstream grows with RTT and, above about 100 Hz, with poll rate (144 Hz resends every second poll, about 1.2× the 60 Hz cost). The 60 Hz dev-profile run is held to 40 KB/s; it measured 33.7 KB/s at renet's connection level.
Presentation is an unreliable lane, and every payload is framed by the current
participation epoch. Disposable damage-number spawns and private commands are offered
once: they have no per-message ack, resend, replay, or history. A lost payload produces
no cosmetic, and a late joiner receives no buffered event. The host's bounded frame
bridge keeps the oldest disposable events in a burst and silently drops newer events on
overflow. Damaged-enemy rosters are bounded separately and recover from complete-state
repairs. Clients reject non-finite presentation anchors before local intake.

## Wire/codec invariants

The wire codec is **bitcode**, pinned to an exact version. bitcode owns endianness and bit-packing — wire types do no manual byte layout. Two hard rules follow from bitcode's unstable byte format across majors:

1. **Never persist bitcode bytes.** The format is not a storage format. It exists only between two live, version-matched peers.
2. **Every connection is gated on the handshake** before any bitcode payload is decoded (see *Handshake* below). A version-mismatched peer is refused before a single message is interpreted.

**No serde-internally-tagged enum crosses the wire.** The engine's `ComponentValue` is a `#[serde(tag = "kind")]` enum, which bitcode cannot round-trip (`DeserializeAnyNotSupported`). So replication does not send engine types: it sends dedicated **wire-mirror** types that derive bitcode's native `Encode`/`Decode`. The component payload carries an explicit `u16` discriminant **numeric-equal to the engine `ComponentKind`**. Current entity payloads cover `Transform`, `PlayerMovementState`, `MeshAnimationState`, and `KinematicMoverState`. `MeshAnimationState` carries only the current state name and its rate scale; descriptor mesh data stays local. The engine↔wire conversion lives in `postretro-netcode`; the mirror types know nothing about glam component order or serde tags.

This discriminant equality is a load-bearing contract across the crate boundary: the net side and the engine side independently assert it (drift-guard tests on both sides), because a divergence silently mis-tags components on the wire. New payload variants are added in engine `ComponentKind` numeric order.

**Snapshot envelope:** server tick metadata plus bitcode length-prefixed record lists. Entity records are per-client replication records: `FullBaseline`, `Delta`, or `Despawn`. `FullBaseline` establishes or refreshes the client's per-entity baseline; `Delta` carries the full component set and applies when its new baseline id is newer than the one the client holds, whatever baseline it names, so deltas the host keeps naming against its last acked baseline while acks are in flight all land; `Despawn` is a tombstone and carries no components. State-slot records follow the same baseline/delta repair model for non-entity replicated state. Empty record lists are valid.

`Despawn.reason == 1` is reserved for presentation-only projectile contact.
It does not change gameplay authority or damage. Default reason 0 remains ordinary
retirement, including travel/range expiry. The server retains a terminal
projectile Transform until every intended recipient acknowledges its current
baseline, then sends the durable tombstone. Attempting one unreliable endpoint
snapshot is not delivery. Excluded recipients never mapped the visual and do not
hold this acknowledgment gate open.

**A remote projectile retires where it is drawn.** Its tombstone confirms the
end and is acked on receipt. Before the render clock names a tick, the body ends
when its tombstone or a matched impact cue arrives (§Time sync, Before the clock).
Once the clock names a tick, the body draws on and retires by the first rule that
applies:

- **Hit on the local pawn.** A cue naming the local pawn retires the body on its
  arrival frame, drawn or hidden (§Presentation events vs. replicated state).
- **Matched impact cue.** A cue naming the projectile's network id
  (§Presentation events vs. replicated state) retires the body on the frame it
  reaches the contact, never drawing past it, and no later than the render tick
  reaching its first received sample at or after the cue's tick. Flash, burst,
  impact sound and named events fire there together, one flash per contact. A
  hidden projectile whose contact is known still emerges and flies to it, unless
  the contact is a hit on the local pawn.
- **No matched cue.** After its tombstone the body draws to its newest sample,
  the retained end pose, and retires there; it never extrapolates past it. A
  contact tombstone flashes there, and a cue matched later adds burst and sound on
  arrival. A range or lifetime expiry ends unflashed.

A body that reaches its contact before its tombstone hides but stays mapped until
the tombstone, so a resend or repair cannot spawn it again.

Every projectile contact flashes its descriptor's impact light on every seat that
maps the projectile, whoever fired it. On a client, a marched splash flight
standing past its blast flashes only through its matched cue (§Combat authority,
Observers), and any projectile that first maps after its impact presented never
flashes (§Presentation events vs. replicated state). On the host seat, a client's
direct shot flies on at its own speed to the contact its HIT names; one already at
or past the contact ends there on ingestion. On the frame it arrives it stops
drawing, trail included, and its flash, burst, impact sound and named events fire
together, while replication retains it until every recipient acks. One retired
with no contact advances to its nominal end before its end pose publishes.

Clients acknowledge replication progress over the reliable Input channel. Acks are monotonic and additive: omitted entities or state slots leave prior server-side ack state intact. Deltas apply only from the newest accepted snapshot. One at the held baseline id is a resend: the host refreshes authority metadata (resolved command tick, ownership, class) every tick without bumping an unchanged baseline, and sends a still pawn to its owner in every snapshot until the owner acks one carrying its current resolved command tick. Once the host holds an ack of the pawn's baseline, that resend is a delta at the held id: the client re-reads the metadata, reconciles against the newly acked tick, and neither re-applies nor acks the baseline (the snapshot's own ack still confirms the cursor). While the first baseline is unacked, the resend is that full baseline again, which the client applies and acks whether or not the first arrived, since a full baseline is never checked against the held id. Without that resend a pawn at rest would carry no new acked tick, and a misprediction made standing still would never be corrected. Confirming by ack, not by encode, makes an omitted own pawn mean the host's resolved tick is still the newest one the owner received, through a lost snapshot followed by a hold; the predicted-tick clock relies on it. Other recipients do not reconcile that pawn, so they keep the omission. A held-id delta is metadata-only to the client but carries the full record, as a moving pawn's delta does. One older than the held id breaks the newest-wins invariant (a namespace regression, or a gap past half the id range); the client requests a full baseline refresh rather than skip it, since a skip would leave the host resending forever. A client that receives a delta while holding no baseline does not guess; it requests a full baseline refresh and waits for repair. The faction-sentiment overlay has no refresh request; each of its records is the complete set, so a regressed one is adopted and acked.

State-slot baseline ids use one non-recycled namespace for the server endpoint's
lifetime. A schema rebuild retires earlier ids and clears per-client state without
restarting the allocator. A delayed pre-rebuild ack therefore cannot suppress a
fresh baseline for a rebuilt slot, even when participation itself did not change.

Shared state-slot replication serializes one retained global scalar to every client.
Per-owner mod slots therefore use owner-private replication or stay host-local; they
never enter the shared-global scope.

The codec surface is two functions (encode, decode) over these types. Decode of a short, corrupted, or over-long buffer is always a typed `Err`, never a panic — the transport must survive a hostile or truncated packet.

**One payload is opaque to the net crate and variable-length.** The replicated tuning values (see *What gates, and what replicates instead*) cross as bytes the crate never decodes, compares, or validates; every other opaque value on the wire is a fixed-size digest. A typed mirror would make the crate learn the engine's descriptor vocabulary, breaking the registry-blindness the whole boundary rests on — so the payload is engine-serialized at both ends and the crate is a courier. The cost is real and accepted: a malformed payload is the engine's to detect, because the crate cannot validate what it forwards.

## Two-gate handshake

Version compatibility is enforced **twice**, because the two gates catch different failures at different layers. Both gates derive from the same two build constants — an app protocol id and a wire-format version. The app id bumps when the message *vocabulary* changes (a new control message, a changed channel layout); the wire version bumps when any wire type's bitcode byte layout changes (added field, reordered enum, bumped bitcode major).

**Gate 1 — transport `protocol_id` (u64).** Both constants are packed into the netcode `protocol_id`. A peer whose `(protocol_id, wire_version)` pair differs fails netcode's connect handshake, and the connection never establishes. Both sides run netcode `Unsecure`, so the gate only compares ids; it neither encrypts nor authenticates. This catches wire-incompatible peers before any app code runs.

**Gate 2 — the app gate**, carried over the reliable Control channel and evaluated in two stages, below. It proves app compatibility and shared content, and checks any session password, before prediction can arm.

The two gates are not redundant. Gate 1 stops wire-incompatible peers cheaply at the transport layer, before a single bitcode payload is interpreted. Gate 2 reasons about content, which the transport cannot see. **No entity state is sent or applied to a client that has not cleared both** — the snapshot send path refuses it.

### Admission and content parity

The app gate splits by **mutability**, not by subject. A value belongs to the earlier stage only if a mismatch on it can *never* later become a match.

**Admission** carries what cannot change for a live connection: the two build constants and the mod's declared id. Nothing can make a mismatch here true later, so a mismatch is terminal — the slot closes immediately, the typed cause is sent reliably, and transport teardown waits for its acknowledgement. Without that delivery gate a player on the wrong mod cannot distinguish a refusal from an unreachable host.

**Session password.** A host may set a password for a hosted run. Admission checks it after the mod id, by challenge and response: the host sends each connection a fresh nonce from the OS RNG (`ServerControlMessage::PasswordChallenge`), and the client answers with a keyed BLAKE3 hash of the nonce under a key derived from the password (`ClientControlMessage::PasswordProof`). The password never crosses the wire, and each endpoint keeps only the derived key. The client transport answers a challenge itself; the engine never sees one. A wrong answer, or none within `PASSWORD_PROOF_BOUND` (5 s of host time), is a terminal refusal with `ClosingCause::Password`, as a mod-id mismatch is; a proof drained in the poll the bound elapses still admits. A passwordless host (an empty password) sends no challenge and admits a client that holds one; a client without a password holds no key and answers a challenge with an empty proof, refused at once. Nothing a client declares before its proof applies: the host holds its parity, join seed and reveal and applies them at admission, or drops them on refusal. The password cannot change during the run, so it passes the mutability test above. It gates access only: traffic stays unencrypted, and anyone watching the LAN can capture a nonce and its proof and guess passwords offline. It proves no identity.

**Content parity** carries everything derived from loaded content: a mod compatibility digest, the identity of the level the host names, and that level's content digest. A host names a level when its bundle is ready, before it installs (`boot_sequence.md` §3); a client declares its own at install. Every one of these is *designed* to become true later — a level digest at the next level's naming, a mod digest at the next reload. So a parity mismatch **never closes the connection**. It holds the slot below participating, names which of the three diverged, and clears itself when the values agree, whichever peer moved. A parity match is necessary, not sufficient: the slot still waits for both peers to reveal the level (*Slot lifecycle*, the revealed term).

Faction declarations and directional relationships are parity-gated mod content, refreshed with the mod digest after content commits. Declaration order remains meaningful because it establishes shared faction identities. Equivalent relationship encodings, including omitted or no-op overrides, canonicalize before comparison. The parity-gated content is the authored *baseline*; runtime-mutable live sentiment is host-authoritative **state**, not content — it replicates like mover phase and stays out of the content-parity digest, so a live-sentiment divergence never gates participation. Its writes are host-only by design: the host mutates and replicates, and a connected client converges on the host's values rather than writing its own. The live overlay admits only faction indices representable as `u16` and at most 4,096 diverged pairs. A write outside that transport envelope fails before changing host state. Snapshot production caches the lowered sparse set by overlay mutation generation, so unchanged frames do not rebuild it. Friendly-fire rows take the same split. Authored and default rows are parity-gated content; the live overlay `setFriendlyFire` writes is host-written state with its own envelope of 4,096 diverged rows, riding the snapshot as its own sparse record beside sentiment's, with the same baseline and ack rules and generation cache. A row equal to its pair's table row, authored or default, is absent, so restoring a baseline sends and saves nothing. The overlay holds `dispatch` damage types by name, and the record carries them by name, as saves do. Faction indices cross as indices because the mod digest gates faction order; the digest does not cover the damage-type vocabulary, so peers may declare it in a different order or set, and an index would name a different type. A client rejects the whole record, unapplied and unacked, when a row names a type it does not declare, as it does for an unknown faction index. A content refresh rebases the overlay by name, dropping with a warning a row whose faction or type the mod no longer declares and any row now equal to its table row. Clients evaluate the table under the last record, so shot pass-through predicts as the host resolves it.
When a content refresh changes a relationship baseline without changing faction identity, the preserved live overlay rebases before replication resets: values equal to the refreshed baseline leave the sparse set, while genuinely diverged values remain live.

This overturns the earlier rule that a connection was bound to its content fingerprint for its lifetime, with a content change closing it. **Content divergence is a diagnostic to a still-connected peer, not a disconnect.** Closing would also race the design's own timing: a client's declaration for one level can still be in flight when the host installs the next, so a host that closed on mismatch would tear down a peer it had already demoted a frame earlier.

Putting a mutable value in admission is the failure this split exists to prevent — it converts a recoverable content difference into an unrecoverable disconnect. That is the question to ask of any value added later.

The two stages queue independently. Each is evaluated once the value it compares against is installed, and the reliable channel is what holds a message that arrives early — neither stage waits on the other, and coupling them re-creates the ordering inversion where a peer cannot join until a map exists.

## Slot lifecycle

A connection moves through four stages: **pending** (connected, nothing proven), **admitted** (the immutable values match — the connection is live and receives no entity state), **participating** (content parity holds and both peers have revealed the level; snapshots flow), and **closed**. Only a participating slot receives entity records.

**Participation is a predicate, not a pair of transitions.** A slot participates if and only if its last declaration matches the host's current parity values and both peers have revealed the host's level, re-evaluated for every slot after every parity source is reinstalled, after the host's reveal, and after a declaration arrives. Demotion and promotion are two readings of one comparison, and there is one place that comparison happens — a later parity source cannot implement half of it.

Specifying this as transitions is the trap, and the level path hides it. A client re-declares at every level install, so a demote-only implementation looks correct there. The mod-digest path has no re-declaration and therefore no recovery: a slot held by a host-side reload would stay held forever even after the host reverted the edit, because the client's declaration never moves and it has no reason to re-send.

Two rules derive every per-slot effect from the state pair rather than from whichever method ran:

- **Any exit from participating clears that slot's state** — pawn, replication, ownership, command, state-slot, and combat — whatever the destination. A demotion clears exactly what a close clears because both are the same edge, and a slot demoted and then closed clears once, not twice.
- **Any entry to participating registers the slot and spawns its pawn** — first admission and re-promotion alike, so a re-promoted slot needs no special case and no "must re-emit" rider. The pawn stands at the seat's seam arrival when it holds one that still fits, movers included at their spawn state until they first tick (`entity_model.md` §7e), else at its assigned `player_spawn`: the seat's earlier assignment while no live pawn overlaps it, else the lowest free spawn in map order. Free means no live pawn overlaps it and no other seat, connected or held, holds it; respawn shares this rule (`scripting.md` §12). Only spawns whose `entity_class` resolves are eligible; the host resolves them against its descriptors and hands the seat table the list, so a joiner is never assigned a spawn that cannot materialize its pawn. The host's own pawn occupies the spawn install gave it, unless it arrived through a seam: a seam arrival holds no spawn. No other spawn is pre-occupied, because a spawn point is a place, not a pawn (`entity_model.md` §7b, Player spawn points). With every eligible spawn taken, joiners share them round-robin over spawns no live pawn stands on, even one another seat holds, and only when a live pawn stands on every spawn does one land on a pawn. A sharing seat keeps its spawn while no live pawn stands on it, and each overflowing seat warns once per level. Assignments and the round-robin position are level-scoped: they reset at level unload, and when a load that reserved them is cancelled.

**Spawn-pose hint.** A client learns its spawn before it settles, so its first world frame is its spawn view. The host resolves each client-bound seat's spawn pose (eye position, yaw, pitch; the eye of the capsule its pawn will spawn with, crouched where its life state crouches) through one resolver, at three moments: over the checked bundle for every client-bound seat, as the host names the level; at the commit for every client-bound seat, after the host's own pawn binds; and at admission into a Running level. The commit of a seam swap tests a seam arrival against the level alone: the host plays on while its clients load, so a live pawn there may move on, and promotion tests live pawns too. A commit that resolves the pose already hinted, bit for bit, sends that client nothing. One that moves the pose hints it again. A seat admitted while its host settles gets its Relevel at admission and its hint at the commit; one admitted with no level named waits for the next. Resolving makes the seat's placement assignment, so the assignment reserves its spawn before a pawn exists; promotion spawns at the recorded pose. A pose no placement backs (a seam arrival) reserves no placement and releases any the seat held; once a single-use one is consumed by the seat's spawn, the seat resolves afresh when it next leaves participation (to a player start) and is hinted then, before any later participation marker. The hint goes on Control to that seat's client alone, after Relevel on a catalog level, tagged with the parity identity and, on a catalog level, the level life — the pair `Revealed` declares. It is a pose, not a placement index, because the level content digest does not hash `player_spawn`. For a client that reveals after admission it precedes the participation marker. It is advisory: never a gate, never part of the revealed term, and the first baseline stays the only authority on the pawn's pose. Three re-entries move the client's view once instead: a live pawn on the reserved spawn at promotion, or anything then blocking a seam arrival, which re-resolves and resends; a client that revealed a matching uncatalogued level before connecting and promotes in its admission batch; and a re-promotion without reload. The host's resolver lives in `crates/postretro/src/spawn_pose.rs`.

The client keeps only the latest hint (`ClientSpawnPoseHint` on its endpoint), refusing a non-finite one, through the level-scoped reset, demotion and holding notices, until it leaves the session. A hint applies only to the install it names, the identity and followed life its reveal would declare. While that level settles, its hint is the pose the hold streams from, and one that arrives mid-hold moves it without touching the timeout. With no hint yet, the hold streams from the first-spawn stand-in and waits for none. The commit takes the latest hint. Once Running with the local pawn unarmed, an arriving hint moves the view, except on the commit frame, whose drain holds it to the next so that frame presents the committed pose. Control drains before snapshot apply, so a hint arriving with the arming baseline sets the facing the pawn arms with. Once the pawn arms, a hint moves nothing. Arming writes position only, so the pawn arms at the hint's yaw and pitch.

**Life-state restore follows participation.** Every participation exit harvests the leaving name before despawn. Re-promotion and reconnect inside a seat hold restore through the descriptor's `rejoin` map, else `initial`, at elapsed zero. A held seat survives host suspend; the host's own pawn keeps its state and timer. Level unload clears carried names for live and held seats, so the next level enters `initial`; hold expiry discards the seat. Elapsed advances once per host tick even before a returning client's first command (`scripting.md` §12).

**The revealed term.** After content parity the predicate checks one more term: both peers have revealed the host's level, meaning each settled and committed it (`boot_sequence.md` §1). The term names an install, not only a map. The client declares on Control the install it has revealed (`ClientControlMessage::Revealed`: the parity identity string and the host level life it followed, *A host restart is a relevel* below), re-sent on change and `None` at unload or suspend; the host keeps the last one per slot. On a catalog level the declared life must equal the life the host named; an uncatalogued level has no life, and identity alone decides. The host records its own reveal locally and clears it at unload and at suspend, since a resumed install runs no unload. A parity-matched slot that has not revealed stays admitted, held with `HoldingCause::HostNotRevealed` or `ClientNotRevealed`, so the four stages and the entry rule above stand. Both revealed causes rank below every content cause, so a content-divergent client learns its real cause while its host still settles.

A slot's revealed record survives parity changes and host level changes. Only the client's own declaration or the slot closing changes it. A mod-digest demotion therefore re-promotes without a fresh reveal, and a host reinstall the client does not follow (an uncatalogued level) re-promotes a Running client at the host's own reveal. A catalog reinstall does not: the record names the previous life, so the slot holds until the client reinstalls and reveals the new one. The host half is load-bearing: a host names a level before it installs one, and stays unrevealed until its commit, so no promotion happens in a world-less poll, whose handler spawns no pawn. A client may load, settle and reveal first. It is held, not refused, and the host's commit promotes it on what it already sent. Neither peer runs a timer; the settle timeout bounds a live peer and keepalive a silent one. Revealed holds log at info, not warn: they are the ordinary join path, not a divergence. The name is "revealed", never "ready", which mods own.

The connection survives; its state does not. A client id is stable within one connection but not across a rejoin — a relaunching peer arrives on a freshly minted id — so player identity keys to a durable seat, never to the connection.

**A held slot is gated in both directions.** It is sent no entity state, and its inbound traffic is drained and discarded. The drain is not an optimization: an undrained reliable channel overflows its memory budget and the transport disconnects the peer — which would break the never-close guarantee through a path that never decided anything.

**Participation traffic is generation-scoped.** Every entry to participating
allocates a new monotonic epoch for that slot. Snapshot and client Input payloads
carry it in a transport-owned frame. A holding Control frame retires the old epoch
client-side, including when no snapshot from that epoch arrived. Both peers drop
traffic outside the current epoch. This prevents a delayed snapshot from restoring
retired client state, and prevents old Input from reaching a newly spawned pawn
after re-promotion. A transport-only reliable marker arms the new epoch; it is not
an engine promotion message.

**The host names the next map; clients follow.** A level change demotes every participating slot rather than closing it, and the host sends the next map's catalog id over Control, then each seat's hint, once that map's bundle passes its checks, so its clients load while it settles. A late joiner is told the current map on admission, a settling one included, so it does not wait for the next transition. A load the host cancels after naming it is withdrawn, as an unload withdraws a level: the hold becomes `HoldingCause::HostLevelAbsent`, a client admitted before the next map is told of none, and one already loading or presenting the cancelled map goes on until the next relevel. Map authority is server-owned; a client never asks for a level change. A client's own `loadLevel` and `restartLevel` reactions are dropped with a warning, never forwarded (`scripting.md` §10.4). A host running an uncatalogued level sends no relevel — a catalog is the only namespace in which one string resolves on both peers; it still sends each seat its spawn-pose hint — and its clients stay admitted until they install a matching level themselves. A host at its frontend names no level: a host install under the frontend menu publishes no parity, no relevel and no level identity, so it sends no spawn-pose hint and promotes no one, and joiners wait at their own menu until the host starts a level.

**A host restart is a relevel.** A level life identifies one host load of a catalog level: a host-endpoint counter that each naming advances, a same-map `restartLevel` included. A load is named once, so its commit advances nothing. `Relevel` carries the life beside the catalog id; admission resends the current one; unload and a cancelled load send nothing. The client keeps the last relevel naming a known catalog id and decides by life, not by id:

- `Relevel` says whether the host's level ended through a seam, so a client closes the menus the host closes (`ui.md` §1). A joiner's first says no. Changes that queue up on a slow client count as a seam only if every one was.
- The same life again is a duplicate and changes nothing.
- A load of that id already in flight or queued is never restarted, whatever the life: it installs fresh.
- A catalog level the client installed without a relevel can only be its frontend backdrop (its own level verbs are refused, and a CLI boot map loads by path). A relevel naming it reloads it as the host's level: a backdrop never serves as a played level.
- A relevel enqueues a host-named load (`LevelRequest::HostLevel`); a load of that id already in flight or queued is adopted and marked host-named, and the requests queued behind it are dropped: the latest relevel wins. An id match alone never marks a load: a backdrop the client loads of its own accord stays un-named. A host-named install clears every frontend menu layer before the presented pose resolves (`boot_sequence.md` §1). A relevel naming a catalog id the client lacks unloads a host-named level it was following and presents the frontend menu with no backdrop load.
- Any later life naming the active map is a host reinstall — a restart, or a return from another map — and the client tears the level down and reloads it as it would a different map.

The client's reveal names the life of the last relevel naming its installed map, and only on a host-named install: a backdrop's reveal names no life, so the host never promotes a client into it. Identity and digest alone cannot see a restart: both match across it. Without the life a client's reveal of the previous install would promote it into the new one before its retraction arrived — often, since a same-map reload can settle within a round trip — spawning its pawn into a world it is not presenting, then demoting it. The life closes that: the slot holds `ClientNotRevealed` until the client reveals the new install, so no new-life entity state, epoch or spawn ever meets the old world. Teardown clears the previous life's level state, its parked `wait` tails and join tick included, and reinstall fires `levelLoad` again.

An uncatalogued host level sends no relevel, so its reinstall is not followed and its clients keep their own install (*The host names the next map*, above).

A held slot is bounded by the transport, not by the gate: a peer that never reaches parity holds an admitted slot for as long as its keepalive survives. Accepted, because the case it covers is a peer on the *right* mod whose content diverged, which is recoverable by construction. A genuinely wrong mod still closes, on the id, at admission.

### Leaving and ending a session

Membership changes only through its own verbs (`scripting.md` §10.4). Navigation never changes it, and the frontend is outside every session (one interim exception: §Role model, *Runtime entry*).

- **Leave.** A client sends netcode's disconnect, drops its endpoint, and lands at its mod's frontend as single-player: the one membership change that lands somewhere, because a client cannot keep a world it never owned. renet_netcode reports a client's disconnect packet and a keepalive timeout as the same transport ending, so the host reads one from a client it heard within netcode's 15 s timeout window as a disconnect, not a timeout, and holds the seat. The disconnect is one unacknowledged datagram: if it is lost, the slot times out.
- **Every host-side ending lands a client where a leave does**, minus the disconnect: a session-ended cause, a refusal at admission, a lost host, a connect whose attempts all fail, and any later host close. A first connect still retrying has not ended. A cause that arrives in the same update as the host's disconnect still drains, because the transport reads Control at the connection's end. An ending before boot clears lands at the frontend (`boot_sequence.md` §First-launch hold).
- **The client's level stops at once.** From the role change to its unload, that level runs no tick, crossing or command drain. Nothing the host named outlives the leave: no relevel record, spawn-pose hint, or host-named load, queued, in flight or installed.
- **End.** The host sends each connection that has participated, held between levels included, its final character, then every slot the session-ended cause. It tears down every remote pawn and projectile presentation, holds no seats, and becomes single-player at once. Its level keeps running.
- **Final character.** The persisted per-owner slots the host replicates to that client, on Control: the join seed's mirror. A slot that never replicates is the client's own, and the host's copy is only what the join seed carried, so it stays out. It also carries the seat's loadout, harvested from every bound pawn before any final character is encoded, so gear picked up since the last level start reaches the player. A client leaving on its own asks for its final character (`RequestFinalCharacter`); the host harvests that seat's pawn and answers the same way, and answers no connection that never participated. A reward written before the end reaches the player. What the client does with it: `scripting.md` §5.
- **Closing transport.** An ended host keeps its server only to deliver the closes. It admits no one, sends nothing after a slot's cause, and is pumped every frame, in every boot state, until every slot acknowledges or 2 s of host time pass. It then sends netcode's disconnect to any remainder and drops.
- **Exit.** On every exit path a client leaves and a host ends first, so peers learn at once rather than at the keepalive timeout. The host then pumps its closing transport for at most 2 s of wall time.
- **Role state.** Session build, leave and end share one derivation of role-bound state (`crates/postretro/src/session/role_state.rs`): spawn authority, mover auto-close timers, scheduler role, owner-slot writes, `session.hosting`, `session.hostAddress`, `session.openSeats` and the seat ledger. A machine that left or ended therefore holds what a session started without network flags holds, except that an ended host keeps seat 0, with its pawn binding and carried loadout.

## What gates, and what replicates instead

**Hash only what cannot be replicated.** A digest is a fallback, not a first instrument: replication makes two peers *agree*, where a digest only lets them refuse each other. Every value a client simulates against that the host can send is sent — the host resolves that slot's pawn tuning at the participation transition and resends it whenever it changes, and the client installs it instead of reading its own registry. After a pawn's first whole payload, the host resends only the parts and weapon rows that changed. A client that refuses a payload holds none, so the next change goes to it whole.

The client predicts with the host's numbers, never its own, and the sites that resolve tuning keep **no fallback to the local registry** for a replicated value. A fallback fires only on the peers whose content differs, which is precisely the case replication exists to fix. This is a behavior semantic, not just a mechanism: a modder testing a movement change in co-op sees the host's values, not their own. First-person weapon placement also rides this payload because later fire authority consumes it. So does the slot the host composed the pawn's inventory active with (a carried selection after a level change or rejoin). The client composes its pawn's inventory only from the payload, starting on that slot, or on the first populated slot when it names none. That slot is fixed at spawn and never tracks a switch, so a switch resends nothing, and a later payload merges into the live inventory without moving the selection. The client drops its installed payload at demotion and at level unload. A pawn baseline that arms before the payload lands (the Control resend still in flight on a lossy link) holds no inventory until it installs, as its movement already waits; it never composes from the client's own descriptor or a previous level's payload. View feel and movement/weapon sound keys are stripped from tuning, so player view-feel settings survive a join and owners retain local sounds. Viewmodel motion (`movement.md` §1), every `glow`, and a projectile light's `followGlow` follow the same rule, and none of them enters the mod digest. A client takes glow from its own descriptor on every install, never from the installed weapon, so a host row that drops a projectile and a later one that restores it lose nothing. The pawn's evaluated weapon switch and attack speeds also ride this payload, outside the weapon rows, so a change to one rebuilds and cancels nothing. A speed can move every tick, and each change costs a message. So the first change after a quiet spell goes at once, a run of speed-only changes goes four times a second and ends on the last value, and any other change goes at once. A late speed is safe: the host times a switch from the durations its press declares (§Combat authority, Remote equip follows client ticks), and a swing from the speed its start declares. Activation programs, scaling bases, and action aliases come from the host. Observer cues separately carry frozen host fire/impact keys, resolved against local sound assets.

**Life-state profiles are host tuning.** Each pawn payload carries the mod-wide names declared by player archetypes, their explicit host IDs, that pawn archetype's profiles and the table revision. Player IDs can be sparse when the shared table also contains NPC-only names. Movement records carry state id, elapsed host ticks and revision; runtime capability stamps are derived locally from the matching profile before prediction/replay, never from client descriptors. Name changes rebuild the revision; profile-only edits replace its entry and restamp during tuning rebuild. Installed table history retains four recent revisions plus the live pawn's pinned revision. If a record's revision or profile is unavailable, preserve the pre-merge state, revision and stamps and rebase elapsed for the pending replay so no command counts twice; adopt a later incoming record only when its matching table and profile are available. An unresolved tuning rebuild likewise preserves live stamps. Never interpret an id under another revision's table. Demotion and level unload retire these client tables with tuning; local mod reload cannot remap host-owned state (`scripting.md` §12).

**Assist facts come from the host.** Movement records also carry whether the pawn's current state declares `assistable`. The own pawn ignores that field and restamps from its installed profile. For remote pawns only, a connected client retains the life-state id and `assistable` bool from records it otherwise drops for want of a local movement component; it compares retained ids only for equality, never resolves them through a table, and runs no gate on a remote pawn. Retention clears with the pawn's identity and at level unload and demotion. Pair numbers never come from client evaluation: the host sends each helper's client, on its own local-pawn record, the radius and required ticks for every assistable candidate, and each target's client the required ticks of the assist it receives. Both are authority metadata on that record, so a change resends it to its owner at the held baseline without minting one. As with the resolved cursor, a value counts as delivered only once a snapshot ack reaches the snapshot that carried it, since it can stay still for a whole hold.

**Life-state HUD time is continuous presentation.** Gameplay and owner-private `player.lifeStateMs` samples use exact elapsed ticks. The UI clock follows predicted elapsed plus render alpha through bounded strictly positive rate correction, advancing on every positive-duration frame, each frame's advance capped at the sim's catch-up cap (`MAX_ACCUMULATOR`) so a stall never runs the display ahead of gameplay, even through backwards prediction corrections or lost snapshots. Only a real pawn/state/teleport reset or an accepted authoritative elapsed decrease resets it. Accepted samples retain reset evidence before replay, including intermediate decreases within one frame; rejected or omitted samples supply none. A kept-name table remap is no transition. This UI value never feeds conditions, crossings, replay or the bleed-out deadline (`scripting.md` §5).

**Timed weapon meters project from the host's samples.** On a connected client, reload progress, weapon cooldown and heat arrive about 30 times a second as owner-private samples, each stamped with its snapshot's server tick. The display projects each between samples from the slope of the host's own samples, never local tuning, and only in the direction the host's fixed tick ramps it: reload progress up, cooldown and heat down. A shot moves against that direction, so an interval that nets against it shows raw. With zero delay, an interval can still net in the timed direction and project, with error bounded by one shot's step. Projection advances only while the two newest intervals agree on slope, stops at the slot's bound, and holds once the newest sample is older than a cap, so an outage freezes the meter. It runs on the samples' own timeline, a smooth clock built from time sync that trails the host by the transit time, so the meter stays in step with the raw reload flag and its sounds. The reload meter and its flag go by the own pawn's weapon action instead (§Wire/codec invariants), placed on that same clock, so the meter, the reload clip and the procedural dip end on one frame; the samples stand in until a record of the pawn arrives. It is display only: UI reads of the slot see the projection, while the store, state crossings, reload sounds, fire gating and the cooldown reconcile see the samples. Nothing for it crosses the wire. Only accepted newest snapshots with valid state batches contribute samples, including held values omitted or resent at the held baseline; rejected batches and refresh-excluded records contribute none. Cell projection requires a capacity sample naming the same host weapon slot. Slot changes and resource absences clear that stream; unload, manifest rebuild, rejoin and demotion clear every history and its clock. Decided, not yet built: cell leaves these meters; a refilling count travels as a carrier's resource pair (`items.md` §1).

**Assist bars are display-only prediction and projection.** The owning client predicts its own `player.assistProgress` with the host's accumulator step on forward-predicted ticks only, never in replay, after that tick's movement prediction, over interpolated remote pawns (the interpolation buffer's pose at the last frame's render tick, never the registry transform a snapshot apply overwrites), their retained facts and the host's pair table. A candidate with no table entry yet makes it abstain and show host samples. Each host sample is checked against the prediction recorded at that snapshot's acknowledged input tick, never against the current value: within one increment it stands, a 0 against a higher record drops the bar to 0 until a real release or a host sample above 0, and any other disagreement rebases. A host value the bar took while the step had no target of its own (a rebase onto a no-target tick, or the exit from that drop) carries across the step's next acquisition or switch, so the bar never falls below it. Only a change of armed pawn clears the step; every applied own-pawn record re-reports the same one. A record from before the hold's last reset does not exist, so a stale sample cannot touch a fresh hold. The step, records and correction live in `client_assist` (app side, since netcode's forward prediction takes no registry); the receive loop hands it one (acknowledged tick, committed sample) pair per applied state batch on `ClientApplyFrameOutcome`. The target's `player.assistReceivedProgress` projects between received samples at the slope the host's received required ticks give; its first nonzero sample and any decrease show at once. With received required ticks of 0 or 1 there is no slope to pace it: it never extrapolates, holds through samples at or above their predecessor, and shows a sample above the display at once. That stream sits beside the weapon `Ramp`s in `state_slots/timed_slot_targets`, outside their agreed-slope rule. Both reach only the UI display map (`ui.md` §3). The store, crossings and conditions see host samples alone, and success presentation plays only from the host's assist fire lists.

**Defense layers resolve on the host.** Damage stays host-only, and so do layer drain, recharge and parameter evaluation; a connected client predicts no layer value and evaluates no layer parameter, so a parameter fault warns only on the host. The layer component never replicates. A player's layer values ride owner-private engine slots keyed by registered layer name (`scripting.md` §5) and never reach a teammate; a teammate HUD would be its own replication decision. A pawn without a layer sends that pair as `Unset`, which clears its owner's slot (§Combat authority). An enemy's layer reaches clients only as the damaged-enemy roster's host-sampled shield pair. Per-owner values arrive after spawn, so the host re-evaluates a pawn's layers at once when its seat binds, which also restores a carried value waiting on the seat, and when a join seed writes a slot. Each time, a layer still full at the capacity it had refills to the new one, and one below it only clamps.

**Statuses resolve on the host; presence is presentation.** A connected client predicts no status and no tick. Each entity's status presence replicates as a bitset over the host's declaration order, sent only while a status is live, so an unafflicted entity costs nothing on the wire. The host's status names ride the tuning payload, so a client maps presence to its own statuses by name and shows nothing for a name it lacks. Each machine throws a status's effect and plays its tick sound from presence; no emitter crosses the wire. A host reload that reorders statuses may mis-map presence until the new name table installs; the mis-map is cosmetic. Status names enter neither the mod digest nor the state-schema fingerprint. A client fills a status handle's local-only `.active` read (`scripting.md` §2) from its own pawn's replicated presence.

**Level environment rides the same payload.** Every pawn's tuning carries the host's level environment: the level default gravity (worldspawn `initialGravity`, then any `setGravity`) and the host's fluid table, name and viscosity per fluid in declaration order. A fluid's `status` is host-only gameplay data and never rides the fluid table. The environment is level-scoped, so an environment-only change installs without rebuilding the client's pawn tuning. A connected client builds its prediction and replay environment only from the installed values: it never reads its own level gravity, and it resolves level fluid names only against the host table, never its own registry, because admission gates on mod id and never on version. A name the host lacks is dry on the client even if the client declares it. Before the first install the client builds its volumes with every fluid dry and does not predict. Every fluid field but name and viscosity is presentation and resolves locally by name, as sound keys do; a client without the fluid shows none. Peers may therefore see different opacity and murk, a visibility difference non-competitive co-op accepts. Fluid surface drift is the exception: it agrees with the swimmer it depicts, so it resolves from the installed fluid table and tuning, and re-resolves on each install (`rendering_pipeline.md` §7.3a). Changed tuning is queued immediately before the snapshot send, so a mid-level `setGravity` costs at most one correction; loss retransmit or lane reorder on a lossy link can still deliver it after a snapshot. Regional volumes themselves are PRL data the content digest proves, not replicated; a teleporter's armed state is the one runtime exception (§Current contract).

Repeated receive of unchanged effective weapon tuning is idempotent: it does not refresh the descriptor, rewrite the live Weapon or cancel activation execution. A genuine tuning/program change validates atomically and cancels future work under the existing lifecycle. Snapshot materialization must preserve a live burst or charge across ordinary repeated receives.

What stays hashed is what replication cannot reach: a *computation* both peers run independently over the same replicated state, and content too large to send. Reaching for a hash on a value the host could have sent produces a false refusal — the mistake a later widening is most likely to make.

**The covered set is partial by decision, and the gap is named.** Script-declared reaction and event lanes are not hashed. One carries runtime allocation handles rather than content; in the other, whether a declaration is prediction-relevant is keyed by an open string namespace, so no compile-time guarantee is reachable for "someone added a new prediction-relevant primitive." Both escapes are mechanisms rejected elsewhere: hashing the lanes wholesale demotes every peer when a sound argument changes, and hashing a chosen subset is the same fail-open pattern that once left static collision geometry unchecked. Level-local script content, declared at level setup, falls between the two digests' schedules and is uncovered for a third reason — neither digest looks there. Two mods differing only in these lanes pass both stages and can diverge on locally-simulated state. Once `occupancy` families exist, these lanes also decide the replicated slot schema, which each peer collects from its own scripts (`scripting.md` §5); a divergence there drops every replicated slot rather than refusing the peer. Models and clips are uncovered too: clips pose the hit zones behind client hit declaration with no digest over them, and a shared clip library is one more file in that gap. A total-coverage claim would be false.

Within a type the digest does reach, the recipe is a **denylist**: bind every field and name any skip, so a field added later is a compile error rather than a silent omission. An allowlist is what produced the fail-open above — a new field defaults to unhashed, and no test catches the one you forgot. The guarantee covers fields inside reached types, not whole lanes; a new lane still escapes, which is why the uncovered set is enumerated rather than assumed empty.

### Level identity and level content digest

Two values answering two questions. **Identity** says *which map* — the catalog id, falling back to a normalized content-root-relative path for an uncatalogued level. **The content digest** says *is the content the same*.

The digest's membership rule is one line: **a deterministic input to client prediction belongs in the hash.** That rule is what put mover identity, path, motion, carry policy, and mover collision geometry in it, and what later added the static world collision the client builds its own trimesh from — the same fail-open recurring on a second surface, because movement prediction and client-authoritative hit declaration both run against that trimesh. Environment volumes joined by the same rule (`FINGERPRINT_EPOCH` 3): every record field — source entity, priority, gravity, push, fluid name, brush planes and bounds — in map order, since order breaks overlap ties. A push volume's `force` rides a sibling section the record recipe cannot see, so it is hashed explicitly after the records: only forces other than 1, each keyed by its record index. A map whose every force is 1 hashes as it did before `force` existed, with or without the section, so the epoch stays 3. The digest names three skips: fluid surface faces, which are presentation, the level default gravity, which the tuning payload sends, and the worldspawn `ai_wake_lead`, which only the host's AI tiers read. Fluid declarations stay out of the mod compatibility digest for the same reason. Worldspawn `corpse_budget` also stays outside the level digest. NPC life-state declarations and the mod's corpse budget stay outside the mod compatibility digest. The host supplies shot-pass behavior through replication. Teleporters joined by the same rule (`FINGERPRINT_EPOCH` 4): each record's source entity, mode, brush leaves, destination pose and, for seamless, landmark pose, in map order. They skip `arrival_sound`, which is presentation, `on_teleport`, which only the host dispatches, and `enabled_on_spawn`, since armed state replicates. Anything a client *simulates against* and the host cannot send is a candidate; presentation is not. Blocking volumes that stop players joined by their shape, in map order. A map with none hashes as it did before, so the epoch did not move. Two named skips: whether one also stops NPCs, and volumes that stop only NPCs, since the host alone moves NPCs. A mover's path is its own resolved nodes, each a name and an origin (`FINGERPRINT_EPOCH` 6). Map groups and a trigger's target scope are skipped: only the host fires commands. Each static and mover triangle's shot rule joined (`FINGERPRINT_EPOCH` 5 and 7), since shot prediction reads it. See-through class and sight rule are skipped: no client predicts from either.

They stay separate rather than folded together because same-map-different-content is a different diagnosis from wrong-map, and a player can act on the difference. Identity alone cannot discriminate: a catalog id is **mod-scoped**, so two mods may each declare the same id over different files. Admission closes that case, not identity.

The digest is deliberately not a hash of the compiled level bytes. That would turn a cross-platform bake difference into a hard connection failure.

### Presentation events vs. replicated state

Combat feedback is presentation, not gameplay replication. Floating damage-number spawns are disposable events: the host offers each once to the listen host and every participating client, even if local rendering skips intake, including for enemy-on-enemy hits and impacts without a source. Loss or reordering may omit or reorder a number; held/demoted clients receive none, and late joiners get no replay. Personal damage-number display preferences are deferred. Damaged-enemy health and shield bars use bounded, recoverable shared expiring state, as below. XP/reward ownership and player-event audiences retain their existing contracts. Enemy health and state stay host-only; clients display host-sampled bar facts without simulating them, so these cosmetics do not enter a digest or block a join.

**Impact bursts follow the same rule: one per contact on every peer, spawned locally.** A burst never crosses the wire. The firing peer's own simulation spawns it: the host's local fire, or the client's predicted hitscan and projectile contact, gated like its `impact` event, so a dry or silent pull shows none and a later rejection does not retract it. Every other client spawns it from the reliable observer impact cue's contacts when that cue presents (below), using each contact's normal. The host spawns it for a client's shot from the validated contacts: a hitscan's at HIT ingestion, a marched splash shot's at its blast's release, a direct projectile's when its flight arrives at the contact (§Snapshot envelope). One route per peer is the invariant: splash sends no Presentation-channel burst, since it would double the cue's. An impact that publishes no cue (no `shot_id`, or more contacts than a cue carries) shows no burst to observers.

**What the burst is.** Each peer picks it from its own content (`entity_model.md` §8). One burst per contact, spawned locally, stands. The cue names the weapon and the resolved damage type, frozen at the shot, and each peer reads that weapon's own descriptor, never the weapon in the shooter's hand. A peer remembers what a removed body was for as long as a contact may still name it, so the shot that kills a body still throws that body's effect. A policy's throw, and a host-only reaction's to other machines, do cross the wire, as a presentation command (`SpawnParticles`, Player-addressed presentation commands below).

**Observer cues present on the render tick.** Each observer weapon cue carries the host tick of its event: the fire for an activate cue, the contact for an impact cue (§Message family). A client holds the cue until its render tick reaches that tick, so the fire sound, burst, impact sound and named events (`activate`, `impact`, aliases) land with the drawn shot. Held cues present in tick order, then arrival order, except that a shot's activate precedes its same-tick impact, even when the host sent the impact first. A cue whose tick has passed, or that arrives before the render clock names a tick, presents on arrival. Each cue resolves its anchor on the frame it presents. Mid-session no cue is dropped unfired: the held store's bound counts unmatched cues, and at it the earliest-tick cue among the held and the arriving one presents, so there an impact can precede its activate. Level unload and demotion drop held cues with their world.

- **Stated identity.** An impact cue names its projectile's network id when the shot was a projectile, and the player pawns its contact or blast damaged. Hitscan and projectile impacts are told apart by these fields, never inferred.
- **Projectile contact.** A cue matched to a projectile in flight never presents before that projectile's drawn contact (§Snapshot envelope), even past its tick, for every projectile weapon. A cue whose projectile is not mapped when its tick arrives presents then without a flash, since the flash needs the projectile's descriptor; a projectile that first maps after its impact presented is never drawn and never flashes.
- **Hit on the local pawn.** A cue naming the local pawn, as contact target or among the damaged, presents on its arrival frame, as the damage the host applied reaches the client. Its shot's held cues present first, and an incoming projectile retires that frame, hidden or not. A hit on a teammate stays on the render tick.
- **The shooter's own shot stays predicted.** The firing client presents its own effects at its predicted contact and never receives its own cues. Render-tick timing applies only to other players' and the host world's actions.

Damaged-enemy overlays use one host-selected roster for the host and every
participating client. Any qualifying source enrolls a live, unheld replicated
enemy. Original host damage time plus authored linger determines expiry; the
host's authored maximum-visible cap applies once. Equal-time overflow keeps the
highest stable, non-recycled `NetworkId`s. Damage edges stream directly into
bounded selection, and health/shield expressions are sampled once per selected
target after final frame removal, independent of recipient count.

The dedicated unreliable Presentation lane carries complete sorted rosters
(`WireOverlayRoster`), including revision, publication script time, original hit
time and expiry. Changes publish at most ten times per second; unchanged state
repairs every 250 ms, including empty state. A new participant receives the next
current publication with remaining lifetime. The host applies its authored cap K
once. Clients accept the host's complete roster up to the hard wire limit of 64,
even when compatible local cosmetic configuration specifies a different K; they
do not reject or re-cap host membership. They wait for entity baselines and the
existing snapshot/RTT presentation clock, then project facts onto local display
copies using local templates, anchors and accessibility settings. They retain no
Health or damage authority. Older revisions cannot resurrect removals;
equal-revision repair cannot restart expiry. A monotonic presentation-clock
high-water mark prevents clock re-anchoring from reviving a bar. Pools project
the selection without applying another cap ranking or timer. A compatible
cosmetic-only refresh within the same participation rebuilds local projections
while preserving revision and expiry fences; level and participation resets
clear them.

The revive marker (`assistableTeammates` overlay) is not rostered and adds no wire data. Each machine derives it from assist facts, positions and the pair table it already holds, and it never marks the local pawn; it stays out of the mod digest like every overlay. See `ui.md` §1.

All Presentation payloads, including disposable damage-number spawns, recoverable
rosters and private commands, carry the existing participation epoch. The client
accepts only its active epoch, so packets from before demotion are rejected after
re-promotion. Epoch framing adds no per-message reliability or replay to disposable
events; roster recovery comes from complete-state repair. XP/reward ownership, hit
confirmation and private player feedback retain their audiences.

**The player's damage bearing is the declared exception (decided, not yet built).** It is transient feedback, yet it rides owner-private replicated slots, never the Presentation channel, and adds no message kind. It is a continuous fact a HUD binds, not a one-shot command: a per-owner slot binds directly to a HUD widget and holds the latest value until the next hit. The host computes, at the damage chokepoint, a per-owner latest bearing in a frame the client can re-project, a source-known flag (damage need not have a spatial source — `entity_model.md` §7c), and a recency signal. Slots reach the client at snapshot cadence carrying only the latest value, so recency changes on every hit and holds until the next — a count or elapsed time, never a one-tick pulse a snapshot can straddle. Within one tick the last-applied hit wins. The owning client re-projects the bearing against its current view every frame into a client-local, unreplicated, readonly slot. A non-owning client never receives it. The mod HUD draws the indicator; the engine publishes the fact, not the policy.

**Player-addressed presentation commands.** A player event's presentation reactions (`playSound`, `spawnParticles`, `rumble`, `flashScreen`, `vignette`, `screenShake`; `scripting.md` §12) present on that player's machine: locally for the host's own player, else as a Presentation-channel command sent to that client alone. Delivery follows the lane: unreliable, so a lost command presents nothing, and a client held, demoted or between levels presents nothing. The client drops a command carrying a non-finite number at intake, and turns each other command into the same local command a local reaction enqueues, so the receiving machine's accommodations (flash limiter, reduce motion) apply. The wire type mirrors the engine command inside the net crate; conversion lives in `postretro-netcode`, so no engine type enters `net`. Presentation from any host-only source follows an author-declared audience. Recipients resolve once, from the command's audience and its fire origin, independent of command class, so forwarding another command class later changes no routing. Trigger defaults: sounds to every machine, rumble and screen effects to the activator. A host-only source with no subject plays sounds everywhere and keeps screen effects on the host. A particle throw (`spawnParticles`) routes as a sound does. An every-machine source presents locally. A forwarded sound carries its emitter's world position, captured when the event fires. One ordered queue preserves local/forwarded command order. The host routes participating remote seats through `ServerPresentationPayload::Command` and presents the host seat locally; disconnected seats receive nothing. `closeDialog` and text/cell verbs remain host-local and warn at hosted trigger installation rather than forwarding.

**An opened menu is never lost.** `openMenu` and `showDialog` resolve their recipients as a flash does, but a remote player's goes as `ServerMessage::OpenMenu` on the reliable Input channel, holding the tree's name and its `onCommit`: a reaction's name, or what it asks for. It carries the participation epoch: one of an ended participation opens nothing, and one that overtakes its marker waits for it. The client opens the menu from its own content and warns for a name it lacks. Its dialog's commit runs there. Alone, a menu that names no player of this machine opens nowhere.

**An ask is never lost.** A guest's press on a transaction or player request goes as `ClientMessage::Ask` on the reliable Input channel, holding the kind and the name. It carries the participation epoch, so one sent in a level the guest has left is dropped on arrival, and outside participation none is sent. The client judges nothing: the host looks up what may be asked for, queues it and answers (`items.md` §5). A name that is blank or past the wire's bound is dropped.

**A particle throw crosses as a point.** `SpawnParticles` carries the effect's name, a point, a normal and a shot direction, each direction zero for none. The receiver resolves the name against its own content and warns once for one it lacks. It draws its own burst, so two machines' pieces differ. A reaction's throw at an entity is sent as that entity's place when the event fired. One at a shot's contacts is never sent, since every machine runs that event itself. An impact policy runs on the host alone: it throws there within the tick and sends the other machines one copy each. The author's side leaves out a name the wire refuses, with one warning, and still throws locally.

### Mod identity

The manifest declares a stable id and a version. **The id gates** — it is the namespace that makes a catalog id resolvable, so peers must declare the same one. **The version never gates.** It rides the same message and serves display and diagnostics only; exact-version equality would refuse a friend on the previous build over a change no client simulates. Because a gating and a non-gating value share one message, the no-compare rule is commented at the comparison site rather than left to inference.

Both are **frozen at first commit** and do not move across a hot reload, diverging from the atomic-replace discipline most manifest lanes follow. Admission is terminal, so a mid-session id change would invalidate decisions already made, with no state to demote those connections to. The compatibility digest is the opposite case and re-hashes on every reload, because parity has a recovery path.

Identity is declared, not proven — tamper resistance is a non-goal, and neither field is a security mechanism.

## Session-state ledger

State that survives a level change, enumerated rather than accreted:

- **The connection** — its id, lifecycle stage, last parity declaration, and the host's per-slot revealed record, which a host level change does not clear. On the client, its latest spawn-pose hint, which survives the level-scoped reset and demotion and goes with the endpoint when the client leaves.
- **The seat** — the host-minted durable player key, its asserted claim when one exists, and its carried state. After a seam crossing it also holds its arrival until its first spawn in the next level, or until the arrival clears (`boot_sequence.md` §4). Its placement assignment and the overflow round-robin position are level-scoped (*Slot lifecycle*). A seat sits above participation and is never released by a level transition.
- **The roster** — the host's seat-keyed projection of host-minted seat ids, current connection state, and remaining fresh-seat count. Each entry also carries the seat's status and display name (`scripting.md` §5). A change to statuses alone publishes at most once per `STATUS_ROSTER_INTERVAL` (250 ms) of the hold clock; any other roster change publishes at once. Player ids stay host-local for rejoin.

The rest is defined by subtraction. Everything level-scoped and everything per-slot clears on demotion, so what survives a session is exactly what a demotion does not touch.

Seat ids are non-recycled within one session. The `u16` namespace therefore has no
recovery path after exhaustion: new remote admissions remain unavailable until a
new session starts.

The pawn a seat currently owns is one fact stored in two directions. The host's seat table keeps seat→pawn; the entity registry keeps the pawn→seat reverse index, as a sparse map parallel to the component columns — never a `ComponentKind`, which would make it a wire discriminant. That reverse index is what lets owner-addressed layers holding only a registry and an `EntityId` — impact effects, impact policy, reaction dispatch — resolve a pawn's owner. It also keeps a host without a pawn of its own from borrowing a client's as its local player, so host input moves no client's pawn. The seat table is its sole writer, through one binding call that updates both directions together, so an entry exists exactly while a seat is bound to a live pawn: a rebind clears the outgoing pawn, a rejoin hold clears the held seat's pawn, and `despawn` clears the entry.

Three constraints bind the seat wherever it lands. It sits **above** the participation lifecycle — the exit sweep clears a slot's state, never its seat, or a level change would churn the identity the seat exists to preserve. Its type belongs in `foundation`, the only crate the binary, `entities`, and a later floor-crate consumer can all name; `net` is postretro-free by contract and cannot depend on `foundation`, so a seat minted in `net` forces a duplicate the first time per-seat storage reaches the floor slot table. Seat *ids* may cross the wire as a bare integer, but seat *contents* never do — that is what keeps the transport registry-blind. One exception: a carried loadout crosses as a names-only mirror (`CarriedLoadoutWire`: strings and integers, health and layer values in hundredths) that depends on no engine crate. It goes between the host and that seat's owner only, in the join seed, at each level start and checkpoint, and in the final character. The host checks a join seed's loadout against its own mod before the seat carries it: a weapon stays when a descriptor of that name has a weapon component, an ammo type when some weapon's ammo resource names it, a layer when the mod registers it; a magazine clamps to its weapon's size, health to the player's maximum, a non-initial life state arrives initial, and an active slot naming no kept weapon selects slot 0, each with a warning. A rejoin into a held seat keeps the held carry. A grep gate (`net_loadout_wire_is_names_only`) keeps the mirror names-only.

**Durable ledger.** The durable part of the ledger has one serialization: a versioned ledger document holding a level, global slot values, faction sentiment and seat records. A seat record holds a claim, a display name, per-owner slot values and a carried loadout. Connections, holds and placement are live and never serialize. A run or world save is a document with no seat records, and a character save is one seat record (`scripting.md` §5). A run's level record may mark its checkpoint as a level seam's, with seat 0's landmark-relative pose; a file written before the mark loads as unmarked. Revisited-map state and a host-migration handoff each add a named section. Readers ignore a section they do not know, and writers keep it. Each character has its own id, and that id is the claim it joins with. A host checks a joiner's loadout against its own mod and never stores it. The run's `maps` section, keyed by catalog id, holds taken items and dropped weapons (`items.md` §6). A reader drops an entry it cannot read, with a warning, and keeps the rest. Takers and droppers are named by character id. The run in memory also names a player without one by seat, until that seat is released; no file does. Decided, not yet built: each map's record adds the rest of what it remembers to that section, and the run then holds each player's run-scoped per-owner slots by character, a guest's included (`entity_model.md` §7f, `scripting.md` §5). The run also holds which end of each level seam is which map's (`entity_model.md` §7e). `Relevel` says whether the map starts or resumes, so a guest runs the same list as the host.

The roster publishes no lower than admitted. Admission checks the build constants, the mod id and any session password, then admits automatically. It never asks the host who the peer is. A peer below it has proven only that it can reach the socket, so it receives no roster frame — not even a seat count. Admitted and participating peers receive the roster frame, encoded separately with their own seat.

## Game-logic-owned apply invariant

The transport crate emits typed snapshots and **never mutates the registry.** All registry-touching replication lives in `postretro-netcode`, which owns the two halves of the data path:

- **Host serialize:** walk the authoritative replicable set, stamp each `EntityId` to its stable `NetworkId`, convert to wire mirrors, and build per-client baseline/delta/despawn records. Borrows the registry **immutably**.
- **Client apply:** apply `FullBaseline`, `Delta`, and `Despawn` through the mapped `NetworkId→EntityId` state machine. Full baselines materialize or refresh entities; deltas mutate only a mapped, live entity whose held baseline they supersede, and a delta at the held id refreshes only its metadata; despawns remove mapped entities idempotently and drop their mappings. A remote projectile presentation or host enemy acks its despawn on receipt and leaves the registry at its tombstone or its drawn retirement, whichever is later (§Snapshot envelope, §Time sync).

`NetworkId` is the network-stable identity assigned by the host; the host owns an `EntityId→NetworkId` allocator (monotonic, never recycled, stable for an entity's lifetime) and the client owns the inverse `NetworkId→EntityId` map. Stable ids keep the client's mapping coherent across snapshots. This is the network projection of the entity-model ownership rule (`entity_model.md` §6): game logic owns entities; replication is just another reader (host) and a controlled writer (client).

**Reload endpoint stream.** Reload endpoints cross the fixed-tick/frame boundary
through one bounded stream per weapon. HUD and owner-private projection keep
independent cursors and acknowledge only after sampling. Equal endpoints from one
simulation tick coalesce with an observable count. On overflow, the oldest retained
run is dropped and loss is observable per consumer; retained runs stay FIFO. This
bounds stale playback when authored reload cadence outruns publication.

### Snapshot apply ordering

On every client game-logic frame, apply received snapshots before state-crossing detection. Snapshot apply mints a frame-stamped `SnapshotsApplied` witness; crossing detection consumes it after game logic settles same-frame local slot writes. The witness cannot be forged or reused from a prior frame, so crossings always observe received replicated state before they inspect the slot table. On connected clients, threshold watchers on the four timed weapon meters observe each applied raw sample in order, retaining intermediate crossings when several snapshots arrive in one frame. Their reactions dispatch at this same crossing stage against settled raw ambient state. Predicate watchers and other thresholds keep frame-final cadence; display projection never supplies a crossing observation.

Current component payloads are `Transform`, `PlayerMovementState`, `MeshAnimationState`, `KinematicMoverState`, `TeleporterState` and `StatusPresence` (*Statuses resolve on the host*, above), added in `ComponentKind` numeric order. `PlayerMovementState` includes presentation-only `aim_pitch` for remote-avatar pose presentation. `MeshAnimationState` carries the current animation state name and its rate scale (*Weapon action*, below); descriptor mesh data stays local. `KinematicMoverState` carries phase only: `mover_id`, segment index, direction, mode, elapsed/wait milliseconds, started/completed/blocked flags, velocity, optional target segment for move-and-hold, and rotating phase (`spin_angle_rad`, pre-tick spin angle, active-at-tick-start provenance, current spin rate, target spin rate). Tick provenance lets replay reconstruct the motion that actually produced the authoritative pose when completion or a later command changed the post-tick gate. Static path, collision geometry, and spin authoring (axis, acceleration, `carry_yaw`) stay in PRL `KinematicGeometry`; the level content digest proves cross-peer parity before this phase is trusted. `TeleporterState` (component kind 24) carries the teleporter's map-order index, source entity and armed state. The client binds it to its own installed teleporter with that index and source entity, as mover phase binds to its mover: nothing spawns on receipt, unbinding leaves the installed region in place, a payload naming no installed teleporter binds nothing, and a record disagreeing with its binding is rejected with a warning. Reconcile replay reads each mover's pose for a replayed tick from the client's mover history: the exact sample, else the phase stepped forward from the newest sample at or before that tick. History holds authoritative samples only, each at the tick of the snapshot that delivered it. No apply, predicted tick or replay adds one, so nothing a client predicts goes stale there or evicts a sample that rider presentation reads. Replay steps with the driver live prediction uses, so both give an input the same mover pose (§Current contract, Predicted-tick clock). Before an entry's first ack, snapshot jitter can deliver a sample past the predicted tick. That sample waits in history while the mover steps on from its older one; the first apply or predicted tick to reach the sample's tick reseeds the mover from the newest sample at or before it. A mover first bound by such a sample has no older one: it lands whole on that sample and holds there, published at rest, until the predicted tick reaches the sample's tick, so a mover never leads the clock. Replay before every retained sample resolves the oldest at rest, so live and replay agree during a hold. Every hold ends by the entry's first ack. Replay resolves every mover once per replayed tick and carries one reusable working phase forward, so its cost scales with movers × replayed ticks rather than with collision queries, and a warm replay allocates nothing.

Player movement grounding is a widened ground reference (`Airborne`, `World`, or `Mover(mover_id)`) rather than a bare boolean. The net crate validates enum shape, finite numeric fields, and movement-state-local numeric invariants before typed apply. A sliding floor normal must be absent or bounded and unit-length within a small squared-length tolerance. Resolving a mover id to a loaded local mover is engine-owned client apply.

Knockback is host-authoritative combat state. Snapshots carry total player velocity and its protected knockback and push-drift portions (`movement.md` §6); reconciliation restores all three before replay, without reapplying the hit. The movement state includes `Swim` with its fluid index, and the swim re-entry latch rides beside it. It includes `Vault` with its path payload (clock, target and start offset in the target's frame, mover id, entry speed); the net crate rejects a non-finite or out-of-contract payload, and merge rejects a vault onto an unknown mover as it does an unknown ground mover. The vault's tuning stays local, and the ledge probe that enters it is recomputed by replay, so entry adds no wire field. The movement state carries the teleport record (`movement.md` §6): `u8` generation, accumulated yaw, last teleporter as `u16`, and the latches as exact bytes — a little-endian `u16` count, then that many little-endian `u16` indices in strictly ascending order — inside bitcode's own length envelope. The net crate rejects a non-finite yaw or one outside (−π, π], a byte length that disagrees with the count, unsorted or repeated latches, and the `0xFFFF` sentinel as a latch; reconcile rejects an index past the client's installed teleporters. The output-only immersion component never rides the wire; `player.immersion` reaches its owner as an owner-private slot. A fluid-table change remaps a swimming pawn's fluid index by name. The host freezes direct-hit tuning at fire time and derives impulse from accepted hit geometry or projectile travel direction. Clients never submit impulse magnitude. Predicted projectiles remain presentation-only until authoritative movement arrives. Response tuning travels with the host movement descriptor. The wire and tuning payload versions reject older peers that cannot represent these fields.

Reconcile ordinarily classifies each correction by size. A small one is smoothed as a presentation offset that decays once per predicted fixed tick; one at or past the teleport floor snaps. A smoothed correction composes with the offset still in flight, so corrections landing before the last has decayed, or in one frame, leave the presented eye continuous. A composed offset at or past the teleport floor snaps by the same rule, with an eye-only camera cut: no view turn, identity change or cue, and history and carry are kept, since each reconcile was ordinary. A teleport-class correction, a first-record adoption and a level reset clear the offset, so nothing composes across them. A correction whose history window crossed `Dash`, `Sliding` or `Vault` takes a wider smoothed band, since those states legitimately produce larger deltas. A vault's exit tick starts in `Vault` and ends in `Normal`, and counts as a vault tick, so the landing never falls back to the ordinary band. A client smooths a mover correction render-only through the presented pose (`entity_model.md` §5), converging in presented time at a rate independent of frame rate, and snaps one that moves any point of the mover's bounds by the teleport floor. Every host-decided mover discontinuity presents through this glide: start, stop, reversal, block reaction, spin change. The mover's share of a standing pawn's correction reaches the eye through that pose, never also through the pawn offset. Leaving, landing on, or losing a gliding mover hands the residual between the mover and the pawn offset, so the eye steps only on a cut. The glide's time constant is the pawn offset's, derived from its per-tick decay, so a residual handed between them decays at one rate. Under lead control (§Host input command queue) the offset decays per tick and the glide per frame, so their rates differ by at most the time-scale band (accepted).

A life-state id or revision change forces a smoothed correction even above the ordinary teleport floor, including composed offsets and records held for missing profile data. It never creates a teleport cut. The owning eye separately eases forced posture at the installed crouch rate, while replay and aim retain the tick capsule. Decided, not yet built: it eases at the live state's own rate, so the client sees the host's glide late but never faster, and an ordinary correction glides the eye by the eye's error, not the body's (`movement.md` §2, Eye easing). A genuine teleport-record mismatch still wins: respawn bumps that generation with no teleporter identity, so the owner snaps and observers cut silently (`movement.md` §6).

A teleport-record mismatch — a post-replay generation, accumulated yaw or last teleporter that differs from the prediction — takes the teleport class at any distance, however close the two arrivals lie. The camera holds across the cut, view yaw moves by the accumulated-yaw difference, mover carry detaches, and the unacked input ring survives, since stamped rotation (§Host input command queue) keeps replay valid. A plain correction at or past the teleport floor snaps too, keeps its carry, and clears the history. The first record a client merges for a new pawn identity is adopted silently: no sound, cut or view turn. Later records, same-pawn re-baselines included, adopt with their view turn and cue (`audio.md` §4).

**Joiner gate.** A client predicts nothing for its pawn until that pawn's first record merges. A record that arrives before the host tuning installs cannot merge, and an idle pawn's later records arrive only while its resolved command tick advances, so while tuning gives the pawn a movement component the client requests a full baseline (refresh reason 3, unmerged local pawn): once immediately, then paced by the 200 ms repair resend cadence, because a forced refresh bypasses the join baseline budget. The merged first record snaps the camera to the pawn's eye through a hold, with no cue, view turn or carry change. A command sampled before that merge carries a zero yaw stamp. Once predicting, the client reads each teleporter's installed armed state, seeded from `enabled_on_spawn`, until that teleporter's payload arrives; a mispredict reconciles like any other.

These metadata validity gates apply:

- **Movement-authority metadata** (`local_player`, `last_processed_client_tick`): valid only on records carrying `PlayerMovementState`. No other record type may carry these fields.
- **Active-weapon metadata** (`active_weapon_archetype`): valid only on records carrying `PlayerMovementState`. `None` means no weapon is equipped.
- **Weapon action**: an optional field with a presence flag, valid only where active-weapon metadata is, a quick weapon's strike or charge excepted. It holds a pawn's running lower, raise, reload, melee strike or held charge: its kind, the host tick it began and its latched duration in whole milliseconds, never 0. Each shell of a per-shell reload is its own action. The tick is in the snapshot stamp's unit, as are the host ticks activation and switch accepts name; `host_ticks` owns the conversions from the host's own counter. It is state, not a cue, so a late joiner receives it and no end message can be lost. Every recipient gets it, the owning client included, whose predicted switches and shots outrank it in that client's own view. There every recorded reload of the weapon in hand plays, since the client predicts none; one the client cut and the host kept shows again. Peers place their own clip by it; shots stay on the observer cue. The NPC animation state also carries a rate scale, 1 except on a `wield` clip played at the NPC's switch speed. A client applies it with the state it came with, at that state's tick, and holds one that is not finite or out of range. Beside the action the record holds the applied attack mode, by position in the weapon's list, so every peer draws the mode's pose.
  - *Strike.* Named by lane, position in its action and the mode it started in. One that lasts 0 ms sends no action, only its cue.
  - *Charge.* Named by lane and mode. Its duration is the time to full. The action outlasts that until a release or a cut.
  - *Quick weapon.* The record names none. A peer finds it through the pawn's class and weapon in hand.
- **NPC carried equipment**: an optional field with a presence flag, valid only on `descriptor:`-class records; netcode rejects the whole snapshot when another class carries it, as for misplaced active-weapon metadata. It holds the wielded weapon's canonical name (empty for none), then the carried weapons' canonical names and the worn gear names, each list sorted by name bytes with no duplicates. A false flag with any name, an unsorted or duplicated list, or a wielded name the carried list lacks is malformed. Each client composes the NPC's mounts from its own descriptors over these identities, wielded in hand and the rest holstered, as it composes a pawn's from `active_weapon_archetype`. A change draws when the render tick reaches its snapshot's tick, as enemy animation does (§Time sync); a newly materialized NPC draws its current lists at once. Absent, a client composes as for an NPC without equipment, from its own descriptors: a debug hot reload that repoints such an archetype's attack weapons reaches a client already showing the NPC only when it next materializes it. Layers, the attack gate and weapon resource state stay host-only, and the compatibility digest is unchanged: descriptors resolve locally by name.
- **Assist facts** (`has_assist_facts` and the pair table and received required ticks it gates): valid only on a `local_player` record, empty or zero when the pawn is unflagged, and never on a despawn. Each pair radius lies in [0, 16] and each required tick count is at most 3600. The pair table is strictly ascending by network id, so no pawn has two entries; an unsorted or duplicate table fails validation.
- **Action prompt.** An optional field, valid only on a `local_player` record: what the host would do for its owner's next press. It names the item `use` would take and whether that is a trade, whether `use` would work a trigger or a seam instead, the item `trade_wieldable` would trade for, and each item's price as a resource name and an amount. A name, since nothing gates on resources: a hot reload or another version of the mod may list them in another order. The host chooses (`items.md` §5), so the prompt and the press agree, and nobody else receives it. A prompt that names nothing is absent. A change alone resends the owner's still pawn until an ack confirms it. Net rejects a price without an item, an amount or a name. The client offers only an item it has mapped, and reads a held or lost one as nothing. So it reads one priced in a resource its own mod does not list, rather than call it free.
- **Descriptor `entity_class`**: valid on any non-despawn entity record (`FullBaseline` or `Delta`) that carries at least one finite `Transform` payload — it no longer requires `PlayerMovementState`. On despawn records, `entity_class` (and all metadata) remains invalid.
- **Rays-pass bit.** valid on any non-despawn entity record, and true only for a corpse whose state lets shots pass (§Combat authority). It changes only when a body enters or leaves such a state or a reload changes its rule, so an unchanged corpse sends no delta, and a late joiner's baseline carries it.
- **Space taken up.** An optional field, valid on any non-despawn entity record that carries a `Transform`. Present while the host says the body takes up space (`movement.md` §6, Body spacing), the recipient's own pawn included: a client cannot tell a living NPC from a corpse, nor judge every life state. It holds the body's capsule radius, reach (`movement.md` §6) and half height, whether it is a player, and the host's order key. Sizes ride the wire because a client holds no agent for a remote NPC. The key decides which way two bodies on one spot part; network ids do not order as the host's own ids do. Sizes are finite and positive and the reach no less than the radius, else the snapshot is malformed. A change of this field alone sends a delta: an NPC dying, a player going down or crouching.

Despawn records carry tombstone metadata only, never component payloads.

### Per-recipient removal

An item can be gone for one player and there for the others (`items.md` §3). The host keeps the entity and tells that client alone to remove it, with an ordinary `Despawn`.

- **The host decides per snapshot.** Each tick it lists, for each client, the items that client's player may not see: what they have taken from a `per_player` point, and another's `visibleTo: "dropper"` weapon. Nothing else may be hidden this way.
- **A removal repeats until it is acked,** and no record of the entity follows it. A client never sent the item gets one too: a first baseline that was overtaken may still be on its way, and only the removal stops the client from drawing it.
- **Giving it back is a full baseline under the same id,** sent whether or not the removal was acked. An ack of a snapshot from before it was given back counts for nothing, so a late one cannot make the host think the client holds the item.
- **A hidden recipient holds no delivery gate open,** as an excluded one does not.
- **The host's own player gets the same answer** without the wire: the registry withholds the item from the local view (`entity_model.md`, Per-Entity Transform Interpolation).
- **The client learns only that the item is gone.** It never learns who took it.

## Role model

Role is selected at startup from CLI flags, or at runtime from the frontend; default is **single-player with net fully inert** — no endpoint is constructed, serialize/apply never run. A client that leaves and a host that ends become single-player (§Slot lifecycle, *Leaving and ending a session*), and can host or join again in the same process.

**Runtime entry.** A single-player machine at its frontend hosts or joins without a relaunch, through the scripting verbs `hostSession()` and `joinSession()` (`scripting.md` §10.4). The frontend means the frontend menu is up and no level a session plays is installed, queued or loading; a backdrop counts. Boot flags and runtime entry share one construction path for the endpoint, seat ledger and role-bound state (`crates/postretro/src/session/net_entry.rs`), so they cannot drift. Each hosting is a new hosted run: a fresh session id and seat counter, with seat 0 keeping its carried state; a failed mint leaves the ledger untouched. A join cancels a backdrop load in flight, and first saves the world and character through the clean-exit save's entry point (`session/progress_save.rs`); a later leave restores the world as it was at that save. A press off the frontend, in another role, or while another press waits is refused with a warning and changes nothing. A press made while a left level's unload or an ended host's close is pending waits for both, having captured its address and password; a later level load or navigation cancels it. An in-app host waits at its frontend with a live endpoint and its clients held, listed in `session.players` for a lobby, until `continueRun` or `newRun` takes everyone into a level: the one exception to the frontend sitting outside every session. Every way a session or attempt ends publishes `session.endCause`, and a joining client publishes its phase in `session.connection` and why it waits in `session.waitReason` (`scripting.md` §5). An admitted join remembers its address in player options (`player_options.md` §2).

| Flag | Role |
|------|------|
| *(none)* | Single-player. Net inert. |
| `--host [port]` | Listen server. Bare `--host` uses the default port. |
| `--connect <ip[:port]>` | Client connecting to an explicit IPv4 address; the port defaults to the host default. Menu joins parse addresses the same way (`parse_join_address`). |
| `--password <text>` | The session password: `--host` challenges for it, `--connect` answers with it. Never logged. A password no boot endpoint consumed seeds the in-app slots: with no role flag, `session.hostPassword` and `session.joinPassword`; after a failed `--host`, the host one; with `--connect`, the join one (`scripting.md` §10.4). |

**No endpoint, no gate.** Single-player constructs no endpoint, so no compatibility value is computed, no gate runs, and a level change announces nothing. Nothing branches on player count — the absent endpoint *is* the branch, which is why the compatibility digests are computed inside that check rather than unconditionally and discarded.

`--host` and `--connect` are mutually exclusive. With a mod's `saves` block, they follow the in-app rule once saves load: with no character selected a boot host ends and a boot client leaves, and a boot client whose claim is not the selected character's reconnects with it (`scripting.md` §5). **Direct connect only** — no discovery, no matchmaking, no relay. A host binds `0.0.0.0`, so it publishes the address to dial in `session.hostAddress`, with `session.hosting` set (`ui.md` §3): the interface its OS would route outbound traffic through, found by connecting an unsent UDP probe to a documentation address, which a same-machine client can dial too; with no routable interface it names loopback. Under a full-tunnel VPN that interface is the tunnel, which LAN peers cannot reach. `--host` refuses port 0: players must be told the port in advance. Network setup can fail (socket bind, transport init, hosted session-id entropy); a failure is logged and **degrades to single-player** rather than blocking boot — a netcode setup error never stops the engine from running. The local seat ledger remains available for single-player carry, but its fallback session id is never published. Clients receive host-authoritative replication, predict their own pawn locally, and reconcile against host acks.

**IPv4 only:** the host binds IPv4, and `--connect` refuses an IPv6 address at parse time with a clear message. Joining loses nothing by this — players on IPv6 networks almost always keep an outbound IPv4 path (dual-stack, or NAT64/464XLAT, DS-Lite, MAP-E translation). The reachability limit that matters is inbound IPv4 to a host behind carrier-grade NAT, DS-Lite, or MAP-E; IPv6 alone does not fix it, since home routers block unsolicited inbound IPv6 by default and the joiner needs IPv6 too, so a relay outranks dual-stack when host reachability becomes the complaint. MAP-E hosts can only forward ports in their assigned block, which `--host <port>` covers.

**Client connect lifecycle.** The client endpoint is built on the boot's logo frame, but the main thread then runs full renderer init and mod init before the next poll, so the connect clock starts at the **first poll**, not at construction; that first poll's `dt` is not counted. netcode times an unanswered attempt out after 15 s; a client that has **never connected** retries with a fresh socket, token, and client id, for a bounded number of attempts, which covers a host started after its client. A denial or an expired token ends the connect without a retry, and a connection that was established is never silently rejoined. Windows reports a send to an unbound port as a `ConnectionReset` on the next receive; the client skips those, as renet_netcode's server transport does, and lets the timeout decide. The transport reports why a connection is over: the client left, an established connection was lost, or no attempt connected. It logs a lost host or a failed connect once as an error, naming the host address (renetcode also logs each attempt's timeout); a host close that carried its cause, and the client's own leave, log no error. Every ending lands the client at a single-player frontend (*Leaving and ending a session*).

## Testing the conditioned link

Three paths exercise the netcode under loss and latency:

**In-memory harness (deterministic, unit-test path).** A dev-only packet conditioner (gated on `dev-tools`, always built under `test`) sits between an already-connected server/client pair, conditioning the *connection-level packet buffers* — bypassing the UDP transport entirely. It applies one-way delay, bounded jitter, and loss on a **virtual clock the caller advances** (it never reads wall-clock time), driven by a seeded PRNG. Same seed ⇒ same drops and arrival times, every run, every platform. This is deliberately not turmoil: turmoil conditions tokio sockets, and this path has no socket and no async runtime. It is the deterministic, reproducible unit-test path. A test can script drops on top of the seeded model — the Nth datagram on one channel, or every datagram in a virtual-time window — and the other datagrams keep their seeded fates. The predict/reconcile harness family runs on a relay link: a production server/client endpoint pair on the shipped channel configuration, one conditioner per direction, each flushed at its peer's poll on a virtual 60 Hz clock. Input, acks and time sync ride their production channels, so the link has the shipped reliable-ordered semantics and resends, never raw unordered input or instantly applied acks.

**Dev lag proxy (manual, real-socket path; any OS).** Every `dev-tools` `--host` / `--connect` endpoint relays its datagrams through an in-process UDP proxy from the first packet. The proxy sits between the netcode transport and the real socket and forwards unimpaired until configured, so no session needs setup to be conditioned later. It runs on its own threads, off the frame: a datagram leaves the moment it is due, so Off adds no measurable latency and a delay holds to about a millisecond at any frame rate (measured on Linux). The last stretch before each release is a high-resolution sleep rather than a channel wait, so Windows' ~15.6 ms wait granularity does not round delays up. It applies the harness link model — one-way delay, uniform jitter `[0, jitter]`, loss — on the wall clock, to **each direction** through it: one conditioned endpoint adds about twice the delay to RTT, and the symmetric split keeps time sync's one-way estimate unbiased. Either endpoint can condition. One setting per process; a host applies it uniformly to every client link and still sees each client at a distinct address. A change applies to datagrams received afterwards; those in flight keep their arrival times, so lowering the delay lets new datagrams overtake held ones. renetcode's replay window discards a datagram overtaken by 256 newer ones, which only very high send rates reach. IPv4 only, as `--connect` is. Builds without `dev-tools` construct no proxy: the transport owns the real socket, unchanged.

Above the transport the proxy is invisible: a client's logs still name the real host, and a host still publishes its public port in `session.hostAddress`. Below it, a host's renet `RUST_LOG` lines name the proxy's loopback relay addresses, one per client, where client addresses would be.

| Control | Contract |
|---------|----------|
| `POSTRETRO_NET_LAG=delay_ms[,jitter_ms[,loss_percent]]` | Launch seed, applied before the first poll, so the handshake runs conditioned. Delay and jitter are whole milliseconds, at most 5000 each (past ~7.5 s one-way, netcode's 15 s timeout drops the link anyway); loss is a percent in `[0, 100]`, fractions allowed, and 100 never connects. Out of range is malformed. Omitted trailing fields are zero (`75` is delay only). Unset or empty: off. Malformed: one warning, runs unimpaired, never blocks boot. A non-off seed logs one info line. Read only when an endpoint exists. |
| Diagnostics panel → **Network** tab | Live edit, mid-session: delay `0..=500` ms, jitter `0..=250` ms, loss `0..=50` %, a harness-standard preset (45 / 60 / 5 %), and Off. Shows the role and, on a client, measured RTT. Also holds the **Entity capsule markers** checkbox: cyan always-on-top capsules at replicated entities with no mesh yet, off by default. A seed beyond a slider's range holds until that slider is dragged. No endpoint: no controls. The panel draws in the world frame only, so menus and the join handshake take the env var. |

**`tc netem` (optional, Linux kernel path).** Shapes the kernel loopback device rather than one process — reach for it only when the kernel path itself is under test. It shapes all loopback traffic until torn down, and its jitter is `±` around the delay rather than the proxy's additive `[0, jitter]`:

```sh
sudo tc qdisc add dev lo root netem delay 75ms 30ms loss 5%   # ~ harness profile, both directions
sudo tc qdisc del dev lo root netem                           # ALWAYS tear down
```

### Manual loopback recipe — movement prediction (host + client over `lo`)

The relay steady run (`postretro-netcode::predict_reconcile_relay_harness`) is the automated own-pawn gate; this is its manual real-socket complement, for eyeballing the *feel* of prediction/reconciliation that automated tests cannot judge. Use a map with a descriptor-backed player pawn — `content/dev/maps/campaign-test.prl` (a `player_spawn` placement resolves to the `"player"` descriptor) — so the host materializes a real movement pawn on accept.

Run two processes locally over `lo`:

```sh
# Terminal 1 — listen host on the campaign-test map. `dev-tools` builds in the
# lag proxy and the Network tab; without it POSTRETRO_NET_LAG is ignored.
RUST_LOG=info cargo run -p xtask -- run --features dev-tools -- content/dev/maps/campaign-test.prl --host

# Terminal 2 — client connecting back to the host's default port over loopback,
# conditioned to the harness profile.
POSTRETRO_NET_LAG=45,60,5 RUST_LOG=info cargo run -p xtask -- run --features dev-tools -- content/dev/maps/campaign-test.prl --connect 127.0.0.1:<port>
```

Condition the **client only**: its proxy applies the harness profile (45..105 ms one-way, 5% loss) to both directions, matching `LinkConfig { delay: 45, jitter: 60, loss_probability: 0.05, .. }`. Conditioning the host as well doubles the impairment. Pressing **Standard** on the client's Network tab once in the world is equivalent, minus the conditioned handshake.

Verify, on the **client**:

1. **One `local_player` baseline.** The log shows the client arming prediction exactly once for its own pawn (`[Net] client <id> accepted` on the host; the client marks one pawn local). No record for any other pawn carries `local_player`.
2. **One camera-followed pawn.** The camera follows a single pawn — the marked local pawn — and never a remote one.
3. **No second local-player marker after join/disconnect.** Disconnect and rejoin the client; the host issues a fresh `NetworkId` and the client arms exactly one local pawn again. There is never a moment with two `local_player`-marked pawns.
4. **Immediate local input.** Under the shaped link, the camera-followed pawn responds to WASD/dash on the *same* fixed tick the input is sampled — it does not wait a full RTT. This is prediction working: the local pawn moves locally before the host's authoritative snapshot returns.
5. **Remote interpolation still active.** A *second* client (or the host's own pawn, viewed from the first client) moves smoothly through the interpolation buffer, not prediction — a remote pawn lags behind by the interpolation delay and is never predicted.
6. **No duplicate local pawn.** Exactly one descriptor-backed pawn exists per client. There is no provisional client-spawned pawn alongside the host-authoritative one; the local pawn is the host's pawn, mapped by `NetworkId` and reconciled in place.

Press **Off** on the Network tab to compare against the unimpaired link mid-session; the connection survives the step change. Nothing outlives the process.

## Time sync

A client clock-sync exchange (`postretro-net` `timesync` module) keeps the client's estimate of the server tick. The client periodically sends a probe on the reliable Input channel; the server echoes its current tick. The client measures round-trip against **its own** monotonic clock — the server's echoed time is telemetry, never compared cross-clock, because the two origins are unrelated. A pure estimator smooths a server-tick offset, RTT, and a link-jitter estimate behind an injected clock, so tests drive it on the harness's virtual clock. Because probes ride a reliable-ordered channel, a probe stuck behind a lost packet waits for the next poll's resend in one direction only (one tick at Input's resend, longer across an outage), inflating its RTT and biasing its midpoint; so every echo enters a short window of recent RTTs, but only a sample near the window minimum folds into the estimate. At Input's sub-tick resend the gate mostly filters jitter. It filters an outage's lengthened probes only while some pre-outage sample stays in the 16-sample window (about 3 s at the 200 ms probe period); a longer outage can fold lengthened burst probes. The window rolls, so a sustained latency increase is adopted within one window. A fast ramp degrades this: the estimate holds at the old minimum until the ramp flattens and that minimum rolls out, while the measured-lag law below covers remotes. A sample that sets the window minimum more than one gate tolerance below the smoothed RTT reseeds offset and RTT outright and zeroes jitter, so a stalled first probe does not linger behind the slow smoothing. A reseed's offset shift biases the snapshot lags folded before it; a raised lag lifts the peak at once, while a lowered one leaves the old peak to decay at its half-life, holding remotes later than needed meanwhile (accepted). The interpolation buffer reads the offset to find the server's current tick, then renders remote pawns behind it by the larger of two delays. The time-sync delay is half the smoothed RTT (snapshot transit) plus a jitter-sized buffer. The measured delay is a decaying peak of each newly accepted snapshot's arrival lag — how far the estimated server tick has run past the snapshot's tick — plus one snapshot interval. Snapshots ride an unreliable channel and see no resend stalls, so their lag shows the arrival spread the min-RTT gate filters out, and any offset error cancels because the render target reads the same estimate. Only a snapshot accepted after a level unload folds; the pre-unload one would read the load time as lag. On a LAN the delay reduces to the 50 ms floor. The delay moves in whole ticks, so the render target slews toward its new value at 0.75–1.25× real-time playback rather than freezing remotes on a raise or jumping them on a drop. Playback runs on frame wall-clock time, not the estimate's advance, so a forward estimate jump such as a reseed slews too. A target already at or past the newest snapshot may hold rather than keep slewing while the delay rises, so a lasting latency rise starves remotes about as long as the rise. The target never rewinds, and snaps only on the first frame or across a gap of half a second. Registry-blind and scalar-only, like the rest of the net crate. Only its RTT reaches the host-timeline reading for a client's `levelLoad` `wait` tails, which re-anchors on every snapshot's host level tick and does not use the offset estimate (*Presentation state*, below).

**The estimate times remote presentation only.** Prediction never reads it: the local pawn and movers run on the predicted-tick clock (§Current contract). A reseed or offset step therefore moves remote presentation but never a predicted mover. Ghost links read it for ramps and remote-pawn members; their mover members read the predicted tick.

**Remote entities live on the render tick.** The render target times when remote entities appear and leave, not only how they move:

- **Emergence.** An interpolated remote entity first mapped after its participation epoch's opening window materializes and stays mapped, so records and tombstones apply, but draws nothing until the render tick reaches its first sample's tick. It emerges at its pose sampled at the render tick from what the client received, never a back-filled spawn pose; a remote player's projectile draws that pose plus its emergence offset (below). An entity mapped after the window never emerges into a starvation hold: while its pose at the render tick would hold on its newest sample and a fresher sample may still come, it stays hidden. If a newer snapshot omitted it as unchanged, it is not moving, so it emerges held. Hiding uses the registry's drawn flag (`entity_model.md` §5).
- **Emergence offset.** On both seats, a remote player's projectile first draws at its shooter's launch point: the drawn eye plus one engine-wide held-gun offset in the drawn aim frame. Aim yaw comes from the presented rotation, never the lower-body heading. The launch point is resolved once, on the shot's first drawn frame; the offset then shrinks with the flight's travel and never grows back. A shot draws at its flight's own pose when it has no drawn remote-player shooter, when its launch point is not behind the flight or lies implausibly far from it, when the shooter teleported between the fire and the pose drawn this frame, or when it emerges held, with no second sample to give its flight a direction. Since a seeded launch point lies behind the flight, the offset never carries the body ahead of it. Enemy and trap shots always draw at their flight's own pose, and so does a shot drawn from its mapping frame inside the opening window. A known contact collapses the offset so the body reaches it with none: on a client, the contact a matched impact cue names; on the host, a direct shot's HIT contact. The flight's path end collapses it too on the host, and a marched shot's offset ends when it stops drawing. A client knows no range, and a tombstone alone names no contact, so a shot that ends without a matched cue before its offset converges keeps whatever offset remains when its flight stops, until it retires. The offset is presentation only (`entity_model.md` §5): retirement at the contact, hit tests and the host's serialized pose read the flight's own pose, and the authoritative origin stays the shooter's fire origin (§Weapon placement is content). Each frame the offset updates after every remote avatar's drawn pose and aim are written, and before ghost links and every draw collector.
- **Opening window.** The window lasts until the render tick reaches the tick of the epoch's first accepted snapshot, and covers frames before the render clock names a tick. An entity mapped inside it draws its held baseline pose at once: first join, relevel and re-promotion alike. Time sync survives a level change, so a window keyed to a level's first frame would pop its placements in after the swap.
- **Scope.** Emergence covers every mid-session spawn: projectiles, enemies, remote pawns. The local pawn, movers and bound presentation entities sit outside it and draw on their mapping frame. Departure at the render tick covers remote projectiles (§Snapshot envelope) and host enemies; pickups and departing pawns still leave on receipt, about one interpolation delay early.
- **Enemy animation.** A host enemy's animation states queue with their server tick and apply when the render tick reaches that tick, as remote avatars' do (§Host-side remote-pawn presentation), each with the rate scale it came with, so an attack clip, its fire cue and its projectile share one timeline, and a pain or death clip starts with the pose it describes. An NPC's carried-equipment change queues the same way, so a hand swap draws with the clip that swaps it. An enemy's first state starts its clip on its emergence frame, or on its mapping frame inside the opening window.
- **Enemy removal.** A host enemy's tombstone is acked on receipt. The enemy stays drawn, presentation only, until the render tick reaches the tombstone's tick, so its death clip plays and a removal effect lands when it visibly dies. Authors decide how and when an enemy dies (`entity_model.md` §7c); the engine only presents the removal when drawn.
- **Before the clock.** Until the render clock names a tick, enemy states and equipment changes apply on arrival. A tombstoned enemy leaves on arrival, and a projectile ends when its matched cue or tombstone arrives: at the contact, else at its newest sample.

## Host input command queue — gap policy and bounded playout

The host holds a per-client queue of sanitized inbound `InputCommand`s and resolves
exactly one command per owned pawn per 60 Hz fixed tick, advancing a per-pawn resolved
cursor (`last_processed_client_tick`, stamped into snapshot authority metadata). Two
policies govern resolution:

- **Hold-then-neutral gap policy, frontier-gated.** When the exact next tick is missing, the
  host holds the last resolved command for up to `INPUT_HOLD_TICKS` (rides out a brief gap
  of dropped or late packets), then synthesizes neutral input (a disconnected-but-not-yet-closed client
  cannot coast on stale intent). Whether a held command **advances the resolved cursor**
  depends on whether newer data is buffered behind the hole. A held command freezes the
  cursor (no advance) **only while the buffer is EMPTY** (`pending.is_empty()` — the awaited
  tick is at the buffer *frontier*): nothing newer has arrived, so this is a genuine
  near-term late arrival (the clean-link sub-tick phase offset) worth waiting for, and the
  real command arriving within the hold grace resolves `Real` rather than being drop-staled.
  If **any** command is buffered past the hole (`!pending.is_empty()`), the stream already
  continued — the missing tick was lost or reordered — so the host **advances** instead (the
  "deep-buffer yield"): it repeats the last intent (`Held`) and moves the cursor +1, so the
  cursor tracks the backlog rather than stalling the ack behind a lost tick (which would
  drive the client's reconcile lead unbounded, and on a deep buffer overflow into the
  catch-up trim). The deep-yield **counts toward the grace**, so a *sustained* non-empty gap
  (a lone far-future command, a multi-tick hole) gives up after `INPUT_HOLD_TICKS` and
  neutral-walks rather than `Held`-walking unbounded toward a distant command; an isolated
  loss is followed by a `Real` that resets the count, so isolated losses never accumulate.
  The give-up after the grace and the post-give-up neutral-walk (the coast toward a stream
  that resumed at a far-future tick) advance the cursor with synthesized neutral input.
  Neutralization clears movement, use, and fire but retains the latest finite aim pitch and
  facing yaw for remote-avatar presentation. Held `assist` is a level a `Held` command keeps
  and neutralization clears. Only a `Real` command advances assist
  progress, so a held tick keeps it and a re-resolved tick counts once. A neutral after the
  grace resets progress as a release does but does not end a completed hold; only a real
  release does. A client that has never sent a command resolves
  to nothing — its pawn holds its authoritative pose, yet is present for triggers and
  touch from spawn: the host's per-tick player set is every owned remote pawn plus the host's own, not
  the pawns with a command this tick. Clean loopback reaches the empty
  frontier at its buffer-empty edge and freezes exactly as before; a lost tick with newer
  data buffered yields. (The frontier test is exact: at the gap decision, the prior advance's
  stale-drop and intake's stale-check guarantee `pending` holds only commands newer than the
  awaited tick, so `pending.is_empty()` is precisely "nothing buffered ahead of the hole".)

- **Bounded playout buffer: standing floor + depth-keyed catch-up.** The two 60 Hz
  clocks free-run ~1 tick out of phase, so on a clean link the awaited command is usually
  not-yet-arrived when its tick resolves. A **one-shot buildup latch** establishes a
  standing playout floor proactively: armed at stream begin and after any give-up that
  empties the pending queue, it withholds the first `Real` — holding without consuming or
  advancing — until pending depth first reaches `INPUT_BUFFER_TARGET` (~2 ticks ≈ 33 ms),
  then disarms. After the first consume drops one command, the resolved cursor trails the
  newest received tick by ~`INPUT_BUFFER_TARGET − 1` ticks (≈ 1 tick / 16 ms in steady
  state — the signed `cursor_lead` diagnostic reads a small **negative** value, not the
  pre-fix 0). This margin absorbs the sub-tick phase offset that otherwise drop-staled the
  majority of a client's input. The latch is depth-keyed on pending count alone — a client
  that went silent then resumed at a far-future tick holds a single command far ahead
  (depth 1), which keeps the latch armed rather than reading as "buffer full", so the
  resume path stays intact. The standing invariant `INPUT_BUFFER_TARGET < INPUT_HOLD_TICKS`
  guarantees a normal buildup completes before the hold grace can give up on it (and a
  client that sends one command then goes silent still neutralizes — the latch cannot pin
  the pawn armed forever).

  A separate **catch-up** path handles deep backlogs, which would become *permanent*
  latency because drain-rate equals produce-rate. Two backlogs arise: a client streams
  input on connect before the host can drain its pawn (the accept/spawn handshake window),
  and a mid-session host frame hitch stalls the drain while commands keep arriving. When
  the pending queue's depth exceeds `INPUT_BUFFER_MAX` (~8 ticks ≈ 133 ms), or the depth
  left after the tick's consume exceeds the client's adaptive target plus a 4-tick margin
  (*Lead control*, below), the host fast-forwards: it keeps only the serially-newest
  `INPUT_BUFFER_TARGET` commands and reseats the cursor one serial tick behind the
  serially-oldest survivor, correct across the `u32` wrap. The trigger is **pending-queue depth (count of buffered commands), not
  tick-distance to the newest command** — the same depth-keying the buildup latch uses, and
  for the same reason. `INPUT_BUFFER_MAX > INPUT_BUFFER_TARGET` gives hysteresis so catch-up
  does not thrash.

  **Freeze and trim reconcile on depth.** The gap-policy freeze and the catch-up trim are
  ordered so they never fight: the freeze fires only when `pending.is_empty()` (the frontier),
  the trim only when `pending > INPUT_BUFFER_MAX`. A freeze therefore cannot grow the buffer
  into the trim a fortiori — it fires at depth 0, and in the gap-resolution phase every
  *non-empty* missing tick advances (the deep-buffer yield) rather than freezing, so a lossy
  backlog drains toward the frontier instead of piling into the trim; only genuine backlogs
  (handshake window, host hitch) reach it. The buildup-withhold above is a separate armed
  phase: it holds without advancing even though `pending` is non-empty, until depth first
  reaches `INPUT_BUFFER_TARGET`. This is what closes the divergence a count-blind freeze
  introduced: keying the freeze on a *count* (`pending.len() <= INPUT_BUFFER_TARGET`) still
  froze a lost tick whenever `pending` dipped to that count under jitter, stalling the ack
  and driving the reconcile error up; the **frontier** gate distinguishes a genuine late
  arrival (buffer empty → wait) from a lost tick with the stream continued (buffer non-empty
  → advance), so the ack never stalls behind buffered data.
  `INPUT_BUFFER_TARGET < INPUT_BUFFER_MAX` still bounds the buildup latch's
  standing depth well below the trim.

**Lead control.** A connected client scales the wall time that
feeds its fixed-tick accumulator, inside a bounded band, to hold its input depth on the
host at the host's target. Tick `dt` and frame time never scale, so presentation, transport
and remote playback keep wall time; only the number of ticks a frame runs changes.
Fixed-tick feel (movement, fire cadence) runs up to the band faster or slower in wall time.
Host admission counts ticks, so the host never refuses a command, shot or switch for
cadence at either edge of the band. Single player and the host seat run at scale 1, exactly
as without lead control. Without it, the buffer shrinks only by losing input (a trim) and
grows only by a held tick, and each trim or held tick re-times every predicted mover (§Current contract,
Predicted-tick clock).

- **The host reports; the client controls.** Each snapshot carries its recipient's depth
  and target, both counted after the tick's consume. Depth is the mean over the host ticks
  since that recipient's previous record, so uneven client and host frame rates do not
  alias it. A snapshot without the record (no owned pawn, or no resolved stream) holds the
  scale at 1. The scale returns to 1 at every participation exit, and no record or
  controller state from before the exit moves it.
- **Adaptive target.** The host sees arrival timing, so it owns the target. The target
  follows the client's measured input-arrival jitter, between a floor equal to the
  standing depth above and a fixed ceiling. Jitter is each arrival's lateness (host
  tick at intake minus the command's tick) above the lowest lateness of the second
  before it, taken at the 99th percentile over about 8.5 s of arrivals. Lateness
  also drifts with the client's time scale, so a spread over the whole window would
  count the controller's own depth moves as jitter and feed them back into the target;
  against a one-second baseline that drift adds at most a second's worth.
- **Backstops.** Gap policy and the catch-up trim stay armed for connect, hitches and
  outages, which stall host and client alike. The trim never fires at a depth the
  controller holds, judged per tick rather than on the mean: a held mean plus one client
  frame of commands. Nor does it fire at a depth no deeper than a target that has since
  fallen. Its trigger never falls below the fixed `INPUT_BUFFER_MAX` depth, and floor and
  trigger count the same after-consume depth. Jitter the target does not cover can trim
  too: an arrival burst past the target plus its 4-tick margin trips the trigger. Every
  trim restarts the target at the floor with its jitter window, since a stall's backlog
  is not jitter; the target climbs back as arrivals refill the window. The buildup latch
  keeps its fixed disarm depth, preserving `INPUT_BUFFER_TARGET < INPUT_HOLD_TICKS`.

**Teleport yaw stamp.** Each input command carries the accumulated teleport yaw its client held when it sampled the command's facing; every tick of a multi-tick frame samples facing and stamps together. Host resolution, a retained activation start's aim, and client prediction and replay apply one rule, `facing_in_teleport_frame`: facing, and the movement intent relative to it, rotate by the pawn's current accumulated yaw minus the stamp. A held or neutral command the host synthesizes keeps its source command's stamp with its facing. A command sampled before the client's first record for its pawn carries zero, since its facing was never turned. A pawn without a movement component holds no teleport frame, so its commands and starts keep the facing they declared. The participation epoch drops stamped input from an earlier level or session before it reaches the queue.

Reload uses a reliable edge lane beside command playout. Host intake observes reload
rising edges before stale-drop and backlog trimming, then delivers each due edge once on
an authoritative resolution. Duplicate or stale retransmits cannot create another edge.
If the previously emitted reload level is still high, recovery emits a low tick before
the preserved press so weapon-side level dedup sees a genuine rising edge. Use and drop
presses ride the same kind of lane: rising edges observed at intake, each delivered once
on an advancing resolution, so a trim cannot lose a door press or a weapon drop.
Activation starts and their release/cancel edges have their own lane (§Combat authority).
Every queued command is one step the client predicted: a client tick is allocated only by
a predicted fixed tick, and edges, cancels included, ride those commands rather than
minting ticks of their own, so host and client count the same ticks.
Weapon switches have a lane too: up to 64 per client, retained on arrival from Input,
released on any resolution including a non-advancing hold, and applied after command
resolution and before the tick's simulation. Every lane delivers in the client's tick
order (§Combat authority).
Movement, look, and held fire keep the ordinary gap and catch-up behavior; a trimmed jump
is still lost.

A catch-up jump advances `last_processed_client_tick` by more than one tick. This is
safe for client reconciliation: the client prunes predicted history monotonically up to
the acked tick, so a forward jump simply discards a larger span of settled predictions
at once.

Before a command has resolved, intake anchors the stream at its first accepted tick.
Later input must remain less than `2^31` ticks forward of that anchor; input at or beyond
that distance is rejected before queue or reload-edge observation. This establishes the
serial-number half-range invariant before ordering reads the unresolved queue. Once a
resolved cursor exists, ordinary stale admission applies. The guard is not an arbitrary
smaller future-tick cap: normal `u32` tick wrapping remains valid.

All tick ordering is wrap-aware under the serial-number half-range invariant.
Stale-drop, duplicate-collapse, and first-resolution tick selection use
`client_tick_le`; catch-up finds its serial-newest anchor with that predicate, then
ranks commands by wrap-aware serial distance to select survivors and reseat the cursor.
This remains correct across the u32 `client_tick` wrap.

## Host-side remote-pawn presentation

The host presents each connected-client pawn through the **same** delay-buffered playout
the client uses for remotes, closing the presentation asymmetry where the host saw a
client's motion less smoothly than the client saw the host's. Each fixed tick the host
records the client pawn's authoritative `Transform` into a `RemoteInterpolationBuffer`
keyed by `NetworkId` (the client's key); each render frame it samples a **delayed
fractional** target — `newest_recorded_tick − INPUT_BUFFER_TARGET + alpha`, where `alpha`
is the render sub-tick accumulator — and writes the position-lerp/rotation-slerp result
through `EntityRegistry::set_presentation_transform`. The clock is the host's own
authoritative tick (the host *is* the clock — no `ClientTimeSync` estimate), and the
fractional target is load-bearing: sampling at an integer tick would step the pose once
per 60 Hz tick and reproduce the choppiness at the host's much higher render rate.

Authority is untouched. The host *simulates* the client's pawn, so `run_host_movement_tick`
and snapshot serialization must read the authoritative pose, never the delayed one. The
buffer holds the authoritative history; the registry `Transform` carries the delayed pose
only during the render-collect window. Per frame: **record** after each tick's movement,
**restore** the authoritative pose from the buffer before the tick loop (and thus before
serialization), and **present** the delayed pose after serialization. Whatever reads a
client's pawn between frames restores first: a seam crossing's harvest does, or a client
who has just stepped into the seam would be read short of it. The path runs only
on `NetEndpoint::Host` and only for pawns in `MovementOwners` — the host's own pawn is not
an owner, so it keeps its live single-tick presentation. Engine glue lives in
`postretro-netcode::host_presentation`; the buffer is owned by the `Host` endpoint.

**Teleport cuts.** Every observer of a remote pawn, the host seat included, cuts when the
pawn's teleport generation changes between samples. It never interpolates, extrapolates, or
derives displayed speed or heading across the change; a starved buffer holds the arrival.
Each accepted sample whose generation changed yields one observed teleport at that sample's
authoritative arrival point, independent of how far behind the delayed render runs: the
client reports it as the sample is accepted, the host seat drains it after each tick's pose
record. A pawn's first sample, a stale record and a forgotten pawn report nothing. The app
plays the last teleporter's `arrival_sound` at that point (`audio.md` §4); no cue message
carries it. Respawn bumps the same generation with no teleporter, so it cuts silently. A
discontinuity (teleporter arrival, respawn) is a cut, never a blend, on whatever timeline
the viewer renders; the host's delayed presenter holds the pre-cut pose until its timeline
reaches the arrival.

**Riders on movers (`plans/done/E17--mover-relative-rider-presentation`).** Both seats draw remote pawns at
the delay and movers at present time, so a rider is placed relative to its mover. When
both samples around the delayed time stand on one mover, each sample is moved into that
mover's frame at its own tick, using that tick's authoritative mover pose; a client takes
the newest authoritative mover sample at or before it. The blend runs in the mover's
frame, and the result is placed through the mover's presented pose (`entity_model.md` §5).
With `carry_yaw`, yaw rides relative to the mover, and the legs keep their heading
relative to the body. A held or extrapolated pose attaches when its sample names a loaded
mover with a pose for its tick, so a starved rider holds its deck point. An interval that
lands, leaves or changes movers, or lacks a pose, takes its world-space pose, and the drawn
rider eases onto any new placement from where it was drawn the frame before; a teleport
still cuts clean. The ground reference already on the wire keys the rebase, so it adds no
wire field.

**Lower-body direction is derived per peer.** No heading or forward/backward classification crosses the wire; each peer folds travel against aim from the velocity it presents (`entity_model.md` §7b). The host's fixed tick owns its pawns' classification and the state it replicates. A connected client classifies each remote avatar from interpolated intrinsic velocity and the presented aim, selecting the matching state locally. Crouch and slide states key off posture, and jump states off footing — grounded flag, `air_ticks`, `jump_spent` and vertical velocity — which the client reads from the replicated movement state it otherwise discards for a remote avatar. Both ride the interpolation sample beside intrinsic velocity and step with it (the live capsule half-height rides there too, but blends with the transform so the body stays on its floor, `entity_model.md` §7b) — the earlier sample's until the presented tick reaches the later — so they line up with the presented pose, and a takeoff or apex lands on the tick the host saw it. The jump phase memory advances from that presented footing even while a correction is held, and a one-shot's clip length is timed on the client's animation clock from its own presented takeoff or landing. The client precomputes the one-shots' clip lengths at materialization, as it does derived travel speeds. The phase remembers the last airborne tick count it saw, so a presentation that steps past a bunny hop's one grounded tick still lands and takes off again; an avatar's first presented pose, and the older pose a held newest one hands over to, set the phase from footing alone without starting a one-shot, so the footing running backward reads as no landing. Snapshot state does not apply on receipt. Each remote avatar queues the host's states with their server ticks, a resend of a pending state collapsing into it and the queue bounded, and applies the newest one the presented render tick has reached, so on every tier a host state lands with the pose it describes rather than leading it. Before time sync names a render tick, the held presentation applies whatever has arrived. The host resends its state with every delta while the pawn moves, so an applied correction is held until the client's own derivation agrees with it or the host names another state — released at its crossfade's end, a disagreeing prediction would revert and the next resend would correct again. A correction naming `jump_up` or `jump_down` applies only while the client's own phase still plays that one-shot, never re-entering one the client has left: the host stamps a one-shot with its frame's animation clock, which every tick of a multi-tick frame shares, so after a host hitch its one-shot outlasts the client's and its resends arrive late. The held state seeds the classification instead of overriding it: a correction naming a backward state, or a forward state with a usable backward counterpart, folds the legs with its clip inside the 75–105° band, while travel outside the band still decides, keeping the twist bounded. A joiner seeds the memory from the materialized avatar's initial state. A connected client's own pawn takes its state from the host a round trip late; its pose pass keeps the memory, and only a freshly entered state seeds it, so a lagging state cannot undo a band crossing. The host seat classifies the delayed sample against the tick's memory without writing it back. Clip and legs on the host seat can disagree for the presentation delay after any forward/backward reversal, since the tick switches the clip from live velocity while the drawn sample still moves the old way; that is the same live-versus-delayed split the avatar's state already has.

**Host-seat presentation follows the delayed sample.** The fixed tick's pose pass reads the
live, already-teleported pawn, so after presenting, the host rewrites each client avatar's
aim, body heading and pitch from the same delayed sample as its pose, hangs the mesh from that
sample's capsule half-height, and re-probes its feet from the presented transform. The restore
before the next tick returns the live pose and the live capsule offset together
(`entity_model.md` §7b). Avatars therefore keep their source facing and footing until
the presentation reaches the arrival side of the cut. Every rider's feet, on every seat,
probe each frame against the mover's presented pose, the pose the rider is placed on; the
per-tick probe skips them. Feet off a mover keep the per-tick probe.

On the host seat, a client's projectile flies from the live pawn's fire origin, so it
leads the delayed avatar. It first draws at that avatar's launch point and converges
onto its flight (§Time sync, Emergence offset); only the converged flight keeps the
lead.

**A pawn's mounted weapon changes on its presented tick.** On the host seat and on clients, a remote pawn keeps the outgoing weapon until the tick presented for that pawn reaches the change, as NPC equipment does. Changing on receipt would run ahead of the drawn body.

## Weapon placement is content, not client-local

First-person viewmodel placement — where a weapon sits in view — is authored
weapon-archetype content (a per-weapon placement descriptor plus a mod-global default),
resolved by the host into each occupied wieldable row of the existing opaque tuning
payload. This follows the entity-descriptor contract: small host-resolvable values are
replicated, not hashed. The transport wire vocabulary and mod compatibility digest stay
unchanged. Initial participation sends the effective placement; a live per-weapon or
mod-default edit changes the payload and sends a replacement. A connected client reads
only that host value and has no local placement fallback. The host can therefore
reproduce the shooter's authoritative fire origin from the same placement (see below).
Placement is the base position and never reads client-local view-feel state;
render-rate view-feel sway/bob is a separate overlay composed on top (owned by
movement), excluded from authority.

The third-person avatar weapon mount does not read placement. Observers see the weapon
posed by the sockets the wielder's `mesh.mounts` entry names; the FP viewmodel is
a screen-space presentation. The two vantages legitimately diverge — the shooter's
authored FP placement versus observers' socket pose — and the TP mount carries no
placement offset. Art owns its fit in the rig's bake. Each peer resolves the mount from
the replicated active weapon and the pawn's class against its own descriptors, so no
mount data crosses the wire; peers with differing descriptors present differently. A
connected client's own body mounts the same way, never from its predicted inventory, so
the weapon on its shadow-only body follows a switch once the host confirms it. Gameplay
never reads a pawn's mount: its fire origin and hit tests ignore it. Each peer composes an
NPC's mounts from its own descriptors as it composes a pawn's, from the table
`mesh.mounts` (`entity_model.md` §2, Weapon mounts) over the NPC's replicated carried
equipment; no mount data crosses the wire. On the host
only, an NPC's fire origin and near-path gate read its mount. No client reproduces an NPC
shot, so peers need not agree on the pose for gameplay. Hit tests still ignore mounts. A
client draws the host's fire origin against its own pose of the gun, so a shot leaves
the drawn barrel only as closely as the client's clip phase tracks the host's.

**Fire origin composes on placement.** When a projectile weapon supplies a
model-local `muzzleOffset`, its authoritative origin is the weapon's muzzle
composed through the authored placement — eye ∘ placement ∘ muzzle_local,
steady placement, no view-feel. The muzzle point is per-weapon content like a
hit zone, replicated beside placement in the tuning payload; a connected client
predicts from that host value, never from the client-local viewmodel mesh (the
host holds no remote viewmodel). Within each peer's path, the spawned projectile
origin equals its validated fire origin. If the projectile's exact radius contacts
the world along the eye-to-muzzle sweep, or the eye ray contacts world at or before
the muzzle's forward plane, that peer uses the eye origin so the projectile cannot
spawn through nearby geometry. The eye-ray query reaches through the muzzle plane
even when projectile range is shorter. Otherwise its direction converges on the
crosshair target. Both queries see movers at the peer's tick poses: the host tick's
on the host, the client's movement-predicted poses on a client, never a presented
pose. An omitted offset preserves the historical camera-eye origin. Observers draw a
player's shot from a launch point on the drawn avatar, not the third-person gun
(§Time sync, Emergence offset); `muzzleOffset` is viewmodel-local and never places
a third-person muzzle.

## Combat authority: FIRE vs HIT

Client-authoritative combat splits weapon fire into two independently-owned halves, both
riding the prediction/reconciliation contract above — no server rewind, no
lag-compensation history window (see *Non-goals*).

**FIRE is host-authoritative; execution and recovery are client-predicted.** The host
admits activations, resolves charge and shot statistics, debits each shot's resource,
owns timed reload progression and reserve transfer, and mints authorized shots. It
never applies a client's target or damage from this path. Projectile FIRE resolves
the eye ray against live targetable entities and the world, movers at the host tick's
pose included, to reconstruct an obstruction-safe origin and crosshair-converged
direction. Every authorized shot retains its resolved combat and presentation tuning
through later switching or descriptor replacement. Hit declarations cannot select
those statistics.

Each execution, including a hold restart, requires a client-named initiation on an
admitted real input command. The request names its client tick and primary/secondary
lane and binds to the live weapon instance. The host never invents remote restarts
from held input. Committed waits advance once per host simulation tick, independently
of movement cursor holds or jumps, with at most one shot per execution per tick.

**Starts survive playout.** A reliable-ordered Input stream stalls when packets are lost
(about a tick for a single loss at Input's resend, seconds across an outage) or the host
hitches, and the catch-up trim then keeps only the newest commands. A start dropped there
would lose its shot, and a surviving start judged by host spacing alone would be refused
as cooling; either deletes a lagging
client's predicted bolt mid-flight. Intake therefore retains each start before stale-drop
and trim, up to 64 per client, and delivers the oldest once its own command tick has
resolved, no execution is live, and the host half below allows it. A start that arrives
during a live execution waits rather than being refused. A retained start expires two
seconds after it first reaches the front of the lane due, and is reported as an
initiation rejection; a start waiting behind a retained switch has not reached it. A
start dropped at intake, because 64 are already retained or because it replays a settled
start, mints nothing and is not reported; the client's predicted shot stands until its
HIT is denied. Reaching 64 takes seconds of total stall, so the gap is accepted rather
than given its own refusal slot.

**Pawn-state gates judge the stamped tick.** A gate that refuses a start because of the shooter's own state, such as a movement state that blocks fire, reads that state at the start's client tick, never at the tick the host delivers it. A retained start can be delivered after the state changed, and judging it late would refuse a shot the client already predicted. Each resolution records the shooter's gate as its client tick starts, before that command's movement, and stamps every due start at or before that tick that has no verdict yet with the gate recorded for the start's own tick. The first resolution of a tick sets its gate: a re-resolution after a frontier hold ran an extra host-only movement step, which can enter or leave a vault the client never did, so it keeps the first record. The lane remembers the last 120 resolved ticks' gates, so a start that arrives after its own tick resolved, through a deep-buffer yield or a stale redundant copy, still takes its own tick's gate. A blocked start is refused as an initiation rejection. The vault is the one such gate today (`movement.md` §4, Vault); its cancel rules follow *Vault entry cancels* below.

**Cadence is judged in client ticks, capped by host time.** Two halves gate a start.
The client half: its client tick must be at least the weapon's recovery,
`ceil(recovery_ms / tick_ms)`, after the client tick at which the previous execution's
recovery began; failing it refuses the start and mints nothing. The lane checks it
against the slot's record as soon as a start reaches the front, even during a live
execution, which only moves the record later. A start the client half refuses, such as
a tap the client's own prediction refused while cooling, is refused at once and never
holds a later start, press or switch behind it. The host half: each execution is
credited at the client's claimed host time clamped to [host now − 500 ms, host now +
150 ms] (30 and 9 ticks at 60 Hz), and a start waits in its lane until host time since
the previous recovery began, measured at that credit, plus the 150 ms tolerance (9
ticks), covers the recovery. The upper clamp makes an early start carry its lead into
the next rather than earn a fresh tolerance per shot. The lower clamp lets a stall's
backlog up to 500 ms old drain at once; flooring credit at host time would drain a held
trigger's backlog at exactly the rate new starts arrive, so the rest of the hold would
lag by the stall, hitscan HITs would expire, and press lanes would overtake the lagging
starts. A start is refused promptly as an initiation rejection, minting nothing, when
its claimed time lags host now by more than the 500 ms allowance and it was also stamped
more than the allowance before the client's newest received command. The second
condition keeps a lasting rise in latency or clock drift, which shifts a whole credit
chain late, from refusing every later start on that weapon; the bound comes from the
credit clamp either way. A stall over 500 ms therefore refuses its oldest excess shots,
and observers see the surviving delayed shots as a brief burst. Only a start whose slot
holds a record claims a host time, so only it can be refused for lag. A start whose
slot record names another weapon, or none, claims its delivery tick less the smallest
of: how far it trailed the newest command received, the allowance, and the host ticks
since that weapon's last departed recovery ended. Over any W host ticks, executions
admitted per weapon stay at or below ⌊(W + 39) / R⌋ + 1 whatever ticks a client stamps:
a fixed allowance (30 + 9 ticks), never a faster sustained rate. A recovery of zero
ticks is capped at one start per real resolution, since the formula needs R ≥ 1.
Measuring in host ticks alone would refuse on-time starts after a trim; measuring in
client ticks alone would let a client fire as fast as it stamps. A charged action's
recovery runs from its client release tick, moved forward only; other executions ignore
releases for cadence, as the weapon machine does.

Cadence state is **per weapon**: one record per inventory slot and one per quick-melee
weapon, naming the weapon that began it, so the bound holds for each weapon and a switch
away and back keeps that weapon's own record. A quick start's own command names the slot
that picks its quick weapon, since the host's hand may hold another weapon by then. The
client half applies only when the record names the same weapon in the same slot; a
weapon with no record falls back to the host's own cooldown.

After each host tick, a record whose weapon no longer holds its slot in that client's
inventory (drop, hand-over, despawn) is removed, so it can never authorize again. The
ticks its credit still owed are charged to the weapon's own host cooldown, raising it
only: without that, a weapon leaving and returning would restart its credit chain and
earn the tolerance again. A client that disconnects or is demoted takes its records with
it, and their owed ticks are charged the same way on the next host tick.

Each real resolution whose command names another slot freezes that slot's owed recovery
for the tick, as the host player's holstered cooldown freezes, and frozen ticks do not
count toward the host half, so switching away and back cannot clear a recovery early. A
quick weapon's recovery never freezes. A weapon whose retained start is already due is
not frozen by commands stamped after that start, since the client fired it before
switching. The lane learns which weapon holds a slot only from the post-tick reconcile,
so for one resolution after an inventory change made outside the fixed tick it judges a
start against the slot's previous record; this is a known edge. The remote weapon stage
never fires or ticks a weapon that has left the pawn's inventory: a start bound to one
is refused with that weapon's remaining cooldown. A start whose pawn or weapon vanished
mid-tick is refused too, so every delivered start reaches a terminal. A lane refusal
reports the recovery of the weapon now in the start's own slot, or none when that slot
is empty.

**Inputs keep the client's order.** Reload, use, drop and trade presses, cancels, and weapon
switches each name the client tick they were made on, and the host applies them in that
order with retained starts:

- A press stamped after the oldest still-retained start waits until that start is
  delivered or refused; a press stamped before it is delivered first, holding the start
  a resolution, so drop-then-fire and fire-then-reload reach the host in the client's
  order. On a start's delivery tick only presses stamped at or before that start ride
  with it.
- A press or cancel stamped at client tick t waits while a live execution's clock is
  behind t, so every shot the client fired before it is minted first. The clock is the
  execution's start tick, or a charge's release tick once its shot has fired, plus host
  ticks since; an unreleased charge holds nothing. Bound: the clock advances one tick per
  host tick and the execution ends after its last authored step, so the wait ends when
  the clock reaches t or the steps run out.
- Presses of different client ticks never share a resolution, so the simulation's fixed
  stage order (drop before use and trade, reload after) cannot reorder them. A reload, drop or trade
  applies to the slot it was pressed in, whatever slot the delivering command names.
  A frozen hold never replays the raw reload level of a press still held back.
- A retained start's own release and cancel edges do not age while it waits.

**Switches keep the client's order.** Switch declarations and their outcomes ride
reliable ordered Input, scoped to the current participation. A declaration precedes its
own command and waits for older retained starts, due presses and live execution work.
Starts and presses on its tick follow equip resolution. Demotion, disconnect and level
unload retire both the host lane and the client's pending chain without replying;
stale outcomes cannot settle a fresh chain. Declarations more than120 client ticks ahead
are refused in order. The240-host-tick wait and64-declaration retention bounds release
blocked declarations; a parked predecessor repoints and settles before a forced later one.
These bounds never expire a silent client's lower by themselves. Reload duration squeezed
by catch-up remains host-timed.

**Remote equip follows client ticks.** The client owns equip; the host mirrors its
begin and repoint instead of letting independent equip timers choose different weapons.
The peer that starts a switch fixes its durations. A declaration carries the lower and
raise the client latched at the press. The host times the repoint and raise gate from
those, clamped into range, never from its own copy, so a stat change or hot reload near
the press cannot split the peers. It never refuses a duration for differing from its own:
a client learns a new speed about one trip late, or later while the speed keeps moving.
The host counts both down with the client's own stepping, including fractional carry and
zero duration.

- Begin refuses fire and reload, abandons a non-blocking reload, and keeps the outgoing
  slot active. An atomic reload already due completes first only when begin and repoint
  occupy different resolutions. A blocked reload refuses the switch at begin.
- Repoint runs before touch once older work is settled. Declarations stamped through the
  repoint tick retarget first, preserving that tick, taking the raise they declare and
  refusing superseded choices; later declarations start a fresh lower from their own
  stamp. Overdue repoints catch up in the application resolution. Observer and
  owner-private selection follows the active slot, so a drop on repoint releases the
  incoming weapon.
- Outgoing release settles accepted when the shared release rule lands on the live target.
  Target loss or replacement by another instance refuses and restores the origin. Death
  does not end a lower. Expired host Lowering stays Lowering until a named ending; teardown
  discards it. Replies settle exactly once in declaration order.
- Raise admission uses the declared raise in client ticks. Reload is refused through its
  expiry tick; fire is admitted on that tick, including zero raise. Release, removal or a
  new switch retires the old gate. So does a switch the host refuses when it was pressed
  during that raise, because the client ended the raise at the press. Only a delivered
  reload press starts reload: an unstamped held level maintains its latch across rebinding
  without creating another press.
- Declarations distinguish Switch from Resync. Resync repoints immediately without equip
  and carries no duration; accepting the already-held slot preserves active charge, burst
  and existing timing.

**A diverged active slot re-converges on the client's.** Nothing else replicates the
host's active slot to its owner. The tuning payload's spawn active slot keeps
composition in step whichever of baseline and payload lands first (§What gates, and
what replicates instead). A divergence that parity misses, such as a spawn slot naming
a weapon the client cannot compose, would otherwise persist, because pressing the key
of the weapon the client already holds sends no switch. A connected client watches the
owner-private projection: when every held sample names one host slot that differs from
its own active slot for a continuous second (`ACTIVE_SLOT_RESYNC_WINDOW_SECS`, past any
round trip plus snapshot lag) while no declaration is pending and no switch is in
flight (a switch target, or the active weapon lowering or raising; the origin a settled
switch retains does not count), it re-declares its current slot once through the
ordinary switch lane, with that slot as its own rollback, and logs both slots. The
client owns selection, so the host converges to it, never the reverse. The declaration
starts no local lower or raise. An accept switches the host when it had diverged, is a
no-op when the projection merely lagged, and keeps the client's last-weapon memory. A
refusal (a reload that blocks switching) rolls back to the same slot. Answering a
settled weapon, it changes nothing the player holds and leaves an in-progress selection
alone. Landing while a lower or raise runs, it cancels that switch and resets the
selection to the restored slot, as any refusal does. Each declaration restarts the
window, so a refusal retries after another full second.

**Attack-mode selection follows switches.** The client owns a weapon's mode selection
and the host converges to it. A selection rides the input command's press lane carrying
the resulting mode, bounded with use and drop, and the host applies it to the instance
the owner wielded at that client tick, ignoring only a mode that instance no longer
lists. The host acknowledges each selection press it processes and, on the delivery
that empties the lane, the newest press it observed, so presses the bound dropped are
answered too and an overflow converges a round trip after the lane drains.
The owner keeps its prediction until that acknowledgement covers its latest press, and
adopts a host mode only when the host names a different instance in that slot. Modes and
their interned numbers reach a client only through host tuning, and a resend that only
moves the instance or mode never retunes or cancels. A HIT declaration never chooses
shot tuning. A selection's switch hold is judged on the client tick of the start, so
host and owner hold to the same tick.

**A late start fires along its own aim, once.** A retained start keeps the aim of the
command that carried it at intake. That captured aim applies only to an uncharged
action's projectile launch on the tick the start is delivered: it sets the shot's FIRE
origin and direction, so the projectile lands where the client's prediction showed it.
Hitscan FIRE records no direction; its declared contacts are validated from the live
eye. A charged release and later burst ordinals use the delivering command's aim; for a
late start that is not the aim the client predicted for those ordinals, a known
divergence. Movement, facing and avatar pose follow the delivering command. World
line-of-sight and origin-obstruction checks are unchanged. A late-admitted direct
projectile whose HIT is already waiting still flies from its FIRE origin to the
contact at its own speed (§Snapshot envelope), so observers see its flight late by
the admission delay.

Explicit release/cancel names the initiating activation. Intake retains edges before
stale-drop or backlog trimming, deduplicates them, and delivers them once after that
start is admitted. Early edges wait for admission; terminal edges are inert. Synthetic
held/neutral commands contain no edges and cannot release charge. Cancellation wins
over release in the same command: a cancel stamped at or before the release's tick
suppresses it. A cancel stamped after its execution's release waits behind that
release while the release can still fire a charge (a charged execution that has not
fired), whoever stamped the cancel, so a charge released before a cancel mints its
shot; for any other execution the release is inert and the cancel goes at once.
Focus/menu suspension latches a cancel that rides the client's next ticked command, at
most one fixed tick later. **A cancel never consumes a client tick of its own:** one client
tick is one simulated step on host and client alike, so a render-only frame sends nothing,
and a cancel latched on one is stamped with the next command's tick, after any release
already sent. Intent does not advance execution, and the host applies the cancel through
this lane by its stamp. Switch, drop, death, disconnect, level change, and descriptor
replacement also cancel future work without refunding authorized shots, and so does
vault entry with fire blocked, below.

**Vault entry cancels.** A tick that starts in a fire-blocking vault cancels the
shooter's in-progress activation on the client and host-local paths, as death does.
The client sends no cancel for it, so the host-remote lane derives one, ordered by
client tick. When resolved client tick E first records a closed gate, the live
execution, the start just delivered, and every retained start stamped before E each
take a cancel stamped E. Each is delivered when that execution's own clock reaches E,
as a client cancel is, so a late burst mints every shot the client fired before the
vault and none after, wherever the vault stands when the burst is delivered. When the
live clock has already reached E, the host cancels it at once, before E's simulation,
as at death. A start that arrives after a closed gate was already recorded past its
own tick takes the cancel at that gate at intake, before any resolution can admit it
or send its edges. When the edge table is full, which only a flooding client reaches,
an admitted execution takes the overflow cancel at once and a retained start whose
cancel cannot be held is refused: shots before the vault may be lost, none fire
through it. Death still cancels the live execution at once.

**Charges a vault spares.** A charge whose action opts out
(`charge.interruptedBy.vault: false`, `entity_model.md` §Components, Weapon
vocabulary) survives a closed gate while still charging; its client holds a release
made mid-vault and stamps it on the first open tick after the vault. The lane reads
the opt-out from the shooter's inventory at each resolution, one bit per weapon
and lane (`VaultSparedCharges`). A gate closed at client tick C spares execution T
when T's weapon and lane are spared and no release of T stamped before C is known: the
client was still charging T as C began. A spared execution takes no derived cancel,
immediate or ordered. Its release is held in the lane until its own tick resolves and
goes on that resolution, so the charged shot fires on the client's tick, from the top
of the climb, along that tick's aim; delivered at intake, a buffer depth early, it
would fire mid-climb from below the lip along an earlier command's aim. A spared
charge whose release was stamped before C fired before the vault and takes C's cancel
like any other, at intake when that release arrives after C was recorded. A start
delivered on the resolution it falls due, before the weapon machine admits it, is
judged by its own weapon; a slot the lane cannot name spares nothing.

Known vault edges:

- **Releases ahead of their tick's gate** (owner decision pending). The lane delivers
  every retained release but a spared charge's at the first resolution after its execution is
  admitted, even before the release's own client tick resolves. A charged weapon
  released on the tick a vault begins, or within the buffer depth after it, is
  cancelled on the client by its gate, but the host can fire that charged shot before
  the vault's closed gate is recorded. The same holds for a late start that arrives
  before the vault's entry tick resolves, when that command carries the release.
  Closing it means holding each release until strictly after its own tick resolves
  and is stamped, which changes release timing for every charged weapon. Spared
  charges are narrowed out of it, except a release that reaches intake before the
  vault's first closed tick resolves, which needs a vault shorter than the playout
  lead.
- **Trim-skipped entry.** A vault whose entry ticks the catch-up trim skipped is seen
  at the first resolved tick still vaulting, and a host that never ran the vaulting
  commands never cancels. A start whose own tick never resolved takes the gate of the
  resolution that stamps it.
- **Starts older than the gate history.** A start arriving more than 120 resolved
  ticks late can lose its missed vault cancel as well as its own gate, so its burst
  can fire through a vault the client cancelled. Only a start with no cadence record
  reaches this; the lag allowance refuses the rest.
- **Spared set by current inventory.** A pickup or drop that changes a slot's weapon
  between a start's tick and the closed tick judges the slot's current weapon.
- **Hot reload.** Host hot reload breaks a vault unconditionally, while the client's
  tuning rebuild keeps it when the new tuning still has a vault block, so a mid-vault
  `allowFire` change by hot reload can diverge until reconcile.

Charge uses wrap-safe release tick minus start tick, capped by host elapsed time since
admission plus 150 ms and then by authored full duration. Out-of-lifetime spans reject.
Missing intermediate samples never imply release or weaken a valid hold; late arrival
cannot add charge beyond the input timestamps. Severe backlog compression can clamp
charge: the catch-up allowance does not cover charge, so a backlogged charged start whose
release arrives with it is admitted late, and its charge is clamped to host time since
that admission plus 150 ms. Release before the minimum cancels without debit; full charge
never auto-fires. Two seconds without an admitted real command cancels pending work;
charge also expires without firing 60 seconds after its full duration.

Connected prediction advances once per real fixed command after an equip-only
switch/timer pass. It freezes every due shot's action/program, scaling bases,
ordered shell/bloom reservation, effective fire/impact sounds, and projectile tuning.
All due shots in a rendered frame resolve against that frame's displayed aim/target
pose. Render-only frames advance no charge or steps.

Reliable owner outcomes report initiation accept/reject, execution acceptance with
resolved charge, cancellation, completion, and per-shot verdicts. Execution acceptance is
sent before awaiting HIT. Outcomes bind the token's captured local instance to the host
weapon id. Matching installed tuning corrects future snapshots and still-live predicted
projectile size, speed, radius, and remaining travel budget. Correction never respawns,
rewinds a transform, replays damage, or resurrects a contacted projectile. Recovery
corrections name an activation and bound instance; older results cannot rewind newer
execution. An admitted execution's outcome may only shorten the client's predicted
recovery, never lengthen it: the host admits on the client's own shot tick, so the local
countdown is already what admission requires; the host's remainder is one transit stale
and would make a client fire slower than the host player. An initiation rejection still
adopts the host's value. A completion marks the activation terminal but never cancels a
client execution still in progress: under catch-up the host can finish a burst before the
client has predicted its last shot. Slot-only cooldown projection can seed an instance
before prediction starts, but cannot roll back its active prediction. No full weapon
rollback.

Client-side ammo, heat and reload prediction/reconciliation remain out of scope;
connected clients never run the heat update. Their heat meters project the host's samples for display (§What gates, and what replicates instead), with no client heat state, overheat latch or gameplay read. Owner-private state-slot projection
supplies each owner with the host's authoritative magazine, reserve, reload progress,
reload-active, heat, overheat threshold and overheated latch,
each read from that owner's own pawn and beside the host wieldable slot it describes.

Each owner-private weapon value — cooldown, magazine, reserve, reload progress,
reload-active, heat, overheat threshold, overheated — travels
as a `[host wieldable slot, value]` sample; the store keeps a plain number or boolean, so
HUD and script readers never see the slot. The slot names the weapon a value describes:
the host projects its own active weapon, which lags a local switch by a round trip, and
state records arrive per slot rather than atomically. An active weapon without ammo sends
its magazine and reserve as the `[slot]` absence instead, which the client applies as the
same store clear the host HUD makes; presentation reads it as no magazine to run dry (a
fire) and reload edges as no reload-capable weapon. Heat numbers follow the same
rule for a weapon of another kind; the overheated latch has no absence and reads false
there. Which resource the active weapon runs is not replicated: every role publishes it
from its own active weapon, as it does the weapon name, so it leads the host-correlated
values by up to a round trip after a local switch. A pawn with no inventory sends the
HUD's reload defaults (no progress, not reloading) attributed to slot 0. `Unset` skips the
write for plain and correlated slots alike, except a defense-layer slot: there it is the
host's absence for a pawn without that layer and clears the owner's slot, so a layer the
pawn loses never stays at its last value. A correlated slot is sent only from its
projection, never from a plain table value. **Client fire prediction is presentation-gated
only.** Every due shot predicts, resolves, and declares its contacts, including every shot
in a multi-tick frame. Stale resource samples cannot stop semantic attempts or
declarations. The projection only chooses what a shot presents, trusting each value it
reads only when that value names the client's own active slot; otherwise it presents a
fire. An idle weapon whose magazine cannot pay the resolved shot cost presents a dry fire:
the dry-fire sound, with no fire sound, muzzle FX or impact. So does a weapon
without a magazine whose carried count cannot pay it. An overheated heat weapon presents nothing; the shot that crosses
the threshold presents a fire, since its latch arrives a round trip later. A magazine
reload in progress, or a per-shell reload whose magazine cannot pay the cost, presents
nothing; a per-shell reload the magazine covers presents a fire, since the shot cancels
it. A reload flag held at full progress is the replayed Completed endpoint, so the weapon
reads idle. A dry or silent shot suppresses cosmetics, but its predicted projectile still
simulates contact and declares normally. Only authoritative denial stops
resource-dependent future execution. A dry or silent shot shows neither muzzle FX nor a
hitmarker, even when its declaration carries an entity hit; verdicts retract
presentation/flight without changing newer recovery. Hitscan prediction keeps world
contacts and each contact's normal, so predicted impact presentation matches the host's
contact data. Reload presentation edges (start, shell, complete) derive from the projected
reload-active, reload-progress, magazine, and reserve samples, one round trip late,
attributed to the weapon the client holds in the host slot the reload flag names. Every
value read must name that slot; a frame whose values name different slots is held unread.
Complete is the flag falling after the last held sample showed completion (magazine full,
reserve empty, or a magazine reload at full progress), or a fall in which ammo rose by
exactly what the reserve fell while the client wields that weapon. A rise that projects
full progress replays a completion endpoint and is no start. A local switch the host
refuses keeps the reload tracked; one it performs names another slot and presents nothing
— including a switch away and back, when any sample of the other slot arrives in between.
Any other fall is a cancel and presents nothing (`audio.md` §4). The overheat cue is the
projected latch rising on the weapon the client holds in the named slot while that slot is
its active one. Heat and threshold must name the same slot or the frame is held; a change
of projected weapon resets the baseline, so a switch back to a weapon still locked out
plays nothing. Presentation only; ammo and heat stay unpredicted.

Projectile launch prediction is not rewind-synchronized. The firing client launches from
its rendered local camera and rendered target state; the host later reconstructs from the
live authoritative pawn and target state plus the transmitted aim and shared tuning.
Ordinary latency may therefore produce slightly different origin, direction, or contact.
`ShotVerdict` reconciles fire/hit acceptance, muzzle FX, hitmarker state, and rejected
predicted flight; correlated activation outcomes reconcile recovery and charge. Neither
rewinds the predicted projectile transform. This is the accepted no-rewind co-op
tradeoff. Exact launch-pose reconciliation requires a separate protocol design.

**HIT is client-authoritative declaration.** The client casts its own ray against the
world it renders and declares the result; the host validates cheaply and applies damage.
This is sound only because co-op PvE is a trust-with-cheap-validation model — PvP is a
non-goal. Splash projectile detonation is stricter: the host marches each client splash
shot and accepts a declared impact only on its own path, so the shooter gets credit for
the impact it saw without choosing where the blast lands off that path.

- **March.** Each host tick, where host projectiles advance, the host steps each open
  client splash shot's frozen path one tick against that tick's world, with movers at
  that tick's pose. It tests world contacts only, unless its client left undeclared
  (*Leaving*), and never steps on the FIRE tick. A step that starts with the shot's
  centre inside a mover brush whose every side stops shots is struck where it is.
- **Credit.** The first valid declared contact counts when it lies within an on-path
  tolerance of the host's frozen path. A late start's contact usually does not. FIRE
  fixes the tolerance: projectile radius, plus the launched muzzle's offset from the eye
  ray, plus slack for eye prediction.
- **Deciding point.** A host world contact nearer than the declared point wins, with its
  own surface. So does one within a small fixed slack past a declared world point:
  before a world point lands in open air, the host casts that slack ahead, so a wall
  just beyond the point still takes the blast despite float noise between the two casts.
  Otherwise the blast lands at the declared point. A declared enemy still live there is
  the impact target, so the weapon's direct push composes with splash. Otherwise the
  declared normal orients the blast.
- **Fallbacks.** With an off-path first contact, the host's own march contact decides.
  A declaration with no valid contact sets off nothing. A march that runs out of range
  or lifetime first still lands a declared point inside the path it covered; one beyond
  it is refused and FIRE stands.
- **Release.** With the declaration in hand, the blast lands before AI on the first tick
  the march reaches its deciding point.
- **Leaving.** A client that leaves with a splash rocket in flight keeps it: the march
  flies on and lands as that client's shot, read for the faction frozen on it at FIRE
  against the live table on the tick it lands. A declaration that arrived but had not
  bound binds as the client leaves, and the rocket lands where the client declared.
  With no declaration, no client picks the point: from the leave on, the march sweeps
  bodies as well as the world, as a host rocket does. A march already waiting at a
  world contact for the declaration sweeps the segment from its cursor to that contact
  for bodies. It passes each body the shot's row passes and bursts on the first it
  stops on, which is the impact target. Path the march covered before the leave stays
  world-only, since bodies' current poses cannot stand in for where they stood then.
  The release sends no verdict. The client's other open shots go with it, since only its declaration could
  land them.
- **Observers.** A client splash rocket's display flight steps with the march and
  ends at the deciding point. It never moves backward: a declared point behind it
  leaves it where it stands, and a refusal ends it where the march stopped. Like
  every observed projectile, its end pose stays published until peers acknowledge
  it, about one round trip. The burst shows with the blast. The flight flashes its
  impact light once at the blast on the host seat, as host, enemy and trap splash
  shots do (§Snapshot envelope). An observing client flashes it through the matched
  impact cue, which names the projectile on every march path, or, with no matched
  cue, through the contact despawn reason. Only a flight ending at its blast carries
  that reason. One standing past the blast ends with reason 0, so no client flashes
  at its end pose, and a cue landing only after that body retired adds burst and
  sound, unflashed.

Entities never cut a connected client's host path short, so a direct hit the host's
flight passes by still detonates. The client selects only which point on the host's
path counts. One authoritative blast still reaches every peer.

**Corpses that pass shots.** The host
resolves one bit per entity, true only for an NPC corpse whose life state lets shots pass
(`entity_model.md` §7c, Life states and corpses), and carries it on the entity's
replicated record. A client's cast passes those bodies, as a host ray does, and declares
the enemy behind. The host refuses a record naming a body that passes shots when the
record applies, with no damage or policy. A record naming an enemy behind a body that has
just begun to stop shots lands, since validation checks no entity occlusion
(§World-LOS-only validation). Splash needs no bit: the host picks splash receivers.

**Bodies a friendly-fire row passes.** A shot passes a body when the row from its
attacker's faction to the body's says so for its damage type (`entity_model.md`
§Components, Allegiance). No wire field carries faction: an instance's faction never
changes while it lives, so a client derives each replicated body's faction from its
class by the host's spawn rule, and reads the table the host reads. Host resolution,
projectile flight, client prediction and declaration validation ask one predicate, so
every machine passes the same bodies. As for corpses, the host refuses a record naming
a body the shot passes or whose row reduces the hit to nothing, with no damage or
policy. A projectile declaration naming such a body, direct or splash, keeps its point
and names no target, so the body draws no impact.

### `shot_id`: the security spine

A `shot_id` binds a hit declaration to a specific host-authorized fire. The host mints and
records an open authorized shot on the FIRE path, keyed by `shot_id` and owned by the
firing connection. A declaration is accepted only when its `shot_id` matches a still-open
shot owned by the declaring client — ownership is checked, not assumed, because `shot_id`
derives from public inputs (pawn network id, initiating client tick, action lane, authored
shot ordinal) and is therefore guessable. Host fire tick remains separate. Ordinals name
authored attempts, including refused ones; movement-cursor progress never names a later
shot. Accepting a declaration retires its shot, so one authorized fire accepts at most one
declaration. A fire the host rejected because it is cooling, reloading, or lacks enough
magazine ammo mints no authorized shot, so no declaration can bind to it — free damage is
structurally unreachable, not merely discouraged by a check. This binding is validated
first, before any geometry check.

A melee shot is the exception to one declaration per fire. The
client declares new victims on the tick it strikes them, stamped with that tick, so the
shot stays open past its window for the ordinary open-shot age. The host takes each victim
once per strike and answers with one verdict, on the first declaration. A start declares
the attack speed its client latched and the strike it runs. The host times the swing by
that speed, clamped into range, and refuses a strike that is not the one it derives.

**Cuts name the client's tick.** Every cut a client makes to its own melee work (switch,
cancel, reload press, closed fire gate) carries the tick it made it on, and the host ends
window, cadence, chain and shown swing by that tick, wherever its own copy has got to. A
swing the host finished first was not cut, so honest hits inside its window still land.
A switch cuts what every carried weapon runs, whether the host accepts or refuses it,
since the client put its weapon down as it switched.

Early HIT for a future ordinal waits for its matching decision. Cancellation rejects
unissued ordinals; previously authorized projectiles retain their normal validation and
lifetime. Per client, pending declarations, retained release/cancel records, terminal
activation records, and retained starts are each bounded to 64, as are the use and drop
press lanes and the switch lane. A press arriving at a full lane is dropped silently; a
switch arriving at a full lane releases the oldest retained switch unordered. Unknown
declarations/edges expire two seconds from first receipt; duplicates never refresh expiry.
A retained start expires two seconds after it first reaches the front of the lane due, not
from receipt. Future ordinals expire two seconds after their scheduled decision. Terminal
records expire two seconds after termination; overflow evicts the oldest, while a
monotonic settled-start watermark prevents replay after eviction. Live future ordinals
remain independent of that watermark. Declaration overflow rejects the newest HIT without
undoing FIRE. Expiry of a HIT declaration or edge record does not reject a FIRE initiation
that remains eligible for admission; only a retained start's own expiry does. If FIRE is
still unknown or pending at overflow or expiry, a reliable HIT-only refusal retires the
client's hit feedback record without changing recovery or its predicted flight. A later
actual FIRE denial still removes that shot's flight even after its hit feedback record has
gone; no refusal queue is retained. Already-decided FIRE keeps its ordinary accurate
verdict. Edge overflow rejects the newest edge and cancels its affected active execution.
Live delivered-edge history stays until termination so duplicate release cannot revive and
a later cancel remains valid.

### World-LOS-only validation

The host validates a declared hit point against **static world geometry only** — never
against the live pose of the target enemy, and never against other dynamic occluders. The
client aims at the interpolated (past) enemy pose it renders; the host is in the present.
Re-checking LOS against the live pose would false-reject legitimate shots on moving
enemies — the same staleness problem lag-compensating rewind exists to paper over, which
this design avoids outright by not needing rewind at all. The attacker eye origin for
validation is the live, crouch-aware eye height, never the standing reference — a
standing-eye ray would false-reject a legitimate crouched shot near cover.

Movers are dynamic occluders, so validation ignores them too. The shooter's own cast
sees movers at its predicted poses, so an honest client never declares through a closed
door. A host mover check would reject honest hits near a moving edge, where host and
predicted poses differ by up to a round trip of travel.

A melee declaration also passes an arc check, by the yaw the
client's own command for that tick carried, turned into the pawn's teleport frame. The
host's pawn cannot supply that yaw, because a stall trims or freezes it. Reach and sight
read the host's pawn. The victim's pose is still never compared.

### Ownership and identity maps

- **Pawn `Inventory`** (`postretro_entities`): the single source of truth for a pawn's
  active wieldable instance on every role. Host fire legitimacy, credit, cooldown,
  snapshot archetypes, owner-private projections, HUD feedback, and presentation all
  resolve through this component. `WeaponOwners` is only a host-side dirty attachment
  queue; it contains no pawn -> weapon mapping. A pawn with no active inventory entry
  cannot fire host-side, quick melee excepted: its weapon is never the active one.
- **`NetworkId <-> EntityId` reverse maps, one per peer role.** The client keeps
  `EntityId -> NetworkId` (to name a locally-hit remote enemy on the wire); the host keeps
  `NetworkId -> EntityId` (to resolve a declared target back to a live entity). Both are
  maintained beside their existing forward maps and kept in lockstep on spawn/despawn.
  `NetworkId` is never recycled, so a declaration naming a just-despawned target simply
  misses the lookup instead of resolving to the wrong entity.

### Message family

- **`HitDeclaration`** (client -> server, reliable Input channel): a `shot_id` plus 0..N
  hit records. Standalone rather than folded into the input command, because a hit can
  arrive on a later tick than its fire (projectile-ready). An empty record list is valid —
  it declares a shot that hit nothing. Each record carries a target, point, optional hit
  zone, and the contact's surface normal.
- **Presentation-contact marker:** target `u32::MAX` marks a record with no damage
  target — a world contact, or an entity contact no longer nameable. Projectile and
  hitscan declarations share it. For direct projectiles, the finite in-range point may
  retire presentation even when entity lookup or damage validation fails. For splash, a
  world record under the marker is a candidate blast point: the host march decides
  whether it or the host's own contact lands the blast (§Combat authority). Empty
  projectile declarations remain normal travel/range expiry. Hitscan declarations carry
  every world contact under the marker, so the host holds a remote shot's full contact
  set. The host validates a hitscan world contact with the checks an entity hit gets —
  range from the live eye, and eye line of sight to a point pulled 1 cm back from the
  contact, so the struck surface never blocks its own validation. It applies no damage
  from one.
- **Declared normals are contact data only.** An accepted entity or world contact whose
  declared normal is non-finite or non-unit keeps its contact with a zero normal, so the
  burst takes its upward fallback; the invalid normal never affects damage validation.
  Validated normals reach the host's impact presentation. A splash impact takes its
  deciding point's normal: the host surface's at a host contact, the validated declared
  one at a declared point. The host raises one `impact` per remote shot carrying every
  validated contact, as a local shot does (`audio.md` §4).
- **`ActivationOutcome`** (server -> client, reliable owner-private Input channel):
  initiation/execution and terminal facts naming the token, bound host instance where
  accepted, resolved charge at execution acceptance, and authoritative recovery.
- **`ShotVerdict`** (server -> client, owner-private): the per-shot accept/reject fact,
  scoped to the declaring client only and never broadcast. Owner-private state slots carry
  the firing pawn's cooldown, magazine, reserve, reload progress, reload-active state, and
  heat values, each beside the host wieldable slot it describes, following the
  same per-owner projection pattern as `player.health`. The firing client reconciles
  predicted fire, flight, and hitmarker state against the verdict; activation outcomes own
  recovery correction. Ammo and reload remain authoritative projections rather than
  predicted state.
- **Observer weapon cues** (server -> participating clients, reliable ordered Input
  channel): frozen fire/impact sound keys, action aliases, shot identity, and captured
  entity/contact anchors, independently of snapshot cadence. The firing owner is
  excluded. Receivers resolve local assets without re-reading weapon descriptors.
  A cue names its weapon and the resolved damage type, both frozen at the shot. An
  impact cue adds the point its contacts were reached from, which gives each one's
  direction. A peer reads the burst from the named weapon's own descriptor (*What the
  burst is*, above). A name that is blank or past the name bound is left out alone, with
  one warning, and the rest of the cue still goes. The named weapon also takes the
  shot's glow heat.
  Queues clear on demotion, level changes, and world-less polling. Explicit projectile
  sprite size/model scale and shot identity survive snapshot seeds, deltas, and late
  joins; local projectile assets keep the established local-resolution policy.
  Every cue also carries its event's host tick, in the snapshot server tick's unit.
  The tick is the one a snapshot serialized right after the event's fixed tick would
  carry, so the first sample at or after it never shows a pre-event pose. An
  activate cue names its fire tick. A projectile impact cue names the tick its
  flight reaches the contact: the contact tick for host, enemy and trap shots; for a
  client's direct shot, the tick its host flight arrives (§Snapshot envelope); for a
  marched splash shot, the tick its march reached the deciding point, never the
  later release tick. A hitscan impact names its hit tick; a client's is the tick
  the host ingests its HIT, so a late HIT presents after the drawn fire by its
  lateness. An impact cue adds its projectile's network id, set only for a
  projectile shot, and the player pawns its contact or blast damaged, bounded by the
  session's seat count and rejected past it. Clients present cues on the render tick
  (§Presentation events vs. replicated state).

### Version gates

Combat's message and field additions ride the existing two-gate handshake (see *Two-gate
handshake* above): a new message variant bumps the app-protocol (vocabulary) constant, and
any changed message layout — including a later, independent field addition to an
already-shipped message — bumps the wire-version (layout) constant again, independently of
any vocabulary change. `SNAPSHOT_VERSION` is untouched by anything that rides
`ClientMessage`/`ServerMessage` on the Input channel; it bumps only when a change lands on
the snapshot record itself. Rotating-mover phase fields use `SNAPSHOT_VERSION` 11; mover
replay provenance advances it to 12, and E17's replicated mover `blocked` phase advances
it to 13. Slide advances it to 14. The static-kinematic handshake field uses
`WIRE_VERSION` 12; mover replay provenance advances it to 13, E15's tagged Control layout
advances it to 14, and participation-framed traffic advances it to 15. E16's
`drop_pressed` input edge advances it to 16, and E17's `blocked` phase advances it to 17.
E16's `JoinSeed` variant on `ClientControlMessage` advances it to 18. E16's dedicated
unreliable Presentation channel and `ServerPresentationMessage` family advance it to 19.
Slide advances it to 20. The sparse faction-sentiment snapshot record advances
`SNAPSHOT_VERSION` to 15 and `WIRE_VERSION` to 21; it changes no Input-channel
`ClientMessage` or `ServerMessage` variant. Protected player knockback velocity
advances `SNAPSHOT_VERSION` to 16 and `WIRE_VERSION` to 22. The hit record's contact
normal advances `WIRE_VERSION` to 23; `SNAPSHOT_VERSION` is unchanged. Weapon
activation commands/outcomes advance the application protocol to PRL8 and wire to
24. Explicit projectile body size/model scale/shot identity and reliable frozen
observer weapon cues advance the application protocol to PRL9, `WIRE_VERSION` to
25, and `SNAPSHOT_VERSION` to 17. The client's revealed-level
Control declaration and the two revealed holding causes advance the application
protocol to 10, spelled `PRLA` because the id is four ASCII bytes. They are appended
variants and the append-layout guards show no shipped encoding changed, so they leave
`WIRE_VERSION` at 25. The switch declaration's client tick advances `WIRE_VERSION` to
26; the application protocol (`PRLA`), `SNAPSHOT_VERSION` (17) and the tuning epoch are
unchanged. Player-addressed presentation commands, appended to
`ServerPresentationPayload`, advance the application protocol to 11 (`PRLB`); the
append-layout guard shows no shipped presentation payload changed, so `WIRE_VERSION`
stays 26. Incompatible peers fail the handshake; snapshot 17 independently rejects
older snapshot envelopes. The PRL level-file format is
unchanged. The host movement descriptor's knockback response advances the tuning
epoch to 9; host-resolved activation programs/scaling bases advance it to 10.
Slot-correlated owner-private weapon samples change only the state-schema fingerprint,
through per-slot wire-shape tags: `[slot, number]` is tag 1, `[slot, flag]` tag 2, and
`[slot, number]` or `[slot]` (magazine and reserve) tag 3. They ride the existing array
value, so `WIRE_VERSION` and `SNAPSHOT_VERSION` are unchanged. A mixed-build peer is not
refused: the handshake admits it, and its client rejects every state batch at the
fingerprint check for the whole session, so no replicated state (health included) reaches
it until both peers run the same build.

Networked descriptor display copies, bound light/fog/emitter overrides and audience-bearing commands advance `WIRE_VERSION` to 27 and `SNAPSHOT_VERSION` to 18. The application protocol remains PRLB; the PRL level-file format is unchanged.

Shared damaged-enemy rosters replace the former individual overlay facts, and
Presentation payloads gain participation-epoch framing. These coordinated layout
changes advance `WIRE_VERSION` to 28; peers at 27 are refused explicitly.
`SNAPSHOT_VERSION` remains 18 and application protocol PRLB remains unchanged.

The protected push-drift layer in player movement state advances `WIRE_VERSION` to 29
and `SNAPSHOT_VERSION` to 19; `Swim` and the swim re-entry latch share that bump. The level
environment (level gravity and the host fluid table) advances the tuning epoch to 11. The
application protocol remains PRLB.

Removing the registry particle component renumbers later component kinds and advances
`WIRE_VERSION` to 30. Peers at 29 are refused at handshake. `SNAPSHOT_VERSION` stays 19,
the tuning epoch stays 11 and application protocol PRLB is unchanged. Anonymous particles
and their local impact intake never replicate.

`WireMovementState::Vault` advances `WIRE_VERSION` to 31 and `SNAPSHOT_VERSION` to 20.
Peers at 30 are refused at handshake. Vault tuning in the movement descriptor, with
`swim.fluidJumpVelocity` becoming nullable, advances the tuning epoch to 12; a weapon
charge's `interruptedBy`, which the client's vault fire gate reads, advances it to 13.
The held vault camera pose changes neither: the tuning payload carries no view feel.
The application protocol remains PRLB.

Teleporters advance `WIRE_VERSION` to 32 and `SNAPSHOT_VERSION` to 21: the pawn teleport
record and the teleporter armed-state payload ride the snapshot, and the input command's
yaw stamp shares the wire bump. Peers at 31 are refused at handshake. The application
protocol remains PRLB.

The tuning payload's spawn active slot advances the tuning epoch to 14. The payload is
JSON carried opaquely, so it leaves `WIRE_VERSION` (then 32), `SNAPSHOT_VERSION` (21)
and the application protocol (then PRLB) unchanged. The handshake does not gate the tuning
epoch, so a peer at 13 is admitted against one at 14; every payload between them fails
as an epoch mismatch, so the client installs no tuning and never predicts. The
active-slot re-sync declaration reuses the switch declaration unchanged and bumps
nothing.

Descriptor ground friction advances the tuning epoch to 15: the movement descriptor's
`ground` gains `friction` and `stop_speed`, and ground friction runs every grounded tick,
so an epoch-14 client would predict the old friction model. `WIRE_VERSION`,
`SNAPSHOT_VERSION` and the application protocol are unchanged, and a peer at 14 is
admitted against one at 15 but installs no tuning. The owner's still-pawn resend reuses
the existing metadata-only delta shape and bumps nothing.

Moving weapon-switch declarations and outcomes from Control to Input, with the
gameplay resend, advances the application protocol to PRLC and `WIRE_VERSION` to 33;
removing the mid-enum switch variants renumbers the later positional Control tags.
`SNAPSHOT_VERSION` (21) is unchanged. Peers on PRLB or 32 are refused at handshake.

Ghost links advance `WIRE_VERSION` to 34 and `SNAPSHOT_VERSION` to 22: the link-state
record rides entity component payloads and the level-scoped ghost-audio record rides the
snapshot envelope. Peers at 33 are refused at handshake. The application protocol remains
PRLC.

Switch/resync declaration kinds advance `WIRE_VERSION` to 35. Peers at 34 are refused
before decoding the new layout. PRLC, `SNAPSHOT_VERSION` 22 and tuning epochs stay unchanged.

The snapshot envelope's host level tick (*Presentation state*, below) advances
`WIRE_VERSION` to 36 and `SNAPSHOT_VERSION` to 23. Peers at 35 are refused at handshake.
PRLC and tuning epochs stay unchanged.

The host level life (*Slot lifecycle*), on `Relevel` and on the client's `Revealed`,
advances `WIRE_VERSION` to 37. Peers at 36 are refused at handshake. PRLC,
`SNAPSHOT_VERSION` 23 and tuning epochs stay unchanged.

Player life states advance `WIRE_VERSION` to 38, `SNAPSHOT_VERSION` to 24 and the tuning
epoch to 16: player movement state gains the life-state id, elapsed ticks and table
revision, and the tuning payload gains the sorted life-state name table with the receiving
pawn's capability profiles. Peers at 37 are refused at handshake. PRLC is unchanged.

Player revive/assist advances `WIRE_VERSION` to 39, `SNAPSHOT_VERSION` to 25 and the
tuning epoch to 17, one bump each for every field below. Input gains the held `assist`
level, player movement state gains the `assistable` bool, the local-pawn record gains the assist
pair table and received required ticks, and life-state profiles in the tuning payload gain
`assistable`, which an old-epoch reader rejects as an unknown field. Validation refuses a
pair radius that is non-finite or outside [0, 16], a required tick count above the
60 s cap's, and a pair table not strictly ascending by network id. Peers at 38 are refused at handshake. PRLC is unchanged.

The spawn-pose hint, appended to `ServerControlMessage` after `SessionRoster`, advances the application protocol to 13, `PRLD`. The append-layout guard shows no shipped Control encoding changed, so `WIRE_VERSION` stays 39; `SNAPSHOT_VERSION` (25) and the tuning epoch are unchanged. Peers on PRLC are refused at handshake.

The session-ended closing cause and the final-character message (*Leaving and ending a session*), appended to `ClosingCause` and `ServerControlMessage`, advance the application protocol to 14, `PRLE`. The append-layout guard shows no shipped Control encoding changed, so `WIRE_VERSION` stays 39; `SNAPSHOT_VERSION` (25) and the tuning epoch are unchanged. Peers on PRLD are refused at handshake.

Defense layers add an owner-private pair per registered layer. Like the weapon samples, they change only the state-schema fingerprint, so `WIRE_VERSION` is unchanged.

The carried loadout (*Session-state ledger*) adds a field to two shipped messages, `JoinSeed` and `FinalCharacter`, which advances `WIRE_VERSION` to 41. The appended `RequestFinalCharacter` client message and `CharacterLoadout` server message advance the application protocol to 16, `PRLG`; the append-layout guards show no other shipped Control encoding changed. `SNAPSHOT_VERSION` (25) and the tuning epoch are unchanged. Peers on PRLF or at 40 are refused at handshake.

Statuses advance `WIRE_VERSION` to 42, `SNAPSHOT_VERSION` to 26 and the tuning epoch to 18: entity component payloads gain status presence, which validation refuses with no bit set, and the tuning payload gains the host's status names, refused past 64 or with an empty or duplicate name. Peers at 41 are refused at handshake. The application protocol remains PRLG.

Emissive volumes advance `WIRE_VERSION` to 43 and `SNAPSHOT_VERSION` to 27: component payloads gain the emissive presentation record (component kind 31: the written brightness, colour, brightness curve and its host start), and presentation bindings gain the emissive-volume kind 3, bound by emissive record index. Peers at 42 are refused at handshake.

The observer cue's tick, projectile and damaged-pawn fields (§Message family) advance `WIRE_VERSION` to 44. Peers at 43 are refused at handshake. `SNAPSHOT_VERSION` holds at 27, since cues ride the Input channel and no snapshot record changes. The application protocol remains PRLG.

NPC body replication advances `WIRE_VERSION` to 45 and `SNAPSHOT_VERSION` to 28. The entity record appends the resolved rays-pass bit after its existing metadata. The explicit, potentially sparse player life-state IDs advance the tuning epoch to 19. The application protocol remains PRLG, and wire 44 is refused at handshake.

The per-recipient input-playout record on the snapshot envelope (§Host input command queue, Lead control) advances `WIRE_VERSION` to 46 and `SNAPSHOT_VERSION` to 29, and wire 45 is refused at handshake. The record is optional. Depth is fixed-point ticks and saturates; a target outside the host's floor and ceiling fails validation.

Attack modes advance `WIRE_VERSION` to 47, the application protocol to 17, `PRLH`, and the tuning epoch to 20. The press lane gains the selection press and the carried loadout each slot's mode name. The appended `AttackModeAcknowledged` server message moves the protocol. The tuning payload gains each weapon's modes, routes, `modeSwitchMs` and interned mode numbers, and each slot's host instance and applied mode. The owner-private `player.attackMode` slot changes only the state-schema fingerprint, and `SNAPSHOT_VERSION` holds at 29. Peers on PRLG or at 46 are refused at handshake.

The NPC carried-equipment record field advances `WIRE_VERSION` to 48 and `SNAPSHOT_VERSION` to 30; wire 47 is refused at handshake.

The friendly-fire live-row snapshot record and `AckMessage.friendly_fire_baseline` advance `WIRE_VERSION` to 49 and `SNAPSHOT_VERSION` to 31; wire 48 is refused at handshake.

The space-taken-up record field advances `WIRE_VERSION` to 50 and `SNAPSHOT_VERSION` to 32; wire 49 is refused at handshake. The player's own reach, `capsule.spacing_radius`, advances the tuning epoch to 21: an epoch-20 client would drop it and predict its pawn nearer to a teammate than the host lets it.

The switch declaration's lower and raise durations advance `WIRE_VERSION` to 51; wire 50 is refused at handshake. `SNAPSHOT_VERSION` holds at 32, since declarations ride Input. The pawn's evaluated switch speed advances the tuning epoch to 22: an epoch-21 client would switch at the authored timing whatever its stats.

The weapon action, the mesh animation state's rate scale, and the host tick on activation and switch accepts advance `WIRE_VERSION` to 52 and `SNAPSHOT_VERSION` to 33; wire 51 is refused at handshake. The application protocol and the tuning epoch stay unchanged.

The sky-control record on the snapshot envelope (§Current contract) advances `WIRE_VERSION` to 53 and `SNAPSHOT_VERSION` to 34; wire 52 is refused at handshake. The application protocol and the tuning epoch stay unchanged.

The observer cue's weapon, damage type and shot origin (§Message family), the particle throw command and the emitter state, now a rate scale alone, advance `WIRE_VERSION` to 54 and `SNAPSHOT_VERSION` to 35; wire 53 is refused at handshake. The emitter state alone rides the snapshot. A projectile's trail crosses the tuning payload as an effect's name, which advances the tuning epoch to 24. The application protocol stays unchanged.

Melee advances `WIRE_VERSION` to 55 and `SNAPSHOT_VERSION` to 36; wire 54 is refused at handshake. The wire gains the quick lane and its button, a start's strike and attack speed, and a hit declaration's client tick. The snapshot gains the running strike or held charge, the applied mode, and the recipient's own quick-melee state. The tuning payload gains resolved strikes, the quick-melee weapons, what names each, and the attack speed, which advances the tuning epoch to 25. The application protocol stays unchanged.

Menus opened for a player advance the protocol to PRLI and `WIRE_VERSION` to 56: `ServerMessage` gains `OpenMenu`, `Relevel` gains whether it came through a seam, and `ClientMessage` gains `Ask`, each last. Peers at PRLH or wire 55 are refused at handshake. The command gains the `trade_wieldable` press, and the recipient's own quick-melee state loses a cell charge. Snapshot records gain the action prompt, which advances `SNAPSHOT_VERSION` to 37. The tuning payload's weapon ammo names a resource, with each slot's readings and no cell, which advances the tuning epoch to 26.

## Current contract

Authoritative client-server co-op provides entity baseline, delta, and despawn replication; state-slot replication; snapshot interpolation; client input streaming; prediction; and reconciliation.

Replicable-set policy is gameplay-authoritative first. Player pawns, movers, and networked descriptor entities (*Networked by default*, below) go on the wire. Deterministic client-local or baked data — particles, sprite visuals, lights, fog volumes, emitters, and shared `.prl` map data — stays off the wire until a host-only change would make it diverge (*Presentation state*, below).

**Networked by default.** One exhaustive classification gives every descriptor component kind a replication role; a new kind does not compile until classified. A map-placed or runtime-spawned descriptor entity, or a dropped loadout weapon, is networked while it carries a kind whose role networks the entity (mesh, health, touchable, AI behavior). Membership follows live components and canonical Inventory ownership: every live inventory slot, active or holstered, excludes its item even when Health or behavior remains. A pickup unregisters the world item; a successful drop re-registers it under the live-component classification. Ownership is local registry data, not another wire field; descriptor-shape agreement applies to world placements. An entity whose only components are client-local presentation (light, emitter) stays client-local. While a level that swapped in is held (`entity_model.md` §3, Hold), the per-tick sweep registers no held entity, so network ids still follow placement order. The same classification decides host registration and which placements a connected client leaves to the host. Health-only targets and props use this same path; adding a new entity class needs no registration allow-list.

Mover prediction is phase-seeded and separate from the pawn command-ring predictor. The host replicates authoritative mover phase; clients re-run the deterministic mover driver from that phase and reconcile in place, mapped by `NetworkId`. Rotating movers seed angle plus current and target spin rates; clients combine that phase with local PRL axis, acceleration, path, collision geometry, and carry policy, all covered by the level content digest. There is no provisional client-created mover copy. Mover state lighting derives each peer's blend input t from that same replicated phase, after the peer's own tick or snapshot apply, so it adds no wire field; a reconciliation that moves the phase recomposes at the corrected t (`rendering_pipeline.md` §4). The author ramp rides the PRL, not the wire.

A mover's **block reaction** (reverse/stop/crush on contact, and every non-`crush` mover's hold or back-off for a pinned player or living enemy, `movement.md` §6) is the exception to this pure re-simulation: it depends on entity positions the client does not simulate for remote pawns and enemies, so the host decides and clients reconcile only the result as replicated phase — the stop hold, which a `displace` hold shares, or a reversed course. A client riding into a hold may move for a tick, then settle back where the host holds it. Block policy, auto-close timers, per-victim crush cadence, pin onset memory, agent and corpse yields, the rider-yield warning and the nav dock table stay host-only — off the wire and off the content digest.

**Predicted-tick clock.** A client predicts its pawn and movers on one tick axis: the server tick at which the host will run the client's current input. Netcode owns one clock per connection. It names the server tick of the newest predicted step: the newest applied snapshot's tick plus the commands sent and not yet acked, counted by command tick. Live mover advance, reconcile replay and ghost links' mover members read it. A mover's phase is seeded from a snapshot, then stepped to the clock's tick. Re-predicting to the time-sync estimate instead fails: movers advance between snapshots on the client's own ticks, so every apply would correct them by whole ticks with nothing mispredicted.

- **Entry.** The clock lives for the connection and survives level unload. The frame that applies a participation entry's first snapshot (connect, relevel, re-promotion) sets it silently. If that snapshot already acks the client's input, the clock takes its usual value. Otherwise it counts only the commands sent after that frame: closing an unacked entry frame rebases the clock to the newest snapshot's tick and lands every bound mover whole at the new tick. Neither a handshake backlog nor the frame's own catch-up ticks enter it. No mover is bound when that frame starts (an exit unbinds them all), so every mover lands whole as a first bind, and the set absorbs the gap the host's paused level hold leaves.
- **Re-timing.** While the client participates nothing resets the clock. Beyond one step per predicted tick, it moves only when the host's ack breaks step: a host tick that holds the client's cursor moves it forward one, and a trim moves it back by the commands dropped. The unacked count floors at zero: with the host's cursor past the newest sent command (the host walked neutral ticks through a client hitch), the clock names the snapshot's own tick, never one before it. That floor's gap is given back, as a backward re-time, once the client's sends pass the cursor again. Each re-time presents as an ordinary mover correction. An entry's first ack re-times it at most once, forward by no more than the round trip plus the trim trigger depth, never back.
- **Collision.** A correction writes the predicted pose at the clock's tick to the registry at once; only drawing glides (§Snapshot apply ordering).
- **Accepted costs.** A client learns of a host-decided mover event (block reaction, trigger start, spin change) about one round trip plus the input buffer after predicting past it, so the event corrects by that much motion. Remote entities draw at the render tick while movers draw at the predicted tick, so an enemy on a lift or a projectile crossing a door is drawn about a round trip, plus buffer and interpolation delay, out of step with the mover. Remote player riders are rebased onto the drawn mover (§Host-side remote-pawn presentation); other entities are not.

**Predicted body spacing.** A client predicts the distance its pawn keeps from players and NPCs (`movement.md` §6) with the host's own rule. Remote pawns and NPCs stay host-driven; prediction never moves them.

- **Where bodies stand.** Where the last frame drew them, so what the player presses against is what they see. A rider keeps its drawn spot on its mover, placed on the mover the tick itself reads. Every tick of one frame reads the same drawn poses.
- **Who.** A body that starts to take up space counts once the render tick reaches the record that said so: until then it is drawn where it stood before, and a respawned teammate would be solid where they went down. One that stops counts no more at once. With no render clock both hold at once. The client's own pawn never waits. A client keeps no distance before its own pawn's first record, or while that pawn takes up no space.
- **Replay reads the same bodies.** Each predicted tick keeps the bodies it read, and reconcile replay reads them again, even from a corrected pose. So an unchanged history from an unchanged host state replays bit for bit.
- **Accepted cost.** Drawn bodies trail the host's while the pawn runs ahead. Against a still body the two agree exactly. Against a moving one the client is corrected: millimetres to centimetres in steady contact, up to a couple of metres when it passes a crossing NPC on the other side than the host does. Smoothing absorbs that. A dash through a moving crowd can, rarely, reach the teleport floor and snap. There is no extrapolation and no rewind.

Trigger volumes are shared baked map data, not replicated state; their armed state never crosses the wire. Clients send a `use_pressed` input bit and a held `assist` level with movement input. Only the host evaluates touch/use overlap and fires trigger commands, and only the host records assist completions. A fired command mutates replicated mover phase, including its optional target segment, so clients reconcile the resulting motion without ever evaluating the trigger locally.

Teleporters diverge: client prediction reads their armed state, so it replicates. The host registers each installed teleporter for replication at level install. A script `arm` or `disarm` applies on the host only, at the start of its next movement tick. Clients take armed state from replication alone and never clear an arrival latch on an armed change they observe; latches reach them in the pawn record. A joiner's first predictions use installed armed state until each teleporter's payload arrives (§Snapshot apply ordering, Joiner gate).

Ghost links (`entity_model.md` §7d) replicate the same way, though nothing predicts them: they need one authority and a late-joiner baseline, and a client-local early apply would double-apply against the record. Unlike bound presentation state, each link's record is always on. It carries armed state, member categories, and only the look fields a script has set, each with its ramp; one level-scoped record on the snapshot envelope carries the script-set ghost-bus fields. `arm`, `disarm`, `setMembers`, `setColorFilter` and `setGhostAudio` apply on the host only, at its next tick, in call order. Ramps carry the unclamped host value; each machine applies its own photosensitivity limiter. A ramp's from-value is the unclamped value at the applying host tick, so a field's first set carries the host's style or manifest value, and a client whose own declaration differs steps once to it. A client rebases a ramp only when the host's ramp changes, so RTT swings never move a presented value; a record that lands before the presentation clock anchors applies armed state and defers the ramp. Records ride participation-epoch frames, so a record from before a reset or an earlier level, the host restarting the same map included, never binds. Each ghost reads its link's state at the host time its member presents on that machine — the remote-pawn delay for pawns, on the host seat and on clients, the mover clock for movers (on a client, the predicted-tick clock above) — so an arm and the motion it reveals present together. Until a link's first record lands a joiner presents its local spawn state; demotion and level unload drop received state, and the client returns to local spawn state through the membership ramp. Ghost styles and descriptor `ghost` flags resolve locally by name and class, never ride the wire, and stay out of every digest, as fluid look does; a weapon's projectile `ghost` is stripped from the tuning payload like sound keys. Links are presentation, not a prediction input, so the level content digest skips them.

Sky controls (`resource_management.md` §4.9) replicate as the ghost-bus record does: one level-scoped record on the snapshot envelope, whole every time, holding only controls a script has moved, each with its last call and that call's host start time. It names each control, never by index: skies stay out of the level digest, so two peers may list controls differently, and a client ignores a name its level lacks. A `set` is drawn at the client's estimate of host time. A `play` ends where nothing shows, so a client draws one whole from the moment it hears of it; a client that joins or finishes loading after it started draws none. Which of a streak's maps a play shows is computed from its host start time, so peers agree without sending it.

Level seams (`entity_model.md` §7e) stay host-only, as trigger volumes do: no client evaluates or predicts them, and their armed state and latches never cross the wire. A client sees its seam arrival only as its spawn-pose hint and its pawn's baseline. A seam's level change relevels clients by catalog id alone. A host's seamless swap relevels its clients classically: the host sees no loading screen, and each client crosses behind its own.

- **Told once, when the level is whole.** The swap frame withdraws the level left, its parity and its reveal, so every client stops participating. The commit's last frame (`boot_sequence.md` §3, Swap in parts) names the next one: one Relevel and one spawn-pose hint for each client-bound seat. A client admitted in between waits for that frame too, and loads once. A level given up before that frame is named to no one.
- **Nothing is sent of a level that is not whole.** With no client participating, no snapshot leaves the host, so no client reads a level tick from before `levelLoad`, and no client's pawn spawns in the hold.
- **Every player counts.** Any player's activation, dispatch and eye count as the host's do, and a dead one still counts as in the seam. Two things are the host's alone: only its eye sizes the running level's pools, and only its blocked arrival holds the swap. Decided, not yet built: turning back inside a seam activates it only when every player agrees, a guest still loading included (`entity_model.md` §7e).

**Ghosts constrain future relevance.** Members of the other copy reach a viewer only because nothing filters replication by relevance. A relevance, cue-recipient or audible-set filter added later must treat an armed link as coupling the cells under its two volumes, or ghosts silently vanish.

Trap-pool arming follows the same host-only shape: at level install a seeded pass arms a subset of each tagged trigger pool. The roll never crosses the wire and clients never re-run it — client trigger armed-state stays as authored; only a host-armed trap's consequences (mover phase, spawned enemies) reach clients through replication. General posture for engine randomness: host-only, load-time, consequences-only — never per-tick or client-side, never shared-seed re-sim (the per-tick evaluator forbids RNG outright, `scripting.md` §12). One carved exception: weapon pellet-spread sampling runs deterministic per-tick RNG on whichever machine casts the rays. No roll crosses the wire or is re-run by another machine; each casts only its own pawn's rays. Its seed is a pure function of replay-stable weapon state, so the determinism gate can replay it exactly. The cone half-angle that sampler receives is replay-stable too: descriptor-tuned bloom, movement, and vertical bias compose it through the shared host/client calculation without touching the seed. The authored tuning replicates; each casting machine derives its own result.

**Enemy behavior draws are a second carved exception (decided, not yet built).** An enemy draws `activityRoll` on entering an activity or pose, and a hidden release time on entering an attack's hold. Both run on the host only, from separate streams of one per-instance seed that is independent of spawn order (`entity_model.md` §7c). The evaluator still holds no RNG: guards read the stored roll wherever it is in scope. No roll, draw or seed crosses the wire; clients see only the animation states and sounds that follow.

An enemy's equipment-set draw rides this exception. It runs once, host-only, at spawn, from the instance's behavior-draw seed, so it is independent of spawn order wherever the behavior draws are.

Projectile traps (`entity_model.md` §Components) fire only on the host, and trap state never crosses the wire. Clients see each shot through the host projectile presentation mirror, classed by the trap weapon's descriptor, or `<weapon>#<mode>` when the shot's mode supplies the projectile, and hear it through observer fire and impact cues carrying its shot id. Neither changes `WIRE_VERSION` or `SNAPSHOT_VERSION`.

**Connected-client spawn suppression.** A connected client does not spawn local authoritative copies of networked descriptor entities, whether map-placed or runtime-spawned (e.g. via a `spawnFromSpawner` reaction fired through the client's own trigger/named-reaction drain paths). Both are host-authoritative: the client receives them solely as host snapshots, runtime spawns arriving `RuntimeSpawn`-classified. A `SpawnContext` runtime-spawn authority flag, set false for a connected client, enforces suppression for the runtime-spawn path (see `spawner.rs`, `session/mod.rs`). Client-side materialization builds a display copy with the descriptor's mesh, light and emitter, plus a non-damageable hit volume from an authored `health.hitbox`, so a client can hit a mesh-less target. Another player's pawn takes its mesh and the same hit volume, since a player model need not carry hit zones; friendly fire alone decides whether a shot stops there. `Brain`, `Agent`, `Health`, `Weapon`, and `Touchable` are never attached on the client. Display copies are presentation-only — they carry no local simulation state.

**Presentation state.** A light, fog volume, emissive volume or emitter write replicates as state in two cases: the host makes it under a host-only origin, or it lands on a networked entity's light or emitter, under any origin. Origin is set where each reaction drain is called, by where that drain's input is produced. Trigger residuals, player events, teleport events, AI cue, death, and mover events are host-only. levelLoad, crossings, UI presses, movement and weapon events, and observer cues run on every machine. A `wait` landing keeps the origin of the fire that parked it. A host-only fire records its writes as host-only overrides, and so does a host-only, host-mirrored or `levelLoad` `wait` landing on the host; an own-state landing records only a networked target. A client lands only machine-local steps (`scripting.md` §12, Steps after a `wait`). Classifying by source kind gets this wrong: an AI shot activation runs on every client through its observer cue. A client-local target registers on its first such write and binds to each peer's own copy by stable map identity (authored light index, fog record index, map-entity ordinal). The client checks index, kind and origin within 1 cm, warning once per mismatched binding, and drops a mismatched update; it never writes another entity. Payloads carry the written state, never bridge-sampled values, so they stay constant between writes. Animations rebase from the latest accepted snapshot's host `script_time` plus half measured RTT to the receiving clock, never ticks, so a late joiner sees a finite animation end when the host's does. A client's `levelLoad` `wait` tail instead counts the host's fixed ticks: every snapshot carries the host scheduler's level tick, the ticks it has run since this level installed, stamped after that frame's ticks and landings. The client anchors the newest accepted snapshot's level tick to its own level clock at acceptance and reads the host's tick as that level tick plus local time since, plus half the measured RTT, in ticks. The local term is capped at three snapshot intervals (6 ticks), so when snapshots stop on a live slot — a host stall, lost snapshots — the reading holds instead of running ahead. A host level change or a held slot demotes the client, which clears the anchor: there is no reading until the next snapshot. Each snapshot re-anchors the reading to the host's true count, so no error accumulates. It never reads the time-sync offset, which a host's load or stall biases for seconds. In steady play a client lands a host-timeline beat on the host's landing tick, off by about the error of its half-RTT transit estimate; during a host stall its reading runs at most the cap past the host's stamped tick plus that transit. Script time keeps a stalled frame's unclamped time while the host's tick accumulator clamps it, so only the tick count matches where the host lands its own tail. State received before clock synchronization waits for that clock. Untouched client-local ambient loops retain local phase; this contract synchronizes replicated overrides. Replication never despawns a bound entity: demotion unbinds it and leaves the client's own level content in place. An emissive volume's brightness, animation and colour replicate as a fog volume's do, bound as kind 3 by emissive record index at its brushes' union-AABB centre. A brightness write clears the animation on every peer. A clear followed by an identical install in one drain is a new run on every peer, restarting from its first sample; fog keeps the running start there. A captured record inherits a stored animation start only when the stored record describes the same run as the component, so a run replaced by an uncaptured every-machine install hands out no stale start (fog and emissive alike); an emissive re-install on a finished run's last frame captures a fresh start. Accepted edge: an every-machine curve re-installed host-only on exactly its last frame carries no start, so a client whose own run has not settled settles instead of replaying.

**Join baseline budget.** A 16 KiB per-snapshot budget covers pending first baselines after one exempt first record, which guarantees progress even for an oversized baseline. This is not a total snapshot-byte cap. Despawns, deltas and forced refreshes never wait on it. A sent baseline whose entity has not changed stays in flight, unresent, so a backlog advances without re-sending the same window. Pending first baselines go in order: the joiner's own pawn, movers, other unbound entities, then bound presentation records. Movers lead so they bind in the entry snapshot unless they alone exceed the budget (§Current contract, Predicted-tick clock).

An in-flight entity whose baseline id moves is resent as a `FullBaseline` carrying its current state in the next snapshot, and not again until its baseline id moves again. The owner's own pawn is also resent while its owner has not acked its current resolved command tick (§Wire/codec invariants). Resends skip the budget, as deltas do, and carry the same payload as the delta the entity sends once acked. A full baseline updates a mapped entity in place and spawns an unmapped one, so a resend also heals a lost first record, and a moving new entity never freezes awaiting acknowledgement. The one resend of a change can be lost, and the snapshots after it still omit the entity. So omission means "unchanged" to a client only once a delta for that entity has shown its flight over. Any acknowledged send of the entity ends its flight. An ack that covers none of the entity's sends, for a snapshot at or after its latest send, returns the entity to the pending first baselines, where it waits on the budget. This happens whether every send was lost or an overtaken send is still on its way.

## Not netcode: the live introspection channel

A separate localhost TCP channel lets an agent or CI attach to a running windowed session and read world state and telemetry back over a socket. It ships behind the dependency-free `observe-live` feature and `--observe-live <PORT>`; without both, it opens no socket or transport thread. It shares no code with netcode: a distinct TCP socket, 4-byte-length-prefixed JSON (not bitcode), and a background transport thread that passes only opaque request and reply bytes. A single-slot queue bounds transport-to-engine backlog; overload closes the requesting connection. The main thread services at most one `dump` request at the Input-stage frame boundary before game logic, reads the registry immutably, and builds the reply. The channel is read-only, so it stays off the game-logic-owned apply path. It reuses the batch `observability` dump vocabulary — one vocabulary, two entry points, not a fork. Three named sections belong to one entry point; each entry point's `out_of_frame` states its own omissions. `slots`, the mod store and `player.*` slot values after a batch run's last tick, is batch-only: a live table holds the session passwords. `cpu_timing`, `memory` and `transition` are live-only, for data with no batch meaning. `cpu_timing` is the latest closed CPU stage timing window, requested with `dump.cpu_timing` (`rendering_pipeline.md` §12). The `memory` section carries the memory ledger's snapshot, requested with `dump.memory` (`rendering_pipeline.md` §12, Memory Accounting). The `transition` section, requested with `dump.transition`, says what a seamless crossing is doing: the level held beside the running one, the open wait and its holders, and the swap still being committed (`entity_model.md` §7e). It uses the words of the `transition_*` events. Each part's key is always there, and `null` means there is none. `memory` and `transition` appear in every live document and say `not-requested` until asked; `cpu_timing` appears only when asked. Neither reports zeros: `cpu_timing` says `not-requested` or `not-yet-windowed`, and `memory` says `unavailable` with no renderer. A `memory` read peeks every high-water mark, so it consumes nothing, and it carries the snapshot even with no level installed, stamped `no-level`. A live-only section is exempt from the batch dump's byte-identity rule, and a batch runspec that requests one is rejected. A second verb, `events`, reads the telemetry ring, not the registry (`development_guide.md` §6.5). The transport thread serves it, because the ring is engine-blind and must stay readable while the frame loop stalls. Registry state is `!Send`, so every other reply stays on the main thread. Clients poll `events` with a cursor and close between polls, because connections are served to completion. The transport contract's no-spawned-threads rule therefore binds netcode, not this engine-local channel. The hello (protocol 2) names the run a client pages; an error frame names the run and `head`.

## Non-goals

- Deterministic lockstep / rollback, competitive PvP, matchmaking, anti-cheat, peer-to-peer, full server-rewind lag compensation (see `index.md` §4).
- bitcode as a persistence format — wire-only, gated on the handshake, never stored.
- An async runtime in the net path — the transport is polled and synchronous by contract.
- A third-person player muzzle for observed shots — the held-gun launch point stands in; replacing it needs a `muzzle` socket in player weapon bakes.
