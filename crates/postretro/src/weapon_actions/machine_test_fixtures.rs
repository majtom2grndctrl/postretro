// Test rig: the local pawn's body and first-person weapon over a weapon machine that
// really reloads, fires and switches, on marked clips a second long.
// See: context/lib/testing_guide.md

use std::convert::Infallible;
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use postretro_entities::components::animation::DEFAULT_CROSSFADE_MS;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::{
    ActionBlend, ActionLayer, AnimationState, InterruptPolicy, MeshComponent,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::data_descriptors::{InventoryDescriptor, MeshDescriptor};
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    AmmoReserve, DescriptorProvenance, EntityId, EntityTypeDescriptor, ScriptCtx, Transform,
    WeaponEmission,
};
use postretro_foundation::{
    ActivationInput, ActivationRelease, ActivationToken, AmmoResource, BodyClipEntry,
    BodyClipEvent, PlayerMovementComponent, ReloadStyle, ViewClipEntry, ViewClipEvent,
    WeaponClipAction, WeaponClipSet, WeaponClips, WeaponDescriptor,
};
use postretro_model::ModelHandle;
use postretro_model::clip_events::ClipEvent;
use postretro_model::skeleton::{AnimationClip, Joint, Skeleton};
use postretro_physics::collision::CollisionWorld;
use postretro_physics::movement::MovementInput;

use super::{HostAnswers, HostView, TickOutcome, WeaponActions};
use crate::scripting::builtins::net_descriptor::materialize_net_mesh_presentation;
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
use crate::sim;
use crate::sound_events::ReloadReading;
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::test_support::weapon_viewmodel_descriptor;
use crate::weapon::FireButtonState;
use crate::weapon::held_charge::running_charge;
use crate::weapon::mode_selection::AttackModeSelectorInput;

pub(super) const TICK: f32 = 1.0 / 60.0;
pub(super) const TICK_MS: f32 = 1000.0 / 60.0;
pub(super) const PLAYER: &str = "player";
pub(crate) const BODY: &str = "models/body.glb";
pub(crate) const VIEW: &str = "models/view.glb";
const ROUNDS: &str = "rounds";
const MAGAZINE: u32 = 8;

/// The body's states: each names the action it is for, and its clip.
pub(crate) const STATES: [(&str, WeaponClipAction); 5] = [
    ("rifle_idle", WeaponClipAction::Idle),
    ("rifle_fire", WeaponClipAction::Fire),
    ("rifle_reload", WeaponClipAction::Reload),
    ("rifle_draw", WeaponClipAction::Draw),
    ("rifle_put_away", WeaponClipAction::PutAway),
];

/// Every body clip's marks, in clip order.
pub(super) const MARKS: [(&str, f32); 4] =
    [("start", 0.0), ("early", 0.3), ("late", 0.9), ("end", 1.0)];

pub(super) fn state_of(action: WeaponClipAction) -> &'static str {
    let named = STATES.iter().find(|(_, of)| *of == action);
    named.expect("every action has a state").0
}

/// A clip for each state, after one that no weapon plays. Each is a second long but
/// `fire`, which is `fire_s`.
pub(crate) fn body_model(fire_s: f32) -> ModelHitZones {
    let clip = |name: &str| AnimationClip {
        name: name.to_owned(),
        duration: if name == "rifle_fire" { fire_s } else { 1.0 },
        events: MARKS
            .iter()
            .map(|&(mark, time)| ClipEvent {
                name: mark.to_owned(),
                time,
                end: None,
            })
            .filter(|event| name != "rifle_fire" || event.time <= fire_s)
            .collect(),
        ..AnimationClip::default()
    };
    let clips = std::iter::once(clip("stand"))
        .chain(STATES.iter().map(|(state, _)| clip(state)))
        .collect::<Vec<_>>();
    model(Default::default(), clips)
}

/// The body's clips on a viewmodel of one joint.
pub(crate) fn view_model(fire_s: f32) -> ModelHitZones {
    let joint = Joint {
        parent: None,
        inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: Default::default(),
    };
    let clips = body_model(fire_s).clips.to_vec();
    let skeleton = Skeleton {
        joints: vec![joint],
    };
    model(skeleton, clips)
}

fn model(skeleton: Skeleton, clips: Vec<AnimationClip>) -> ModelHitZones {
    ModelHitZones::for_test(
        Arc::new(skeleton),
        Arc::new(clips),
        Vec::new(),
        Default::default(),
        None,
        Vec::new(),
        Default::default(),
    )
}

fn state(clip: &str, crossfade_ms: f32) -> AnimationState {
    AnimationState {
        clip: clip.to_owned(),
        looping: false,
        crossfade_ms,
        interrupt: InterruptPolicy::Smooth,
        travel_speed: None,
        max_playback_rate: None,
        scale_with_speed: true,
        playback_rate: None,
        clip_index: None,
        glow: None,
    }
}

/// A player whose body declares every state, and starts with `loadout`.
pub(crate) fn player_descriptor(loadout: &[&str]) -> EntityTypeDescriptor {
    let mut player = weapon_viewmodel_descriptor(PLAYER, None, None);
    player.weapon = None;
    player.movement = Some(crate::tests::minimal_player_descriptor());
    player.inventory = Some(InventoryDescriptor {
        quick_melee: Default::default(),
        loadout: loadout.iter().map(|&name| name.to_owned()).collect(),
        slots: None,
        when_full: Default::default(),
    });
    let action_states = STATES.map(|(name, _)| (name.to_owned(), state(name, 0.0)));
    player.mesh = Some(MeshDescriptor {
        model: BODY.to_owned(),
        shadow_only: false,
        attachments: Default::default(),
        shadow_bias_scale: 1.0,
        animations: action_states
            .into_iter()
            .chain([("stand".to_owned(), state("stand", DEFAULT_CROSSFADE_MS))])
            .collect(),
        default_state: Some("stand".to_owned()),
        locomotion: None,
        mounts: None,
        glow: None,
    });
    player
}

/// `actions` played on the body, each hearing every mark.
pub(crate) fn body_clips(actions: &[WeaponClipAction]) -> WeaponClips {
    let entry = |action: WeaponClipAction| {
        actions.contains(&action).then(|| BodyClipEntry {
            state: state_of(action).to_owned(),
            events: MARKS
                .iter()
                .map(|(mark, _)| {
                    let sound = format!("{}_{mark}", action.key());
                    ((*mark).to_owned(), BodyClipEvent { sound })
                })
                .collect(),
        })
    };
    let mut clips = WeaponClips::default();
    clips.body.idle = entry(WeaponClipAction::Idle);
    clips.body.fire = entry(WeaponClipAction::Fire);
    clips.body.reload = entry(WeaponClipAction::Reload);
    clips.body.draw = entry(WeaponClipAction::Draw);
    clips.body.put_away = entry(WeaponClipAction::PutAway);
    clips
}

/// A weapon with an entry for each of `actions`, edited by `edit`.
pub(crate) fn weapon(
    name: &str,
    actions: &[WeaponClipAction],
    edit: impl FnOnce(&mut WeaponDescriptor),
) -> EntityTypeDescriptor {
    let mut entity = weapon_viewmodel_descriptor(name, None, None);
    let weapon = entity.weapon.as_mut().unwrap();
    weapon.clips = Some(body_clips(actions));
    edit(weapon);
    entity
}

/// Author in the view what `weapon` plays on the body, each clip fading in over
/// `crossfade_ms` and each mark sounding as `action.mark`.
pub(super) fn mirror_in_view(weapon: &mut EntityTypeDescriptor, crossfade_ms: f32) {
    let weapon = weapon.weapon.as_mut().unwrap();
    let Some(clips) = &mut weapon.clips else {
        return;
    };
    let entry = |action: WeaponClipAction| {
        clips
            .body
            .get(action)
            .map(|_| view_entry(action, crossfade_ms))
    };
    let view = WeaponClipSet::try_from_entries(|action| Ok::<_, Infallible>(entry(action)));
    clips.view = view.unwrap();
    weapon.viewmodel = Some(VIEW.to_owned());
}

/// `action`'s clip, each mark sounding as `action.mark`.
pub(crate) fn view_entry(action: WeaponClipAction, crossfade_ms: f32) -> ViewClipEntry {
    let event = |mark: &str| ViewClipEvent {
        sound: Some(format!("{}.{mark}", action.key())),
        emits: None,
    };
    ViewClipEntry {
        clip: state_of(action).to_owned(),
        crossfade_ms: Some(crossfade_ms),
        events: MARKS
            .iter()
            .map(|(mark, _)| ((*mark).to_owned(), event(mark)))
            .collect(),
    }
}

pub(super) fn reloading(style: ReloadStyle, reload_ms: u32) -> Option<AmmoResource> {
    Some(AmmoResource {
        resource: AmmoResource::resource_handle(ROUNDS),
        magazine: Some(MAGAZINE),
        cost_per_shot: 1,
        reserve: 0,
        reload_ms: Some(reload_ms),
        reload_style: Some(style),
    })
}

/// What the local player holds down or presses for one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Press {
    Nothing,
    Reload,
    Fire,
    /// Fire held since an earlier tick.
    HoldFire,
    /// Let go of a charge.
    Release,
    Secondary,
    Quick,
    /// Go to the weapon's next attack mode.
    NextMode,
    Select(usize),
}

/// What one frame put on the local body, or on the first-person weapon.
#[derive(Debug)]
pub(super) struct Shown {
    pub(super) layer: ActionLayer,
    /// `action.mark`, in the order fired.
    pub(super) fired: Vec<String>,
}

impl Shown {
    pub(super) fn blend(&self) -> Option<ActionBlend> {
        self.layer.blend()
    }

    /// The action shown, or faded into, and how far through its second-long clip.
    pub(super) fn action(&self) -> Option<(WeaponClipAction, f32)> {
        let clip = self.blend()?.to()?;
        Some((STATES[clip.clip_index - 1].1, clip.time))
    }
}

pub(crate) struct MachineRig {
    pub(crate) ctx: ScriptCtx,
    pub(crate) store: HitZoneStore,
    pub(super) actions: WeaponActions,
    pub(crate) pawn: EntityId,
    pub(crate) weapons: Vec<EntityId>,
    /// Shots that left the local weapon.
    pub(super) shots: u32,
    /// What the latest tick's weapons did, their reloads included.
    pub(super) weapon_events: Vec<WeaponEmission>,
    /// Whether the view is authored as the body is.
    mirrored: bool,
    world: CollisionWorld,
    ticks: u32,
}

impl MachineRig {
    /// A pawn holding `weapons`, the first in hand, before its first tick. Each
    /// plays in the view what it plays on the body, and every [`frame`](Self::frame)
    /// checks that both do.
    pub(super) fn new(mut weapons: Vec<EntityTypeDescriptor>) -> Self {
        for weapon in &mut weapons {
            mirror_in_view(weapon, 0.0);
        }
        Self::authored(weapons, true)
    }

    /// [`new`](Self::new) over weapons that author their views themselves.
    pub(super) fn with_views(weapons: Vec<EntityTypeDescriptor>) -> Self {
        Self::authored(weapons, false)
    }

    fn authored(weapons: Vec<EntityTypeDescriptor>, mirrored: bool) -> Self {
        let names: Vec<String> = weapons
            .iter()
            .map(|weapon| weapon.canonical_name.clone().unwrap())
            .collect();
        let loadout: Vec<&str> = names.iter().map(String::as_str).collect();
        let ctx = ScriptCtx::new();
        let mut entities = weapons;
        entities.push(player_descriptor(&loadout));
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(entities);
        let mut rig = Self {
            store: HitZoneStore::new(),
            actions: WeaponActions::default(),
            pawn: EntityId::from_raw(0),
            weapons: Vec::new(),
            shots: 0,
            weapon_events: Vec::new(),
            mirrored,
            world: floor(),
            ticks: 0,
            ctx,
        };
        rig.load_models(1.0);
        rig.pawn = rig.spawn_pawn();
        rig.weapons = names.iter().map(|name| rig.spawn_weapon(name)).collect();
        rig.hold(&rig.weapons);
        rig
    }

    /// Run the real machine over what `ctx` and `store` already hold.
    pub(super) fn over(ctx: ScriptCtx, store: HitZoneStore, pawn: EntityId) -> Self {
        Self {
            ctx,
            store,
            actions: WeaponActions::default(),
            pawn,
            weapons: Vec::new(),
            shots: 0,
            weapon_events: Vec::new(),
            mirrored: false,
            world: floor(),
            ticks: 0,
        }
    }

    /// Give the body and the viewmodel a `fire` clip this long.
    pub(super) fn load_models(&mut self, fire_s: f32) {
        let models = [(BODY, body_model(fire_s)), (VIEW, view_model(fire_s))];
        for (path, model) in models {
            self.store.insert_for_test(ModelHandle::from(path), model);
        }
    }

    pub(super) fn spawn_pawn(&self) -> EntityId {
        let content = self.ctx.data_registry.borrow();
        let mut registry = self.ctx.registry.borrow_mut();
        let movement = crate::tests::minimal_player_descriptor();
        let height = movement.capsule.half_height + movement.capsule.radius;
        let pawn = registry.spawn(Transform {
            position: Vec3::Y * height,
            ..Transform::default()
        });
        let movement = PlayerMovementComponent::from_descriptor(&movement);
        registry.set_component(pawn, movement).unwrap();
        assert!(materialize_net_mesh_presentation(
            PLAYER,
            &content.entities,
            &mut registry,
            pawn,
            None
        ));
        let mut reserve = AmmoReserve::new();
        reserve.credit(ROUNDS, 100);
        registry.set_component(pawn, reserve).unwrap();
        registry
            .set_component(pawn, provenance(PLAYER, DescriptorSpawnPath::PlayerSpawn))
            .unwrap();
        pawn
    }

    fn spawn_weapon(&self, name: &str) -> EntityId {
        let content = self.ctx.data_registry.borrow();
        let mut entities = content.entities.iter();
        let descriptor = entities.find(|entity| entity.canonical_name.as_deref() == Some(name));
        let weapon = WeaponComponent::from_descriptor(descriptor.unwrap().weapon.as_ref().unwrap());
        let mut registry = self.ctx.registry.borrow_mut();
        let entity = registry.spawn(Transform::default());
        registry.set_component(entity, weapon).unwrap();
        registry
            .set_component(entity, provenance(name, DescriptorSpawnPath::DefaultWeapon))
            .unwrap();
        entity
    }

    fn hold(&self, weapons: &[EntityId]) {
        let mut inventory = Inventory::default();
        for (slot, &weapon) in weapons.iter().enumerate() {
            inventory.wieldables[slot] = Some(weapon);
        }
        let mut registry = self.ctx.registry.borrow_mut();
        registry.set_component(self.pawn, inventory).unwrap();
        registry.mark_local_player_pawn(self.pawn).unwrap();
    }

    /// The charge of the weapon in hand, or else of the quick-melee one.
    fn held_charge(&self) -> ActivationToken {
        let registry = self.ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(self.pawn).unwrap();
        let weapons = [inventory.active_wieldable(), inventory.quick_melee()];
        let mut charges = weapons.into_iter().flatten().filter_map(|weapon| {
            let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
            running_charge(weapon)
        });
        charges.next().expect("a charge is held").token
    }

    pub(crate) fn edit_weapon(&self, slot: usize, edit: impl FnOnce(&mut WeaponComponent)) {
        let mut registry = self.ctx.registry.borrow_mut();
        let weapon = self.weapons[slot];
        let mut live = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        edit(&mut live);
        registry.set_component(weapon, live).unwrap();
    }

    /// Give the state `action` plays this crossfade, as a level would load it.
    pub(super) fn set_crossfade(&self, action: WeaponClipAction, crossfade_ms: f32) {
        self.reload_mod(|entities| {
            let player = entities.iter_mut().find(|entity| entity.mesh.is_some());
            let states = &mut player.unwrap().mesh.as_mut().unwrap().animations;
            states.get_mut(state_of(action)).unwrap().crossfade_ms = crossfade_ms;
        });
    }

    /// Edit the live descriptors, the weapons' first, as a reload of the mod commits
    /// them.
    pub(super) fn reload_mod(&self, edit: impl FnOnce(&mut [EntityTypeDescriptor])) {
        let mut content = self.ctx.data_registry.borrow_mut();
        let mut entities = content.entities.clone();
        edit(&mut entities);
        content.replace_entity_types(entities);
    }

    pub(super) fn reload_at_speed(&self, reload: f32) {
        let speeds = WeaponSpeedComponent {
            descriptor: None,
            switch: 1.0,
            reload,
            attack: 1.0,
        };
        let mut registry = self.ctx.registry.borrow_mut();
        registry.set_component(self.pawn, speeds).unwrap();
    }

    /// One authoritative tick, observed as the frame loop does.
    pub(super) fn tick(&mut self, press: Press) {
        let button = |pressed, active| FireButtonState { pressed, active };
        let firing = matches!(press, Press::Fire | Press::HoldFire);
        let release = (press == Press::Release).then(|| ActivationRelease {
            token: self.held_charge(),
            release_tick: self.ticks,
        });
        let command = sim::SimCommand {
            quick_button: button(press == Press::Quick, press == Press::Quick),
            attack_mode_selector: AttackModeSelectorInput {
                next: u8::from(press == Press::NextMode),
                ..Default::default()
            },
            attack_mode_press: None,
            assist_held: false,
            input_tick: self.ticks,
            movement: MovementInput {
                wish_dir: Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
            },
            fire_button: button(press == Press::Fire, firing),
            secondary_button: button(press == Press::Secondary, press == Press::Secondary),
            activation: ActivationInput {
                release,
                ..Default::default()
            },
            reload: press == Press::Reload,
            firing_slot: 0,
            select_slot: match press {
                Press::Select(slot) => Some(slot),
                _ => None,
            },
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        let events = sim::simulate_tick(
            self.ctx.registry.clone(),
            &self.world,
            &self.store,
            None,
            postretro_collision::EnvironmentView::level_only(-20.32),
            None,
            0.0,
            &mut Default::default(),
            postretro_ai::tick_runner!(&mut postretro_ai::AiRuntime::new()),
            &[],
            &mut Default::default(),
            &[],
            &command,
            |_| sim::PostMovementCommand {
                aim_origin: Vec3::Y,
                aim_direction: Vec3::X,
            },
            TICK,
            None,
            |_| {},
        );
        self.shots += events.weapon.iter().filter(|event| event.is_shot()).count() as u32;
        self.observe(&TickOutcome {
            weapon_events: &events.weapon,
            reloads: &events.reload_deliveries,
            accepted_switch: events.accepted_switch,
            shot_weapon: events.local_shot_weapon,
            ..TickOutcome::default()
        });
        self.weapon_events = events.weapon;
        self.weapon_events.extend(events.reload);
        self.ticks += 1;
    }

    pub(super) fn observe(&mut self, outcome: &TickOutcome<'_>) {
        let registry = self.ctx.registry.borrow();
        self.actions.observe_tick(
            &registry,
            &self.ctx.data_registry.borrow(),
            &self.store,
            crate::followed_player_pawn(&registry),
            TICK,
            *outcome,
        );
    }

    pub(super) fn tick_for(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick(Press::Nothing);
        }
    }

    /// What the first-person weapon shows and sounds since the last frame.
    pub(super) fn view(&self) -> Shown {
        let registry = self.ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(self.pawn).unwrap();
        let held = inventory.active_wieldable();
        Shown {
            layer: held.map_or_else(ActionLayer::default, |held| self.actions.view_layer(held)),
            fired: self
                .actions
                .view_sounds()
                .map(|(pawn, sound)| {
                    assert_eq!(pawn, self.pawn);
                    sound.to_owned()
                })
                .collect(),
        }
    }

    /// [`frame`](Self::frame), as the first-person weapon shows it.
    pub(super) fn view_frame(&mut self, alpha: f32) -> Shown {
        self.present_at(alpha);
        self.view()
    }

    /// The frame `alpha` of a tick after the latest one.
    pub(super) fn frame(&mut self, alpha: f32) -> Shown {
        let clock = self.clock(alpha);
        let mut fired = Vec::new();
        let content = self.ctx.data_registry.borrow();
        self.actions.links.sync(&content, &self.store);
        drop(content);
        self.actions.evaluate_local_body(clock, |event| {
            fired.push(format!(
                "{}.{}",
                event.action.weapon_clip().map_or("strike", |it| it.key()),
                event.event
            ));
        });
        self.present(clock, false);
        let shown = Shown {
            layer: self.layer_on(self.pawn),
            fired,
        };
        if self.mirrored {
            let view = self.view();
            assert_eq!(view.action(), shown.action(), "the view and the body");
            assert_eq!(view.fired, shown.fired, "the view and the body");
        }
        shown
    }

    pub(super) fn clock(&self, alpha: f32) -> FrameClock {
        FrameClock {
            tick_dt: TICK,
            ticks: 1,
            alpha,
            frame_dt: TICK,
        }
    }

    /// The frame `alpha` of a tick after the latest one, drawn alone.
    pub(super) fn present_at(&mut self, alpha: f32) {
        self.present(self.clock(alpha), false);
    }

    pub(super) fn present(&mut self, clock: FrameClock, connected_client: bool) {
        let pawn = crate::followed_player_pawn(&self.ctx.registry.borrow());
        let registry = self.ctx.registry.borrow();
        let (accepts, switches, starts) = Default::default();
        self.actions.present_view(
            &registry,
            &self.ctx.data_registry.borrow(),
            &self.store,
            pawn,
            connected_client.then_some(HostView {
                own: None,
                reading: ReloadReading::Absent,
                answers: HostAnswers {
                    accepts: &accepts,
                    switches: &switches,
                    starts: &starts,
                },
            }),
            clock,
        );
        drop(registry);
        self.actions.present(
            &mut self.ctx.registry.borrow_mut(),
            &self.ctx.data_registry.borrow(),
            &self.store,
            pawn,
            connected_client,
            clock,
        );
    }

    pub(super) fn layer_on(&self, entity: EntityId) -> ActionLayer {
        let registry = self.ctx.registry.borrow();
        let mesh = registry.get_component::<MeshComponent>(entity).unwrap();
        mesh.animation.as_ref().unwrap().action
    }

    /// Tick with `press`, then for `ticks` in all with a frame half way into each.
    /// Returns what each frame showed.
    pub(super) fn play(&mut self, press: Press, ticks: u32) -> Vec<Shown> {
        (0..ticks)
            .map(|tick| {
                self.tick(if tick == 0 { press } else { Press::Nothing });
                self.frame(0.5)
            })
            .collect()
    }
}

/// Everything `frames` fired, in order.
pub(super) fn fired(frames: &[Shown]) -> Vec<&str> {
    let fired = frames.iter().flat_map(|frame| &frame.fired);
    fired.map(String::as_str).collect()
}

pub(super) fn provenance(name: &str, spawn_path: DescriptorSpawnPath) -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: name.to_owned(),
        owned_components: Default::default(),
        map_overrides: Default::default(),
        spawn_path,
    }
}

fn floor() -> CollisionWorld {
    let corner = |x, z| Vec3::new(x, 0.0, z);
    CollisionWorld::from_triangles_for_test(
        vec![
            corner(-50.0, -50.0),
            corner(50.0, -50.0),
            corner(50.0, 50.0),
            corner(-50.0, 50.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    )
}
