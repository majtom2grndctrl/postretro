// Host input playout: per-client after-consume depth, arrival-lateness jitter, adaptive target and trim depth.
// See: context/lib/networking.md §Host input command queue (Lead control)
//
// Depth basis. `resolve_tick` evaluates the catch-up trim BEFORE the tick's consume, on
// the pre-consume pending count P. Every other figure here (the reported depth, the
// target, the floor) counts the pending commands left AFTER the consume. A trim always
// reseats the cursor one tick behind its oldest survivor, and the buildup latch is
// disarmed whenever two or more commands are pending, so the tick that trims always
// consumes exactly one command: its after-consume depth is P - 1. Hence:
//   - trim fires when P - 1 > max(INPUT_BUFFER_MAX - 1, target + TRIM_MARGIN_TICKS),
//     i.e. P > max(INPUT_BUFFER_MAX, target + TRIM_MARGIN_TICKS + 1);
//   - a trim keeps the newest INPUT_BUFFER_TARGET (2) commands, today's rule, leaving the
//     floor after the consume, and restarts the target at the floor with the lateness
//     window. A trim fires on a stall's backlog (connect, hitch, outage), whose arrivals
//     are not jitter: a target they raised would otherwise hold the backlog as standing
//     latency until it fell far enough for a second trim. Under jitter past what the
//     target covers, an arrival burst past the target plus the margin trims too; the
//     restart applies the same way, and the target climbs back from the floor.
// At the floor (target 1) the trigger is today's exactly: trim at P > INPUT_BUFFER_MAX (8).
//
// Jitter statistic. Each arrival's lateness (host tick at intake minus the command's
// client tick) is measured above the lowest lateness of the arrivals in the second
// before it, itself included; the statistic is the 99th percentile of those distances
// over the window. Lateness alone carries the client's own rate: at time scale s it
// drifts 60·(1 − s) ticks per second, so the window's plain p99 − min would also count
// however far the lead controller moved depth over the last 8.5 s. A target raised by
// that grows depth, which lowers lateness, which raises the spread again; and a fall
// waits for the drained ticks to age out of the window. Measured on the dual-clock
// harness, the plain spread read 1.7 to 3 ticks above a scale-1 client's in the first
// 10 s after joining. Against a one-second baseline, a falling lateness (a client the
// controller sped up) sets new lows and adds nothing, and a rising one adds at most a
// second's drift, 0.6 tick per tick of depth error. Per-packet link jitter and frame
// quantization still show in full. A slower change in link delay is one the
// controller tracks; a step up shows for a second's arrivals, past the 1 % tail.

use postretro_net::wire::{INPUT_PLAYOUT_TARGET_CEILING, INPUT_PLAYOUT_TARGET_FLOOR};

use super::{ClientCommandState, INPUT_BUFFER_MAX, INPUT_BUFFER_TARGET, ResolutionSource};
use crate::netcode::prediction::client_tick_le;

/// Arrivals the jitter statistic spans: about 8.5 s of input at 60 Hz.
const LATENESS_WINDOW: usize = 512;

/// Arrivals, the newest included, whose lowest lateness each arrival is measured
/// above: one second of input at 60 Hz.
const BASELINE_ARRIVALS: usize = 60;

/// Host ticks between one-tick falls of the target. The lead controller is
/// proportional, so it drains at the band's edge rate (3 ticks/s) only at an error of
/// 5 ticks or more; a one-tick error drains 0.6 ticks/s. During a continuous fall the
/// depth trails the target by about 1.7 ticks, still inside `TRIM_MARGIN_TICKS`.
const TARGET_FALL_TICKS: u32 = 60;

/// After-consume ticks the trim trigger stands above the target: one half-rate
/// client frame (2 commands) plus the ~1.7 ticks a continuous target fall leaves the
/// depth trailing the target, rounded up to 2.
pub(crate) const TRIM_MARGIN_TICKS: usize = 4;

const FLOOR: usize = INPUT_PLAYOUT_TARGET_FLOOR as usize;
const CEILING: usize = INPUT_PLAYOUT_TARGET_CEILING as usize;

// The floor is today's standing depth: the buildup latch disarms at
// `INPUT_BUFFER_TARGET` pending commands and the same tick consumes one.
const _: () = assert!(INPUT_BUFFER_TARGET - 1 == FLOOR);
// At the floor the margin stays under today's trigger, so the trigger is today's.
const _: () = assert!(FLOOR + TRIM_MARGIN_TICKS < INPUT_BUFFER_MAX);

/// One input-playout record for a snapshot: the mean after-consume depth over the
/// host ticks since the previous record, and the current target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayoutRecord {
    pub depth_ticks: f32,
    pub target: u8,
}

/// A client stream's playout state and backstop counts, for harnesses and
/// diagnostics. Counts run from the stream's start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayoutDiagnostics {
    /// The adaptive target, after-consume ticks.
    pub target: u8,
    /// The jitter statistic behind it: over the window, the p99 of each arrival's
    /// lateness above the lowest lateness of the second before it, in ticks,
    /// saturating at the ceiling.
    pub jitter_ticks: u32,
    /// Resolutions that left the resolved cursor where it stood (frontier freeze,
    /// or a buildup withhold after a give-up).
    pub held_ticks: u64,
    /// Deep-buffer yields: a held command that advanced the cursor past a hole.
    pub yield_ticks: u64,
    /// Catch-up trims, and the commands they dropped.
    pub trims: u64,
    pub trimmed_commands: u64,
}

/// Per-client playout measurement and target. Lives in the client's command
/// state, so it restarts with the stream: a new client, a removal on close or
/// demotion, and a level unload each start it fresh.
#[derive(Debug)]
pub(super) struct PlayoutTarget {
    /// Ring of the newest arrivals' lateness, `server_tick - client_tick` wrapping.
    lateness: [u32; BASELINE_ARRIVALS],
    lateness_len: usize,
    lateness_next: usize,
    /// Ring of each windowed arrival's lateness above its baseline, saturating at
    /// the ceiling, and the histogram of those distances.
    distance: [u8; LATENESS_WINDOW],
    distance_len: usize,
    distance_next: usize,
    histogram: [u16; CEILING + 1],
    /// Arrivals since the statistic was last computed.
    jitter_stale: bool,
    jitter_ticks: usize,
    target: u8,
    ticks_since_target_change: u32,
    depth_sum: u64,
    depth_samples: u64,
    /// After-consume depth of the latest resolved tick; `None` until the stream
    /// first resolves.
    last_depth: Option<usize>,
    held_ticks: u64,
    yield_ticks: u64,
    trims: u64,
    trimmed_commands: u64,
}

impl Default for PlayoutTarget {
    fn default() -> Self {
        Self {
            lateness: [0; BASELINE_ARRIVALS],
            lateness_len: 0,
            lateness_next: 0,
            distance: [0; LATENESS_WINDOW],
            distance_len: 0,
            distance_next: 0,
            histogram: [0; CEILING + 1],
            jitter_stale: false,
            jitter_ticks: 0,
            target: INPUT_PLAYOUT_TARGET_FLOOR,
            ticks_since_target_change: 0,
            depth_sum: 0,
            depth_samples: 0,
            last_depth: None,
            held_ticks: 0,
            yield_ticks: 0,
            trims: 0,
            trimmed_commands: 0,
        }
    }
}

impl PlayoutTarget {
    /// Record one arrival: its lateness joins the baseline ring, and its
    /// distance above the lowest lateness there joins the window. Lateness
    /// values lie well within half the u32 range of each other, so wrapping
    /// offsets from the new sample order them. At most [`BASELINE_ARRIVALS`]
    /// comparisons, no allocation.
    fn note_lateness(&mut self, server_tick: u32, client_tick: u32) {
        let lateness = server_tick.wrapping_sub(client_tick);
        self.lateness[self.lateness_next] = lateness;
        self.lateness_next = (self.lateness_next + 1) % BASELINE_ARRIVALS;
        self.lateness_len = (self.lateness_len + 1).min(BASELINE_ARRIVALS);
        let below = self.lateness[..self.lateness_len]
            .iter()
            .map(|&other| lateness.wrapping_sub(other) as i32)
            .max()
            .unwrap_or(0);
        // The newest arrival is in the ring, so `below` is at least 0.
        let distance = (below.max(0) as usize).min(CEILING) as u8;

        if self.distance_len == LATENESS_WINDOW {
            let evicted = self.distance[self.distance_next];
            self.histogram[usize::from(evicted)] -= 1;
        } else {
            self.distance_len += 1;
        }
        self.distance[self.distance_next] = distance;
        self.histogram[usize::from(distance)] += 1;
        self.distance_next = (self.distance_next + 1) % LATENESS_WINDOW;
        self.jitter_stale = true;
    }

    /// How many of the newest commands a catch-up trim keeps, or `None` when
    /// `pending` (counted before the tick's consume) does not trip the trigger.
    /// See the file header for the pre/post-consume arithmetic.
    pub(super) fn trim_keep(&self, pending: usize) -> Option<usize> {
        let target = usize::from(self.target);
        let trigger = (INPUT_BUFFER_MAX - 1).max(target + TRIM_MARGIN_TICKS);
        (pending.saturating_sub(1) > trigger).then_some(INPUT_BUFFER_TARGET)
    }

    /// A trim dropped `trimmed` commands. After a stall's backlog, the arrivals
    /// before it straddle the host or link stall it repaired, which is not arrival
    /// jitter, so the window and the target restart at the floor the trim left. A
    /// trim on a jitter burst restarts them the same way; the target then climbs
    /// back as the window refills.
    pub(super) fn note_trim(&mut self, trimmed: usize) {
        self.trims += 1;
        self.trimmed_commands += trimmed as u64;
        self.lateness_len = 0;
        self.lateness_next = 0;
        self.distance_len = 0;
        self.distance_next = 0;
        self.histogram = [0; CEILING + 1];
        self.jitter_stale = true;
        self.target = INPUT_PLAYOUT_TARGET_FLOOR;
        self.ticks_since_target_change = 0;
    }

    /// Close one resolved host tick: count a held or yielded cursor, record the
    /// after-consume `depth`, and move the target. A tick before the stream's
    /// first resolve (buildup withhold with no cursor) records nothing.
    pub(super) fn end_tick(
        &mut self,
        depth: usize,
        cursor_before: Option<u32>,
        cursor_after: Option<u32>,
        source: ResolutionSource,
    ) {
        let Some(after) = cursor_after else {
            return;
        };
        match cursor_before {
            Some(before) if before == after => self.held_ticks += 1,
            Some(_) if source == ResolutionSource::Held => self.yield_ticks += 1,
            _ => {}
        }
        self.depth_sum += depth as u64;
        self.depth_samples += 1;
        self.last_depth = Some(depth);
        self.update_target();
    }

    /// The target rises to the statistic at once and falls one tick per
    /// [`TARGET_FALL_TICKS`] host ticks. Lateness is whole ticks, so the
    /// statistic is already its own ceiling.
    fn update_target(&mut self) {
        self.refresh_jitter();
        let desired = self.jitter_ticks.clamp(FLOOR, CEILING) as u8;
        self.ticks_since_target_change = self.ticks_since_target_change.saturating_add(1);
        if desired > self.target {
            self.target = desired;
            self.ticks_since_target_change = 0;
        } else if desired < self.target && self.ticks_since_target_change >= TARGET_FALL_TICKS {
            self.target -= 1;
            self.ticks_since_target_change = 0;
        }
    }

    /// The p99 of the window's distances, read from their histogram (see the
    /// file header). Distances at or past the ceiling share its bucket: only the
    /// clamped target reads the statistic. A refresh walks the ceiling's nine
    /// buckets and runs at most once per host tick per stream, without
    /// allocating.
    fn refresh_jitter(&mut self) {
        if !self.jitter_stale {
            return;
        }
        self.jitter_stale = false;
        if self.distance_len == 0 {
            self.jitter_ticks = 0;
            return;
        }
        let rank = (self.distance_len * 99).div_ceil(100);
        let mut seen = 0;
        self.jitter_ticks = CEILING;
        for (distance, &count) in self.histogram.iter().enumerate() {
            seen += usize::from(count);
            if seen >= rank {
                self.jitter_ticks = distance;
                break;
            }
        }
    }

    /// The record for the next snapshot to this client; restarts the mean. With
    /// no host tick since the previous record it repeats the latest depth.
    pub(super) fn take_record(&mut self) -> Option<PlayoutRecord> {
        let last = self.last_depth?;
        let depth_ticks = if self.depth_samples == 0 {
            last as f32
        } else {
            (self.depth_sum as f64 / self.depth_samples as f64) as f32
        };
        self.depth_sum = 0;
        self.depth_samples = 0;
        Some(PlayoutRecord {
            depth_ticks,
            target: self.target,
        })
    }

    pub(super) fn diagnostics(&self) -> PlayoutDiagnostics {
        PlayoutDiagnostics {
            target: self.target,
            jitter_ticks: self.jitter_ticks as u32,
            held_ticks: self.held_ticks,
            yield_ticks: self.yield_ticks,
            trims: self.trims,
            trimmed_commands: self.trimmed_commands,
        }
    }
}

impl ClientCommandState {
    /// Sample a command's arrival lateness at intake, before it is queued.
    /// Only once the stream has resolved: a handshake backlog buffered before
    /// the first resolve is not arrival jitter. Only a tick newer than every one
    /// observed: a retransmit is not an arrival. A command whose tick the host
    /// already resolved without it still counts, since it is the late tail the
    /// target exists to cover.
    pub(super) fn note_arrival(&mut self, client_tick: u32, server_tick: u32) {
        if self.resolved_cursor.is_none() {
            return;
        }
        if self
            .newest_observed_tick()
            .is_some_and(|newest| client_tick_le(client_tick, newest))
        {
            return;
        }
        self.playout.note_lateness(server_tick, client_tick);
    }
}

#[cfg(test)]
mod tests {
    use super::super::HostCommandQueues;
    use super::*;
    use postretro_net::wire::{InputCommand, WireFireButtonState, WireMovementInput};

    const CLIENT: u64 = 7;
    const OTHER: u64 = 9;

    fn command(client_tick: u32) -> InputCommand {
        InputCommand {
            quick_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            teleport_yaw_stamp: 0.0,
            secondary_button: WireFireButtonState {
                pressed: false,
                active: false,
            },
            activation: postretro_net::wire::WireActivationInput::default(),
            client_tick,
            movement: WireMovementInput {
                assist_held: false,
                wish_dir: [0.0, 1.0],
                jump_pressed: false,
                dash_pressed: false,
                running: true,
                crouch_intent: false,
                facing_yaw: 0.5,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
                aim_pitch: 0.0,
                firing_slot: 0,
            },
            fire_button: WireFireButtonState {
                pressed: false,
                active: false,
            },
            reload: false,
        }
    }

    fn assert_depth(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "depth {actual} ticks, expected {expected}"
        );
    }

    fn pending_len(queues: &HostCommandQueues, client: u64) -> usize {
        queues
            .queue_state_for_test(client)
            .expect("client stream exists")
            .pending_ticks
            .len()
    }

    /// A client streaming one command per host tick with constant lateness,
    /// arriving before each resolve. Returns the next host tick.
    fn clean_stream(queues: &mut HostCommandQueues, client: u64, from: u32, ticks: u32) -> u32 {
        for host_tick in from..from + ticks {
            assert!(queues.ingest_at(client, &command(1000 + host_tick), host_tick));
            queues
                .resolve_tick(client)
                .expect("a streaming client resolves");
        }
        from + ticks
    }

    /// The same stream, but every other command reaches the host `late` ticks
    /// after its tick: lateness alternates between 0 and `late`.
    fn jittered_stream(
        queues: &mut HostCommandQueues,
        client: u64,
        from: u32,
        ticks: u32,
        late: u32,
    ) -> u32 {
        for host_tick in from..from + ticks {
            let delay = if host_tick.is_multiple_of(2) { 0 } else { late };
            assert!(queues.ingest_at(client, &command(1000 + host_tick), host_tick + delay));
            queues
                .resolve_tick(client)
                .expect("a streaming client resolves");
        }
        from + ticks
    }

    fn target_with_lateness(pattern: &[u32], arrivals: usize) -> PlayoutTarget {
        let mut playout = PlayoutTarget::default();
        for index in 0..arrivals {
            let lateness = pattern[index % pattern.len()];
            playout.note_lateness(5000 + lateness, 5000);
        }
        playout
    }

    fn close_ticks(playout: &mut PlayoutTarget, ticks: u32) {
        for _ in 0..ticks {
            playout.end_tick(1, Some(10), Some(11), ResolutionSource::Real);
        }
    }

    #[test]
    fn playout_record_is_absent_until_the_stream_first_resolves() {
        let mut queues = HostCommandQueues::new();
        assert!(queues.take_playout_record(CLIENT).is_none(), "no stream");
        assert!(queues.ingest_at(CLIENT, &command(1000), 0));
        queues.resolve_tick(CLIENT).expect("buildup withholds");
        assert!(
            queues.take_playout_record(CLIENT).is_none(),
            "the buildup withhold resolves no tick yet"
        );
        assert!(queues.ingest_at(CLIENT, &command(1001), 1));
        queues.resolve_tick(CLIENT).expect("first real");
        assert!(queues.take_playout_record(CLIENT).is_some());
    }

    // The floor is today's standing depth: the latch disarms at two pending,
    // the same tick consumes one, and a clean stream then holds one buffered.
    #[test]
    fn clean_stream_holds_the_floor_depth_and_target() {
        let mut queues = HostCommandQueues::new();
        clean_stream(&mut queues, CLIENT, 0, 120);
        let record = queues.take_playout_record(CLIENT).expect("resolved stream");
        assert_depth(record.depth_ticks, (INPUT_BUFFER_TARGET - 1) as f32);
        assert_depth(record.depth_ticks, f32::from(INPUT_PLAYOUT_TARGET_FLOOR));
        assert_eq!(record.target, INPUT_PLAYOUT_TARGET_FLOOR);
        let diagnostics = queues.playout_diagnostics(CLIENT).unwrap();
        assert_eq!(diagnostics.jitter_ticks, 0);
        assert_eq!(diagnostics.held_ticks, 0);
        assert_eq!(diagnostics.trims, 0);
    }

    #[test]
    fn playout_record_means_depth_over_ticks_since_the_previous_record() {
        let mut queues = HostCommandQueues::new();
        let next = clean_stream(&mut queues, CLIENT, 0, 10);
        queues.take_playout_record(CLIENT).expect("first record");

        // Two commands on one tick, then one, then none twice: after-consume
        // depths 2, 2, 1, 0.
        assert!(queues.ingest_at(CLIENT, &command(1000 + next), next));
        assert!(queues.ingest_at(CLIENT, &command(1001 + next), next));
        queues.resolve_tick(CLIENT).unwrap();
        assert!(queues.ingest_at(CLIENT, &command(1002 + next), next + 1));
        queues.resolve_tick(CLIENT).unwrap();
        queues.resolve_tick(CLIENT).unwrap();
        queues.resolve_tick(CLIENT).unwrap();
        assert_eq!(pending_len(&queues, CLIENT), 0);
        let record = queues.take_playout_record(CLIENT).unwrap();
        assert_depth(record.depth_ticks, 1.25);

        // No host tick since: the latest depth repeats.
        let record = queues.take_playout_record(CLIENT).unwrap();
        assert_depth(record.depth_ticks, 0.0);
    }

    #[test]
    fn jitter_raises_the_target_at_once() {
        let mut playout = target_with_lateness(&[0, 5], LATENESS_WINDOW);
        close_ticks(&mut playout, 1);
        assert_eq!(playout.diagnostics().jitter_ticks, 5);
        assert_eq!(playout.target, 5);
    }

    // p99 tolerates five late outliers in 512 and no more.
    #[test]
    fn jitter_statistic_is_p99_above_the_baseline() {
        let mut pattern = vec![3; LATENESS_WINDOW];
        for late in pattern.iter_mut().skip(100).step_by(50).take(5) {
            *late = 9;
        }
        let mut playout = target_with_lateness(&pattern, LATENESS_WINDOW);
        close_ticks(&mut playout, 1);
        assert_eq!(playout.diagnostics().jitter_ticks, 0);

        pattern[400] = 9;
        let mut playout = target_with_lateness(&pattern, LATENESS_WINDOW);
        close_ticks(&mut playout, 1);
        assert_eq!(playout.diagnostics().jitter_ticks, 6);
    }

    /// Alternating 0/`late` jitter on a lateness that moves by `drift` ticks
    /// every `period` arrivals, over the whole window.
    fn drifting_target(late: u32, drift: i32, period: usize) -> PlayoutTarget {
        let mut playout = PlayoutTarget::default();
        let mut base: i32 = 100;
        for index in 0..LATENESS_WINDOW {
            if index > 0 && index % period == 0 {
                base += drift;
            }
            let jitter = if index % 2 == 0 { 0 } else { late as i32 };
            playout.note_lateness((5000 + base + jitter) as u32, 5000);
        }
        close_ticks(&mut playout, 1);
        playout
    }

    // A client the lead controller speeds up sends earlier and earlier, so its
    // lateness falls across the window. The plain window spread would count
    // that fall as jitter; the statistic counts only the 2-tick jitter. Here
    // the fall is the band's edge rate, 3 ticks a second, 25 ticks in all.
    #[test]
    fn jitter_statistic_ignores_a_controller_speed_up() {
        let playout = drifting_target(2, -1, 20);
        assert_eq!(playout.diagnostics().jitter_ticks, 2);
        assert_eq!(playout.target, 2);
    }

    // A slowed client's lateness rises: a one-tick depth error's drift, 0.6
    // ticks a second, shows by at most the second's drift over the jitter.
    #[test]
    fn jitter_statistic_bounds_a_controller_slow_down_to_one_seconds_drift() {
        let playout = drifting_target(2, 1, 100);
        assert_eq!(playout.diagnostics().jitter_ticks, 3);
        let still = drifting_target(2, 0, 100);
        assert_eq!(still.diagnostics().jitter_ticks, 2);
    }

    #[test]
    fn target_falls_at_most_one_tick_per_sixty_host_ticks() {
        let mut playout = target_with_lateness(&[0, 5], LATENESS_WINDOW);
        close_ticks(&mut playout, 1);
        assert_eq!(playout.target, 5);
        // Jitter drops to none in one step: the whole window refills clean.
        for _ in 0..LATENESS_WINDOW {
            playout.note_lateness(7000, 7000);
        }
        for expected in (1..5).rev() {
            close_ticks(&mut playout, TARGET_FALL_TICKS - 1);
            assert_eq!(playout.target, expected + 1, "holds for 59 ticks");
            close_ticks(&mut playout, 1);
            assert_eq!(playout.target, expected, "falls on the 60th");
        }
        close_ticks(&mut playout, 10 * TARGET_FALL_TICKS);
        assert_eq!(playout.target, INPUT_PLAYOUT_TARGET_FLOOR);
    }

    #[test]
    fn target_is_clamped_to_the_ceiling() {
        let mut playout = target_with_lateness(&[0, 40], LATENESS_WINDOW);
        close_ticks(&mut playout, 1);
        assert_eq!(playout.target, INPUT_PLAYOUT_TARGET_CEILING);
        assert_eq!(
            playout.diagnostics().jitter_ticks,
            u32::from(INPUT_PLAYOUT_TARGET_CEILING)
        );
    }

    #[test]
    fn jitter_statistic_holds_across_the_lateness_wrap() {
        let mut playout = PlayoutTarget::default();
        for index in 0..LATENESS_WINDOW as u32 {
            let late: u32 = if index.is_multiple_of(2) { 0 } else { 3 };
            // The server tick crosses the u32 wrap against client tick 0, so
            // lateness alternates between u32::MAX and 2.
            playout.note_lateness(late.wrapping_sub(1), 0);
        }
        close_ticks(&mut playout, 1);
        assert_eq!(playout.diagnostics().jitter_ticks, 3);
    }

    // At the floor the trigger and the kept depth are today's:
    // `pending > INPUT_BUFFER_MAX` before the consume, keep `INPUT_BUFFER_TARGET`.
    #[test]
    fn trim_at_the_floor_reproduces_the_fixed_trim() {
        let playout = PlayoutTarget::default();
        for pending in 0..=INPUT_BUFFER_MAX {
            assert_eq!(playout.trim_keep(pending), None, "{pending} pending");
        }
        assert_eq!(
            playout.trim_keep(INPUT_BUFFER_MAX + 1),
            Some(INPUT_BUFFER_TARGET)
        );
        assert_eq!(playout.trim_keep(64), Some(INPUT_BUFFER_TARGET));
    }

    // At the ceiling a held depth plus one half-rate client frame never trims.
    // The last assertion only shows that a pending count of ceiling + 1 does not
    // trim with the target one below the ceiling.
    #[test]
    fn trim_spares_the_held_ceiling_depth_plus_a_half_rate_frame() {
        let mut playout = target_with_lateness(&[0, 40], LATENESS_WINDOW);
        close_ticks(&mut playout, 1);
        let ceiling = usize::from(INPUT_PLAYOUT_TARGET_CEILING);
        // After-consume depth ceiling + 2 is ceiling + 3 pending before it.
        assert_eq!(playout.trim_keep(ceiling + 3), None);
        assert_eq!(playout.trim_keep(ceiling + TRIM_MARGIN_TICKS + 1), None);
        assert_eq!(
            playout.trim_keep(ceiling + TRIM_MARGIN_TICKS + 2),
            Some(INPUT_BUFFER_TARGET),
            "a trim leaves the floor after the consume"
        );

        playout.target = INPUT_PLAYOUT_TARGET_CEILING - 1;
        assert_eq!(playout.trim_keep(ceiling + 1), None);
    }

    // Queue-level: the same backlog trims at the floor and is held at the
    // ceiling.
    #[test]
    fn backlog_of_held_depth_plus_two_trims_only_at_the_floor() {
        for (late, expect_trim) in [(None, true), (Some(40), false)] {
            let mut queues = HostCommandQueues::new();
            let next = match late {
                None => clean_stream(&mut queues, CLIENT, 0, 20),
                Some(late) => jittered_stream(&mut queues, CLIENT, 0, 20, late),
            };
            let target = queues.playout_diagnostics(CLIENT).unwrap().target;
            assert_eq!(
                target,
                if expect_trim {
                    INPUT_PLAYOUT_TARGET_FLOOR
                } else {
                    INPUT_PLAYOUT_TARGET_CEILING
                }
            );
            // Bring pending to ceiling + 3 before the consume: the held
            // ceiling depth plus one half-rate frame of two commands.
            let first = 1000 + next;
            let already = pending_len(&queues, CLIENT);
            let extra = usize::from(INPUT_PLAYOUT_TARGET_CEILING) + 3 - already;
            for offset in 0..extra as u32 {
                // Early arrivals: no later than the stream's own lateness.
                assert!(queues.ingest_at(CLIENT, &command(first + offset), next));
            }
            queues.resolve_tick(CLIENT).unwrap();
            let diagnostics = queues.playout_diagnostics(CLIENT).unwrap();
            if expect_trim {
                assert_eq!(diagnostics.trims, 1);
                assert_eq!(pending_len(&queues, CLIENT), INPUT_BUFFER_TARGET - 1);
            } else {
                assert_eq!(diagnostics.trims, 0);
                assert_eq!(
                    pending_len(&queues, CLIENT),
                    usize::from(INPUT_PLAYOUT_TARGET_CEILING) + 2
                );
            }
        }
    }

    #[test]
    fn two_clients_keep_independent_targets() {
        let mut queues = HostCommandQueues::new();
        let mut next = 0;
        for _ in 0..4 {
            let from = next;
            jittered_stream(&mut queues, CLIENT, from, 30, 3);
            next = clean_stream(&mut queues, OTHER, from, 30);
        }
        assert_eq!(queues.playout_diagnostics(CLIENT).unwrap().target, 3);
        assert_eq!(
            queues.playout_diagnostics(OTHER).unwrap().target,
            INPUT_PLAYOUT_TARGET_FLOOR
        );

        // Raising one client's jitter raises only its target, never past the ceiling.
        jittered_stream(&mut queues, CLIENT, next, 30, 40);
        clean_stream(&mut queues, OTHER, next, 30);
        assert_eq!(
            queues.playout_diagnostics(CLIENT).unwrap().target,
            INPUT_PLAYOUT_TARGET_CEILING
        );
        assert_eq!(
            queues.playout_diagnostics(OTHER).unwrap().target,
            INPUT_PLAYOUT_TARGET_FLOOR
        );
        assert_eq!(
            queues.take_playout_record(CLIENT).unwrap().target,
            INPUT_PLAYOUT_TARGET_CEILING
        );
        assert_eq!(
            queues.take_playout_record(OTHER).unwrap().target,
            INPUT_PLAYOUT_TARGET_FLOOR
        );
    }

    #[test]
    fn removing_a_client_restarts_its_playout() {
        let mut queues = HostCommandQueues::new();
        jittered_stream(&mut queues, CLIENT, 0, 30, 40);
        assert_eq!(
            queues.playout_diagnostics(CLIENT).unwrap().target,
            INPUT_PLAYOUT_TARGET_CEILING
        );
        queues.remove_client(CLIENT);
        assert!(queues.take_playout_record(CLIENT).is_none());
        clean_stream(&mut queues, CLIENT, 100, 10);
        assert_eq!(
            queues.playout_diagnostics(CLIENT).unwrap().target,
            INPUT_PLAYOUT_TARGET_FLOOR
        );
    }

    #[test]
    fn held_and_yield_ticks_count_cursor_freezes_and_hole_advances() {
        let mut queues = HostCommandQueues::new();
        let next = clean_stream(&mut queues, CLIENT, 0, 10);
        // Drain the standing command, then one tick with nothing buffered:
        // the cursor freezes at the frontier.
        queues.resolve_tick(CLIENT).unwrap();
        queues.resolve_tick(CLIENT).unwrap();
        assert_eq!(queues.playout_diagnostics(CLIENT).unwrap().held_ticks, 1);

        // The awaited tick is lost but a newer one is buffered: the cursor
        // yields past the hole.
        let cursor = queues.resolved_cursor(CLIENT).unwrap();
        assert!(queues.ingest_at(CLIENT, &command(cursor + 2), next));
        queues.resolve_tick(CLIENT).unwrap();
        let diagnostics = queues.playout_diagnostics(CLIENT).unwrap();
        assert_eq!(diagnostics.held_ticks, 1);
        assert_eq!(diagnostics.yield_ticks, 1);
    }

    #[test]
    fn trim_counts_dropped_commands_and_restarts_the_lateness_window() {
        let mut queues = HostCommandQueues::new();
        let next = jittered_stream(&mut queues, CLIENT, 0, 20, 3);
        assert_eq!(queues.playout_diagnostics(CLIENT).unwrap().jitter_ticks, 3);
        // A stall's backlog: 20 commands land at once.
        let first = 1000 + next;
        for offset in 0..20 {
            assert!(queues.ingest_at(CLIENT, &command(first + offset), next + 20));
        }
        let before = pending_len(&queues, CLIENT);
        queues.resolve_tick(CLIENT).unwrap();
        let diagnostics = queues.playout_diagnostics(CLIENT).unwrap();
        assert_eq!(diagnostics.trims, 1);
        let keep = INPUT_BUFFER_TARGET;
        assert_eq!(diagnostics.trimmed_commands, (before - keep) as u64);
        assert_eq!(pending_len(&queues, CLIENT), keep - 1);
        assert_eq!(diagnostics.jitter_ticks, 0, "the stall's arrivals are gone");
        assert_eq!(
            diagnostics.target, INPUT_PLAYOUT_TARGET_FLOOR,
            "the target restarts at the floor the trim left"
        );
    }
}
