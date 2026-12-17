//! The Patch: the canvas where the whole signal flow is edited (ADR 0002).
//!
//! Every edit applies immediately. Structural edits (nodes and cables) send the
//! whole graph with `apply_graph`; live settings (on/off, levels, pan, names, notes) send
//! `set_node`. Both go onto one undo history. The canvas shows the graph optimistically:
//! the daemon's reply (or a refusal, which reloads its graph) settles it.

mod canvas;
mod keyboard;
mod modulators;
mod modules;
mod spawn;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use egui::{Pos2, Rect, pos2, vec2};
use mico_graph::{Endpoint, Graph, Link, Node, NodeKind};
use mico_ipc::{GraphInfo, NodePatch, Request};

pub(crate) use spawn::Spawn;

use crate::desktop::NodePos;

/// Undo steps kept.
const HISTORY: usize = 100;
const NUDGE_DEBOUNCE: f64 = 0.35;

struct HistoryEntry {
    graph: Option<Graph>,
    positions: BTreeMap<String, NodePos>,
}

#[derive(Clone, Copy)]
enum MoveGesture {
    Drag,
    Nudge(f64),
}
/// All cards have resizable edges. Compact adders are drawn as circles.
pub(crate) fn resizable(kind: &NodeKind) -> bool {
    !is_element(kind)
}

/// Narrowest and widest a resized module can be.
pub(crate) const WIDTH_RANGE: (f32, f32) = (160.0, 640.0);

/// The width of module `node`: as resized, or its kind's.
pub(crate) fn width_of(
    widths: &std::collections::BTreeMap<String, f32>,
    node: &mico_graph::Node,
) -> f32 {
    widths
        .get(&node.id)
        .copied()
        .filter(|_| resizable(&node.kind))
        .map_or_else(
            || module_width(&node.kind),
            |w| w.clamp(min_width(&node.kind), WIDTH_RANGE.1),
        )
}

pub(crate) fn min_width(kind: &NodeKind) -> f32 {
    match kind {
        NodeKind::Plugin { plugin, .. } if plugin == "clap:site.paoloose.apps.mico.voice" => 276.,
        NodeKind::Meter { .. } => 260.0,
        NodeKind::Note { .. } | NodeKind::Plugin { .. } | NodeKind::Vocoder { .. } => WIDTH_RANGE.0,
        NodeKind::Microphone { .. }
        | NodeKind::Soundboard { .. }
        | NodeKind::Player { .. }
        | NodeKind::Application { .. }
        | NodeKind::Mix
        | NodeKind::Add
        | NodeKind::Gain { .. }
        | NodeKind::Pan { .. }
        | NodeKind::Keyboard
        | NodeKind::Lfo { .. }
        | NodeKind::Follower { .. }
        | NodeKind::MicoMic { .. }
        | NodeKind::Output { .. } => module_width(kind),
    }
}

/// Elements: small special-purpose nodes drawn as a shape instead of a module (the Adder).
pub(crate) fn is_element(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Add)
}

/// Diameter of an element.
pub(crate) const ELEMENT: f32 = 30.0;

pub(crate) fn module_width(kind: &NodeKind) -> f32 {
    match kind {
        NodeKind::Add => ELEMENT,
        // Mico Delay has one control: no need for a wide module
        NodeKind::Plugin { plugin, .. } if plugin.ends_with("mico.delay") => 180.0,
        NodeKind::Plugin { plugin, .. } if plugin == "clap:site.paoloose.apps.mico.voice" => 292.,
        NodeKind::Plugin { .. } => 250.0,
        NodeKind::Vocoder { .. } => 220.0,
        // room for the queue's names
        NodeKind::Soundboard { .. } | NodeKind::Player { .. } => 260.0,
        NodeKind::Note { .. } => 200.0,
        NodeKind::Gain { .. } | NodeKind::Pan { .. } => 170.0,
        NodeKind::Meter { .. } => 260.0,
        NodeKind::Lfo { .. } | NodeKind::Follower { .. } => 250.0,
        NodeKind::Microphone { .. }
        | NodeKind::Application { .. }
        | NodeKind::Mix
        | NodeKind::Keyboard
        | NodeKind::MicoMic { .. }
        | NodeKind::Output { .. } => 200.0,
    }
}
/// Height of a module's title bar.
pub(crate) const TITLE_H: f32 = 28.0;
/// First port row below the title, then one row every `PORT_STEP`.
pub(crate) const PORT_TOP: f32 = TITLE_H + 12.0;
pub(crate) const PORT_STEP: f32 = 18.0;

/// What the Patch shows and how it is being edited.
pub(crate) struct Patch {
    /// The daemon's last word.
    pub(crate) live: Option<GraphInfo>,
    /// What the canvas shows: `live`, or an edit on its way to the daemon.
    pub(crate) graph: Option<Graph>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    move_gesture: Option<MoveGesture>,
    meter_warning_dismissed: bool,
    /// An `apply_graph` is waiting for its reply.
    pub(crate) applying: bool,
    /// A structural edit made while another was applying: sent when it lands.
    queued: bool,
    /// The daemon graph the edits in `graph` start from. When the daemon has moved on
    /// (another client changed the patch), our edits are made again on top of its graph
    /// before they are sent (see [`rebase`]).
    base: Option<Graph>,
    /// Our edit was refused because the patch changed: rebase and send it again when the
    /// daemon's graph arrives. Counts the tries.
    retry: Option<u8>,
    clipboard: Option<canvas::Selection>,
    pub(crate) selected: BTreeSet<String>,
    pub(crate) cable: Option<String>,
    /// The cable under the pointer (a click there selects it).
    pub(crate) hover_cable: Option<String>,
    /// The module a picker is about to choose (ringed on the canvas this frame), and the
    /// control (highlighted in its plugin from the next frame).
    pub(crate) hint: Option<String>,
    pub(crate) hint_param: Option<(String, String)>,
    pub(crate) hint_param_shown: Option<(String, String)>,
    /// The visible part of the canvas (canvas coordinates).
    pub(crate) view: Rect,
    /// A cable being dragged out of a port.
    pub(crate) wire: Option<Wire>,
    /// Most recently hovered branch at each jack, for moving one of several tips.
    recent_branches: HashMap<Endpoint, String>,
    /// Stable canvas anchor and hover area of the two inline cable actions.
    cable_tools: Option<(String, Pos2, Rect)>,
    /// A prospective module. The daemon sees nothing until placement is confirmed.
    placing: Option<spawn::Placement>,
    /// The add menu.
    pub(crate) spawn: Option<Spawn>,
    /// A lasso being drawn (start, current), canvas coordinates.
    pub(crate) lasso: Option<(Pos2, Pos2)>,
    /// Module rectangles drawn last frame (canvas coordinates).
    pub(crate) rects: HashMap<String, Rect>,
    /// Collapsed modules (title only).
    pub(crate) collapsed: BTreeSet<String>,
    /// A module whose name is being edited.
    pub(crate) renaming: Option<(String, String)>,
    /// The rename field has had its focus.
    pub(crate) rename_focused: bool,
    /// A live gesture (a value being dragged) already has its undo step.
    gesture: bool,
    /// The wire was started by dragging (released over a port or empty space).
    pub(crate) wire_dragging: bool,
    /// An Alt+drag is moving copies (the selection) instead of the module grabbed.
    pub(crate) dragging_copies: bool,
    /// Keyboard modules' octaves and held notes.
    pub(crate) keys: HashMap<String, keyboard::Keys>,
    /// Before a continuous structural parameter edit (modulation or vocoder).
    pub(crate) cable_drag_base: Option<Graph>,
    /// Where each module is this frame.
    pub(crate) positions: HashMap<String, Pos2>,
    /// Screen anchor and initial view for the exclusive middle-button gesture.
    pub(crate) pan: Option<(Pos2, Rect)>,
    /// Single module currently dragged by its primary handle.
    pub(crate) moving: Option<String>,
    /// Validated route shown on the current drag frame, consumed on release.
    snap_graph: Option<Graph>,
    /// Canvas to screen, as of the last frame.
    pub(crate) to_screen: egui::emath::TSTransform,
}

/// A cable being dragged from a port.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wire {
    pub(crate) from: Endpoint,
    /// Dragged from an input: the cable goes the other way.
    pub(crate) reversed: bool,
    /// Reconnect this cable atomically on a valid drop. Cancel leaves it intact.
    moved: Option<String>,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            live: None,
            graph: None,
            undo: Vec::new(),
            redo: Vec::new(),
            move_gesture: None,
            meter_warning_dismissed: false,
            applying: false,
            queued: false,
            base: None,
            retry: None,
            clipboard: None,
            selected: BTreeSet::new(),
            cable: None,
            hover_cable: None,
            hint: None,
            hint_param: None,
            hint_param_shown: None,
            // nothing yet: the canvas fits the modules on its first frame
            view: Rect::ZERO,
            wire: None,
            recent_branches: HashMap::new(),
            cable_tools: None,
            placing: None,
            spawn: None,
            lasso: None,
            rects: HashMap::new(),
            collapsed: BTreeSet::new(),
            renaming: None,
            rename_focused: false,
            gesture: false,
            wire_dragging: false,
            dragging_copies: false,
            keys: HashMap::new(),
            cable_drag_base: None,
            positions: HashMap::new(),
            pan: None,
            moving: None,
            snap_graph: None,
            to_screen: egui::emath::TSTransform::IDENTITY,
        }
    }
}

impl crate::app::MicoApp {
    pub(crate) fn step_patch(&mut self, back: bool) {
        for request in self.patch.step(back, &mut self.desktop.routing) {
            self.link.send(request);
        }
        self.save_desktop();
    }
}

impl Patch {
    pub(crate) fn clear(&mut self) {
        *self = Self {
            view: self.view,
            collapsed: std::mem::take(&mut self.collapsed),
            ..Self::default()
        };
    }

    /// Starts renaming module `id`, whose name is `name`.
    pub(crate) fn start_rename(&mut self, id: &str, name: String) {
        self.renaming = Some((id.to_string(), name));
        self.rename_focused = false;
    }

    pub(crate) fn graph(&self) -> Option<&Graph> {
        self.graph.as_ref()
    }

    pub(crate) fn busy(&self) -> bool {
        self.applying || self.retry.is_some() || self.placing.is_some()
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The daemon's graph arrived (`applied`: the reply to our `apply_graph`).
    pub(crate) fn snapshot(&mut self, info: GraphInfo, applied: bool) -> Option<Request> {
        if applied {
            self.applying = false;
            self.base = Some(info.graph.clone());
            self.retry = None;
        }
        self.live = Some(info);
        if self.applying {
            return None;
        }
        if self.retry.is_some() || self.queued {
            // send our edits again (refused as stale) or the ones made meanwhile, rebased
            // onto this graph if it is newer than theirs
            self.queued = false;
            return self.send_structure();
        }
        self.graph = self.live.as_ref().map(|i| i.graph.clone());
        self.base = self.graph.clone();
        self.forget_missing();
        None
    }

    /// Our `apply_graph` was refused: show the daemon's graph again.
    pub(crate) fn failed(&mut self) {
        self.applying = false;
        self.queued = false;
        self.retry = None;
        self.graph = self.live.as_ref().map(|i| i.graph.clone());
        self.base = self.graph.clone();
        self.forget_missing();
    }

    /// Our `apply_graph` was refused because the patch changed meanwhile. Keeps our edits to
    /// make them again on the daemon's next graph (ask for it); after a few tries, gives up
    /// like [`Patch::failed`] and returns false.
    pub(crate) fn conflicted(&mut self) -> bool {
        let tries = self.retry.unwrap_or(0) + 1;
        if tries > 3 {
            self.failed();
            return false;
        }
        self.applying = false;
        self.queued = false;
        self.retry = Some(tries);
        true
    }

    fn forget_missing(&mut self) {
        let Some(g) = &self.graph else { return };
        self.selected.retain(|id| g.node(id).is_some());
        if self.cable.as_ref().is_some_and(|c| g.link(c).is_none()) {
            self.cable = None;
        }
    }

    fn push_undo(&mut self, g: Graph) {
        self.push_history(HistoryEntry {
            graph: Some(g),
            positions: BTreeMap::new(),
        });
        self.move_gesture = None;
    }

    fn push_history(&mut self, entry: HistoryEntry) {
        self.undo.push(entry);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn record_move(&mut self, before: BTreeMap<String, NodePos>, gesture: MoveGesture) {
        let continuous = match (self.move_gesture, gesture) {
            (Some(MoveGesture::Drag), MoveGesture::Drag) => true,
            (Some(MoveGesture::Nudge(last)), MoveGesture::Nudge(now)) => {
                now - last <= NUDGE_DEBOUNCE
            }
            _ => false,
        };
        if !continuous
            || !self
                .undo
                .last()
                .is_some_and(|entry| entry.positions.keys().eq(before.keys()))
        {
            self.push_history(HistoryEntry {
                graph: None,
                positions: before,
            });
        }
        self.move_gesture = Some(gesture);
        self.gesture = false;
    }

    /// A cable insertion and the drag that placed the module are one edit.
    fn insert_after_move(&mut self, id: &str, next: Graph) -> Option<Request> {
        if matches!(self.move_gesture, Some(MoveGesture::Drag))
            && let Some(entry) = self
                .undo
                .last_mut()
                .filter(|e| e.positions.contains_key(id))
        {
            entry.graph = self.graph.replace(next);
            self.gesture = false;
            self.send_structure()
        } else {
            self.edit(|g| *g = next)
        }
    }

    /// The `apply_graph` for what the canvas shows (or queues it behind the one in flight).
    fn send_structure(&mut self) -> Option<Request> {
        let mut graph = self.graph.clone()?;
        if self.applying {
            self.queued = true;
            return None;
        }
        if let (Some(base), Some(live)) = (&self.base, &self.live)
            && base.revision != live.graph.revision
        {
            graph = rebase(base, &graph, &live.graph);
            self.graph = Some(graph.clone());
            self.base = Some(live.graph.clone());
            self.forget_missing();
        }
        self.applying = true;
        let base_revision = self.base.as_ref().map_or(graph.revision, |b| b.revision);
        Some(Request::ApplyGraph {
            base_revision,
            graph,
            accept_warnings: false,
        })
    }

    /// A structural edit: changes the graph, records an undo step and returns the request.
    pub(crate) fn edit(&mut self, f: impl FnOnce(&mut Graph)) -> Option<Request> {
        let before = self.graph.clone()?;
        let mut after = before.clone();
        f(&mut after);
        if after == before {
            return None;
        }
        self.push_undo(before);
        self.graph = Some(after);
        self.gesture = false;
        self.send_structure()
    }

    /// Changes what the canvas shows without sending it (a structural value being dragged);
    /// [`Patch::commit`] sends it when the gesture ends.
    pub(crate) fn preview(&mut self, f: impl FnOnce(&mut Graph)) {
        if let Some(g) = self.graph.as_mut() {
            f(g);
        }
    }

    /// Sends the previewed graph, with `before` as its undo step.
    pub(crate) fn commit(&mut self, before: Graph) -> Option<Request> {
        if self.graph.as_ref() == Some(&before) {
            return None;
        }
        self.push_undo(before);
        self.gesture = false;
        self.send_structure()
    }

    /// A live setting of node `id`. Several calls during one gesture (a drag) make one undo
    /// step; call [`Patch::end_gesture`] when it ends.
    pub(crate) fn set_node(&mut self, id: &str, patch: NodePatch) -> Option<Request> {
        let g = self.graph.as_mut()?;
        let before = g.clone();
        let node = g.node_mut(id)?;
        apply_patch(node, &patch);
        if *g == before {
            return None;
        }
        if !self.gesture {
            self.push_undo(before);
            self.gesture = true;
        }
        Some(Request::SetNode {
            node: id.to_string(),
            patch,
        })
    }

    pub(crate) fn end_gesture(&mut self) {
        self.gesture = false;
    }

    /// Undo or redo a graph edit or a local move in the order they happened.
    fn step(&mut self, back: bool, routing: &mut BTreeMap<String, NodePos>) -> Vec<Request> {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(entry) = from.pop() else {
            return Vec::new();
        };
        self.gesture = false;
        self.move_gesture = None;
        let positions = entry
            .positions
            .into_iter()
            .map(|(id, at)| {
                let was = routing
                    .insert(id.clone(), at)
                    .or_else(|| self.positions.get(&id).map(|p| NodePos { x: p.x, y: p.y }))
                    .unwrap_or(at);
                (id, was)
            })
            .collect();
        let current = entry.graph.as_ref().and(self.graph.as_ref()).cloned();
        to.push(HistoryEntry {
            graph: current.clone(),
            positions,
        });
        let (Some(current), Some(target)) = (current, entry.graph) else {
            return Vec::new();
        };
        self.graph = Some(target.clone());
        self.forget_missing();
        restore(&current, &target, |g| {
            self.graph = Some(g);
            self.send_structure()
        })
    }
}

/// Requests that take the daemon from `current` to `target`: `set_node` for live settings,
/// and one `apply_graph` (from `send`) when the structure differs. Plugin on/off states are
/// live in the daemon even inside `apply_graph`, so they always go as `set_node`.
fn restore(
    current: &Graph,
    target: &Graph,
    send: impl FnOnce(Graph) -> Option<Request>,
) -> Vec<Request> {
    let mut out = Vec::new();
    if current.structure() != target.structure() {
        out.extend(send(target.clone()));
    }
    for n in &target.nodes {
        let Some(was) = current.node(&n.id) else {
            continue;
        };
        let mut patch = NodePatch::default();
        if was.enabled != n.enabled {
            patch.enabled = Some(n.enabled);
        }
        if was.gain_db() != n.gain_db() {
            patch.gain_db = n.gain_db();
        }
        if let (NodeKind::Pan { pan: a }, NodeKind::Pan { pan: b }) = (&was.kind, &n.kind)
            && a != b
        {
            patch.pan = Some(*b);
        }
        if let (NodeKind::Note { text: a }, NodeKind::Note { text: b }) = (&was.kind, &n.kind)
            && a != b
        {
            patch.text = Some(b.clone());
        }
        if was.label != n.label {
            patch.label = Some(n.label.clone());
        }
        if patch != NodePatch::default() {
            out.push(Request::SetNode {
                node: n.id.clone(),
                patch,
            });
        }
    }
    out
}

/// Applies a live-settings patch to a node, as the daemon does.
pub(crate) fn apply_patch(node: &mut Node, patch: &NodePatch) {
    if let Some(on) = patch.enabled {
        node.enabled = on;
    }
    if let Some(db) = patch.gain_db {
        node.set_gain_db(db);
    }
    if let (NodeKind::Pan { pan }, Some(p)) = (&mut node.kind, patch.pan) {
        *pan = p.clamp(-1.0, 1.0);
    }
    if let (NodeKind::Note { text }, Some(t)) = (&mut node.kind, &patch.text) {
        text.clone_from(t);
    }
    if let Some(label) = &patch.label {
        node.label = label.clone();
    }
}

/// Copies of `ids` (with the cables between them), placed `offset` away. Returns the new ids
/// by old id.
/// Our edits (from `base` to `mine`) made again on top of `theirs`, a newer daemon graph:
/// modules and cables we added, removed or changed. Theirs win where we did not touch
/// anything. Our new modules get fresh ids when theirs took the same ones.
pub(crate) fn rebase(base: &Graph, mine: &Graph, theirs: &Graph) -> Graph {
    let mut out = theirs.clone();
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    for n in &mine.nodes {
        match base.node(&n.id) {
            None => {
                let mut n = n.clone();
                if out.node(&n.id).is_some() {
                    let fresh = out.new_node_id(n.kind.id_prefix());
                    renamed.insert(n.id.clone(), fresh.clone());
                    n.id = fresh;
                }
                out.nodes.push(n);
            }
            Some(b) if b != n => {
                if let Some(o) = out.node_mut(&n.id) {
                    *o = n.clone();
                }
            }
            Some(_) => {}
        }
    }
    for b in &base.nodes {
        if mine.node(&b.id).is_none() {
            out.nodes.retain(|n| n.id != b.id);
            out.links
                .retain(|l| l.from.node != b.id && l.to.node != b.id);
        }
    }
    let rename = |e: &Endpoint| Endpoint::new(renamed.get(&e.node).unwrap_or(&e.node), &e.port);
    for l in &mine.links {
        match base.link(&l.id) {
            None => {
                let mut l = l.clone();
                l.from = rename(&l.from);
                l.to = rename(&l.to);
                if out.node(&l.from.node).is_none() || out.node(&l.to.node).is_none() {
                    continue;
                }
                if out.link(&l.id).is_some() {
                    l.id = out.new_link_id();
                }
                out.links.push(l);
            }
            Some(b) if b != l => {
                if let Some(o) = out.links.iter_mut().find(|x| x.id == l.id) {
                    *o = l.clone();
                }
            }
            Some(_) => {}
        }
    }
    for b in &base.links {
        if mine.link(&b.id).is_none() {
            out.links.retain(|l| l.id != b.id);
        }
    }
    out
}

fn paste(g: &mut Graph, source: &Graph) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for node in &source.nodes {
        let id = &node.id;
        if node.kind.singleton_id().is_some() {
            continue;
        }
        let new = g.new_node_id(node.kind.id_prefix());
        let mut copy = node.clone();
        copy.id = new.clone();
        g.nodes.push(copy);
        map.insert(id.clone(), new);
    }
    for new in map.values() {
        if let Some(target) = g.node_mut(new).and_then(|n| n.kind.mod_target_mut())
            && let Some(old) = &target.target_node
        {
            // Don't attach a duplicate modulator to an existing control.
            target.target_node = map.get(old).cloned();
            if target.target_node.is_none() {
                target.target_param = None;
            }
        }
    }
    for l in &source.links {
        if !map.contains_key(&l.from.node) || !map.contains_key(&l.to.node) {
            continue;
        }
        let id = g.new_link_id();
        g.links.push(Link::new(
            &id,
            (&map[&l.from.node], &l.from.port),
            (&map[&l.to.node], &l.to.port),
        ));
    }
    map
}

/// Where each node goes: its saved position, or a column by its depth in the graph.
pub(crate) fn layout(
    g: &Graph,
    saved: &BTreeMap<String, NodePos>,
    measured: &HashMap<String, Rect>,
) -> HashMap<String, Pos2> {
    let mut positions = HashMap::new();
    let mut columns: HashMap<&str, usize> = HashMap::new();
    let order = g.order().unwrap_or_else(|_| (0..g.nodes.len()).collect());
    let mut widths = vec![0_f32; g.nodes.len() + 3];
    let mut last = 1;
    // Measure whole columns before placing them. Keep the two destinations
    // aligned even when the monitor path is shorter than the call path.
    for &i in &order {
        let n = &g.nodes[i];
        let depth = g
            .links_to(&n.id)
            .filter_map(|l| columns.get(l.from.node.as_str()))
            .map(|c| c + 1)
            .max()
            .unwrap_or(0);
        if !matches!(
            n.kind,
            NodeKind::MicoMic { .. } | NodeKind::Output { .. } | NodeKind::Meter { .. }
        ) {
            last = last.max(depth);
        }
        columns.insert(&n.id, depth);
    }
    let size = |n: &Node| {
        measured
            .get(&n.id)
            .map_or_else(|| vec2(module_width(&n.kind) + 2., 154.), Rect::size)
    };
    for n in &g.nodes {
        if matches!(n.kind, NodeKind::MicoMic { .. } | NodeKind::Output { .. }) {
            columns.insert(&n.id, last + 1);
        } else if matches!(n.kind, NodeKind::Meter { .. })
            && g.links_to(&n.id).any(|l| l.from.port == "tap")
        {
            columns.insert(&n.id, last + 2);
        }
        let width = &mut widths[columns[n.id.as_str()]];
        *width = width.max(size(n).x);
    }
    // Reserve a processor-sized gap on a direct microphone route.
    if widths[1] == 0. {
        widths[1] = 260.;
    }
    let mut x = 40.;
    for w in &mut widths {
        let step = w.max(160.) + 72.;
        *w = x;
        x += step;
    }
    let mut bottom = vec![40_f32; widths.len()];
    for i in order {
        let n = &g.nodes[i];
        let col = columns[n.id.as_str()];
        let auto = pos2(widths[col], bottom[col]);
        bottom[col] += size(n).y + 36.;
        let p = saved
            .get(&n.id)
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map_or(auto, |p| pos2(p.x, p.y));
        positions.insert(n.id.clone(), p);
    }
    positions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebase_keeps_their_changes_and_makes_ours_again() {
        let base = mico_graph::default_graph();
        // ours: a Gain on the mic's cable, the board turned down
        let mut mine = base.clone();
        let gain = mine.add_node(NodeKind::gain());
        let cable = mine
            .links
            .iter()
            .find(|l| l.from.node == mico_graph::MIC)
            .unwrap()
            .id
            .clone();
        mine.links.retain(|l| l.id != cable);
        let ours_in = mine.new_link_id();
        mine.links.push(Link::new(
            &ours_in,
            (mico_graph::MIC, "out"),
            (gain.as_str(), "in"),
        ));
        mine.node_mut(mico_graph::BOARD).unwrap().enabled = false;
        // theirs: another Gain (taking the same id) and a Note
        let mut theirs = base.clone();
        theirs.revision += 1;
        let their_gain = theirs.add_node(NodeKind::gain());
        assert_eq!(their_gain, gain);
        let note = theirs.add_node(NodeKind::Note { text: "hi".into() });

        let out = rebase(&base, &mine, &theirs);
        assert_eq!(out.revision, theirs.revision);
        assert!(out.node(&their_gain).is_some() && out.node(&note).is_some());
        let ours = out
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::Gain { .. }) && n.id != their_gain)
            .expect("our Gain, renamed");
        assert!(
            out.links
                .iter()
                .any(|l| l.from.node == mico_graph::MIC && l.to.node == ours.id),
            "our cable follows the rename"
        );
        assert!(
            out.link(&cable).is_none(),
            "the cable we removed stays removed"
        );
        assert!(!out.node(mico_graph::BOARD).unwrap().enabled);
    }

    #[test]
    fn rebase_drops_what_we_deleted_and_cables_to_their_deletions() {
        let mut base = mico_graph::default_graph();
        let gain = base.add_node(NodeKind::gain());
        let note = base.add_node(NodeKind::Note {
            text: String::new(),
        });
        let mut mine = base.clone();
        mine.nodes.retain(|n| n.id != note);
        let id = mine.new_link_id();
        mine.links.push(Link::new(
            &id,
            (mico_graph::MIC, "out"),
            (gain.as_str(), "in"),
        ));
        let mut theirs = base.clone();
        theirs.nodes.retain(|n| n.id != gain);
        let out = rebase(&base, &mine, &theirs);
        assert!(out.node(&note).is_none() && out.node(&gain).is_none());
        assert!(
            out.links.iter().all(|l| l.to.node != gain),
            "no cable to a missing module"
        );
    }

    fn info(graph: Graph) -> GraphInfo {
        GraphInfo {
            graph,
            latency_ms: 0.0,
            problems: vec![],
            applications: vec![],
        }
    }

    #[test]
    fn edits_racing_another_client_keep_both_sets_of_changes() {
        let mut p = patch();
        let r1 = p.graph.clone().unwrap();
        let Some(Request::ApplyGraph { base_revision, .. }) = p.edit(|g| {
            g.add_node(NodeKind::gain());
        }) else {
            panic!("no apply")
        };
        assert_eq!(base_revision, r1.revision);
        // a second edit while the first is on its way: queued
        assert!(
            p.edit(|g| {
                g.add_node(NodeKind::meter());
            })
            .is_none()
        );
        // the daemon applies ours as r+1, then another client adds a Note (r+2), and its
        // event overtakes our reply
        let mut ours = r1.clone();
        ours.add_node(NodeKind::gain());
        ours.revision += 1;
        let mut theirs = ours.clone();
        let note = theirs.add_node(NodeKind::Note { text: "hi".into() });
        theirs.revision += 1;
        assert!(p.snapshot(info(theirs.clone()), false).is_none());
        // our reply sends the queued edit on top of what we know: refused as stale
        let Some(Request::ApplyGraph { base_revision, .. }) = p.snapshot(info(ours.clone()), true)
        else {
            panic!("the queued edit is sent")
        };
        assert_eq!(base_revision, ours.revision);
        assert!(p.conflicted());
        // with the daemon's graph again, our Meter is added on top of their Note
        let Some(Request::ApplyGraph {
            base_revision,
            graph,
            ..
        }) = p.snapshot(info(theirs.clone()), false)
        else {
            panic!("the edit is sent again")
        };
        assert_eq!(base_revision, theirs.revision);
        assert!(graph.node(&note).is_some(), "their Note stays");
        assert!(
            graph
                .nodes
                .iter()
                .any(|n| matches!(n.kind, NodeKind::Meter { .. }))
        );
        assert_eq!(
            graph
                .nodes
                .iter()
                .filter(|n| matches!(n.kind, NodeKind::Gain { .. }))
                .count(),
            1,
            "our first edit is not made twice"
        );
    }

    #[test]
    fn a_patch_that_keeps_changing_is_given_up_after_a_few_tries() {
        let mut p = patch();
        p.edit(|g| {
            g.add_node(NodeKind::gain());
        });
        for _ in 0..3 {
            assert!(p.conflicted());
            p.snapshot(info(mico_graph::default_graph()), false);
        }
        assert!(!p.conflicted());
        assert!(!p.applying);
        assert_eq!(p.graph, Some(mico_graph::default_graph()));
    }

    fn patch() -> Patch {
        let mut p = Patch::default();
        p.snapshot(
            GraphInfo {
                graph: mico_graph::default_graph(),
                latency_ms: 0.0,
                problems: vec![],
                applications: vec![],
            },
            false,
        );
        p
    }

    fn applied(p: &mut Patch) {
        let mut graph = p.graph.clone().unwrap();
        graph.revision += 1;
        p.snapshot(
            GraphInfo {
                graph,
                latency_ms: 0.0,
                problems: vec![],
                applications: vec![],
            },
            true,
        );
    }

    #[test]
    fn structural_edits_apply_one_at_a_time_and_undo() {
        let mut p = patch();
        let r = p.edit(|g| {
            g.add_node(NodeKind::gain());
        });
        assert!(matches!(
            r,
            Some(Request::ApplyGraph {
                base_revision: 1,
                ..
            })
        ));
        // a second edit while the first is in flight waits for it
        assert_eq!(p.edit(|g| g.links.clear()), None);
        let r = p.snapshot(
            GraphInfo {
                graph: {
                    let mut g = p.undo.last().unwrap().graph.clone().unwrap();
                    g.add_node(NodeKind::gain());
                    g.revision = 2;
                    g
                },
                latency_ms: 0.0,
                problems: vec![],
                applications: vec![],
            },
            true,
        );
        let Some(Request::ApplyGraph {
            base_revision,
            graph,
            ..
        }) = r
        else {
            panic!("queued edit sent: {r:?}")
        };
        assert_eq!(base_revision, 2);
        assert!(graph.links.is_empty());
        applied(&mut p);
        let undo = p.step(true, &mut BTreeMap::new());
        assert!(
            matches!(&undo[..], [Request::ApplyGraph { graph, .. }] if !graph.links.is_empty())
        );
    }

    #[test]
    fn a_dragged_level_is_one_undo_step_of_live_settings() {
        let mut p = patch();
        for db in [-1.0, -2.0, -3.0] {
            let r = p.set_node(
                "mic",
                NodePatch {
                    gain_db: Some(db),
                    ..NodePatch::default()
                },
            );
            assert!(matches!(r, Some(Request::SetNode { .. })));
        }
        p.end_gesture();
        assert_eq!(p.undo.len(), 1);
        let undo = p.step(true, &mut BTreeMap::new());
        assert_eq!(
            undo,
            vec![Request::SetNode {
                node: "mic".into(),
                patch: NodePatch {
                    gain_db: Some(0.0),
                    ..NodePatch::default()
                }
            }]
        );
        assert_eq!(
            p.graph().unwrap().node("mic").unwrap().kind.gain_db(),
            Some(0.0)
        );
        let redo = p.step(false, &mut BTreeMap::new());
        assert!(matches!(&redo[..], [Request::SetNode { .. }]));
    }

    #[test]
    fn a_refusal_shows_the_daemon_graph_again() {
        let mut p = patch();
        p.edit(|g| g.links.clear());
        p.failed();
        assert_eq!(p.graph().unwrap().links.len(), 3);
        assert!(!p.applying);
    }

    #[test]
    fn duplicating_copies_inner_cables_and_skips_singletons() {
        let mut g = mico_graph::default_graph();
        let a = g.add_node(NodeKind::gain());
        let b = g.add_node(NodeKind::meter());
        g.connect(&Endpoint::new(&a, "out"), &Endpoint::new(&b, "in"));
        let ids: BTreeSet<String> = [a.clone(), b.clone(), "call".into()].into();
        let mut source = g.clone();
        source.nodes.retain(|n| ids.contains(&n.id));
        let map = paste(&mut g, &source);
        assert_eq!(map.len(), 2);
        assert!(g.reaches(&Endpoint::new(&map[&a], "out"), &map[&b]));
        assert_eq!(mico_graph::validate(&g), vec![]);
    }

    #[test]
    fn reset_separates_tall_and_wide_modules() {
        let mut g = mico_graph::default_graph();
        g.add_node(NodeKind::gain());
        let measured: HashMap<_, _> = g
            .nodes
            .iter()
            .map(|n| {
                (
                    n.id.clone(),
                    Rect::from_min_size(Pos2::ZERO, vec2(480., 520.)),
                )
            })
            .collect();
        let p = layout(&g, &BTreeMap::new(), &measured);
        for (id, at) in &p {
            let r = measured[id].translate(at.to_vec2()).expand(12.);
            for (other, b) in &p {
                assert!(id == other || !r.intersects(measured[other].translate(b.to_vec2())));
            }
        }
    }

    #[test]
    fn layout_puts_outputs_last_and_keeps_saved_positions() {
        let g = mico_graph::default_graph();
        let saved = BTreeMap::from([("mic".to_string(), NodePos { x: 7.0, y: 9.0 })]);
        let p = layout(&g, &saved, &HashMap::new());
        assert_eq!(p["mic"], pos2(7.0, 9.0));
        assert!(p["call"].x > p["board"].x);
        assert!(p["headphones"].x > p["board"].x);
    }
}
