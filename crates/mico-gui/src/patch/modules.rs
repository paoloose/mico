//! Modules: a node of the patch drawn on the canvas with its controls inside, like a
//! Bespoke module. The title bar carries the on/off light, the name (double-click to rename),
//! the collapse arrow and a menu; dragging it moves the module (and the rest of the
//! selection).

use crate::theme::Hint as _;
mod output;

use egui::{Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, vec2};
use mico_graph::{Endpoint, Graph, Node, NodeKind, VocoderSettings};
use mico_ipc::{MeterPair, NodePatch, Request};

use super::{MoveGesture, TITLE_H, WIDTH_RANGE, resizable, width_of};
use crate::app::MicoApp;
use crate::icons::Icon;
use crate::theme::{self, Category};
use crate::widgets::{ValueBar, enable_light, meter};

// Identify the physical and virtual microphones by role even after a rename.
// Keep the header height fixed so ports and saved module positions stay aligned.
fn mic_role(kind: &NodeKind) -> Option<&'static str> {
    match kind {
        NodeKind::Microphone { .. } => {
            Some("Your voice starts here. Choose your physical microphone.")
        }
        NodeKind::MicoMic { .. } => {
            Some("Choose Mico Mic as the microphone in your call or recording app.")
        }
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
        // "Headphones" was the factory label even on machines with speakers.
        if matches!(node.kind, NodeKind::Output { device: None, .. })
            && matches!(node.label.as_deref(), None | Some("Headphones"))
        {
            return self.playback_title().into();
        }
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
            NodeKind::Microphone { .. } => Some(m.ports.get(end).copied().unwrap_or(m.mic)),
            NodeKind::Soundboard { .. }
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
        let tint = theme::node_color(&node.kind);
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
        p.circle_filled(c, radius, theme::mix(theme::CARD, tint, 0.15 + 0.35 * lit));
        let ring = if self.capturing(&node.id) {
            Stroke::new(2., theme::LIVE)
        } else if selected {
            Stroke::new(1.5, theme::focus(tint))
        } else if r.hovered() {
            Stroke::new(1.0, theme::TEXT)
        } else {
            Stroke::new(1.0, tint)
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
        r.hint(format!("{name}: adds every cable into it"))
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
        let tint = theme::node_color(&node.kind);
        let selected = self.patch.selected.contains(&node.id);
        let collapsed = self.patch.collapsed.contains(&node.id);
        let endpoint = mic_role(&node.kind).is_some();
        let outline = if self.capturing(&node.id) {
            theme::LIVE
        } else if selected {
            theme::focus(tint)
        } else if endpoint {
            theme::mix(theme::LINE, tint, 0.85)
        } else {
            theme::mix(theme::LINE, tint, 0.45)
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
                    .corner_radius(theme::RADIUS)
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        let title = self.title_bar(ui, graph, node, tint, collapsed);
                        self.node_health(ui, node);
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
                                    // Allow repairing a missing plugin while it stays bypassed.
                                    let missing = self.fx.effects.iter().any(|e| {
                                        e.id == node.id
                                            && matches!(e.status, mico_ipc::EffectStatus::Missing)
                                    });
                                    if !node.enabled && !missing {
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
        let primary = egui::PointerButton::Primary;
        if self.patch.pan.is_some() {
            return;
        }
        if title.drag_started_by(primary) {
            self.patch.move_gesture = None;
        }
        if title.drag_started_by(primary) && !selected && !shift {
            self.patch.selected = [id.clone()].into();
            self.patch.cable = None;
        }
        if title.drag_started_by(primary) && alt {
            // Alt+drag: leave the originals and carry copies
            let positions = self.patch.positions.clone();
            self.duplicate_selection(&positions, Vec2::ZERO);
            self.patch.dragging_copies = !self.patch.selected.contains(&id);
        }
        if title.dragged_by(primary) {
            if !self.patch.dragging_copies && self.patch.selected.len() <= 1 {
                self.patch.moving = Some(id.clone());
            }
            let positions = self.patch.positions.clone();
            let grabbed = if self.patch.dragging_copies {
                self.patch.selected.iter().next().cloned()
            } else {
                Some(id.clone())
            };
            if let Some(grabbed) = grabbed {
                self.move_modules(&grabbed, title.drag_delta(), &positions, MoveGesture::Drag);
            }
        }
        if title.drag_stopped_by(primary) {
            self.save_desktop();
            self.patch.dragging_copies = false;
            if self.patch.moving.take().as_deref() == Some(&id) {
                self.drop_on_cable(graph, &id);
            }
            self.patch.move_gesture = None;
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
        tint: egui::Color32,
        collapsed: bool,
    ) -> egui::Response {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, TITLE_H), Sense::hover());
        let title = ui.interact(rect, ui.scope_id().with("title"), Sense::click_and_drag());
        let role = mic_role(&node.kind);
        let radius = theme::RADIUS;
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
                theme::mix(theme::CARD, tint, 0.32)
            } else {
                theme::mix(theme::CARD, tint, 0.35)
            },
        );
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink2(vec2(6.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let label = format!("{name} on");
        let on = node.enabled;
        if enable_light(&mut row, on, tint, &label).clicked() {
            self.live(
                &node.id,
                NodePatch {
                    enabled: Some(!on),
                    ..NodePatch::default()
                },
                true,
            );
        }
        if let Some(tip) = role {
            self.mic_icon(&mut row, node, graph, tip);
        } else if let NodeKind::Application { application, .. } = &node.kind {
            self.app_icons.show(&mut row, application);
        } else if let NodeKind::Output { device, .. } = &node.kind {
            let icon = self.output_icon(device.as_deref());
            row.add(icon.image(&row, tint, 18.));
        }
        let renaming = self
            .patch
            .renaming
            .as_ref()
            .filter(|(id, _)| *id == node.id)
            .map(|(_, t)| t.clone());
        // Reserve both action targets before laying out editable or unbounded text.
        let mut label_ui = row.new_child(UiBuilder::new().max_rect({
            let mut area = row.available_rect_before_wrap();
            area.max.x = (area.max.x - 32. - 2. * row.spacing().item_spacing.x).max(area.min.x);
            area
        }));
        match renaming {
            Some(mut text) => {
                let r = label_ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(f32::INFINITY)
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
                label_ui
                    .add(
                        egui::Label::new(RichText::new(&name).size(13.0).strong().color(if on {
                            theme::TEXT
                        } else {
                            theme::DIM
                        }))
                        .truncate()
                        .selectable(false),
                    )
                    .hint(&name);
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
            && ui.button("Open Sound Library").clicked()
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
                for l in graph
                    .links
                    .iter()
                    .filter(|l| l.to.port != "notes" && l.from.port != "tap")
                {
                    let name = |e: &Endpoint| {
                        graph
                            .node(&e.node)
                            .map_or(e.node.clone(), |n| self.title(n))
                    };
                    let label = format!("{} to {}", name(&l.from), name(&l.to));
                    if ui.button(label).clicked() {
                        self.pin_layout();
                        self.save_desktop();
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
        if let Some(port) = node.kind.cable_outputs().iter().find(|p| p.channels > 0) {
            ui.menu_button("Connect to…", |ui| {
                let mut count = 0;
                for other in &graph.nodes {
                    for input in other.kind.inputs().iter().filter(|p| p.channels > 0) {
                        let from = mico_graph::Endpoint::new(&id, port.name);
                        let to = mico_graph::Endpoint::new(&other.id, input.name);
                        if graph.links.iter().any(|l| l.from == from && l.to == to) {
                            continue;
                        }
                        let mut next = graph.clone();
                        next.connect(&from, &to);
                        if !mico_graph::validate(&next).is_empty() {
                            continue;
                        }
                        count += 1;
                        if ui
                            .button(format!("{} · {}", self.title(other), input.name))
                            .clicked()
                        {
                            self.pin_layout();
                            let req = self.patch.edit(|g| *g = next);
                            self.send(req);
                            ui.close();
                            return;
                        }
                    }
                }
                if count == 0 {
                    ui.label("No available inputs");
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
        ui.separator();
        if !matches!(
            node.kind,
            NodeKind::Note { .. } | NodeKind::Mix | NodeKind::Keyboard | NodeKind::Add
        ) && ui.button("Reset to defaults").clicked()
        {
            self.reset_controls(node);
            ui.close();
        }
        if node.kind.recordable()
            && !self.capturing(&id)
            && ui
                .add_enabled(
                    self.recorder.take.is_none(),
                    egui::Button::new(RichText::new("Record output").color(theme::TEXT)),
                )
                .on_disabled_hover_text("Finish your current take first")
                .clicked()
        {
            self.start_take(&id);
            ui.close();
        }
        let last_board =
            matches!(node.kind, NodeKind::Soundboard { .. }) && graph.soundboards().count() == 1;
        if !matches!(
            node.kind,
            NodeKind::MicoMic { .. } | NodeKind::Microphone { .. }
        ) && ui
            .add_enabled(
                !last_board,
                egui::Button::new(RichText::new("Delete").color(theme::LIVE)),
            )
            .on_disabled_hover_text("Keep one Soundboard for Sound Library playback")
            .clicked()
        {
            let r = self.patch.edit(|g| {
                g.remove_node(&id);
            });
            self.send(r);
            self.patch.selected.remove(&id);
            ui.close();
        }
    }

    fn reset_controls(&mut self, node: &Node) {
        if node.kind.is_board() {
            self.desktop.collections.remove(&node.id);
            self.desktop.player_sounds.remove(&node.id);
            if matches!(node.kind, NodeKind::Player { .. }) {
                for playback in self.now_playing.ids(&node.id) {
                    self.link.send(Request::Transport {
                        playback,
                        action: mico_ipc::Transport::Stop,
                    });
                }
            }
            self.save_desktop();
        }

        if node.source_gain_db != 0. {
            self.live(
                &node.id,
                NodePatch {
                    gain_db: Some(0.),
                    ..Default::default()
                },
                true,
            );
        }
        let mut kind = node.kind.clone();
        match &mut kind {
            NodeKind::Plugin { .. } => {
                // Retained plugins ignore structural parameter changes. Use
                // their live controls, leaving automation assignments intact.
                if let Some(e) = self.fx.effects.iter_mut().find(|e| e.id == node.id) {
                    for (p, v) in e.params.iter().zip(&mut e.values) {
                        if *v != p.default {
                            *v = p.default;
                            self.link.send(Request::SetEffectParam {
                                effect: node.id.clone(),
                                key: p.key.clone(),
                                value: p.default,
                            });
                        }
                    }
                }
                return;
            }
            NodeKind::Application { exclusive, .. } => *exclusive = false,
            NodeKind::Pan { pan } => *pan = 0.,
            NodeKind::Meter { .. } => kind = NodeKind::meter(),
            NodeKind::Player { .. } => kind = NodeKind::player(),
            NodeKind::Vocoder { settings } => *settings = Default::default(),
            NodeKind::Lfo {
                rate_hz,
                shape,
                phase,
                skew,
                ..
            } => {
                *rate_hz = 1.;
                *shape = Default::default();
                *phase = 0.;
                *skew = 0.5;
            }
            NodeKind::Follower {
                attack_ms,
                release_ms,
                ..
            } => {
                *attack_ms = 10.;
                *release_ms = 200.;
            }
            _ => {
                kind.set_gain_db(0.);
            }
        }
        let req = self.patch.edit(|g| {
            if let Some(n) = g.node_mut(&node.id) {
                n.kind = kind;
            }
        });
        self.send(req);
    }

    /// A node's own level as a value bar.
    pub(crate) fn gain_bar(&mut self, ui: &mut Ui, node: &Node, label: &str) {
        self.gain_bar_tinted(ui, node, label, theme::node_color(&node.kind));
    }

    pub(crate) fn gain_bar_tinted(
        &mut self,
        ui: &mut Ui,
        node: &Node,
        label: &str,
        color: egui::Color32,
    ) {
        let Some(mut db) = node.gain_db() else {
            return;
        };
        let r = ValueBar::new(label, &mut db, -48.0, 24.0)
            .unit("dB")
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

    pub(crate) fn mic_icon(&mut self, ui: &mut Ui, node: &Node, graph: &Graph, tip: &str) {
        let (bounds, r) = ui.allocate_exact_size(Vec2::splat(22.), Sense::hover());
        r.hint(tip);
        if matches!(node.kind, NodeKind::MicoMic { .. }) {
            let logo = self.logo(ui.ctx());
            egui::Image::from_texture(logo).paint_at(ui, bounds);
            return;
        }
        let level = self
            .port_level(graph, &Endpoint::new(&node.id, "out"), true)
            .unwrap_or_default();
        let fill = if node.enabled {
            crate::widgets::db_to_bar(level.rms)
        } else {
            0.
        };
        let color = if node.enabled {
            Category::Inputs.color()
        } else {
            theme::DIM
        };
        let center = bounds.center() - vec2(0., 1.);
        let capsule = Rect::from_center_size(center - vec2(0., 2.), vec2(9., 14.));
        let p = ui.painter();
        p.rect_filled(capsule, 4.5, theme::BG);
        if fill > 0. {
            let mut clip = capsule;
            clip.set_top(capsule.bottom() - fill * capsule.height());
            p.with_clip_rect(clip)
                .rect_filled(capsule, 4.5, crate::app::zone_color(level.rms));
        }
        let stroke = Stroke::new(1.45, color);
        p.rect_stroke(capsule, 4.5, stroke, egui::StrokeKind::Middle);
        let arc = (0..=16)
            .map(|i| {
                let a = i as f32 * std::f32::consts::PI / 16.;
                center + vec2(a.cos(), a.sin()) * 7.5
            })
            .collect();
        p.add(egui::Shape::line(arc, stroke));
        p.line_segment([center + vec2(0., 7.), center + vec2(0., 10.)], stroke);
        p.line_segment([center + vec2(-4., 10.), center + vec2(4., 10.)], stroke);
    }

    pub(crate) fn node_health(&self, ui: &mut Ui, node: &Node) {
        if !node.enabled {
            return;
        }
        let Some((error, short, details)) = self.issue(node) else {
            return;
        };
        let color = if error { theme::LIVE } else { theme::WARN };
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(7, 3))
            .fill(theme::mix(theme::CARD, color, 0.09))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(short).size(11.).color(color));
            })
            .response
            .hint(details);
    }

    fn issue(&self, node: &Node) -> Option<(bool, &'static str, String)> {
        use mico_ipc::EffectStatus;
        let live = self.patch.live.as_ref()?;
        match &node.kind {
            NodeKind::Microphone { .. } => {
                let s = self.status.as_ref()?;
                if s.mic.is_none() && s.mic_selection != "none" {
                    return Some((
                        false,
                        "Microphone unavailable",
                        format!(
                            "Cannot open {}. Check the connection and microphone permissions, or choose another input.",
                            self.device_name("source", &s.mic_selection)
                        ),
                    ));
                }
            }
            NodeKind::Application { application, .. }
                if !live.applications.iter().any(|a| {
                    a.id == application.id
                        && (application.title.is_none() || application.title == a.title)
                }) =>
            {
                return Some((
                    false,
                    "App audio unavailable",
                    format!(
                        "No active stream from {}. Start playback in the app or choose another source.",
                        application.display_name()
                    ),
                ));
            }
            NodeKind::MicoMic { .. } if self.virtual_mic_unavailable() => return Some((
                true,
                "Mico Mic unavailable",
                "Your call cannot receive audio. Open Session details to check the virtual device."
                    .into(),
            )),
            NodeKind::Output { device, .. } => {
                let s = self.status.as_ref()?;
                let selection = device.as_ref().unwrap_or(&s.monitor_selection);
                if selection != "none"
                    && (if device.is_none() {
                        s.monitor.is_none()
                    } else {
                        !self.devices.is_empty()
                            && !self.devices.iter().any(|d| {
                                d.class == "sink"
                                    && (selection == "default" || d.name == *selection)
                            })
                    })
                {
                    return Some((
                        false,
                        "Output unavailable",
                        format!(
                            "Reconnect {} or choose another playback device.",
                            self.device_name("sink", selection)
                        ),
                    ));
                }
            }
            NodeKind::Plugin { .. } => {
                if let Some(e) = self.fx.effects.iter().find(|e| e.id == node.id) {
                    match &e.status {
                        EffectStatus::Missing => {
                            return Some((
                                true,
                                "Plugin missing",
                                format!(
                                    "Could not find {}. Check plugin folders in Settings and rescan.",
                                    e.plugin
                                ),
                            ));
                        }
                        EffectStatus::Failed { reason } => {
                            return Some((true, "Plugin failed", reason.clone()));
                        }
                        EffectStatus::Restarting => {
                            return Some((
                                false,
                                "Plugin restarting",
                                "Processing is temporarily unavailable.".into(),
                            ));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        live.problems
            .iter()
            .find(|p| p.node.as_ref() == Some(&node.id))
            .map(|p| {
                (
                    p.severity == mico_graph::Severity::Error,
                    "Check module",
                    p.message.clone(),
                )
            })
    }

    pub(crate) fn module_body(&mut self, ui: &mut Ui, graph: &Graph, node: &Node) {
        match &node.kind {
            NodeKind::Add => {}
            NodeKind::Player { .. } => self.player_body(ui, graph, node),
            NodeKind::Keyboard => self.keyboard_body(ui, node),
            NodeKind::Lfo { .. } | NodeKind::Follower { .. } => {
                self.modulator_body(ui, graph, node)
            }
            NodeKind::Microphone { .. } => {
                let current = self
                    .status
                    .as_ref()
                    .map(|s| s.mic_selection.clone())
                    .unwrap_or_else(|| "default".into());
                if let Some(dev) =
                    self.device_combo(ui, "mic-device", "source", &current, "Microphone device")
                {
                    self.link.send(Request::SetMic { device: dev });
                }
                self.gain_bar(ui, node, "Level");
                self.port_meter(ui, graph, node, "out", true, "level");
            }
            NodeKind::Soundboard { .. } => self.soundboard_body(ui, graph, node),
            NodeKind::Application {
                application,
                exclusive,
            } => {
                self.gain_bar(ui, node, "Level");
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
                    let r = ui.checkbox(&mut only, "Only to Mico").hint(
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
                self.gain_bar(ui, node, "Level");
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
                    ui.add(egui::Label::new(RichText::new(&source).size(11.)).truncate());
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
                self.gain_bar(ui, node, "Gain");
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
                let tapped: Vec<_> = graph
                    .links_to(&node.id)
                    .filter_map(|l| graph.node(&l.from.node))
                    .collect();
                let selected = match &tapped[..] {
                    [] => "Choose signal".into(),
                    [source] => self.title(source),
                    sources => format!("{} signals", sources.len()),
                };
                let picker = egui::ComboBox::from_id_salt(("signal", &node.id))
                    .selected_text(selected)
                    .width(ui.available_width())
                    .truncate()
                    .show_ui(ui, |ui| {
                        for source in &graph.nodes {
                            for port in source
                                .kind
                                .cable_outputs()
                                .iter()
                                .filter(|p| p.channels > 0)
                            {
                                let from = Endpoint::new(&source.id, port.name);
                                let on = graph.links_to(&node.id).any(|l| l.from == from);
                                let r = ui.selectable_label(on, self.title(source));
                                if r.hovered() {
                                    self.patch.hint = Some(source.id.clone());
                                }
                                if r.clicked() {
                                    self.pin_layout();
                                    self.save_desktop();
                                    let req = self.patch.edit(|g| {
                                        if on {
                                            g.links
                                                .retain(|l| l.to.node != node.id || l.from != from);
                                        } else {
                                            g.connect(&from, &Endpoint::new(&node.id, "in"));
                                        }
                                    });
                                    self.send(req);
                                }
                            }
                        }
                    });
                ui.ctx()
                    .accesskit_node_builder(picker.response.id, |n| n.set_label("Meter sources"));
                let views = mico_graph::MeterView::ALL;
                if let Some(idx) = crate::widgets::mode_picker(
                    ui,
                    "View",
                    views.iter().position(|v| *v == view).unwrap_or_default(),
                    &views.map(|v| v.label()),
                    theme::node_color(&node.kind),
                ) {
                    let req = self.patch.edit(|g| {
                        if let Some(n) = g.node_mut(&node.id) {
                            n.kind = NodeKind::Meter { view: views[idx] };
                        }
                    });
                    self.send(req);
                }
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
                self.gain_bar(ui, node, "Level");
                meter(
                    ui,
                    self.meters.output.peak,
                    self.meters.output.rms,
                    "Mico Mic output",
                    6.0,
                );
                let limiting = self.meters.limiter_gr_db < -0.5;
                let apps = self.consumers();
                let popup_id = ui.scope_id().with(("mic-listeners", &node.id));
                ui.horizontal(|ui| {
                    let (dot, text) = match apps {
                        _ if self.virtual_mic_unavailable() => {
                            (theme::WARN, "Unavailable in Windows".to_string())
                        }
                        0 => (theme::DIM, "No app is listening".to_string()),
                        1 => (theme::LIVE, "In use · 1 app".to_string()),
                        n => (theme::LIVE, format!("In use · {n} apps")),
                    };
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, dot);
                    ui.label(RichText::new(text).size(11.0).color(theme::DIM));
                    let (rect, info) = ui.allocate_exact_size(Vec2::splat(19.0), Sense::click());
                    info.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Listening apps")
                    });
                    let tint = if info.hovered() || info.has_focus() { theme::TEXT } else { theme::DIM.gamma_multiply(0.75) };
                    Icon::Info.image(ui,tint,15.).paint_at(ui,Rect::from_center_size(rect.center(),Vec2::splat(15.)));
                    let info=info.hint("Apps using Mico Mic");
                    egui::Popup::from_toggle_button_response(&info).id(popup_id)
                        .gap(5.).width(264.).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .frame(egui::Frame::popup(ui.style()).inner_margin(12).corner_radius(6))
                        .show(|ui| {
                            ui.set_width(240.);
                            ui.strong("Apps using Mico Mic");
                            ui.separator();
                            let names=self.status.as_ref().map_or(&[][..],|s|s.mic_listeners.as_slice());
                            if apps == 0 {ui.label("No apps are listening right now.");}
                            else if names.is_empty(){ui.label("The system hasn't provided app names.");}
                            else {
                                egui::ScrollArea::vertical().max_height(180.).show(ui,|ui|{
                                    for name in names {
                                        let known=self.patch.live.as_ref().and_then(|live|live.applications.iter().find(|a|a.name.eq_ignore_ascii_case(name)));
                                        let fallback=mico_graph::Application{id:format!("app:{name}"),name:name.clone(),title:None};
                                        ui.horizontal(|ui|{
                                            self.app_icons.show(ui,known.unwrap_or(&fallback));
                                            ui.label(name);
                                        });
                                    }
                                });
                            }
                            if apps > 0 && graph.nodes.iter().any(|source| {
                                matches!(source.kind, NodeKind::Application { .. })
                                    && graph.audible(&Endpoint::new(&source.id, "out"), &node.id)
                            }) {
                                ui.separator();
                                ui.label("Call apps can filter their own playback as echo. Try playing the source in another browser.");
                            }
                        });
                });
                if limiting {
                    ui.label(
                        RichText::new(format!("Limiting {:.0} dB", self.meters.limiter_gr_db))
                            .size(11.0)
                            .color(theme::WARN),
                    );
                }
            }
            NodeKind::Output { device, .. } => self.output_body(ui, node, device.as_deref()),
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
