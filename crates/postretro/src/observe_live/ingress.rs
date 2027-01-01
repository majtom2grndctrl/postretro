//! Main-thread request service for the live introspection transport.
//! See: context/lib/networking.md §Not netcode: the live introspection channel
//!
//! The transport delivers only bytes. This module parses those bytes and reads
//! the registry at the Input-stage frame boundary.

use std::sync::mpsc;

use postretro_entities::EntityRegistry;
use postretro_level_loader::LevelWorld;
use serde::{Deserialize, Serialize};

use super::ServiceRequest;
use super::live_reads::LiveReads;
use crate::observability::{
    DumpSpec, LiveMemorySection, LiveTransitionSection, OutOfFrame, OutputDocument,
    build_output_document, build_player_summary, to_deterministic_json,
};

/// A live dump can walk and serialize the registry, so each frame spends at
/// most one such unit of work. Further admitted work remains queued.
pub(crate) const OBSERVE_LIVE_REQUESTS_PER_FRAME: usize = 1;

/// JSON request vocabulary the main thread services. The transport answers
/// `events` itself (`events.rs`) and never queues it here.
///
/// Internally tagged enums are sound for this JSON-only channel. The bitcode
/// wire-format rule against them does not apply here.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub(crate) enum ObserveRequest {
    Dump {
        #[serde(default)]
        spec: DumpSpec,
    },
}

/// JSON response vocabulary for the main-thread verbs; `events` replies are
/// built in `events.rs`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum ObserveResponse {
    Ok { dump: Box<OutputDocument> },
    Error { message: String },
}

/// Service a bounded number of queued requests at the Input-stage boundary.
///
/// The service closure runs only after a request is dequeued, so an idle frame
/// need not borrow engine state. Neither engine state nor typed protocol data
/// crosses the transport's mpsc channel.
pub(crate) fn run_observe_ingress_stage(
    requests: &mpsc::Receiver<ServiceRequest>,
    mut service: impl FnMut(&[u8]) -> Vec<u8>,
) -> usize {
    let mut serviced = 0;

    for _ in 0..OBSERVE_LIVE_REQUESTS_PER_FRAME {
        let Ok(request) = requests.try_recv() else {
            break;
        };
        let response = service(&request.payload);
        // A transport timeout can drop this request's receiver while it waits in
        // the queue. That stale reply must not poison later frame services.
        let _ = request.reply.send(response);
        serviced += 1;
    }

    serviced
}

/// Parse and service one request using the engine state borrowed at the frame
/// boundary. Called only after [`run_observe_ingress_stage`] dequeues a request,
/// so an idle frame does not borrow the registry.
///
/// `has_installed_level` is the caller's semantic lifecycle gate. Retained
/// level data after suspend must not be observable before the replacement
/// level has installed.
pub(crate) fn service_observe_request(
    payload: &[u8],
    has_installed_level: bool,
    map: &str,
    registry: Option<&EntityRegistry>,
    world: Option<&LevelWorld>,
    facing_yaw: f32,
    reads: LiveReads<'_>,
) -> Vec<u8> {
    service_payload(
        payload,
        IngressContext {
            has_installed_level,
            map,
            registry,
            world,
            facing_yaw,
            reads,
        },
    )
}

/// The CPU timer's state at the frame boundary, for the live-only
/// `cpu_timing` section. Reading it consumes nothing: the log line and debug
/// UI still show the same window.
#[derive(Clone, Copy)]
pub(crate) struct LiveCpuTiming<'a> {
    pub(crate) gate: postretro_stage_timing::TimingGate,
    pub(crate) last_window: Option<&'a postretro_stage_timing::WindowSnapshot>,
}

impl LiveCpuTiming<'_> {
    #[cfg(test)]
    pub(crate) const OFF: LiveCpuTiming<'static> = LiveCpuTiming {
        gate: postretro_stage_timing::TimingGate::OFF,
        last_window: None,
    };
}

#[derive(Clone, Copy)]
struct IngressContext<'a> {
    has_installed_level: bool,
    map: &'a str,
    registry: Option<&'a EntityRegistry>,
    world: Option<&'a LevelWorld>,
    facing_yaw: f32,
    reads: LiveReads<'a>,
}

fn service_payload(payload: &[u8], context: IngressContext<'_>) -> Vec<u8> {
    let response = match serde_json::from_slice(payload) {
        Ok(ObserveRequest::Dump { spec }) => match build_live_document(context, &spec) {
            Ok(dump) => ObserveResponse::Ok {
                dump: Box::new(dump),
            },
            Err(error) => ObserveResponse::Error {
                message: error.to_string(),
            },
        },
        Err(error) => ObserveResponse::Error {
            message: error.to_string(),
        },
    };

    // Every ObserveResponse field has a JSON representation. This shared
    // serializer is the byte-determinism boundary used by headless dumps too.
    to_deterministic_json(&response)
        .expect("ObserveResponse contains only JSON-serializable values")
        .into_bytes()
}

fn build_live_document(
    context: IngressContext<'_>,
    spec: &DumpSpec,
) -> Result<OutputDocument, crate::observability::DumpError> {
    let _ = spec.resolve_component()?;

    let world_document = match (context.has_installed_level, context.registry, context.world) {
        (true, Some(registry), Some(world)) => Some((registry, world)),
        _ => None,
    };
    // Present in every live document, the no-world reply included: the
    // device's ledger outlives any level.
    let memory = LiveMemorySection::read(spec.memory, world_document.is_some(), || {
        context.reads.memory.snapshot()
    });
    // Also at a menu, where all of it is none: a reply never leaves the key out.
    let transition = LiveTransitionSection::read(spec.transition, context.reads.transition);
    let Some((registry, world)) = world_document else {
        return Ok(no_world_document(memory, transition));
    };

    let mut output = build_output_document(
        context.map,
        0,
        registry,
        spec,
        world,
        Vec::new(),
        build_player_summary(registry, context.facing_yaw),
    )?;
    output.out_of_frame = OutOfFrame::live();
    if spec.cpu_timing {
        output.cpu_timing = Some(crate::cpu_timing::live_report(
            context.reads.cpu_timing.gate,
            context.reads.cpu_timing.last_window,
        ));
    }
    output.memory = Some(memory);
    output.transition = Some(transition);
    Ok(output)
}

fn no_world_document(
    memory: LiveMemorySection,
    transition: LiveTransitionSection,
) -> OutputDocument {
    OutputDocument {
        map: String::new(),
        ticks_run: 0,
        capture: false,
        entities: Vec::new(),
        truncated: 0,
        events: Vec::new(),
        player: None,
        cell_visibility: None,
        strikes: None,
        slots: None,
        cpu_timing: None,
        memory: Some(memory),
        transition: Some(transition),
        out_of_frame: OutOfFrame::live(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::components::health::HealthComponent;
    use postretro_entities::{ComponentValue, Transform};
    use postretro_level_loader::{CellData, CellLocatorChild};
    use std::collections::HashMap;

    const MAP: &str = "path:fixture.prl";
    const FACING_YAW: f32 = 1.25;

    fn test_world() -> LevelWorld {
        let cells = vec![CellData {
            bounds_min: glam::Vec3::ZERO,
            bounds_max: glam::Vec3::ONE,
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        }];
        LevelWorld::new_visibility_only(
            cells,
            Vec::new(),
            CellLocatorChild::Cell(0),
            Vec::new(),
            Vec::new(),
            false,
        )
        .expect("minimal live-observe world is valid")
    }

    fn fixture_registry() -> EntityRegistry {
        let mut registry = EntityRegistry::new();
        let entity = registry.spawn(Transform::default());
        registry
            .set_component_value(
                entity,
                ComponentValue::Health(HealthComponent {
                    max: 100.0,
                    current: 75.0,
                    hitbox: None,
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: HashMap::new(),
                    contributor_ledger: Default::default(),
                }),
            )
            .expect("fixture entity accepts health");
        registry
    }

    fn dump_payload(spec: DumpSpec) -> Vec<u8> {
        serde_json::to_vec(&ObserveRequest::Dump { spec }).expect("serialize dump request")
    }

    fn queue_request(
        requests: &mpsc::Sender<ServiceRequest>,
        payload: Vec<u8>,
    ) -> mpsc::Receiver<Vec<u8>> {
        let (reply, response) = mpsc::channel();
        requests
            .send(ServiceRequest { payload, reply })
            .expect("queue service request");
        response
    }

    fn decode_response(bytes: &[u8]) -> ObserveResponse {
        serde_json::from_slice(bytes).expect("deserialize observe response")
    }

    fn service_installed_request(
        payload: &[u8],
        registry: &EntityRegistry,
        world: &LevelWorld,
    ) -> Vec<u8> {
        service_observe_request(
            payload,
            true,
            MAP,
            Some(registry),
            Some(world),
            FACING_YAW,
            LiveReads::OFF,
        )
    }

    #[test]
    fn dump_protocol_defaults_its_spec() {
        let request: ObserveRequest =
            serde_json::from_slice(br#"{"verb":"dump"}"#).expect("parse request");
        assert!(matches!(request, ObserveRequest::Dump { spec } if spec == DumpSpec::default()));
    }

    #[test]
    fn service_matches_shared_builder_except_live_declarations() {
        let registry = fixture_registry();
        let world = test_world();
        let spec = DumpSpec::default();
        let (requests, receiver) = mpsc::channel();
        let response = queue_request(&requests, dump_payload(spec.clone()));

        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| {
                service_installed_request(payload, &registry, &world)
            }),
            1
        );

        let ObserveResponse::Ok { dump } =
            decode_response(&response.recv().expect("receive live dump response"))
        else {
            panic!("valid dump request must return an OK response");
        };
        let mut expected = build_output_document(
            MAP,
            0,
            &registry,
            &spec,
            &world,
            Vec::new(),
            build_player_summary(&registry, FACING_YAW),
        )
        .expect("fixture dump builds");
        expected.out_of_frame = OutOfFrame::live();
        // Live-only: every live document carries these sections.
        expected.memory = Some(LiveMemorySection::NOT_REQUESTED);
        expected.transition = Some(LiveTransitionSection::NOT_REQUESTED);
        assert_eq!(*dump, expected);
    }

    // A live session evaluates triggers, runs commands and holds map lights as
    // entities, so the batch run's declarations would be false here.
    #[test]
    fn live_dump_declares_only_its_own_omissions_and_never_carries_slots() {
        let response = service_installed_request(
            &dump_payload(DumpSpec {
                slots: true,
                ..DumpSpec::default()
            }),
            &fixture_registry(),
            &test_world(),
        );

        let ObserveResponse::Ok { dump } = decode_response(&response) else {
            panic!("valid dump request must return an OK response");
        };
        assert!(dump.slots.is_none());
        assert!(dump.out_of_frame.absent_headless.is_empty());
        assert_eq!(
            dump.out_of_frame.present_not_dumped,
            [
                "collision_geometry",
                "mover_geometry",
                "hit_zones",
                "events",
                "slots",
                "ui"
            ]
        );
    }

    #[test]
    fn service_repeats_identical_bytes_for_frozen_state() {
        let registry = fixture_registry();
        let world = test_world();
        let (requests, receiver) = mpsc::channel();
        let first = queue_request(&requests, dump_payload(DumpSpec::default()));
        let second = queue_request(&requests, dump_payload(DumpSpec::default()));

        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| {
                service_installed_request(payload, &registry, &world)
            }),
            OBSERVE_LIVE_REQUESTS_PER_FRAME
        );
        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| {
                service_installed_request(payload, &registry, &world)
            }),
            OBSERVE_LIVE_REQUESTS_PER_FRAME
        );
        assert_eq!(
            first.recv().expect("receive first response"),
            second.recv().expect("receive second response")
        );
    }

    #[test]
    fn service_returns_a_valid_document_without_a_world() {
        let (requests, receiver) = mpsc::channel();
        let response = queue_request(&requests, dump_payload(DumpSpec::default()));

        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| {
                service_observe_request(payload, false, MAP, None, None, FACING_YAW, LiveReads::OFF)
            }),
            1
        );
        let ObserveResponse::Ok { dump } =
            decode_response(&response.recv().expect("receive no-world response"))
        else {
            panic!("valid no-world dump must return an OK response");
        };
        assert_eq!(dump.map, "");
        assert_eq!(dump.ticks_run, 0);
        assert!(dump.entities.is_empty());
        assert_eq!(dump.truncated, 0);
        assert!(dump.events.is_empty());
        assert!(dump.player.is_none());
        assert!(dump.cell_visibility.is_none());
        assert_eq!(dump.out_of_frame, OutOfFrame::live());
    }

    // Regression: resume exposed retained stale entities before the replacement level installed.
    #[test]
    fn service_returns_no_world_for_retained_state_when_level_is_not_installed() {
        let registry = fixture_registry();
        let world = test_world();
        let response = service_observe_request(
            &dump_payload(DumpSpec::default()),
            false,
            MAP,
            Some(&registry),
            Some(&world),
            FACING_YAW,
            LiveReads::OFF,
        );

        let ObserveResponse::Ok { dump } = decode_response(&response) else {
            panic!("valid dump request must return an OK response");
        };
        let expected = no_world_document(
            LiveMemorySection::NOT_REQUESTED,
            LiveTransitionSection::NOT_REQUESTED,
        );
        assert_eq!(*dump, expected);
    }

    // Regression: an unknown component filter bypassed validation while no world existed.
    #[test]
    fn service_rejects_unknown_component_filter_without_a_world() {
        let response = service_observe_request(
            &dump_payload(DumpSpec {
                component: Some("not_a_component_kind".to_string()),
                ..DumpSpec::default()
            }),
            false,
            MAP,
            None,
            None,
            FACING_YAW,
            LiveReads::OFF,
        );

        let ObserveResponse::Error { message } = decode_response(&response) else {
            panic!("unknown component filter must return an error response");
        };
        assert_eq!(
            message,
            "unknown component-kind filter \"not_a_component_kind\""
        );
    }

    #[test]
    fn stale_reply_does_not_prevent_the_next_request_from_being_serviced() {
        let registry = fixture_registry();
        let world = test_world();
        let (requests, receiver) = mpsc::channel();
        let stale = queue_request(&requests, dump_payload(DumpSpec::default()));
        drop(stale);
        let live = queue_request(&requests, dump_payload(DumpSpec::default()));

        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| {
                service_installed_request(payload, &registry, &world)
            }),
            OBSERVE_LIVE_REQUESTS_PER_FRAME
        );
        assert!(matches!(live.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| {
                service_installed_request(payload, &registry, &world)
            }),
            OBSERVE_LIVE_REQUESTS_PER_FRAME
        );
        assert!(matches!(
            decode_response(&live.recv().expect("receive response after stale request")),
            ObserveResponse::Ok { .. }
        ));
    }

    #[test]
    fn empty_queue_is_a_non_blocking_no_op() {
        let (_requests, receiver) = mpsc::channel();
        assert_eq!(
            run_observe_ingress_stage(&receiver, |_| {
                panic!("an empty queue must not invoke the service")
            }),
            0
        );
    }

    // Regression: resume could serialize the entire stale backlog in one frame.
    #[test]
    fn ingress_stage_leaves_over_budget_backlog_for_later_frames() {
        let (requests, receiver) = mpsc::channel();
        let responses = (0..OBSERVE_LIVE_REQUESTS_PER_FRAME + 2)
            .map(|index| queue_request(&requests, vec![index as u8]))
            .collect::<Vec<_>>();

        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| payload.to_vec()),
            OBSERVE_LIVE_REQUESTS_PER_FRAME
        );
        for response in responses.iter().take(OBSERVE_LIVE_REQUESTS_PER_FRAME) {
            assert!(response.try_recv().is_ok());
        }
        for response in responses.iter().skip(OBSERVE_LIVE_REQUESTS_PER_FRAME) {
            assert!(matches!(
                response.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ));
        }
        assert_eq!(
            run_observe_ingress_stage(&receiver, |payload| payload.to_vec()),
            OBSERVE_LIVE_REQUESTS_PER_FRAME
        );
        assert!(
            responses[OBSERVE_LIVE_REQUESTS_PER_FRAME]
                .try_recv()
                .is_ok()
        );
        assert!(matches!(
            responses[OBSERVE_LIVE_REQUESTS_PER_FRAME + 1].try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
    }

    #[test]
    fn service_reports_zero_ticks_without_simulating() {
        let registry = fixture_registry();
        let world = test_world();
        let (requests, receiver) = mpsc::channel();
        let response = queue_request(&requests, dump_payload(DumpSpec::default()));

        let _ = run_observe_ingress_stage(&receiver, |payload| {
            service_installed_request(payload, &registry, &world)
        });
        let ObserveResponse::Ok { dump } =
            decode_response(&response.recv().expect("receive zero-tick response"))
        else {
            panic!("valid dump request must return an OK response");
        };
        assert_eq!(dump.ticks_run, 0);
    }

    #[test]
    fn malformed_request_returns_an_error_response() {
        let (requests, receiver) = mpsc::channel();
        let response = queue_request(&requests, br#"{"verb":"unknown"}"#.to_vec());

        let _ = run_observe_ingress_stage(&receiver, |payload| {
            service_observe_request(payload, false, MAP, None, None, FACING_YAW, LiveReads::OFF)
        });
        assert!(matches!(
            decode_response(&response.recv().expect("receive malformed-request response")),
            ObserveResponse::Error { .. }
        ));
    }

    #[test]
    fn dump_failure_returns_an_error_response() {
        let registry = fixture_registry();
        let world = test_world();
        let (requests, receiver) = mpsc::channel();
        let response = queue_request(
            &requests,
            dump_payload(DumpSpec {
                component: Some("not_a_component_kind".to_string()),
                ..DumpSpec::default()
            }),
        );

        let _ = run_observe_ingress_stage(&receiver, |payload| {
            service_installed_request(payload, &registry, &world)
        });
        assert!(matches!(
            decode_response(&response.recv().expect("receive dump-failure response")),
            ObserveResponse::Error { .. }
        ));
    }

    // --- Live-only CPU timing section ---

    fn timing_dump(cpu_timing: LiveCpuTiming<'_>, has_installed_level: bool) -> serde_json::Value {
        let registry = fixture_registry();
        let world = test_world();
        let payload = dump_payload(DumpSpec {
            cpu_timing: true,
            ..DumpSpec::default()
        });
        let reads = LiveReads {
            cpu_timing,
            ..LiveReads::OFF
        };
        let bytes = if has_installed_level {
            service_observe_request(
                &payload,
                true,
                MAP,
                Some(&registry),
                Some(&world),
                FACING_YAW,
                reads,
            )
        } else {
            service_observe_request(&payload, false, MAP, None, None, FACING_YAW, reads)
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("response json");
        assert_eq!(value["status"], "ok", "{value}");
        value["dump"].clone()
    }

    fn closed_window() -> postretro_stage_timing::WindowSnapshot {
        let mut window = postretro_stage_timing::StageWindow::new();
        for index in 0..postretro_stage_timing::WINDOW_FRAMES {
            let mut record = postretro_stage_timing::FrameRecord::new();
            record.push_time("render", None, 2_000_000);
            if index % 2 == 0 {
                record.push_time("portal_walk", Some("visibility"), 500_000);
            }
            window.fold(&record);
        }
        window.last_window().expect("window closed").clone()
    }

    #[test]
    fn live_timing_returns_the_latest_window_with_absent_stages_omitted() {
        let window = closed_window();
        let dump = timing_dump(
            LiveCpuTiming {
                gate: postretro_stage_timing::TimingGate::ON,
                last_window: Some(&window),
            },
            true,
        );
        let section = &dump["cpu_timing"];
        assert_eq!(section["availability"], "available");
        assert_eq!(section["window"]["frames"], 120);
        let stages = section["window"]["stages"].as_array().unwrap();
        let walk = stages
            .iter()
            .find(|stage| stage["label"] == "portal_walk")
            .unwrap();
        assert_eq!(walk["frames"], 60);
        assert!(
            stages.iter().all(|stage| stage["label"] != "sim_tick"),
            "a stage that never ran is absent, not zero"
        );
    }

    #[test]
    fn live_timing_off_reports_unavailable_with_a_reason() {
        let dump = timing_dump(LiveCpuTiming::OFF, true);
        assert_eq!(dump["cpu_timing"]["availability"], "not-requested");
        assert_eq!(dump["cpu_timing"]["reason"], "env-disabled");
        assert!(dump["cpu_timing"].get("window").is_none());
    }

    #[test]
    fn live_timing_before_the_first_window_reports_not_yet_windowed() {
        let dump = timing_dump(
            LiveCpuTiming {
                gate: postretro_stage_timing::TimingGate::ON,
                last_window: None,
            },
            true,
        );
        assert_eq!(dump["cpu_timing"]["availability"], "not-yet-windowed");
        assert_eq!(dump["cpu_timing"]["reason"], "window-not-complete");
        assert!(dump["cpu_timing"].get("window").is_none());
    }

    #[test]
    fn repeated_live_timing_reads_return_the_same_window() {
        let window = closed_window();
        let timing = LiveCpuTiming {
            gate: postretro_stage_timing::TimingGate::ON,
            last_window: Some(&window),
        };
        assert_eq!(timing_dump(timing, true), timing_dump(timing, true));
    }

    #[test]
    fn live_timing_without_an_installed_level_returns_the_no_world_reply() {
        // P-live-nolevel: never a window measured in an earlier level.
        let window = closed_window();
        let dump = timing_dump(
            LiveCpuTiming {
                gate: postretro_stage_timing::TimingGate::ON,
                last_window: Some(&window),
            },
            false,
        );
        assert_eq!(dump["map"], "");
        assert!(dump.get("cpu_timing").is_none());
    }

    #[test]
    fn dump_without_the_flag_carries_no_timing_section() {
        let registry = fixture_registry();
        let world = test_world();
        let window = closed_window();
        let bytes = service_observe_request(
            &dump_payload(DumpSpec::default()),
            true,
            MAP,
            Some(&registry),
            Some(&world),
            FACING_YAW,
            LiveReads {
                cpu_timing: LiveCpuTiming {
                    gate: postretro_stage_timing::TimingGate::ON,
                    last_window: Some(&window),
                },
                ..LiveReads::OFF
            },
        );
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(value["dump"].get("cpu_timing").is_none());
    }
}
