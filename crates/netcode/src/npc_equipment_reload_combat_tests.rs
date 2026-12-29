// A mode-only projectile makes a hitscan descriptor fireable yet immediately removable.
// See: context/lib/boot_sequence.md §6 · context/lib/entity_model.md §7c
use super::*;
use postretro_entities::components::health::Hitbox;

#[derive(Clone, Copy)]
struct CombatSpec {
    pistol: bool,
    visual: bool,
    equipment: bool,
    pistol_attack: bool,
    graph_wield: bool,
    extra_set: bool,
}
impl Default for CombatSpec {
    fn default() -> Self {
        Self {
            pistol: true,
            visual: false,
            equipment: true,
            pistol_attack: true,
            graph_wield: true,
            extra_set: false,
        }
    }
}
impl CombatSpec {
    fn source(self) -> String {
        let projectile = "{speed:20,radius:0.1,lifetimeMs:1000,visual:{body:{kind:'sprite',sprite:'fx/bolt.png'}}}";
        let base = "damage:0.01,range:100,resolution:'hitscan',lowerMs:200,raiseMs:100,primary:{trigger:'press',recoveryMs:0,steps:[{kind:'shot'}]},modes:[bolt]";
        let pistol_weapon = if self.visual {
            format!("{base},projectile:{projectile},resolution:'projectile'")
        } else {
            base.to_owned()
        };
        let equipment = if self.equipment {
            if self.extra_set {
                "equipment:[{set:kit},{set:added,weight:0}],"
            } else {
                "equipment:[{set:kit}],"
            }
        } else {
            ""
        };
        let pistol_registration = if self.pistol { "pistol," } else { "" };
        let pistol_activity = if self.pistol_attack {
            "pistolShot:{animation:'idle',motion:'hold',action:{attack:pistolShot}},"
        } else {
            ""
        };
        let pistol_row = if self.pistol_attack {
            "{to:'pistolShot',when:carries(pistol).and(state('gun').gt(0))},"
        } else {
            ""
        };
        let draw_activities = if self.graph_wield {
            "drawRifle:{animation:'draw',motion:'hold',action:{wield:rifle}},drawPistol:{animation:'draw',motion:'hold',action:{wield:pistol}},"
        } else {
            ""
        };
        let draw_rows = if self.graph_wield {
            "{to:'drawRifle',when:state('drawRifle').gt(0)},{to:'drawPistol',when:state('drawPistol').gt(0)},"
        } else {
            ""
        };
        let draw_transitions = if self.graph_wield {
            "drawRifle:[{to:'idle',when:wields(rifle)}],drawPistol:[{to:'idle',when:wields(pistol)}],"
        } else {
            ""
        };
        let pistol_transition = if self.pistol_attack {
            "pistolShot:[{to:'idle'}],"
        } else {
            ""
        };
        format!(
            r#"
const bolt=defineAttackMode('bolt',{{projectile:{projectile}}});
const rifle=defineEntity({{canonicalName:'rifle',components:{{weapon:{{{base}}}}}}});
const pistol=defineEntity({{canonicalName:'pistol',components:{{weapon:{{{pistol_weapon}}}}}}});
const cannon=defineEntity({{canonicalName:'cannon',components:{{weapon:{{{base}}}}}}});
const kit=defineEquipment('kit',{{weapons:[rifle,pistol,cannon],wield:pistol}});
const added=defineEquipment('added',{{weapons:[rifle,cannon]}});
const pistolShot=defineAttack('pistolShot',{{weapon:pistol,mode:bolt}});
const rifleShot=defineAttack('rifleShot',{{weapon:rifle,mode:bolt}});
const cannonShot=defineAttack('cannonShot',{{weapon:cannon,mode:bolt}});
const jab=defineAttack('jab',{{strike:defineStrike('jab',{{arc:360,reach:100,damage:0.01}}),cooldownMs:100}});
const grunt=defineEntity({{canonicalName:'grunt',components:{{health:{{max:100}},{equipment}
mesh:{{model:'{EXO_RIG}',animations:{{idle:{{clip:'idle',loop:true}},draw:{{clip:'draw'}}}},defaultState:'idle',mounts:[
{{item:rifle,attachments:{{hand_r:'{RIFLE_EXO}'}},holstered:{{back:'{SLING}'}}}},
{{item:pistol,attachments:{{hand_r:'{PISTOL_EXO}'}}}},{{item:cannon,muzzleSocket:'head'}}]}},
behavior:{{initial:'idle',moveSpeed:1,activities:{{idle:{{animation:'idle',motion:'hold'}},{pistol_activity}{draw_activities}
rifleShot:{{animation:'idle',motion:'hold',action:{{attack:rifleShot}}}},
cannonShot:{{animation:'idle',motion:'hold',action:{{attack:cannonShot}}}},jab:{{animation:'idle',motion:'hold',action:{{attack:jab}}}}}},
transitions:{{idle:[{draw_rows}{pistol_row}{{to:'rifleShot',when:state('gun').gt(0)}},{{to:'jab',when:state('jabs').gt(0)}},{{to:'cannonShot'}}],
{pistol_transition}{draw_transitions}rifleShot:[{{to:'idle'}}],cannonShot:[{{to:'idle'}}],jab:[{{to:'idle'}}]}}}}
}}}});
globalThis.__postretroModManifest=defineMod({{name:'Equipment reload combat',id:'equipment_reload_combat',version:'1',entities:[rifle,{pistol_registration}cannon,grunt]}});
"#
        )
    }
}
impl ReloadSession {
    fn combat(spec: CombatSpec) -> Self {
        let root = TempRoot::new();
        fs::write(root.0.join("start-script.js"), spec.source()).unwrap();
        Self::from_root(root)
    }
    fn reload_combat(&mut self, spec: CombatSpec) {
        fs::write(self.root.0.join("start-script.js"), spec.source()).unwrap();
        self.commit_written_source();
    }
    fn state(&mut self, id: EntityId, name: &str, value: f32) {
        self.sim
            .net
            .host
            .entity_state_mut(id)
            .unwrap()
            .set(name, value);
    }
    fn request(&mut self, id: EntityId, weapon: &str) {
        self.sim
            .net
            .host
            .queue_npc_equipment_request(NpcEquipmentRequest {
                subjects: vec![id],
                kind: NpcEquipmentRequestKind::Wield {
                    weapon: weapon.into(),
                },
            });
    }
    fn combat_actor(&mut self) -> EntityId {
        let id = self.spawn(Some("kit"));
        self.arm(id);
        self.expect_shot(id, "pistol", 90);
        self.receive();
        id
    }
    /// Bind the rig's clips to every spawned mesh, as the host does once a
    /// level's models load. An enemy whose own animation switches fail is not
    /// aiming, so it would never shoot.
    fn bind_rig(&mut self) {
        let clips = ["idle", "draw"].map(|name| postretro_model::ClipMetadata {
            name: name.into(),
            duration: 1.0,
        });
        let net = &mut self.sim.net;
        net.tables
            .insert_with_bounds(ModelHandle::from(EXO_RIG), &clips, Default::default());
        postretro_sim::sim::resolve_mesh_entity_bindings(&mut net.host, &net.tables, &net.store);
    }
    /// Always active with identity-zero decides, facing the pawn, `gun` set,
    /// then the pawn turns hostile.
    fn arm(&mut self, id: EntityId) {
        self.bind_rig();
        let mut brain = self
            .sim
            .net
            .host
            .get_component::<BrainComponent>(id)
            .unwrap()
            .clone();
        brain.always_active = AlwaysActive::On;
        brain.schedule_identity = Some(0);
        self.sim.net.host.set_component(id, brain).unwrap();
        self.sim
            .net
            .host
            .set_component(
                id,
                Transform {
                    position: Vec3::new(45.0, 1.21, 0.0),
                    rotation: Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2),
                    ..Default::default()
                },
            )
            .unwrap();
        self.state(id, "gun", 1.0);
        for _ in 0..120 {
            self.sim.step(false, false, None);
        }
        self.sim
            .net
            .host
            .entity_state_mut(self.sim.pawn)
            .unwrap()
            .set(
                postretro_foundation::FACTION_STATE_FIELD,
                postretro_entities::PLAYER_FACTION_INDEX,
            );
    }
    fn expect_shot(&mut self, id: EntityId, weapon: &str, ticks: usize) {
        for _ in 0..ticks {
            self.sim.step(false, false, None);
            if !self
                .sim
                .net
                .descriptors
                .iter()
                .any(|d| d.canonical_name.as_deref() == Some("pistol"))
            {
                assert!(self.sim.shots.iter().all(|(_, source)| source != "pistol"));
                let brain = self
                    .sim
                    .net
                    .host
                    .get_component::<BrainComponent>(id)
                    .unwrap();
                // Identity zero decides every fourth tick (15 Hz at the 60 Hz tick).
                if self.sim.tick.is_multiple_of(4) {
                    assert_ne!(
                        brain.state_name(),
                        Some("pistolShot"),
                        "a decide never re-enters the deleted attack's activity"
                    );
                }
            }
            if self
                .sim
                .shots
                .iter()
                .any(|(owner, source)| *owner == id && source == weapon)
            {
                return;
            }
        }
        panic!("no {weapon} shot in {ticks} real AI ticks");
    }
    fn phase(&self, id: EntityId) -> Option<NpcEquipmentSwitchPhase> {
        self.sim
            .net
            .host
            .npc_equipment(id)
            .unwrap()
            .switch()
            .map(|s| s.phase)
    }
    fn start_switch(&mut self, id: EntityId, weapon: &str, raise: bool) {
        self.request(id, weapon);
        self.sim.step(false, false, None);
        if raise {
            for _ in 0..20 {
                if self.phase(id) == Some(NpcEquipmentSwitchPhase::Raising) {
                    return;
                }
                self.sim.step(false, false, None);
            }
            panic!("switch never raised");
        }
        assert_eq!(self.phase(id), Some(NpcEquipmentSwitchPhase::Lowering));
    }
    fn assert_record(&mut self, id: EntityId, hand: &str) {
        // Force a normal pose record even when canonical equipment is unchanged.
        let mut transform = *self.sim.net.host.get_component::<Transform>(id).unwrap();
        transform.position.x += 0.001;
        self.sim.net.host.set_component(id, transform).unwrap();
        let raw = self.receive();
        let equipment = self.metadata(id, &raw).unwrap();
        assert_eq!(equipment.carried_weapons, ["cannon", "pistol", "rifle"]);
        assert_eq!(equipment.wielded_weapon, hand);
        assert_eq!(self.sim.net.mounts(id), mounted(&self.sim.net.host, id));
    }
    fn assert_only_survivors(&mut self, id: EntityId) {
        self.state(id, "gun", 0.0);
        self.expect_shot(id, "cannon", 30);
        let projectiles: Vec<_> = self
            .sim
            .net
            .host
            .iter_with_kind(ComponentKind::Projectile)
            .map(|(id, _)| id)
            .collect();
        for projectile in projectiles {
            self.sim.net.host.despawn(projectile).unwrap();
        }
        let mut pawn_health = self
            .sim
            .net
            .host
            .get_component::<HealthComponent>(self.sim.pawn)
            .unwrap()
            .clone();
        let health = pawn_health.current;
        // A body the jab can touch.
        pawn_health.hitbox = Some(Hitbox {
            half_extents: Vec3::new(0.3, 0.9, 0.3),
            offset: Vec3::ZERO,
        });
        self.sim
            .net
            .host
            .set_component(self.sim.pawn, pawn_health)
            .unwrap();
        self.state(id, "jabs", 1.0);
        let mut hit = false;
        let mut jab = false;
        for _ in 0..20 {
            self.sim.step(false, false, None);
            assert!(self.sim.shots.is_empty(), "only the jab runs in this phase");
            jab |= self
                .sim
                .net
                .host
                .get_component::<BrainComponent>(id)
                .unwrap()
                .state_name()
                == Some("jab");
            hit |= self
                .sim
                .net
                .host
                .get_component::<HealthComponent>(self.sim.pawn)
                .unwrap()
                .current
                < health - 0.001;
        }
        assert!(
            jab && hit,
            "the surviving jab actually lands with no in-flight projectile"
        );
    }
}

#[test]
fn npc_equipment_staged_removed_target_cancels_both_phases_and_keeps_real_surviving_attacks() {
    for raising in [false, true] {
        let spec = CombatSpec::default();
        let mut s = ReloadSession::combat(spec);
        let id = s.combat_actor();
        // First seat rifle, then switch toward the descriptor that will disappear.
        s.start_switch(id, "rifle", false);
        for _ in 0..30 {
            s.sim.step(false, false, None);
        }
        s.expect_shot(id, "rifle", 30);
        s.start_switch(id, "pistol", raising);
        let hand = if raising { "pistol" } else { "rifle" };
        assert_eq!(s.sim.hand(id), hand);
        s.reload_combat(CombatSpec {
            pistol: false,
            ..spec
        });
        assert!(
            !s.sim
                .net
                .descriptors
                .iter()
                .any(|d| d.canonical_name.as_deref() == Some("pistol"))
        );
        assert_eq!(s.sim.hand(id), hand);
        s.sim.step(false, false, None); // AI sync cancels the genuinely missing incoming target.
        assert_eq!(s.phase(id), None);
        assert_eq!(s.sim.hand(id), hand);
        assert!(s.sim.shots.iter().all(|(_, weapon)| weapon != "pistol"));
        s.assert_record(id, hand);
        if !raising {
            // The outgoing rifle stays in hand, Idle and able to fire.
            s.expect_shot(id, "rifle", 30);
        }
        s.assert_only_survivors(id);
    }
}

#[test]
fn npc_equipment_staged_removed_holstered_target_request_preserves_an_existing_switch() {
    let mut s = ReloadSession::combat(CombatSpec::default());
    let id = s.combat_actor();
    // The deleted pistol is holstered during a raising switch toward rifle.
    s.start_switch(id, "rifle", true);
    s.request(id, "pistol");
    s.reload_combat(CombatSpec {
        pistol: false,
        ..Default::default()
    });
    assert_eq!(s.phase(id), Some(NpcEquipmentSwitchPhase::Raising));
    s.sim.step(false, false, None);
    assert_eq!(s.phase(id), Some(NpcEquipmentSwitchPhase::Raising));
    assert_eq!(s.sim.hand(id), "rifle");
    s.assert_record(id, "rifle");
    s.expect_shot(id, "rifle", 30);
    assert_eq!(s.phase(id), None);
}

#[test]
fn npc_equipment_staged_visual_target_deferral_preserves_switch_and_actual_fire() {
    let spec = CombatSpec {
        visual: true,
        ..Default::default()
    };
    let mut s = ReloadSession::combat(spec);
    let id = s.combat_actor();
    s.start_switch(id, "rifle", false);
    for _ in 0..30 {
        s.sim.step(false, false, None);
    }
    s.start_switch(id, "pistol", false);
    s.reload_combat(CombatSpec {
        pistol: false,
        ..spec
    });
    assert!(
        s.sim
            .net
            .descriptors
            .iter()
            .any(|d| d.canonical_name.as_deref() == Some("pistol"))
    );
    assert_eq!(s.phase(id), Some(NpcEquipmentSwitchPhase::Lowering));
    s.expect_shot(id, "pistol", 40);
    assert_eq!(s.phase(id), None);
    s.assert_record(id, "pistol");
}

#[test]
fn npc_equipment_staged_equipment_removal_cancels_both_controller_phases() {
    let spec = CombatSpec {
        pistol_attack: false,
        graph_wield: false,
        ..Default::default()
    };
    for raising in [false, true] {
        let mut s = ReloadSession::combat(spec);
        // This variant deliberately has no attack on pistol, so block removal is legal.
        let id = s.spawn(Some("kit"));
        s.arm(id);
        // The pistol in hand has no attack; the built-in cannon proves the actor fires.
        s.expect_shot(id, "cannon", 90);
        s.start_switch(id, "rifle", raising);
        s.reload_combat(CombatSpec {
            equipment: false,
            ..spec
        });
        s.sim.step(false, false, None);
        assert_eq!(s.sim.hand(id), "rifle");
        assert_eq!(s.phase(id), None);
        assert_eq!(
            s.sim
                .net
                .host
                .npc_equipment(id)
                .unwrap()
                .items()
                .carried_weapons
                .len(),
            2
        );
        assert!(s.sim.net.host.npc_equipment(id).unwrap().carries("rifle"));
        assert!(s.sim.net.host.npc_equipment(id).unwrap().carries("cannon"));
        // Mid-raise, only the AI controller's replayed cancel returns its rifle
        // to Idle; a lost cancel leaves the rifle unable to fire.
        s.expect_shot(id, "rifle", 30);
        assert_eq!(s.phase(id), None);
        let raw = s.receive();
        assert_eq!(s.metadata(id, &raw), None);
        assert_eq!(s.sim.net.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
        s.sim.assert_mirror(id);
    }
}

#[test]
fn npc_equipment_staged_missing_hand_waits_until_later_wield_then_swaps_on_start_tick_and_raises() {
    for (graph, clip_swap) in [(false, false), (true, false), (true, true)] {
        let mut s = ReloadSession::combat(CombatSpec::default());
        let id = s.combat_actor();
        let mut model = rigid(&["hand_r", "back", "head"]);
        model.clips = Arc::new(vec![postretro_model::skeleton::AnimationClip {
            name: "draw".into(),
            duration: 1.0,
            joints: Vec::new(),
            travel_speed: None,
            events: if clip_swap {
                vec![postretro_model::clip_events::ClipEvent {
                    name: "swap".into(),
                    time: 0.8,
                    end: None,
                }]
            } else {
                Vec::new()
            },
        }]);
        s.sim
            .net
            .store
            .insert_for_test(ModelHandle::from(EXO_RIG), model);
        s.bind_rig();

        s.reload_combat(CombatSpec {
            pistol: false,
            ..Default::default()
        });
        let mut cannon = false;
        for _ in 0..10 {
            s.sim.step(false, false, None);
            cannon |= s
                .sim
                .shots
                .iter()
                .any(|(owner, weapon)| *owner == id && weapon == "cannon");
            assert_eq!(s.sim.hand(id), "pistol");
            assert_eq!(s.phase(id), None);
            assert!(s.sim.shots.iter().all(|(_, weapon)| weapon != "pistol"));
        }
        assert!(
            cannon,
            "guard-enabled unavailable pistol row skips to an actual built-in shot"
        );
        s.assert_record(id, "pistol");
        if graph {
            s.state(id, "drawRifle", 1.0);
        } else {
            s.request(id, "rifle");
        }
        // A leaf returns to idle before the graph can enter drawRifle.
        let mut start = None;
        for _ in 0..8 {
            s.sim.step(false, false, None);
            if s.phase(id).is_some() {
                start = Some(s.sim.tick);
                break;
            }
        }
        let start = start.expect("later wield starts");
        assert_eq!(
            s.sim.hand(id),
            "rifle",
            "missing outgoing descriptor swaps on start tick, clip={clip_swap}"
        );
        assert_eq!(s.phase(id), Some(NpcEquipmentSwitchPhase::Raising));
        assert!(s.sim.shots.iter().all(|(_, weapon)| weapon != "rifle"));
        if graph {
            let host = &s.sim.net.host;
            let brain = host.get_component::<BrainComponent>(id).unwrap();
            assert_eq!(brain.state_name(), Some("drawRifle"));
            if clip_swap {
                // The bound draw clip is live, and its swap event has not passed.
                assert_eq!(brain.clip_clock.state.as_deref(), Some("draw"));
                assert!(
                    brain.clip_clock.time < 0.8,
                    "the clip event did not cause the swap"
                );
            }
        }
        s.assert_record(id, "rifle");
        while s.sim.tick < start + 6 {
            s.sim.step(false, false, None);
            if s.sim.tick < start + 6 {
                assert_eq!(s.phase(id), Some(NpcEquipmentSwitchPhase::Raising));
                assert!(s.sim.shots.iter().all(|(_, weapon)| weapon != "rifle"));
            }
        }
        assert_eq!(s.phase(id), None, "incoming rifle owns its 100 ms raise");
        s.expect_shot(id, "rifle", 10);
    }
}

#[test]
fn npc_equipment_staged_prequeued_equip_resolves_a_newly_added_set_by_name() {
    let mut s = ReloadSession::combat(CombatSpec::default());
    let id = s.combat_actor();
    s.sim
        .net
        .host
        .queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![id],
            kind: NpcEquipmentRequestKind::Equip {
                set: "added".into(),
            },
        });
    s.reload_combat(CombatSpec {
        extra_set: true,
        ..Default::default()
    });
    assert_eq!(
        s.sim.hand(id),
        "pistol",
        "adding a set never re-equips a live instance"
    );
    s.sim.step(false, false, None);
    assert_eq!(s.sim.hand(id), "rifle");
    assert_eq!(s.phase(id), None);
    let raw = s.receive();
    let equipment = s.metadata(id, &raw).unwrap();
    assert_eq!(equipment.carried_weapons, ["cannon", "rifle"]);
    assert_eq!(equipment.wielded_weapon, "rifle");
    s.expect_shot(id, "rifle", 10);
}
