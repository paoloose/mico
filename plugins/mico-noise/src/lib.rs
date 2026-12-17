//! 10 ms frames. The worker never holds a lock needed by the audio thread.
use deep_filter_rt::tract::DfTract;
use mico_clap::{Info, Param, Plugin, dsp::*, export_clap};
use ndarray::Array2;
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};
type Frame = [f32; 480];
type Job = (u64, bool, Frame);
const DELAY: usize = 6;
pub struct Noise {
    tx: Producer<Job>,
    rx: Consumer<Job>,
    worker: Option<thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    processed: Arc<AtomicU64>,
    offline: bool,
    dry: [Frame; DELAY],
    wet: Frame,
    at: usize,
    seq: u64,
    deep: bool,
    mix: f32,
}
impl Drop for Noise {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.worker.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
fn work(
    mut input: Consumer<Job>,
    mut output: Producer<Job>,
    stop: Arc<AtomicBool>,
    processed: Arc<AtomicU64>,
) {
    let mut rn = nnnoiseless::DenoiseState::new();
    let mut df = DfTract::default();
    let mut x = Array2::zeros((1, 480));
    let mut y = x.clone();
    let mut previous = None;
    while !stop.load(Ordering::Acquire) {
        let Ok((seq, deep, mut frame)) = input.pop() else {
            thread::park_timeout(std::time::Duration::from_millis(10));
            continue;
        };
        if previous.is_some_and(|(next, mode)| mode != deep || seq >= next + 100) {
            if deep {
                df = DfTract::default();
            } else {
                rn = nnnoiseless::DenoiseState::new();
            }
        }
        previous = Some((seq + 1, deep));
        let lag = if deep {
            x.as_slice_mut().unwrap().copy_from_slice(&frame);
            if df.process(x.view(), y.view_mut()).is_err() {
                processed.store(seq + 1, Ordering::Release);
                continue;
            }
            frame.copy_from_slice(y.as_slice().unwrap());
            df.delay() / 480
        } else {
            let scaled = frame.map(|v| v * 32768.);
            rn.process_frame(&mut frame, &scaled);
            for v in &mut frame {
                *v /= 32768.;
            }
            1
        };
        if let Some(id) = seq.checked_sub(lag as u64) {
            let _ = output.push((id, deep, frame));
        }
        processed.store(seq + 1, Ordering::Release);
    }
}
impl Plugin for Noise {
    const INFO: Info = Info {
        id: c"site.paoloose.apps.mico.noise",
        name: c"Noise Suppression",
        vendor: c"Mico the Micophone",
        url: c"https://github.com/paoloose/mico",
        version: c"0.1.0",
        description: c"RNNoise or DeepFilterNet speech denoising",
    };
    const PARAMS: &'static [Param] = &[
        switch(0, "DeepFilterNet"),
        control(1, "Mix", 0., 100., 100., "%"),
    ];
    fn new(_: f32, _: u32) -> Self {
        let (tx, input) = RingBuffer::new(8);
        let (output, rx) = RingBuffer::new(8);
        let stop = Arc::new(AtomicBool::new(false));
        let ending = stop.clone();
        let processed = Arc::new(AtomicU64::new(0));
        let done = processed.clone();
        let worker = Some(thread::spawn(move || work(input, output, ending, done)));
        Self {
            tx,
            rx,
            worker,
            stop,
            processed,
            offline: false,
            dry: [[0.; 480]; DELAY],
            wet: [0.; 480],
            at: 0,
            seq: 0,
            deep: false,
            mix: 1.,
        }
    }
    fn offline(&mut self, enabled: bool) {
        self.offline = enabled;
    }
    fn latency(&self) -> u32 {
        (480 * DELAY) as u32
    }
    fn tail(&self) -> u32 {
        self.latency()
    }
    fn reset(&mut self) {
        self.seq += 100;
        self.at = 0;
        self.dry.fill([0.; 480]);
        self.wet.fill(0.);
    }
    fn set_param(&mut self, id: u32, v: f64) {
        match id {
            0 => self.deep = v >= 0.5,
            1 => self.mix = v as f32 / 100.,
            _ => {}
        }
    }
    fn process(&mut self, input: &[&[f32]], out: &mut [&mut [f32]]) {
        for (&x, y) in input[0].iter().zip(out[0].iter_mut()) {
            let slot = self.seq as usize % DELAY;
            if self.at == 0 {
                self.wet = self.dry[slot];
                while let Ok(&(id, deep, _)) = self.rx.peek() {
                    if id + DELAY as u64 > self.seq {
                        break;
                    }
                    let (_, _, f) = self.rx.pop().unwrap();
                    if id + DELAY as u64 == self.seq && self.deep == deep {
                        self.wet = f;
                    }
                }
            }
            let dry = self.dry[slot][self.at];
            *y = dry + self.mix * (self.wet[self.at] - dry);
            self.dry[slot][self.at] = x;
            self.at += 1;
            if self.at == 480 {
                let sent = self.tx.push((self.seq, self.deep, self.dry[slot])).is_ok();
                if let Some(t) = &self.worker {
                    t.thread().unpark();
                    // Offline renders can run faster than the worker. Wait only in CLAP offline mode.
                    if self.offline && sent {
                        while self.processed.load(Ordering::Acquire) <= self.seq && !t.is_finished()
                        {
                            thread::yield_now();
                        }
                    }
                }
                self.seq += 1;
                self.at = 0;
            }
        }
    }
}
export_clap!(Noise);
