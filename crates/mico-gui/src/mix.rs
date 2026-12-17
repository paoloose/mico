//! The detached Studio Mode controls the running Studio graph.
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
    selected: Option<String>,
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

fn deck_panel(ui: &mut Ui, key: &str, w: f32, h: f32, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(w, h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            egui::Frame::new()
                .fill(theme::CANVAS)
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(w - 20.);
                    ui.set_height((h - 20.).max(1.));
                    if key == "channels" {
                        body(ui);
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(key)
                        .auto_shrink([false, false])
                        .show(ui, body);
                });
        },
    );
}

struct DeckDrag(String);
fn serial(n: &Node) -> bool {
    !source(n)
        && matches!(
            n.kind,
            NodeKind::Plugin { .. } | NodeKind::Gain { .. } | NodeKind::Pan { .. }
        )
}

// Only exchange positions along a single audio path. Sidechains, note inputs,
// modulation and analysis taps stay attached to their original processors.
fn neighbor<'a>(g: &'a Graph, id: &str, up: bool) -> Option<&'a str> {
    let (a, b) = if up {
        let e = g
            .links
            .iter()
            .find(|l| l.to.node == id && l.to.port == "in")?;
        (g.node(&e.from.node)?, g.node(id)?)
    } else {
        let e = g.links.iter().find(|l| {
            l.from.node == id && l.to.port == "in" && g.node(&l.to.node).is_some_and(serial)
        })?;
        (g.node(id)?, g.node(&e.to.node)?)
    };
    if !serial(a)
        || !serial(b)
        || g.links_to(&b.id).filter(|l| l.to.port == "in").count() != 1
        || g.links_from(&a.id)
            .filter(|l| {
                l.to.port != "sidechain"
                    && !g
                        .node(&l.to.node)
                        .is_some_and(|n| matches!(n.kind, NodeKind::Meter { .. }))
            })
            .count()
            != 1
    {
        return None;
    }
    Some(if up { &a.id } else { &b.id })
}

fn reordered(g: &Graph, from: &str, to: &str) -> Option<Graph> {
    if from == to {
        return None;
    }
    let mut next = g.clone();
    let up = [true, false].into_iter().find(|&up| {
        let mut cursor = from;
        for _ in 0..g.nodes.len() {
            let Some(other) = neighbor(g, cursor, up) else {
                break;
            };
            if other == to {
                return true;
            }
            cursor = other;
        }
        false
    })?;
    for _ in 0..g.nodes.len() {
        let other = neighbor(&next, from, up)?.to_owned();
        let swap = |id: &mut String| {
            if id == from {
                *id = other.clone();
            } else if *id == other {
                *id = from.to_owned();
            }
        };
        for link in &mut next.links {
            if matches!(link.to.port.as_str(), "sidechain" | "notes")
                || g.node(&link.to.node)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Meter { .. }))
            {
                continue;
            }
            swap(&mut link.from.node);
            swap(&mut link.to.node);
        }
        if other == to {
            return mico_graph::validate(&next).is_empty().then_some(next);
        }
    }
    None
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
        let inputs: Vec<_> = g
            .nodes
            .iter()
            .filter(|n| {
                source(n) && !matches!(n.kind, NodeKind::Soundboard { .. }) && connected(&g, n)
            })
            .collect();
        let outputs: Vec<_> = destinations(&g).collect();
        let effects: Vec<_> = g
            .order()
            .unwrap_or_default()
            .into_iter()
            .map(|i| &g.nodes[i])
            .filter(|n| {
                !source(n)
                    && connected(&g, n)
                    && matches!(
                        n.kind,
                        NodeKind::Plugin { .. }
                            | NodeKind::Gain { .. }
                            | NodeKind::Pan { .. }
                            | NodeKind::Vocoder { .. }
                            | NodeKind::Mix
                            | NodeKind::Lfo { .. }
                            | NodeKind::Follower { .. }
                    )
            })
            .collect();
        if !inputs
            .iter()
            .chain(&outputs)
            .chain(&effects)
            .any(|n| Some(&n.id) == self.mix.selected.as_ref())
        {
            self.mix.selected = effects
                .first()
                .or(inputs.first())
                .or(outputs.first())
                .map(|n| n.id.clone());
        }
        ui.spacing_mut().item_spacing = egui::vec2(8., 6.);
        ui.horizontal(|ui| {
            ui.add(
                egui::Image::from_texture(self.logo(ui.ctx()))
                    .fit_to_exact_size(egui::Vec2::splat(26.)),
            );
            ui.heading("Studio Mode");
            self.scenes_menu(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if g.boards().any(|b| !self.now_playing.ids(&b.id).is_empty())
                    && Icon::Stop
                        .mini(ui, "Stop all playback", theme::TEXT)
                        .clicked()
                {
                    self.link.send(Request::StopAll);
                }
                self.record_control(ui, false);
            });
        });
        ui.separator();
        let width = ui.available_width();
        let height = ui.available_height();
        let wide = width >= 870.;
        let left = (width * 0.28).clamp(244., 310.);
        let right = if wide {
            (width * 0.27).clamp(248., 340.)
        } else {
            0.
        };
        let list = |app: &mut Self, ui: &mut Ui| {
            let footer = ((inputs.len() + outputs.len()) as f32 * 27. + 42.).min(height * 0.52);
            let top = if width < 620. {
                180.
            } else {
                (ui.available_height() - footer - 13.).max(54.)
            };
            ui.label(theme::caption("Effects"));
            egui::ScrollArea::vertical()
                .id_salt("effects")
                .max_height(top - 22.)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for n in &effects {
                        ui.push_id(&n.id, |ui| app.deck_row(ui, &g, n));
                    }
                    if effects.is_empty() {
                        ui.weak("Add effects in Studio");
                    }
                });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("io")
                .max_height(footer)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    for (title, nodes) in [("Sources", &inputs), ("Outputs", &outputs)] {
                        ui.label(theme::caption(title));
                        for n in nodes {
                            ui.push_id(&n.id, |ui| app.deck_row(ui, &g, n));
                        }
                    }
                });
        };
        let editor = |app: &mut Self, ui: &mut Ui| {
            if let Some(n) = app.mix.selected.as_deref().and_then(|id| g.node(id)) {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(app.title(n))
                            .strong()
                            .size(17.)
                            .color(theme::node_color(&n.kind)),
                    );
                    if Icon::Fit.mini(ui, "Show in Studio", theme::TEXT).clicked() {
                        app.jump_to(&n.id);
                    }
                });
                if n.kind.group() != Group::Outputs && n.kind.mod_target().is_none() {
                    app.destinations(ui, &g, &n.id);
                }
                ui.separator();
                app.node_health(ui, n);
                ui.push_id(("controls", &n.id), |ui| app.module_body(ui, &g, n));
            }
        };
        if width < 620. {
            egui::ScrollArea::vertical().show(ui, |ui| {
                list(self, ui);
                editor(self, ui);
                self.deck_queue(ui, &g);
            });
            return;
        }
        ui.horizontal_top(|ui| {
            deck_panel(ui, "channels", left, height, |ui| list(self, ui));
            deck_panel(
                ui,
                "controls",
                width - left - right - if wide { 16. } else { 8. },
                height,
                |ui| {
                    editor(self, ui);
                    if !wide {
                        ui.separator();
                        self.deck_queue(ui, &g);
                    }
                },
            );
            if wide {
                deck_panel(ui, "queue", right, height, |ui| self.deck_queue(ui, &g));
            }
        });
    }

    fn deck_queue(&mut self, ui: &mut Ui, g: &Graph) {
        for board in g.soundboards() {
            ui.push_id(&board.id, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(theme::node_color(&board.kind), self.title(board));
                    self.toggle_mix(ui, board, &self.title(board));
                });
                self.gain_bar(ui, board, "Level");
                self.collection_pads(ui, &board.id, crate::board::FAVORITES);
            });
        }
        ui.separator();
        for n in g.boards() {
            if self.now_playing.ids(&n.id).is_empty() {
                continue;
            }
            if matches!(n.kind, NodeKind::Player { .. }) || g.soundboards().count() > 1 {
                ui.colored_label(theme::node_color(&n.kind), self.title(n));
            }
            for req in self.now_playing.draw(ui, &self.clips, &n.id) {
                self.link.send(req);
            }
        }
    }

    fn deck_row(&mut self, ui: &mut Ui, g: &Graph, n: &Node) {
        let id = n.id.as_str();
        let title = self.title(n);
        let tint = theme::node_color(&n.kind);
        let selected = self.mix.selected.as_deref() == Some(id);
        let role = match id {
            MIC => "voice",
            CALL => "output",
            HEADPHONES => "local",
            _ => &title,
        };
        if source(n) || n.kind.group() == Group::Outputs {
            ui.horizontal(|ui| {
                self.toggle_mix(ui, n, role);
                let w = if n.gain_db().is_some() {
                    ui.available_width() * 0.47
                } else {
                    ui.available_width()
                };
                if ui
                    .add_sized(
                        [w, 24.],
                        egui::Button::selectable(selected, RichText::new(&title).color(tint))
                            .truncate(),
                    )
                    .hint(&title)
                    .clicked()
                {
                    self.mix.selected = Some(n.id.clone());
                }
                if n.gain_db().is_some() {
                    self.gain_bar(ui, n, "Level");
                }
            });
            return;
        }
        let response = egui::Frame::new()
            .inner_margin(6)
            .corner_radius(6)
            .fill(if selected {
                theme::mix(theme::CARD, tint, 0.19)
            } else {
                theme::CARD
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let movable = serial(n)
                        && (neighbor(g, id, true).is_some() || neighbor(g, id, false).is_some());
                    if movable {
                        let (rect, grip) =
                            ui.allocate_exact_size(egui::vec2(12., 22.), egui::Sense::drag());
                        for dx in [-2., 2.] {
                            for dy in [-5., 0., 5.] {
                                ui.painter().circle_filled(
                                    rect.center() + egui::vec2(dx, dy),
                                    1.2,
                                    theme::DIM,
                                );
                            }
                        }
                        grip.dnd_set_drag_payload(DeckDrag(n.id.clone()));
                        grip.on_hover_cursor(egui::CursorIcon::Grab)
                            .hint("Drag to reorder");
                    }
                    self.toggle_mix(ui, n, role);
                    let w = ui.available_width() - if movable { 56. } else { 0. };
                    let row = ui.add_sized(
                        [w, 24.],
                        egui::Button::new(RichText::new(&title).strong().color(if n.enabled {
                            tint
                        } else {
                            theme::DIM
                        }))
                        .frame(false)
                        .truncate()
                        .sense(egui::Sense::click_and_drag()),
                    );
                    if row.clicked() {
                        self.mix.selected = Some(n.id.clone());
                    }
                    if movable {
                        row.dnd_set_drag_payload(DeckDrag(n.id.clone()));
                        row.on_hover_cursor(egui::CursorIcon::Grab)
                            .hint("Drag to reorder effects on this path");
                        ui.spacing_mut().item_spacing.x = 2.;
                        for (up, label) in [(true, "earlier"), (false, "later")] {
                            let neighbor = neighbor(g, id, up);
                            let image = Icon::Collapse.image(ui, theme::TEXT, 14.).rotate(
                                if up { std::f32::consts::PI } else { 0. },
                                egui::Vec2::splat(0.5),
                            );
                            let r = ui
                                .add_enabled(
                                    neighbor.is_some(),
                                    egui::Button::image(image).frame(false),
                                )
                                .hint(format!("Move {title} {label}"));
                            if let Some(other) = neighbor
                                && r.clicked()
                            {
                                self.move_effect(g, id, other);
                            }
                        }
                    }
                });
                if n.gain_db().is_some() {
                    self.gain_bar(ui, n, "Level");
                }
                let level = if !self.mix.fresh() {
                    Default::default()
                } else {
                    match id {
                        CALL => self.meters.output,
                        HEADPHONES => self.meters.monitor,
                        _ if n.kind.group() == Group::Outputs => {
                            self.meters.mixes.get(id).copied().unwrap_or_default()
                        }
                        _ => self
                            .port_level(g, &Endpoint::new(id, "out"), true)
                            .unwrap_or_default(),
                    }
                };
                meter(ui, level.peak, level.rms, &format!("{title} signal"), 4.);
            })
            .response;
        if serial(n)
            && let Some(from) = response.dnd_hover_payload::<DeckDrag>()
            && from.0 != id
        {
            ui.painter().rect_stroke(
                response.rect,
                6.,
                egui::Stroke::new(1., tint),
                egui::StrokeKind::Inside,
            );
            if response.dnd_release_payload::<DeckDrag>().is_some() {
                self.move_effect(g, &from.0, id);
            }
        }
    }

    fn move_effect(&mut self, g: &Graph, from: &str, to: &str) {
        if let Some(next) = reordered(g, from, to) {
            self.mix.selected = Some(from.to_owned());
            let req = self.patch.edit(|graph| *graph = next);
            self.send(req);
        } else {
            self.toast("Only effects on the same unbranched path can move together.");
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
    fn reorder_preserves_analysis_and_sidechains_and_rejects_branches() {
        let mut g = mico_graph::default_graph();
        for id in ["a", "b", "c"] {
            let mut kind = NodeKind::plugin("clap:test");
            if let NodeKind::Plugin { sidechain, .. } = &mut kind {
                *sidechain = true;
            }
            mico_graph::chain_insert(&mut g, 3, Node::new(id, kind)).unwrap();
        }
        let tap = g.add_node(NodeKind::meter());
        let meter = g.connect(&Endpoint::new("a", "out"), &Endpoint::new(&tap, "in"));
        let side = g.connect(
            &Endpoint::new(mico_graph::BOARD, "out"),
            &Endpoint::new("b", "sidechain"),
        );
        let next = reordered(&g, "c", "a").unwrap();
        assert_eq!(mico_graph::mic_chain(&next).unwrap(), ["c", "a", "b"]);
        assert_eq!(next.link(&meter), g.link(&meter));
        assert_eq!(next.link(&side), g.link(&side));
        assert_eq!(reordered(&next, "c", "b"), Some(g.clone()));
        g.connect(&Endpoint::new("b", "out"), &Endpoint::new(HEADPHONES, "in"));
        assert!(reordered(&g, "a", "c").is_none());
    }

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
