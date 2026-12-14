//! The Patch canvas: pan (middle mouse, Space + drag or scroll), zoom (Ctrl + scroll or
//! pinch, around the pointer), lasso and Shift-click selection, modules moved by their title
//! bar (dropping an unconnected one on a cable inserts it), cables dragged from port to port
//! (or onto empty space, which opens the add menu), and the keyboard: arrows move the
//! selection, Delete, Ctrl+D, Ctrl+Z / Ctrl+Shift+Z, Home to see everything, and typing to
//! add a module.

use std::collections::HashMap;

use egui::emath::TSTransform;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use mico_graph::{Endpoint, Graph, NodeKind};

use super::{PORT_STEP, Spawn, Wire, layout, port_offset, width_of};
use crate::app::MicoApp;
use crate::desktop::NodePos;
use crate::theme;

// Keep plugin state local. The OS clipboard holds only a marker, so pasting
// normal text never resurrects a selection or imports arbitrary plugin data.
const NODE_MARKER: &str = "Mico patch selection";
pub(super) struct Selection {
    graph: Graph,
    layout: HashMap<String, (Pos2, Option<f32>, Option<f32>, bool)>,
    offset: Vec2,
}

/// A port drawn this frame: where it is and which way it faces.
#[derive(Debug, Clone)]
struct Port {
    end: Endpoint,
    output: bool,
    center: Pos2,
    kind: mico_graph::Group,
    /// Carries notes (to an instrument) rather than sound.
    notes: bool,
}

const PORT_R: f32 = 5.0;

fn bezier(a: Pos2, b: Pos2) -> [Pos2; 4] {
    let dx = ((b.x - a.x).abs() * 0.5).max(40.0);
    [a, a + vec2(dx, 0.0), b - vec2(dx, 0.0), b]
}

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

        let response = scene.show(ui, &mut view, |ui| {
            to_screen = ui
                .ctx()
                .layer_transform_to_global(ui.layer_id())
                .unwrap_or_default();
            if panning {
                ui.disable();
                ui.set_opacity(1.);
            }
            self.paint_grid(ui);
            ports = self.cables_and_ports_layout(&graph, &positions);
            let hover = ui
                .input(|i| i.pointer.hover_pos())
                .map(|p| to_screen.inverse() * p)
                .filter(|c| !self.patch.rects.values().any(|r| r.contains(*c)));
            self.patch.hover_cable = hover
                .filter(|_| self.patch.wire.is_none() && self.patch.lasso.is_none())
                .and_then(|c| self.cable_near(&graph, &ports, c, to_screen.scaling));
            if self.patch.hover_cable.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let snap = self
                .patch
                .moving
                .as_deref()
                .and_then(|id| snap_route(&graph, &ports, id, to_screen.scaling));
            self.draw_links(ui, &graph, &ports, &[], snap.as_ref().and_then(|s| s.split));
            if let Some(route) = &snap {
                route.preview(ui, to_screen.scaling);
            }
            self.paint_mod_links(ui, &graph);
            for node in &graph.nodes {
                if let Some(p) = positions.get(&node.id) {
                    self.module(ui, &graph, node, *p);
                    self.port_widgets(ui, &graph, node, &ports);
                }
            }
            if let Some(route) = &snap {
                route.mark(ui, to_screen.scaling);
            }
            self.paint_hint(ui);

            self.selected_cable_controls(ui, &graph, &ports);
            if !panning
                && self.patch.spawn.is_none()
                && self.patch.moving.is_none()
                && let Some(id) = self
                    .patch
                    .hover_cable
                    .clone()
                    .or_else(|| self.patch.cable.clone())
                && let Some(l) = graph.link(&id)
                && l.to.port != "notes"
                && let Some(a) = ports.iter().find(|p| p.output && p.end == l.from)
                && let Some(b) = ports.iter().find(|p| !p.output && p.end == l.to)
            {
                let mid = bezier_point(&bezier(a.center, b.center), 0.5);
                let pos = if self.patch.cable.as_ref() == Some(&id) {
                    mid - vec2(0., 37.)
                } else {
                    mid
                };
                let rect = Rect::from_center_size(
                    pos,
                    Vec2::splat(26. / to_screen.scaling.clamp(0.5, 1.)),
                );
                if !self.patch.rects.values().any(|r| r.intersects(rect)) {
                    let plus = ui.put(
                        rect,
                        egui::Button::new(
                            egui::RichText::new("+").size(18.).color(theme::ON_ACCENT),
                        )
                        .corner_radius(30)
                        .fill(theme::accent()),
                    );
                    if plus.on_hover_text("Insert module on this cable").clicked() {
                        let mut spawn = Spawn::new(mid, to_screen * pos);
                        spawn.on_cable = Some(id);
                        self.open_spawn(spawn);
                    }
                }
            }
            self.paint_wire(ui, &ports);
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
            if let Some(p) = pointer {
                let c = to_canvas * p;
                match ports.iter().rev().find(|q| {
                    q.center.distance(c) < PORT_R * 2.5
                        && !self.port_covered(&graph, q, c)
                        && !self.port_covered(&graph, q, q.center)
                }) {
                    Some(target) => self.connect_ports(&wire, target.end.clone(), target.output),
                    None if canvas_rect.contains(p) => {
                        let mut spawn = Spawn::new(c, p);
                        spawn.wire = Some(wire);
                        self.open_spawn(spawn);
                    }
                    None => {}
                }
            }
            self.patch.wire = None;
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

    /// A map of the whole patch in the corner, shown while some module is out of view.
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
        if modules.iter().all(|(r, _)| view.contains_rect(*r)) {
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
            canvas.right_bottom() - size - vec2(12.0, 12.0),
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

    fn cables_and_ports_layout(
        &self,
        graph: &Graph,
        positions: &HashMap<String, Pos2>,
    ) -> Vec<Port> {
        let mut out = Vec::new();
        for n in &graph.nodes {
            let Some(at) = positions.get(&n.id) else {
                continue;
            };
            let w = width_of(&self.desktop.widths, n);
            for (ports, output) in [(n.kind.inputs(), false), (n.kind.outputs(), true)] {
                for p in ports {
                    let off = port_offset(&n.kind, p.name, output, w).unwrap_or_default();
                    out.push(Port {
                        end: Endpoint::new(&n.id, p.name),
                        output,
                        center: *at + off,
                        kind: n.kind.group(),
                        notes: p.channels == 0,
                    });
                }
            }
        }
        out
    }

    /// The cable nearest to canvas point `c`, within [`CABLE_PICK`] screen points.
    fn cable_near(&self, graph: &Graph, ports: &[Port], c: Pos2, zoom: f32) -> Option<String> {
        let reach = CABLE_PICK / zoom.max(0.05);
        graph
            .links
            .iter()
            .filter_map(|l| {
                let a = ports.iter().find(|p| p.output && p.end == l.from)?;
                let b = ports.iter().find(|p| !p.output && p.end == l.to)?;
                let d = distance_to_bezier(&bezier(a.center, b.center), c);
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
                self.port_widgets(ui, graph, node, &ports);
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
            let (Some(a), Some(b)) = (
                ports.iter().find(|p| p.output && p.end == l.from),
                ports.iter().find(|p| !p.output && p.end == l.to),
            ) else {
                continue;
            };
            // what the cable carries: the source's level after the cable's gain
            let level = self
                .port_level(graph, &l.from, true)
                .map_or(-90.0, |m| m.rms)
                + l.gain_db;
            let lively = if level.is_finite() {
                ((level + 60.0) / 60.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let selected = self.patch.cable.as_deref() == Some(&l.id);
            let hovered = self.patch.hover_cable.as_deref() == Some(&l.id);
            let base = crate::theme::Category::from(a.kind).color();
            let color = if selected {
                theme::FOCUS
            } else if !l.gain_db.is_finite() {
                theme::DIM.gamma_multiply(0.5)
            } else {
                theme::mix(theme::mix(theme::CANVAS, base, 0.55), base, lively)
            };
            let width = if selected {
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
            let mut pts = bezier(a.center, b.center);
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
                let color = if selected { theme::FOCUS } else { base };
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

    /// The port circles: drag (or click, then click another port) to connect.
    fn port_widgets(
        &mut self,
        ui: &mut Ui,
        graph: &Graph,
        node: &mico_graph::Node,
        ports: &[Port],
    ) {
        for p in ports.iter().filter(|p| p.end.node == node.id) {
            if self.port_covered(graph, p, p.center) {
                continue;
            }
            let rect = Rect::from_center_size(p.center, Vec2::splat(PORT_R * 3.0));
            let id = ui.scope_id().with(("port", &p.end, p.output));
            let r = ui.interact(rect, id, Sense::click_and_drag());
            let name = port_name(&self.title(node), &p.end.port, p.output);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            let color = theme::node_color(&node.kind);
            let wired = graph.links.iter().any(|l| {
                if p.output {
                    l.from == p.end
                } else {
                    l.to == p.end
                }
            });
            let active = self.patch.wire.as_ref().is_some_and(|w| w.from == p.end);
            let painter = ui.painter();
            let fill = if wired || active { color } else { theme::CARD };
            let stroke = Stroke::new(if r.hovered() || active { 2.0 } else { 1.2 }, color);
            if p.notes {
                // notes ports are square
                let sq = Rect::from_center_size(p.center, Vec2::splat(PORT_R * 2.0));
                painter.rect_filled(sq, 1.0, fill);
                painter.rect_stroke(sq, 1.0, stroke, egui::StrokeKind::Middle);
            } else {
                painter.circle_filled(p.center, PORT_R + 2., theme::BG);
                painter.circle_filled(p.center, PORT_R - 2., fill);
                painter.circle_stroke(p.center, PORT_R, stroke);
            }
            if r.hovered() {
                let side = if p.output {
                    egui::Align2::LEFT_CENTER
                } else {
                    egui::Align2::RIGHT_CENTER
                };
                let dx = if p.output { 9.0 } else { -9.0 };
                painter.text(
                    p.center + vec2(dx, 0.0),
                    side,
                    &p.end.port,
                    egui::FontId::proportional(10.0),
                    theme::DIM,
                );
            }
            if r.drag_started() {
                self.patch.wire = Some(Wire {
                    from: p.end.clone(),
                    reversed: !p.output,
                });
                self.patch.wire_dragging = true;
            }
            if r.clicked() {
                match self.patch.wire.clone() {
                    Some(w) if w.from != p.end => {
                        self.connect_ports(&w, p.end.clone(), p.output);
                        self.patch.wire = None;
                    }
                    Some(_) => self.patch.wire = None,
                    None => {
                        self.patch.wire = Some(Wire {
                            from: p.end.clone(),
                            reversed: !p.output,
                        })
                    }
                }
            }
            if r.secondary_clicked() {
                // disconnect everything at this port
                let end = p.end.clone();
                let output = p.output;
                if let Some(req) = self.patch.edit(|g| {
                    g.links
                        .retain(|l| if output { l.from != end } else { l.to != end })
                }) {
                    self.link.send(req);
                }
            }
        }
    }

    /// Connects the dragged wire to `target` when it is an end of the other kind.
    fn connect_ports(&mut self, wire: &Wire, target: Endpoint, target_is_output: bool) {
        let (from, to) = match (wire.reversed, target_is_output) {
            (false, false) => (wire.from.clone(), target),
            (true, true) => (target, wire.from.clone()),
            _ => return,
        };
        if from.node == to.node {
            return;
        }
        if let Some(req) = self.patch.edit(|g| {
            g.connect(&from, &to);
            // a loop, or notes into a sound input (or the other way): refuse it here instead
            // of in the daemon
            let mismatch = mico_graph::validate(g)
                .iter()
                .any(|p| p.code == mico_graph::ProblemCode::ChannelMismatch);
            if g.order().is_err() || mismatch {
                g.links.retain(|l| !(l.from == from && l.to == to));
            }
        }) {
            self.link.send(req);
        }
    }

    fn paint_wire(&self, ui: &Ui, ports: &[Port]) {
        let Some(w) = &self.patch.wire else { return };
        let Some(start) = ports
            .iter()
            .find(|p| p.end == w.from && p.output != w.reversed)
        else {
            return;
        };
        let Some(pointer) = ui.ctx().pointer_latest_pos() else {
            return;
        };
        let to_canvas = ui
            .ctx()
            .layer_transform_to_global(ui.layer_id())
            .unwrap_or_default()
            .inverse();
        let end = to_canvas * pointer;
        let (a, b) = if w.reversed {
            (end, start.center)
        } else {
            (start.center, end)
        };
        ui.painter()
            .add(egui::epaint::CubicBezierShape::from_points_stroke(
                bezier(a, b),
                false,
                Color32::TRANSPARENT,
                Stroke::new(2.0, theme::FOCUS),
            ));
    }

    /// A selected cable shows its gain at its middle (drag it; release applies) and can be
    /// removed with Delete or the × next to it.
    fn selected_cable_controls(&mut self, ui: &mut Ui, graph: &Graph, ports: &[Port]) {
        let Some(id) = self.patch.cable.clone() else {
            return;
        };
        let Some(l) = graph.link(&id) else { return };
        let (Some(a), Some(b)) = (
            ports.iter().find(|p| p.output && p.end == l.from),
            ports.iter().find(|p| !p.output && p.end == l.to),
        ) else {
            return;
        };
        let mid = bezier_point(&bezier(a.center, b.center), 0.5);
        let rect = Rect::from_center_size(mid, vec2(168.0, 36.0));
        let mut gain = l.gain_db;
        ui.scope_builder(
            UiBuilder::new().max_rect(rect).id_salt(("cable", &id)),
            |ui| {
                egui::Frame::new()
                    .fill(theme::CARD)
                    .stroke(Stroke::new(1.0, theme::FOCUS))
                    .corner_radius(theme::RADIUS)
                    .inner_margin(3)
                    .show(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 28.;
                        ui.horizontal(|ui| {
                            ui.set_width(160.0);
                            ui.spacing_mut().item_spacing.x = 4.;
                            let r = ui
                                .allocate_ui(vec2(128., 28.), |ui| {
                                    crate::widgets::ValueBar::db(
                                        "Cable gain",
                                        &mut gain,
                                        -60.0,
                                        24.0,
                                    )
                                    .show(ui)
                                })
                                .inner;
                            if r.drag_started() || (r.changed() && !r.dragged()) {
                                self.patch.cable_drag_base = self.patch.graph().cloned();
                            }
                            if r.changed() {
                                let id = id.clone();
                                self.patch.preview(|g| {
                                    if let Some(l) = g.link_mut(&id) {
                                        l.gain_db = gain;
                                    }
                                });
                            }
                            if (r.drag_stopped() || (r.changed() && !r.dragged()))
                                && let Some(before) = self.patch.cable_drag_base.take()
                                && let Some(req) = self.patch.commit(before)
                            {
                                self.link.send(req);
                            }
                            if crate::icons::Icon::Trash
                                .button(ui, "Remove cable")
                                .clicked()
                                && let Some(req) =
                                    self.patch.edit(|g| g.links.retain(|x| x.id != id))
                            {
                                self.link.send(req);
                                self.patch.cable = None;
                            }
                        });
                    });
            },
        );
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
            self.move_modules(&first, nudge, positions);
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
            for r in self.patch.step(undo) {
                self.link.send(r);
            }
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
            if let Some(req) = self.patch.edit(|g| g.links.retain(|l| l.id != id)) {
                self.link.send(req);
            }
            return;
        }
        let ids: Vec<String> = self
            .patch
            .selected
            .iter()
            .filter(|id| {
                graph
                    .node(id)
                    .is_some_and(|n| !matches!(n.kind, NodeKind::MicoMic { .. }))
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
                (
                    positions.get(id).copied().unwrap_or_default(),
                    self.desktop.widths.get(id).copied(),
                    self.desktop.heights.get(id).copied(),
                    self.patch.collapsed.contains(id),
                ),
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
            let (p, width, height, collapsed) = selection.layout[old];
            let p = p + selection.offset;
            self.desktop
                .routing
                .insert(new.clone(), NodePos { x: p.x, y: p.y });
            for (sizes, size) in [
                (&mut self.desktop.widths, width),
                (&mut self.desktop.heights, height),
            ] {
                sizes.remove(new);
                if let Some(size) = size {
                    sizes.insert(new.clone(), size);
                }
            }
            if collapsed {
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
    pub(crate) fn move_modules(
        &mut self,
        id: &str,
        delta: Vec2,
        positions: &HashMap<String, Pos2>,
    ) {
        let ids: Vec<String> = if self.patch.selected.contains(id) {
            self.patch.selected.iter().cloned().collect()
        } else {
            vec![id.to_string()]
        };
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
            at.x += delta.x;
            at.y += delta.y;
            self.desktop.routing.insert(id, at);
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
        let ports = self.cables_and_ports_layout(graph, &self.patch.positions);
        let Some(route) = snap_route(graph, &ports, id, self.patch.to_screen.scaling) else {
            return;
        };
        let Some(after) = route.connected(graph) else {
            return;
        };
        self.pin_layout();
        self.save_desktop();
        if let Some(req) = self.patch.edit(|g| *g = after) {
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

/// The two proposed cables, in signal order. Never join unrelated crossing
/// cables just because one happens to pass under each jack.
struct Snap<'a> {
    source: &'a Port,
    input: &'a Port,
    output: &'a Port,
    destination: &'a Port,
    split: Option<&'a str>,
}

impl Snap<'_> {
    fn connected(&self, graph: &Graph) -> Option<Graph> {
        let mut next = graph.clone();
        if let Some(id) = self.split {
            // Preserve the original link's id and gain where it enters the processor.
            next.link_mut(id)?.to = self.input.end.clone();
        } else {
            next.connect(&self.source.end, &self.input.end);
        }
        next.connect(&self.output.end, &self.destination.end);
        mico_graph::validate(&next).is_empty().then_some(next)
    }
    fn preview(&self, ui: &Ui, zoom: f32) {
        for (a, b) in [(self.source, self.input), (self.output, self.destination)] {
            for (width, color) in [(9., theme::FOCUS.gamma_multiply(0.26)), (3., theme::FOCUS)] {
                ui.painter()
                    .add(egui::epaint::CubicBezierShape::from_points_stroke(
                        bezier(a.center, b.center),
                        false,
                        Color32::TRANSPARENT,
                        Stroke::new(width / zoom, color),
                    ));
            }
        }
    }
    fn mark(&self, ui: &Ui, zoom: f32) {
        let painter = ui.painter();
        for p in [self.input, self.output] {
            painter.circle_stroke(
                p.center,
                PORT_R + 5. / zoom,
                Stroke::new(2. / zoom, theme::FOCUS),
            );
        }
        let at = self.input.center.lerp(self.output.center, 0.5)
            - vec2(0., super::PORT_TOP + 18. / zoom);
        let label = if self.split.is_some() {
            "Release to insert"
        } else {
            "Release to connect"
        };
        let rect = Rect::from_center_size(at, vec2(136., 23.) / zoom);
        painter.rect_filled(rect, 4., theme::FOCUS);
        painter.text(
            at,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(13. / zoom),
            theme::ON_ACCENT,
        );
    }
}

fn snap_route<'a>(g: &'a Graph, ports: &'a [Port], id: &str, zoom: f32) -> Option<Snap<'a>> {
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
    let radius = 18. / zoom.max(0.25);
    let split = g
        .links
        .iter()
        .filter_map(|link| {
            let source = ports
                .iter()
                .find(|p| p.output && !p.notes && p.end == link.from)?;
            let destination = ports
                .iter()
                .find(|p| !p.output && !p.notes && p.end == link.to)?;
            let curve = bezier(source.center, destination.center);
            let left = distance_to_bezier(&curve, input.center);
            let right = distance_to_bezier(&curve, output.center);
            (left.max(right) <= radius).then_some((
                left + right,
                Snap {
                    source,
                    input,
                    output,
                    destination,
                    split: Some(&link.id),
                },
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, route)| route);
    let route = split.or_else(|| {
        // Also bridge two facing jacks. Never displace an existing input.
        let nearest = |jack: &Port| {
            ports
                .iter()
                .filter(|p| {
                    p.end.node != id
                        && !p.notes
                        && p.output != jack.output
                        && (p.output || !g.links.iter().any(|l| l.to == p.end))
                })
                .filter(|p| p.center.distance(jack.center) <= radius)
                .min_by(|a, b| {
                    a.center
                        .distance_sq(jack.center)
                        .total_cmp(&b.center.distance_sq(jack.center))
                })
        };
        Some(Snap {
            source: nearest(input)?,
            input,
            output,
            destination: nearest(output)?,
            split: None,
        })
    })?;
    route.connected(g).map(|_| route)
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
        graph.link_mut("mic-call").unwrap().gain_db = -4.;
        app.patch.graph = Some(graph.clone());
        app.patch.positions = layout(&graph, &app.desktop.routing, &app.patch.rects);
        app.patch.positions.insert(id.clone(), pos2(344., 40.));
        (app, graph, id)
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
    fn both_audio_jacks_must_be_in_reach_and_snap_keeps_positions_and_gain() {
        let (mut app, g, id) = fixture();
        let mut ports = app.cables_and_ports_layout(&g, &app.patch.positions);
        assert_eq!(
            snap_route(&g, &ports, &id, 1.).unwrap().split,
            Some("mic-call")
        );
        let out = ports
            .iter()
            .position(|p| p.end.node == id && p.output)
            .unwrap();
        ports[out].center.y += 22.;
        assert!(snap_route(&g, &ports, &id, 1.).is_none());
        assert!(snap_route(&g, &ports, &id, 0.5).is_some());
        ports[out].notes = true;
        assert!(snap_route(&g, &ports, &id, 0.5).is_none());
        app.drop_on_cable(&g, &id);
        let next = app.patch.graph().unwrap();
        assert_eq!(next.link("mic-call").unwrap().gain_db, -4.);
        assert_eq!(next.link("mic-call").unwrap().to.node, id);
        assert!(next.links_from(&id).any(|l| l.to.node == CALL));
        assert_eq!(
            layout(next, &app.desktop.routing, &app.patch.rects),
            app.patch.positions
        );
        assert!(snap_route(next, &ports, &id, 1.).is_none());
    }
    #[test]
    fn bridge_two_nearby_open_jacks() {
        let (app, mut g, id) = fixture();
        g.links.retain(|l| l.to.node != CALL);
        let mut positions = app.patch.positions.clone();
        positions.insert(id.clone(), pos2(250., 40.));
        positions.insert(CALL.into(), pos2(430., 40.));
        let ports = app.cables_and_ports_layout(&g, &positions);
        let route = snap_route(&g, &ports, &id, 1.).unwrap();
        assert!(route.split.is_none());
        let next = route.connected(&g).unwrap();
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
        let ports = app.cables_and_ports_layout(g, &app.patch.positions);
        assert_eq!(app.patch.moving.as_ref(), Some(&id));
        assert_eq!(
            snap_route(g, &ports, &id, transform.scaling).unwrap().split,
            Some("mic-call")
        );
        assert_eq!(g.link("mic-call").unwrap().to.node, CALL);
        h.event(button(end, false));
        h.run_steps(3);
        let patch = &h.state().patch;
        assert!(patch.moving.is_none());
        assert_eq!(patch.graph().unwrap().link("mic-call").unwrap().to.node, id);
        for (other, position) in initial {
            if other != id {
                assert_eq!(patch.positions[&other], position);
            }
        }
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
