//! Daily controls for the same nodes and links as Patch. No separate mixer state.
use crate::{MicoApp, shell::View, theme, widgets::meter};
use egui::{RichText, Ui};
use mico_graph::{CALL, Endpoint, Graph, Group, HEADPHONES, MIC, Node, NodeKind};
use mico_ipc::{Meters, NodePatch, Request};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct MixState {
    pub focus: Option<String>,
    check: Option<Instant>,
    detected: Option<bool>,
    sample: Option<Instant>,
    output_activity: Option<Instant>,
}
impl MixState {
    pub fn observe(&mut self, m: &Meters) {
        let now = Instant::now();
        self.sample = Some(now);
        if m.output.peak > -55. {
            self.output_activity = Some(now);
        }
        if self.check.is_some() && m.mic.peak > -45. {
            self.detected = Some(true);
        }
    }
    fn fresh(&self) -> bool {
        self.sample
            .is_some_and(|s| s.elapsed() < Duration::from_secs(1))
    }
}

#[derive(PartialEq, Debug)]
enum Route {
    None,
    Control,
    Blocked,
    Open,
}
fn route(g: &Graph, id: &str, dest: &str) -> Route {
    let from = Endpoint::new(id, "out");
    let audio = |l: &mico_graph::Link| l.to.port != "sidechain" && l.to.port != "notes";
    if !g.reaches_through(&from, dest, audio) {
        return if g.reaches(&from, dest) {
            Route::Control
        } else {
            Route::None
        };
    }
    let open = |node: &Node, port: &str| {
        if node.enabled {
            node.kind.gain_db().is_none_or(f32::is_finite)
        } else {
            node.kind.bypasses() && port != "carrier"
        }
    };
    if g.node(id).is_some_and(|n| open(n, "out"))
        && g.reaches_through(&from, dest, |l| {
            audio(l)
                && l.gain_db.is_finite()
                && g.node(&l.to.node).is_some_and(|n| open(n, &l.to.port))
        })
    {
        Route::Open
    } else {
        Route::Blocked
    }
}

fn source(n: &Node) -> bool {
    matches!(n.kind.group(), Group::Inputs | Group::Sources)
        && !matches!(n.kind, NodeKind::Keyboard)
}

impl MicoApp {
    pub(crate) fn tick_mix(&mut self) {
        if let Some(start) = self.mix.check
            && (start.elapsed() >= Duration::from_secs(6)
                || self.view != View::Mix
                || !self.fx.testing)
        {
            self.end_check();
        }
    }
    fn end_check(&mut self) {
        if self.mix.check.take().is_some() && self.fx.testing {
            self.link.send(Request::HoldMic { on: false });
            self.fx.testing = false;
        }
    }

    // Use the daemon's last confirmed enable state. An optimistic graph
    // edit must never tell the user that the microphone has already muted.
    pub(crate) fn output_toggle(&mut self, ui: &mut Ui) {
        let Some(n) = self
            .patch
            .live
            .as_ref()
            .and_then(|i| i.graph.node(CALL))
            .cloned()
        else {
            return;
        };
        self.toggle_mix(ui, &n, "Mico Mic");
    }
    fn toggle_mix(&mut self, ui: &mut Ui, n: &Node, label: &str) {
        let Some(active) = self
            .patch
            .live
            .as_ref()
            .and_then(|i| i.graph.node(&n.id))
            .map(|n| n.enabled)
        else {
            return;
        };
        let pending = self
            .patch
            .graph()
            .and_then(|g| g.node(&n.id))
            .is_none_or(|n| n.enabled != active);
        let verb = match (active, n.kind.bypasses()) {
            (true, true) => "Bypass",
            (false, true) => "Enable",
            (true, false) => "Mute",
            (false, false) => "Unmute",
        };
        let text = if pending {
            format!("Updating {label}…")
        } else {
            format!("{verb} {label}")
        };
        let mut button = egui::Button::new(RichText::new(text).color(if active {
            theme::TEXT
        } else {
            theme::FOCUS
        }))
        .min_size(egui::vec2(0., 30.));
        if !active {
            button = button.stroke(egui::Stroke::new(1., theme::FOCUS));
        }
        if ui.add_enabled(!pending, button).clicked() {
            let r = self.patch.set_node(
                &n.id,
                NodePatch {
                    enabled: Some(!active),
                    ..Default::default()
                },
            );
            self.send(r);
            self.patch.end_gesture();
        }
    }

    pub(crate) fn mix_view(&mut self, ui: &mut Ui) {
        let Some(g) = self.patch.graph().cloned() else {
            ui.spinner();
            return;
        };
        let width = ui.available_width().min(1060.);
        ui.vertical_centered(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 10.;
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Mix").size(23.).strong());
                    let playing = self.clips.iter().any(|c| c.playing)
                        || g.boards().any(|b| !self.now_playing.ids(&b.id).is_empty());
                    if playing && ui.button("Stop all playback").clicked() {
                        self.link.send(Request::StopAll);
                    }
                });
                if let Some(warning) = self
                    .status
                    .as_ref()
                    .and_then(|s| s.warnings.first())
                    .cloned()
                    .or_else(|| self.echo_warning())
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(theme::WARN, warning);
                        if ui.button("Session details").clicked() {
                            self.session_open = true;
                        }
                    });
                }
                egui::ScrollArea::vertical()
                    .id_salt("mix-rows")
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if ui.available_width() >= 720. {
                            ui.columns(2, |cols| {
                                self.mix_sources(&mut cols[0], &g);
                                self.mix_outputs(&mut cols[1], &g);
                            });
                        } else {
                            self.mix_sources(ui, &g);
                            self.mix_outputs(ui, &g);
                        }
                    });
            });
        });
    }
    fn mix_sources(&mut self, ui: &mut Ui, g: &Graph) {
        ui.label(theme::caption("SOURCES"));
        for n in g.nodes.iter().filter(|n| source(n)) {
            ui.push_id(&n.id, |ui| self.mix_row(ui, g, n));
        }
        if !g.nodes.iter().any(source) {
            ui.label("No sources connected. Add a microphone, board or app in Patch.");
        }
        if ui.button("Add a source or effect…").clicked() {
            self.view = View::Patch;
            self.open_add_menu(ui.ctx().content_rect().center() - egui::vec2(170., 140.));
        }
    }
    fn mix_outputs(&mut self, ui: &mut Ui, g: &Graph) {
        ui.label(theme::caption("DESTINATIONS"));
        for id in [CALL, HEADPHONES] {
            if let Some(n) = g.node(id) {
                ui.push_id(id, |ui| self.mix_row(ui, g, n));
            }
        }
        let effects: Vec<_> = g
            .nodes
            .iter()
            .filter(|n| n.kind.group() == Group::Effects)
            .collect();
        if !effects.is_empty() {
            ui.label(theme::caption("EFFECTS"));
            for n in effects {
                ui.push_id(&n.id, |ui| {
                    theme::card(ui, "", |ui| {
                        let name = self.title(n);
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(&name);
                            if ui.button("Show in Patch").clicked() {
                                self.frame_node(n);
                            }
                            self.toggle_mix(ui, n, "effect");
                        });
                        if g.links_to(&n.id).count() > 1 {
                            ui.label("Multiple inputs · Changes may affect other sources.");
                        }
                        if !n.enabled && matches!(n.kind, NodeKind::Vocoder { .. }) {
                            ui.label("Bypassed · Voice passes through without the carrier.");
                        }
                        if let NodeKind::Plugin { .. } = n.kind {
                            ui.collapsing("Adjust effect", |ui| self.plugin_controls(ui, &n.id));
                        }
                    });
                });
            }
        }
    }
    fn frame_node(&mut self, n: &Node) {
        self.patch.selected = [n.id.clone()].into();
        self.patch.cable = None;
        self.mix.focus = Some(n.id.clone());
        self.view = View::Patch;
    }
    fn mix_row(&mut self, ui: &mut Ui, g: &Graph, n: &Node) {
        let tint = theme::node_color(&n.kind);
        let id = n.id.as_str();
        let name = match id {
            MIC => "My voice".into(),
            HEADPHONES => "Local playback".into(),
            CALL => self
                .status
                .as_ref()
                .map_or("Mico Mic".into(), |s| s.virtual_mic.clone()),
            _ => self.title(n),
        };
        theme::card(ui, "", |ui| {
            ui.spacing_mut().item_spacing.y = 8.;
            ui.horizontal_wrapped(|ui| {
                if let NodeKind::Application { application, .. } = &n.kind {
                    self.app_icons.show(ui, application);
                }
                ui.label(RichText::new(&name).color(tint).strong().size(17.));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if id != CALL {
                        self.toggle_mix(
                            ui,
                            n,
                            match id {
                                MIC => "voice",
                                HEADPHONES => "playback",
                                _ => "source",
                            },
                        );
                    }
                    if ui.button("Show in Patch").clicked() {
                        self.frame_node(n);
                    }
                });
            });
            if id == MIC || id == HEADPHONES {
                let mic = id == MIC;
                let dev = self.status.as_ref().and_then(|s| {
                    if mic {
                        s.mic.as_ref()
                    } else {
                        s.monitor.as_ref()
                    }
                });
                let current = dev.map_or_else(|| "none".into(), |d| d.name.clone());
                if let Some(choice) = self.device_combo(
                    ui,
                    "mix-device",
                    if mic { "source" } else { "sink" },
                    &current,
                    if mic {
                        "Microphone device"
                    } else {
                        "Local playback device"
                    },
                ) {
                    if mic {
                        self.end_check();
                        self.mix.detected = None;
                    }
                    self.link.send(if mic {
                        Request::SetMic { device: choice }
                    } else {
                        Request::SetMonitor { device: choice }
                    });
                }
                if current == "none" && self.status.is_some() {
                    ui.colored_label(
                        theme::WARN,
                        if mic {
                            "Choose an input to use your voice."
                        } else {
                            "Choose a playback device to listen locally."
                        },
                    );
                }
            }
            if id == CALL {
                let msg = match &self.status {
                    None => "Checking the device…".into(),
                    Some(_) if self.virtual_mic_unavailable() => {
                        "Device unavailable · Open Session details".into()
                    }
                    Some(s) if s.consumers == 0 => {
                        format!("Choose {name} as the microphone in your call app.")
                    }
                    Some(s) if !s.mic_listeners.is_empty() => {
                        format!("In use by {}", s.mic_listeners.join(", "))
                    }
                    Some(_) => "In use · App name unavailable".into(),
                };
                ui.label(msg);
            }
            self.gain_bar(ui, n, "Level", if id == MIC { 24. } else { 12. });
            let level = match id {
                CALL => self.meters.output,
                HEADPHONES => self.meters.monitor,
                _ => self
                    .port_level(g, &Endpoint::new(id, "out"), true)
                    .unwrap_or_default(),
            };
            let level = if self.mix.fresh() {
                level
            } else {
                Default::default()
            };
            meter(ui, level.peak, level.rms, &format!("{name} signal"), 7.);
            if id == CALL {
                ui.label(if !self.mix.fresh() {
                    "Waiting for meter data"
                } else if self
                    .mix
                    .output_activity
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(850))
                {
                    "Output active"
                } else {
                    "No recent signal"
                });
            }
            if source(n) {
                self.destinations(ui, g, id);
            }
            if id == MIC {
                self.check_input(ui);
            }
            if n.kind.is_board() {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if self.is_player(id) {
                            "Open player"
                        } else {
                            "Open sounds"
                        })
                        .clicked()
                    {
                        self.open_board(id);
                    }
                    let count = self.board_clips(id).count();
                    ui.label(format!("{count} clips"));
                    if count == 0
                        && !self.is_player(id)
                        && ui.button("Add starter sounds").clicked()
                    {
                        self.add_starters(id);
                    }
                });
                self.favorites_strip(ui, id);
                for req in self.now_playing.compact(ui, &self.clips, id) {
                    self.link.send(req);
                }
            }
            if let NodeKind::Application { exclusive, .. } = n.kind {
                ui.label(if exclusive {
                    "Normal app playback redirected to Mico"
                } else {
                    "Also plays through its usual device"
                });
            }
        });
    }
    pub(crate) fn destinations(&self, ui: &mut Ui, g: &Graph, id: &str) {
        let g = self.patch.live.as_ref().map_or(g, |info| &info.graph);
        let mut names = Vec::new();
        for (dest, label) in [(CALL, "Mico Mic"), (HEADPHONES, "Local playback")] {
            match route(g, id, dest) {
                Route::Open => names.push(label.to_owned()),
                Route::Blocked => names.push(format!("{label} (muted)")),
                Route::Control => names.push(format!("{label} (sidechain)")),
                Route::None => {}
            }
        }
        ui.label(if names.is_empty() {
            "No output connected".into()
        } else {
            format!("To  {}", names.join("  ·  "))
        });
    }
    fn check_input(&mut self, ui: &mut Ui) {
        let testing = self.mix.check.is_some();
        if self.consumers() > 0 && !testing {
            ui.label("An app is using Mico Mic. This check does not mute it.");
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    testing
                        || self.status.as_ref().is_some_and(|s| s.mic.is_some())
                            && !self.fx.testing,
                    egui::Button::new(if testing { "Stop check" } else { "Check level" }),
                )
                .clicked()
            {
                if testing {
                    self.end_check();
                } else {
                    self.mix.check = Some(Instant::now());
                    self.mix.detected = Some(false);
                    self.fx.testing = true;
                    self.link.send(Request::HoldMic { on: true });
                }
            }
            ui.label(match self.mix.detected {
                Some(true) => "Sound detected",
                Some(false) if testing => "Speak into your microphone…",
                Some(false) => "No level detected. Check input and permissions.",
                None => "Opens your mic for 6 seconds. No recording.",
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidechain_and_muted_audio_are_distinct() {
        let mut g = mico_graph::default_graph();
        let fx = g.add_node(NodeKind::plugin("clap:example"));
        g.link_mut("mic-call").unwrap().to = Endpoint::new(&fx, "sidechain");
        g.connect(&Endpoint::new(&fx, "out"), &Endpoint::new(CALL, "in"));
        assert_eq!(route(&g, MIC, CALL), Route::Control);
        g.connect(&Endpoint::new(MIC, "out"), &Endpoint::new(&fx, "in"));
        g.node_mut(&fx).unwrap().enabled = false;
        assert_eq!(route(&g, MIC, CALL), Route::Open);
        g.node_mut(CALL).unwrap().enabled = false;
        assert_eq!(route(&g, MIC, CALL), Route::Blocked);
        assert_eq!(route(&g, MIC, HEADPHONES), Route::None);
    }
}
