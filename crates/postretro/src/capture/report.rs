// Capture measurement report schema and CPU-only summary math.
// See: context/lib/rendering_pipeline.md §7.8

#[cfg(test)]
use postretro_renderer::ShStreamingAllocationSummary;
use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::lightmap::CaptureLightmapResidency;
use super::prepared::measurement_animation_time_seconds;
use super::report_memory::CaptureMemoryReport;
use super::report_residency::{
    LightmapResidencyReportJson, LightmapStreamingReportJson, ReflectionProbeResidencyReportJson,
    ShResidencyReportJson,
};
use super::scene::CaptureScene;
use super::view::CameraPose;
use crate::render::{
    CaptureAdapterIdentity, CaptureGpuTimingState, CaptureGpuTimingWindow, LightmapResidencyReport,
    ReflectionProbeResidencyReport, ShResidencyReport,
};

const MEASUREMENT_SCHEMA: &str = "postretro.capture.measurement.v3";
const CPU_COMPLETION_STRATEGY: &str = "device-poll-wait-after-submit";
const CPU_COMPLETION_CADENCE: &str = "once-per-sample-frame";

/// Build the schema-v3 report only after all sample frames have completed.
/// The caller owns staging and publication so a previous successful report is
/// never replaced until the final PNG is visible.
#[allow(
    clippy::too_many_arguments,
    reason = "Assembles independent capture measurements at the report boundary."
)]
pub(super) fn measurement_report(
    scene: &CaptureScene,
    map_bytes: u64,
    revision: Option<String>,
    adapter: CaptureAdapterIdentity,
    sh_residency: Option<ShResidencyReport>,
    lightmap_residency: Option<LightmapResidencyReport>,
    cpu_samples_ms: Vec<f64>,
    timing_state: CaptureGpuTimingState,
    gpu_partial_frames: u32,
    gpu_windows: Vec<CaptureGpuTimingWindow>,
    cpu_stages: crate::cpu_timing::CpuStagesReport,
) -> MeasurementReport {
    let measurement = scene
        .measurement
        .as_ref()
        .expect("measurement report requires validated measurement scene");
    let (gpu_timing, partial_frames) =
        gpu_timing_report(timing_state, gpu_partial_frames, gpu_windows);
    let median_ms = percentile(&cpu_samples_ms, 0.5)
        .expect("validated measurement always has at least one CPU sample");
    let p95_ms = percentile(&cpu_samples_ms, 0.95)
        .expect("validated measurement always has at least one CPU sample");

    MeasurementReport {
        schema: MEASUREMENT_SCHEMA.into(),
        revision,
        map: MapReport {
            path: scene.map.clone(),
            bytes: map_bytes,
        },
        capture: CaptureReport {
            output: scene.output.clone(),
            resolution: scene.resolution,
            camera: CameraReport::from(&scene.camera),
            force_full_resident_sh_compose: scene.force_full_resident_sh_compose,
            animation_time_seconds: measurement_animation_time_seconds(
                u64::from(measurement.warmup_frames) + u64::from(measurement.sample_frames),
            ),
        },
        workload: WorkloadReport {
            warmup_frames: measurement.warmup_frames,
            sample_frames: measurement.sample_frames,
        },
        adapter: AdapterReport::from(adapter),
        renderer_accounted_sh: sh_residency.map(ShResidencyReportJson::from),
        renderer_accounted_lightmap: lightmap_residency.map(LightmapResidencyReportJson::from),
        renderer_accounted_reflection_probes: None,
        lightmap_streaming: None,
        planar_reflection: None,
        cpu_completion: CpuCompletionReport {
            unit: "milliseconds".into(),
            strategy: CPU_COMPLETION_STRATEGY.into(),
            cadence: CPU_COMPLETION_CADENCE.into(),
            samples_ms: cpu_samples_ms,
            median_ms,
            p95_ms,
        },
        gpu_timing: GpuTimingReport {
            availability: gpu_timing.availability,
            reason: gpu_timing.reason,
            windows: gpu_timing.windows,
            partial_frames,
        },
        cpu_stages,
        memory: None,
    }
}

impl MeasurementReport {
    /// Attach the probe rows and the probe preload's refusals; `None`
    /// (before full init) leaves the report without them.
    pub(super) fn with_reflection_probe_residency(
        mut self,
        residency: Option<ReflectionProbeResidencyReport>,
        preload: super::probes::CaptureProbeResidency,
    ) -> Self {
        self.renderer_accounted_reflection_probes =
            residency.map(|report| ReflectionProbeResidencyReportJson::new(report, preload));
        self
    }

    pub(super) fn with_lightmap_streaming(mut self, residency: CaptureLightmapResidency) -> Self {
        self.lightmap_streaming = Some(LightmapStreamingReportJson::from(residency));
        self
    }

    /// Attach the planar block; `None` (below very high) leaves the report
    /// as it was without planar.
    pub(super) fn with_planar_reflection(
        mut self,
        planar: Option<super::planar::CapturePlanarReport>,
    ) -> Self {
        self.planar_reflection = planar;
        self
    }

    /// Attach the memory block.
    pub(super) fn with_memory(mut self, memory: CaptureMemoryReport) -> Self {
        self.memory = Some(memory);
        self
    }
}

/// Interpolated percentile after ascending sort. This keeps even-sized median
/// values and p95 values stable and records raw samples for alternate analysis.
pub(super) fn percentile(samples: &[f64], fraction: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    debug_assert!((0.0..=1.0).contains(&fraction));
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = fraction * (sorted.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    let weight = rank - lower as f64;
    Some(sorted[lower] + (sorted[upper] - sorted[lower]) * weight)
}

fn gpu_timing_report(
    state: CaptureGpuTimingState,
    gpu_partial_frames: u32,
    windows: Vec<CaptureGpuTimingWindow>,
) -> (GpuTimingReportInner, Option<u32>) {
    let timing = match state {
        CaptureGpuTimingState::NotRequested => GpuTimingReportInner {
            availability: GpuTimingAvailability::NotRequested,
            reason: Some(GpuTimingReason::EnvDisabled),
            windows: None,
        },
        CaptureGpuTimingState::Unsupported => GpuTimingReportInner {
            availability: GpuTimingAvailability::Unsupported,
            reason: Some(GpuTimingReason::AdapterMissingTimestampFeatures),
            windows: None,
        },
        CaptureGpuTimingState::PlainBuildUnavailable => GpuTimingReportInner {
            availability: GpuTimingAvailability::PlainBuildUnavailable,
            reason: Some(GpuTimingReason::DevToolsAccessorUnavailable),
            windows: None,
        },
        CaptureGpuTimingState::Active if windows.is_empty() => GpuTimingReportInner {
            availability: GpuTimingAvailability::NotYetWindowed,
            reason: Some(GpuTimingReason::WindowNotComplete),
            windows: None,
        },
        CaptureGpuTimingState::Active => GpuTimingReportInner {
            availability: GpuTimingAvailability::Available,
            reason: None,
            windows: Some(
                windows
                    .into_iter()
                    .map(GpuTimingWindowReport::from)
                    .collect(),
            ),
        },
    };
    let partial_frames = if state == CaptureGpuTimingState::Active {
        (gpu_partial_frames != 0).then_some(gpu_partial_frames)
    } else {
        None
    };
    (timing, partial_frames)
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct MeasurementReport {
    schema: Cow<'static, str>,
    revision: Option<String>,
    map: MapReport,
    capture: CaptureReport,
    workload: WorkloadReport,
    adapter: AdapterReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    renderer_accounted_sh: Option<ShResidencyReportJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    renderer_accounted_lightmap: Option<LightmapResidencyReportJson>,
    /// The active level's reflection probe rows: colour mips, distance,
    /// share table and sums; empty rows for a level without probes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renderer_accounted_reflection_probes: Option<ReflectionProbeResidencyReportJson>,
    /// How the capture owned its lightmap blocks and how many were resident.
    #[serde(skip_serializing_if = "Option::is_none")]
    lightmap_streaming: Option<LightmapStreamingReportJson>,
    /// The planar mirror the capture ran: present at very high and ultra.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    planar_reflection: Option<super::planar::CapturePlanarReport>,
    cpu_completion: CpuCompletionReport,
    gpu_timing: GpuTimingReport,
    /// Renderer recording stages over complete post-warmup windows. Capture
    /// runs no tick or walk per sample, so only recording stages appear.
    cpu_stages: crate::cpu_timing::CpuStagesReport,
    /// What the device and process held after the sample frames, stamped
    /// static pose and with the SH streaming mode it was taken under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory: Option<CaptureMemoryReport>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct MapReport {
    path: String,
    bytes: u64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct CaptureReport {
    output: String,
    resolution: [u32; 2],
    camera: CameraReport,
    force_full_resident_sh_compose: bool,
    animation_time_seconds: f32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct CameraReport {
    position: [f32; 3],
    yaw_deg: f32,
    pitch_deg: f32,
    fov_deg: f32,
}

impl From<&CameraPose> for CameraReport {
    fn from(camera: &CameraPose) -> Self {
        Self {
            position: camera.position,
            yaw_deg: camera.yaw_deg,
            pitch_deg: camera.pitch_deg,
            fov_deg: camera.fov_deg,
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct WorkloadReport {
    warmup_frames: u32,
    sample_frames: u32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct AdapterReport {
    name: String,
    backend: String,
    device_type: String,
}

impl From<CaptureAdapterIdentity> for AdapterReport {
    fn from(adapter: CaptureAdapterIdentity) -> Self {
        Self {
            name: adapter.name,
            backend: adapter.backend,
            device_type: adapter.device_type,
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct CpuCompletionReport {
    unit: Cow<'static, str>,
    strategy: Cow<'static, str>,
    cadence: Cow<'static, str>,
    samples_ms: Vec<f64>,
    median_ms: f64,
    p95_ms: f64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct GpuTimingReport {
    availability: GpuTimingAvailability,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<GpuTimingReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    windows: Option<Vec<GpuTimingWindowReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    partial_frames: Option<u32>,
}

#[derive(Debug)]
struct GpuTimingReportInner {
    availability: GpuTimingAvailability,
    reason: Option<GpuTimingReason>,
    windows: Option<Vec<GpuTimingWindowReport>>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum GpuTimingAvailability {
    Available,
    NotRequested,
    Unsupported,
    PlainBuildUnavailable,
    NotYetWindowed,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum GpuTimingReason {
    EnvDisabled,
    AdapterMissingTimestampFeatures,
    DevToolsAccessorUnavailable,
    WindowNotComplete,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct GpuTimingWindowReport {
    /// Readbacks in the window; bounds every pass's `sampled_readbacks`.
    readbacks: u32,
    passes: Vec<GpuTimingPassReport>,
}

impl From<CaptureGpuTimingWindow> for GpuTimingWindowReport {
    fn from(window: CaptureGpuTimingWindow) -> Self {
        Self {
            readbacks: window.readbacks,
            passes: window
                .passes
                .into_iter()
                .map(|pass| GpuTimingPassReport {
                    label: pass.label.into(),
                    average_ms: pass.average_ms,
                    sampled_readbacks: pass.sampled_readbacks,
                    malformed_readbacks: pass.malformed_readbacks,
                })
                .collect(),
        }
    }
}

/// `average_ms` is the mean over `sampled_readbacks`, not over the window, so
/// summing passes over-counts conditional ones. It serializes as `null` when
/// the pass was not sampled, never as a zero-cost pass.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct GpuTimingPassReport {
    label: Cow<'static, str>,
    average_ms: Option<f32>,
    sampled_readbacks: u32,
    malformed_readbacks: u32,
}

#[cfg(test)]
mod tests {
    use super::super::scene::CaptureMeasurement;
    use super::super::view::DEFAULT_FOV_DEG;
    use super::*;
    use postretro_level_format::lightmap_pool::PerPool;
    use serde_json::Value;

    use crate::render::{
        ResidencyAllocation, ResidencyAllocationShape, ResidencyAllocationState, ResidencySource,
        ShStreamingLifecycleSummary,
    };

    fn scene_with_measurement() -> CaptureScene {
        CaptureScene {
            map: "content/dev/maps/test.prl".into(),
            camera: CameraPose {
                position: [1.0, 2.0, 3.0],
                yaw_deg: 45.0,
                pitch_deg: -10.0,
                fov_deg: DEFAULT_FOV_DEG,
            },
            resolution: [1280, 720],
            output: "capture.png".into(),
            force_active: None,
            force_promotion: None,
            force_full_resident_sh_compose: false,
            light_term_mask: None,
            force_missing_lightmap_blocks: Vec::new(),
            lightmap_pool_layers: None,
            mask_pool_layers: None,
            reflection_quality: None,
            surface_depth_range: None,
            reflection_style: None,
            specular_style: None,
            reflection_march: None,
            planar_reflection: None,
            ghost_styles: None,
            ghost_transparency: None,
            force_movers: None,
            model_glow: None,
            sky: None,
            measurement: Some(CaptureMeasurement {
                report: "capture.json".into(),
                warmup_frames: 2,
                sample_frames: 121,
            }),
        }
    }

    fn adapter() -> CaptureAdapterIdentity {
        CaptureAdapterIdentity {
            name: "Test Adapter".into(),
            backend: "Metal".into(),
            device_type: "IntegratedGpu".into(),
            driver: "Test Driver 1.0".into(),
            software: false,
        }
    }

    fn as_json(report: MeasurementReport) -> Value {
        serde_json::to_value(report).expect("report must serialize")
    }

    #[test]
    fn percentile_interpolates_median_and_p95() {
        let samples = [4.0, 1.0, 3.0, 2.0];
        assert_eq!(percentile(&samples, 0.5), Some(2.5));
        assert!(
            (percentile(&samples, 0.95).expect("p95") - 3.85).abs() < 1.0e-12,
            "p95 uses an interpolated rank"
        );
        assert_eq!(percentile(&[], 0.5), None);
    }

    #[test]
    fn report_omits_optional_sh_accounting_when_no_level_report_exists() {
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            None,
            adapter(),
            None,
            None,
            vec![1.0],
            CaptureGpuTimingState::NotRequested,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));

        assert_eq!(json["schema"], MEASUREMENT_SCHEMA);
        assert!(json.get("renderer_accounted_sh").is_none());
        assert!(json.get("renderer_accounted_lightmap").is_none());
        assert_eq!(json["gpu_timing"]["availability"], "not-requested");
        assert_eq!(json["gpu_timing"]["reason"], "env-disabled");
        assert!(json["gpu_timing"].get("windows").is_none());
    }

    #[test]
    fn report_serializes_lightmap_family_rows_with_the_meter_bytes() {
        let row = |name: &'static str, bytes: u64| ResidencyAllocation {
            name,
            sources: vec![ResidencySource::Section(25)],
            bytes,
            state: ResidencyAllocationState::Data,
            shape: ResidencyAllocationShape::Texture {
                format: "Rgba16Float",
                dimension: "D2",
                extent: [1024, 1024, 3],
            },
        };
        let meter = LightmapResidencyReport {
            allocations: vec![
                row("animated_irradiance", 25_165_824),
                row("animated_direction", 12_582_912),
            ],
            total_bytes: 37_748_736,
            retiring_bytes: 0,
        };
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            None,
            adapter(),
            None,
            Some(meter),
            vec![1.0],
            CaptureGpuTimingState::NotRequested,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));

        let lightmap = &json["renderer_accounted_lightmap"];
        assert_eq!(lightmap["total_bytes"], 37_748_736);
        assert_eq!(lightmap["rows"][0]["name"], "animated_irradiance");
        assert_eq!(lightmap["rows"][0]["bytes"], 25_165_824);
        assert_eq!(lightmap["rows"][1]["name"], "animated_direction");
        assert_eq!(lightmap["rows"][1]["bytes"], 12_582_912);
        assert_eq!(lightmap["rows"][0]["shape"]["extent"][2], 3);
    }

    #[test]
    fn report_carries_lightmap_streaming_residency_when_attached() {
        let report = || {
            measurement_report(
                &scene_with_measurement(),
                99,
                None,
                adapter(),
                None,
                None,
                vec![1.0],
                CaptureGpuTimingState::NotRequested,
                0,
                Vec::new(),
                crate::cpu_timing::capture_stages_report(
                    postretro_stage_timing::TimingGate::OFF,
                    &[],
                    0,
                ),
            )
        };
        assert!(as_json(report()).get("lightmap_streaming").is_none());

        let json = as_json(report().with_lightmap_streaming(CaptureLightmapResidency {
            mode: super::super::lightmap::CaptureLightmapMode::Stream,
            block_count: 198,
            resident_blocks: 41,
            forced_missing_blocks: 1,
            pool_layers: Some(PerPool {
                lightmap: 3,
                mask: 2,
            }),
            counters: None,
        }));
        let lightmap = &json["lightmap_streaming"];
        assert_eq!(lightmap["mode"], "stream");
        assert_eq!(lightmap["block_count"], 198);
        assert_eq!(lightmap["resident_blocks"], 41);
        assert_eq!(lightmap["forced_missing_blocks"], 1);
        assert_eq!(lightmap["pool_layers"], 3);
        assert_eq!(lightmap["mask_pool_layers"], 2);
        assert!(
            !lightmap.to_string().contains("cap"),
            "the report names no cap: {lightmap}"
        );
        assert!(lightmap.get("counters").is_none(), "no counters, no object");
    }

    // The probe family reaches the report.
    #[test]
    fn report_carries_reflection_probe_rows_when_attached() {
        let report = || {
            measurement_report(
                &scene_with_measurement(),
                99,
                None,
                adapter(),
                None,
                None,
                vec![1.0],
                CaptureGpuTimingState::NotRequested,
                0,
                Vec::new(),
                crate::cpu_timing::capture_stages_report(
                    postretro_stage_timing::TimingGate::OFF,
                    &[],
                    0,
                ),
            )
        };
        use super::super::probes::CaptureProbeResidency;
        let resident = CaptureProbeResidency::default();
        let before_full_init = as_json(report().with_reflection_probe_residency(None, resident));
        assert!(
            before_full_init
                .get("renderer_accounted_reflection_probes")
                .is_none()
        );
        let probes = ReflectionProbeResidencyReport {
            allocations: vec![ResidencyAllocation {
                name: "probe_sums",
                sources: vec![ResidencySource::Section(54), ResidencySource::Derived],
                bytes: 24_576,
                state: ResidencyAllocationState::Data,
                shape: ResidencyAllocationShape::Buffer {
                    binding_bytes: 24_576,
                },
            }],
            total_bytes: 24_576,
            mode: Some(postretro_level_loader::ReflectionProbeStreamingMode::AllResident),
            ..ReflectionProbeResidencyReport::EMPTY
        };
        let json = as_json(report().with_reflection_probe_residency(Some(probes), resident));
        let probes = &json["renderer_accounted_reflection_probes"];
        assert_eq!(probes["total_bytes"], 24_576);
        assert_eq!(probes["mode"], "all-resident");
        assert_eq!(probes["rows"][0]["name"], "probe_sums");
        assert_eq!(probes["rows"][0]["bytes"], 24_576);
        assert!(
            probes.get("refused_probes").is_none(),
            "all-resident refuses nothing"
        );
        let empty = as_json(report().with_reflection_probe_residency(
            Some(ReflectionProbeResidencyReport::EMPTY),
            resident,
        ));
        assert_eq!(
            empty["renderer_accounted_reflection_probes"]["total_bytes"],
            0
        );
        assert!(
            empty["renderer_accounted_reflection_probes"]
                .get("mode")
                .is_none(),
            "no probes, no mode"
        );
    }

    #[test]
    fn report_identifies_compose_mode_and_derived_animation_time() {
        let mut scene = scene_with_measurement();
        scene.force_full_resident_sh_compose = true;
        let json = as_json(measurement_report(
            &scene,
            99,
            None,
            adapter(),
            None,
            None,
            vec![1.0],
            CaptureGpuTimingState::NotRequested,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));

        assert_eq!(json["capture"]["force_full_resident_sh_compose"], true);
        let actual = json["capture"]["animation_time_seconds"]
            .as_f64()
            .expect("animation time serializes as a number");
        let expected = f64::from(measurement_animation_time_seconds(123));
        assert!((actual - expected).abs() < f64::EPSILON);
    }

    #[test]
    fn report_preserves_real_zero_byte_sh_rows_without_inventing_absent_rows() {
        let accounting = ShResidencyReport {
            allocations: vec![ResidencyAllocation {
                name: "real_zero_byte_buffer",
                sources: vec![ResidencySource::Section(34)],
                bytes: 0,
                state: ResidencyAllocationState::Data,
                shape: ResidencyAllocationShape::Buffer { binding_bytes: 0 },
            }],
            total_bytes: 0,
            host_rows: Vec::new(),
            streaming: None,
            streaming_lifecycle: None,
        };
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            Some("abc123".into()),
            adapter(),
            Some(accounting),
            None,
            vec![1.0],
            CaptureGpuTimingState::PlainBuildUnavailable,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));

        assert_eq!(
            json["renderer_accounted_sh"]["rows"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(json["renderer_accounted_sh"]["rows"][0]["bytes"], 0);
        assert_eq!(
            json["gpu_timing"]["availability"],
            "plain-build-unavailable"
        );
        assert_eq!(
            json["gpu_timing"]["reason"],
            "dev-tools-accessor-unavailable"
        );
    }

    #[test]
    fn report_serializes_distinct_streaming_capacity_lifetimes() {
        let accounting = ShResidencyReport {
            allocations: Vec::new(),
            total_bytes: 0,
            host_rows: Vec::new(),
            streaming: None,
            streaming_lifecycle: None,
        }
        .with_streaming_summary(ShStreamingAllocationSummary {
            fixed_metadata_bytes: 11,
            whole_resident_scatter_bytes: 13,
            active_capacity_bytes: 17,
            logical_occupancy_bytes: 5,
            retiring_capacity_bytes: 19,
            replacement_peak_bytes: 36,
        });
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            Some("abc123".into()),
            adapter(),
            Some(accounting),
            None,
            vec![1.0],
            CaptureGpuTimingState::PlainBuildUnavailable,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));
        let streaming = &json["renderer_accounted_sh"]["streaming"];
        assert_eq!(streaming["fixed_metadata_bytes"], 11);
        assert_eq!(streaming["whole_resident_scatter_bytes"], 13);
        assert_eq!(streaming["active_capacity_bytes"], 17);
        assert_eq!(streaming["logical_occupancy_bytes"], 5);
        assert_eq!(streaming["retiring_capacity_bytes"], 19);
        assert_eq!(streaming["replacement_peak_bytes"], 36);
        assert_eq!(json["renderer_accounted_sh"]["total_bytes"], 47);
    }

    #[test]
    fn report_serializes_live_streaming_policy_and_cpu_phase_ledgers() {
        let accounting = ShResidencyReport {
            allocations: Vec::new(),
            total_bytes: 0,
            host_rows: Vec::new(),
            streaming: None,
            streaming_lifecycle: None,
        }
        .with_streaming_lifecycle_summary(ShStreamingLifecycleSummary {
            encoded_current_bytes: 1,
            encoded_high_water_upper_bound_bytes: 2,
            decoding_current_bytes: 3,
            decoding_high_water_upper_bound_bytes: 4,
            ready_current_bytes: 5,
            ready_high_water_upper_bound_bytes: 6,
            permits_in_use: 2,
            target_clusters: 7,
            absent_clusters: 1,
            queued_clusters: 2,
            ready_clusters: 3,
            installed_uncomposed_clusters: 4,
            sampleable_clusters: 5,
            failed_clusters: 6,
            misses: 9,
            miss_buckets: postretro_renderer::ShMissBuckets {
                device_limited: 7,
                waiting_on_stream: 2,
                ..Default::default()
            },
            mirror_misses: 6,
            installs: 8,
            evictions: 9,
            retries: 10,
            lead_clusters: 8,
            reads_issued: 11,
            coalesced_reads: 3,
            gap_bytes: 12,
            read_latency_p95_ms: 4.5,
            budget_limited_drains: 13,
            install_cpu_max_drain_micros: 14,
            install_cpu_max_steady_drain_micros: 15,
            pool_growth_cpu_micros: 16,
            indirect_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 17,
                entry_rows_composed: 16,
                dispatches: 1,
                lagged_rows_composed: 4,
                resident_rows_still_lagging: 5,
            },
            static_direct_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 18,
                entry_rows_composed: 17,
                dispatches: 2,
                lagged_rows_composed: 6,
                resident_rows_still_lagging: 7,
            },
            animated_direct_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 19,
                entry_rows_composed: 18,
                dispatches: 3,
                lagged_rows_composed: 8,
                resident_rows_still_lagging: 9,
            },
            compose_planning_cpu_micros: 20,
            ..ShStreamingLifecycleSummary::default()
        });
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            Some("abc123".into()),
            adapter(),
            Some(accounting),
            None,
            vec![1.0],
            CaptureGpuTimingState::PlainBuildUnavailable,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));
        let lifecycle = &json["renderer_accounted_sh"]["streaming_lifecycle"];
        assert_eq!(lifecycle["encoded_current_bytes"], 1);
        assert_eq!(lifecycle["ready_high_water_upper_bound_bytes"], 6);
        assert_eq!(lifecycle["permits_in_use"], 2);
        assert_eq!(lifecycle["sampleable_clusters"], 5);
        assert_eq!(lifecycle["miss_device_limited"], 7);
        // The wait's bucket beside the others (AC 35).
        assert_eq!(lifecycle["miss_waiting_on_stream"], 2);
        assert_eq!(lifecycle["misses"], 9);
        assert_eq!(lifecycle["mirror_misses"], 6, "counted in no miss bucket");
        assert_eq!(lifecycle["miss_unit"], "episodes");
        assert_eq!(lifecycle["retries"], 10);
        assert_eq!(lifecycle["lead_clusters"], 8);
        assert_eq!(lifecycle["reads_issued"], 11);
        assert_eq!(lifecycle["coalesced_reads"], 3);
        assert_eq!(lifecycle["gap_bytes"], 12);
        assert_eq!(lifecycle["read_latency_p95_ms"], 4.5);
        assert_eq!(lifecycle["budget_limited_drains"], 13);
        assert_eq!(lifecycle["install_cpu_max_drain_micros"], 14);
        assert_eq!(lifecycle["install_cpu_max_steady_drain_micros"], 15);
        assert_eq!(lifecycle["pool_growth_cpu_micros"], 16);
        assert_eq!(lifecycle["pool_growth_bytes"], 0);
        assert_eq!(lifecycle["indirect_compose"]["rows_composed"], 17);
        assert_eq!(lifecycle["indirect_compose"]["entry_rows_composed"], 16);
        assert_eq!(lifecycle["indirect_compose"]["dispatches"], 1);
        assert_eq!(
            lifecycle["static_direct_compose"]["lagged_rows_composed"],
            6
        );
        assert_eq!(
            lifecycle["animated_direct_compose"]["resident_rows_still_lagging"],
            9
        );
        assert_eq!(lifecycle["compose_planning_cpu_micros"], 20);
    }

    #[test]
    fn timing_availability_uses_setup_precedence_before_window_progress() {
        for (state, availability, reason) in [
            (
                CaptureGpuTimingState::NotRequested,
                "not-requested",
                "env-disabled",
            ),
            (
                CaptureGpuTimingState::Unsupported,
                "unsupported",
                "adapter-missing-timestamp-features",
            ),
            (
                CaptureGpuTimingState::PlainBuildUnavailable,
                "plain-build-unavailable",
                "dev-tools-accessor-unavailable",
            ),
            (
                CaptureGpuTimingState::Active,
                "not-yet-windowed",
                "window-not-complete",
            ),
        ] {
            let json = as_json(measurement_report(
                &scene_with_measurement(),
                99,
                None,
                adapter(),
                None,
                None,
                vec![1.0],
                state,
                0,
                Vec::new(),
                crate::cpu_timing::capture_stages_report(
                    postretro_stage_timing::TimingGate::OFF,
                    &[],
                    0,
                ),
            ));
            assert_eq!(json["gpu_timing"]["availability"], availability);
            assert_eq!(json["gpu_timing"]["reason"], reason);
        }
    }

    #[test]
    fn active_timing_reports_completed_windows_once_and_only_trailing_partial_count() {
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            None,
            adapter(),
            None,
            None,
            vec![1.0],
            CaptureGpuTimingState::Active,
            1,
            vec![CaptureGpuTimingWindow {
                readbacks: 120,
                passes: vec![crate::render::CaptureGpuTimingPass {
                    label: "forward",
                    average_ms: Some(2.5),
                    sampled_readbacks: 117,
                    malformed_readbacks: 3,
                }],
            }],
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));

        assert_eq!(json["gpu_timing"]["availability"], "available");
        assert!(json["gpu_timing"].get("reason").is_none());
        assert_eq!(json["gpu_timing"]["windows"].as_array().unwrap().len(), 1);
        assert_eq!(json["gpu_timing"]["partial_frames"], 1);
    }

    #[test]
    fn timing_pass_report_carries_sample_counts_and_nulls_an_unsampled_average() {
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            None,
            adapter(),
            None,
            None,
            vec![1.0],
            CaptureGpuTimingState::Active,
            0,
            vec![CaptureGpuTimingWindow {
                readbacks: 120,
                passes: vec![
                    crate::render::CaptureGpuTimingPass {
                        label: "forward",
                        average_ms: Some(2.5),
                        sampled_readbacks: 117,
                        malformed_readbacks: 3,
                    },
                    crate::render::CaptureGpuTimingPass {
                        label: "animated_lm_compose",
                        average_ms: None,
                        sampled_readbacks: 0,
                        malformed_readbacks: 0,
                    },
                ],
            }],
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));

        let window = &json["gpu_timing"]["windows"][0];
        assert_eq!(window["readbacks"], 120);
        let forward = &window["passes"][0];
        let forward_ms = forward["average_ms"].as_f64().unwrap();
        assert!((forward_ms - 2.5).abs() < 1e-6, "{forward_ms}");
        assert_eq!(forward["sampled_readbacks"], 117);
        assert_eq!(forward["malformed_readbacks"], 3);
        let unsampled = &window["passes"][1];
        assert!(
            unsampled["average_ms"].is_null(),
            "unsampled pass must not report zero cost: {unsampled}"
        );
        assert_eq!(unsampled["sampled_readbacks"], 0);
    }

    #[test]
    fn partial_timing_frames_follow_readbacks_not_requested_sample_count() {
        // The scene requests 121 frames. A dropped readback can leave a
        // completed 120-readback window and no trailing partial sample.
        let json = as_json(measurement_report(
            &scene_with_measurement(),
            99,
            None,
            adapter(),
            None,
            None,
            vec![1.0],
            CaptureGpuTimingState::Active,
            0,
            vec![CaptureGpuTimingWindow {
                readbacks: 120,
                passes: Vec::new(),
            }],
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::OFF,
                &[],
                0,
            ),
        ));
        assert_eq!(json["workload"]["sample_frames"], 121);
        assert!(json["gpu_timing"].get("partial_frames").is_none());
    }

    #[test]
    fn measurement_report_round_trips_with_cpu_stages() {
        let report = measurement_report(
            &scene_with_measurement(),
            99,
            Some("abc123".to_string()),
            adapter(),
            None,
            None,
            vec![1.0, 2.0],
            CaptureGpuTimingState::NotRequested,
            0,
            Vec::new(),
            crate::cpu_timing::capture_stages_report(
                postretro_stage_timing::TimingGate::ON,
                &[],
                12,
            ),
        );
        let text = serde_json::to_string_pretty(&report).expect("serialize report");
        let back: MeasurementReport = serde_json::from_str(&text).expect("parse report");
        assert_eq!(back, report);
        let json = as_json(report);
        assert_eq!(json["schema"], "postretro.capture.measurement.v3");
        assert_eq!(json["cpu_stages"]["availability"], "not-yet-windowed");
        assert_eq!(json["cpu_stages"]["partial_frames"], 12);
    }
}
