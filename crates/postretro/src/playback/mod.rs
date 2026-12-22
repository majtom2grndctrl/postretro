// Camera-route playback: flies the windowed camera along a pose file, one
// pose per presented world frame, and writes a per-frame record.
// See: context/lib/rendering_pipeline.md §11, §12 · context/lib/boot_sequence.md §1 (Settling)

mod args;
mod lifecycle;
mod marks;
mod memory;
mod pacing;
mod record;
mod recording;
mod recording_hooks;
mod route;
mod run;
mod sample;
mod stall;
mod window;

use std::time::{Duration, Instant};

use glam::Vec3;
use postretro_camera_route::PoseFile;
use postretro_level_format::lightmap_pool::PerPool;
use postretro_renderer::{PlaybackDrainCounters, PresentChoice};

use crate::probe_streaming::plan_budget::ProbePlanCounters;

use crate::app::world_less_frame::HeldLevelView;
use crate::camera::RenderCamera;
use crate::session::level_streaming::DrainAdmission;

use args::{Pacing, PlaybackArgs};
pub(crate) use marks::ChangeKind;
use marks::{LifeWatch, Marks};
use memory::PlaybackMemory;
use record::PlaybackRecord;
use recording::Recorder;
use run::{Clock, RouteRun};
use stall::StallWatch;
use window::PlaybackWindows;

/// The memory window event and the record, as memory readers.
#[cfg(all(test, feature = "observe-live"))]
pub(crate) use memory::tests::{through_memory_window_event, through_playback_record};

/// The pose a playing route draws this frame, at the route's projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RouteView {
    pub(crate) eye: Vec3,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    /// Base horizontal FOV, radians: the pose file's.
    pub(crate) hfov: f32,
}

impl RouteView {
    /// The held view a Settling frame streams from: this pose with no
    /// view-feel offset, at the window's aspect.
    fn held_view(self, aspect: f32) -> HeldLevelView {
        HeldLevelView {
            camera: RenderCamera::with_base_hfov(
                self.eye,
                aspect,
                self.yaw,
                self.pitch,
                0.0,
                Vec3::ZERO,
                0.0,
                self.hfov,
            ),
        }
    }
}

/// `--camera-route` playback or `--record-camera-route` recording for one
/// session. Inactive unless the launch named a pose file; inactive, a hook
/// does no allocation or work beyond a few `Option` checks.
#[derive(Default)]
pub(crate) struct Playback {
    active: Option<Box<ActivePlayback>>,
    /// `--record-camera-route`: never beside `active`.
    recording: Option<Box<Recorder>>,
    /// Armed at launch for a measurement run, until its first world frame.
    stall: Option<StallWatch>,
    /// The event loop waits until the stall deadline while armed; the flag
    /// restores the default wait once it disarms.
    waiting_on_stall: bool,
    /// The run ended: every hook holding the event loop exits it.
    exit_pending: bool,
    /// `--present-mode`: the renderer's present mode from its first frame,
    /// for any session, a route or not.
    present: PresentChoice,
    /// `--lightmap-first-generation`: each streamed lightmap pool's first
    /// generation for every level the session loads, for growth tests.
    lightmap_first_generation: PerPool<Option<u32>>,
    /// `--sh-first-generation`: each streamed level's first SH dense
    /// generation, in slots, for growth tests.
    sh_first_generation: Option<u32>,
}

struct ActivePlayback {
    args: PlaybackArgs,
    file: PoseFile,
    hfov: f32,
    run: RouteRun,
    record: PlaybackRecord,
    /// The telemetry windows the record's rows close.
    windows: PlaybackWindows,
    /// The memory windows beside them, and the span before the first row.
    memory: PlaybackMemory,
    marks: Marks,
    life: LifeWatch,
    /// Why the installed level refused the route, until a Settling frame
    /// stops the run before any world frame.
    refusal: Option<String>,
    /// The current world frame presented.
    presented: bool,
    /// The current world frame ran the level streaming step.
    streamed: bool,
    /// When the previous world frame of this run began.
    last_frame_start: Option<Instant>,
    /// The current world frame's interval from the previous one.
    frame_interval_us: Option<u64>,
    /// What the current world frame's streaming step admitted.
    admission: DrainAdmission,
    /// The renderer's drain counters as the current world frame began.
    drain_before: PlaybackDrainCounters,
    /// The probe plans' counters as the current world frame began; `None`
    /// when probes do not stream.
    probe_plan_before: Option<ProbePlanCounters>,
}

impl Playback {
    /// Reads the playback flags and loads the pose file. A bad flag, file or
    /// launch stops it: it prints the reason and exits 1, before any window.
    pub(crate) fn from_args_or_exit(args: &[String]) -> Self {
        match Self::from_args(args, Instant::now()) {
            Ok(playback) => playback,
            Err(err) => {
                eprintln!("[Playback] {err}");
                crate::telemetry::end_run_before_exit(1, &format!("camera route: {err}"));
                std::process::exit(1);
            }
        }
    }

    fn from_args(launch: &[String], launched: Instant) -> Result<Self, String> {
        let present = args::present_choice(launch)?;
        let lightmap_first_generation = args::lightmap_first_generation(launch)?;
        let sh_first_generation = args::sh_first_generation(launch)?;
        if let Some(slots) = sh_first_generation {
            log::info!(
                "[Playback] SH probe pools seeded at {slots} dense slot(s) for every streamed \
                 level: a growth test, not the level's own sizing"
            );
        }
        if let PerPool {
            lightmap: Some(lightmap),
            mask: Some(mask),
        } = lightmap_first_generation
        {
            log::info!(
                "[Playback] lightmap pools seeded at {lightmap} lightmap and {mask} mask layer(s) \
                 for every streamed level: a growth test, not the level's own sizing"
            );
        }
        // Output paths are checked now, before any window, so a run never
        // plays to the end to find it cannot write.
        let cwd = || {
            std::env::current_dir().map_err(|err| format!("reading the working directory: {err}"))
        };
        let Some(args) = args::playback_args(launch)? else {
            let mut playback = Self {
                present,
                lightmap_first_generation,
                sh_first_generation,
                ..Self::default()
            };
            if let Some(record) = args::record_args(launch)? {
                args::check_record_path(&record.path, &cwd()?)?;
                log::info!(
                    "[Playback] recording a camera route to {}: the first gameplay level's world frames, stall timeout {} s",
                    record.path.display(),
                    record.stall_timeout.as_secs_f64(),
                );
                playback.arm_stall(launched, record.stall_timeout);
                playback.recording = Some(Box::new(Recorder::new(record.path)));
            }
            return Ok(playback);
        };
        args::check_report_path(&args.report, &args.poses, &cwd()?)?;
        let file = route::load_route(&args.poses)?;
        log::info!(
            "[Playback] camera route {}: {} poses at {}°, hold {} frames, {} pacing, stall timeout {} s, record {}",
            args.poses.display(),
            file.poses.len(),
            file.header.projection.hfov_degrees,
            args.hold,
            args.pacing.key(),
            args.stall_timeout.as_secs_f64(),
            args.report.display(),
        );
        let clock = match args.pacing {
            Pacing::FrameLocked => Clock::FrameLocked,
            Pacing::WallClock => Clock::WallClock {
                cadence_hz: f64::from(file.header.cadence_hz),
                cut: file.poses.iter().map(|pose| pose.cut).collect(),
            },
        };
        // The pawn hold stays `spawn` until the route's level installs and
        // names what its start pose, if any, moved.
        let record = PlaybackRecord::new(&args, &file);
        let mut playback = Self {
            present,
            lightmap_first_generation,
            sh_first_generation,
            ..Self::default()
        };
        playback.arm_stall(launched, args.stall_timeout);
        playback.active = Some(Box::new(ActivePlayback {
            hfov: file.header.projection.hfov_degrees.to_radians(),
            run: RouteRun::new(args.hold, file.poses.len(), clock),
            record,
            windows: PlaybackWindows::default(),
            memory: PlaybackMemory::default(),
            marks: Marks::default(),
            life: LifeWatch::default(),
            args,
            file,
            refusal: None,
            presented: false,
            streamed: false,
            last_frame_start: None,
            frame_interval_us: None,
            admission: DrainAdmission::default(),
            drain_before: PlaybackDrainCounters::default(),
            probe_plan_before: None,
        }));
        Ok(playback)
    }

    /// The launch present mode the renderer builds its surface with.
    pub(crate) fn present_choice(&self) -> PresentChoice {
        self.present
    }

    /// Each streamed lightmap pool's first generation for the session's
    /// levels; `None` keeps a level's own sizing.
    pub(crate) fn lightmap_first_generation(&self) -> PerPool<Option<u32>> {
        self.lightmap_first_generation
    }

    pub(crate) fn sh_first_generation(&self) -> Option<u32> {
        self.sh_first_generation
    }

    /// Arms the stall timeout from launch, for playback or recording.
    pub(crate) fn arm_stall(&mut self, launched: Instant, timeout: Duration) {
        self.stall = Some(StallWatch::arm(launched, timeout));
    }

    /// Armed and not ended: gameplay input stays suspended and the pause
    /// menu stays shut, so nothing moves the pawn or covers a measured frame.
    pub(crate) fn captures_gameplay(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.run.is_playing())
    }

    /// The pose this world frame draws, between its begin and end hooks.
    pub(crate) fn route_view(&self) -> Option<RouteView> {
        let active = self.active.as_ref()?;
        let plan = active.run.current()?;
        active.view(plan.pose, plan.blend)
    }

    /// The current world frame's present: it presented the world, or not.
    /// Any present also tells the stall timeout the window is alive.
    pub(crate) fn note_presented(&mut self, presented: bool) {
        if presented {
            self.note_any_present();
        }
        if let Some(active) = self.active.as_mut() {
            active.presented = presented;
        }
        // A recording's first world frame disarms the stall timeout.
        if let Some(recording) = self.recording.as_mut()
            && recording.note_presented(presented)
        {
            log::info!(
                "[Playback] recording the camera route from this world frame to {}",
                recording.path().display(),
            );
            self.stall = None;
        }
    }

    /// The current world frame ran the level streaming step and admitted
    /// `admission`: one that then presents nothing writes a no-draw row.
    pub(crate) fn note_streamed(&mut self, admission: DrainAdmission) {
        if let Some(active) = self.active.as_mut() {
            active.streamed = true;
            active.admission = admission;
        }
    }

    /// A splash, loading, Settling, frontend or first-launch panel frame
    /// presented.
    pub(crate) fn note_any_present(&mut self) {
        if let Some(stall) = self.stall.as_mut() {
            stall.note_present();
        }
    }

    /// The window was hidden or shown again (`WindowEvent::Occluded`).
    pub(crate) fn note_occluded(&mut self, occluded: bool) {
        if let Some(active) = self.active.as_mut() {
            active.marks.note_occluded(occluded);
        }
    }

    /// A mid-run change landed: every row from the next one on carries it.
    /// Before the first row it changes nothing the record compares.
    pub(crate) fn note_change(&mut self, kind: ChangeKind) {
        if let Some(active) = self.active.as_mut()
            && active.run.writes_rows()
        {
            log::info!("[Playback] mid-route change: {}", kind.key());
            active.marks.note_change(kind);
        }
    }
}

impl ActivePlayback {
    /// Pose `pose`, `blend` of the way to the next one.
    fn view(&self, pose: usize, blend: f32) -> Option<RouteView> {
        let from = self.file.poses.get(pose)?;
        let (eye, yaw, pitch) = match self.file.poses.get(pose + 1) {
            Some(to) => pacing::interpolate(from, to, blend),
            None => (from.eye, from.yaw, from.pitch),
        };
        Some(RouteView {
            eye,
            yaw,
            pitch,
            hfov: self.hfov,
        })
    }
}

#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod recording_tests;
#[cfg(test)]
mod tests;
