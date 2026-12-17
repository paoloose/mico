//! Patch output picker and private review player.
use crate::theme::Hint as _;
use crate::{
    app::MicoApp,
    icons::Icon,
    now_playing::{stamp, waveform},
    theme,
};
use egui::{RichText, Ui};
use mico_ipc::{RecordAction as Action, Recording, Request};

fn recording_name() -> String {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("mico_recording_{time}")
}

#[derive(Default)]
pub(crate) struct Recorder {
    pub take: Option<Recording>,
    pub hover: Option<String>,
    name: String,
    imported: bool,
    initialized: bool,
    folder: Option<std::path::PathBuf>,
    picker: Option<std::thread::JoinHandle<Result<Option<std::path::PathBuf>, String>>>,
}

impl MicoApp {
    pub(crate) fn start_take(&mut self, id: &str) {
        self.link.send(Request::Record {
            action: Action::Start { node: id.into() },
        });
        self.recorder.name = recording_name();
        self.recorder.folder = None;
        self.recorder.imported = false;
    }

    pub(crate) fn capturing(&self, id: &str) -> bool {
        self.recorder
            .take
            .as_ref()
            .is_some_and(|t| t.recording && t.node == id)
    }

    pub(crate) fn capture_strip(&mut self, ui: &mut Ui, id: &str) {
        let Some(t) = self
            .recorder
            .take
            .as_ref()
            .filter(|t| t.recording && t.node == id)
        else {
            return;
        };
        let paused = t.paused;
        let time = stamp(t.duration);
        let (status, icon, label, tint) = if paused {
            ("HOLD", Icon::Play, "Resume capture", theme::WARN)
        } else {
            ("REC", Icon::Pause, "Pause capture", theme::LIVE)
        };
        egui::Frame::new()
            .fill(theme::mix(theme::BG, tint, 0.1))
            .inner_margin(egui::Margin::symmetric(5, 2))
            .corner_radius(5)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    ui.label(RichText::new(status).size(11.).strong().color(tint));
                    ui.monospace(time);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if Icon::Stop.mini(ui, "Stop capture", tint).clicked() {
                            self.link.send(Request::Record {
                                action: Action::Stop,
                            });
                        }
                        if icon.mini(ui, label, theme::TEXT).clicked() {
                            self.link.send(Request::Record {
                                action: Action::SetPaused { paused: !paused },
                            });
                        }
                    });
                });
            });
    }

    pub(crate) fn record_control(&mut self, ui: &mut Ui, show_sources: bool) {
        if let Some(t) = &self.recorder.take {
            if t.recording {
                let label = format!("Stop · {}", stamp(t.duration));
                if ui
                    .button(RichText::new(label).strong().color(theme::LIVE))
                    .hint(format!("Recording {}", t.node))
                    .clicked()
                {
                    self.link.send(Request::Record {
                        action: Action::Stop,
                    });
                }
            }
            return;
        }
        let Some(graph) = self.patch.graph() else {
            return;
        };
        let sources: Vec<_> = graph
            .nodes
            .iter()
            .filter(|n| n.kind.recordable())
            .map(|n| (n.id.clone(), self.title(n)))
            .collect();
        let button = ui.button(RichText::new("    Record").strong().color(theme::TEXT));
        ui.painter().circle_filled(
            button.rect.left_center() + egui::vec2(10., 0.),
            4.,
            theme::LIVE,
        );
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Record"));
        let popup = egui::Popup::menu(&button);
        let popup = if show_sources {
            popup.open(true)
        } else {
            popup
        };
        popup.show(|ui| {
            ui.set_width(254.);
            if sources.iter().any(|(id, _)| id == mico_graph::CALL) {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::from_texture(self.logo(ui.ctx()))
                            .fit_to_exact_size(egui::Vec2::splat(34.)),
                    );
                    ui.vertical(|ui| {
                        ui.strong("Mico Mic");
                        ui.label(theme::caption("Your mix before call processing"));
                    });
                });
                let m = self.meters.output;
                crate::widgets::meter(ui, m.peak, m.rms, "Call mix", 6.);
                if ui
                    .add_sized(
                        [ui.available_width(), 30.],
                        egui::Button::new(
                            RichText::new("Record Mico Mic")
                                .strong()
                                .color(theme::ON_ACCENT),
                        )
                        .fill(theme::accent()),
                    )
                    .clicked()
                {
                    self.start_take(mico_graph::CALL);
                    ui.close();
                }
                ui.separator();
            }
            ui.label(theme::caption("Record another source"));
            egui::ScrollArea::vertical()
                .max_height(340.0)
                .show(ui, |ui| {
                    for (id, title) in sources.iter().filter(|(id, _)| id != mico_graph::CALL) {
                        let name = if sources.iter().filter(|(_, n)| n == title).count() > 1 {
                            format!("{title} · {id}")
                        } else {
                            title.clone()
                        };
                        let row = ui.selectable_label(false, name);
                        if row.hovered() || row.has_focus() {
                            self.recorder.hover = Some(id.clone());
                        }
                        if row.clicked() {
                            self.start_take(id);
                            ui.close();
                        }
                    }
                });
        });
    }

    pub(crate) fn review_recording(&mut self, ctx: &egui::Context) {
        if self
            .recorder
            .picker
            .as_ref()
            .is_some_and(|h| h.is_finished())
            && let Some(handle) = self.recorder.picker.take()
        {
            match handle.join() {
                Ok(Ok(Some(path))) => self.recorder.folder = Some(path),
                Ok(Ok(None)) => {}
                _ => self.toast("Folder picker unavailable. Enter a full path in File name."),
            }
        }
        let Some(t) = self.recorder.take.as_ref().filter(|t| !t.recording) else {
            return;
        };
        // A take may have started in another client before this window opened.
        if self.recorder.name.is_empty() && !self.recorder.initialized {
            self.recorder.name = recording_name();
        }
        self.recorder.initialized = true;
        let title = self
            .patch
            .graph()
            .and_then(|g| g.node(&t.node))
            .map_or_else(|| t.node.clone(), |n| self.title(n));
        let mut action = None;
        egui::Modal::new(egui::Id::unique("review-recording")).show(ctx, |ui| {
            ui.set_width(364.);
            ui.label(RichText::new("Review recording").strong().size(17.));
            ui.horizontal(|ui| {
                ui.strong(title);
                ui.weak("Local playback only");
            });
            if let Some(msg) = &t.notice {
                ui.colored_label(theme::WARN, msg);
            }
            if t.duration > 0.0 {
                let mut pos = t.position;
                if waveform(
                    ui,
                    "recording",
                    Some(&t.peaks),
                    theme::accent(),
                    &mut pos,
                    t.duration,
                    58.0,
                )
                .changed()
                {
                    action = Some(Action::Seek { seconds: pos });
                }
                ui.horizontal(|ui| {
                    let (icon, name, op) = if t.playing {
                        (Icon::Pause, "Pause recording", Action::Pause)
                    } else {
                        (Icon::Play, "Play recording", Action::Play)
                    };
                    if icon.button(ui, name).clicked() {
                        action = Some(op);
                    }
                    if Icon::Stop.button(ui, "Rewind recording").clicked() {
                        action = Some(Action::Stop);
                    }
                    ui.monospace(format!("{} / {}", stamp(pos), stamp(t.duration)));
                });
                ui.separator();
                if let Some(path) = &t.saved {
                    ui.label("Saved WAV");
                    ui.label(path);
                    if !self.recorder.imported && ui.button("Add to Sound Library").clicked() {
                        self.link.send(Request::ImportClip {
                            path: path.clone(),
                            name: None,
                            board: None,
                        });
                        self.recorder.imported = true;
                    }
                } else {
                    let folder = self
                        .recorder
                        .folder
                        .as_ref()
                        .or(self.desktop.recording_folder.as_ref())
                        .cloned();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                self.recorder.picker.is_none() && !t.saving,
                                egui::Button::new("Choose folder…"),
                            )
                            .clicked()
                        {
                            let ctx = ctx.clone();
                            let start = folder.clone();
                            self.recorder.picker = Some(std::thread::spawn(move || {
                                let result = choose_folder(start);
                                ctx.request_repaint();
                                result
                            }));
                        }
                        let path = folder
                            .as_ref()
                            .map_or_else(|| "Mico recordings".into(), |p| p.display().to_string());
                        ui.add(egui::Label::new(&path).truncate()).hint(&path);
                    });
                    ui.weak("File name · WAV");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.recorder.name)
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(f32::INFINITY),
                    );
                }
            }
            ui.horizontal(|ui| {
                if t.saved.is_none()
                    && t.duration > 0.0
                    && ui
                        .add_enabled(
                            self.recorder.picker.is_none()
                                && !t.saving
                                && !self.recorder.name.trim().is_empty(),
                            egui::Button::new(if t.saving { "Saving…" } else { "Save WAV" }),
                        )
                        .clicked()
                {
                    action = Some(Action::Save {
                        name: self
                            .recorder
                            .folder
                            .as_ref()
                            .or(self.desktop.recording_folder.as_ref())
                            .map_or_else(
                                || self.recorder.name.trim().to_owned(),
                                |d| {
                                    d.join(self.recorder.name.trim())
                                        .to_string_lossy()
                                        .into_owned()
                                },
                            ),
                    });
                }
                if ui
                    .add_enabled(
                        !t.saving,
                        egui::Button::new(if t.saved.is_some() { "Done" } else { "Discard" }),
                    )
                    .clicked()
                {
                    action = Some(Action::Discard);
                }
            });
        });
        if let Some(action) = action {
            self.link.send(Request::Record { action });
        }
    }
}

#[cfg(feature = "showcase")]
impl MicoApp {
    /// Drive the production recording picker and review player without writing a file.
    pub fn showcase_record(&mut self, ui: &mut Ui, t: f32, peaks: &[u8]) {
        let center = ui.ctx().content_rect().center();
        let picker = t < 1.4;
        let recording = t < 3.8;
        let duration = if recording { (t - 1.4).max(0.) } else { 2.4 };
        self.recorder.name = "Studio take".into();
        self.recorder.take = (!picker).then(|| Recording {
            node: mico_graph::CALL.into(),
            recording,
            paused: false,
            duration: duration.into(),
            playing: (3.8..6.2).contains(&t),
            position: (t - 3.8).clamp(0., 2.4).into(),
            peaks: peaks.to_vec(),
            notice: None,
            saving: false,
            saved: (t > 6.2).then(|| "Studio take.wav".into()),
        });
        if recording {
            let at = center - egui::vec2(110., if picker { 135. } else { 40. });
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_size(at, egui::vec2(230., 300.))),
                |ui| {
                    self.record_control(ui, picker);
                    if !picker {
                        let mut pos = f64::from(duration);
                        waveform(
                            ui,
                            "Studio take",
                            Some(peaks),
                            theme::LIVE,
                            &mut pos,
                            2.4,
                            58.,
                        );
                    }
                },
            );
        } else {
            self.review_recording(ui.ctx());
        }
    }
}

/// Run outside the UI thread. Arguments and environment values never
/// become part of the shell scripts.
pub(crate) fn choose_folder(
    start: Option<std::path::PathBuf>,
) -> Result<Option<std::path::PathBuf>, String> {
    use std::process::Command;
    let mut commands = Vec::new();
    if cfg!(windows) {
        let mut cmd = Command::new("powershell");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        cmd.args([
            "-NoProfile",
            "-STA",
            "-Command",
            r#"
            [Console]::OutputEncoding = [Text.Encoding]::UTF8
            Add-Type -AssemblyName System.Windows.Forms
            $d = New-Object System.Windows.Forms.FolderBrowserDialog
            if ($env:MICO_FOLDER) { $d.SelectedPath = $env:MICO_FOLDER }
            if ($d.ShowDialog() -eq 'OK') { $d.SelectedPath }
        "#,
        ]);
        if let Some(dir) = &start {
            cmd.env("MICO_FOLDER", dir);
        }
        commands.push(cmd);
    } else if cfg!(target_os = "macos") {
        let mut cmd = Command::new("osascript");
        cmd.args([
            "-e",
            r#"POSIX path of (choose folder with prompt "Choose a folder")"#,
        ]);
        commands.push(cmd);
    } else {
        for exe in ["zenity", "qarma", "kdialog"] {
            let mut cmd = Command::new(exe);
            if exe == "kdialog" {
                cmd.arg("--getexistingdirectory");
                if let Some(dir) = &start {
                    cmd.arg(dir);
                }
            } else {
                cmd.args(["--file-selection", "--directory", "--title=Choose a folder"]);
                if let Some(dir) = &start {
                    cmd.arg(format!("--filename={}/", dir.display()));
                }
            }
            commands.push(cmd);
        }
    }
    for mut cmd in commands {
        if let Ok(output) = cmd.output() {
            let path = std::path::PathBuf::from(
                String::from_utf8_lossy(&output.stdout).trim_end_matches(['\r', '\n']),
            );
            return Ok(
                (output.status.success() && path.is_absolute() && path.is_dir()).then_some(path),
            );
        }
    }
    Err("No folder picker available. You can enter a path instead.".into())
}
