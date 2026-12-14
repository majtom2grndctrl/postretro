// The streamed lightmap pools' planning worker: one renderer-owned thread that runs repack and growth chains off the frame thread.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The thread runs only plan requests and drops of state the model let go of,
// so a request never queues behind decode or level-load work, which runs on
// other threads. Among its own jobs a request runs first: on each wake the
// worker takes every queued job and runs the requests ahead of the drops. A
// job already running is the most a request waits behind. Dropping the worker
// closes its queue and waits on nothing: the thread finishes the job in hand,
// whose cancel flag is set, and exits. This file names no GPU type: planning
// reads the model and nothing else.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use postretro_render_cpu::lightmap_pool::{
    PlanCancel, PlanRequest, PlannedChain, RetiredPlanState,
};

enum Job {
    Plan(PlanRequest),
    Drop(Vec<RetiredPlanState>),
    /// Test-only: the worker parks until the sender lets go, and records
    /// which job it ran in order.
    #[cfg(test)]
    Park {
        parked: Sender<()>,
        release: Receiver<()>,
    },
}

/// The worker thread and its two channels.
pub(super) struct PlanWorker {
    jobs: Option<Sender<Job>>,
    results: Receiver<PlannedChain>,
    /// The request last sent, to cancel when the worker is dropped.
    out: Option<PlanCancel>,
    thread: Option<JoinHandle<()>>,
    #[cfg(test)]
    ran: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl PlanWorker {
    pub(super) fn spawn() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (send_result, results) = channel();
        #[cfg(test)]
        let ran = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        #[cfg(test)]
        let log = std::sync::Arc::clone(&ran);
        let thread = std::thread::Builder::new()
            .name("lightmap plan worker".into())
            .spawn(move || {
                let mut queued = Vec::new();
                while let Ok(job) = inbox.recv() {
                    queued.push(job);
                    while let Ok(job) = inbox.try_recv() {
                        queued.push(job);
                    }
                    // Requests first, in the order they came; then the rest.
                    queued.sort_by_key(|job| !matches!(job, Job::Plan(_)));
                    for job in queued.drain(..) {
                        match job {
                            Job::Plan(request) => {
                                #[cfg(test)]
                                log.lock().expect("plan log").push("plan");
                                if let Some(chain) = request.run() {
                                    // A closed result channel means the
                                    // level is gone: the chain drops here.
                                    let _ = send_result.send(chain);
                                }
                            }
                            Job::Drop(retired) => {
                                #[cfg(test)]
                                log.lock().expect("plan log").push("drop");
                                drop(retired);
                            }
                            #[cfg(test)]
                            Job::Park { parked, release } => {
                                log.lock().expect("plan log").push("park");
                                let _ = parked.send(());
                                let _ = release.recv();
                            }
                        }
                    }
                }
            })
            .expect("spawn the lightmap plan worker");
        Self {
            jobs: Some(jobs),
            results,
            out: None,
            thread: Some(thread),
            #[cfg(test)]
            ran,
        }
    }

    /// Send a request. The model's last one is never queued twice.
    pub(super) fn request(&mut self, request: PlanRequest) {
        self.out = Some(request.cancel_flag());
        self.send(Job::Plan(request));
    }

    /// Drop `retired` on the worker, off the frame thread.
    pub(super) fn retire(&self, retired: Vec<RetiredPlanState>) {
        if !retired.is_empty() {
            self.send(Job::Drop(retired));
        }
    }

    /// A result, if one is in. Never waits.
    pub(super) fn try_result(&self) -> Option<PlannedChain> {
        self.results.try_recv().ok()
    }

    /// The next result, waiting for it: only the synchronous preload and
    /// test harnesses call this. `None` when the worker is gone.
    pub(super) fn wait_result(&self) -> Option<PlannedChain> {
        self.results.recv().ok()
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // A worker that panicked dropped its queue: the job drops here,
            // and the plan never lands, which a held level reports.
            let _ = jobs.send(job);
        }
    }

    /// Park the worker until the returned sender lets go, for
    /// handshake-ordered tests. Returns once the worker is parked.
    #[cfg(test)]
    pub(super) fn park(&self) -> Sender<()> {
        let (release, waits) = channel();
        let (parked, is_parked) = channel();
        self.send(Job::Park {
            parked,
            release: waits,
        });
        is_parked.recv().expect("the worker parks");
        release
    }

    /// The cancel flag of the request out, if any.
    #[cfg(test)]
    pub(super) fn out_cancel(&self) -> Option<PlanCancel> {
        self.out.clone()
    }

    /// The jobs the worker ran, in order.
    #[cfg(test)]
    pub(super) fn ran(&self) -> Vec<&'static str> {
        self.ran.lock().expect("plan log").clone()
    }

    /// Close the queue and wait for the thread, for tests that count what it
    /// ran.
    #[cfg(test)]
    pub(super) fn join(mut self) -> Vec<&'static str> {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the plan worker ran to its end");
        }
        self.ran()
    }
}

impl Drop for PlanWorker {
    /// Level unload or reload: the request in hand stops at its next cancel
    /// check, the queue closes, and nothing waits for the thread.
    fn drop(&mut self) {
        if let Some(out) = self.out.take() {
            out.cancel();
        }
        self.jobs = None;
        drop(self.thread.take());
    }
}

#[cfg(test)]
mod tests {
    use postretro_level_loader::{LightmapBlockClass, LightmapTarget};
    use postretro_render_cpu::lightmap_pool::{
        DrainRequest, LightmapPoolModel, PerPool, PoolDemand,
    };

    use super::*;

    // AC 36: the planning worker names no GPU type; planning reads the model
    // alone, and the renderer's wgpu calls stay outside it.
    #[test]
    fn the_planning_worker_names_no_gpu_type() {
        let source = include_str!("plan_worker.rs");
        let (worker, _tests) = source
            .split_once("#[cfg(test)]\nmod tests")
            .expect("the worker's tests sit at its end");
        assert!(worker.contains("fn spawn"), "the scan reads the worker");
        for name in ["wgpu", "Gpu", "UploadQueue", "Queue::", "Device"] {
            assert!(!worker.contains(name), "the planning worker names {name}");
        }
    }

    // AC 21 (P31): a request queued behind other work runs ahead of it. The
    // worker is parked on a handshake, a drop and then a request queue, and
    // on release the request runs first.
    #[test]
    fn a_plan_request_runs_ahead_of_queued_jobs() {
        let worker = PlanWorker::spawn();
        let release = worker.park();
        worker.send(Job::Drop(Vec::new()));
        let (_model, request) = fragmented_request();
        worker.send(Job::Plan(request));
        drop(release);
        assert_eq!(worker.join(), vec!["park", "plan", "drop"]);
    }

    /// A one-layer pool where block 2 needs block 1 moved: the drain that
    /// asks for the chain, and its request.
    fn fragmented_request() -> (LightmapPoolModel, PlanRequest) {
        let extents = vec![(64, 36), (64, 24), (64, 40)];
        let demand = PoolDemand::new(4, extents, None);
        let layers = PerPool {
            lightmap: 1,
            mask: 0,
        };
        let mut model = LightmapPoolModel::with_layer_limit(demand, 64, layers, 1).unwrap();
        model.plan_off_thread();
        let target = |block| LightmapTarget {
            block,
            class: LightmapBlockClass::Mandatory,
            lead: 0,
        };
        let drain = |model: &mut LightmapPoolModel, set: &[LightmapTarget], remove, ready| {
            model.plan_drain(DrainRequest {
                target_set: set,
                target_remove: remove,
                ready,
                ..DrainRequest::default()
            });
        };
        drain(&mut model, &[target(0), target(1)], &[], &[0, 1]);
        drain(&mut model, &[target(2)], &[0], &[]);
        drain(&mut model, &[], &[], &[2]);
        let request = model.take_plan_request().expect("block 2 needs a chain");
        (model, request)
    }
}
