//! Modules: a node of the patch drawn on the canvas with its controls inside, like a
//! Bespoke module. The title bar carries the on/off light, the name (double-click to rename),
//! the collapse arrow and a menu; dragging it moves the module (and the rest of the
//! selection).

use egui::{Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, vec2};
use mico_graph::{Endpoint, Graph, Node, NodeKind, VocoderSettings};
use mico_ipc::{MeterPair, NodePatch, Request};

use super::{TITLE_H, WIDTH_RANGE, resizable, width_of};
use crate::app::MicoApp;
use crate::icons::Icon;
use crate::theme::{self, Category};
use crate::widgets::{ValueBar, enable_light, meter};

// Identify the physical and virtual microphones by role even after a rename.
// Keep the header height fixed so ports and saved module positions stay aligned.
fn mic_role(kind: &NodeKind) -> Option<(&'static str, &'static str)> {
    match kind {
        NodeKind::Microphone { .. } => Some((
            "From your mic",
            "Your voice starts here. Choose your physical microphone.",
        )),
        NodeKind::MicoMic { .. } => Some((
            "To your apps",
            "Choose Mico Mic as the microphone in your call or recording app.",
        )),
        _ => None,
    }
}

/// A small frameless button drawn by `paint` (the default fonts lack the usual glyphs).
fn glyph_button(
    ui: &mut Ui,
    paint: impl FnOnce(&egui::Painter, Rect, egui::Color32),
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    let color = if r.hovered() { theme::TEXT } else { theme::DIM };
    if r.hovered() {
        ui.painter()
            .rect_filled(rect, theme::RADIUS, theme::CONTROL_HOVER);
    }
    paint(ui.painter(), rect, color);
    r
}

impl MicoApp {
    /// What a node is called: its name, or for a plugin without one the plugin's.
    pub(crate) fn title(&self, node: &Node) -> String {
        if node.label.is_none()
            && matches!(node.kind, NodeKind::Plugin { .. })
            && let Some(e) = self.fx.effects.iter().find(|e| e.id == node.id)
        {
            return e.name.clone();
        }
        node.title().to_owned()
    }

    /// The level at a port, from the meters the daemon sends.
    pub(crate) fn port_level(
        &self,
        graph: &Graph,
        end: &Endpoint,
        output: bool,
    ) -> Option<MeterPair> {
        let node = graph.node(&end.node)?;
        let m = &self.meters;
        match node.kind {
            NodeKind::Plugin { .. } if end.port != "sidechain" => {
                match m.effects.iter().find(|e| e.id == node.id) {
                    Some(e) if output => e.output,
                    Some(e) => Some(MeterPair {
                        peak: e.input_peak,
                        rms: e.input_rms,
                    }),
                    None => m.ports.get(end).copied(),
                }
            }
            NodeKind::Mix | NodeKind::Add | NodeKind::MicoMic { .. } | NodeKind::Output { .. } => {
                m.mixes.get(&node.id).copied().or(m.ports.get(end).copied())
            }
            NodeKind::Microphone { .. }
            | NodeKind::Soundboard { .. }
            | NodeKind::Player { .. }
            | NodeKind::Application { .. }
            | NodeKind::Plugin { .. }
            | NodeKind::Vocoder { .. }
            | NodeKind::Gain { .. }
            | NodeKind::Pan { .. }
            | NodeKind::Meter { .. }
            | NodeKind::Keyboard
            | NodeKind::Lfo { .. }
            | NodeKind::Follower { .. }
            | NodeKind::Note { .. } => m.ports.get(end).copied(),
        }
    }

    pub(crate) fn send(&mut self, req: Option<Request>) {
        if let Some(r) = req {
            self.link.send(r);
        }
    }

    /// Changes a live setting of `id` (one undo step per gesture).
    fn live(&mut self, id: &str, patch: NodePatch, end: bool) {
        let r = self.patch.set_node(id, patch);
        self.send(r);
        if end {
            self.patch.end_gesture();
        }
    }

    fn resize_grip(&mut self, ui: &mut Ui, node: &Node, rect: Rect, w: f32, body_height: f32) {
        use egui::CursorIcon::{ResizeHorizontal, ResizeNwSe, ResizeVertical};
        let end = rect.right_bottom();
        let mut color = theme::DIM;
        for (area, cursor, x, y, suffix) in [
            (
                Rect::from_min_max(
                    rect.right_top() + vec2(-4.0, TITLE_H),
                    end + vec2(3.0, -14.0),
                ),
                ResizeHorizontal,
                true,
                false,
                " width",
            ),
            (
                Rect::from_min_max(rect.left_bottom() + vec2(8.0, -5.0), end + vec2(-14.0, 3.0)),
                ResizeVertical,
                false,
                true,
                " height",
            ),
            (
                Rect::from_min_max(end - Vec2::splat(14.0), end + Vec2::splat(3.0)),
                ResizeNwSe,
                true,
                true,
                "",
            ),
        ] {
            let r = ui
                .interact(
                    area,
                    ui.scope_id().with(("resize", &node.id, suffix)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(cursor);
            r.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Splitter,
                    true,
                    format!("Resize {}{suffix}", self.title(node)),
                )
            });
            if r.hovered() || r.dragged() {
                color = theme::TEXT;
            }
            if r.dragged() {
                let delta = r.drag_delta();
                if x {
                    self.desktop.widths.insert(
                        node.id.clone(),
                        (w + delta.x).clamp(super::min_width(&node.kind), WIDTH_RANGE.1),
                    );
                }
                if y {
                    self.desktop
                        .heights
                        .insert(node.id.clone(), (body_height + delta.y).clamp(24.0, 1200.0));
                }
            }
            if r.double_clicked() {
                if x {
                    self.desktop.widths.remove(&node.id);
                }
                if y {
                    self.desktop.heights.remove(&node.id);
                }
            }
            if r.drag_stopped() || r.double_clicked() {
                self.save_desktop();
            }
        }
        for k in [6.0, 10.0] {
            ui.painter().line_segment(
                [end - vec2(k, 2.0), end - vec2(2.0, k)],
                Stroke::new(1.0, color),
            );
        }
    }

    /// Draws element `node` (an Adder): a circle with its symbol, no title or body.
    fn element(&mut self, ui: &mut Ui, node: &Node, at: Pos2) -> egui::Response {
        let rect = Rect::from_min_size(at, vec2(super::ELEMENT, super::ELEMENT));
        let r = ui.interact(
            rect,
            ui.scope_id().with(("element", &node.id)),
            Sense::click_and_drag(),
        );
        let name = self.title(node);
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} module"))
        });
        let cat = Category::from(node.kind.group());
        let selected = self.patch.selected.contains(&node.id);
        let level = self
            .meters
            .mixes
            .get(&node.id)
            .map_or(f32::NEG_INFINITY, |m| m.peak);
        // brighter while sound passes
        let lit = ((level + 60.0) / 60.0).clamp(0.0, 1.0) * f32::from(node.enabled);
        let p = ui.painter();
        let c = rect.center();
        let radius = super::ELEMENT / 2.0;
        p.circle_filled(
            c,
            radius,
            theme::mix(theme::CARD, cat.color(), 0.15 + 0.35 * lit),
        );
        let ring = if self.capturing(&node.id) {
            Stroke::new(2., theme::LIVE)
        } else if selected {
            Stroke::new(1.5, theme::ACCENT)
        } else if r.hovered() {
            Stroke::new(1.0, theme::TEXT)
        } else {
            Stroke::new(1.0, cat.color())
        };
        p.circle_stroke(c, radius - 0.5, ring);
        let ink = if node.enabled {
            theme::TEXT
        } else {
            theme::DIM
        };
        let arm = radius * 0.45;
        p.line_segment(
            [c - vec2(arm, 0.0), c + vec2(arm, 0.0)],
            Stroke::new(2.0, ink),
        );
        p.line_segment(
            [c - vec2(0.0, arm), c + vec2(0.0, arm)],
            Stroke::new(2.0, ink),
        );
        r.on_hover_text(format!("{name}: adds every cable into it"))
    }

    /// Draws module `node` with its top-left corner at `at`.
    pub(crate) fn module(&mut self, ui: &mut Ui, graph: &Graph, node: &Node, at: Pos2) {
        if super::is_element(&node.kind) {
            let r = self.element(ui, node, at);
            self.patch.rects.insert(node.id.clone(), r.rect);
            if self.capturing(&node.id) {
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt(("take", &node.id))
                        .max_rect(Rect::from_min_size(at + vec2(0., 34.), vec2(150., 32.))),
                    |ui| self.capture_strip(ui, &node.id),
                );
            }
            self.grab(ui, graph, node, &r);
            return;
        }
        let w = width_of(&self.desktop.widths, node);
        let preferred = self.desktop.heights.get(&node.id).copied();
        let mut body_height = 0.0;
        let cat = Category::from(node.kind.group());
        let selected = self.patch.selected.contains(&node.id);
        let collapsed = self.patch.collapsed.contains(&node.id);
        let endpoint = mic_role(&node.kind).is_some();
        let outline = if self.capturing(&node.id) {
            theme::LIVE
        } else if selected {
            theme::ACCENT
        } else if endpoint {
            theme::mix(theme::LINE, cat.color(), 0.85)
        } else {
            theme::mix(theme::LINE, cat.color(), 0.45)
        };
        let max = Rect::from_min_size(at, vec2(w, 4000.0));
        let id = node.id.clone();
        let inner = ui.scope_builder(
            UiBuilder::new().max_rect(max).id_salt(("module", &id)),
            |ui| {
                egui::Frame::new()
                    .fill(if node.enabled {
                        theme::CARD
                    } else {
                        theme::mix(theme::CARD, theme::BG, 0.5)
                    })
                    .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, outline))
                    .corner_radius(if endpoint { 9 } else { theme::RADIUS })
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        let title = self.title_bar(ui, graph, node, cat, collapsed);
                        if !collapsed {
                            let min_h = Self::ports_height(&node.kind) - TITLE_H;
                            egui::Frame::new()
                                .inner_margin(egui::Margin {
                                    left: 14,
                                    right: 14,
                                    top: 8,
                                    bottom: 10,
                                })
                                .show(ui, |ui| {
                                    ui.set_width(w - 28.0);
                                    ui.set_min_height(
                                        (min_h - 18.0).max(preferred.unwrap_or_default()),
                                    );
                                    if !node.enabled {
                                        ui.disable();
                                    }
                                    self.module_body(ui, graph, node);
                                    body_height = ui.min_rect().height();
                                });
                        } else {
                            ui.add_space((Self::ports_height(&node.kind) - TITLE_H).max(4.0));
                        }
                        self.capture_strip(ui, &node.id);
                        title
                    })
                    .inner
            },
        );
        let rect = inner.response.rect;
        self.patch.rects.insert(id.clone(), rect);
        if resizable(&node.kind) && !collapsed {
            self.resize_grip(ui, node, rect, w, body_height);
        }
        let title = inner.inner;
        self.grab(ui, graph, node, &title);
        if title.double_clicked() {
            self.patch.start_rename(&id, self.title(node));
        }
    }

    /// Selecting, moving (Alt: copies), dropping on a cable and the menu, by the module's
    /// handle `title` (its title bar, or the whole of an element).
    fn grab(&mut self, ui: &mut Ui, graph: &Graph, node: &Node, title: &egui::Response) {
        let id = node.id.clone();
        let selected = self.patch.selected.contains(&id);
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        if title.drag_started() && !selected && !shift {
            self.patch.selected = [id.clone()].into();
            self.patch.cable = None;
        }
        if title.drag_started() && alt {
            // Alt+drag: leave the originals and carry copies
            let positions = self.patch.positions.clone();
            self.duplicate_selection(&positions, Vec2::ZERO);
            self.patch.dragging_copies = !self.patch.selected.contains(&id);
        }
        if title.dragged() {
            let positions = self.patch.positions.clone();
            let grabbed = if self.patch.dragging_copies {
                self.patch.selected.iter().next().cloned()
            } else {
                Some(id.clone())
            };
            if let Some(grabbed) = grabbed {
                self.move_modules(&grabbed, title.drag_delta(), &positions);
            }
        }
        if title.drag_stopped() {
            self.save_desktop();
            if !std::mem::take(&mut self.patch.dragging_copies) {
                self.drop_on_cable(graph, &id);
            }
        }
        if title.clicked() {
            if shift {
                if !self.patch.selected.remove(&id) {
                    self.patch.selected.insert(id.clone());
                }
            } else {
                self.patch.selected = [id.clone()].into();
            }
            self.patch.cable = None;
        }
        title.context_menu(|ui| self.module_menu(ui, graph, node));
    }

    fn title_bar(
        &mut self,
        ui: &mut Ui,
        graph: &Graph,
        node: &Node,
        cat: Category,
        collapsed: bool,
    ) -> egui::Response {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, TITLE_H), Sense::hover());
        let title = ui.interact(rect, ui.scope_id().with("title"), Sense::click_and_drag());
        let role = mic_role(&node.kind);
        let radius = if role.is_some() { 8 } else { theme::RADIUS };
        let name = self.title(node);
        title.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} module"))
        });
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius {
                nw: radius,
                ne: radius,
                sw: 0,
                se: 0,
            },
            if role.is_some() {
                theme::mix(theme::CARD, cat.color(), 0.32)
            } else {
                cat.title_fill()
            },
        );
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink2(vec2(6.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let label = format!("{name} on");
        let on = node.enabled;
        if enable_light(&mut row, on, cat.color(), &label).clicked() {
            self.live(
                &node.id,
                NodePatch {
                    enabled: Some(!on),
                    ..NodePatch::default()
                },
                true,
            );
        }
        if collapsed && let Some((label, tip)) = role {
            row.label(RichText::new(label).color(cat.color()).size(10.))
                .on_hover_text(tip);
        }
        let renaming = self
            .patch
            .renaming
            .as_ref()
            .filter(|(id, _)| *id == node.id)
            .map(|(_, t)| t.clone());
        match renaming {
            Some(mut text) => {
                let r = row.add(
                    egui::TextEdit::singleline(&mut text)
                        .desired_width(w - 80.0)
                        .font(egui::FontId::proportional(12.0)),
                );
                // focus once: asking every frame would undo Enter and clicks elsewhere
                let fresh = !self.patch.rename_focused;
                if fresh {
                    r.request_focus();
                    self.patch.rename_focused = true;
                }
                if !fresh && !r.has_focus() {
                    self.patch.renaming = None;
                    self.patch.rename_focused = false;
                    if !row.input(|i| i.key_pressed(egui::Key::Escape)) {
                        let label =
                            (text.trim() != node.kind.label()).then(|| text.trim().to_string());
                        self.live(
                            &node.id,
                            NodePatch {
                                label: Some(label.filter(|l| !l.is_empty())),
                                ..NodePatch::default()
                            },
                            true,
                        );
                    }
                } else {
                    self.patch.renaming = Some((node.id.clone(), text));
                }
            }
            None => {
                row.add(
                    egui::Label::new(RichText::new(&name).size(13.0).strong().color(if on {
                        theme::TEXT
                    } else {
                        theme::DIM
                    }))
                    .truncate()
                    .selectable(false),
                );
            }
        }
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |row| {
            let menu = glyph_button(row, |p, r, c| {
                for dx in [-4.0, 0.0, 4.0] {
                    p.circle_filled(r.center() + vec2(dx, 0.0), 1.4, c);
                }
            });
            menu.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} actions"))
            });
            egui::Popup::menu(&menu).show(|ui| self.module_menu(ui, graph, node));
            let caret = glyph_button(row, move |p, r, c| {
                let m = r.center();
                let pts = if collapsed {
                    vec![
                        m + vec2(-2.0, -4.0),
                        m + vec2(3.0, 0.0),
                        m + vec2(-2.0, 4.0),
                    ]
                } else {
                    vec![
                        m + vec2(-4.0, -2.0),
                        m + vec2(4.0, -2.0),
                        m + vec2(0.0, 3.0),
                    ]
                };
                p.add(egui::Shape::convex_polygon(pts, c, Stroke::NONE));
            });
            let what = if collapsed { "Expand" } else { "Collapse" };
            caret.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{what} {name}"))
            });
            if caret.clicked() {
                if collapsed {
                    self.patch.collapsed.remove(&node.id);
                } else {
                    self.patch.collapsed.insert(node.id.clone());
                }
                self.desktop.collapsed = self.patch.collapsed.clone();
                self.save_desktop();
            }
        });
        title
    }

    fn module_menu(&mut self, ui: &mut Ui, graph: &Graph, node: &Node) {
        let id = node.id.clone();
        if node.kind.recordable() && !self.capturing(&id) {
            if ui
                .add_enabled(
                    self.recorder.take.is_none(),
                    egui::Button::new(RichText::new("Record output").color(theme::LIVE)),
                )
                .on_disabled_hover_text("Finish your current take first")
                .clicked()
            {
                self.start_take(&id);
                ui.close();
            }
            ui.separator();
        }
        if ui.button("Rename").clicked() {
            self.patch.start_rename(&id, self.title(node));
            ui.close();
        }
        if node.kind.singleton_id().is_none() && ui.button("Duplicate").clicked() {
            self.patch.selected = [id.clone()].into();
            let positions = self.patch.positions.clone();
            self.duplicate_selection(&positions, Vec2::splat(30.0));
            ui.close();
        }
        if let NodeKind::Soundboard { .. } = node.kind
            && ui.button("Open view").clicked()
        {
            self.open_board(&id);
            ui.close();
        }
        if let NodeKind::Plugin { .. } = node.kind {
            let native = self
                .fx
                .effects
                .iter()
                .any(|e| e.id == id && e.native_editor);
            if native && ui.button("Open editor").clicked() {
                self.link
                    .send(Request::OpenPluginEditor { effect: id.clone() });
                ui.close();
            }
            if ui.button("Open in a window").clicked() {
                self.fx.inspectors.insert(id.clone());
                ui.close();
            }
        }
        let unconnected = !graph
            .links
            .iter()
            .any(|l| l.from.node == id || l.to.node == id);
        if unconnected && node.kind.takes_sound() && !node.kind.outputs().is_empty() {
            ui.menu_button("Put on a cable", |ui| {
                for l in &graph.links {
                    let name = |e: &Endpoint| {
                        graph
                            .node(&e.node)
                            .map_or(e.node.clone(), |n| self.title(n))
                    };
                    let label = format!("{} to {}", name(&l.from), name(&l.to));
                    if ui.button(label).clicked() {
                        let (cable, moved) = (l.id.clone(), node.clone());
                        let r = self.patch.edit(|g| {
                            g.remove_node(&moved.id);
                            let _ = mico_graph::insert_on_link(g, &cable, moved);
                        });
                        self.send(r);
                        ui.close();
                    }
                }
            });
        }
        if !unconnected && ui.button("Disconnect").clicked() {
            let r = self
                .patch
                .edit(|g| g.links.retain(|l| l.from.node != id && l.to.node != id));
            self.send(r);
            ui.close();
        }
        if !matches!(node.kind, NodeKind::MicoMic { .. }) && ui.button("Delete").clicked() {
            let r = self.patch.edit(|g| {
                g.remove_node(&id);
            });
            self.send(r);
            self.patch.selected.remove(&id);
            ui.close();
        }
    }

    /// A node's own level as a value bar.
    pub(crate) fn gain_bar(&mut self, ui: &mut Ui, node: &Node, label: &str, max: f32) {
        let Some(mut db) = node.kind.gain_db() else {
            return;
        };
        let color = Category::from(node.kind.group()).color();
        let r = ValueBar::db(label, &mut db, -60.0, max)
            .color(color)
            .show(ui);
        if r.changed() {
            self.live(
                &node.id,
                NodePatch {
                    gain_db: Some(db),
                    ..NodePatch::default()
                },
                false,
            );
        }
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            self.patch.end_gesture();
        }
    }

    pub(crate) fn port_meter(
        &self,
        ui: &mut Ui,
        graph: &Graph,
        node: &Node,
        port: &str,
        output: bool,
        what: &str,
    ) {
        let level = self
            .port_level(graph, &Endpoint::new(&node.id, port), output)
            .unwrap_or_default();
        meter(
            ui,
            level.peak,
            level.rms,
            &format!("{} {what}", self.title(node)),
            6.0,
        );
    }

    /// The source and destination have dedicated faceplates. Both read the
    /// actual signal, before the patch for the mic and after it for apps.
    fn mic_panel(&self, ui: &mut Ui, node: &Node, level: MeterPair) {
        let Some((label, tip)) = mic_role(&node.kind) else {
            return;
        };
        let input = matches!(node.kind, NodeKind::Microphone { .. });
        let color = if node.enabled {
            Category::from(node.kind.group()).color()
        } else {
            theme::DIM
        };
        let (panel, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(panel, 7., color);
        let c = panel.left_center() + vec2(23., 0.);
        let ink = theme::BG;
        let stroke = Stroke::new(2., ink);
        if input {
            p.rect_filled(
                Rect::from_center_size(c - vec2(0., 4.), vec2(10., 17.)),
                5.,
                ink,
            );
            let arc = (0..=16)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::PI / 16.;
                    c + vec2(a.cos(), a.sin()) * 9.
                })
                .collect();
            p.add(egui::Shape::line(arc, stroke));
            p.line_segment([c + vec2(0., 9.), c + vec2(0., 13.)], stroke);
            p.line_segment([c + vec2(-5., 13.), c + vec2(5., 13.)], stroke);
        } else {
            p.circle_filled(c, 3.5, ink);
            for side in [-1., 1.] {
                for radius in [8., 13.] {
                    let arc = (-8..=8)
                        .map(|i| {
                            let a = i as f32 * 0.11;
                            c + vec2(side * a.cos(), a.sin()) * radius
                        })
                        .collect();
                    p.add(egui::Shape::line(arc, stroke));
                }
            }
        }
        let start = panel.left_top() + vec2(46., 15.);
        p.text(
            start,
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.),
            ink,
        );
        let step = (panel.width() - 58.) / 26.;
        for i in 0..26 {
            let pos = start + vec2(i as f32 * step, 12.);
            let db = -60. + (i + 1) as f32 * 60. / 26.;
            let lit = if level.rms >= db || (level.peak - db).abs() < 1.16 {
                ink
            } else {
                theme::mix(color, ink, 0.22)
            };
            p.rect_filled(Rect::from_min_size(pos, vec2(step - 1., 9.)), 0.6, lit);
        }
        let readout = if level.peak.is_finite() {
            format!("{label} · {:.1} dBFS", level.peak)
        } else {
            format!("{label} · silent")
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Meter, true, &readout));
        response.on_hover_text(format!("{tip}\n{readout}"));
        ui.add_space(3.);
    }

    fn module_body(&mut self, ui: &mut Ui, graph: &Graph, node: &Node) {
        match &node.kind {
            NodeKind::Add => {}
            NodeKind::Player { .. } => self.player_body(ui, graph, node),
            NodeKind::Keyboard => self.keyboard_body(ui, node),
            NodeKind::Lfo { .. } | NodeKind::Follower { .. } => {
                self.modulator_body(ui, graph, node)
            }
            NodeKind::Microphone { .. } => {
                let level = self
                    .port_level(graph, &Endpoint::new(&node.id, "out"), true)
                    .unwrap_or_default();
                self.mic_panel(ui, node, level);
                let current = self
                    .status
                    .as_ref()
                    .and_then(|s| s.mic.as_ref().map(|d| d.name.clone()))
                    .unwrap_or_else(|| "default".into());
                if let Some(dev) =
                    self.device_combo(ui, "mic-device", "source", &current, "Microphone device")
                {
                    self.link.send(Request::SetMic { device: dev });
                }
                self.gain_bar(ui, node, "Level", 24.0);
                self.mic_test_button(ui);
            }
            NodeKind::Soundboard { .. } => {
                self.gain_bar(ui, node, "Level", 12.0);
                self.port_meter(ui, graph, node, "out", true, "level");
                let count = self.board_clips(&node.id).count();
                let playing = self.board_clips(&node.id).filter(|c| c.playing).count();
                ui.label(
                    RichText::new(match playing {
                        0 => format!("{count} clips"),
                        n => format!("{count} clips · {n} playing"),
                    })
                    .size(11.0)
                    .color(theme::DIM),
                );
                // Keep the launch controls above the variable-height playback queue.
                ui.push_id(("favorites", &node.id), |ui| {
                    self.favorites_strip(ui, &node.id)
                });
                ui.horizontal(|ui| {
                    if ui.button("Open pads").clicked() {
                        self.open_board(&node.id);
                    }
                    if playing > 0 && Icon::Stop.button(ui, "Stop all").clicked() {
                        for c in self
                            .board_clips(&node.id)
                            .filter(|c| c.playing)
                            .cloned()
                            .collect::<Vec<_>>()
                        {
                            self.link.send(Request::Stop { clip: c.id });
                        }
                    }
                });
                // Everything playing now, to seek, pause, loop or stop.
                let clips: Vec<_> = self.board_clips(&node.id).cloned().collect();
                for r in self.now_playing.compact(ui, &clips, &node.id) {
                    self.link.send(r);
                }
            }
            NodeKind::Application {
                application,
                exclusive,
            } => {
                ui.label(
                    RichText::new(application.display_name())
                        .size(11.0)
                        .color(theme::DIM),
                );
                self.port_meter(ui, graph, node, "out", true, "level");
                // where Mico can take an app's audio away from its output: PipeWire, and
                // Core Audio process taps (muted taps)
                if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
                    let mut only = *exclusive;
                    let r = ui.checkbox(&mut only, "Only to Mico").on_hover_text(
                        "Mute normal playback even without cables. Connect to Headphones to listen through Mico. Uncheck to restore normal playback or turn off the module to stop capture.",
                    );
                    if r.changed() {
                        let id = node.id.clone();
                        let req = self.patch.edit(|g| {
                            if let Some(NodeKind::Application { exclusive, .. }) =
                                g.node_mut(&id).map(|n| &mut n.kind)
                            {
                                *exclusive = only;
                            }
                        });
                        self.send(req);
                    }
                }
            }
            NodeKind::Plugin { .. } => {
                if self.fx.effects.iter().any(|e| e.id == node.id) {
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(60.0);
                    self.plugin_controls(ui, &node.id);
                } else {
                    ui.label(RichText::new("Starting…").size(11.0).color(theme::DIM));
                }
                let out = if node.kind.outputs().is_empty() {
                    "in"
                } else {
                    "out"
                };
                self.port_meter(ui, graph, node, out, out == "out", "output");
            }
            NodeKind::Vocoder { settings } => self.vocoder_body(ui, graph, node, *settings),
            NodeKind::Mix => {
                let inputs: Vec<_> = graph.links_to(&node.id).cloned().collect();
                if inputs.is_empty() {
                    ui.label(
                        RichText::new("Connect any number of cables to its input.")
                            .size(11.0)
                            .color(theme::DIM),
                    );
                }
                for l in inputs {
                    let source = graph
                        .node(&l.from.node)
                        .map_or(l.from.node.clone(), |n| self.title(n));
                    self.cable_gain_bar(ui, &l.id, &source);
                    let m = self
                        .meters
                        .mix_inputs
                        .get(&l.id)
                        .copied()
                        .unwrap_or_default();
                    meter(
                        ui,
                        m.peak,
                        m.rms,
                        &format!("{source} into {}", self.title(node)),
                        4.0,
                    );
                }
                self.port_meter(ui, graph, node, "out", true, "sum");
            }
            NodeKind::Gain { .. } => {
                self.gain_bar(ui, node, "Gain", 24.0);
                self.port_meter(ui, graph, node, "out", true, "level");
            }
            NodeKind::Pan { pan } => {
                let mut v = *pan;
                let r = ValueBar::new("Pan", &mut v, -1.0, 1.0)
                    .color(Category::Utilities.color())
                    .default_value(0.0)
                    .show(ui);
                if r.changed() {
                    self.live(
                        &node.id,
                        NodePatch {
                            pan: Some(v),
                            ..NodePatch::default()
                        },
                        false,
                    );
                }
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    self.patch.end_gesture();
                }
            }
            NodeKind::Meter { view } => {
                let start = ui.cursor().top();
                let view = *view;
                let title = self.title(node);
                // what it shows: a live setting
                ui.horizontal_wrapped(|ui| {
                    for v in mico_graph::MeterView::ALL {
                        let r = ui.selectable_label(view == v, v.label());
                        if r.clicked() && v != view {
                            let id = node.id.clone();
                            let req = self.patch.edit(|g| {
                                if let Some(n) = g.node_mut(&id) {
                                    n.kind = NodeKind::Meter { view: v };
                                }
                            });
                            self.send(req);
                        }
                    }
                });
                let level = self
                    .port_level(graph, &Endpoint::new(&node.id, "in"), false)
                    .unwrap_or_default();
                meter(ui, level.peak, level.rms, &format!("{title} level"), 14.0);
                ui.label(
                    RichText::new(if level.rms.is_finite() {
                        format!("{:.1} dB RMS · {:.1} dB peak", level.rms, level.peak)
                    } else {
                        "silent".into()
                    })
                    .monospace()
                    .size(11.0)
                    .color(theme::TEXT),
                );
                let height = self
                    .desktop
                    .heights
                    .get(&node.id)
                    .map_or(144.0, |h| (*h - (ui.cursor().top() - start)).max(88.0));
                let color = Category::Utilities.color();
                let data = self.meters.views.get(&node.id);
                use mico_ipc::MeterViewData as D;
                match view {
                    mico_graph::MeterView::Levels => {
                        let empty = Default::default();
                        let history = self.meter_history.get(&node.id).unwrap_or(&empty);
                        crate::widgets::level_history(ui, history, color, height);
                    }
                    mico_graph::MeterView::Scope => {
                        let wave = match data {
                            Some(D::Scope { wave }) => Some(wave.as_slice()),
                            _ => None,
                        };
                        crate::meter_views::scope(ui, wave, color, &title, height);
                    }
                    mico_graph::MeterView::Spectrum => {
                        let bands = match data {
                            Some(D::Spectrum { bands }) => Some(bands.as_slice()),
                            _ => None,
                        };
                        let peaks = self.spectrum_peaks.get(&node.id).map(Vec::as_slice);
                        crate::meter_views::spectrum(ui, bands, peaks, color, &title, height);
                    }
                    mico_graph::MeterView::Spectrogram => {
                        self.spectrograms
                            .entry(node.id.clone())
                            .or_default()
                            .draw(ui, &title, height);
                    }
                    mico_graph::MeterView::Stereo => {
                        let stereo = match data {
                            Some(D::Stereo {
                                points,
                                correlation,
                                rms_db,
                            }) => Some((points.as_slice(), *correlation, *rms_db)),
                            _ => None,
                        };
                        crate::meter_views::stereo(ui, stereo, color, &title, height);
                    }
                }
            }
            NodeKind::Note { text } => {
                let mut t = text.clone();
                let r = ui.add_sized(
                    [
                        ui.available_width(),
                        self.desktop
                            .heights
                            .get(&node.id)
                            .copied()
                            .unwrap_or_default(),
                    ],
                    egui::TextEdit::multiline(&mut t)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Write a note"),
                );
                if r.changed() {
                    self.live(
                        &node.id,
                        NodePatch {
                            text: Some(t),
                            ..NodePatch::default()
                        },
                        false,
                    );
                }
                if r.lost_focus() {
                    self.patch.end_gesture();
                }
            }
            NodeKind::MicoMic { .. } => {
                self.mic_panel(ui, node, self.meters.output);
                self.gain_bar(ui, node, "Level", 12.0);
                let limiting = self.meters.limiter_gr_db < -0.5;
                let apps = self.consumers();
                let popup_id = ui.scope_id().with(("mic-listeners", &node.id));
                ui.horizontal(|ui| {
                    let (dot, text) = match apps {
                        _ if self.virtual_mic_unavailable() => {
                            (theme::WARN, "Unavailable in Windows".to_string())
                        }
                        0 => (theme::DIM, "No app is listening".to_string()),
                        1 => (theme::LIVE, "On air · 1 app".to_string()),
                        n => (theme::LIVE, format!("On air · {n} apps")),
                    };
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, dot);
                    ui.label(RichText::new(text).size(11.0).color(theme::DIM));
                    let (rect, info) = ui.allocate_exact_size(Vec2::splat(19.0), Sense::click());
                    info.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Listening apps")
                    });
                    let tint = if info.hovered() || info.has_focus() {
                        theme::ACCENT
                    } else {
                        theme::TEXT
                    };
                    ui.painter()
                        .circle_stroke(rect.center(), 7.0, Stroke::new(1.2, tint));
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "i",
                        egui::FontId::monospace(12.0),
                        tint,
                    );
                    if info
                        .on_hover_text("Show apps listening to this Mico Mic")
                        .clicked()
                    {
                        ui.ctx().data_mut(|data| data.insert_temp(popup_id, true));
                    }
                });
                let mut open = ui
                    .ctx()
                    .data(|data| data.get_temp::<bool>(popup_id))
                    .unwrap_or(false);
                if open {
                    let status = self.status.as_ref();
                    let instance = status.map_or("Mico Mic", |s| &s.virtual_mic);
                    let names = status.map_or(&[][..], |s| s.mic_listeners.as_slice());
                    egui::Window::new(format!("Listening apps · {instance}"))
                        .id(popup_id)
                        .open(&mut open)
                        .default_width(300.0)
                        .default_height(120.0)
                        .vscroll(true)
                        .show(ui.ctx(), |ui| {
                            if apps == 0 {
                                ui.label("No apps are listening right now.");
                            } else if names.is_empty() {
                                ui.label("The system hasn’t provided app names.");
                            } else {
                                for name in names { ui.label(name); }
                            }
                            if apps > 0 && graph.nodes.iter().any(|source| {
                                matches!(source.kind, NodeKind::Application { .. })
                                    && graph.audible(&Endpoint::new(&source.id, "out"), &node.id)
                            }) {
                                ui.separator();
                                ui.label("Missing app audio? A browser or call app can filter out its own playback as echo. Try playing the source in a different browser or disabling echo cancellation while using headphones.");
                            }
                        });
                    ui.ctx().data_mut(|data| data.insert_temp(popup_id, open));
                }
                if limiting {
                    ui.label(
                        RichText::new(format!("Limiting {:.0} dB", self.meters.limiter_gr_db))
                            .size(11.0)
                            .color(theme::WARN),
                    );
                }
            }
            NodeKind::Output { .. } => {
                let current = self
                    .status
                    .as_ref()
                    .and_then(|s| s.monitor.as_ref().map(|d| d.name.clone()))
                    .unwrap_or_else(|| "default".into());
                if let Some(dev) =
                    self.device_combo(ui, "monitor-device", "sink", &current, "Headphones device")
                {
                    self.link.send(Request::SetMonitor { device: dev });
                }
                self.gain_bar(ui, node, "Level", 12.0);
                let m = self.meters.monitor;
                meter(
                    ui,
                    m.peak,
                    m.rms,
                    &format!("{} output", self.title(node)),
                    6.0,
                );
            }
        }
    }

    /// The gain of cable `id` (a structural setting: applied when the drag ends).
    fn cable_gain_bar(&mut self, ui: &mut Ui, id: &str, label: &str) {
        let Some(mut gain) = self
            .patch
            .graph()
            .and_then(|g| g.link(id))
            .map(|l| l.gain_db)
        else {
            return;
        };
        let r = ui
            .push_id(("cable-gain", id), |ui| {
                ValueBar::db(label, &mut gain, -60.0, 24.0)
                    .color(Category::Utilities.color())
                    .show(ui)
            })
            .inner;
        if r.drag_started() || (r.changed() && !r.dragged()) {
            self.patch.cable_drag_base = self.patch.graph().cloned();
        }
        if r.changed() {
            self.patch.preview(|g| {
                if let Some(l) = g.link_mut(id) {
                    l.gain_db = gain;
                }
            });
        }
        if (r.drag_stopped() || (r.changed() && !r.dragged()))
            && let Some(before) = self.patch.cable_drag_base.take()
        {
            let req = self.patch.commit(before);
            self.send(req);
        }
    }

    fn vocoder_body(&mut self, ui: &mut Ui, graph: &Graph, node: &Node, settings: VocoderSettings) {
        let mut s = settings;
        let mut bands = s.bands as f32;
        let mut low = s.low_hz as f32;
        let mut high = s.high_hz as f32;
        let color = Category::Effects.color();
        let rs = [
            ValueBar::new(
                "Bands",
                &mut bands,
                VocoderSettings::MIN_BANDS as f32,
                VocoderSettings::MAX_BANDS as f32,
            )
            .integer()
            .color(color)
            .show(ui),
            ValueBar::new("Low", &mut low, VocoderSettings::MIN_HZ as f32, 2000.0)
                .integer()
                .unit("Hz")
                .color(color)
                .show(ui),
            ValueBar::new("High", &mut high, 1000.0, VocoderSettings::MAX_HZ as f32)
                .integer()
                .unit("Hz")
                .color(color)
                .show(ui),
        ];
        s.bands = bands.round() as u8;
        s.low_hz = low.round() as u16;
        s.high_hz = high.round() as u16;
        let started = rs
            .iter()
            .any(|r| r.drag_started() || (r.changed() && !r.dragged()));
        let ended = rs
            .iter()
            .any(|r| r.drag_stopped() || (r.changed() && !r.dragged()));
        if started {
            self.patch.cable_drag_base = self.patch.graph().cloned();
        }
        if s != settings && s.valid() {
            let id = node.id.clone();
            self.patch.preview(|g| {
                if let Some(n) = g.node_mut(&id) {
                    n.kind = NodeKind::Vocoder { settings: s };
                }
            });
        }
        if ended && let Some(before) = self.patch.cable_drag_base.take() {
            let req = self.patch.commit(before);
            self.send(req);
        }
        self.port_meter(ui, graph, node, "out", true, "output");
    }
}
