//! The session's read issuer and decode pool, started on first need and kept between levels.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::io;
use std::sync::Arc;

use super::decode_pool::{DecodePool, DecodeQueue, decode_pool_size};
use super::issuer::{ReadIssuer, ReadRouteHandle};
use super::load::StreamLoad;
use super::read_route::{ReadRoute, RouteKey};
use super::request::StreamResource;

/// The threads every load streams through. No load starts or stops them:
/// the first route starts them, a load's routes come and go, and dropping
/// this owner stops and joins them.
#[derive(Debug)]
pub(crate) struct StreamIo {
    // Dropped in this order: the issuer hands reads to the pool.
    issuer: Option<ReadIssuer>,
    decode: Option<DecodePool>,
    decode_threads: usize,
}

impl Default for StreamIo {
    fn default() -> Self {
        Self::with_decode_threads(decode_pool_size(crate::parallelism::available_parallelism()))
    }
}

impl StreamIo {
    pub(crate) fn with_decode_threads(decode_threads: usize) -> Self {
        Self {
            issuer: None,
            decode: None,
            decode_threads,
        }
    }

    /// Registers `resource`'s route for `load`, over the route's own decode
    /// queue, starting the threads if none run yet. `permits` bounds the
    /// route's outstanding submissions. A failed start is this route's
    /// error, returned before `route` is called; the next route tries again.
    pub(crate) fn open_route(
        &mut self,
        load: &Arc<StreamLoad>,
        resource: StreamResource,
        permits: usize,
        route: impl FnOnce(DecodeQueue) -> Box<dyn ReadRoute>,
    ) -> io::Result<ReadRouteHandle> {
        let threads = self.decode_threads;
        let decode = started(&mut self.decode, || DecodePool::spawn(threads))?;
        let issuer = started(&mut self.issuer, ReadIssuer::spawn)?;
        let key = RouteKey::new(load, resource);
        let route = route(decode.queue(Arc::clone(&key)));
        Ok(issuer.register(key, route, permits))
    }

    /// A queue on the decode pool for a test's own jobs.
    #[cfg(test)]
    pub(crate) fn decode_queue(
        &mut self,
        load: &Arc<StreamLoad>,
        resource: StreamResource,
    ) -> DecodeQueue {
        let threads = self.decode_threads;
        let decode = started(&mut self.decode, || DecodePool::spawn(threads)).unwrap();
        decode.queue(RouteKey::new(load, resource))
    }

    #[cfg(test)]
    pub(crate) fn is_started(&self) -> bool {
        self.issuer.is_some() || self.decode.is_some()
    }
}

fn started<T>(slot: &mut Option<T>, start: impl FnOnce() -> io::Result<T>) -> io::Result<&T> {
    if slot.is_none() {
        *slot = Some(start()?);
    }
    Ok(slot.as_ref().expect("started above"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_start_is_an_error_and_the_next_need_starts_again() {
        let mut slot: Option<u32> = None;
        let failed = started(&mut slot, || Err(io::Error::other("no thread")));
        assert_eq!(failed.unwrap_err().to_string(), "no thread");
        assert_eq!(*started(&mut slot, || Ok(7)).unwrap(), 7);
        let running = started(&mut slot, || panic!("already started"));
        assert_eq!(*running.unwrap(), 7);
    }
}
