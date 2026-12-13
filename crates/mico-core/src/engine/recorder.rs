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
    rx: rtrb::Consumer<Frame>,
    overflow: Arc<AtomicBool>,
}

impl Capture {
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
        tx: rtrb::Producer<Frame>,
        overflow: Arc<AtomicBool>,
    },
    Preview {
        frames: Arc<Vec<Frame>>,
        cursor: Arc<AtomicUsize>,
    },
}

impl Recorder {
    pub fn capture(node: String) -> (Box<Self>, Capture) {
        let (tx, rx) = rtrb::RingBuffer::new(2 * ENGINE_RATE as usize);
        let overflow = Arc::new(AtomicBool::default());
        (
            Box::new(Self::Capture {
                node,
                tx,
                overflow: overflow.clone(),
            }),
            Capture { rx, overflow },
        )
    }

    pub(super) fn preview(&self, monitor: &mut [Vec<f32>; 2], n: usize) {
        if let Self::Preview { frames, cursor } = self {
            let start = cursor.load(Ordering::Relaxed).min(frames.len());
            let end = (start + n).min(frames.len());
            for (i, frame) in frames[start..end].iter().enumerate() {
                monitor[0][i] += frame[0];
                monitor[1][i] += frame[1];
            }
            cursor.store(end, Ordering::Release);
        }
    }

    pub(super) fn record(
        &mut self,
        graph: &CompiledGraph,
        call: &[Vec<f32>; 2],
        monitor: &[Vec<f32>; 2],
        n: usize,
    ) {
        let Self::Capture { node, tx, overflow } = self else {
            return;
        };
        if overflow.load(Ordering::Relaxed) {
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
    }
}
