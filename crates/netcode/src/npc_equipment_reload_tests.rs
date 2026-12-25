// Real staged manifests commit before host capture and client-local mount composition.
// See: context/lib/boot_sequence.md §6 · context/lib/networking.md §Snapshot apply ordering
// FullSession, Session and the mount helpers come from the parent test modules,
// which include this file only in debug builds, where the staged lane exists.
use super::*;
use postretro_entities::ScriptCtx;
use postretro_scripting_core::{
    primitives_registry::PrimitiveRegistry,
    runtime::{ScriptRuntime, ScriptRuntimeConfig, StagedManifestCommitOutcome},
    sequence::SequencedPrimitiveRegistry,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
struct Spec {
    equipment: bool,
    attack: &'static str,
    pistol_model: &'static str,
    rifle_only: bool,
    pistol_registered: bool,
    pistol_visual: bool,
    armor: bool,
    armor_expression: bool,
}
impl Default for Spec {
    fn default() -> Self {
        Self {
            equipment: true,
            attack: "rifle",
            pistol_model: PISTOL_EXO,
            rifle_only: false,
            pistol_registered: true,
            pistol_visual: true,
            armor: false,
            armor_expression: false,
        }
    }
}
struct TempRoot(PathBuf);
impl TempRoot {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "postretro_equipment_net_reload_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, spec: Spec) {
        let projectile = r#"{speed:20,radius:0.1,lifetimeMs:1000,visual:{body:{kind:'sprite',sprite:'fx/bolt.png'}}}"#;
        let rifle_weapon = format!(
            "{{damage:1,range:100,resolution:'projectile',primary:{{trigger:'press',recoveryMs:100,steps:[{{kind:'shot'}}]}},projectile:{projectile}}}"
        );
        let pistol_weapon = if spec.pistol_visual {
            rifle_weapon.clone()
        } else {
            "{damage:1,range:100,resolution:'hitscan',primary:{trigger:'press',recoveryMs:100,steps:[{kind:'shot'}]}}".into()
        };
        let equipment = if spec.equipment {
            "equipment:[{set:kit}],"
        } else {
            ""
        };
        let mut kit = if spec.rifle_only {
            "{weapons:[rifle]}".to_string()
        } else {
            "{weapons:[rifle,pistol],wield:pistol,gear:[visor]}".to_string()
        };
        if spec.armor && !spec.armor_expression {
            kit.pop();
            kit.push_str(",layers:[{layer:armor,capacity:100}]}");
        }
        let health = if spec.armor {
            let capacity = if spec.armor_expression {
                "read(tune.cap)"
            } else {
                "20"
            };
            let rate = if spec.armor_expression { 60 } else { 0 };
            format!(
                "{{max:100,layers:[{{layer:armor,capacity:{capacity},rechargeDelayMs:0,rechargeRate:{rate}}}]}}"
            )
        } else {
            "{max:100}".into()
        };
        let pistol_registration = if spec.pistol_registered {
            "pistol,"
        } else {
            ""
        };
        let source = format!(
            r#"
            const armor=defineDefenseLayer('armor');
            const tune=defineStore('tune',{{cap:{{type:'number',default:5}}}});
            const rifle=defineEntity({{canonicalName:'rifle',components:{{weapon:{rifle_weapon}}}}});
            const pistol=defineEntity({{canonicalName:'pistol',components:{{weapon:{pistol_weapon}}}}});
            const visor=defineGear('visor');
            const kit=defineEquipment('kit',{kit});
            const shot=defineAttack('shot',{{weapon:{attack}}});
            const grunt=defineEntity({{canonicalName:'grunt',components:{{
                health:{health}, {equipment}
                mesh:{{model:'{EXO_RIG}',animations:{{idle:{{clip:'idle',loop:true}}}},defaultState:'idle',mounts:[
                    {{item:rifle,attachments:{{hand_r:'{RIFLE_EXO}'}},holstered:{{back:'{SLING}'}}}},
                    {{item:pistol,attachments:{{hand_r:'{pistol_model}'}}}},
                    {{item:visor,attachments:{{head:'{BACKPACK}'}}}}
                ]}},
                behavior:{{initial:'idle',moveSpeed:1,activities:{{
                    idle:{{animation:'idle',motion:'hold'}},shoot:{{animation:'idle',motion:'hold',action:{{attack:shot}}}}
                }},transitions:{{idle:[{{to:'shoot'}}]}}}}
            }}}});
            globalThis.__postretroModManifest=defineMod({{name:'Equipment reload',id:'equipment_reload',version:'1',defenseLayers:[armor],stores:[tune],entities:[rifle,{pistol_registration}grunt]}});
        "#,
            attack = spec.attack,
            pistol_model = spec.pistol_model
        );
        fs::write(self.0.join("start-script.js"), source).unwrap();
    }
}
impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct ReloadSession {
    sim: FullSession,
    ctx: ScriptCtx,
    runtime: ScriptRuntime,
    root: TempRoot,
    client_descriptors: Vec<EntityTypeDescriptor>,
}
impl ReloadSession {
    fn new(spec: Spec) -> Self {
        let root = TempRoot::new();
        root.write(spec);
        Self::from_root(root)
    }
    fn from_root(root: TempRoot) -> Self {
        let ctx = ScriptCtx::new();
        let mut runtime = ScriptRuntime::new(
            &PrimitiveRegistry::new(),
            &ScriptRuntimeConfig {
                skip_identity_enforcement: true,
                ..Default::default()
            },
            &ctx,
        )
        .unwrap();
        runtime.run_mod_init(&root.0).unwrap();
        let descriptors = runtime.mod_manifest().unwrap().entities.clone();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(descriptors.clone());
        let mut sim = FullSession::new();
        sim.net.descriptors = ctx.data_registry.borrow().entities.clone();
        sim.descriptor_generation = ctx.data_registry.borrow().entity_types_generation();
        Self {
            sim,
            ctx,
            runtime,
            root,
            client_descriptors: descriptors,
        }
    }
    fn spawn(&mut self, key: Option<&str>) -> EntityId {
        let kv = key
            .map(|name| vec![("equipment", name)])
            .unwrap_or_default();
        self.sim.net.spawn_with("grunt", &kv)
    }
    fn reload(&mut self, spec: Spec) {
        self.root.write(spec);
        self.commit_written_source();
    }
    fn commit_written_source(&mut self) {
        // The staged commit applies its refresh plan to the script context's
        // registry, so the host registry moves there for the commit and back after.
        *self.ctx.registry.borrow_mut() = std::mem::take(&mut self.sim.net.host);
        let before = self.ctx.data_registry.borrow().entity_types_generation();
        let generation = self
            .runtime
            .enqueue_staged_manifest_build(&self.root.0)
            .unwrap()
            .expect("debug staged lane");
        let deadline = Instant::now() + Duration::from_secs(10);
        let result = loop {
            if let Some(result) = self
                .runtime
                .poll_staged_manifest_builds()
                .into_iter()
                .find(|result| result.generation == generation)
            {
                break result;
            }
            assert!(Instant::now() < deadline, "staged build timed out");
            std::thread::sleep(Duration::from_millis(2));
        };
        let outcome = self.runtime.commit_staged_manifest_result(
            &result,
            &self.ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        assert!(
            matches!(outcome, StagedManifestCommitOutcome::Committed { .. }),
            "{outcome:?}; {:?}",
            result.diagnostics
        );
        assert!(self.ctx.data_registry.borrow().entity_types_generation() > before);
        self.sim.net.descriptors = self.ctx.data_registry.borrow().entities.clone();
        self.sim.descriptor_generation = self.ctx.data_registry.borrow().entity_types_generation();
        // Production order: install the bound expressions, then drain mount changes.
        postretro_sim::sim::defense_parameters::DefenseParameters::install(&self.ctx);
        postretro_sim::sim::weapon_speeds::WeaponSpeeds::install(&self.ctx);
        self.sim.net.host = std::mem::take(&mut *self.ctx.registry.borrow_mut());
        self.drain_mount_changes();
    }
    fn drain_mount_changes(&mut self) {
        postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes(
            &mut self.sim.net.host,
            &self.sim.net.descriptors,
            &self.sim.net.tables,
            &self.sim.net.store,
        );
    }
    fn receive(&mut self) -> RawSnapshotMessage {
        let raw = self.sim.packet();
        self.sim.net.receive_with(&raw, &self.client_descriptors);
        raw
    }
    fn metadata(
        &mut self,
        id: EntityId,
        raw: &RawSnapshotMessage,
    ) -> Option<wire::WireNpcEquipment> {
        let nid = self.sim.net.allocator.stamp(id).0;
        let record = raw
            .records
            .iter()
            .find(|record| record.network_id == nid)
            .expect("changed NPC has record");
        record
            .has_npc_equipment
            .then(|| record.npc_equipment.clone())
    }
    fn equip(&mut self, id: EntityId) {
        self.sim
            .net
            .host
            .queue_npc_equipment_request(NpcEquipmentRequest {
                subjects: vec![id],
                kind: NpcEquipmentRequestKind::Equip { set: "kit".into() },
            });
    }
}

#[test]
fn npc_equipment_staged_add_remove_presence_recomposes_client_with_original_local_descriptor() {
    // Starting equipped leaves the client holding an equipment-bearing local
    // descriptor after the host removes the block; explicit absence must win.
    let mut s = ReloadSession::new(Spec::default());
    let id = s.spawn(Some("kit"));
    s.receive();
    assert_eq!(s.sim.hand(id), "pistol");
    s.reload(Spec {
        equipment: false,
        ..Default::default()
    });
    assert!(
        !s.sim
            .net
            .host
            .npc_equipment(id)
            .unwrap()
            .has_declared_equipment()
    );
    let removed = s.receive();
    assert_eq!(s.metadata(id, &removed), None);
    assert_eq!(s.sim.net.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
    assert_eq!(mounted(&s.sim.net.host, id), s.sim.net.mounts(id));
    s.reload(Spec::default());
    assert!(
        s.sim
            .net
            .host
            .npc_equipment(id)
            .unwrap()
            .has_declared_equipment()
    );
    let added = s.receive();
    let metadata = s.metadata(id, &added).unwrap();
    assert_eq!(metadata.wielded_weapon, "pistol");
    assert_eq!(metadata.carried_weapons, ["pistol", "rifle"]);
    assert_eq!(metadata.worn_gear, ["visor"]);
    assert_eq!(
        s.sim.net.mounts(id),
        pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)])
    );
}

#[test]
fn npc_equipment_staged_implicit_attack_repoint_uses_retained_mesh_table_on_host_and_late_joining_reloaded_client()
 {
    let mut s = ReloadSession::new(Spec {
        equipment: false,
        ..Default::default()
    });
    let id = s.spawn(None);
    s.receive();
    // The reload also rebakes the pistol's hand model; the level-loaded table keeps the old one.
    s.reload(Spec {
        equipment: false,
        attack: "pistol",
        pistol_model: PISTOL_TROOPER,
        ..Default::default()
    });
    let items = s.sim.net.host.npc_equipment(id).unwrap().items();
    assert_eq!(items.carried_weapons, ["pistol"]);
    assert_eq!(items.wielded_weapon.as_deref(), Some("pistol"));
    assert!(!s.sim.net.host.npc_equipment(id).unwrap().switching());
    assert_eq!(
        mounted(&s.sim.net.host, id),
        pairs(&[("hand_r", PISTOL_EXO)])
    );
    // Implicit records carry no item names, so a peer composes from its own
    // descriptors: it needs the matching local behavior reload, which keeps its
    // level-loaded mesh as the host's did.
    let retained_mesh = s
        .client_descriptors
        .iter()
        .find(|d| d.canonical_name.as_deref() == Some("grunt"))
        .unwrap()
        .mesh
        .clone();
    s.client_descriptors = s.sim.net.descriptors.clone();
    s.client_descriptors
        .iter_mut()
        .find(|d| d.canonical_name.as_deref() == Some("grunt"))
        .unwrap()
        .mesh = retained_mesh;
    // A newly materialized peer with the matching local behavior composes
    // implicit mounts locally; no absent metadata can teach it a new identity.
    let _ = s.sim.net.replication.reset_for_level_unload();
    s.sim.net.client = EntityRegistry::new();
    s.sim.net.join(2);
    let raw = s.sim.packet();
    s.sim.net.receive_with(&raw, &s.client_descriptors);
    assert_eq!(s.metadata(id, &raw), None);
    assert_eq!(s.sim.net.mounts(id), pairs(&[("hand_r", PISTOL_EXO)]));
}

#[test]
fn npc_equipment_staged_set_edit_keeps_live_items_but_next_spawn_and_prequeued_equip_use_new_body()
{
    let mut s = ReloadSession::new(Spec::default());
    let id = s.spawn(Some("kit"));
    s.receive();
    let before = s.sim.net.host.npc_equipment(id).unwrap().items().clone();
    s.equip(id);
    s.reload(Spec {
        rifle_only: true,
        ..Default::default()
    });
    assert_eq!(
        s.sim.net.host.npc_equipment(id).unwrap().items(),
        &before,
        "set edit never re-equips live actor"
    );
    assert_eq!(
        mounted(&s.sim.net.host, id),
        pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)])
    );
    // Spawns from the committed list; the spawner's own descriptor refresh is
    // proven by the sim spawner reload tests.
    let next = s.spawn(Some("kit"));
    assert_eq!(s.sim.hand(next), "rifle");
    s.sim.step(false, false, None);
    let raw = s.receive();
    for actor in [id, next] {
        let equipment = s.metadata(actor, &raw).unwrap();
        assert_eq!(equipment.carried_weapons, ["rifle"]);
        assert_eq!(equipment.wielded_weapon, "rifle");
        assert!(equipment.worn_gear.is_empty());
        assert_eq!(s.sim.net.mounts(actor), pairs(&[("hand_r", RIFLE_EXO)]));
    }
}

#[test]
fn npc_equipment_staged_removed_visual_and_nonvisual_weapons_keep_current_names_on_wire_and_client()
{
    for visual in [false, true] {
        let spec = Spec {
            pistol_visual: visual,
            ..Default::default()
        };
        let mut s = ReloadSession::new(spec);
        let id = s.spawn(Some("kit"));
        s.receive();
        let before = s.sim.net.host.npc_equipment(id).unwrap().items().clone();
        s.reload(Spec {
            pistol_registered: false,
            ..spec
        });
        assert_eq!(
            s.sim
                .net
                .descriptors
                .iter()
                .any(|d| d.canonical_name.as_deref() == Some("pistol")),
            visual,
            "visual deferral owns actual descriptor removal"
        );
        assert_eq!(s.sim.net.host.npc_equipment(id).unwrap().items(), &before);
        // A normal pose update carries the retained canonical identities even
        // when the descriptor was deleted immediately and no item changed.
        let mut transform = *s.sim.net.host.get_component::<Transform>(id).unwrap();
        transform.position.x += 1.0;
        s.sim.net.host.set_component(id, transform).unwrap();
        let raw = s.receive();
        let equipment = s.metadata(id, &raw).unwrap();
        assert_eq!(equipment.wielded_weapon, "pistol");
        assert_eq!(equipment.carried_weapons, ["pistol", "rifle"]);
        assert_eq!(
            s.sim.net.mounts(id),
            pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)])
        );
    }
}

// A set edit does not remove a worn override when the new base becomes an expression.
#[test]
fn npc_equipment_staged_worn_capacity_survives_expression_base_reload_and_tick() {
    use postretro_entities::components::defense_layers::DefenseLayersComponent;
    let mut s = ReloadSession::new(Spec {
        armor: true,
        ..Default::default()
    });
    let id = s.spawn(Some("kit"));
    let mut layers = s
        .sim
        .net
        .host
        .get_component::<DefenseLayersComponent>(id)
        .unwrap()
        .clone();
    assert!((layers.layers[0].capacity - 100.0).abs() < 1e-4);
    layers.layers[0].value = 60.0;
    s.sim.net.host.set_component(id, layers).unwrap();
    s.reload(Spec {
        armor: true,
        armor_expression: true,
        ..Default::default()
    });
    let source = s.sim.net.host.defense_parameters().unwrap().clone();
    let mut layers = s
        .sim
        .net
        .host
        .get_component::<DefenseLayersComponent>(id)
        .unwrap()
        .clone();
    assert!((layers.layers[0].capacity - 100.0).abs() < 1e-4);
    assert!((layers.layers[0].value - 60.0).abs() < 1e-4);
    source.evaluate_capacity(&s.sim.net.host, id, &mut layers, 0);
    assert!((layers.layers[0].capacity - 100.0).abs() < 1e-4);
    s.sim.step(false, false, None);
    let layers = s
        .sim
        .net
        .host
        .get_component::<DefenseLayersComponent>(id)
        .unwrap();
    assert!((layers.layers[0].capacity - 100.0).abs() < 1e-4);
    assert!(
        (layers.layers[0].value - 61.0).abs() < 1e-4,
        "new base recharge applies to worn layers"
    );
    let next = s.spawn(Some("kit"));
    let layers = s
        .sim
        .net
        .host
        .get_component::<DefenseLayersComponent>(next)
        .unwrap();
    assert!((layers.layers[0].capacity - 5.0).abs() < 1e-4);
}

#[test]
fn npc_equipment_staged_prequeued_equip_removed_set_warns_and_keeps_post_reload_items() {
    let mut s = ReloadSession::new(Spec::default());
    let id = s.spawn(Some("kit"));
    s.equip(id);
    s.reload(Spec {
        equipment: false,
        ..Default::default()
    });
    let before = s.sim.net.host.npc_equipment(id).unwrap().items().clone();
    assert_eq!(before.carried_weapons, ["rifle"]);
    assert!(before.worn_gear.is_empty());
    let capture = LogCapture::start();
    s.sim.step(false, false, None);
    capture.assert_logged_once(
        log::Level::Warn,
        "does not declare equipment set `kit`; skipping",
    );
    assert_eq!(s.sim.net.host.npc_equipment(id).unwrap().items(), &before);
    assert!(!s.sim.net.host.npc_equipment(id).unwrap().switching());
    let raw = s.receive();
    assert_eq!(s.metadata(id, &raw), None);
    assert_eq!(s.sim.net.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
}

#[path = "npc_equipment_reload_combat_tests.rs"]
mod combat;
