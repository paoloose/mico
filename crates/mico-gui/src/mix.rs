//! Daily controls for the same nodes and links as Patch. No separate mixer state.
use crate::{MicoApp, shell::View, theme, widgets::meter};
use egui::{RichText, Ui};
use mico_graph::{CALL, Endpoint, Graph, Group, HEADPHONES, MIC, Node, NodeKind};
use mico_ipc::{Meters, NodePatch, Request};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct MixState {
    expanded: std::collections::BTreeSet<String>,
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
            node.gain_db().is_none_or(f32::is_finite)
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
                || !matches!(self.view, View::Mix | View::Patch)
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
        let compact = ui.available_width() < 730.;
        let outputs = g
            .nodes
            .iter()
            .filter(|n| matches!(n.id.as_str(), CALL | HEADPHONES))
            .count();
        let reserve = outputs as f32 * if compact { 82. } else { 70. } + 22.;
        let height = (ui.available_height() - reserve).max(44.);
        egui::ScrollArea::vertical()
            .id_salt("live-sources")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::caption("SOURCES"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if g.boards().any(|b| !self.now_playing.ids(&b.id).is_empty())
                            && ui.button("Stop all playback").clicked()
                        {
                            self.link.send(Request::StopAll);
                        }
                    });
                });
                if let Some(w) = self
                    .status
                    .as_ref()
                    .and_then(|s| s.warnings.first())
                    .cloned()
                    .or_else(|| self.echo_warning())
                    && ui.button(RichText::new(w).color(theme::WARN)).clicked()
                {
                    self.session_open = true;
                }
                for n in g.nodes.iter().filter(|n| source(n)) {
                    ui.separator();
                    ui.push_id(&n.id, |ui| self.channel(ui, &g, n, compact));
                }
                if !g.nodes.iter().any(source) && ui.button("Add sources in Patch").clicked() {
                    self.view = View::Patch;
                }
                for b in g
                    .boards()
                    .filter(|b| self.board_clips(&b.id).any(|c| c.favorite.is_some()))
                    .collect::<Vec<_>>()
                {
                    ui.add_space(14.);
                    ui.label(theme::caption(&format!("FAVORITES  /  {}", self.title(b))));
                    let mut pads: Vec<_> = self
                        .board_clips(&b.id)
                        .filter(|c| c.favorite.is_some())
                        .cloned()
                        .collect();
                    pads.sort_by_key(|c| c.favorite);
                    ui.horizontal_wrapped(|ui| {
                        for c in pads {
                            let r = crate::soundboard::pad(
                                ui,
                                &c,
                                138.,
                                self.now_playing.progress(&c.id),
                            );
                            if r.clicked() && c.loaded {
                                self.link.send(Request::Play {
                                    clip: c.id,
                                    gain_db: None,
                                    board: None,
                                });
                            }
                        }
                    });
                }
            });
        egui::Frame::new()
            .fill(theme::CARD)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for id in [CALL, HEADPHONES] {
                    if let Some(n) = g.node(id) {
                        if id == HEADPHONES {
                            ui.separator();
                        }
                        ui.push_id(id, |ui| self.channel(ui, &g, n, compact));
                    }
                }
            });
    }
    fn channel(&mut self, ui: &mut Ui, g: &Graph, n: &Node, compact: bool) {
        let id = n.id.as_str();
        let output = matches!(id, CALL | HEADPHONES);
        let tint = theme::node_color(&n.kind);
        let name = match id {
            MIC => "My microphone".into(),
            CALL => "Mico Mic".into(),
            _ => self.title(n),
        };
        let status = self.status.as_ref();
        let mut sub = match id {
            CALL if self.virtual_mic_unavailable() => "Device unavailable".into(),
            CALL => status.map_or_else(
                || "Connecting…".into(),
                |s| {
                    if s.consumers == 0 {
                        "Ready".into()
                    } else if s.mic_listeners.is_empty() {
                        "In use".into()
                    } else {
                        s.mic_listeners.join(", ")
                    }
                },
            ),
            HEADPHONES => status
                .and_then(|s| s.monitor.as_ref())
                .map_or("No device".into(), |m| m.description.clone()),
            _ => self.route_text(g, id),
        };
        let level = if !self.mix.fresh() {
            Default::default()
        } else {
            match id {
                CALL => self.meters.output,
                HEADPHONES => self.meters.monitor,
                _ => self
                    .port_level(g, &Endpoint::new(id, "out"), true)
                    .unwrap_or_default(),
            }
        };
        if level.peak >= 0. {
            sub = format!("Clipping · {sub}");
        }
        if id == MIC
            && let Some(device) = status.and_then(|s| s.mic.as_ref())
        {
            sub = format!("{}  ·  {sub}", device.description);
        }
        let width = ui.available_width();
        let controls = |app: &mut Self, ui: &mut Ui, w: f32| {
            ui.allocate_ui(egui::vec2(w * 0.40, 22.), |ui| {
                meter(ui, level.peak, level.rms, &format!("{name} signal"), 8.);
            });
            ui.allocate_ui(egui::vec2(w * 0.60 - 12., 22.), |ui| {
                app.gain_bar(ui, n, "Level", if id == MIC { 24. } else { 12. })
            });
        };
        ui.add_space(5.);
        ui.horizontal(|ui| {
            ui.set_height(42.);
            let label_w = if compact { width - 168. } else { width * 0.30 };
            ui.allocate_ui_with_layout(
                egui::vec2(label_w, 42.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_w);
                    ui.horizontal(|ui| {
                        if let NodeKind::Application { application, .. } = &n.kind {
                            self.app_icons.show(ui, application);
                        }
                        if self.capturing(id) {
                            ui.colored_label(theme::LIVE, "● REC");
                        }
                        if matches!(id, MIC | CALL) {
                            self.mic_icon(ui, n, g, &name);
                        }
                        let open = self.mix.expanded.contains(id);
                        let prefix = if output {
                            ""
                        } else if open {
                            "−  "
                        } else {
                            "+  "
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{prefix}{name}"))
                                        .size(15.)
                                        .strong()
                                        .color(tint),
                                )
                                .frame(false)
                                .truncate(),
                            )
                            .clicked()
                        {
                            if output {
                                self.jump_to(id);
                            } else if !self.mix.expanded.remove(id) {
                                self.mix.expanded.insert(id.into());
                            }
                        }
                    });
                    ui.add(
                        egui::Label::new(RichText::new(&sub).size(11.).color(
                            if level.peak >= 0. {
                                theme::WARN
                            } else {
                                theme::DIM
                            },
                        ))
                        .truncate(),
                    )
                    .on_hover_text(&sub);
                },
            );
            if !compact {
                controls(self, ui, width - label_w - 182.);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("•••", |ui| {
                    if ui.button("Show in Patch").clicked() {
                        self.jump_to(id);
                        ui.close();
                    }
                    if ui.button("Reset level").clicked() {
                        let req = self.patch.set_node(
                            id,
                            NodePatch {
                                gain_db: Some(0.),
                                ..Default::default()
                            },
                        );
                        self.send(req);
                        self.patch.end_gesture();
                        ui.close();
                    }
                    if n.kind.recordable()
                        && ui
                            .add_enabled(
                                self.recorder.take.is_none(),
                                egui::Button::new("Record output"),
                            )
                            .clicked()
                    {
                        self.start_take(id);
                        ui.close();
                    }
                });
                self.toggle_mix(
                    ui,
                    n,
                    match id {
                        MIC => "voice",
                        CALL => "output",
                        HEADPHONES => "local",
                        _ => "source",
                    },
                );
            });
        });
        if compact {
            ui.horizontal(|ui| controls(self, ui, width));
        }
        if !output && self.mix.expanded.contains(id) {
            ui.indent("chain", |ui| {
                if id == MIC {
                    self.check_input(ui);
                }
                if n.kind.is_board() {
                    if ui.button("Open sounds").clicked() {
                        self.open_board(id);
                    }
                    for r in self.now_playing.compact(ui, &self.clips, id) {
                        self.link.send(r);
                    }
                }
                let from = Endpoint::new(id, "out");
                for idx in g.order().unwrap_or_default() {
                    let fx = &g.nodes[idx];
                    if fx.kind.group() != Group::Effects || !g.reaches(&from, &fx.id) {
                        continue;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(self.title(fx));
                        if g.nodes
                            .iter()
                            .filter(|s| {
                                source(s) && g.reaches(&Endpoint::new(&s.id, "out"), &fx.id)
                            })
                            .count()
                            > 1
                        {
                            ui.label("Shared");
                        }
                        self.toggle_mix(ui, fx, "effect");
                    });
                }
            });
        }
        ui.add_space(4.);
    }
    pub(crate) fn jump_to(&mut self, id: &str) {
        self.patch.selected = [id.to_owned()].into();
        self.patch.cable = None;
        self.mix.focus = Some(id.to_owned());
        self.view = View::Patch;
    }
    pub(crate) fn destinations(&self, ui: &mut Ui, g: &Graph, id: &str) {
        ui.label(self.route_text(g, id));
    }
    fn route_text(&self, g: &Graph, id: &str) -> String {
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
        if names.is_empty() {
            "No output connected".into()
        } else {
            format!("To  {}", names.join("  ·  "))
        }
    }
    pub(crate) fn check_input(&mut self, ui: &mut Ui) {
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
