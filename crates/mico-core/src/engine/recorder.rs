//! Stereo tap and monitor-only audition. The controller drains a bounded queue.
//! Capture and audition are mutually exclusive, and neither uses a soundboard slot.
use super::graph::CompiledGraph;
use crate::ENGINE_RATE;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

pub type Frame = [f32; 2];

pub struct Capture {
    paused: Arc<AtomicBool>,
    rx: rtrb::Consumer<Frame>,
    overflow: Arc<AtomicBool>,
}

impl Capture {
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Frames available at the time of the call. A stalled control thread must
    /// report an interruption instead of silently splicing discontinuous audio.
    pub fn drain(&mut self, into: &mut Vec<Frame>, limit: usize) -> bool {
        let n = self.rx.slots().min(limit.saturating_sub(into.len()));
        if let Ok(chunk) = self.rx.read_chunk(n) {
            into.extend(chunk);
        }
        self.overflow.load(Ordering::Acquire)
    }
}

pub enum Recorder {
    Capture {
        node: String,
        paused: Arc<AtomicBool>,
        tx: rtrb::Producer<Frame>,
        overflow: Arc<AtomicBool>,
    },
    Stream {
        frames: rtrb::Consumer<Frame>,
        cursor: Arc<AtomicUsize>,
    },
    Preview {
        frames: Arc<Vec<Frame>>,
        cursor: Arc<AtomicUsize>,
    },
}

impl Recorder {
    pub fn capture(node: String) -> (Box<Self>, Capture) {
        let (tx, rx) = rtrb::RingBuffer::new(2 * ENGINE_RATE as usize);
        let paused = Arc::new(AtomicBool::default());
        let overflow = Arc::new(AtomicBool::default());
        (
            Box::new(Self::Capture {
                node,
                tx,
                paused: paused.clone(),
                overflow: overflow.clone(),
            }),
            Capture {
                rx,
                overflow,
                paused,
            },
        )
    }

    /// The reader exits when the engine retires this player, including on seek.
    pub fn stream(
        mut read: impl FnMut() -> Option<Frame> + Send + 'static,
        cursor: Arc<AtomicUsize>,
    ) -> std::io::Result<Self> {
        let (mut tx, frames) = rtrb::RingBuffer::new(ENGINE_RATE as usize);
        std::thread::Builder::new()
            .name("recording preview".into())
            .spawn(move || {
                while !tx.is_abandoned() {
                    if tx.slots() == 0 {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    let Some(frame) = read() else { break };
                    let _ = tx.push(frame);
                }
            })?;
        Ok(Self::Stream { frames, cursor })
    }

    pub(super) fn preview(&mut self, monitor: &mut [Vec<f32>; 2], n: usize) {
        if let Self::Stream { frames, cursor } = self {
            let count = frames.slots().min(n);
            if let Ok(chunk) = frames.read_chunk(count) {
                for (i, frame) in chunk.into_iter().enumerate() {
                    monitor[0][i] += frame[0];
                    monitor[1][i] += frame[1];
                }
                cursor.fetch_add(count, Ordering::Release);
            }
            if frames.is_abandoned() && frames.slots() == 0 {
                cursor.store(usize::MAX, Ordering::Release);
            }
        }
        if let Self::Preview { frames, cursor } = self {
            let start = cursor.load(Ordering::Relaxed).min(frames.len());
            let end = (start + n).min(frames.len());
            for (i, frame) in frames[start..end].iter().enumerate() {
                monitor[0][i] += frame[0];
                monitor[1][i] += frame[1];
            }
            // Do not overwrite a concurrent seek or cancellation.
            let _ = cursor.compare_exchange(start, end, Ordering::Release, Ordering::Relaxed);
        }
    }

    pub(super) fn record(
        &mut self,
        graph: &CompiledGraph,
        call: &[Vec<f32>; 2],
        monitor: &[Vec<f32>; 2],
        n: usize,
    ) {
        let Self::Capture {
            node,
            tx,
            overflow,
            paused,
        } = self
        else {
            return;
        };
        if paused.load(Ordering::Relaxed) || overflow.load(Ordering::Relaxed) {
            return;
        }
        let [l, r] = match node.as_str() {
            mico_graph::CALL => call,
            mico_graph::HEADPHONES => monitor,
            id => match graph.output(id) {
                Some(buf) => buf,
                None => return, // waiting for a queued graph (e.g. split plugin lane)
            },
        };
        if let Ok(chunk) = tx.write_chunk_uninit(n) {
            chunk.fill_from_iter((0..n).map(|i| [l[i], r[i]]));
        } else {
            overflow.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Command, EngineIo, new_engine};

    #[test]
    fn preview_is_private_and_capture_tracks_the_selected_output() {
        let (mut control, mut rt) = new_engine(Default::default());
        let mut l = [0.0; 2048];
        let mut r = l;
        let mut ml = l;
        let mut mr = l;
        let cursor = Arc::new(AtomicUsize::new(128));
        control
            .send(Command::Recorder(Some(Box::new(Recorder::Preview {
                frames: Arc::new(vec![[0.2, -0.3]; 2048]),
                cursor: cursor.clone(),
            }))))
            .unwrap();
        rt.process(EngineIo {
            mic: None,
            out_mic: [&mut l, &mut r],
            out_monitor: [&mut ml, &mut mr],
        });
        assert_eq!(cursor.load(Ordering::Acquire), 2048);
        assert!(l.iter().chain(&r).all(|&x| x == 0.0));
        assert!(ml.contains(&0.2) && mr.contains(&-0.3));
        // Cancellation silences the next block even while a removal command is pending.
        cursor.store(usize::MAX, Ordering::Release);
        rt.process(EngineIo {
            mic: None,
            out_mic: [&mut l, &mut r],
            out_monitor: [&mut ml, &mut mr],
        });
        assert_eq!(cursor.load(Ordering::Acquire), usize::MAX);
        assert!(ml.iter().chain(&mr).all(|&x| x == 0.0));
        let (tap, mut rx) = Recorder::capture(mico_graph::MIC.into());
        control.send(Command::Recorder(Some(tap))).unwrap();
        rt.process(EngineIo {
            mic: Some(&[0.15; 2048]),
            out_mic: [&mut l, &mut r],
            out_monitor: [&mut ml, &mut mr],
        });
        let mut frames = Vec::new();
        assert!(!rx.drain(&mut frames, 2048));
        assert_eq!(frames[2047], [0.15; 2]);
        for (paused, sample) in [(true, 0.23), (false, 0.31)] {
            rx.set_paused(paused);
            rt.process(EngineIo {
                mic: Some(&[sample; 2048]),
                out_mic: [&mut l, &mut r],
                out_monitor: [&mut ml, &mut mr],
            });
            assert!(!rx.drain(&mut frames, 8192));
        }
        assert_eq!(frames.len(), 4096);
        assert_eq!(frames[2048], [0.31; 2]);
    }
}
