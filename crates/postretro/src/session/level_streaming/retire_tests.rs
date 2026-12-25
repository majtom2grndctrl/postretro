//! A load's end stops every route it has before the first of them retires, so
//! the issuer's two threads never both sit in ended loads' reads.
//! See: context/lib/testing_guide.md

use std::sync::Arc;

use super::*;
use crate::streaming::drain_budget::DrainClass::Visible;
use crate::streaming::load::LoadRank::{self, Beside, Running};
use crate::streaming::load_test_fixture::{Journal, Load, Resource, offset, wait_until};
use crate::streaming::request::StreamResource::{LightmapBlock, Sh};
use crate::streaming::stream_io::StreamIo;

/// Dropped after a load's first route retired: holds the load's end there
/// until `item` is delivered, so whichever read the stand-by starts first shows.
struct EndsAfter {
    journal: Arc<Journal>,
    item: &'static str,
}

impl Drop for EndsAfter {
    fn drop(&mut self) {
        wait_until(self.item, || {
            self.journal
                .all("delivered")
                .contains(&self.item.to_owned())
        });
    }
}

fn set(rank: LoadRank) -> LevelSetId {
    LevelSetId::for_test(rank as u64)
}

/// `load` streams at `rank`, over `routes`, which its end drops in order.
fn stream(
    streaming: &mut SessionStreaming,
    (load, rank): (&Load, LoadRank),
    routes: Vec<Box<dyn std::any::Any>>,
) {
    let mut level = LevelStreaming::new(set(rank), Arc::clone(&load.load));
    level.scripted = routes;
    streaming.loads[rank as usize] = Some(level);
}

/// Submits `key` to `route` and waits until its read is blocked in the OS.
fn block(load: &Load, route: &Resource, key: u32, journal: &Journal) {
    load.reads.hold(offset(Sh, key));
    route.submit(key, Visible);
    wait_until("the held read", || !journal.all("read").is_empty());
}

type End = fn(SessionStreaming) -> SessionStreaming;

fn release(mut streaming: SessionStreaming) -> SessionStreaming {
    streaming.release(set(Running));
    streaming
}

fn release_all(mut streaming: SessionStreaming) -> SessionStreaming {
    streaming.release_all();
    streaming
}

fn end_session(streaming: SessionStreaming) -> SessionStreaming {
    drop(streaming);
    SessionStreaming::default()
}

// P24: A ends with an SH read in flight and a lightmap read queued. Between
// its two routes' retirements the stand-by has the turn: it reads for B.
#[test]
fn an_ended_loads_second_route_starts_no_read_while_its_first_retires() {
    for end in [release as End, release_all, end_session] {
        let journal = Arc::new(Journal::default());
        let mut io = StreamIo::with_decode_threads(1);
        let a = Load::new("A", Running, &journal);
        let b = Load::new("B", Beside, &journal);
        let (sh, lightmap) = (a.open(&mut io, Sh), a.open(&mut io, LightmapBlock));
        let b_sh = b.open(&mut io, Sh);
        block(&a, &sh, 9, &journal);
        lightmap.submit(1, Visible);
        b_sh.submit(1, Visible);

        let between = EndsAfter {
            journal: Arc::clone(&journal),
            item: "B.s1",
        };
        let mut streaming = SessionStreaming::default();
        let routes: Vec<Box<dyn std::any::Any>> =
            vec![Box::new(sh), Box::new(between), Box::new(lightmap)];
        stream(&mut streaming, (&a, Running), routes);
        let _ended = end(streaming);
        assert_eq!(journal.all("read"), ["A.s9", "B.s1"]);
    }
}

// Two loads end at once, the first with a read in flight: the second reads
// nothing before its own end reaches it, so the next load's read goes on.
#[test]
fn loads_that_end_together_start_no_read_while_either_retires() {
    for end in [release_all as End, end_session] {
        let journal = Arc::new(Journal::default());
        let mut io = StreamIo::with_decode_threads(1);
        let a = Load::new("A", Running, &journal);
        let b = Load::new("B", Beside, &journal);
        let next = Load::new("C", Beside, &journal);
        let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
        let next_sh = next.open(&mut io, Sh);
        block(&a, &a_sh, 9, &journal);
        b_sh.submit(1, Visible);
        next_sh.submit(1, Visible);

        let between = EndsAfter {
            journal: Arc::clone(&journal),
            item: "C.s1",
        };
        let mut streaming = SessionStreaming::default();
        stream(
            &mut streaming,
            (&a, Running),
            vec![Box::new(a_sh), Box::new(between)],
        );
        stream(&mut streaming, (&b, Beside), vec![Box::new(b_sh)]);
        let _ended = end(streaming);
        assert_eq!(journal.all("read"), ["A.s9", "C.s1"]);
    }
}
