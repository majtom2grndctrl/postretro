// Test rig: a pawn that swings, over a weapon machine that really runs its strikes, on
// marked clips a second long. It draws both views of it and the motion under them.
// See: context/lib/testing_guide.md

use std::sync::Arc;

use glam::{Mat4, Vec3};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::ActionLayer;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::QuickMeleeChoice;
use postretro_entities::{
    DataRegistry, EntityId, EntityRegistry, EntityTypeDescriptor, WeaponEmission,
};
use postretro_foundation::{AttackModeNumbers, WeaponClipAction, WeaponDescriptor};
use postretro_model::ModelHandle;
use postretro_model::clip_events::ClipEvent;
use postretro_model::gltf_loader::SocketBinding;
use postretro_model::skeleton::{AnimationClip, Joint, Skeleton};
use serde_json::{Value, json};

use super::machine_test_fixtures::{BODY, MARKS, MachineRig, Press, TICK, state_of};
use crate::scripting_systems::hit_zones::ModelHitZones;
use crate::viewmodel::asset::{DrawnViewmodel, drawn_viewmodels};
use crate::viewmodel::motion::layer::ViewmodelMotion;
use crate::viewmodel::motion::offset::ViewmodelOffset;
use crate::viewmodel::motion::{FrameClock, FrameInputs};
use crate::viewmodel::test_support::weapon_viewmodel_descriptor;

pub(crate) const BLADE_VIEW: &str = "models/blade_view.glb";
pub(crate) const AXE_VIEW: &str = "models/axe_view.glb";
pub(crate) const KNIFE_VIEW: &str = "models/knife_view.glb";
pub(crate) const RIFLE_VIEW: &str = "models/rifle_view.glb";

/// Every clip of the body and of each viewmodel here, after the body's `stand`.
const MOVES: [&str; 16] = [
    "blade_idle",
    "high",
    "low",
    "slash",
    "chop",
    "rise",
    "axe_idle",
    "broad",
    "narrow",
    "cleave",
    "hack",
    "knife_idle",
    "stab",
    "rifle_rest",
    "rifle_shot",
    "rifle_load",
];

/// Ticks each strike's swing runs, at speed 1.
pub(crate) const SLASH: u32 = 24;
pub(crate) const CHOP: u32 = 36;
pub(crate) const RISE: u32 = 21;
pub(crate) const STAB: u32 = 12;
/// The blade recovers 42 ticks after a start in its high stance, 30 in its low one, and
/// a press from 15 ticks after a slash's start goes on to the chop.
pub(crate) const HIGH_RECOVERY: u32 = 42;
pub(crate) const SLASH_CHAINS: u32 = 15;

/// Clips the name of each of [`MOVES`], each a second long with every mark.
pub(crate) fn moves_model(sockets: &[(&str, SocketBinding)]) -> ModelHitZones {
    let clip = |name: &str| AnimationClip {
        name: name.to_owned(),
        duration: 1.0,
        events: MARKS
            .iter()
            .map(|&(mark, time)| ClipEvent {
                name: mark.to_owned(),
                time,
                end: None,
            })
            .collect(),
        ..AnimationClip::default()
    };
    let joint = Joint {
        parent: None,
        inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: Default::default(),
    };
    let clips: Vec<_> = std::iter::once("stand").chain(MOVES).map(clip).collect();
    ModelHitZones::for_test(
        Arc::new(Skeleton {
            joints: vec![joint],
        }),
        Arc::new(clips),
        Vec::new(),
        sockets
            .iter()
            .map(|(name, bone)| ((*name).to_owned(), bone.clone()))
            .collect(),
        None,
        Vec::new(),
        Default::default(),
    )
}

/// What `layer` shows of a [`moves_model`], or fades into.
pub(crate) fn moving(layer: &ActionLayer) -> Clip {
    let shown = layer.blend()?.to()?;
    Some((MOVES[shown.clip_index - 1], shown.time))
}

/// The entry of `clip` in a view, with its marks sounding.
fn view(clip: &str) -> Value {
    let sound = |mark: &str| json!({ "sound": format!("{clip}.{mark}") });
    json!({
        "clip": clip, "crossfadeMs": 0,
        "events": { "start": sound("start"), "end": sound("end") },
    })
}

/// The entry of `clip`'s state on a body, with its marks sounding.
fn body(clip: &str) -> Value {
    let sound = |mark: &str| json!({ "sound": format!("{clip}_{mark}") });
    json!({ "state": clip, "events": { "start": sound("start"), "end": sound("end") } })
}

/// A strike of `swing_ms`, shown by the clip and the state of its own name.
fn strike(name: &str, swing_ms: u32, window: (u32, u32)) -> Value {
    json!({
        "kind": "strike", "name": name, "arc": 90, "swingMs": swing_ms,
        "window": { "startMs": window.0, "endMs": window.1 },
        "view": view(name), "body": body(name),
    })
}

fn action(recovery_ms: u32, steps: &[Value]) -> Value {
    json!({ "trigger": "press", "recoveryMs": recovery_ms, "steps": steps })
}

fn pose(clip: &str) -> Value {
    json!({ "view": { "idle": view(clip) }, "body": { "idle": body(clip) } })
}

/// Metres a weapon makes way for a quick melee beside it.
const DIP: f32 = 0.25;

/// Kicks for each strike or shot that asks it, makes way for a quick melee, and
/// otherwise stands still.
fn kick_alone() -> Value {
    json!({
        "lowered": false, "vault": false, "lookLag": false, "landingKick": false,
        "reloadDip": false, "idleDrift": false,
        "quickMelee": { "positionFromCenter": { "up": -DIP } },
        "fireKick": { "positionFromCenter": { "forward": -0.05 }, "tension": 18.0 },
    })
}

/// A slash into a chop from the high stance, and a rise from the low one.
pub(crate) fn blade() -> Value {
    let mut slash = strike("slash", 400, (120, 200));
    slash["chain"] = json!({ "startMs": 250, "endMs": 650 });
    json!({
        "damage": 5, "range": 2.0, "resolution": "melee",
        "viewmodel": BLADE_VIEW, "clips": pose("blade_idle"),
        "primary": action(690, &[slash, strike("chop", 600, (250, 330))]),
        "modes": [
            { "name": "high", "clips": pose("high") },
            {
                "name": "low", "clips": pose("low"),
                "primary": action(490, &[strike("rise", 350, (90, 170))]),
            },
        ],
        "viewmodelMotion": kick_alone(),
        "lowerMs": 0, "raiseMs": 0,
    })
}

/// A second weapon of two stances, whose first has the place the blade's first has.
pub(crate) fn axe() -> Value {
    json!({
        "damage": 5, "range": 2.0, "resolution": "melee",
        "viewmodel": AXE_VIEW, "clips": pose("axe_idle"),
        "primary": action(690, &[strike("cleave", 500, (120, 200))]),
        "modes": [
            { "name": "broad", "clips": pose("broad") },
            {
                "name": "narrow", "clips": pose("narrow"),
                "primary": action(690, &[strike("hack", 300, (120, 200))]),
            },
        ],
        "viewmodelMotion": kick_alone(),
        "lowerMs": 0, "raiseMs": 0,
    })
}

pub(crate) fn knife() -> Value {
    json!({
        "damage": 5, "range": 2.0, "resolution": "melee",
        "viewmodel": KNIFE_VIEW, "clips": pose("knife_idle"),
        "primary": action(390, &[strike("stab", 200, (50, 100))]),
        "viewmodelMotion": kick_alone(),
        "placement": { "positionFromCenter": { "right": 0.4, "up": -0.3, "forward": 0.6 } },
    })
}

/// A gun whose clips are the actions of the five every weapon has.
pub(crate) fn rifle() -> Value {
    let clips = |entry: fn(&str) -> Value| {
        json!({
            "idle": entry("rifle_rest"), "fire": entry("rifle_shot"),
            "reload": entry("rifle_load"),
        })
    };
    json!({
        "damage": 5, "range": 20, "resolution": "hitscan",
        "viewmodel": RIFLE_VIEW, "clips": { "view": clips(view), "body": clips(body) },
        "primary": { "trigger": "press", "recoveryMs": 90, "steps": [{ "kind": "shot" }] },
        "ammo": {
            "resource": { "kind": "resource", "name": "rounds" },
            "magazine": 8, "reserve": 0, "reloadMs": 500,
        },
        "viewmodelMotion": kick_alone(),
        "lowerMs": 0, "raiseMs": 0,
    })
}

pub(crate) fn with(mut weapon: Value, edit: impl FnOnce(&mut Value)) -> Value {
    edit(&mut weapon);
    weapon
}

/// Take `key` out of the object `from`.
pub(crate) fn without(from: &mut Value, key: &str) {
    let removed = from.as_object_mut().unwrap().remove(key);
    assert!(removed.is_some(), "fixture: there is a `{key}`");
}

pub(crate) fn entity(name: &str, weapon: Value) -> EntityTypeDescriptor {
    let mut weapon: WeaponDescriptor = serde_json::from_value(weapon).expect("a weapon parses");
    AttackModeNumbers::default().stamp(&mut weapon);
    let mut entity = weapon_viewmodel_descriptor(name, None, None);
    entity.weapon = Some(weapon.validate().expect("a weapon validates"));
    entity
}

/// Give the player's body a state for each clip of [`moves_model`], cutting to it.
pub(crate) fn teach_moves(player: &mut EntityTypeDescriptor) {
    let states = &mut player.mesh.as_mut().unwrap().animations;
    let like = states[state_of(WeaponClipAction::Fire)].clone();
    for clip in MOVES {
        let mut state = like.clone();
        state.clip = clip.to_owned();
        states.insert(clip.to_owned(), state);
    }
}

/// A clip, and how far through its second it is.
pub(crate) type Clip = Option<(&'static str, f32)>;

/// What one frame drew of the local pawn's weapon.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Frame {
    /// The viewmodel of the weapon in hand.
    pub(crate) model: Option<String>,
    pub(crate) view: Clip,
    /// How far the view's clip has faded in.
    pub(crate) weight: f32,
    pub(crate) body: Clip,
    /// Metres the motion under the clips pushes the viewmodel back.
    pub(crate) kick: f32,
    /// How far down it is to make way for a quick melee, 0..=1.
    pub(crate) down: f32,
    /// The quick-melee weapon drawn beside it.
    pub(crate) quick: Option<QuickFrame>,
    /// What the view's marks sound.
    pub(crate) sounds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct QuickFrame {
    pub(crate) model: String,
    pub(crate) view: Clip,
    pub(crate) kick: f32,
}

pub(crate) struct MeleeRig {
    pub(crate) rig: MachineRig,
    motion: ViewmodelMotion,
    events: Vec<WeaponEmission>,
    ticks: u32,
}

impl MeleeRig {
    /// A pawn with `hand` in its slots, the first in hand, and `quick` for quick melee.
    pub(crate) fn new(hand: &[(&str, Value)], quick: Option<(&str, Value)>) -> Self {
        let weapons = hand.iter().chain(&quick);
        let weapons = weapons.map(|(name, weapon)| entity(name, weapon.clone()));
        let rig = MachineRig::with_views(weapons.collect());
        let mut rig = Self {
            rig,
            motion: ViewmodelMotion::default(),
            events: Vec::new(),
            ticks: 0,
        };
        for path in [BODY, BLADE_VIEW, AXE_VIEW, KNIFE_VIEW, RIFLE_VIEW] {
            let store = &mut rig.rig.store;
            store.insert_for_test(ModelHandle::from(path), moves_model(&[]));
        }
        rig.rig.reload_mod(|entities| {
            let player = entities.iter_mut().find(|entity| entity.mesh.is_some());
            let player = player.unwrap();
            teach_moves(player);
            let inventory = player.inventory.as_mut().unwrap();
            inventory.loadout.truncate(hand.len());
            inventory.quick_melee = match &quick {
                Some((name, _)) => QuickMeleeChoice::Weapon((*name).to_owned()),
                None => QuickMeleeChoice::Off,
            };
        });
        if quick.is_some() {
            let mut registry = rig.rig.ctx.registry.borrow_mut();
            let pawn = rig.rig.pawn;
            let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
            inventory.own_quick_melee = inventory.wieldables[hand.len()].take();
            registry.set_component(pawn, inventory).unwrap();
        }
        rig
    }

    pub(crate) fn blade() -> Self {
        Self::new(&[("blade", blade())], None)
    }

    /// The rifle in hand and `knife` for quick melee.
    pub(crate) fn quick(knife: Value) -> Self {
        Self::new(&[("rifle", rifle())], Some(("knife", knife)))
    }

    pub(crate) fn tick(&mut self, press: Press) {
        self.rig.tick(press);
        self.events.extend_from_slice(&self.rig.weapon_events);
        self.ticks += 1;
    }

    /// [`Self::tick`], which `actions` observes in place of the rig's own.
    #[cfg(all(feature = "observability", feature = "capture"))]
    pub(crate) fn tick_for_others(&mut self, press: Press, actions: &mut super::WeaponActions) {
        std::mem::swap(&mut self.rig.actions, actions);
        self.tick(press);
        std::mem::swap(&mut self.rig.actions, actions);
    }

    pub(crate) fn tick_for(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick(Press::Nothing);
        }
    }

    /// The weapon in slot `at`, or past the slots the quick-melee one.
    pub(crate) fn weapon(&self, at: usize) -> WeaponComponent {
        let registry = self.rig.ctx.registry.borrow();
        let weapon = self.rig.weapons[at];
        let component = registry.get_component::<WeaponComponent>(weapon);
        component.unwrap().clone()
    }

    /// The weapons the view draws, and where each one stands to the right: the one in
    /// hand, then the quick-melee one.
    pub(crate) fn drawn_weapons(&self) -> [Option<(EntityId, f32)>; 2] {
        let registry = self.rig.ctx.registry.borrow();
        let content = self.rig.ctx.data_registry.borrow();
        let drawn = drawn_now(&self.rig, &registry, &content);
        drawn.map(|drawn| drawn.map(|drawn| (drawn.seed, drawn.placement.offset.right)))
    }

    /// The frame `alpha` of a tick after the latest one, in the frame loop's order.
    pub(crate) fn frame(&mut self, alpha: f32) -> Frame {
        let clock = FrameClock {
            tick_dt: TICK,
            ticks: std::mem::take(&mut self.ticks),
            alpha,
            frame_dt: TICK,
        };
        self.rig.present(clock, false);
        let body = self.rig.layer_on(self.rig.pawn);
        let registry = self.rig.ctx.registry.borrow();
        let content = self.rig.ctx.data_registry.borrow();
        let actions = &self.rig.actions;
        self.motion.advance(
            &registry,
            &content,
            FrameInputs {
                weapon_events: &self.events,
                resolved_clips: actions.view_clips(),
                swing: actions.swing_in_view(),
                ..FrameInputs::quiet(Some(self.rig.pawn), clock)
            },
        );
        self.events.clear();
        let [drawn, quick] = drawn_now(&self.rig, &registry, &content);
        let at = |offset: ViewmodelOffset| {
            let pushed = offset.apply(Mat4::IDENTITY);
            pushed.transform_point3(Vec3::ZERO)
        };
        let layer = drawn.as_ref().map(|drawn| actions.view_layer(drawn.seed));
        let layer = layer.unwrap_or_default();
        let pushed = at(self.motion.offset());
        Frame {
            model: drawn.map(|drawn| drawn.model.to_string()),
            view: moving(&layer),
            weight: layer.blend().map_or(0.0, |blend| blend.weight()),
            body: moving(&body),
            kick: pushed.z,
            down: -pushed.y / DIP,
            quick: quick.map(|quick| QuickFrame {
                model: quick.model.to_string(),
                view: moving(&actions.view_layer(quick.seed)),
                kick: at(self.motion.quick_offset()).z,
            }),
            sounds: actions
                .view_sounds()
                .map(|(_, sound)| sound.to_owned())
                .collect(),
        }
    }

    /// Tick with `press`, then for `ticks` in all, with a frame on each one's instant.
    pub(crate) fn play(&mut self, press: Press, ticks: u32) -> Vec<Frame> {
        (0..ticks)
            .map(|tick| {
                self.tick(if tick == 0 { press } else { Press::Nothing });
                self.frame(0.0)
            })
            .collect()
    }
}

fn drawn_now<'a>(
    rig: &MachineRig,
    registry: &'a EntityRegistry,
    content: &'a DataRegistry,
) -> [Option<DrawnViewmodel<'a>>; 2] {
    let quick = rig.actions.swing_in_view().quick;
    let quick = quick.map(|quick| quick.weapon);
    drawn_viewmodels(registry, rig.pawn, content, None, quick)
}

/// Whether `clip` shows `name`, `ticks` into a swing or an action of `of`.
pub(crate) fn at_tick(clip: Clip, name: &str, ticks: f32, of: u32) -> bool {
    clip.is_some_and(|(shown, time)| shown == name && (time - ticks / of as f32).abs() < 1.0e-3)
}
