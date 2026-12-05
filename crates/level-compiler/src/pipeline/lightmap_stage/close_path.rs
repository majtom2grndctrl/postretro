// The off-permit lightmap close path: at most one layer close in flight, on its own pool, joined holding no permit.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use std::sync::mpsc;

use super::layer_close::{CloseInputs, CloseState, FinishedLayer, close_layer};

/// Run `body` with a close path that closes each layer handed to it off any
/// permit, then wait for the last close; returns the close state and
/// `body`'s result.
///
/// The closes run on a pool of their own, as wide as the current one, never
/// on a worker of the pool the fold's window uses: a close's BC6H bands
/// then never wait behind a worker the consumer blocks while it joins the
/// close, and no chart task is stolen into a close. Its threads hold no
/// permit of their own; every CPU phase and band takes one, so `-j` bounds
/// them as it bounds chart work.
pub(super) fn with_close_path<'env, R>(
    state: CloseState<'env>,
    inputs: &'env CloseInputs<'env>,
    body: impl FnOnce(&mut ClosePath<'_, 'env>) -> R,
) -> anyhow::Result<(CloseState<'env>, R)> {
    let pool = match rayon::ThreadPoolBuilder::new()
        .num_threads(rayon::current_num_threads())
        .thread_name(|index| format!("{CLOSE_THREAD_PREFIX}{index}"))
        .build()
    {
        Ok(pool) => pool,
        Err(error) => {
            // No pool: close each layer serially on the consumer, which holds
            // no permit while it does. Same order, same bytes.
            log::warn!(
                "[LightmapBake] lightmap close pool unavailable ({error}); closing layers serially"
            );
            let mut path = ClosePath {
                scope: None,
                inputs,
                idle: Some(state),
                in_flight: None,
            };
            let result = body(&mut path);
            path.join();
            let state = path.idle.take().expect("no close is in flight");
            return Ok((state, result));
        }
    };
    Ok(pool.in_place_scope(|scope: &rayon::Scope<'env>| {
        let mut path = ClosePath {
            scope: Some(scope),
            inputs,
            idle: Some(state),
            in_flight: None,
        };
        let result = body(&mut path);
        path.join();
        let state = path.idle.take().expect("no close is in flight");
        (state, result)
    }))
}

/// The close pool's thread-name prefix, which tests read to tell a close's
/// permits from the fold's and the chart tasks'.
pub(super) const CLOSE_THREAD_PREFIX: &str = "lightmap-close-";

/// Hands finished layers to the close, one in flight at a time, in the order
/// handed: closes run in layer order, so output never depends on overlap.
pub(super) struct ClosePath<'scope, 'env> {
    /// `None` when the close pool could not be built: closes then run inline.
    scope: Option<&'scope rayon::Scope<'env>>,
    inputs: &'env CloseInputs<'env>,
    /// The close state while no close is in flight.
    idle: Option<CloseState<'env>>,
    /// The close in flight, which returns the state when it ends.
    in_flight: Option<mpsc::Receiver<CloseState<'env>>>,
}

impl<'env> ClosePath<'_, 'env> {
    /// Start `finished`'s close, called holding no permit. While the previous
    /// close is still in flight, first wait for it, holding none: a waiter
    /// holding a permit could deadlock at one permit, since the close's
    /// phases need one. The caller's next fold proceeds while this close
    /// runs.
    pub(super) fn hand_off(&mut self, finished: FinishedLayer) {
        #[cfg(test)]
        super::layer_close::assert_holds_no_permit("a layer is handed to the close");
        #[cfg(test)]
        if self.in_flight.is_some()
            && let Some(hook) = &self.inputs.window.hooks.before_close_wait
        {
            hook(finished.layer);
        }
        self.join();
        let mut state = self.idle.take().expect("no close is in flight");
        let inputs = self.inputs;
        #[cfg(test)]
        let layer = finished.layer;
        let Some(scope) = self.scope else {
            close_layer(&mut state, inputs, finished);
            self.idle = Some(state);
            #[cfg(test)]
            if let Some(hook) = &self.inputs.window.hooks.after_hand_off {
                hook(layer);
            }
            return;
        };
        let (done, ended) = mpsc::sync_channel(1);
        scope.spawn(move |_| {
            close_layer(&mut state, inputs, finished);
            // The receiver is gone only when the stage is unwinding.
            let _ = done.send(state);
        });
        self.in_flight = Some(ended);
        #[cfg(test)]
        if let Some(hook) = &self.inputs.window.hooks.after_hand_off {
            hook(layer);
        }
    }

    /// Wait for the close in flight, if any, holding no permit.
    fn join(&mut self) {
        let Some(ended) = self.in_flight.take() else {
            return;
        };
        #[cfg(test)]
        super::layer_close::assert_holds_no_permit("the close in flight is joined");
        let state = ended
            .recv()
            .expect("a lightmap layer close panicked before it ended");
        self.idle = Some(state);
    }
}
