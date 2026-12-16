//! The three real-time endpoints a backend wires into its stream callbacks.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mico_core::MAX_BLOCK;
use mico_core::dsp::LookaheadLimiter;
use mico_core::engine::{ApplicationAudio, EngineIo, EngineRt};

use crate::MicChannelMode;
use crate::jitter::{FeedConsumer, FeedProducer, FeedStats, Pull, feed};

/// Ring capacity of the mic and monitor feeds, in frames.
pub const FEED_CAPACITY_FRAMES: usize = 4 * MAX_BLOCK;
/// Bound the number of simultaneous playback streams read by the engine.
pub const MAX_APPLICATION_STREAMS: usize = mico_graph::MAX_APPLICATIONS;

/// Messages from the control side to the tick.
enum TickMsg {
    Mic(Option<FeedConsumer>),
    Monitor(Option<FeedProducer>),
    Output(usize, Option<Box<OutputFeed>>),
    Application(usize, Option<ApplicationFeed>),
}

/// Ring halves the tick no longer needs, sent back so they are freed off the RT thread.
enum TickReturn {
    Mic(FeedConsumer),
    Monitor(FeedProducer),
    Output(Box<OutputFeed>),
    Application(ApplicationFeed),
}

/// Prepared entirely on the control thread. The graph sum goes through a
/// separate limiter per playback destination, independent of local previews.
struct OutputFeed {
    id: String,
    selector: String,
    tx: FeedProducer,
    limiter: LookaheadLimiter,
    buf: [Vec<f32>; 2],
}

impl OutputFeed {
    fn write(&mut self, engine: &EngineRt, n: usize) {
        let signal = engine.device_output(&self.id, &self.selector);
        for (ch, dst) in self.buf.iter_mut().enumerate() {
            if let Some(samples) = signal {
                dst[..n].copy_from_slice(&samples[ch][..n]);
            } else {
                dst[..n].fill(0.);
            }
        }
        let [l, r] = &mut self.buf;
        self.limiter.process(&mut [&mut l[..n], &mut r[..n]], n);
        self.tx.push_with(n, 2, |f, c| self.buf[c][f]);
    }
}

struct ApplicationFeed {
    application: String,
    consumer: FeedConsumer,
    buffer: Vec<f32>,
}

fn pull_applications(
    feeds: &mut [Option<ApplicationFeed>; MAX_APPLICATION_STREAMS],
    frames: usize,
) -> [Option<ApplicationAudio<'_>>; MAX_APPLICATION_STREAMS] {
    let mut feeds = feeds.iter_mut();
    std::array::from_fn(|_| {
        let feed = feeds.next()?.as_mut()?;
        let samples = &mut feed.buffer[..frames * 2];
        feed.consumer.pull(samples);
        Some(ApplicationAudio {
            application: &feed.application,
            interleaved: samples,
        })
    })
}

/// Counters describing the health of the real-time path.
#[derive(Debug, Default)]
pub struct RtStats {
    pub ticks: AtomicU64,
    pub frames: AtomicU64,
    /// Blocks where no mic audio was available although a mic feed exists.
    pub mic_dropouts: AtomicU64,
}

/// Creates the tick (engine host) and the handle used to (re)wire feeds into it.
pub fn tick(engine: EngineRt) -> (TickSide, TickControl) {
    let capacity = 2 * MAX_APPLICATION_STREAMS + 16;
    let (msg_tx, msg_rx) = rtrb::RingBuffer::new(capacity);
    let (ret_tx, ret_rx) = rtrb::RingBuffer::new(capacity);
    let stats = Arc::new(RtStats::default());
    let side = TickSide {
        engine,
        mic: None,
        monitor: None,
        outputs: std::array::from_fn(|_| None),
        applications: std::array::from_fn(|_| None),
        msgs: msg_rx,
        returns: ret_tx,
        mic_buf: vec![0.0; MAX_BLOCK],
        out: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
        mon: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
        stats: stats.clone(),
    };
    let ctl = TickControl {
        msgs: msg_tx,
        pending: Vec::new(),
        returns: ret_rx,
        stats,
        mic_stats: None,
        monitor_stats: None,
    };
    (side, ctl)
}

/// Runs the engine once per cycle of the virtual-mic stream.
pub struct TickSide {
    engine: EngineRt,
    mic: Option<FeedConsumer>,
    monitor: Option<FeedProducer>,
    // Only connected outputs receive feeds. Every one needs at least one cable.
    outputs: [Option<Box<OutputFeed>>; mico_graph::MAX_LINKS],
    applications: [Option<ApplicationFeed>; MAX_APPLICATION_STREAMS],
    msgs: rtrb::Consumer<TickMsg>,
    returns: rtrb::Producer<TickReturn>,
    mic_buf: Vec<f32>,
    out: [Vec<f32>; 2],
    mon: [Vec<f32>; 2],
    stats: Arc<RtStats>,
}

impl std::fmt::Debug for TickSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TickSide")
            .field("mic", &self.mic.is_some())
            .field("monitor", &self.monitor.is_some())
            .finish_non_exhaustive()
    }
}

impl TickSide {
    fn give_back(&mut self, r: TickReturn) {
        if let Err(rtrb::PushError::Full(r)) = self.returns.push(r) {
            // never free on the real-time thread
            std::mem::forget(r);
        }
    }

    fn handle_messages(&mut self) {
        // Each message retires at most one feed. Leave ownership on the
        // control side until there is space to return the old one.
        while self.returns.slots() > 0
            && let Ok(msg) = self.msgs.pop()
        {
            match msg {
                TickMsg::Mic(new) => {
                    if let Some(old) = std::mem::replace(&mut self.mic, new) {
                        self.give_back(TickReturn::Mic(old));
                    }
                }
                TickMsg::Monitor(new) => {
                    if let Some(old) = std::mem::replace(&mut self.monitor, new) {
                        self.give_back(TickReturn::Monitor(old));
                    }
                }
                TickMsg::Output(slot, new) => {
                    if let Some(old) = std::mem::replace(&mut self.outputs[slot], new) {
                        self.give_back(TickReturn::Output(old));
                    }
                }
                TickMsg::Application(slot, new) => {
                    if let Some(old) = std::mem::replace(&mut self.applications[slot], new) {
                        self.give_back(TickReturn::Application(old));
                    }
                }
            }
        }
    }

    /// Produces `frames` frames of interleaved stereo for the virtual mic. Real-time safe.
    pub fn process_interleaved(&mut self, out: &mut [f32], frames: usize) {
        self.handle_messages();
        let frames = frames.min(out.len() / 2);
        self.stats.ticks.fetch_add(1, Ordering::Relaxed);
        self.stats
            .frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        let mut off = 0;
        while off < frames {
            let n = (frames - off).min(MAX_BLOCK);
            let has_mic = match self.mic.as_mut() {
                Some(m) => {
                    let r = m.pull(&mut self.mic_buf[..n]);
                    if r == Pull::Underrun {
                        self.stats.mic_dropouts.fetch_add(1, Ordering::Relaxed);
                    }
                    true
                }
                None => false,
            };
            let [ol, or] = &mut self.out;
            let [ml, mr] = &mut self.mon;
            self.engine.process_with_applications(
                EngineIo {
                    mic: has_mic.then(|| &self.mic_buf[..n]),
                    out_mic: [&mut ol[..n], &mut or[..n]],
                    out_monitor: [&mut ml[..n], &mut mr[..n]],
                },
                &pull_applications(&mut self.applications, n),
            );
            let dst = &mut out[off * 2..(off + n) * 2];
            for (i, fr) in dst.chunks_exact_mut(2).enumerate() {
                fr[0] = ol[i];
                fr[1] = or[i];
            }
            for feed in self.outputs.iter_mut().flatten() {
                feed.write(&self.engine, n);
            }
            if let Some(mon) = self.monitor.as_mut() {
                mon.push_with(n, 2, |f, c| if c == 0 { ml[f] } else { mr[f] });
            }
            off += n;
        }
    }

    /// Like [`Self::process_interleaved`] but writes planar left/right buffers.
    pub fn process_planar(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.handle_messages();
        let frames = left.len().min(right.len());
        self.stats.ticks.fetch_add(1, Ordering::Relaxed);
        self.stats
            .frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        let mut off = 0;
        while off < frames {
            let n = (frames - off).min(MAX_BLOCK);
            let has_mic = match self.mic.as_mut() {
                Some(m) => {
                    if m.pull(&mut self.mic_buf[..n]) == Pull::Underrun {
                        self.stats.mic_dropouts.fetch_add(1, Ordering::Relaxed);
                    }
                    true
                }
                None => false,
            };
            let [ml, mr] = &mut self.mon;
            self.engine.process_with_applications(
                EngineIo {
                    mic: has_mic.then(|| &self.mic_buf[..n]),
                    out_mic: [&mut left[off..off + n], &mut right[off..off + n]],
                    out_monitor: [&mut ml[..n], &mut mr[..n]],
                },
                &pull_applications(&mut self.applications, n),
            );
            for feed in self.outputs.iter_mut().flatten() {
                feed.write(&self.engine, n);
            }
            if let Some(mon) = self.monitor.as_mut() {
                mon.push_with(n, 2, |f, c| if c == 0 { ml[f] } else { mr[f] });
            }
            off += n;
        }
    }
}

/// Native streams keyed by stable feed slot. An unrelated device arriving,
/// disappearing or failing to open must never reset an active output's clock.
pub struct OutputStreams<T>(Vec<(usize, crate::OutputRoute, T)>);

impl<T> Default for OutputStreams<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> OutputStreams<T> {
    pub fn clear(&mut self, tick: &mut TickControl) {
        for (slot, _, _) in self.0.drain(..) {
            tick.clear_output_feed(slot);
        }
    }

    pub fn sync(
        &mut self,
        tick: &mut TickControl,
        routes: Vec<crate::OutputRoute>,
        running: impl Fn(&T) -> bool,
        mut open: impl FnMut(&crate::OutputRoute, MonitorSide) -> Option<T>,
    ) {
        self.0.retain(|(slot, route, stream)| {
            let keep = routes.contains(route) && running(stream);
            if !keep {
                tick.clear_output_feed(*slot);
            }
            keep
        });
        for route in routes {
            if self.0.iter().any(|(_, key, _)| key == &route) {
                continue;
            }
            let Some(slot) =
                (0..mico_graph::MAX_LINKS).find(|n| self.0.iter().all(|(used, _, _)| used != n))
            else {
                break;
            };
            let Some(side) = tick.new_output_feed(slot, &route) else {
                break;
            };
            if let Some(stream) = open(&route, side) {
                self.0.push((slot, route, stream));
            } else {
                tick.clear_output_feed(slot);
            }
        }
    }
}

/// Control-side handle of a [`TickSide`]: creates feeds and frees returned ring halves.
pub struct TickControl {
    msgs: rtrb::Producer<TickMsg>,
    pending: Vec<TickMsg>,
    returns: rtrb::Consumer<TickReturn>,
    stats: Arc<RtStats>,
    mic_stats: Option<Arc<FeedStats>>,
    monitor_stats: Option<Arc<FeedStats>>,
}

impl std::fmt::Debug for TickControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TickControl").finish_non_exhaustive()
    }
}

/// Snapshot of [`RtStats`] and feed counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RtReport {
    pub ticks: u64,
    pub frames: u64,
    pub mic_dropouts: u64,
    pub mic_underruns: u64,
    pub mic_overruns: u64,
    pub monitor_underruns: u64,
    pub monitor_overruns: u64,
}

impl TickControl {
    fn send(&mut self, msg: TickMsg) {
        // The audio callback can be paused during a device change. Keep only
        // the latest update per endpoint and retry from the periodic collect.
        let key = |m: &TickMsg| match m {
            TickMsg::Mic(_) => 0,
            TickMsg::Monitor(_) => 1,
            TickMsg::Output(slot, _) => 3 + MAX_APPLICATION_STREAMS + slot,
            TickMsg::Application(slot, _) => 3 + slot,
        };
        self.pending.retain(|old| key(old) != key(&msg));
        if let Err(rtrb::PushError::Full(msg)) = self.msgs.push(msg) {
            self.pending.push(msg);
        }
    }

    /// Creates a new mic feed, hands its consumer to the tick and returns the capture end.
    pub fn new_mic_feed(&mut self, mode: MicChannelMode) -> CaptureSide {
        self.collect();
        let (tx, rx) = feed(1, FEED_CAPACITY_FRAMES);
        self.mic_stats = Some(tx.stats().clone());
        self.send(TickMsg::Mic(Some(rx)));
        CaptureSide {
            tx,
            mode,
            scratch: vec![0.0; MAX_BLOCK],
        }
    }

    /// Detaches the mic feed (the engine then sees "no microphone").
    pub fn clear_mic_feed(&mut self) {
        self.collect();
        self.mic_stats = None;
        self.send(TickMsg::Mic(None));
    }

    /// Creates a new monitor feed and returns its playback end.
    pub fn new_monitor_feed(&mut self) -> MonitorSide {
        self.collect();
        let (tx, rx) = feed(2, FEED_CAPACITY_FRAMES);
        self.monitor_stats = Some(tx.stats().clone());
        self.send(TickMsg::Monitor(Some(tx)));
        MonitorSide { rx }
    }

    /// Start one connected output. The graph bounds the number by MAX_LINKS.
    pub fn new_output_feed(
        &mut self,
        slot: usize,
        route: &crate::OutputRoute,
    ) -> Option<MonitorSide> {
        if slot >= mico_graph::MAX_LINKS {
            return None;
        }
        self.collect();
        let (tx, rx) = feed(2, FEED_CAPACITY_FRAMES);
        self.send(TickMsg::Output(
            slot,
            Some(Box::new(OutputFeed {
                id: route.id.clone(),
                selector: route.selector.clone(),
                tx,
                limiter: LookaheadLimiter::new(2, Default::default()),
                buf: [vec![0.; MAX_BLOCK], vec![0.; MAX_BLOCK]],
            })),
        ));
        Some(MonitorSide { rx })
    }

    pub fn clear_output_feed(&mut self, slot: usize) {
        if slot < mico_graph::MAX_LINKS {
            self.collect();
            self.send(TickMsg::Output(slot, None));
        }
    }

    pub fn clear_monitor_feed(&mut self) {
        self.collect();
        self.monitor_stats = None;
        self.send(TickMsg::Monitor(None));
    }

    pub fn new_application_feed(
        &mut self,
        slot: usize,
        application: String,
    ) -> Option<FeedProducer> {
        self.collect();
        let (producer, consumer) = feed(2, FEED_CAPACITY_FRAMES);
        let feed = ApplicationFeed {
            application,
            consumer,
            buffer: vec![0.0; MAX_BLOCK * 2],
        };
        if slot >= MAX_APPLICATION_STREAMS {
            return None;
        }
        self.send(TickMsg::Application(slot, Some(feed)));
        Some(producer)
    }

    pub fn clear_application_feed(&mut self, slot: usize) -> bool {
        self.collect();
        if slot >= MAX_APPLICATION_STREAMS {
            return false;
        }
        self.send(TickMsg::Application(slot, None));
        true
    }

    /// Frees ring halves returned by the tick. Call periodically.
    pub fn collect(&mut self) -> usize {
        let mut n = 0;
        while let Ok(r) = self.returns.pop() {
            match r {
                TickReturn::Mic(c) => drop(c),
                TickReturn::Monitor(p) => drop(p),
                TickReturn::Output(o) => drop(o),
                TickReturn::Application(c) => drop(c),
            }
            n += 1;
        }
        while self.msgs.slots() > 0
            && let Some(msg) = self.pending.pop()
        {
            self.send(msg);
        }
        n
    }

    pub fn report(&self) -> RtReport {
        let ld = |a: &AtomicU64| a.load(Ordering::Relaxed);
        let feed = |s: &Option<Arc<FeedStats>>| {
            s.as_ref()
                .map_or((0, 0), |s| (ld(&s.underruns), ld(&s.overruns)))
        };
        let (mu, mo) = feed(&self.mic_stats);
        let (nu, no) = feed(&self.monitor_stats);
        RtReport {
            ticks: ld(&self.stats.ticks),
            frames: ld(&self.stats.frames),
            mic_dropouts: ld(&self.stats.mic_dropouts),
            mic_underruns: mu,
            mic_overruns: mo,
            monitor_underruns: nu,
            monitor_overruns: no,
        }
    }
}

/// Capture end of the mic feed: lives in the capture stream callback.
pub struct CaptureSide {
    tx: FeedProducer,
    mode: MicChannelMode,
    scratch: Vec<f32>,
}

impl std::fmt::Debug for CaptureSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptureSide")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl CaptureSide {
    /// Channels the capture stream should be opened with for this mode.
    pub fn wanted_channels(&self) -> usize {
        match self.mode {
            MicChannelMode::MonoMix => 1,
            MicChannelMode::Left | MicChannelMode::Right => 2,
        }
    }

    /// Frames waiting for the engine (for drift correction).
    pub fn buffered_frames(&self) -> usize {
        self.tx.buffered()
    }

    /// Pushes interleaved f32 samples with `channels` channels. Real-time safe.
    pub fn push_interleaved(&mut self, data: &[f32], channels: usize) {
        if channels <= 1 {
            self.tx.push(data);
            return;
        }
        let pick = match self.mode {
            MicChannelMode::Left => Some(0),
            MicChannelMode::Right => Some(1.min(channels - 1)),
            MicChannelMode::MonoMix => None,
        };
        for chunk in data.chunks(MAX_BLOCK * channels) {
            let frames = chunk.len() / channels;
            for (i, fr) in chunk.chunks_exact(channels).enumerate() {
                self.scratch[i] = match pick {
                    Some(c) => fr[c],
                    None => fr.iter().sum::<f32>() / channels as f32,
                };
            }
            self.tx.push(&self.scratch[..frames]);
        }
    }
}

/// Playback end of the monitor feed: lives in the monitor stream callback.
pub struct MonitorSide {
    rx: FeedConsumer,
}

impl std::fmt::Debug for MonitorSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MonitorSide").finish_non_exhaustive()
    }
}

impl MonitorSide {
    /// Frames the engine produced that are not yet played (for drift correction).
    pub fn buffered_frames(&self) -> usize {
        self.rx.available() / 2
    }

    /// Fills interleaved stereo output. Real-time safe.
    pub fn pull_interleaved(&mut self, out: &mut [f32]) -> Pull {
        let n = out.len() / 2 * 2;
        self.rx.pull(&mut out[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mico_core::engine::{EngineConfig, new_engine};

    #[test]
    fn mic_feed_reaches_virtual_mic_output() {
        let (_ctl, rt) = new_engine(EngineConfig::default());
        let (mut tick, mut tctl) = tick(rt);
        let mut cap = tctl.new_mic_feed(MicChannelMode::MonoMix);
        let mut out = vec![0.0f32; 2 * 256];
        let block = vec![0.5f32; 256];
        let mut last = 0.0;
        for _ in 0..8 {
            cap.push_interleaved(&block, 1);
            tick.process_interleaved(&mut out, 256);
            last = out[out.len() - 1];
        }
        assert!((last - 0.5).abs() < 1e-6, "got {last}");
        assert_eq!(tctl.report().mic_dropouts, 0);
    }

    #[test]
    fn monitor_feed_carries_clips() {
        use mico_core::clip::{ClipData, ClipId};
        use mico_core::engine::{Command, Retrigger, VoiceKey};
        let (mut ectl, rt) = new_engine(EngineConfig::default());
        let (mut tick, mut tctl) = tick(rt);
        let mut mon = tctl.new_monitor_feed();
        ectl.send(Command::Play {
            key: VoiceKey(1),
            playback: 0,
            source: std::sync::Arc::new(ClipData::mono(ClipId(1), vec![0.25; 48_000])).into(),
            gain: 1.0,
            retrigger: Retrigger::Restart,
            board: 0,
        })
        .unwrap();
        let mut out = vec![0.0f32; 512];
        let mut heard = vec![0.0f32; 512];
        let mut got = 0.0;
        for _ in 0..8 {
            tick.process_interleaved(&mut out, 256);
            mon.pull_interleaved(&mut heard);
            got = heard[511];
        }
        // The default patch sends clips to the primary output at unity.
        let want = 0.25;
        assert!((got - want).abs() < 1e-6, "got {got}, want {want}");
    }

    #[test]
    fn output_feeds_are_isolated_and_a_stale_device_cannot_receive_audio() {
        use mico_graph::{Endpoint, MIC, NodeKind};
        let mut cfg = EngineConfig::default();
        let mut routes = Vec::new();
        for selector in ["default", "speaker"] {
            let id = cfg.patch.add_node(NodeKind::Output {
                device: Some(selector.into()),
                gain_db: 0.,
            });
            cfg.patch
                .connect(&Endpoint::new(MIC, "out"), &Endpoint::new(&id, "in"));
            routes.push(crate::OutputRoute {
                id,
                selector: selector.into(),
                target: selector.into(),
            });
        }
        routes.push(crate::OutputRoute {
            id: routes[0].id.clone(),
            selector: "stale".into(),
            target: "stale".into(),
        });
        let (_ctl, rt) = new_engine(cfg);
        let (mut tick, mut ctl) = tick(rt);
        let mut outputs: Vec<_> = routes
            .iter()
            .enumerate()
            .map(|(slot, route)| ctl.new_output_feed(slot, route).unwrap())
            .collect();
        outputs.push(ctl.new_monitor_feed());
        let mut mic = ctl.new_mic_feed(MicChannelMode::MonoMix);
        let mut heard = [[0.; 512]; 4];
        for _ in 0..12 {
            mic.push_interleaved(&[0.25; 256], 1);
            tick.process_planar(&mut [0.; 256], &mut [0.; 256]);
            for (side, buf) in outputs.iter_mut().zip(&mut heard) {
                side.pull_interleaved(buf);
            }
        }
        for buf in &heard[..2] {
            assert!(buf.iter().all(|v| (*v - 0.25).abs() < 1e-6));
        }
        assert_eq!(heard[2], [0.; 512], "stale output");
        assert_eq!(heard[3], [0.; 512], "primary preview device");
        for slot in 0..routes.len() {
            ctl.clear_output_feed(slot);
        }
        tick.process_interleaved(&mut [0.; 512], 256);
        assert_eq!(ctl.collect(), routes.len());
    }

    #[test]
    fn hotplug_keeps_working_streams_and_retries_failed_outputs() {
        let (_ctl, rt) = new_engine(EngineConfig::default());
        let (_tick, mut ctl) = tick(rt);
        let mut outputs = OutputStreams::default();
        let route = |name: &str| crate::OutputRoute {
            id: name.into(),
            selector: name.into(),
            target: name.into(),
        };
        let mut opened = Vec::new();
        outputs.sync(
            &mut ctl,
            vec![route("a"), route("b")],
            |_| true,
            |route, side| {
                opened.push(route.target.clone());
                (route.target == "a").then_some(side)
            },
        );
        outputs.sync(
            &mut ctl,
            vec![route("b"), route("a")],
            |_| true,
            |route, side| {
                opened.push(route.target.clone());
                Some(side)
            },
        );
        assert_eq!(opened, ["a", "b", "b"]);
        outputs.sync(&mut ctl, vec![route("b")], |_| true, |_, _| unreachable!());
        assert_eq!(outputs.0[0].0, 1);
        outputs.clear(&mut ctl);
    }

    #[test]
    fn last_microphone_wins_after_a_stalled_callback() {
        let (_ctl, rt) = new_engine(EngineConfig::default());
        let (mut tick, mut ctl) = tick(rt);
        for _ in 0..100 {
            ctl.clear_mic_feed();
        }
        let mut mic = ctl.new_mic_feed(MicChannelMode::MonoMix);
        assert_eq!(ctl.pending.len(), 1);
        let mut out = [0.0; 512];
        tick.process_interleaved(&mut out, 256);
        ctl.collect();
        for _ in 0..8 {
            mic.push_interleaved(&[0.5; 256], 1);
            tick.process_interleaved(&mut out, 256);
        }
        assert!((out[511] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn replacing_feeds_returns_old_halves() {
        let (_ctl, rt) = new_engine(EngineConfig::default());
        let (mut tick, mut tctl) = tick(rt);
        let mut out = vec![0.0f32; 128];
        let a = tctl.new_mic_feed(MicChannelMode::MonoMix);
        tick.process_interleaved(&mut out, 64);
        drop(a);
        let _b = tctl.new_mic_feed(MicChannelMode::MonoMix);
        tick.process_interleaved(&mut out, 64);
        assert_eq!(tctl.collect(), 1);
        tctl.clear_mic_feed();
        tick.process_interleaved(&mut out, 64);
        assert_eq!(tctl.collect(), 1);
    }

    #[test]
    fn channel_modes_pick_or_mix() {
        let (_ctl, rt) = new_engine(EngineConfig::default());
        let (_tick, mut tctl) = tick(rt);
        for (mode, expect) in [
            (MicChannelMode::Left, 0.2f32),
            (MicChannelMode::Right, 0.6),
            (MicChannelMode::MonoMix, 0.4),
        ] {
            let mut cap = tctl.new_mic_feed(mode);
            cap.push_interleaved(&[0.2, 0.6, 0.2, 0.6], 2);
            // peek through a fresh consumer is not possible; check via scratch result
            assert!((cap.scratch[1] - expect).abs() < 1e-6, "{mode:?}");
        }
    }
}
