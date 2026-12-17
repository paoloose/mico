//! The Patch canvas: pan (middle mouse, Space + drag or scroll), zoom (Ctrl + scroll or
//! pinch, around the pointer), lasso and Shift-click selection, modules moved by their title
//! bar (dropping an unconnected one on a cable inserts it), cables dragged from port to port
//! (or onto empty space, which opens the add menu), and the keyboard: arrows move the
//! selection, Delete, Ctrl+D, Ctrl+Z / Ctrl+Shift+Z, Home to see everything, and typing to
//! add a module.

use crate::theme::Hint as _;
mod routing;

use routing::{Port, bezier};
use std::collections::{HashMap, HashSet};

use egui::emath::TSTransform;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use mico_graph::{Endpoint, Graph, NodeKind};

use super::{MoveGesture, PORT_STEP, Spawn, Wire, layout, width_of};
use crate::app::MicoApp;
use crate::desktop::NodePos;
use crate::theme;

// Keep plugin state local. The OS clipboard holds only a marker, so pasting
// normal text never resurrects a selection or imports arbitrary plugin data.
const NODE_MARKER: &str = "Mico patch selection";
pub(super) struct Selection {
    graph: Graph,
    layout: HashMap<String, ModuleState>,
    offset: Vec2,
}

struct ModuleState {
    at: Pos2,
    width: Option<f32>,
    height: Option<f32>,
    collapsed: bool,
    collection: Option<String>,
    sound: Option<String>,
}

const PORT_R: f32 = 5.0;

fn bezier_point(p: &[Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    pos2(
        p.iter().zip(w).map(|(p, w)| p.x * w).sum(),
        p.iter().zip(w).map(|(p, w)| p.y * w).sum(),
    )
}

/// How close (screen points) a click must be to a cable to pick it.
const CABLE_PICK: f32 = 12.0;

fn distance_to_bezier(p: &[Pos2; 4], q: Pos2) -> f32 {
    // Project onto segments, not just sample points: long cables otherwise
    // have gaps wider than the snap radius.
    let mut a = p[0];
    let mut distance = f32::INFINITY;
    for i in 1..=32 {
        let b = bezier_point(p, i as f32 / 32.);
        let delta = b - a;
        let t = ((q - a).dot(delta) / delta.length_sq().max(1e-8)).clamp(0., 1.);
        distance = distance.min(q.distance(a + delta * t));
        a = b;
    }
    distance
}

/// A readable name for a port, for screen readers and tests.
pub(crate) fn port_name(title: &str, port: &str, output: bool) -> String {
    let side = if output { "output" } else { "input" };
    match port {
        "in" | "out" => format!("{title} {side}"),
        other => format!("{title} {other} {side}"),
    }
}

/// Scene transforms enlarge the finished glyph meshes. Lay out visible text at its
/// final pixel size, then undo only the geometry scale before the scene transform.
/// Widget bounds, hit testing and the rest of the window stay in logical points.
fn rasterize_patch_text(ui: &Ui, zoom: f32) {
    if (zoom - 1.0).abs() < 0.001 {
        return;
    }
    let layer = ui.layer_id();
    let mut labels = ui.ctx().graphics(|layers| {
        let Some(list) = layers.get(layer) else {
            return Vec::new();
        };
        list.all_entries()
            .enumerate()
            .filter_map(|(i, shape)| {
                if let egui::Shape::Text(text) = &shape.shape
                    && shape.clip_rect.intersects(text.visual_bounding_rect())
                {
                    Some((egui::layers::ShapeIdx(i), text.clone()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    });
    ui.ctx().fonts_mut(|fonts| {
        for (_, label) in &mut labels {
            let mut job = (*label.galley.job).clone();
            for section in &mut job.sections {
                section.leading_space *= zoom;
                section.wrap_indent *= zoom;
                let format = &mut section.format;
                format.font_id.size *= zoom;
                format.extra_letter_spacing *= zoom;
                if let Some(h) = &mut format.line_height {
                    *h *= zoom;
                }
            }
            job.first_row_min_height *= zoom;
            job.wrap.max_width *= zoom;
            job.round_output_to_gui = false;
            let original = label.pos;
            label.galley = fonts.layout_job(job);
            label.transform(TSTransform::from_scaling(zoom.recip()));
            label.pos = original;
        }
    });
    ui.ctx().graphics_mut(|layers| {
        let list = layers.entry(layer);
        for (index, text) in labels {
            list.mutate_shape(index, |shape| shape.shape = egui::Shape::Text(text));
        }
    });
}

/// Keep the silhouettes legible while removing the category tints and meter
/// colors from incompatible modules. Adjust only this node's paint commands.
fn dim_shapes(ui: &Ui, start: egui::layers::ShapeIdx) {
    ui.ctx().graphics_mut(|layers| {
        let list = layers.entry(ui.layer_id());
        for i in start.0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                egui::epaint::shape_transform::adjust_colors(&mut s.shape, |c| {
                    let [r, g, b, a] = c.to_array().map(u16::from);
                    let luminance = (54 * r + 183 * g + 19 * b) / 256;
                    let gray = ((luminance * 4 + (28 * a / 255) * 6) / 10) as u8;
                    *c = Color32::from_rgba_premultiplied(gray, gray, gray, c.a());
                });
            });
        }
    });
}

impl MicoApp {
    /// The Patch tab.
    pub(crate) fn patch_view(&mut self, ui: &mut Ui) {
        let Some(graph) = self.patch.graph().cloned() else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new("Loading the patch…").color(theme::DIM));
            });
            return;
        };
        let positions = layout(&graph, &self.desktop.routing, &self.patch.rects);
        self.patch.positions = positions.clone();
        // hints last one frame: whatever hovers a picker this frame sets them again
        self.patch.hint = self.recorder.hover.take();
        self.patch.hint_param_shown = self.patch.hint_param.take();

        let focus = self.mix.focus.take();
        let measure =
            self.patch.rects.is_empty() && !graph.nodes.is_empty() && self.patch.view == Rect::ZERO;
        let mut view = self.patch.view;
        let space = ui.input(|i| i.key_down(egui::Key::Space)) && !ui.ctx().text_edit_focused();
        if !self.patch.meter_warning_dismissed
            && graph.nodes.iter().any(|n| {
                matches!(n.kind, NodeKind::Meter { .. }) && graph.links_to(&n.id).nth(1).is_some()
            })
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(theme::WARN, "The Meter adds its inputs together.");
                if crate::icons::Icon::Close
                    .button(ui, "Dismiss Meter warning")
                    .clicked()
                {
                    self.patch.meter_warning_dismissed = true;
                }
            });
        }
        let canvas_rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(canvas_rect, 0.0, theme::CANVAS);
        let middle = egui::PointerButton::Middle;
        let (pressed, down, pos) = ui.input(|i| {
            (
                i.pointer.button_pressed(middle),
                i.pointer.button_down(middle),
                i.pointer.interact_pos(),
            )
        });
        if pressed && let Some(at) = pos.filter(|p| canvas_rect.contains(*p)) {
            self.patch.pan = Some((at, view));
            self.patch.moving = None;
            self.patch.lasso = None;
            self.patch.wire = None;
            self.patch.wire_dragging = false;
            self.patch.dragging_copies = false;
        }
        let panning = self.patch.pan.is_some();
        if let Some((anchor, initial)) = self.patch.pan {
            if down {
                ui.ctx().set_dragged_id(ui.scope_id().with("middle-pan"));
            }
            if let Some(p) = pos {
                view = initial.translate((anchor - p) / self.patch.to_screen.scaling.max(0.25));
            }
        }
        let scene = egui::Scene::new()
            .zoom_range(0.25..=2.0)
            .drag_pan_buttons(egui::containers::DragPanButtons::empty())
            .sense(Sense::click_and_drag());
        let mut to_screen = TSTransform::IDENTITY;
        let mut ports: Vec<Port> = Vec::new();

        let placing = self.patch.placing.is_some();
        let mut placement_pointer = None;
        if !panning && let Some(pending) = &mut self.patch.placing {
            let primary = egui::PointerButton::Primary;
            let (pressed, released, dt) = ui.input(|i| {
                (
                    i.pointer.button_pressed(primary),
                    i.pointer.button_released(primary),
                    i.stable_dt.min(0.05),
                )
            });
            if pressed {
                pending.dragging = pos.is_some_and(|at| canvas_rect.contains(at));
            }
            let window = ui.ctx().content_rect().shrink(1.);
            placement_pointer = pos.filter(|at| {
                pending.dragging || canvas_rect.expand(16.).contains(*at) || !window.contains(*at)
            });
            if !released
                && let Some(at) = placement_pointer
                && view != Rect::ZERO
            {
                let edge = 32_f32
                    .min(canvas_rect.width() * 0.25)
                    .min(canvas_rect.height() * 0.25);
                if edge > 0. {
                    let inner = canvas_rect.shrink(edge);
                    let pan =
                        ((at - inner.clamp(at)) / edge).clamp(Vec2::splat(-1.), Vec2::splat(1.));
                    if pan != Vec2::ZERO {
                        view = view.translate(pan * (520. * dt / self.patch.to_screen.scaling));
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        let mut proposed = None;
        let response = scene.show(ui, &mut view, |ui| {
            to_screen = ui
                .ctx()
                .layer_transform_to_global(ui.layer_id())
                .unwrap_or_default();
            if panning || placing {
                ui.disable();
                ui.set_opacity(1.);
            }
            self.paint_grid(ui);
            ports = self.cables_and_ports_layout(&graph, &positions);
            let cursor = ui
                .input(|i| i.pointer.interact_pos())
                .filter(|p| canvas_rect.contains(*p))
                .map(|p| to_screen.inverse() * p);
            let hover = cursor.filter(|c| {
                !self
                    .patch
                    .rects
                    .iter()
                    .any(|(id, r)| r.contains(*c) && graph.node(id).is_some())
            });
            let tools = !panning
                && !placing
                && self.patch.spawn.is_none()
                && self.patch.wire.is_none()
                && self.patch.moving.is_none()
                && self.patch.lasso.is_none();
            self.patch.hover_cable = hover.filter(|_| tools).and_then(|c| {
                self.patch
                    .cable_tools
                    .as_ref()
                    .filter(|(id, _, r)| r.contains(c) && graph.link(id).is_some())
                    .map(|(id, _, _)| id.clone())
                    .or_else(|| self.cable_near(&graph, &ports, c, to_screen.scaling))
            });
            if let Some(l) = self
                .patch
                .hover_cable
                .as_deref()
                .and_then(|id| graph.link(id))
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                // Near a shared socket several curves can coincide for a while.
                // Remember the last distinct branch traversed before reaching it.
                if let Some((a, b)) = Port::pair(&ports, l) {
                    for p in [a, b] {
                        if hover.is_some_and(|c| c.distance(p.center) * to_screen.scaling > 22.) {
                            self.patch
                                .recent_branches
                                .insert(p.end.clone(), l.id.clone());
                        }
                    }
                }
            }

            // Use a local graph during placement so no audio or history changes
            // until the user commits the exact connections being previewed.
            let mut ghost = None;
            let mut shown = &graph;
            let mut shown_positions = positions.clone();
            if let Some(pending) = &mut self.patch.placing {
                if let Some(pointer) = placement_pointer {
                    pending.at = to_screen.inverse() * canvas_rect.clamp(pointer);
                }
                let at = pending.at;
                let w = width_of(&self.desktop.widths, &pending.node);
                let top = if super::is_element(&pending.node.kind) {
                    super::ELEMENT * 0.5
                } else {
                    super::PORT_TOP
                };
                let origin = at - vec2(w * 0.5, top);
                let height = self
                    .patch
                    .rects
                    .get(&pending.node.id)
                    .map_or(top * 2., Rect::height);
                let area = InsertArea::new(
                    Rect::from_min_size(origin, vec2(w, height)),
                    at,
                    to_screen.scaling,
                );
                let cable = hover.and_then(|_| insertion_link(&graph, &ports, area));
                if let Some(candidate) = pending.preview(&graph, cable) {
                    let id = &pending.node.id;
                    let linked = candidate
                        .links
                        .iter()
                        .any(|l| l.from.node == *id || l.to.node == *id);
                    shown_positions.insert(id.clone(), origin);
                    ghost = Some((id.clone(), linked));
                    proposed = Some((candidate, origin));
                    shown = &proposed.as_ref().unwrap().0;
                    ports = self.cables_and_ports_layout(shown, &shown_positions);
                }
            }
            // Route the preview using the candidate graph, so its jacks already
            // face the right way before release, even on vertical connections.
            self.patch.snap_graph = self.patch.moving.as_deref().and_then(|id| {
                let origin = *positions.get(id)?;
                let bounds = Rect::from_min_size(origin, self.patch.rects.get(id)?.size());
                let area = InsertArea::new(bounds, cursor?, to_screen.scaling);
                snap_route(&graph, &ports, id, area)
            });
            let routed = self.patch.snap_graph.as_ref().unwrap_or(shown);
            if self.patch.snap_graph.is_some() {
                ports = self.cables_and_ports_layout(routed, &positions);
            }
            let targets = self.patch.wire.as_ref().map(|w| w.targets(shown, &ports));
            let replaced = self.patch.wire.as_ref().and_then(|w| w.moved.as_deref());
            self.draw_links(ui, routed, &ports, &[], replaced);
            if self.patch.snap_graph.is_some()
                && let Some(id) = &self.patch.moving
            {
                ghost = Some((id.clone(), true));
            }
            self.paint_mod_links(ui, shown);
            for node in &shown.nodes {
                if let Some(p) = shown_positions.get(&node.id) {
                    let dim = targets.as_ref().is_some_and(|t| {
                        self.patch
                            .wire
                            .as_ref()
                            .is_some_and(|w| w.from.node != node.id)
                            && !t.iter().any(|end| end.node == node.id)
                    });
                    let pending = placing && ghost.as_ref().is_some_and(|(id, _)| id == &node.id);
                    if dim || pending {
                        let start = ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx());
                        ui.scope(|ui| {
                            ui.disable();
                            ui.set_opacity(if dim { 1.0 } else { 0.85 });
                            self.module(ui, shown, node, *p);
                            self.port_widgets(ui, shown, node, &ports, targets.as_ref());
                        });
                        if dim {
                            dim_shapes(ui, start);
                        }
                    } else {
                        self.module(ui, shown, node, *p);
                        if !self.patch.wire_dragging
                            && let Some(targets) = &targets
                            && targets.iter().any(|end| end.node == node.id)
                            && ui
                                .interact(
                                    self.patch.rects[&node.id],
                                    ui.scope_id().with(("wire-drop", &node.id)),
                                    Sense::click(),
                                )
                                .clicked()
                            && let Some(target) = cursor.and_then(|c| {
                                self.drop_target(shown, &ports, targets, c, to_screen.scaling)
                            })
                            && let Some(wire) = self.patch.wire.take()
                        {
                            self.connect_ports(&wire, target);
                        }
                        self.port_widgets(ui, shown, node, &ports, targets.as_ref());
                    }
                }
            }
            self.paint_hint(ui);
            if let Some((id, linked)) = ghost {
                let r = self.patch.rects[&id];
                let zoom = to_screen.scaling;
                let tint = if linked {
                    theme::focus(
                        shown
                            .node(&id)
                            .map_or(theme::accent(), |n| theme::node_color(&n.kind)),
                    )
                } else {
                    theme::accent()
                };
                // An insertion highlights only the ports the cables will meet, never a
                // white frame around the module.
                if linked && !placing {
                    ui.painter().rect_stroke(
                        r.expand(2. / zoom),
                        theme::RADIUS,
                        Stroke::new(1.5 / zoom, tint),
                        egui::StrokeKind::Outside,
                    );
                }
                if linked {
                    for port in ports
                        .iter()
                        .filter(|p| p.end.node == id && !p.links.is_empty())
                    {
                        ui.painter().circle_stroke(
                            port.center,
                            PORT_R + 4. / zoom,
                            Stroke::new(1.6 / zoom, tint),
                        );
                    }
                }
                if placing {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
            }
            if tools {
                self.cable_controls(ui, &graph, &ports, to_screen);
            } else {
                self.patch.cable_tools = None;
            }
            self.paint_wire(ui, shown, &ports, targets.as_ref());
            if let Some((a, b)) = self.patch.lasso {
                let r = Rect::from_two_pos(a, b);
                ui.painter()
                    .rect_filled(r, 0.0, theme::FOCUS.gamma_multiply(0.08));
                ui.painter().rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.0, theme::FOCUS.gamma_multiply(0.6)),
                    egui::StrokeKind::Inside,
                );
            }
            rasterize_patch_text(ui, to_screen.scaling);
        });
        if panning {
            self.patch.view = view;
            self.patch.to_screen = to_screen;
            if !down {
                self.patch.pan = None;
                self.desktop.patch_view = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
                self.save_desktop();
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            return;
        }
        if placing {
            self.patch.view = view;
            self.patch.to_screen = to_screen;
            // A drag-release lands the module too: `primary_clicked` needs the release
            // close to the press, which a drag across the canvas never is.
            let (cancel, commit) = ui.input(|i| {
                let inside = i
                    .pointer
                    .interact_pos()
                    .is_some_and(|p| canvas_rect.contains(p));
                let dragging = self.patch.placing.as_ref().is_some_and(|p| p.dragging);
                (
                    i.key_pressed(egui::Key::Escape) || i.pointer.secondary_clicked(),
                    i.key_pressed(egui::Key::Enter)
                        || ((inside || dragging)
                            && i.pointer.button_released(egui::PointerButton::Primary)),
                )
            });
            if cancel || proposed.is_none() {
                self.patch.placing = None;
                self.patch.rects.retain(|id, _| graph.node(id).is_some());
                if !cancel {
                    self.toast("Cannot place this module here");
                }
            } else if commit && let Some((next, at)) = proposed {
                self.desktop.patch_view = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
                self.place(next, at);
            }
            if cancel {
                self.desktop.patch_view = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
                self.save_desktop();
            }
            return;
        }
        let bg = response.response;
        // after the modules, so a focused control gets its keys first
        self.patch_shortcuts(ui, &graph, &positions);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        self.patch.to_screen = to_screen;
        let to_canvas = to_screen.inverse();

        // Space + drag pans like the middle mouse button
        if space && bg.dragged_by(egui::PointerButton::Primary) {
            view = view.translate(-bg.drag_delta());
        } else if bg.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = pointer {
                let c = to_canvas * p;
                self.patch.lasso = Some((c, c));
            }
        } else if bg.dragged_by(egui::PointerButton::Primary)
            && let (Some((a, _)), Some(p)) = (self.patch.lasso, pointer)
        {
            self.patch.lasso = Some((a, to_canvas * p));
        }
        if bg.drag_stopped()
            && let Some((a, b)) = self.patch.lasso.take()
        {
            let area = Rect::from_two_pos(a, b);
            let add = ui.input(|i| i.modifiers.shift);
            if !add {
                self.patch.selected.clear();
            }
            for (id, r) in &self.patch.rects {
                if area.intersects(*r) {
                    self.patch.selected.insert(id.clone());
                }
            }
        }
        if bg.clicked()
            && let Some(p) = pointer
        {
            let c = to_canvas * p;
            // a click near a cable selects it
            self.patch.cable = self.cable_near(&graph, &ports, c, to_screen.scaling);
            self.patch.selected.clear();
            if self.patch.wire.is_some() {
                self.patch.wire = None;
            }
        }
        if bg.secondary_clicked()
            && let Some(p) = pointer
        {
            self.open_spawn(Spawn::new(to_canvas * p, p));
        }
        // a cable dropped on empty space: add something there and connect it
        if let Some(wire) = self.patch.wire.clone()
            && ui.input(|i| i.pointer.any_released())
            && self.patch.wire_dragging
        {
            self.patch.wire_dragging = false;
            if let Some(p) = pointer.filter(|p| canvas_rect.contains(*p)) {
                let c = to_canvas * p;
                let targets = wire.targets(&graph, &ports);
                match self.drop_target(&graph, &ports, &targets, c, to_screen.scaling) {
                    Some(target) => self.connect_ports(&wire, target),
                    None if wire.moved.is_none()
                        && !self.patch.rects.values().any(|r| r.contains(c)) =>
                    {
                        let mut spawn = Spawn::new(c, p);
                        spawn.wire = Some(wire);
                        self.open_spawn(spawn);
                    }
                    None => {}
                }
            }
            self.patch.wire = None;
        }

        if let Some(factor) = self.zoom_buttons(ui, canvas_rect, to_screen.scaling) {
            let scale = (to_screen.scaling * factor).clamp(0.25, 2.);
            view = Rect::from_center_size(view.center(), canvas_rect.size() / scale);
        }
        if let Some(center) = self.minimap(ui, &graph, canvas_rect, view) {
            view = view.translate(center - view.center());
        }
        if measure {
            let arranged = layout(&graph, &self.desktop.routing, &self.patch.rects);
            view = self
                .patch
                .rects
                .iter()
                .filter_map(|(id, r)| Some(Rect::from_min_size(*arranged.get(id)?, r.size())))
                .fold(Rect::NOTHING, Rect::union)
                .expand(52.);
            // Keep controls readable on a narrow first visit. Home still fits all nodes.
            if canvas_rect.width() < 740. && view.width() > canvas_rect.width() / 0.8 {
                view = Rect::from_min_size(view.min + Vec2::splat(28.), canvas_rect.size() / 0.9);
            }
            ui.ctx().request_discard("Fit measured patch");
        }
        if let Some(id) = focus
            && let Some(r) = self.patch.rects.get(&id)
        {
            let target = layout(&graph, &self.desktop.routing, &self.patch.rects);
            let center = target.get(&id).copied().unwrap_or(r.min) + r.size() * 0.5;
            view =
                Rect::from_center_size(center, canvas_rect.size().max(r.size() + Vec2::splat(42.)));
            ui.ctx().request_discard("Frame selected source");
        }
        if view != self.patch.view {
            self.patch.view = view;
            if ui.input(|i| !i.pointer.any_down()) {
                self.desktop.patch_view = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
                self.save_desktop();
            }
        }
        // keep the module rectangles of nodes that still exist
        self.patch.rects.retain(|id, _| graph.node(id).is_some());
    }

    fn zoom_buttons(&self, ui: &Ui, canvas: Rect, zoom: f32) -> Option<f32> {
        egui::Area::new(ui.scope_id().with("studio-zoom"))
            .default_size(vec2(57., 30.))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                canvas.right_bottom() - ui.ctx().content_rect().right_bottom() - vec2(10., 10.),
            )
            .show(ui.ctx(), |ui| {
                let mut result = None;
                egui::Frame::new()
                    .fill(theme::BG.gamma_multiply(0.92))
                    .corner_radius(theme::RADIUS)
                    .inner_margin(2)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.;
                            for (label, factor, enabled) in [
                                ("Zoom out", 0.8, zoom > 0.251),
                                ("Zoom in", 1.25, zoom < 1.999),
                            ] {
                                let (r, response) =
                                    ui.allocate_exact_size(Vec2::splat(26.), Sense::click());
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::Role::Button, enabled, label)
                                });
                                if enabled && response.hovered() {
                                    ui.painter().rect_filled(r, 4., theme::CONTROL_HOVER);
                                }
                                let line = Stroke::new(
                                    1.6,
                                    if enabled { theme::TEXT } else { theme::DIM },
                                );
                                ui.painter().hline(
                                    r.center().x - 5. ..=r.center().x + 5.,
                                    r.center().y,
                                    line,
                                );
                                if factor > 1. {
                                    ui.painter().vline(
                                        r.center().x,
                                        r.center().y - 5. ..=r.center().y + 5.,
                                        line,
                                    );
                                }
                                if response.hint(label).clicked() && enabled {
                                    result = Some(factor);
                                }
                            }
                        });
                    });
                result
            })
            .inner
    }

    /// Only show navigation when multiple nodes are hidden or the user is lost.
    /// Click or drag on it to look there. Returns the canvas point to center the view on.
    fn minimap(&self, ui: &mut Ui, graph: &Graph, canvas: Rect, view: Rect) -> Option<Pos2> {
        let modules: Vec<(Rect, Color32)> = self
            .patch
            .rects
            .iter()
            .filter_map(|(id, r)| {
                let node = graph.node(id)?;
                Some((*r, theme::node_color(&node.kind)))
            })
            .collect();
        let hidden = modules.iter().filter(|(r, _)| !view.intersects(*r)).count();
        if hidden == 0
            || (hidden == 1
                && modules.len() > 1
                && modules.iter().any(|(r, _)| view.contains(r.center())))
        {
            return None;
        }
        let world = modules
            .iter()
            .fold(view, |acc, (r, _)| acc.union(*r))
            .expand(40.0);
        let width = (canvas.width() * 0.24).min(180.);
        let size = vec2(
            width,
            (width * world.height() / world.width().max(1.)).min(120.),
        );
        let scale = (size.x / world.width()).min(size.y / world.height());
        let map = Rect::from_min_size(
            canvas.right_bottom() - size - vec2(12.0, 52.0),
            world.size() * scale,
        );
        let to_map = |p: Pos2| map.min + (p - world.min) * scale;
        // its own layer, above the modules
        egui::Area::new(ui.scope_id().with("minimap"))
            .fixed_pos(map.min)
            .show(ui.ctx(), |ui| {
                let (_, r) = ui.allocate_exact_size(map.size(), Sense::click_and_drag());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Minimap"));
                let p = ui.painter();
                p.rect_filled(
                    map.expand(4.0),
                    theme::RADIUS,
                    theme::BG.gamma_multiply(0.92),
                );
                p.rect_stroke(
                    map.expand(4.0),
                    theme::RADIUS,
                    Stroke::new(1.0, theme::LINE),
                    egui::StrokeKind::Inside,
                );
                for l in &graph.links {
                    if let (Some(a), Some(b)) = (
                        self.patch.rects.get(&l.from.node),
                        self.patch.rects.get(&l.to.node),
                    ) {
                        p.line_segment(
                            [to_map(a.center()), to_map(b.center())],
                            Stroke::new(1., theme::DIM),
                        );
                    }
                }
                for (rect, color) in &modules {
                    p.rect_filled(
                        Rect::from_min_max(to_map(rect.min), to_map(rect.max)),
                        1.0,
                        color.gamma_multiply(0.8),
                    );
                }
                p.rect_stroke(
                    Rect::from_min_max(to_map(view.min), to_map(view.max)).intersect(map),
                    1.0,
                    Stroke::new(1.0, theme::FOCUS),
                    egui::StrokeKind::Inside,
                );
                ((r.clicked() || r.dragged()).then(|| r.interact_pointer_pos()))
                    .flatten()
                    .map(|at| world.min + (at - map.min) / scale)
            })
            .inner
    }

    fn paint_grid(&self, ui: &Ui) {
        let r = ui.clip_rect();
        let step = 24.0;
        let painter = ui.painter();
        let (x0, y0) = ((r.left() / step).floor(), (r.top() / step).floor());
        let cols = ((r.width() / step) as i32 + 2).min(400);
        let rows = ((r.height() / step) as i32 + 2).min(400);
        for i in 0..cols {
            for j in 0..rows {
                let p = pos2((x0 + i as f32) * step, (y0 + j as f32) * step);
                painter.circle_filled(p, 1.0, theme::CANVAS_DOT);
            }
        }
    }

    /// The cable nearest to canvas point `c`, within [`CABLE_PICK`] screen points.
    fn cable_near(&self, graph: &Graph, ports: &[Port], c: Pos2, zoom: f32) -> Option<String> {
        let reach = CABLE_PICK / zoom.max(0.05);
        graph
            .links
            .iter()
            .filter_map(|l| {
                let (a, b) = Port::pair(ports, l)?;
                let d = distance_to_bezier(&bezier(a, b), c);
                (d < reach).then(|| (d, l.id.clone()))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, id)| id)
    }

    #[cfg(feature = "showcase")]
    pub fn showcase_patch(
        &mut self,
        ui: &mut Ui,
        graph: &Graph,
        positions: &HashMap<String, Pos2>,
        progress: &[f32],
    ) {
        let ports = self.cables_and_ports_layout(graph, positions);
        self.draw_links(ui, graph, &ports, progress, None);
        self.paint_mod_links(ui, graph);
        for node in &graph.nodes {
            if let Some(at) = positions.get(&node.id) {
                self.module(ui, graph, node, *at);
                self.port_widgets(ui, graph, node, &ports, None);
            }
        }
    }

    fn draw_links(
        &self,
        ui: &Ui,
        graph: &Graph,
        ports: &[Port],
        progress: &[f32],
        replaced: Option<&str>,
    ) {
        let painter = ui.painter();
        let focus = self
            .patch
            .hover_cable
            .as_deref()
            .and_then(|id| graph.link(id));
        for (index, l) in graph.links.iter().enumerate() {
            if Some(l.id.as_str()) == replaced {
                continue;
            }
            let Some((a, b)) = Port::pair(ports, l) else {
                continue;
            };
            let level = self
                .port_level(graph, &l.from, true)
                .map_or(-90., |m| m.rms);
            let lively = if level.is_finite() {
                ((level + 60.0) / 60.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let selected = self.patch.cable.as_deref() == Some(&l.id);
            let hovered = self.patch.hover_cable.as_deref() == Some(&l.id);
            let base = crate::theme::Category::from(a.kind).color();
            // An insertion draws its cables like any other; only a move preview highlights.
            let preview = self.patch.placing.is_none()
                && self
                    .patch
                    .snap_graph
                    .as_ref()
                    .and(self.patch.moving.as_ref())
                    .is_some_and(|id| l.from.node == *id || l.to.node == *id);
            let color = if selected || preview {
                theme::focus(base)
            } else {
                theme::mix(theme::mix(theme::CANVAS, base, 0.55), base, lively)
            };
            let width = if selected || preview {
                3.0
            } else {
                1.8 + 1.6 * lively + if hovered { 1.5 } else { 0.0 }
            };
            let color = if focus.is_some_and(|f| {
                f.id != l.id
                    && !graph.reaches(&l.from, &f.from.node)
                    && !graph.reaches(&f.from, &l.to.node)
            }) {
                color.gamma_multiply(0.36)
            } else {
                color
            };
            let color = if hovered && !selected {
                theme::mix(color, Color32::WHITE, 0.3)
            } else {
                color
            };
            let mut pts = bezier(a, b);
            if progress.is_empty()
                && lively > 0.1
                && ui.style().animation_time > 0.
                && (hovered || selected)
            {
                let t = ui.input(|i| (i.time * 0.7).fract() as f32);
                painter.circle_filled(bezier_point(&pts, t), 2.5 + lively, theme::TEXT);
            }
            if let Some(&t) = progress.get(index) {
                if t <= 0.0 {
                    continue;
                }
                // Left segment of the cubic at t, by de Casteljau subdivision.
                let [a, b, c, _] = pts;
                pts = [
                    a,
                    a.lerp(b, t),
                    a.lerp(b, t).lerp(b.lerp(c, t), t),
                    bezier_point(&pts, t),
                ];
            }
            if a.notes {
                // notes: a dashed cable in the keyboard's color
                let curve = egui::epaint::CubicBezierShape::from_points_stroke(
                    pts,
                    false,
                    Color32::TRANSPARENT,
                    Stroke::NONE,
                );
                let at: Vec<Pos2> = (0..=48).map(|i| curve.sample(i as f32 / 48.0)).collect();
                let color = if selected { theme::focus(base) } else { base };
                for seg in at.windows(2).step_by(2) {
                    painter.line_segment([seg[0], seg[1]], Stroke::new(2.0, color));
                }
                continue;
            }
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                Stroke::new(width, color),
            ));
        }
    }

    // An obscured jack must not react to clicks or drops through the covering card.
    fn port_covered(&self, graph: &Graph, port: &Port, point: Pos2) -> bool {
        graph
            .nodes
            .iter()
            .rev()
            .take_while(|n| n.id != port.end.node)
            .any(|n| {
                self.patch
                    .rects
                    .get(&n.id)
                    .is_some_and(|r| r.contains(point))
            })
    }

    /// Solid sources and hollow destinations, with a short plug where
    /// a cable arrives. Notes keep a square profile at both ends.
    fn port_widgets(
        &mut self,
        ui: &mut Ui,
        graph: &Graph,
        node: &mico_graph::Node,
        ports: &[Port],
        targets: Option<&HashSet<Endpoint>>,
    ) {
        for p in ports.iter().filter(|p| p.end.node == node.id) {
            if self.port_covered(graph, p, p.center) {
                continue;
            }
            let mut rect = Rect::from_center_size(p.center, Vec2::splat(PORT_R * 3.2));
            if !p.output && !p.links.is_empty() {
                rect.extend_with(p.center + p.normal * (PORT_R + 9.));
            }
            let id =
                ui.scope_id()
                    .with(("port", &p.end, p.output, p.normal.x as i8, p.normal.y as i8));
            let r = ui.interact(rect, id, Sense::click_and_drag());
            let name = port_name(&self.title(node), &p.end.port, p.output);
            let active = self.patch.wire.as_ref().is_some_and(|w| w.from == p.end);
            let allowed = targets.is_none_or(|t| t.contains(&p.end));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, allowed, &name));
            let color = if !allowed && !active {
                theme::DIM
            } else {
                theme::node_color(&node.kind)
            };
            let painter = ui.painter();
            let wired = !p.links.is_empty();
            let hot = r.hovered() || active || (targets.is_some() && allowed);
            let stroke = Stroke::new(if hot { 2. } else { 1.4 }, color);
            if !p.output && wired {
                let plug = p.center + p.normal * (PORT_R + 6.);
                painter.line_segment(
                    [p.center, plug],
                    Stroke::new(if hot { 5. } else { 4. }, color),
                );
            }
            let fill = if p.output { color } else { theme::BG };
            if p.notes {
                let sq = Rect::from_center_size(p.center, Vec2::splat(PORT_R * 2.0));
                painter.rect_filled(sq.expand(2.), 2., theme::BG);
                painter.rect_filled(sq, 1., fill);
                painter.rect_stroke(sq, 1., stroke, egui::StrokeKind::Middle);
            } else {
                painter.circle_filled(p.center, PORT_R + 2., theme::BG);
                painter.circle_filled(p.center, PORT_R, fill);
                painter.circle_stroke(p.center, PORT_R, stroke);
            }
            if p.output && !wired && !active {
                painter.circle_filled(p.center, 1.5, theme::BG);
            }
            if !allowed {
                continue;
            }
            // On a wired meter, pull the plug to move its cable, or pull
            // the socket itself to add another source.
            if r.drag_started_by(egui::PointerButton::Primary) {
                let tr = ui
                    .ctx()
                    .layer_transform_to_global(ui.layer_id())
                    .unwrap_or_default();
                let branch = ui.input(|i| {
                    i.modifiers.shift
                        || (matches!(node.kind, NodeKind::Meter { .. })
                            && i.pointer.press_origin().is_some_and(|at| {
                                (tr.inverse() * at - p.center).dot(p.normal) <= PORT_R
                            }))
                });
                self.patch.wire =
                    Some(p.wire(graph, self.patch.recent_branches.get(&p.end), branch));
                self.patch.wire_dragging = true;
                self.patch.cable = None;
            }
            if r.clicked() {
                if let Some(w) = self.patch.wire.take() {
                    self.connect_ports(&w, p);
                } else {
                    self.patch.wire = Some(p.wire(graph, None, true));
                }
            }
            if r.secondary_clicked() {
                self.pin_layout();
                self.save_desktop();
                if let Some(req) = self.patch.edit(|g| {
                    g.links.retain(|l| !p.links.contains(&l.id));
                }) {
                    self.link.send(req);
                }
            }
            let hint = if p.end.port == "tap" {
                "Connect a Meter to the output mix"
            } else if wired && matches!(node.kind, NodeKind::Meter { .. }) {
                "Drag the socket to add a source · Drag the plug to move the cable"
            } else if p.output && wired {
                "Drag to add a connection · Right-click to disconnect"
            } else if wired {
                "Drag to move this cable · Shift-drag to branch · Right-click to disconnect"
            } else {
                "Drag or click to connect"
            };
            r.on_hover_cursor(egui::CursorIcon::Grab)
                .hint(format!("{name}\n{hint}"));
        }
    }

    fn connect_ports(&mut self, wire: &Wire, target: &Port) {
        if target.output != wire.reversed {
            return;
        }
        let Some(next) = self
            .patch
            .graph()
            .and_then(|g| wire.connected(g, &target.end))
        else {
            return;
        };
        if self.patch.graph() == Some(&next) {
            return;
        }
        self.pin_layout();
        self.save_desktop();
        let req = self.patch.edit(|g| *g = next);
        self.send(req);
    }

    fn drop_target<'a>(
        &self,
        graph: &Graph,
        ports: &'a [Port],
        targets: &HashSet<Endpoint>,
        c: Pos2,
        zoom: f32,
    ) -> Option<&'a Port> {
        let nearest =
            |a: &&Port, b: &&Port| a.center.distance_sq(c).total_cmp(&b.center.distance_sq(c));
        let wire = self.patch.wire.as_ref()?;
        let visible =
            |q: &&Port| q.output == wire.reversed && !self.port_covered(graph, q, q.center);
        // An explicit jack takes precedence over the card, including when
        // that jack cannot take the cable.
        if let Some(jack) = ports
            .iter()
            .rev()
            .filter(visible)
            .filter(|q| {
                q.center.distance(c) < (13. / zoom).clamp(9., 32.)
                    && !self.port_covered(graph, q, c)
            })
            .min_by(nearest)
        {
            return targets.contains(&jack.end).then_some(jack);
        }
        let card = graph
            .nodes
            .iter()
            .rev()
            .find(|n| self.patch.rects.get(&n.id).is_some_and(|r| r.contains(c)))?;
        ports
            .iter()
            .filter(visible)
            .filter(|q| q.end.node == card.id && targets.contains(&q.end))
            .min_by(nearest)
    }

    fn paint_wire(
        &self,
        ui: &Ui,
        graph: &Graph,
        ports: &[Port],
        targets: Option<&HashSet<Endpoint>>,
    ) {
        let Some(w) = &self.patch.wire else { return };
        let Some(pointer) = ui.ctx().pointer_latest_pos() else {
            return;
        };
        let tr = ui
            .ctx()
            .layer_transform_to_global(ui.layer_id())
            .unwrap_or_default();
        let c = tr.inverse() * pointer;
        let Some(start) = ports
            .iter()
            .filter(|p| p.end == w.from && p.output != w.reversed)
            .filter(|p| w.moved.as_ref().is_none_or(|id| p.links.contains(id)))
            .min_by(|a, b| a.center.distance_sq(c).total_cmp(&b.center.distance_sq(c)))
        else {
            return;
        };
        let end =
            targets.and_then(|targets| self.drop_target(graph, ports, targets, c, tr.scaling));
        let end = end.map(|target| {
            w.moved
                .as_deref()
                .and_then(|id| graph.link(id))
                .and_then(|link| Port::for_link(ports, link, w.reversed))
                .filter(|original| original.end == target.end)
                .unwrap_or(target)
        });
        let curve = if let Some(target) = end {
            ui.painter().circle_stroke(
                target.center,
                PORT_R + 4. / tr.scaling,
                Stroke::new(
                    2. / tr.scaling,
                    theme::focus(theme::Category::from(target.kind).color()),
                ),
            );
            bezier(start, target)
        } else {
            let arm = (start.center.distance(c) * 0.5).min(140.);
            [start.center, start.center + start.normal * arm, c, c]
        };
        let tint = theme::focus(theme::Category::from(start.kind).color());
        ui.painter()
            .add(egui::epaint::CubicBezierShape::from_points_stroke(
                curve,
                false,
                Color32::TRANSPARENT,
                Stroke::new(2.0 / tr.scaling, tint),
            ));
    }

    /// A fixed-size pair of actions. Keep the anchor stable when crossing off the
    /// curve and onto a button, including on vertical cables and at low zoom.
    fn cable_controls(&mut self, ui: &mut Ui, graph: &Graph, ports: &[Port], tr: TSTransform) {
        let Some(id) = self.patch.cable.clone() else {
            self.patch.cable_tools = None;
            return;
        };
        let Some(l) = graph.link(&id) else {
            return;
        };
        let Some((a, b)) = Port::pair(ports, l) else {
            return;
        };
        let curve = bezier(a, b);
        let add = !a.notes && a.end.port != "tap";
        let scale = tr.scaling.recip();
        let vertical = add
            && (a.center.x - b.center.x).abs() < 70. * scale
            && (a.center.y - b.center.y).abs() < 90. * scale;
        let size = if vertical {
            vec2(30., 58.)
        } else {
            vec2(if add { 58. } else { 30. }, 30.)
        } * scale;
        let desired = bezier_point(&curve, 0.5);
        let anchor = {
            let offsets = [
                vec2(0., -size.y),
                vec2(0., size.y),
                vec2(size.x, 0.),
                vec2(-size.x, 0.),
            ];
            (1..32)
                .map(|i| bezier_point(&curve, i as f32 / 32.))
                .chain(offsets.map(|delta| desired + delta))
                .filter(|&center| {
                    let rect = Rect::from_center_size(center, size).expand(4. * scale);
                    ui.clip_rect().contains_rect(rect)
                        && !self.patch.rects.values().any(|r| r.intersects(rect))
                })
                .min_by(|a, b| a.distance_sq(desired).total_cmp(&b.distance_sq(desired)))
        };
        let Some(anchor) = anchor else {
            self.patch.cable_tools = None;
            return;
        };
        let rect = Rect::from_center_size(anchor, size);
        self.patch.cable_tools = Some((id.clone(), anchor, rect.expand(5. * scale)));
        ui.painter().rect_filled(rect, 6., theme::CARD);
        ui.painter().rect_stroke(
            rect,
            6.,
            Stroke::new(scale, theme::mix(theme::LINE, theme::DIM, 0.55)),
            egui::StrokeKind::Inside,
        );
        let button = |icon: crate::icons::Icon, label: &str, x: f32, color| {
            let center = rect.center()
                + if vertical {
                    vec2(0., x * scale)
                } else {
                    vec2(x * scale, 0.)
                };
            let hit = Rect::from_center_size(center, Vec2::splat(26. * scale));
            let r = ui.interact(hit, ui.scope_id().with((&id, label)), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            let tint = if r.hovered() {
                ui.painter().rect_filled(hit, 4., theme::CONTROL_HOVER);
                color
            } else {
                theme::TEXT
            };
            icon.image(ui, tint, 17. * scale)
                .paint_at(ui, Rect::from_center_size(center, Vec2::splat(17. * scale)));
            r.hint(label).clicked()
        };
        if add
            && button(
                crate::icons::Icon::Plus,
                "Insert module on this cable",
                -14.,
                theme::accent(),
            )
        {
            let mut spawn = Spawn::new(anchor, tr * anchor);
            spawn.on_cable = Some(id.clone());
            self.open_spawn(spawn);
        }
        if button(
            crate::icons::Icon::Trash,
            "Remove cable",
            if add { 14. } else { 0. },
            theme::LIVE,
        ) {
            self.patch.cable = Some(id);
            self.delete_selection(graph);
            self.patch.cable_tools = None;
        }
    }

    fn patch_shortcuts(&mut self, ui: &Ui, graph: &Graph, positions: &HashMap<String, Pos2>) {
        if self.patch.spawn.is_some() || ui.ctx().text_edit_focused() {
            return;
        }
        let (copy, cut, paste) = ui.input(|i| {
            let cmd = |key| i.modifiers.command && i.key_pressed(key);
            (
                cmd(egui::Key::C) || i.events.contains(&egui::Event::Copy),
                cmd(egui::Key::X) || i.events.contains(&egui::Event::Cut),
                cmd(egui::Key::V)
                    || i.events
                        .iter()
                        .any(|e| matches!(e,egui::Event::Paste(t) if t==NODE_MARKER)),
            )
        });
        if (copy || cut)
            && let Some(selection) = self.selection(graph, positions)
        {
            ui.ctx().copy_text(NODE_MARKER.into());
            if cut {
                self.pin_layout();
                self.patch.cable = None;
                self.patch.selected = selection.layout.keys().cloned().collect();
                self.delete_selection(graph);
            }
            self.patch.clipboard = Some(selection);
            return;
        }
        if paste && let Some(mut selection) = self.patch.clipboard.take() {
            selection.offset += Vec2::splat(30.);
            self.paste_selection(&selection);
            self.patch.clipboard = Some(selection);
            return;
        }
        let nudge = ui.input(|i| {
            let step = if i.modifiers.shift { 50.0 } else { 10.0 };
            let mut d = Vec2::ZERO;
            for (key, v) in [
                (egui::Key::ArrowLeft, vec2(-step, 0.0)),
                (egui::Key::ArrowRight, vec2(step, 0.0)),
                (egui::Key::ArrowUp, vec2(0.0, -step)),
                (egui::Key::ArrowDown, vec2(0.0, step)),
            ] {
                if i.key_pressed(key) {
                    d += v;
                }
            }
            d
        });
        if nudge != Vec2::ZERO
            && let Some(first) = self.patch.selected.iter().next().cloned()
        {
            self.move_modules(
                &first,
                nudge,
                positions,
                MoveGesture::Nudge(ui.input(|i| i.time)),
            );
            self.save_desktop();
        }
        let (undo, redo, delete, dup, home, typed, esc) = ui.input(|i| {
            let cmd = i.modifiers.command;
            let typed: String = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) if !cmd && t != " " => Some(t.clone()),
                    _ => None,
                })
                .collect();
            (
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                cmd && (i.key_pressed(egui::Key::Y)
                    || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                cmd && i.key_pressed(egui::Key::D),
                i.key_pressed(egui::Key::Home),
                typed,
                i.key_pressed(egui::Key::Escape),
            )
        });
        if undo || redo {
            self.step_patch(undo);
        }
        if esc {
            self.patch.wire = None;
            self.patch.selected.clear();
            self.patch.cable = None;
        }
        if delete {
            self.delete_selection(graph);
        }
        if dup {
            self.duplicate_selection(positions, vec2(30.0, 30.0));
        }
        if home {
            self.fit_patch();
        }
        // letters play a selected Keyboard instead of opening the add menu
        let playing = self.patch.selected.iter().any(|id| {
            graph
                .node(id)
                .is_some_and(|n| n.kind == mico_graph::NodeKind::Keyboard)
        });
        if !typed.is_empty() && !playing && ui.ui_contains_pointer() {
            let pointer = ui
                .input(|i| i.pointer.hover_pos())
                .unwrap_or(ui.max_rect().center());
            let at = self.patch.to_screen.inverse() * pointer;
            let mut spawn = Spawn::new(at, pointer);
            spawn.query = typed;
            self.open_spawn(spawn);
        }
    }

    /// Shows every module.
    pub(crate) fn fit_patch(&mut self) {
        let mut all: Option<Rect> = None;
        for r in self.patch.rects.values() {
            all = Some(all.map_or(*r, |a| a.union(*r)));
        }
        if let Some(r) = all {
            self.patch.view = r.expand(60.0);
        }
    }

    pub(crate) fn delete_selection(&mut self, graph: &Graph) {
        if let Some(id) = self.patch.cable.take() {
            self.pin_layout();
            self.save_desktop();
            if let Some(req) = self.patch.edit(|g| g.links.retain(|l| l.id != id)) {
                self.link.send(req);
            }
            return;
        }
        let keep = graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Soundboard { .. }))
            .min_by_key(|n| self.patch.selected.contains(&n.id))
            .map(|n| &n.id);
        let ids: Vec<String> = self
            .patch
            .selected
            .iter()
            .filter(|id| {
                Some(*id) != keep
                    && graph.node(id).is_some_and(|n| {
                        !matches!(
                            n.kind,
                            NodeKind::MicoMic { .. } | NodeKind::Microphone { .. }
                        )
                    })
            })
            .cloned()
            .collect();
        if ids.is_empty() {
            return;
        }
        if let Some(req) = self.patch.edit(|g| {
            for id in &ids {
                g.remove_node(id);
            }
        }) {
            self.link.send(req);
        }
        self.patch.selected.clear();
    }

    fn selection(&self, graph: &Graph, positions: &HashMap<String, Pos2>) -> Option<Selection> {
        let mut graph = graph.clone();
        graph
            .nodes
            .retain(|n| self.patch.selected.contains(&n.id) && n.kind.singleton_id().is_none());
        if graph.nodes.is_empty() {
            return None;
        }
        let mut layout = HashMap::new();
        for n in &mut graph.nodes {
            let id = &n.id;
            if let NodeKind::Plugin { params, .. } = &mut n.kind
                && let Some(e) = self.fx.effects.iter().find(|e| e.id == *id)
            {
                for (p, v) in e.params.iter().zip(&e.values) {
                    if v.is_finite() && (*v != p.default || params.contains_key(&p.key)) {
                        params.insert(p.key.clone(), *v);
                    }
                }
            }
            layout.insert(
                id.clone(),
                ModuleState {
                    at: positions.get(id).copied().unwrap_or_default(),
                    width: self.desktop.widths.get(id).copied(),
                    height: self.desktop.heights.get(id).copied(),
                    collapsed: self.patch.collapsed.contains(id),
                    collection: self.desktop.collections.get(id).cloned(),
                    sound: self.desktop.player_sounds.get(id).cloned(),
                },
            );
        }
        graph
            .links
            .retain(|l| layout.contains_key(&l.from.node) && layout.contains_key(&l.to.node));
        Some(Selection {
            graph,
            layout,
            offset: Vec2::ZERO,
        })
    }

    pub(crate) fn duplicate_selection(&mut self, positions: &HashMap<String, Pos2>, offset: Vec2) {
        if let Some(mut selection) = self
            .patch
            .graph()
            .and_then(|g| self.selection(g, positions))
        {
            selection.offset = offset;
            self.paste_selection(&selection);
        }
    }

    fn paste_selection(&mut self, selection: &Selection) {
        self.pin_layout();
        let mut map = Default::default();
        if let Some(req) = self.patch.edit(|g| map = super::paste(g, &selection.graph)) {
            self.link.send(req);
        }
        for (old, new) in &map {
            let saved = &selection.layout[old];
            let p = saved.at + selection.offset;
            self.desktop
                .routing
                .insert(new.clone(), NodePos { x: p.x, y: p.y });
            for (sizes, size) in [
                (&mut self.desktop.widths, saved.width),
                (&mut self.desktop.heights, saved.height),
            ] {
                sizes.remove(new);
                if let Some(size) = size {
                    sizes.insert(new.clone(), size);
                }
            }
            for (choices, choice) in [
                (&mut self.desktop.collections, &saved.collection),
                (&mut self.desktop.player_sounds, &saved.sound),
            ] {
                choices.remove(new);
                if let Some(value) = choice {
                    choices.insert(new.clone(), value.clone());
                }
            }
            if saved.collapsed {
                self.patch.collapsed.insert(new.clone());
            } else {
                self.patch.collapsed.remove(new);
            }
        }
        self.desktop.collapsed = self.patch.collapsed.clone();
        self.patch.cable = None;
        self.patch.selected = map.into_values().collect();
        self.save_desktop();
    }

    /// Moves module `id` (and the rest of the selection with it) by `delta`.
    pub(super) fn move_modules(
        &mut self,
        id: &str,
        delta: Vec2,
        positions: &HashMap<String, Pos2>,
        gesture: MoveGesture,
    ) {
        if delta == Vec2::ZERO {
            return;
        }
        let ids: Vec<String> = if self.patch.selected.contains(id) {
            self.patch.selected.iter().cloned().collect()
        } else {
            vec![id.to_string()]
        };
        let mut before = std::collections::BTreeMap::new();
        for id in ids {
            // copies made this frame are only in the saved layout so far
            let Some(mut at) = self
                .desktop
                .routing
                .get(&id)
                .copied()
                .or_else(|| positions.get(&id).map(|p| NodePos { x: p.x, y: p.y }))
            else {
                continue;
            };
            before.insert(id.clone(), at);
            at.x += delta.x;
            at.y += delta.y;
            self.desktop.routing.insert(id, at);
        }
        // Duplicating already has its own undo step. Redo brings the copies
        // back at their final positions.
        if !before.is_empty() && !self.patch.dragging_copies {
            self.patch.record_move(before, gesture);
        }
    }

    /// Auto layout depends on graph depth. Freeze what is already on screen
    /// before changing the topology, leaving explicit user positions intact.
    pub(crate) fn pin_layout(&mut self) {
        for (id, p) in &self.patch.positions {
            self.desktop
                .routing
                .entry(id.clone())
                .or_insert(NodePos { x: p.x, y: p.y });
        }
    }

    /// Commit the same route shown on the final drag frame, without
    /// deleting/re-adding the node or recomputing the other modules' layout.
    pub(crate) fn drop_on_cable(&mut self, graph: &Graph, id: &str) {
        let Some(after) = self.patch.snap_graph.take() else {
            return;
        };
        if graph.revision != after.revision || after.links_from(id).next().is_none() {
            return;
        }
        self.pin_layout();
        self.save_desktop();
        if let Some(req) = self.patch.insert_after_move(id, after) {
            self.link.send(req);
        }
    }

    /// Ports are spaced `PORT_STEP` apart; how tall the port column of a node is.
    pub(crate) fn ports_height(kind: &NodeKind) -> f32 {
        if super::is_element(kind) {
            return super::ELEMENT;
        }
        let n = kind.inputs().len().max(kind.outputs().len()) as f32;
        super::PORT_TOP + (n - 1.0).max(0.0) * PORT_STEP + 10.0
    }
}

/// Test the pointer and a bounded ellipse inside the dragged card. A cable
/// passing through the card needn't pass near either of its unconnected jacks.
/// Cap the footprint for tall plugin panels and keep a screen-space minimum
/// for compact adders or when zoomed out.
#[derive(Clone, Copy)]
struct InsertArea {
    center: Pos2,
    radii: Vec2,
    pointer: Pos2,
    reach: f32,
}

impl InsertArea {
    fn new(bounds: Rect, pointer: Pos2, zoom: f32) -> Self {
        let reach = 11. / zoom.max(0.25);
        let size = bounds.size().min(vec2(260., 176.));
        let center = bounds.center_top() + vec2(0., size.y * 0.5);
        Self {
            center,
            radii: (size * 0.29).max(Vec2::splat(reach)),
            pointer,
            reach,
        }
    }

    fn score(self, curve: [Pos2; 4]) -> Option<f32> {
        // A Bézier stays inside the hull of its control points. Skip far
        // cables before running either segment projection.
        let bounds = Rect::from_points(&curve);
        if !bounds.expand(self.reach).contains(self.pointer)
            && !bounds.expand2(self.radii).contains(self.center)
        {
            return None;
        }
        // Prefer the cable being pointed at when several cross the same card.
        let tip = distance_to_bezier(&curve, self.pointer) / self.reach;
        if tip <= 1. {
            return Some(tip);
        }
        let normalized = curve.map(|p| ((p - self.center) / self.radii).to_pos2());
        let body = distance_to_bezier(&normalized, Pos2::ZERO);
        (body <= 1.).then_some(1. + body)
    }
}

fn insertion_link<'a>(g: &'a Graph, ports: &[Port], area: InsertArea) -> Option<&'a str> {
    g.links
        .iter()
        .filter_map(|link| {
            let (source, destination) = Port::pair(ports, link)?;
            if source.notes || source.end.port == "tap" {
                return None;
            }
            Some((area.score(bezier(source, destination))?, link.id.as_str()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// Build one validated edit. Prefer splitting a single cable over joining two
/// separate open jacks. Never bridge unrelated cables crossing under the card.
fn snap_route(g: &Graph, ports: &[Port], id: &str, area: InsertArea) -> Option<Graph> {
    if g.links.iter().any(|l| l.from.node == id || l.to.node == id) {
        return None;
    }
    let jack = |output| {
        ports
            .iter()
            .find(|p| p.end.node == id && p.output == output && !p.notes)
    };
    let input = jack(false)?;
    let output = jack(true)?;
    let next = if let Some(split) = insertion_link(g, ports, area) {
        let mut next = g.clone();
        let link = next.link_mut(split)?;
        let destination = std::mem::replace(&mut link.to, input.end.clone());
        next.connect(&output.end, &destination);
        next
    } else {
        let nearest = |jack: &Port| {
            ports
                .iter()
                .filter(|p| {
                    p.end.node != id
                        && !p.notes
                        && p.output != jack.output
                        && (p.output || !g.links.iter().any(|l| l.to == p.end))
                        && p.center.distance(jack.center) <= area.reach
                })
                .min_by(|a, b| {
                    a.center
                        .distance_sq(jack.center)
                        .total_cmp(&b.center.distance_sq(jack.center))
                })
        };
        let (source, destination) = (nearest(input)?, nearest(output)?);
        let mut next = g.clone();
        next.connect(&source.end, &input.end);
        next.connect(&output.end, &destination.end);
        next
    };
    mico_graph::validate(&next).is_empty().then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mico_graph::{CALL, MIC};
    struct Offline;
    impl crate::DaemonLink for Offline {
        fn send(&mut self, _: mico_ipc::Request) {}
        fn poll(&mut self) -> Vec<crate::Incoming> {
            vec![]
        }
        fn state(&self) -> crate::LinkState {
            crate::LinkState::Off
        }
        fn set_power(&mut self, _: bool) {}
    }
    fn fixture() -> (MicoApp, Graph, String) {
        let mut app = MicoApp::new(Box::new(Offline));
        let mut graph = mico_graph::default_graph();
        let id = graph.add_node(NodeKind::gain());
        app.patch.graph = Some(graph.clone());
        app.patch.positions = layout(&graph, &app.desktop.routing, &app.patch.rects);
        app.patch.positions.insert(id.clone(), pos2(344., 40.));
        (app, graph, id)
    }

    #[test]
    fn jacks_use_all_faces_and_separate_incoming_and_outgoing_on_one_face() {
        let (app, mut g, gain) = fixture();
        g.connect(&Endpoint::new(MIC, "out"), &Endpoint::new(&gain, "in"));
        g.connect(&Endpoint::new(&gain, "out"), &Endpoint::new(CALL, "in"));
        let mut positions = app.patch.positions.clone();
        positions.insert(gain.clone(), pos2(400., 400.));
        for (mic, normal) in [
            (pos2(400., 50.), -Vec2::Y),
            (pos2(400., 800.), Vec2::Y),
            (pos2(0., 400.), -Vec2::X),
            (pos2(800., 400.), Vec2::X),
        ] {
            positions.insert(MIC.into(), mic);
            positions.insert(CALL.into(), mic + vec2(52., 40.));
            let ports = app.cables_and_ports_layout(&g, &positions);
            let input = ports
                .iter()
                .find(|p| p.end.node == gain && !p.output)
                .unwrap();
            let output = ports
                .iter()
                .find(|p| p.end.node == gain && p.output)
                .unwrap();
            assert_eq!(input.normal, normal);
            assert_eq!(output.normal, normal);
            assert!(input.center.distance(output.center) >= PORT_STEP);
        }
    }

    #[test]
    fn tip_drag_moves_only_the_last_hovered_branch_and_preserves_its_id() {
        let (app, g, gain) = fixture();
        let ports = app.cables_and_ports_layout(&g, &app.patch.positions);
        let l = g.link("mic-call").unwrap();
        let (source, destination) = Port::pair(&ports, l).unwrap();
        assert!(destination.links.len() > 1);
        let wire = destination.wire(&g, Some(&l.id), false);
        assert_eq!(wire.moved.as_deref(), Some("mic-call"));
        let next = wire.connected(&g, &Endpoint::new(&gain, "in")).unwrap();
        assert_eq!(next.link("mic-call").unwrap().to.node, gain);
        assert_eq!(next.link("board-call"), g.link("board-call"));
        let branch = source.wire(&g, None, false);
        assert!(!branch.reversed && branch.moved.is_none());
        let next = branch.connected(&g, &Endpoint::new(&gain, "in")).unwrap();
        assert_eq!(next.link("mic-call"), g.link("mic-call"));
        assert!(next.links_from(MIC).any(|l| l.to.node == gain));
        assert!(source.wire(&g, None, true).moved.is_none());
    }

    #[test]
    fn meter_inputs_accept_both_drag_directions_including_terminal_taps() {
        let (mut app, mut g, _) = fixture();
        let meter = g.add_node(NodeKind::meter());
        app.patch.positions.insert(meter.clone(), pos2(100., 400.));
        let ports = app.cables_and_ports_layout(&g, &app.patch.positions);
        let sink = ports.iter().find(|p| p.end.node == meter).unwrap();
        for id in [MIC, CALL] {
            let source = ports.iter().find(|p| p.end.node == id && p.output).unwrap();
            let to_meter = source.wire(&g, None, false);
            let reverse = sink.wire(&g, None, false);
            assert!(to_meter.targets(&g, &ports).contains(&sink.end));
            assert!(reverse.targets(&g, &ports).contains(&source.end));
            let next = to_meter.connected(&g, &sink.end).unwrap();
            assert_eq!(reverse.connected(&g, &source.end), Some(next));
        }
    }

    #[test]
    fn targets_exclude_notes_duplicates_and_cycles_in_both_directions() {
        let (mut app, mut g, gain) = fixture();
        let keys = g.add_node(NodeKind::Keyboard);
        let second = g.add_node(NodeKind::gain());
        let third = g.add_node(NodeKind::gain());
        g.connect(&Endpoint::new(&gain, "out"), &Endpoint::new(&second, "in"));
        g.connect(&Endpoint::new(&second, "out"), &Endpoint::new(&third, "in"));
        app.patch.positions = layout(&g, &app.desktop.routing, &app.patch.rects);
        let ports = app.cables_and_ports_layout(&g, &app.patch.positions);
        for (node, jack, reversed, blocked, free) in [
            (
                &third,
                "out",
                false,
                Endpoint::new(&gain, "in"),
                Endpoint::new(CALL, "in"),
            ),
            (
                &gain,
                "in",
                true,
                Endpoint::new(&third, "out"),
                Endpoint::new(MIC, "out"),
            ),
            (
                &gain,
                "out",
                false,
                Endpoint::new(&second, "in"),
                Endpoint::new(CALL, "in"),
            ),
        ] {
            let wire = Wire {
                from: Endpoint::new(node, jack),
                reversed,
                moved: None,
            };
            let targets = wire.targets(&g, &ports);
            assert!(!targets.contains(&blocked));
            assert!(!targets.contains(&Endpoint::new(&keys, "notes")));
            assert!(targets.contains(&free));
            assert!(wire.connected(&g, &blocked).is_none());
        }
    }

    #[test]
    fn ghost_placement_waits_for_click_and_snaps_only_when_compatible() {
        use super::super::spawn::Placement;
        let (mut app, mut g, id) = fixture();
        let node = g.remove_node(&id).unwrap();
        app.patch.graph = Some(g.clone());
        let pending = Placement {
            node,
            wire: None,
            on_cable: None,
            at: Pos2::ZERO,
            dragging: false,
        };
        let mut wrong = pending.clone();
        wrong.node.kind = NodeKind::Keyboard;
        let preview = wrong.preview(&g, Some("mic-call")).unwrap();
        assert_eq!(preview.links, g.links);
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1000., 660.))
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        let patch = &h.state().patch;
        let ports = h.state().cables_and_ports_layout(&g, &patch.positions);
        let (a, b) = Port::pair(&ports, g.link("mic-call").unwrap()).unwrap();
        let at = patch.to_screen * bezier_point(&bezier(a, b), 0.5);
        h.state_mut().patch.placing = Some(pending.clone());
        h.hover_at(at);
        h.run_steps(3);
        assert_eq!(h.state().patch.graph(), Some(&g));
        assert!(h.state().patch.rects.contains_key(&id));
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        assert!(h.state().patch.placing.is_none());
        assert_eq!(h.state().patch.graph(), Some(&g));
        h.state_mut().patch.placing = Some(pending);
        h.hover_at(at);
        h.run_steps(4);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
            h.run_steps(1);
        }
        h.run_steps(2);
        let graph = h.state().patch.graph().unwrap();
        assert_eq!(graph.link("mic-call").unwrap().to.node, id);
        assert!(graph.links_from(&id).any(|l| l.to.node == CALL));
        assert!(h.state().patch.placing.is_none());
    }

    #[test]
    fn dragging_a_new_module_past_the_canvas_edge_pans_and_lands_it_on_release() {
        use super::super::spawn::Placement;
        let (mut app, mut g, id) = fixture();
        let node = g.remove_node(&id).unwrap();
        app.patch.graph = Some(g.clone());
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1000., 660.))
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        let start = pos2(140., 140.);
        let end = pos2(1020., 420.);
        h.state_mut().patch.placing = Some(Placement {
            node,
            wire: None,
            on_cable: None,
            at: start,
            dragging: false,
        });
        h.hover_at(start);
        h.run_steps(3);
        assert!(h.state().patch.placing.is_some());
        let before = h.state().patch.view;
        h.hover_at(end);
        h.run_steps(2);
        assert!(h.state().patch.view.min.x > before.min.x);
        h.hover_at(start);
        h.run_steps(1);
        h.event(egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        h.run_steps(1);
        let before = h.state().patch.view;
        h.hover_at(end);
        h.run_steps(2);
        assert!(h.state().patch.view.min.x > before.min.x);
        let at_edge = h.state().patch.placing.as_ref().unwrap().at;
        h.event(egui::Event::PointerGone);
        h.run_steps(3);
        assert!(h.state().patch.placing.as_ref().unwrap().at.x >= at_edge.x);
        h.event(egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        h.run_steps(3);
        let patch = &h.state().patch;
        assert!(
            patch.placing.is_none(),
            "releasing far from the press still lands the module"
        );
        assert!(patch.graph().unwrap().node(&id).is_some());
        assert!(patch.selected.contains(&id));
    }

    #[test]
    fn a_cable_can_drop_on_a_module_body_and_return_to_its_original_jack() {
        let (mut app, mut g, id) = fixture();
        g.links.retain(|link| link.id != "board-call");
        app.patch.graph = Some(g.clone());
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1000., 660.))
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        let patch = &h.state().patch;
        let ports = h.state().cables_and_ports_layout(&g, &patch.positions);
        let link = g.link("mic-call").unwrap();
        let jack = Port::for_link(&ports, link, false).unwrap();
        let plug = patch.to_screen * (jack.center + jack.normal * PORT_R);
        let body = patch.to_screen * patch.rects[&id].center();
        let original = patch.to_screen * patch.rects[CALL].center();
        for target in [original, body] {
            h.hover_at(plug);
            h.run_steps(2);
            h.drag_at(plug);
            h.run_steps(1);
            h.hover_at(target);
            h.run_steps(2);
            let app = h.state();
            let wire = app.patch.wire.as_ref().expect("cable in hand");
            let targets = wire.targets(&g, &ports);
            assert!(targets.contains(&link.to));
            assert!(targets.contains(&Endpoint::new(&id, "in")));
            h.drop_at(target);
            h.run_steps(2);
            if target == original {
                assert_eq!(h.state().patch.graph(), Some(&g));
                assert!(!h.state().patch.can_undo());
            }
        }
        let next = h.state().patch.graph().unwrap();
        assert_eq!(next.link("mic-call").unwrap().to.node, id);
        assert!(h.state().patch.can_undo());
    }

    #[test]
    fn repeated_nudges_undo_as_one_step_then_redo_without_touching_the_graph() {
        let (app, graph, id) = fixture();
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1000., 660.))
            .with_step_dt(1. / 60.)
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        let start = h.state().patch.positions[&id];
        h.state_mut().patch.selected.insert(id.clone());
        for _ in 0..3 {
            h.key_press(egui::Key::ArrowRight);
            h.run_steps(1);
        }
        let end = start + vec2(30., 0.);
        assert_eq!(h.state().patch.positions[&id], end);
        h.run_steps(30);
        h.key_press(egui::Key::ArrowRight);
        h.run_steps(1);
        assert_eq!(h.state().patch.positions[&id], end + vec2(10., 0.));
        for (key, expected) in [
            (egui::Key::Z, end),
            (egui::Key::Z, start),
            (egui::Key::Y, end),
        ] {
            h.key_press_modifiers(egui::Modifiers::COMMAND, key);
            h.run_steps(2);
            assert_eq!(h.state().patch.positions[&id], expected);
            assert_eq!(h.state().patch.graph(), Some(&graph));
        }
    }

    #[test]
    fn clipboard_survives_cut_and_preserves_shape_and_values() {
        let (mut app, mut graph, id) = fixture();
        graph.node_mut(&id).unwrap().kind.set_gain_db(-8.);
        app.patch.graph = Some(graph.clone());
        app.patch.selected.insert(id.clone());
        app.desktop.widths.insert(id.clone(), 320.);
        app.patch.collapsed.insert(id.clone());
        let clip = app.selection(&graph, &app.patch.positions).unwrap();
        app.delete_selection(&graph);
        assert!(app.patch.graph().unwrap().node(&id).is_none());
        app.paste_selection(&clip);
        let new = app.patch.selected.first().unwrap();
        assert_eq!(
            app.patch.graph().unwrap().node(new).unwrap().kind.gain_db(),
            Some(-8.)
        );
        assert_eq!(app.desktop.widths[new], 320.);
        assert!(app.patch.collapsed.contains(new));
    }

    #[test]
    fn insertion_follows_the_card_or_cursor_across_vertical_and_diagonal_cables() {
        for end in [
            pos2(40., 720.),
            pos2(700., 530.),
            pos2(-620., 530.),
            pos2(40., -640.),
        ] {
            let (mut app, mut g, id) = fixture();
            g.links.retain(|l| l.id == "mic-call");
            app.patch.positions.insert(CALL.into(), end);
            let ports = app.cables_and_ports_layout(&g, &app.patch.positions);
            let (a, b) = Port::pair(&ports, g.link("mic-call").unwrap()).unwrap();
            let pt = bezier_point(&bezier(a, b), 0.47);
            for zoom in [0.25, 1., 2.] {
                let rect = Rect::from_center_size(pt + vec2(35., 4.), vec2(170., 108.));
                let area = InsertArea::new(rect, rect.left_top(), zoom);
                let candidate = snap_route(&g, &ports, &id, area).unwrap();
                assert_eq!(candidate.link("mic-call").unwrap().to.node, id);
                assert!(candidate.links_from(&id).any(|l| l.to.node == CALL));
                assert!(snap_route(&candidate, &ports, &id, area).is_none());
                let shifted = rect.translate(vec2(140., 60.));
                let by_pointer = InsertArea::new(shifted, pt + vec2(4., 0.), zoom);
                assert!(snap_route(&g, &ports, &id, by_pointer).is_some());
                let away = Rect::from_center_size(pos2(900., -800.), rect.size());
                assert!(
                    snap_route(&g, &ports, &id, InsertArea::new(away, away.center(), zoom))
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn pointer_selects_one_branch_under_a_large_card_and_excludes_notes() {
        let (app, g, id) = fixture();
        let mut ports = app.cables_and_ports_layout(&g, &app.patch.positions);
        let (a, b) = Port::pair(&ports, g.link("mic-call").unwrap()).unwrap();
        let at = bezier_point(&bezier(a, b), 0.45);
        let area = InsertArea::new(
            Rect::from_center_size(at + vec2(0., 58.), vec2(260., 210.)),
            at,
            1.,
        );
        assert_eq!(insertion_link(&g, &ports, area), Some("mic-call"));
        for p in &mut ports {
            p.notes = true;
        }
        assert!(insertion_link(&g, &ports, area).is_none());
        assert!(snap_route(&g, &ports, &id, area).is_none());
    }

    #[test]
    fn bridge_two_nearby_open_jacks() {
        let (app, mut g, id) = fixture();
        g.links.retain(|l| l.to.node != CALL);
        let mut positions = app.patch.positions.clone();
        positions.insert(id.clone(), pos2(250., 40.));
        positions.insert(CALL.into(), pos2(430., 40.));
        let ports = app.cables_and_ports_layout(&g, &positions);
        let area = InsertArea::new(
            Rect::from_min_size(positions[&id], vec2(170., 100.)),
            positions[&id],
            1.,
        );
        let next = snap_route(&g, &ports, &id, area).unwrap();
        assert!(next.links_from(MIC).any(|l| l.to.node == id));
        assert!(next.links_from(&id).any(|l| l.to.node == CALL));
    }
    #[test]
    fn primary_drag_previews_then_inserts_on_release() {
        let (mut app, _, id) = fixture();
        app.desktop
            .routing
            .insert(id.clone(), NodePos { x: 342., y: 236. });
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1000., 660.))
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        let patch = &h.state().patch;
        let transform = patch.to_screen;
        let start = transform * (patch.rects[&id].min + vec2(70., 13.));
        let initial = patch.positions.clone();
        let end = start + vec2(0., initial[MIC].y - initial[&id].y) * transform.scaling;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        h.event(egui::Event::PointerMoved(start));
        h.run_steps(2);
        h.event(button(start, true));
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(start.lerp(end, 0.4)));
        h.run_steps(2);
        h.event(egui::Event::PointerMoved(end));
        h.run_steps(2);
        let app = h.state();
        let g = app.patch.graph().unwrap();
        assert_eq!(app.patch.moving.as_ref(), Some(&id));
        let proposed = app.patch.snap_graph.clone().unwrap();
        assert_eq!(proposed.link("mic-call").unwrap().to.node, id);
        assert_eq!(g.link("mic-call").unwrap().to.node, CALL);
        h.event(button(end, false));
        h.run_steps(3);
        let patch = &h.state().patch;
        assert!(patch.moving.is_none());
        assert_eq!(patch.graph(), Some(&proposed));
        for (other, position) in &initial {
            if other != &id {
                assert_eq!(patch.positions[other], *position);
            }
        }
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(2);
        let patch = &h.state().patch;
        assert_eq!(patch.positions[&id], initial[&id]);
        assert_eq!(
            patch.graph().unwrap().link("mic-call").unwrap().to.node,
            CALL
        );
    }

    #[test]
    fn vertical_drag_previews_top_and_bottom_jacks_before_committing() {
        let (mut app, mut graph, id) = fixture();
        graph.links.retain(|l| l.id == "mic-call");
        app.patch.graph = Some(graph.clone());
        for (key, x, y) in [
            (MIC, 40., 40.),
            (CALL, 40., 630.),
            ("board", 660., 40.),
            ("headphones", 660., 480.),
            (id.as_str(), 340., 250.),
        ] {
            app.desktop.routing.insert(key.to_owned(), NodePos { x, y });
        }
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1050., 840.))
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        let patch = &h.state().patch;
        let start = patch.to_screen * (patch.rects[&id].min + vec2(70., 13.));
        let end = patch.to_screen * pos2(140., 350.);
        h.hover_at(start);
        h.run_steps(2);
        h.drag_at(start);
        h.run_steps(1);
        h.hover_at(start.lerp(end, 0.45));
        h.run_steps(2);
        h.hover_at(end);
        h.run_steps(3);
        let app = h.state();
        let expected = app.patch.snap_graph.clone().expect("vertical snap");
        let ports = app.cables_and_ports_layout(&expected, &app.patch.positions);
        let input = Port::for_link(&ports, expected.link("mic-call").unwrap(), false).unwrap();
        let output =
            Port::for_link(&ports, expected.links_from(&id).next().unwrap(), true).unwrap();
        assert_eq!(input.normal, -Vec2::Y);
        assert_eq!(output.normal, Vec2::Y);
        assert_eq!(app.patch.graph(), Some(&graph));
        h.drop_at(end);
        h.run_steps(2);
        assert_eq!(h.state().patch.graph(), Some(&expected));
    }

    #[test]
    fn middle_pan_over_a_title_and_slider_does_not_edit() {
        let (app, g, _) = fixture();
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1000., 660.))
            .build_ui_state(|ui, app: &mut MicoApp| app.patch_view(ui), app);
        h.run_steps(4);
        for y in [13., 74.] {
            let patch = &h.state().patch;
            let start = patch.to_screen * (patch.rects[MIC].min + vec2(85., y));
            let delta = vec2(65., 28.);
            let expected = patch.view.min - delta / patch.to_screen.scaling;
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Middle,
                pressed,
                modifiers: Default::default(),
            };
            h.event(egui::Event::PointerMoved(start));
            h.run_steps(1);
            h.event(button(start, true));
            h.run_steps(1);
            h.event(egui::Event::PointerMoved(start + delta));
            h.run_steps(1);
            assert_eq!(
                h.output().platform_output.cursor_icon,
                egui::CursorIcon::Grabbing
            );
            h.event(button(start + delta, false));
            h.run_steps(2);
            assert!(h.state().patch.view.min.distance(expected) < 0.1);
            assert_eq!(h.state().patch.graph(), Some(&g));
            assert!(h.state().desktop.routing.is_empty());
        }
    }
}
