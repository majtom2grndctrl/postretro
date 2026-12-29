//! A guarded load's first pools: priced, held back while they do not fit, made
//! once room exists, and let go of with the load.
//! See: context/lib/rendering_pipeline.md §3 (Per-load sets), §4 (Seam windows)

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_format::level_load_cost::{LevelLoadCost, LevelModels};
use postretro_level_format::pool_window_cost::WindowRoleBytes;
use postretro_level_loader::{LightType, MapLight};
use postretro_model::gltf_loader::LoadedModel;
use postretro_render_cpu::texture_prep::{PreparedModelMaterials, prepare_model_materials};

use super::*;
use crate::render::fit_guard::{GuardedPools, LoadBytes, LoadPrice};
use crate::render::gpu_create::{GpuCreate, metered};
use crate::render::gpu_test_harness::live_label_bytes;
use crate::render::level_build::tests::{
    LegacyFixture, MODEL, dev_root, legacy_fixture, parsed_model, smoke_request,
};
use crate::render::level_load_price_tests::{UNPLACED_MODEL, legacy_price, legacy_price_with};
use crate::render::level_resource_set_tests::spot_light;
use crate::render::{LevelSetBuilder, ModelCacheOffer, ModelContentKey, PendingLevelSet};

/// A load beside the running level, parked, nothing queued yet.
struct Load {
    fixture: LegacyFixture,
    builder: LevelSetBuilder,
    pending: PendingLevelSet,
    set: LevelSetId,
}

impl Load {
    /// Unlit, so it asks for no shadow cache.
    fn begin(play: &mut Play) -> Self {
        let mut fixture = legacy_fixture(0x5A);
        fixture.lights.clear();
        Self::begin_with(play, fixture)
    }

    fn begin_with(play: &mut Play, fixture: LegacyFixture) -> Self {
        let renderer = &mut play.sets.renderer;
        let (builder, pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
        builder.park_assets();
        builder.park_geometry();
        let set = pending.id();
        renderer.guard_load_beside(set);
        Self {
            fixture,
            builder,
            pending,
            set,
        }
    }

    fn price(&self, play: &mut Play) -> LoadBytes {
        self.price_at(play, &legacy_price(&self.fixture))
    }

    fn price_at(&self, play: &mut Play, own: &LevelLoadCost) -> LoadBytes {
        // Its SH and lightmap do not stream: whole, and no pool beside them.
        let bytes = play.sets.renderer.load_bytes(LoadPrice {
            own,
            first_pools: WindowRoleBytes::default(),
            streams_lightmap: false,
            fog_pixel_scale: 1,
            draws_fluid: false,
        });
        play.sets.renderer.price_load_beside(self.set, bytes);
        bytes
    }

    fn queue(&self) {
        self.fixture.queue(&self.builder, true);
        self.builder.finish();
    }

    /// The level with a model its placements name and one they do not, which
    /// the shared cache is offered, and its price: all but its finish. No
    /// sprites: no price counts theirs.
    fn queue_with_unplaced(&self) -> LevelLoadCost {
        self.fixture.queue(&self.builder, false);
        let (model, materials) = prepared_model();
        self.builder.model(MODEL, model, materials);
        self.offer_unplaced();
        let handles = [MODEL, UNPLACED_MODEL].map(str::to_owned);
        legacy_price_with(&self.fixture, LevelModels::All(&handles))
    }

    fn offer_unplaced(&self) {
        let (model, materials) = prepared_model();
        let offer = ModelCacheOffer::new(ModelContentKey::new(0, [1; 32]), ());
        self.builder
            .offered_model(UNPLACED_MODEL, model, materials, offer);
    }

    /// Let go of what its price lets it, and wait for that.
    fn run_priced(&self, play: &mut Play) {
        play.frame();
        self.run_queued(play);
    }

    /// Wait for every part queued so far, a parked one excepted, and for the
    /// staging other threads drop, so no figure moves while a test reads it.
    fn run_queued(&self, play: &Play) {
        let upload = &play.sets.renderer.full().upload_thread;
        let job = upload.submit(|_| Ok(()));
        crate::render::upload_thread::tests::wait_for(job).expect("the upload thread is free");
        // The first gives surplus staging back, the second sees it freed.
        play.sets.settled_ledger();
        play.sets.settled_ledger();
    }

    fn received(&mut self, play: &mut Play) -> bool {
        match self.pending.try_take(&mut play.sets.renderer) {
            Some(built) => {
                assert_eq!(built.expect("the load builds"), self.set);
                true
            }
            None => false,
        }
    }
}

/// The fixture model and its materials, as prep hands them to a build.
fn prepared_model() -> (LoadedModel, PreparedModelMaterials) {
    let model = parsed_model();
    let materials = prepare_model_materials(&model.submeshes, &dev_root().join("cache"));
    (model, materials)
}

/// The running level alone.
fn alone(test: &str) -> Option<Play> {
    let mut play = Play::new(test)?;
    let other = play.sets.unpublished;
    assert!(play.sets.renderer.release_level_set(other));
    play.until("the other level leaves", |play| {
        play.sets.renderer.level_set_has_left(other)
    });
    Some(play)
}

/// The running level alone, in a pool with room to give up.
fn regrown_alone(test: &str) -> Option<Play> {
    let mut play = alone(test)?;
    let running = play.sets.published;
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    play.until("the regrow", |play| {
        let renderer = &mut play.sets.renderer;
        let end = renderer.take_lightmap_pool_resize_end(running, KIND);
        end.unwrap().is_some()
    });
    play.until("the old pool leaves", |play| play.retiring() == 0);
    Some(play)
}

impl Play {
    fn device_models(&self) -> u64 {
        let ledger = self.sets.renderer.device.ledger();
        ledger.bytes_of(Family::Models, Lifetime::Device)
    }

    fn set_bytes(&self, set: LevelSetId) -> u64 {
        let ledger = self.sets.renderer.device.ledger();
        ledger.lifetime_bytes(set.lifetime())
    }

    /// The part of [`Self::set_bytes`] no price counts.
    fn sprite_bytes(&self, set: LevelSetId) -> u64 {
        let ledger = self.sets.renderer.device.ledger();
        ledger.bytes_of(Family::Particles, set.lifetime())
    }

    /// What the parked load is weighed at: a target of it lets it start.
    fn weighed(&self) -> u64 {
        let projected = self.sets.renderer.projected_first_allocation();
        projected.expect("a priced load waits, all of it queued")
    }
}

// The load's pools wait for the room the running level's shrink makes on the
// upload thread. The load's parts are queued ahead of that shrink, so anything
// of the load's that waited in a job would never let it run.
#[test]
fn a_load_waits_parked_for_the_shrink_that_makes_its_room_and_then_builds() {
    let test = "a_load_waits_parked_for_the_shrink_that_makes_its_room_and_then_builds";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let running = play.sets.published;
    let mut load = Load::begin(&mut play);
    play.target(0);
    let price = load.price(&mut play);
    load.queue();
    load.run_priced(&mut play);
    let shrink = GuardedChange::lightmap(running);
    play.ask_lightmap(running, LightmapPoolResize::Shrink(1));
    play_on(&mut play, 2);
    // Room for the shrink's own peak. The fixture's level is small: priced
    // that much larger, it fits only in what the shrink then frees.
    let transient = play.waiting(shrink).unwrap().1;
    let target = play.settled() + transient;
    let larger = LoadBytes {
        total: price.total + transient,
        ..price
    };
    play.sets.renderer.price_load_beside(load.set, larger);
    let projected = |play: &Play| play.sets.renderer.projected_first_allocation().unwrap();
    assert!(projected(&play) > target);
    play.target(target);
    let over = play.until_over(shrink);
    assert!(over.peak_bytes <= target);

    let first = GuardedChange {
        set: load.set,
        pools: GuardedPools::First,
    };
    let mut received = false;
    play.until("the load builds", |play| {
        received |= load.received(play);
        received
    });
    let over = play.until_over(first);
    assert_eq!(over.cause, ChangeCause::FirstAllocation);
    assert!(over.projected_bytes <= target);
    assert!(
        over.peak_bytes + transient <= over.projected_bytes,
        "held {} of {} projected",
        over.peak_bytes,
        over.projected_bytes
    );
    assert!(play.releases.is_empty());
}

// A byte short, and with no price said, the pools are not made; given either,
// they are.
#[test]
fn a_loads_pools_wait_for_their_price_and_for_the_last_byte_of_room() {
    let test = "a_loads_pools_wait_for_their_price_and_for_the_last_byte_of_room";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let mut load = Load::begin(&mut play);
    let bytes = load.price(&mut play);
    play.target(u64::MAX);
    play_on(&mut play, 8);
    assert_eq!(
        play.sets.renderer.projected_first_allocation(),
        None,
        "its parts are to come"
    );

    // The same load, all of it queued, with no price said.
    play.sets.renderer.guard_load_beside(load.set);
    load.queue();
    load.run_queued(&play);
    play_on(&mut play, 8);
    assert!(!load.received(&mut play), "no price said");

    play.target(0);
    play.sets.renderer.price_load_beside(load.set, bytes);
    load.run_priced(&mut play);
    let exact = play.weighed();
    // All of the load, the part of its price it has made counted as held, and
    // the shared staging once.
    let made = play.set_bytes(load.set) - play.sprite_bytes(load.set);
    assert!(made > 0 && play.staging_to_come() > 0);
    assert_eq!(exact, play.settled() + bytes.total - made);
    play.target(exact - 1);
    play_on(&mut play, 8);
    assert_eq!(play.weighed(), exact);
    load.run_queued(&play);
    assert!(!load.received(&mut play), "a byte short");
    play.target(exact);
    play.until("the load builds", |play| load.received(play));
}

// A second load begun as the first is let go of waits until the first's bytes
// have left, however much room there is; and a cancelled load ends the guard.
#[test]
fn a_loads_pools_wait_until_the_load_it_replaces_has_left() {
    let test = "a_loads_pools_wait_until_the_load_it_replaces_has_left";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let gone = play.sets.unpublished;
    let hold = hold_bytes(&play, gone.lifetime());
    assert!(play.sets.renderer.release_level_set(gone));
    let mut load = Load::begin(&mut play);
    load.price(&mut play);
    load.queue();
    play_on(&mut play, 12);
    load.run_queued(&play);
    assert!(
        !load.received(&mut play),
        "the released level still holds bytes"
    );
    drop(hold);
    play.until("the load builds", |play| load.received(play));

    assert!(play.sets.renderer.release_level_set(load.set));
    drop(load);
    let cancelled = Load::begin(&mut play);
    cancelled.price(&mut play);
    cancelled.queue();
    play.target(0);
    play_on(&mut play, 8);
    assert!(play.sets.renderer.guards_residency());
    cancelled.builder.cancel();
    drop(cancelled);
    play.until("one level is left", |play| {
        !play.sets.renderer.guards_residency()
    });
}

// The running level goes while a load beside it still waits for room. Nothing
// is left to weigh its pools against, so it builds however little the target
// leaves, once the level's bytes have left and not before.
#[test]
fn a_load_still_parked_builds_unweighed_once_the_running_level_has_left() {
    let test = "a_load_still_parked_builds_unweighed_once_the_running_level_has_left";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let running = play.sets.published;
    play.target(0);
    let mut load = Load::begin(&mut play);
    load.price(&mut play);
    load.queue();
    play_on(&mut play, 12);
    load.run_queued(&play);
    assert!(!load.received(&mut play), "it waits for room");

    let hold = hold_bytes(&play, running.lifetime());
    assert!(play.sets.renderer.release_level_set(running));
    play_on(&mut play, 12);
    load.run_queued(&play);
    assert!(
        !load.received(&mut play),
        "the released level still holds bytes"
    );
    drop(hold);
    play.until("the load builds", |play| load.received(play));
    assert!(!play.sets.renderer.guards_residency());
    assert!(play.ended.is_empty() && play.releases.is_empty());
}

// The level beside is let go of for a growth, and another load begins before
// the growth could start. That one holds nothing, priced or not, so the growth
// starts beside it as it would alone, and nothing else is asked to leave.
#[test]
fn a_growth_that_still_waits_as_another_load_begins_starts_beside_it() {
    let test = "a_growth_that_still_waits_as_another_load_begins_starts_beside_it";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, gone) = (play.sets.published, play.sets.unpublished);
    play.target(0);
    play.lightmap_wants.push((running, 1));
    play.until("the first release", |play| play.releases.len() == 1);
    assert!(play.sets.renderer.release_level_set(gone));
    let load = Load::begin(&mut play);
    let own = load.queue_with_unplaced();
    let bytes = load.price_at(&mut play, &own);
    let models = play.device_models();
    let made = |play: &Play| play.set_bytes(load.set) + play.device_models() - models;
    let growth = GuardedChange::lightmap(running);
    play.until("the growth begins", |play| {
        load.run_queued(play);
        assert_eq!(made(play), 0, "beside a growth that waits");
        play.changing() == [growth]
    });
    play.until_over(growth);
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
    assert_eq!(play.releases.len(), 1, "the first load alone");
    load.run_priced(&mut play);
    assert_eq!(made(&play), bytes.parked);

    // A growth past that one asks for its release: it holds something now.
    play.lightmap_wants
        .extend([2, 3, 4].map(|block| (running, block)));
    play.until("the second release", |play| play.releases.len() == 2);
}

// What the price says its textures and models take is what they take, a model
// no placement names among them, so nothing it is weighed at moves as they
// upload. It never holds more than that.
#[test]
fn a_load_is_weighed_at_what_it_still_has_to_make_before_and_after_its_parts_upload() {
    let test = "a_load_is_weighed_at_what_it_still_has_to_make_before_and_after_its_parts_upload";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let models = play.device_models();
    let mut load = Load::begin(&mut play);
    let own = load.queue_with_unplaced();
    load.builder.finish();
    play.target(0);
    play_on(&mut play, 8);
    load.run_queued(&play);
    assert_eq!(play.set_bytes(load.set), 0, "unpriced, it makes nothing");
    assert_eq!(play.device_models(), models);

    let bytes = load.price_at(&mut play, &own);
    let before = play.weighed();
    assert_eq!(before, play.settled() + bytes.total);
    load.run_priced(&mut play);
    let offered = play.device_models() - models;
    let made = play.set_bytes(load.set) + offered;
    assert!(offered > 0, "the cache is offered one of the two");
    assert_eq!(made, bytes.parked, "no more and no less than its price");
    assert_eq!(play.weighed(), play.settled() + bytes.total - made);
    assert_eq!(play.weighed(), before);

    let first = GuardedChange {
        set: load.set,
        pools: GuardedPools::First,
    };
    play.target(before);
    play.until("the load builds", |play| load.received(play));
    let over = play.until_over(first);
    assert_eq!(over.projected_bytes, before);
    assert!(over.peak_bytes <= before && play.held() <= before);
}

// A model's upload that finds no staging block free makes one. Counted as the
// load's, that block would be missing from what the load has yet to make.
#[test]
fn the_staging_a_models_upload_makes_is_not_counted_as_the_loads() {
    let test = "the_staging_a_models_upload_makes_is_not_counted_as_the_loads";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let load = Load::begin(&mut play);
    load.builder.release_assets();
    let upload = &play.sets.renderer.full().upload_thread;
    let job = upload.submit(|context| {
        let done = context.device.poll(wgpu::PollType::wait_indefinitely());
        done.expect("the uploads before end");
        context.writes.release_staging();
        assert!(!context.writes.holds_staging());
        Ok(())
    });
    crate::render::upload_thread::tests::wait_for(job).expect("the thread drops its staging");
    load.run_queued(&play);
    let (models, to_come) = (play.device_models(), play.staging_to_come());

    load.offer_unplaced();
    load.run_queued(&play);
    assert!(play.staging_to_come() < to_come, "the upload made a block");
    let made = play.device_models() - models;
    assert!(made > 0, "the cache is offered the model");
    assert_eq!(load.builder.probe().device_model_bytes(), Some(made));
}

// Whoever weighs while a model is being made finds each of its bytes held or
// still to come, never both: the meter follows every buffer and texture.
#[test]
fn a_models_bytes_count_as_made_from_its_first_buffer() {
    let test = "a_models_bytes_count_as_made_from_its_first_buffer";
    let Some(play) = regrown_alone(test) else {
        return;
    };
    let models = play.device_models();
    let _models = postretro_memory::scope(Family::Models, Lifetime::Device);
    let made = Arc::new(AtomicU64::new(0));
    let buffers = metered(&made, || {
        [16, 32, 64].map(|size| {
            let buffer = play
                .sets
                .renderer
                .device
                .new_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage: wgpu::BufferUsages::VERTEX,
                    mapped_at_creation: false,
                });
            let held = play.device_models() - models;
            assert_eq!(made.load(Ordering::Acquire), held);
            buffer
        })
    });
    let _after = play
        .sets
        .renderer
        .device
        .new_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
    assert_eq!(made.load(Ordering::Acquire), 16 + 32 + 64);
    drop(buffers);
}

// Sprites are never parked and in no price. Counted as made, they would hide as
// many bytes of the textures and models still to come.
#[test]
fn a_loads_sprites_are_weighed_beside_its_price() {
    let test = "a_loads_sprites_are_weighed_beside_its_price";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    play.target(0);
    let load = Load::begin(&mut play);
    let own = load.queue_with_unplaced();
    load.builder.finish();
    let bytes = load.price_at(&mut play, &own);
    load.run_queued(&play);
    let unmade = play.weighed();
    assert_eq!(unmade, play.settled() + bytes.total);

    load.builder.smoke(smoke_request("proof", "smoke_puff"));
    load.run_queued(&play);
    let sprites = play.sprite_bytes(load.set);
    assert!(sprites > 0);
    assert_eq!(play.set_bytes(load.set), sprites, "the rest is parked");
    assert_eq!(play.weighed(), play.settled() + bytes.total);
    assert!(play.weighed() >= unmade + sprites);
}

// Only its own models are a load's: neither those of the load it replaces,
// still held as it begins, nor one the running level uploads meanwhile.
#[test]
fn a_load_is_weighed_without_the_models_another_level_holds() {
    let test = "a_load_is_weighed_without_the_models_another_level_holds";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let models = play.device_models();
    play.target(0);
    let replaced = Load::begin(&mut play);
    let own = replaced.queue_with_unplaced();
    replaced.price_at(&mut play, &own);
    replaced.run_priced(&mut play);
    let each = play.device_models() - models;
    assert!(each > 0);

    let load = Load::begin(&mut play);
    let gone = replaced.set;
    replaced.builder.cancel();
    drop(replaced);
    play.until("the first load leaves", |play| {
        play.sets.renderer.level_set_has_left(gone) && play.device_models() == models
    });
    let own = load.queue_with_unplaced();
    load.builder.finish();
    let bytes = load.price_at(&mut play, &own);
    load.run_priced(&mut play);
    let made = play.set_bytes(load.set) + each;
    assert_eq!(play.device_models(), models + each);
    let weighed = play.weighed();
    assert_eq!(weighed, play.settled() + bytes.total - made);

    let running = 4096;
    let _uploaded = hold_row(&play, Family::Models, Lifetime::Device, running);
    assert_eq!(play.weighed(), weighed + running);
}

// A growth let start before the load is priced was weighed without its
// textures and models: they wait, priced or not, until it is over.
#[test]
fn a_growth_needed_before_a_load_is_priced_is_over_before_its_parts_upload() {
    let test = "a_growth_needed_before_a_load_is_priced_is_over_before_its_parts_upload";
    let Some(mut play) = alone(test) else {
        return;
    };
    let running = play.sets.published;
    let growth = GuardedChange::lightmap(running);
    let models = play.device_models();
    let load = Load::begin(&mut play);
    // Not finished, its pools never wait for room.
    let own = load.queue_with_unplaced();
    let made = |play: &Play| play.set_bytes(load.set) + play.device_models() - models;
    play.target(0);
    play.lightmap_wants.push((running, 1));
    play.until("the growth begins", |play| play.changing() == [growth]);
    let bytes = load.price_at(&mut play, &own);
    while play.ended.is_empty() {
        load.run_queued(&play);
        assert_eq!(made(&play), 0, "beside a change weighed without it");
        play.frame();
    }
    let over = play.until_over(growth);
    assert!(over.peak_bytes <= over.projected_bytes);
    play.target(u64::MAX);
    load.run_priced(&mut play);
    assert_eq!(made(&play), bytes.parked);

    // The next is weighed with them.
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
    let resize = LightmapPoolResize::Regrow(play.pool_layers(running)[KIND] + 1);
    play.ask_lightmap(running, resize);
    let over = starts_at_the_last_byte(&mut play, growth, ChangeCause::Regrow);
    assert!(over.peak_bytes <= over.projected_bytes);
}

// Nothing weighs a parked load's textures and models, so every other change is
// weighed with what they have yet to take.
#[test]
fn a_change_is_weighed_with_what_a_parked_load_has_yet_to_make() {
    let test = "a_change_is_weighed_with_what_a_parked_load_has_yet_to_make";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let running = play.sets.published;
    let load = Load::begin(&mut play);
    let parked = load.price(&mut play).parked;
    assert!(parked > 0);
    let change = GuardedChange::lightmap(running);
    play.ask_lightmap(running, LightmapPoolResize::Shrink(1));
    play.target(0);
    play_on(&mut play, 12);
    let exact = play.settled() + play.waiting(change).unwrap().1 + parked;
    play.target(exact - 1);
    play_on(&mut play, 12);
    assert!(play.changing().is_empty());
    assert_eq!(
        play.settled() + play.waiting(change).unwrap().1 + parked,
        exact
    );
    play.target(exact);
    assert_eq!(play.until_over(change).projected_bytes, exact);
    drop(load);
}

// A level that streams none of its pools has nothing to resize, and one whose
// streaming declined no more: neither is waited for.
#[test]
fn a_level_with_no_pool_to_resize_holds_no_other_back() {
    let test = "a_level_with_no_pool_to_resize_holds_no_other_back";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, declined) = (play.sets.published, play.sets.unpublished);
    play.ask_lightmap(declined, LightmapPoolResize::Regrow(4));
    play.sets.renderer.drop_lightmap_batches(declined).unwrap();
    assert_eq!(play.waiting(GuardedChange::lightmap(declined)), None);
    let whole = play.whole_sh(running);
    let ask = ShPoolResize::Regrow(whole);
    play.sets.renderer.ask_sh_pool_resize(running, ask).unwrap();
    play.until("the regrow ends", |play| {
        play.sets.renderer.begin_streaming_drains();
        play.releases
            .extend(play.sets.renderer.weigh_residency_changes(false));
        play.ended.extend(play.sets.renderer.take_weighed_change());
        play.sets.drain_sh(running, false, &[]);
        play.sets.settled_ledger();
        !play.ended.is_empty()
    });
    assert_eq!(play.ended[0].change, GuardedChange::sh(running));
}

/// The world-depth caches levels at one shadow tier share.
const SHADOW_CACHES: [&str; 4] = [
    "Promoted Spot World Depth Cache",
    "Promoted Cube World Depth Cache",
    "Dynamic Spot World Depth Cache",
    "Dynamic Cube World Depth Cache",
];

// A load shares the running level's shadow tier, and a cache joins the tier
// with the first level whose lights ask for it. One the load would make is the
// device's, not the load's, so only its weighing can count it; one a level made
// before is held.
#[test]
fn a_load_is_weighed_with_the_shadow_caches_no_level_has_made() {
    let test = "a_load_is_weighed_with_the_shadow_caches_no_level_has_made";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    if !play.sets.renderer.cube_array_supported {
        eprintln!("skipping {test}: the adapter has no cube arrays");
        return;
    }
    let made = |play: &Play| {
        SHADOW_CACHES.map(|cache| {
            let device = &play.sets.renderer.device;
            live_label_bytes(device, Some(Lifetime::Device), &[cache])
        })
    };
    assert_eq!(made(&play), [0; 4], "the running level asks for none");

    let baked = MapLight {
        is_dynamic: false,
        ..spot_light()
    };
    let point = MapLight {
        light_type: LightType::Point,
        ..spot_light()
    };
    let every = vec![baked.clone(), spot_light(), point];
    for (lights, makes) in [
        (vec![baked], [true, true, false, false]),
        (every.clone(), [false, false, true, true]),
        (every, [false; 4]),
    ] {
        let before = made(&play);
        let mut fixture = legacy_fixture(0x5A);
        fixture.lights = lights;
        fixture.entity_shadow_lights = vec![0];
        let mut load = Load::begin_with(&mut play, fixture);
        let bytes = load.price(&mut play);
        load.queue();
        play.target(0);
        load.run_priced(&mut play);
        let own = play.set_bytes(load.set) - play.sprite_bytes(load.set);
        let exact = play.weighed();
        let shadows = exact - (play.settled() + bytes.total - own);

        play.target(exact - 1);
        play_on(&mut play, 8);
        load.run_queued(&play);
        assert!(!load.received(&mut play), "{makes:?}: a byte short");
        assert_eq!(made(&play), before);
        play.target(exact);
        play.until("the load builds", |play| load.received(play));
        let over = play.until_over(GuardedChange {
            set: load.set,
            pools: GuardedPools::First,
        });
        assert_eq!(over.projected_bytes, exact);
        assert!(over.peak_bytes <= exact, "{makes:?}: {over:?}");
        let after = made(&play);
        let gained = [0, 1, 2, 3].map(|cache| after[cache] - before[cache]);
        assert_eq!(gained.map(|bytes| bytes > 0), makes);
        assert_eq!(shadows, gained.iter().sum::<u64>());

        assert!(play.sets.renderer.release_level_set(load.set));
        let gone = load.set;
        drop(load);
        play.until("the load leaves", |play| {
            play.sets.renderer.level_set_has_left(gone)
        });
    }
}
