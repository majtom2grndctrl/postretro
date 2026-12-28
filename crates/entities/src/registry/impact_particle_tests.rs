use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_foundation::defense::{DamageTypeDeclaration, DefenseVocabulary};
use postretro_foundation::{
    ImpactParticleRequest, ImpactShot, ImpactTarget, MAX_PENDING_IMPACT_PARTICLE_REQUESTS,
};

use super::*;

fn request(index: usize) -> ImpactParticleRequest {
    ImpactParticleRequest {
        point: Vec3::new(index as f32, 2.0, 3.0),
        normal: Vec3::Y,
        direction: Vec3::NEG_Y,
        radius: 0.0,
        target: ImpactTarget::World,
        mover: None,
        shot: ImpactShot::default(),
        tick: 0,
        order: index as u32,
        age_secs: 0.0,
    }
}

fn overflow(registry: &mut EntityRegistry) {
    for index in 0..=MAX_PENDING_IMPACT_PARTICLE_REQUESTS {
        registry.push_impact_particle_request(request(index));
    }
}

#[test]
fn a_stalled_frames_hits_all_queue_in_order_and_the_queue_keeps_its_storage() {
    // Nine players, 15 ticks, 32 pellets a shot.
    const STALLED_FRAME_HITS: usize = 9 * 15 * 32;
    let mut registry = EntityRegistry::new();
    let mut drained = Vec::new();
    for index in 0..STALLED_FRAME_HITS {
        registry.push_impact_particle_request(request(index));
    }
    registry.drain_impact_particle_requests_into(&mut drained);
    assert_eq!(drained.len(), STALLED_FRAME_HITS);
    assert_eq!(registry.impacts.dropped, 0);
    for (index, actual) in drained.iter().enumerate() {
        assert_eq!(*actual, request(index));
    }
    let capacities = (registry.impacts.requests.capacity(), drained.capacity());
    for index in 0..STALLED_FRAME_HITS {
        registry.push_impact_particle_request(request(index));
    }
    registry.drain_impact_particle_requests_into(&mut drained);
    assert_eq!(
        (registry.impacts.requests.capacity(), drained.capacity()),
        capacities
    );
    registry.drain_impact_particle_requests_into(&mut drained);
    assert!(drained.is_empty());
    assert!(registry.slots.is_empty(), "intake consumes no entity slots");
}

#[test]
fn impact_overflow_warning_throttles_and_resets_on_level_clear() {
    let logs = postretro_test_log_capture::LogCapture::start();
    let warnings = || {
        logs.records()
            .into_iter()
            .filter(|record| {
                record.level == log::Level::Warn
                    && record
                        .message
                        .contains("impact particle request queue full; dropped 1 bursts")
            })
            .count()
    };
    let mut registry = EntityRegistry::new();
    let mut drained = Vec::new();
    let start = Instant::now();
    overflow(&mut registry);
    registry.drain_impact_particle_requests_at(&mut drained, start);
    assert_eq!(drained.len(), MAX_PENDING_IMPACT_PARTICLE_REQUESTS);
    assert_eq!(registry.impacts.last_warning, Some(start));
    assert_eq!(warnings(), 1);
    assert_eq!(registry.impacts.dropped, 0);
    overflow(&mut registry);
    registry.drain_impact_particle_requests_at(&mut drained, start + Duration::from_millis(999));
    assert_eq!(registry.impacts.last_warning, Some(start));
    assert_eq!(registry.impacts.dropped, 1);
    assert_eq!(warnings(), 1);
    registry.drain_impact_particle_requests_at(&mut drained, start + Duration::from_secs(1));
    assert_eq!(
        registry.impacts.last_warning,
        Some(start + Duration::from_secs(1))
    );
    assert_eq!(warnings(), 2);
    assert_eq!(registry.impacts.dropped, 0);
    registry.clear_for_level_unload();
    overflow(&mut registry);
    let early_next_level = start + Duration::from_millis(1001);
    registry.drain_impact_particle_requests_at(&mut drained, early_next_level);
    assert_eq!(registry.impacts.last_warning, Some(early_next_level));
    assert_eq!(warnings(), 3);
    assert_eq!(registry.impacts.dropped, 0);
}

#[test]
fn level_clear_discards_impact_intake_and_pending_overflow() {
    let mut registry = EntityRegistry::new();
    overflow(&mut registry);
    let capacity = registry.impacts.requests.capacity();
    registry.clear_for_level_unload();
    let mut drained = vec![request(999)];
    registry.drain_impact_particle_requests_into(&mut drained);
    assert!(drained.is_empty());
    assert_eq!(registry.impacts.dropped, 0);
    assert_eq!(registry.impacts.last_warning, None);
    assert_eq!(registry.impacts.requests.capacity(), capacity);
}

#[test]
fn presentation_transport_visit_never_observes_impact_intake() {
    let mut registry = EntityRegistry::new();
    registry.push_impact_particle_request(request(1));
    registry.visit_unrouted_presentation_spawns(|_| panic!("local impact reached transport"));
    assert!(registry.take_presentation_spawns().is_empty());
    let mut drained = Vec::new();
    registry.drain_impact_particle_requests_into(&mut drained);
    assert_eq!(drained, [request(1)]);
}

#[test]
fn throws_count_within_their_tick_and_start_over_on_the_next() {
    let mut registry = EntityRegistry::new();
    let first = registry.advance_host_tick();
    assert_eq!(registry.next_throw_stamp(), (first, 0));
    assert_eq!(registry.next_throw_stamp(), (first, 1));
    let second = registry.advance_host_tick();
    assert_eq!(registry.next_throw_stamp(), (second, 0));
}

#[test]
fn a_repeated_name_is_shared_rather_than_copied() {
    let mut registry = EntityRegistry::new();
    let first = registry.intern_name("shotgun");
    let again = registry.intern_name("shotgun");
    assert!(Arc::ptr_eq(&first, &again));
}

#[test]
fn a_display_copy_goes_by_its_host_bodys_name_until_it_despawns() {
    let mut registry = EntityRegistry::new();
    let copy = registry.spawn(Transform::default());
    assert_eq!(registry.body_name(copy), None);
    registry.set_replicated_body_name(copy, "grunt");
    assert_eq!(registry.body_name(copy).as_deref(), Some("grunt"));
    registry.despawn(copy).unwrap();
    assert_eq!(registry.body_name(copy), None);
    registry.set_replicated_body_name(copy, "grunt");
    assert_eq!(registry.body_name(copy), None, "a stale id names nothing");
}

#[test]
fn an_untyped_hit_deals_the_mods_default_type() {
    let declared = |name: &str| DamageTypeDeclaration {
        name: name.into(),
        matrix: Default::default(),
    };
    let mut registry = EntityRegistry::new();
    assert_eq!(registry.dealt_damage_type_name(None), None);
    registry.set_defense_vocabulary(Arc::new(DefenseVocabulary {
        damage_types: vec![declared("kinetic"), declared("shock")],
        default_damage_type: Some(0),
        ..Default::default()
    }));
    let name = |registry: &mut EntityRegistry, index| registry.dealt_damage_type_name(index);
    assert_eq!(name(&mut registry, None).as_deref(), Some("kinetic"));
    assert_eq!(name(&mut registry, Some(1)).as_deref(), Some("shock"));
}
