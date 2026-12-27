// The frames drawn and not yet taken by the encoder: a few at most, so a slow
// encoder slows the drawing instead of filling memory.
// See: context/lib/rendering_pipeline.md §7.8

use std::io::{self, Write};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

/// Enough to keep drawing through a frame that is slow to encode. The largest
/// frame a video may have takes 256 MiB.
const QUEUED_FRAMES: usize = 4;

/// The encoder takes no more frames. [`FrameQueue::finish`] says why.
pub(super) struct Closed;

/// Writes frames to an encoder in the order they are sent, on its own thread.
pub(super) struct FrameQueue {
    frames: SyncSender<Vec<u8>>,
    writer: JoinHandle<io::Result<()>>,
}

impl FrameQueue {
    /// Closes `encoder` once every frame is written, or on the first that is not.
    pub(super) fn writing_to(mut encoder: impl Write + Send + 'static) -> Self {
        let (frames, queued) = sync_channel::<Vec<u8>>(QUEUED_FRAMES);
        let writer = thread::spawn(move || {
            for frame in queued {
                encoder.write_all(&frame)?;
            }
            encoder.flush()
        });
        Self { frames, writer }
    }

    /// Waits while the queue is full.
    pub(super) fn send(&self, frame: Vec<u8>) -> Result<(), Closed> {
        self.frames.send(frame).map_err(|_| Closed)
    }

    /// Waits until the encoder has every frame.
    pub(super) fn finish(self) -> io::Result<()> {
        drop(self.frames);
        self.writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the thread that writes frames panicked")))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, TrySendError, channel};

    use super::*;

    /// An encoder that says when it is handed a frame and takes it once told.
    struct Reluctant {
        handed: Sender<u8>,
        told: Receiver<()>,
    }

    impl Write for Reluctant {
        fn write(&mut self, frame: &[u8]) -> io::Result<usize> {
            self.handed.send(frame[0]).expect("the test listens");
            self.told.recv().map_err(|_| io::ErrorKind::BrokenPipe)?;
            Ok(frame.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn reluctant() -> (FrameQueue, Receiver<u8>, Sender<()>) {
        let (handed, frames) = channel();
        let (tell, told) = channel();
        (
            FrameQueue::writing_to(Reluctant { handed, told }),
            frames,
            tell,
        )
    }

    #[test]
    fn an_encoder_that_stops_reading_holds_the_sender_after_a_fixed_number_of_frames() {
        let (queue, handed, tell) = reluctant();
        assert!(queue.send(vec![0]).is_ok());
        assert_eq!(handed.recv(), Ok(0));
        // The encoder sits on frame 0, so nothing leaves the queue from here.
        for frame in 1..=4 {
            assert!(queue.send(vec![frame]).is_ok());
        }
        let full = queue.frames.try_send(vec![5]);
        assert!(matches!(full, Err(TrySendError::Full(_))));

        thread::scope(|scope| {
            let sender = scope.spawn(|| queue.send(vec![5]));
            tell.send(()).expect("the encoder waits");
            assert!(sender.join().expect("the sender ends").is_ok());
        });
        for frame in 1..=5 {
            assert_eq!(handed.recv(), Ok(frame), "frames keep their order");
            tell.send(()).expect("the encoder waits");
        }
        assert!(queue.finish().is_ok());
    }

    #[test]
    fn an_encoder_that_dies_frees_the_sender_it_held() {
        let (queue, handed, tell) = reluctant();
        assert!(queue.send(vec![0]).is_ok());
        assert_eq!(handed.recv(), Ok(0));
        thread::scope(|scope| {
            // More than the queue holds, so it ends only when the encoder does.
            let sender = scope.spawn(|| (1..=9).any(|frame| queue.send(vec![frame]).is_err()));
            drop(tell);
            assert!(sender.join().expect("the sender ends"), "it was told");
        });
        let reason = queue.finish().expect_err("the frames are lost");
        assert_eq!(reason.kind(), io::ErrorKind::BrokenPipe);
    }
}
