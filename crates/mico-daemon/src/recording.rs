//! The controller owns the take. Private scratch file until Save, no sample data on IPC.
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

use std::io::{Read, Seek, SeekFrom, Write};
use tempfile::NamedTempFile;
const FRAME_BYTES: u64 = 8;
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
    file: Arc<NamedTempFile>,
    length: usize,
    peak_width: usize,
    peaks: Vec<u8>,
    cursor: Arc<AtomicUsize>,
    playing: bool,
    notice: Option<String>,
    saving: Option<mpsc::Receiver<Result<String, String>>>,
    saved: Option<String>,
}

impl Take {
    pub(super) fn blocks_update(&self) -> bool {
        self.saved.is_none() || self.saving.is_some() || self.is_recording()
    }

    pub(super) fn is_recording(&self) -> bool {
        self.capture.is_some()
    }

    fn drain(&mut self) -> bool {
        let Some(rx) = &mut self.capture else {
            return false;
        };
        let mut frames = Vec::new();
        let overflow = rx.drain(&mut frames, usize::MAX);
        // Only the control thread handles storage. A partial write is never
        // counted or exposed to the review player.
        let bytes: Vec<_> = frames
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        if let Err(e) = self.file.as_file().write_all(&bytes) {
            self.notice = Some(format!("Recording storage unavailable: {e}"));
            rx.set_paused(true);
            return true;
        }
        for [l, r] in frames {
            if self.length.is_multiple_of(self.peak_width) {
                if self.peaks.len() == 512 {
                    for i in 0..256 {
                        self.peaks[i] = self.peaks[i * 2].max(self.peaks[i * 2 + 1]);
                    }
                    self.peaks.truncate(256);
                    self.peak_width *= 2;
                }
                self.peaks.push(0);
            }
            let peak = self.peaks.last_mut().unwrap();
            *peak = (*peak).max((l.abs().max(r.abs()) * 255.) as u8);
            self.length += 1;
        }
        if overflow {
            self.notice = Some("Recording stopped because the audio buffer filled.".into());
            return true;
        }
        false
    }
    fn info(&self) -> Recording {
        Recording {
            node: self.node.clone(),
            recording: self.capture.is_some(),
            paused: self.capture.as_ref().is_some_and(Capture::paused),
            duration: self.length as f64 / RATE,
            playing: self.playing,
            position: self.cursor.load(Ordering::Acquire).min(self.length) as f64 / RATE,
            peaks: self.peaks.clone(),
            notice: self.notice.clone(),
            saving: self.saving.is_some(),
            saved: self.saved.clone(),
        }
    }
}

impl Controller {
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
            let file = Arc::new(
                NamedTempFile::new().map_err(|e| format!("Recording storage unavailable: {e}"))?,
            );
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
                file,
                length: 0,
                peak_width: 1,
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
                        if take.length == 0 {
                            take.notice =
                                Some("No audio arrived. Check the device and try again.".into());
                        }
                    }
                    take.playing = false;
                    take.cursor = Arc::default();
                }
                self.mic_hold_changed();
                self.routing
                    .set_tap(None, &mut self.engine, self.fx.as_mut())?;
            }
            _ if take.capture.is_some() || take.length == 0 => {
                return Err("Stop recording before reviewing a take".into());
            }
            Action::Save { name } => {
                if take.saving.is_some() {
                    return Err("Already saving".into());
                }
                let dir = self.opts.paths.clips_dir.with_file_name("recordings");
                let file = take.file.clone();
                let length = take.length;
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("save recording".into())
                    .spawn(move || {
                        let _ = tx.send(save(&dir, &name, &file, length));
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
                let n = take.length;
                let pos = match action {
                    Action::Seek { seconds } => ((seconds * RATE) as usize).min(n),
                    _ => take.cursor.load(Ordering::Acquire),
                };
                let cursor = Arc::new(AtomicUsize::new(if action == Action::Play && pos >= n {
                    0
                } else {
                    pos
                }));
                let preview = if playing {
                    let mut file = take.file.reopen().map_err(|e| e.to_string())?;
                    file.seek(SeekFrom::Start(
                        cursor.load(Ordering::Relaxed) as u64 * FRAME_BYTES,
                    ))
                    .map_err(|e| e.to_string())?;
                    let mut reader = std::io::BufReader::new(file);
                    Some(Box::new(
                        Recorder::stream(
                            move || {
                                let mut bytes = [0; 8];
                                reader.read_exact(&mut bytes).ok()?;
                                Some([
                                    f32::from_le_bytes(bytes[..4].try_into().unwrap()),
                                    f32::from_le_bytes(bytes[4..].try_into().unwrap()),
                                ])
                            },
                            cursor.clone(),
                        )
                        .map_err(|e| e.to_string())?,
                    ))
                } else {
                    None
                };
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
            && (take.cursor.load(Ordering::Acquire) >= take.length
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
fn save(dir: &Path, name: &str, take: &NamedTempFile, length: usize) -> Result<String, String> {
    use std::fs::{self, OpenOptions};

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
    let write = || -> std::io::Result<()> {
        let mut file = file;
        let bytes = length as u64 * FRAME_BYTES;
        write_header(&mut file, bytes)?;
        if std::io::copy(&mut take.reopen()?.take(bytes), &mut file)? != bytes {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        file.sync_all()
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&path);
        return Err(e.to_string());
    }
    Ok(path.to_string_lossy().into_owned())
}

/// IEEE float stereo WAV. RF64 carries 64-bit sizes once RIFF would overflow.
fn write_header(mut out: impl Write, bytes: u64) -> std::io::Result<()> {
    let large = bytes + 36 > u32::MAX as u64;
    if large {
        out.write_all(b"RF64\xff\xff\xff\xffWAVEds64")?;
        out.write_all(&28u32.to_le_bytes())?;
        for n in [bytes + 72, bytes, bytes / FRAME_BYTES] {
            out.write_all(&n.to_le_bytes())?;
        }
        out.write_all(&0u32.to_le_bytes())?;
    } else {
        out.write_all(b"RIFF")?;
        out.write_all(&((bytes + 36) as u32).to_le_bytes())?;
        out.write_all(b"WAVE")?;
    }
    out.write_all(b"fmt ")?;
    for n in [
        16u32,
        3 | (2 << 16),
        ENGINE_RATE,
        ENGINE_RATE * 8,
        8 | (32 << 16),
    ] {
        out.write_all(&n.to_le_bytes())?;
    }
    out.write_all(b"data")?;
    out.write_all(&u32::try_from(bytes).unwrap_or(u32::MAX).to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_takes_and_large_files() {
        let mut header = Vec::new();
        let size = u64::from(ENGINE_RATE) * 301 * FRAME_BYTES;
        write_header(&mut header, size).unwrap();
        assert_eq!(&header[40..44], &(size as u32).to_le_bytes());
        header.clear();
        write_header(&mut header, 1 << 33).unwrap();
        assert_eq!(&header[..4], b"RF64");
        assert_eq!(&header[28..36], &(1u64 << 33).to_le_bytes());
        assert_eq!(header.len(), 80);
        let mut take = NamedTempFile::new().unwrap();
        take.write_all(&0.25f32.to_le_bytes().repeat(2)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = save(dir.path(), "take", &take, 1).unwrap();
        assert_eq!(
            hound::WavReader::open(path)
                .unwrap()
                .samples::<f32>()
                .next()
                .unwrap()
                .unwrap(),
            0.25
        );
    }
}
