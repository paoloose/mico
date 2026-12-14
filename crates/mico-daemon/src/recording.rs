//! The controller owns the take. No disk I/O until Save, no sample data on IPC.
//! Disconnecting the owner releases the capture and any on-demand mic hold.
use super::{ClientId, Controller};
use mico_core::{
    ENGINE_RATE,
    engine::{
        Command,
        recorder::{Capture, Frame, Recorder},
    },
};
use mico_ipc::{ErrorCode, Event, RecordAction as Action, Recording, Response, ServerEnvelope};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

const LIMIT: usize = ENGINE_RATE as usize * 300;
const RATE: f64 = ENGINE_RATE as f64;

pub(super) struct Cue {
    pub(super) client: ClientId,
    monitor: String,
    gain: f32,
    cursor: Arc<AtomicUsize>,
    loading: Option<mpsc::Receiver<Result<Vec<Frame>, String>>>,
    length: usize,
}

pub(super) struct Take {
    client: ClientId,
    node: String,
    capture: Option<Capture>,
    frames: Arc<Vec<Frame>>,
    peaks: Vec<u8>,
    cursor: Arc<AtomicUsize>,
    playing: bool,
    notice: Option<String>,
    saving: Option<mpsc::Receiver<Result<String, String>>>,
    saved: Option<String>,
}

impl Take {
    fn drain(&mut self) -> bool {
        let Some(rx) = &mut self.capture else {
            return false;
        };
        let frames = Arc::get_mut(&mut self.frames).expect("only a finished take can be shared");
        if rx.drain(frames, LIMIT) {
            self.notice = Some("Recording stopped because the audio buffer filled.".into());
            return true;
        }
        if frames.len() == LIMIT {
            self.notice = Some("Reached the five-minute limit.".into());
            return true;
        }
        false
    }
    fn info(&self) -> Recording {
        Recording {
            node: self.node.clone(),
            recording: self.capture.is_some(),
            paused: self.capture.as_ref().is_some_and(Capture::paused),
            duration: self.frames.len() as f64 / RATE,
            playing: self.playing,
            position: self.cursor.load(Ordering::Acquire) as f64 / RATE,
            peaks: self.peaks.clone(),
            notice: self.notice.clone(),
            saving: self.saving.is_some(),
            saved: self.saved.clone(),
        }
    }
}

impl Controller {
    pub(super) fn recording_needs_mic(&self) -> bool {
        use mico_graph::{Endpoint, MIC};
        self.take.as_ref().is_some_and(|t| {
            t.capture.as_ref().is_some_and(|c| !c.paused())
                && (t.node == MIC
                    || self
                        .routing
                        .graph()
                        .audible(&Endpoint::new(MIC, "out"), &t.node))
        })
    }

    fn notify_recorder(&self, client: ClientId) {
        self.send_to(
            client,
            ServerEnvelope::event(Event::Recording {
                take: self.take.as_ref().map(Take::info),
            }),
        );
    }

    pub(super) fn stop_cue(&mut self, error: Option<String>) {
        if let Some(cue) = self.cue.take() {
            // Silence immediately even if the queue cannot accept cleanup yet.
            cue.cursor.store(usize::MAX, Ordering::Release);
            let _ = self.engine.send(Command::Recorder(None));
            self.send_to(
                cue.client,
                ServerEnvelope::event(Event::ClipPreview { clip: None, error }),
            );
        }
    }

    fn cue_gain(&self, monitor: &str) -> Option<f32> {
        if self.backend.is_none() || !self.monitor.as_ref().is_some_and(|m| m.name == monitor) {
            return None;
        }
        let node = self.routing.graph().node(mico_graph::HEADPHONES)?;
        let db = node.kind.gain_db()?;
        (node.enabled && db.is_finite()).then(|| mico_core::dsp::db_to_lin(db))
    }

    fn start_cue(&mut self, client: ClientId, clip: String, monitor: String) -> Result<(), String> {
        if self.take.is_some() {
            return Err("Finish the recording before previewing a sound".into());
        }
        if self.cue.as_ref().is_some_and(|c| c.client != client) {
            return Err("Another window is previewing a sound".into());
        }
        let gain = self
            .cue_gain(&monitor)
            .ok_or("Choose and unmute your local output in Mix")?;
        let job = self.soundboard.preview_job(&clip, gain)?;
        self.stop_cue(None);
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("pad preview".into())
            .spawn(move || {
                let _ = tx.send(job());
            })
            .map_err(|e| e.to_string())?;
        self.cue = Some(Cue {
            client,
            monitor,
            gain,
            cursor: Arc::default(),
            loading: Some(rx),
            length: 0,
        });
        self.send_to(
            client,
            ServerEnvelope::event(Event::ClipPreview {
                clip: Some(clip),
                error: None,
            }),
        );
        Ok(())
    }

    fn cue_tick(&mut self) {
        let Some(cue) = &self.cue else { return };
        if !self.clients.contains_key(&cue.client) || self.cue_gain(&cue.monitor) != Some(cue.gain)
        {
            self.stop_cue(Some(
                "Preview stopped because local playback changed".into(),
            ));
            return;
        }
        let cue = self.cue.as_mut().unwrap();
        if let Some(rx) = &cue.loading {
            let frames = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(frames)) => frames,
                Ok(Err(e)) => return self.stop_cue(Some(e)),
                Err(_) => return self.stop_cue(Some("Preview interrupted".into())),
            };
            cue.length = frames.len();
            cue.loading = None;
            let player = Recorder::Preview {
                frames: Arc::new(frames),
                cursor: cue.cursor.clone(),
            };
            if self
                .engine
                .send(Command::Recorder(Some(Box::new(player))))
                .is_err()
            {
                self.stop_cue(Some("Audio engine busy".into()));
            }
        } else if cue.cursor.load(Ordering::Acquire) >= cue.length {
            self.stop_cue(None);
        }
    }

    pub(super) fn record_request(
        &mut self,
        client: ClientId,
        rid: u64,
        action: Action,
    ) -> ServerEnvelope {
        if self.take.as_ref().is_some_and(|t| t.client != client) {
            return ServerEnvelope::err(
                rid,
                ErrorCode::Busy,
                "Another window is using the recorder",
            );
        }
        match action {
            Action::PreviewClip { clip, monitor } => {
                return match self.start_cue(client, clip, monitor) {
                    Ok(()) => ServerEnvelope::ok(rid, Response::Ok),
                    Err(e) => ServerEnvelope::err(rid, ErrorCode::BadRequest, e),
                };
            }
            Action::StopPreview => {
                if self.cue.as_ref().is_some_and(|c| c.client == client) {
                    self.stop_cue(None);
                }
                return ServerEnvelope::ok(rid, Response::Ok);
            }
            Action::Start { .. } => self.stop_cue(None),
            _ => {}
        }
        match self.record_action(client, action) {
            Ok(()) => {
                self.notify_recorder(client);
                ServerEnvelope::ok(rid, Response::Ok)
            }
            Err(e) => ServerEnvelope::err(rid, ErrorCode::BadRequest, e),
        }
    }

    fn record_action(&mut self, client: ClientId, action: Action) -> Result<(), String> {
        let busy = "Audio engine busy. Try again.";
        if let Action::Start { node } = action {
            if self.take.is_some() {
                return Err("Finish the current take first".into());
            }
            if self.backend.is_none() {
                return Err("Audio is disconnected".into());
            }
            let source = self
                .routing
                .graph()
                .node(&node)
                .filter(|n| n.kind.recordable())
                .ok_or("Choose an audio output")?;
            let split =
                matches!(source.kind, mico_graph::NodeKind::Plugin { .. }).then(|| node.clone());
            self.routing
                .set_tap(split, &mut self.engine, self.fx.as_mut())?;
            let (tap, capture) = Recorder::capture(node.clone());
            if self.engine.send(Command::Recorder(Some(tap))).is_err() {
                self.routing
                    .set_tap(None, &mut self.engine, self.fx.as_mut())?;
                return Err(busy.into());
            }
            self.take = Some(Take {
                client,
                node,
                capture: Some(capture),
                frames: Arc::default(),
                peaks: Vec::new(),
                cursor: Arc::default(),
                playing: false,
                notice: None,
                saving: None,
                saved: None,
            });
            self.mic_hold_changed();
            return Ok(());
        }
        let take = self.take.as_mut().ok_or("No recording")?;
        match action {
            Action::SetPaused { paused } => {
                take.capture
                    .as_ref()
                    .ok_or("No active recording")?
                    .set_paused(paused);
                self.mic_hold_changed();
            }
            Action::Stop | Action::Discard => {
                self.engine
                    .send(Command::Recorder(None))
                    .map_err(|_| busy)?;
                if action == Action::Discard {
                    self.take = None;
                } else {
                    if take.capture.is_some() {
                        take.drain();
                        take.capture = None;
                        if take.frames.is_empty() {
                            take.notice =
                                Some("No audio arrived. Check the device and try again.".into());
                        }
                        take.peaks = take
                            .frames
                            .chunks(take.frames.len().div_ceil(512).max(1))
                            .map(|chunk| {
                                (255.0
                                    * chunk.iter().flatten().map(|x| x.abs()).fold(0.0, f32::max))
                                    as u8
                            })
                            .collect();
                    }
                    take.playing = false;
                    take.cursor = Arc::default();
                }
                self.mic_hold_changed();
                self.routing
                    .set_tap(None, &mut self.engine, self.fx.as_mut())?;
            }
            _ if take.capture.is_some() || take.frames.is_empty() => {
                return Err("Stop recording before reviewing a take".into());
            }
            Action::Save { name } => {
                if take.saving.is_some() {
                    return Err("Already saving".into());
                }
                let dir = self.opts.paths.clips_dir.with_file_name("recordings");
                let frames = take.frames.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("save recording".into())
                    .spawn(move || {
                        let _ = tx.send(save(&dir, &name, &frames));
                    })
                    .map_err(|e| e.to_string())?;
                take.saving = Some(rx);
            }
            Action::Play | Action::Pause | Action::Seek { .. } => {
                let playing = match action {
                    Action::Play => true,
                    Action::Pause => false,
                    _ => take.playing,
                };
                if playing && self.monitor.is_none() {
                    return Err("Select a connected headphones output to listen".into());
                }
                let n = take.frames.len();
                let pos = match action {
                    Action::Seek { seconds } => ((seconds * RATE) as usize).min(n),
                    _ => take.cursor.load(Ordering::Acquire),
                };
                let cursor = Arc::new(AtomicUsize::new(if action == Action::Play && pos >= n {
                    0
                } else {
                    pos
                }));
                let preview = playing.then(|| {
                    Box::new(Recorder::Preview {
                        frames: take.frames.clone(),
                        cursor: cursor.clone(),
                    })
                });
                self.engine
                    .send(Command::Recorder(preview))
                    .map_err(|_| busy)?;
                take.playing = playing;
                take.cursor = cursor;
            }
            Action::Start { .. } | Action::StopPreview | Action::PreviewClip { .. } => {
                unreachable!()
            }
        }
        Ok(())
    }

    pub(super) fn recording_tick(&mut self) {
        self.cue_tick();
        let Some(take) = self.take.as_mut() else {
            return;
        };
        let client = take.client;
        if !self.clients.contains_key(&client) {
            let _ = self.record_action(client, Action::Discard);
            return;
        }
        let mut changed = take.playing || take.capture.is_some();
        if let Some(rx) = &take.saving {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    match result.unwrap_or_else(|_| Err("Saving interrupted".into())) {
                        Ok(path) => take.saved = Some(path),
                        Err(e) => take.notice = Some(e),
                    }
                    take.saving = None;
                    changed = true;
                }
            }
        }
        if take.playing
            && (take.cursor.load(Ordering::Acquire) >= take.frames.len()
                || self.monitor.is_none()
                || self.backend.is_none())
        {
            let _ = self.record_action(client, Action::Pause);
        } else if take.capture.is_some() {
            let interrupted = self.backend.is_none()
                || self
                    .routing
                    .graph()
                    .node(&take.node)
                    .is_none_or(|n| !n.kind.recordable());
            if interrupted {
                take.notice = Some("The recording source disconnected.".into());
            }
            if interrupted || take.drain() {
                let _ = self.record_action(client, Action::Stop);
            }
        }
        if changed {
            self.notify_recorder(client);
        }
    }
}

/// Bare names go to Mico's recordings folder. Never overwrite an existing file.
fn save(dir: &Path, name: &str, frames: &[Frame]) -> Result<String, String> {
    use std::fs::{self, OpenOptions};
    use std::io::BufWriter;
    let mut path = PathBuf::from(name.trim());
    if !path.is_absolute() {
        if path.file_name() != Some(path.as_os_str()) {
            return Err("Enter a file name or an absolute path".into());
        }
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        path = dir.join(path);
    }
    if path
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("wav"))
    {
        path.as_mut_os_string().push(".wav");
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("{} · {e}", path.display()))?;
    let write = || -> Result<(), hound::Error> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: ENGINE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut wav = hound::WavWriter::new(BufWriter::new(file), spec)?;
        for x in frames.iter().flatten() {
            wav.write_sample(*x)?;
        }
        wav.finalize()
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&path);
        return Err(e.to_string());
    }
    Ok(path.to_string_lossy().into_owned())
}
