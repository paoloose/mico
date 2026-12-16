//! The backend thread: starts the engine clock and Mico Mic's USB device, then polls the
//! endpoints and keeps the microphone and headphone streams matching the plan.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mico_backend::rt::{FEED_CAPACITY_FRAMES, TickControl};
use mico_backend::{
    BackendConfig, BackendError, BackendEvent, BackendRequest, DeviceInfo, DeviceSelector,
    EventSink, MicChannelMode,
};
use mico_core::engine::EngineRt;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use crate::apps::SessionProcess;
use crate::clock::Clock;
use crate::devices::DeviceChanges;
use crate::ledger::{Ledger, OutputOverrides};
use crate::plan::{Flow, Plan, Snapshot, decide};
use crate::policy::Policy;
use crate::streams::{Com, Stream};
use crate::usb::MicoDevice;

/// How often audio sessions and the USB attachment are checked.
const POLL: Duration = Duration::from_millis(200);
/// How often returned ring halves are freed.
const TICK: Duration = Duration::from_millis(50);
/// Let the driver reattach after a USB interruption before retrying ourselves.
const ATTACH_RETRY: Duration = Duration::from_secs(5);

/// Handle to a running WASAPI backend thread.
pub struct WasapiBackend {
    tx: mpsc::Sender<BackendRequest>,
    thread: Option<JoinHandle<Result<(), BackendError>>>,
}

impl WasapiBackend {
    /// Starts the backend; returns once Mico Mic is served and attached (or why not).
    pub fn start(
        cfg: BackendConfig,
        engine: EngineRt,
        events: EventSink,
    ) -> Result<Self, BackendError> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("mico-wasapi".into())
            .spawn(move || run(cfg, engine, events, rx, ready_tx))
            .map_err(|e| BackendError::Connect(e.to_string()))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => match thread.join() {
                Ok(Err(e)) => Err(e),
                _ => Err(BackendError::Connect(
                    "backend thread ended unexpectedly".into(),
                )),
            },
        }
    }

    pub fn request(&self, r: BackendRequest) -> Result<(), BackendError> {
        self.tx.send(r).map_err(|_| BackendError::NotRunning)
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    pub fn shutdown(mut self) -> Result<(), BackendError> {
        self.stop()
    }

    fn stop(&mut self) -> Result<(), BackendError> {
        let _ = self.tx.send(BackendRequest::Shutdown);
        match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(BackendError::Server("backend thread panicked".into()))),
            None => Ok(()),
        }
    }
}

impl Drop for WasapiBackend {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// What was last reported, so events go out on changes only.
#[derive(Default)]
struct Reported {
    virtual_mic: Option<bool>,
    devices: Option<Vec<DeviceInfo>>,
    consumers: Option<u32>,
    mic_listeners: Option<Vec<String>>,
    mic: Option<Option<String>>,
    monitor: Option<Option<String>>,
}

/// A running stream and what it was started for.
struct Running<K> {
    key: K,
    stream: Stream,
}

/// One captured application: its stream and the engine feed slot it fills.
struct AppCapture {
    stream: Stream,
    slot: usize,
    /// The process tree recorded.
    root: u32,
    /// Last active route. A dormant session says nothing about the endpoint.
    on_sink: Option<bool>,
}

struct State {
    cfg: BackendConfig,
    events: EventSink,
    tick_ctl: TickControl,
    device: MicoDevice,
    mic: Option<Running<(String, MicChannelMode)>>,
    monitor: Option<Running<String>>,
    outputs: mico_backend::rt::OutputStreams<Stream>,
    reported: Reported,
    enumerator: windows::Win32::Media::Audio::IMMDeviceEnumerator,
    device_changes: Option<DeviceChanges>,
    snapshot: Snapshot,
    playback: crate::devices::PlaybackDefaults,
    next_attach: Instant,
    last_mic_packets: u64,
    /// Applications being captured, by source key.
    captures: BTreeMap<String, AppCapture>,
    reported_apps: Option<Vec<mico_backend::Application>>,
    /// App names by program file.
    names: HashMap<PathBuf, String>,
    /// Mico App Sink's endpoint id, once Windows made it.
    app_sink: Option<String>,
    // Windows may save an override before the browser has switched streams.
    // Retry once per continuously misplaced session, after normal migration.
    misplaced: HashMap<u32, (Instant, bool)>,
    routing_policy: Option<(Policy, Ledger)>,
}

impl State {
    fn emit(&self, e: BackendEvent) {
        (self.events)(e);
    }

    fn report(&mut self, plan: &Plan, consumers: u32, listeners: Vec<String>) {
        if self.reported.devices.as_ref() != Some(&plan.devices) {
            self.reported.devices = Some(plan.devices.clone());
            self.emit(BackendEvent::Devices(plan.devices.clone()));
        }
        if self.reported.consumers != Some(consumers) {
            self.reported.consumers = Some(consumers);
            self.emit(BackendEvent::Consumers(consumers));
        }
        if self.reported.mic_listeners.as_ref() != Some(&listeners) {
            self.reported.mic_listeners = Some(listeners.clone());
            self.emit(BackendEvent::MicListeners(listeners));
        }
        // An enumerated endpoint can still refuse capture (permissions,
        // exclusive access). Report it lost until a retry actually succeeds.
        let input = plan
            .mic
            .as_ref()
            .filter(|_| !plan.mic_open || self.mic.is_some());
        let mic = input.map(|d| d.name.clone());
        if self.reported.mic.as_ref() != Some(&mic) {
            self.reported.mic = Some(mic);
            match input {
                Some(d) => self.emit(BackendEvent::MicConnected(d.clone())),
                None => self.emit(BackendEvent::MicLost {
                    name: match &self.cfg.mic {
                        DeviceSelector::Named(n) => Some(n.clone()),
                        _ => None,
                    },
                }),
            }
        }
        let active = plan.monitor.as_ref().filter(|d| {
            self.monitor
                .as_ref()
                .is_some_and(|stream| stream.key == d.name)
        });
        let monitor = active.map(|d| d.name.clone());
        if self.reported.monitor.as_ref() != Some(&monitor) {
            self.reported.monitor = Some(monitor);
            self.emit(BackendEvent::MonitorConnected(active.cloned()));
        }
    }

    /// Starts, restarts or stops the microphone to match `plan`.
    fn apply_mic(&mut self, plan: &Plan) {
        let want = plan
            .mic
            .as_ref()
            .filter(|_| plan.mic_open)
            .map(|d| (d.name.clone(), self.cfg.mic_channel_mode));
        let current = self
            .mic
            .as_ref()
            .filter(|r| !r.stream.is_finished())
            .map(|r| r.key.clone());
        if want == current {
            return;
        }
        if self.mic.take().is_some() {
            self.tick_ctl.clear_mic_feed();
        }
        let Some((id, mode)) = want else {
            return;
        };
        let side = self.tick_ctl.new_mic_feed(mode);
        match crate::streams::capture(&id, side) {
            Ok(stream) => {
                tracing::info!(device = %id, "microphone open");
                self.mic = Some(Running {
                    key: (id, mode),
                    stream,
                });
            }
            Err(e) => {
                tracing::warn!(error = %e, "cannot open the microphone");
                self.tick_ctl.clear_mic_feed();
            }
        }
    }

    /// Starts, restarts or stops the headphones to match `plan`.
    fn apply_monitor(&mut self, plan: &Plan) {
        let want = plan.monitor.as_ref().map(|d| d.name.clone());
        let current = self
            .monitor
            .as_ref()
            .filter(|r| !r.stream.is_finished())
            .map(|r| r.key.clone());
        if want == current {
            return;
        }
        if self.monitor.take().is_some() {
            self.tick_ctl.clear_monitor_feed();
        }
        let Some(id) = want else {
            return;
        };
        let side = self.tick_ctl.new_monitor_feed();
        match crate::streams::render(&id, side) {
            Ok(stream) => {
                tracing::info!(device = %id, "headphones playing");
                self.monitor = Some(Running { key: id, stream });
            }
            Err(e) => {
                tracing::warn!(error = %e, "cannot open the headphones");
                self.tick_ctl.clear_monitor_feed();
            }
        }
    }

    fn on_request(&mut self, r: BackendRequest) {
        match r {
            BackendRequest::SetMic(s) => self.cfg.mic = s,
            BackendRequest::SetMonitor(s) => self.cfg.monitor = s,
            BackendRequest::SetOutputs(outputs) => self.cfg.outputs = outputs,
            BackendRequest::SetMicChannelMode(m) => self.cfg.mic_channel_mode = m,
            BackendRequest::SetMicOpen(o) => self.cfg.mic_open = o,
            BackendRequest::SetApplications(apps, exclusive) => {
                self.cfg.application_sources = apps;
                self.cfg.exclusive_applications = exclusive;
            }
            BackendRequest::Refresh => {
                self.reported = Reported::default();
                self.reported_apps = None;
                if let Some(changes) = &self.device_changes {
                    changes.refresh();
                }
            }
            BackendRequest::Shutdown => {}
        }
    }

    /// Reads the endpoints and makes the streams match.
    fn reconcile(&mut self, endpoints_changed: bool) {
        if endpoints_changed {
            self.snapshot = crate::devices::snapshot(&self.enumerator);
        }
        self.playback.restore(&self.enumerator, &self.snapshot);
        let attached = self.device.status().connected.load(Ordering::Acquire);
        let (mut consumers, listeners) = self
            .snapshot
            .own(Flow::Capture)
            .filter(|_| attached)
            .map(|mic| crate::devices::recording(&self.enumerator, &mic.id))
            .unwrap_or_default();
        // the device knows at once when an app opens Mico Mic; Windows' sessions say how many
        let packets = self.device.status().mic_packets.load(Ordering::Relaxed);
        let transferring = packets != self.last_mic_packets;
        self.last_mic_packets = packets;
        if attached
            && consumers == 0
            && (transferring
                || self.device.status().mic_open.load(Ordering::Relaxed)
                || self.device.status().mic_urbs_queued.load(Ordering::Acquire) > 0)
        {
            consumers = 1;
        }
        self.snapshot.consumers = consumers;
        let plan = decide(&self.cfg, &self.snapshot);
        let available = attached && plan.mico_mic.is_some();
        if self.reported.virtual_mic != Some(available) {
            self.reported.virtual_mic = Some(available);
            self.emit(BackendEvent::VirtualMicAvailable(available));
        }
        self.apply_mic(&plan);
        self.apply_monitor(&plan);
        self.report(
            &plan,
            if available { consumers } else { 0 },
            if available { listeners } else { Vec::new() },
        );
        let routes = self
            .cfg
            .output_routes(&plan.devices, self.snapshot.default_render.as_deref());
        self.outputs.sync(
            &mut self.tick_ctl,
            routes,
            |stream| !stream.is_finished(),
            |route, side| {
                let target = &route.target;
                crate::streams::render(target, side)
                    .inspect_err(
                        |e| tracing::warn!(error = %e, device = %target, "cannot open output"),
                    )
                    .ok()
            },
        );
        self.app_sink = plan.app_sink.filter(|_| available);
        self.reconcile_applications();

        let now = Instant::now();
        if attached {
            self.next_attach = now + ATTACH_RETRY;
        } else if now >= self.next_attach {
            self.playback = crate::devices::PlaybackDefaults::remember(&self.enumerator);
            if let Err(error) = self.device.attach() {
                tracing::warn!(%error, "cannot reattach Mico Mic");
            }
            self.next_attach = Instant::now() + ATTACH_RETRY;
        }
    }

    /// Lists the apps playing audio, keeps one process-loopback capture per application
    /// source, and moves the Only to Mico ones to Mico App Sink (and back).
    fn reconcile_applications(&mut self) {
        let procs =
            crate::apps::processes(&self.enumerator, &self.snapshot.endpoints, &mut self.names);
        let audio: Vec<_> = procs.iter().map(SessionProcess::audio_process).collect();
        let apps = mico_backend::apps::applications(&audio);
        if self.reported_apps.as_ref() != Some(&apps) {
            self.reported_apps = Some(apps.clone());
            self.emit(BackendEvent::Applications(apps));
        }
        // source key -> (the process tree to record, the app's name, only to Mico)
        let wanted: BTreeMap<String, (u32, String, bool)> = self
            .cfg
            .application_sources
            .iter()
            .filter_map(|source| {
                let objects = mico_backend::apps::objects_of(&audio, source);
                // A dormant session (often an earlier process of the same
                // browser) must not win over the one actually playing.
                let first = procs
                    .iter()
                    .filter(|p| objects.contains(&p.pid))
                    .min_by_key(|p| (!p.playing, p.pid))?;
                let key = source.source_key();
                let only = self.cfg.exclusive_applications.contains(&key);
                Some((key, (first.root, first.app.clone(), only)))
            })
            .collect();
        let stale: Vec<String> = self
            .captures
            .iter()
            .filter(|(key, c)| {
                c.stream.is_finished() || wanted.get(*key).is_none_or(|w| w.0 != c.root)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for key in stale {
            if let Some(c) = self.captures.remove(&key) {
                drop(c.stream);
                self.tick_ctl.clear_application_feed(c.slot);
            }
        }
        for (key, (root, name, _)) in &wanted {
            let mut active = procs
                .iter()
                .filter(|p| p.root == *root && p.playing)
                .peekable();
            let on_sink = active
                .peek()
                .is_some()
                .then(|| active.all(|p| !p.playing_outside_sink));
            if let Some(c) = self.captures.get_mut(key) {
                // Process loopback can retain old audio after Windows migrates
                // the browser. Reopen once on the observed transition, not on
                // each policy write or when the browser pauses.
                if on_sink.is_none() || c.on_sink.is_none() || c.on_sink == on_sink {
                    c.on_sink = on_sink.or(c.on_sink);
                    continue;
                }
                tracing::info!(app = %name, "refreshing capture after output switch");
                let old = self.captures.remove(key).unwrap();
                drop(old.stream);
                self.tick_ctl.clear_application_feed(old.slot);
            }
            let Some(slot) = (0..mico_backend::rt::MAX_APPLICATION_STREAMS)
                .find(|s| !self.captures.values().any(|c| c.slot == *s))
            else {
                break;
            };
            let Some(feed) = self.tick_ctl.new_application_feed(slot, key.clone()) else {
                break;
            };
            match crate::apps::capture(*root, feed) {
                Ok(stream) => {
                    tracing::info!(app = %name, pid = root, "capturing application");
                    self.captures.insert(
                        key.clone(),
                        AppCapture {
                            stream,
                            slot,
                            root: *root,
                            on_sink,
                        },
                    );
                }
                Err(e) => {
                    tracing::warn!(error = %e, app = %name, "cannot capture application (requires Windows build 20348 or later)");
                    self.tick_ctl.clear_application_feed(slot);
                }
            }
        }
        let only: BTreeSet<u32> = wanted
            .iter()
            .filter_map(|(key, (root, _, exclusive))| {
                (*exclusive
                    && self.captures.get(key).is_some_and(|capture| {
                        capture.root == *root && !capture.stream.is_finished()
                    }))
                .then_some(*root)
            })
            .collect();
        self.route(&procs, &only);
    }

    /// Changes the persisted policy once per executable. A second process tree using the
    /// same executable must also be captured before silencing its normal output.
    fn route(&mut self, procs: &[SessionProcess], only: &BTreeSet<u32>) {
        let Some((policy, ledger)) = &mut self.routing_policy else {
            if !only.is_empty() {
                tracing::warn!("Only to Mico is unavailable: no audio policy or recovery file");
            }
            return;
        };
        self.misplaced.retain(|pid, _| {
            procs
                .iter()
                .any(|p| p.pid == *pid && p.playing_outside_sink && only.contains(&p.root))
        });
        if only.is_empty() && ledger.is_empty() {
            return;
        }
        let mut by_exe = BTreeMap::new();
        for p in procs {
            // A dormant browser helper must neither veto the active tree nor
            // be used to set policy in preference to its playing process.
            let safe = !p.playing || only.contains(&p.root);
            by_exe
                .entry(&p.exe)
                .and_modify(|(best, all_safe): &mut (&SessionProcess, bool)| {
                    *all_safe &= safe;
                    if (p.playing_outside_sink, p.playing, only.contains(&p.root))
                        > (
                            best.playing_outside_sink,
                            best.playing,
                            only.contains(&best.root),
                        )
                    {
                        *best = p;
                    }
                })
                .or_insert((p, safe));
        }
        for (exe, (p, all_captured)) in by_exe {
            let sink = self
                .app_sink
                .as_deref()
                .filter(|_| all_captured && only.contains(&p.root));
            if let Some(sink) = sink {
                let target = OutputOverrides::both(sink);
                let before = match policy.get(p.pid) {
                    Ok(before) => before,
                    Err(e) => {
                        tracing::warn!(error = %e, app = %p.app, "cannot read the app's output settings");
                        continue;
                    }
                };
                if before == target {
                    if p.playing_outside_sink {
                        let (since, retried) = self
                            .misplaced
                            .entry(p.pid)
                            .or_insert_with(|| (Instant::now(), false));
                        if !*retried && since.elapsed() >= Duration::from_secs(1) {
                            *retried = true;
                            // Recreate the policy change on the next poll. Only
                            // undo overrides we have recovery data for.
                            match ledger.restore(exe, |saved| policy.set(p.pid, saved)) {
                                Ok(true) => {
                                    tracing::info!(app = %p.app, "retrying application output switch")
                                }
                                Ok(false) => {
                                    tracing::warn!(app = %p.app, "no saved output for this session")
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "cannot reset application output")
                                }
                            }
                        }
                    } else {
                        self.misplaced.remove(&p.pid);
                    }
                    continue;
                }
                if let Err(e) = ledger.remember(exe, before) {
                    tracing::warn!(error = %e, app = %p.app, "cannot save the app's output settings");
                    continue;
                }
                match policy.set(p.pid, &target) {
                    Ok(()) => {
                        tracing::info!(app = %p.app, pid = p.pid, "playing only to Mico");
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, app = %p.app, "cannot move the app to Mico App Sink");
                        if let Err(e) = ledger.restore(exe, |before| policy.set(p.pid, before)) {
                            tracing::warn!(error = %e, app = %p.app, "cannot undo a partial move");
                        }
                    }
                }
            } else {
                match ledger.restore(exe, |before| policy.set(p.pid, before)) {
                    Ok(true) => {
                        tracing::info!(app = %p.app, "the app plays to its usual output again")
                    }
                    Ok(false) => {}
                    Err(e) => tracing::warn!(error = %e, app = %p.app, "cannot move the app back"),
                }
            }
        }
    }

    /// Stops every application capture and puts the apps Mico moved back.
    fn clear_applications(&mut self) {
        for (_, c) in std::mem::take(&mut self.captures) {
            drop(c.stream);
            self.tick_ctl.clear_application_feed(c.slot);
        }
        if self
            .routing_policy
            .as_ref()
            .is_some_and(|(_, ledger)| !ledger.is_empty())
        {
            let procs =
                crate::apps::processes(&self.enumerator, &self.snapshot.endpoints, &mut self.names);
            self.route(&procs, &BTreeSet::new());
        }
    }

    fn halt(&mut self) {
        self.outputs.clear(&mut self.tick_ctl);
        if self.mic.take().is_some() {
            self.tick_ctl.clear_mic_feed();
        }
        if self.monitor.take().is_some() {
            self.tick_ctl.clear_monitor_feed();
        }
    }
}

fn run(
    cfg: BackendConfig,
    engine: EngineRt,
    events: EventSink,
    rx: mpsc::Receiver<BackendRequest>,
    ready: mpsc::Sender<Result<(), BackendError>>,
) -> Result<(), BackendError> {
    let fail = |ready: &mpsc::Sender<Result<(), BackendError>>, e: String| {
        let _ = ready.send(Err(BackendError::Connect(e.clone())));
        Err(BackendError::Connect(e))
    };
    let _com = match Com::init() {
        Ok(c) => c,
        Err(e) => return fail(&ready, e),
    };
    let enumerator = match crate::devices::enumerator() {
        Ok(e) => e,
        Err(e) => {
            return fail(
                &ready,
                format!("no audio endpoints (is Windows Audio running?): {e}"),
            );
        }
    };
    let device_changes = match DeviceChanges::register(&enumerator) {
        Ok(changes) => Some(changes),
        Err(error) => {
            tracing::warn!(%error, "cannot subscribe to Windows audio endpoint changes; polling instead");
            None
        }
    };
    let (tick, tick_ctl) = mico_backend::rt::tick(engine);
    let (mico_tx, mico_rx) = mico_backend::jitter::feed(2, FEED_CAPACITY_FRAMES);
    let clock = match Clock::start(tick, mico_tx) {
        Ok(c) => c,
        Err(e) => return fail(&ready, format!("cannot start the engine clock: {e}")),
    };
    let playback = crate::devices::PlaybackDefaults::remember(&enumerator);
    let device = match MicoDevice::start(mico_rx) {
        Ok(d) => d,
        Err(e) => return fail(&ready, e),
    };
    let ledger_path = std::env::var_os("MICO_HOME")
        .map_or_else(
            || std::env::temp_dir().join("mico"),
            |home| PathBuf::from(home).join("state"),
        )
        .join("moved-apps.tsv");
    let routing_policy = Policy::open().and_then(|policy| match Ledger::load(ledger_path) {
        Ok(ledger) => Some((policy, ledger)),
        Err(error) => {
            tracing::warn!(%error, "cannot read the app output recovery file");
            None
        }
    });
    let mut state = State {
        cfg,
        events,
        tick_ctl,
        device,
        mic: None,
        monitor: None,
        outputs: Default::default(),
        reported: Reported::default(),
        enumerator,
        device_changes,
        playback,
        snapshot: Snapshot::default(),
        last_mic_packets: 0,
        next_attach: Instant::now() + ATTACH_RETRY,
        captures: BTreeMap::new(),
        reported_apps: None,
        names: HashMap::new(),
        app_sink: None,
        misplaced: HashMap::new(),
        routing_policy,
    };
    let _ = ready.send(Ok(()));
    state.emit(BackendEvent::Ready {
        server: "Windows Audio".into(),
    });

    let mut next_poll = Instant::now();
    let mut usb_recording = false;
    loop {
        match rx.recv_timeout(TICK) {
            Ok(BackendRequest::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(r) => {
                state.on_request(r);
                next_poll = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        state.tick_ctl.collect();
        let endpoints_changed = state
            .device_changes
            .as_ref()
            .is_some_and(DeviceChanges::take);
        // Respond to a call opening the USB input on the next 50 ms tick,
        // even when Windows has not published a recording session yet.
        let recording = state.device.status().mic_open.load(Ordering::Relaxed);
        if endpoints_changed || recording != usb_recording || Instant::now() >= next_poll {
            usb_recording = recording;
            state.reconcile(
                endpoints_changed
                    || state.device_changes.is_none()
                    || state.snapshot.own(Flow::Capture).is_none(),
            );
            next_poll = Instant::now() + POLL;
        }
    }
    state.clear_applications();
    state.halt();
    drop(clock);
    state.tick_ctl.collect();
    Ok(())
}
