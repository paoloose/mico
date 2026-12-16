//! The detached Live Deck controls the running Studio graph.
use crate::{MicoApp, shell::View, theme, widgets::meter};
use crate::{icons::Icon, theme::Hint as _};
use egui::{RichText, Ui};
use mico_graph::{CALL, Endpoint, Graph, Group, HEADPHONES, MIC, Node, NodeKind};
use mico_ipc::{Meters, NodePatch, Request};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct MixState {
    pub focus: Option<String>,
    pub detached: bool,
    sample: Option<Instant>,
}
impl MixState {
    pub fn observe(&mut self, _: &Meters) {
        self.sample = Some(Instant::now());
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
            audio(l) && g.node(&l.to.node).is_some_and(|n| open(n, &l.to.port))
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

fn destinations(g: &Graph) -> impl Iterator<Item = &Node> {
    g.nodes.iter().filter(|n| {
        n.kind.group() == Group::Outputs && (n.id == CALL || g.links_to(&n.id).next().is_some())
    })
}

fn connected(g: &Graph, n: &Node) -> bool {
    let start = n
        .kind
        .mod_target()
        .and_then(|t| t.target_node.as_deref())
        .unwrap_or(&n.id);
    destinations(g)
        .any(|dest| start == dest.id || g.links_from(start).any(|l| g.reaches(&l.from, &dest.id)))
}

// Preserve vendor ordering within each priority without sorting hundreds of
// parameters or allocating new lowercase names on every frame.
fn live_params(params: &[mico_ipc::ParamInfo]) -> [Option<usize>; 2] {
    let mut chosen = [None; 2];
    let mut count = 0;
    for rank in 0..=2 {
        for (i, p) in params.iter().enumerate() {
            let matches = |words: &[&str]| words.iter().any(|s| s.eq_ignore_ascii_case(&p.name));
            let priority = if matches(&["mix", "threshold", "pitch", "wet"]) {
                0
            } else if matches(&["formant", "feedback", "ratio", "delay", "reverb"]) {
                1
            } else {
                2
            };
            if priority == rank {
                chosen[count] = Some(i);
                count += 1;
                if count == 2 {
                    return chosen;
                }
            }
        }
    }
    chosen
}

impl MicoApp {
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
        let icon = if n.kind.bypasses() {
            Icon::Power
        } else if active {
            Icon::Speaker
        } else {
            Icon::Muted
        };
        let tint = if active { theme::TEXT } else { theme::WARN };
        if ui
            .add_enabled_ui(!pending, |ui| icon.mini(ui, &text, tint))
            .inner
            .clicked()
        {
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

    pub(crate) fn controls_view(&mut self, ui: &mut Ui) {
        let Some(g) = self.patch.graph().cloned() else {
            ui.spinner();
            return;
        };
        egui::Frame::new()
            .fill(egui::Color32::from_rgb(9, 9, 11))
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
                ui.horizontal(|ui| {
                    self.scenes_menu(ui);
                    if g.boards().any(|b| !self.now_playing.ids(&b.id).is_empty())
                        && Icon::Stop
                            .mini(ui, "Stop all playback", theme::TEXT)
                            .clicked()
                    {
                        self.link.send(Request::StopAll);
                    }
                });
                let outputs: Vec<_> = destinations(&g).collect();
                let inputs: Vec<_> = g
                    .nodes
                    .iter()
                    .filter(|n| source(n) && connected(&g, n))
                    .collect();
                let processors: Vec<_> = g
                    .order()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|i| &g.nodes[i])
                    .filter(|n| {
                        matches!(
                            n.kind,
                            NodeKind::Plugin { .. }
                                | NodeKind::Gain { .. }
                                | NodeKind::Pan { .. }
                                | NodeKind::Vocoder { .. }
                                | NodeKind::Mix
                        ) && !source(n)
                            && connected(&g, n)
                    })
                    .collect();
                egui::ScrollArea::vertical()
                    .id_salt("deck-outputs")
                    .max_height((ui.available_height() * 0.4).max(76.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.deck_group(ui, &g, "Outputs", &outputs));
                egui::ScrollArea::vertical()
                    .id_salt("deck-sources")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.deck_group(ui, &g, "Sources", &inputs);
                        self.deck_group(ui, &g, "Processing", &processors);
                    });
            });
    }

    fn deck_group(&mut self, ui: &mut Ui, graph: &Graph, title: &str, nodes: &[&Node]) {
        if nodes.is_empty() {
            return;
        }
        ui.add_space(3.);
        ui.label(theme::caption(title));
        let gap = ui.spacing().item_spacing.x;
        let count = (((ui.available_width() + gap) / (270. + gap)).floor() as usize)
            .clamp(1, 3)
            .min(nodes.len());
        let width = ((ui.available_width() + gap) / count as f32 - gap).floor();
        for line in nodes.chunks(count) {
            ui.horizontal_top(|ui| {
                for n in line {
                    ui.push_id(&n.id, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            egui::Frame::new()
                                .fill(egui::Color32::from_rgb(23, 23, 27))
                                .inner_margin(egui::Margin::symmetric(7, 4))
                                .corner_radius(5)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    self.deck_strip(ui, graph, n);
                                });
                        });
                    });
                }
            });
        }
    }

    fn deck_strip(&mut self, ui: &mut Ui, g: &Graph, n: &Node) {
        let id = n.id.as_str();
        let label = self.title(n);
        let output = n.kind.group() == Group::Outputs;
        let tint = theme::node_color(&n.kind);
        let level = if !self.mix.fresh() {
            Default::default()
        } else {
            match id {
                CALL => self.meters.output,
                HEADPHONES => self.meters.monitor,
                _ if output => self.meters.mixes.get(id).copied().unwrap_or_default(),
                _ => self
                    .port_level(g, &Endpoint::new(id, "out"), true)
                    .unwrap_or_default(),
            }
        };
        ui.horizontal(|ui| {
            let role = match id {
                MIC => "voice",
                CALL => "output",
                HEADPHONES => "local",
                _ if output => "output",
                _ if source(n) => "source",
                _ => "effect",
            };
            self.toggle_mix(ui, n, role);
            let remaining = ui.available_width();
            let title_width = if n.gain_db().is_some() {
                (remaining * 0.4).min(166.)
            } else {
                remaining
            };
            ui.allocate_ui_with_layout(
                egui::vec2(title_width, 24.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(title_width);
                    if let NodeKind::Output { device, .. } = &n.kind {
                        ui.add(self.output_icon(device.as_deref()).image(ui, tint, 14.));
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new(&label).strong().color(if n.enabled {
                                tint
                            } else {
                                theme::DIM
                            }))
                            .frame(false)
                            .truncate(),
                        )
                        .hint(format!("Show {label} in Studio"))
                        .clicked()
                    {
                        self.jump_to(id);
                    }
                },
            );
            if n.gain_db().is_some() {
                self.gain_bar(ui, n, "Level");
            }
        });
        if n.gain_db().is_some() {
            meter(ui, level.peak, level.rms, &format!("{label} signal"), 4.);
        }
        self.node_health(ui, n);
        match &n.kind {
            NodeKind::Pan { .. } => self.module_body(ui, g, n),
            NodeKind::Plugin { .. } => {
                if let Some(index) = self.fx.effects.iter().position(|e| e.id == id) {
                    let params = &self.fx.effects[index].params;
                    let keys = live_params(params);
                    for i in keys.into_iter().flatten() {
                        ui.push_id(i, |ui| self.param_row(ui, index, i));
                    }
                }
            }
            NodeKind::Player { .. } => {
                if let Some(clip) = self
                    .desktop
                    .player_sounds
                    .get(id)
                    .and_then(|key| self.clips.iter().find(|c| &c.id == key && c.loaded))
                {
                    for request in self.now_playing.track(ui, id, clip) {
                        self.link.send(request);
                    }
                }
            }
            NodeKind::Soundboard { .. } => {
                let collection = self
                    .desktop
                    .collections
                    .get(id)
                    .map(String::as_str)
                    .filter(|key| self.board.filters().any(|c| c == *key))
                    .unwrap_or_else(|| {
                        if self.clips.iter().any(|c| c.favorite.is_some()) {
                            crate::board::FAVORITES
                        } else {
                            ""
                        }
                    });
                let mut clips: Vec<_> = self
                    .clips
                    .iter()
                    .filter(|c| c.loaded && crate::board::Board::in_collection(c, collection))
                    .collect();
                if collection == crate::board::FAVORITES {
                    clips.sort_by_key(|c| c.favorite);
                }
                if clips.is_empty() {
                    return;
                }
                let mut trigger = None;
                ui.horizontal(|ui| {
                    let limit = (ui.available_width() / 65.).floor().clamp(1., 8.) as usize;
                    let width = (ui.available_width() / limit as f32) - ui.spacing().item_spacing.x;
                    for clip in clips.into_iter().take(limit) {
                        let b = egui::Button::selectable(clip.playing, &clip.name).truncate();
                        if ui.add_sized([width, 22.], b).hint(&clip.name).clicked() {
                            trigger = Some(clip.id.clone());
                        }
                    }
                });
                if let Some(clip) = trigger {
                    self.play_sound(&clip, id);
                }
            }
            _ => {}
        }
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
        for n in destinations(g) {
            let dest = n.id.as_str();
            let label = match dest {
                CALL => "Mico Mic".into(),
                HEADPHONES => "Local playback".into(),
                _ => self.title(n),
            };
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
