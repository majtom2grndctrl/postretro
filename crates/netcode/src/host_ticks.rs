// The host's tick counters against the stamp its snapshots carry.
// See: context/lib/networking.md §Time sync
//
// Three host clocks name one fixed tick differently. For the tick that runs
// while the host's counter reads `C`:
//
// | Clock | Value |
// |---|---|
// | In-tick counter: a tick being simulated, a recorded client-pawn pose | `C` |
// | Counter after the tick ([`crate::complete_host_fixed_tick`]); what the host seat presents ([`crate::host_presented_client_pawn_state_tick`]) | `C + 1` |
// | Snapshot stamp: `server_tick`, and so a client's render and state ticks | `C + 2` |
//
// Everything a peer compares with a presented tick is in the stamp unit. A host
// seat converts what it presents. A client draws remote bodies at a stamp already,
// but its meter clock reads as the host's counter does, so what it draws of its own
// pawn on that clock is converted the same way.

/// The stamp of the snapshot that first carries the state of the fixed tick
/// running while the host's counter reads `in_tick_counter`.
pub fn stamp_of_running_tick(in_tick_counter: u32) -> u32 {
    stamp_of_completed_ticks(in_tick_counter.wrapping_add(1))
}

/// The stamp of a snapshot serialized while the counter, already advanced past
/// its newest fixed tick, reads `completed_counter`.
pub fn stamp_of_completed_ticks(completed_counter: u32) -> u32 {
    completed_counter.wrapping_add(1)
}

/// The stamp of the state a host seat shows when its presented tick reads
/// `host_presented_tick`: the seat's own value is one lower.
pub fn stamp_of_host_presented_tick(host_presented_tick: f64) -> f64 {
    host_presented_tick + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpolation::RemoteInterpolationBuffer;
    use crate::{
        MovementOwners, NetworkIdAllocator, complete_host_fixed_tick, host_present_client_pawns,
        host_presented_client_pawn_state_tick, host_presented_client_pawn_tick,
        host_record_client_pawn_poses,
    };
    use postretro_entities::{EntityRegistry, Transform};

    // The state of the tick that ran at counter 100 leaves in the snapshot
    // serialized once the real tick completion has advanced the counter.
    #[test]
    fn a_running_ticks_stamp_is_the_one_its_snapshot_carries() {
        let mut counter = 100;
        let running = stamp_of_running_tick(counter);
        complete_host_fixed_tick(&mut counter, &mut false);
        assert_eq!(running, 102);
        assert_eq!(stamp_of_completed_ticks(counter), running);
        assert_eq!(stamp_of_running_tick(u32::MAX), 1, "the counter wraps");
    }

    // Each recorded pose holds the stamp a snapshot of it carries; what the
    // host seat then draws must convert to the stamp it reads off the pose.
    #[test]
    fn the_host_seats_presented_tick_converts_to_the_stamp_of_the_state_it_shows() {
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let pawn = registry.spawn(Transform::default());
        owners.set(pawn, 7);
        allocator.stamp(pawn);
        let mut counter = 100;
        for _ in 0..6 {
            let mut pose = Transform::default();
            pose.position.x = stamp_of_running_tick(counter) as f32;
            registry.set_component(pawn, pose).unwrap();
            host_record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &Default::default(),
                counter,
            );
            complete_host_fixed_tick(&mut counter, &mut false);
        }
        host_present_client_pawns(&buffer, &owners, &allocator, &mut registry, counter, 0.0);
        let drawn = registry
            .get_component::<Transform>(pawn)
            .unwrap()
            .position
            .x;
        for presented in [
            host_presented_client_pawn_tick(counter, 0.0),
            host_presented_client_pawn_state_tick(&buffer, &allocator, pawn, counter, 0.0).unwrap(),
        ] {
            assert_eq!(stamp_of_host_presented_tick(presented), f64::from(drawn));
        }
    }
}
