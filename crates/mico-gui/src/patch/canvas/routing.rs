//! Cable geometry is shared by painting, picking, snap previews and drag targets.
//! A logical jack can have multiple faces when its cables fan out in different directions.
use std::collections::{HashMap, HashSet};

use egui::{Pos2, Rect, Vec2, pos2, vec2};
use mico_graph::{Endpoint, Graph, Link};

use super::super::{ELEMENT, PORT_STEP, PORT_TOP, Wire, is_element, width_of};
use crate::app::MicoApp;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Face {
    Left,
    Right,
    Top,
    Bottom,
}

impl Face {
    fn toward(a: Rect, b: Rect) -> Self {
        let d = b.center() - a.center();
        let clearance = d.abs() - (a.size() + b.size()) * 0.5;
        // Route through open space first, including above and below tall modules.
        if clearance.x >= clearance.y {
            if d.x < 0. { Self::Left } else { Self::Right }
        } else if d.y < 0. {
            Self::Top
        } else {
            Self::Bottom
        }
    }

    fn normal(self) -> Vec2 {
        match self {
            Self::Left => -Vec2::X,
            Self::Right => Vec2::X,
            Self::Top => -Vec2::Y,
            Self::Bottom => Vec2::Y,
        }
    }

    fn jack(self, rect: Rect, row: usize, count: usize, element: bool) -> Pos2 {
        let mid = (row as f32 - (count - 1) as f32 * 0.5) * PORT_STEP;
        if element {
            let n = self.normal();
            return rect.center()
                + (n * ELEMENT * 0.5 + vec2(-n.y, n.x) * mid).normalized() * (ELEMENT * 0.5);
        }
        let y = rect.top()
            + (PORT_TOP + row as f32 * PORT_STEP)
                .min(rect.height() - 10. - (count - 1 - row) as f32 * PORT_STEP);
        match self {
            Self::Left => pos2(rect.left(), y),
            Self::Right => pos2(rect.right(), y),
            Self::Top => pos2(rect.center().x + mid, rect.top()),
            Self::Bottom => pos2(rect.center().x + mid, rect.bottom()),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Port {
    pub end: Endpoint,
    pub output: bool,
    pub center: Pos2,
    pub normal: Vec2,
    pub kind: mico_graph::Group,
    pub notes: bool,
    pub links: Vec<String>,
}

impl Port {
    pub fn for_link<'a>(ports: &'a [Self], l: &Link, output: bool) -> Option<&'a Self> {
        ports
            .iter()
            .find(|p| p.output == output && p.links.contains(&l.id))
    }

    pub fn pair<'a>(ports: &'a [Self], l: &Link) -> Option<(&'a Self, &'a Self)> {
        Some((
            Self::for_link(ports, l, true)?,
            Self::for_link(ports, l, false)?,
        ))
    }

    pub fn wire(&self, graph: &Graph, recent: Option<&String>, branch: bool) -> Wire {
        if !self.output
            && !branch
            && let Some(id) = recent
                .filter(|id| self.links.contains(id))
                .or(self.links.last())
            && let Some(l) = graph.link(id)
        {
            return Wire {
                from: l.from.clone(),
                reversed: false,
                moved: Some(id.clone()),
            };
        }
        Wire {
            from: self.end.clone(),
            reversed: !self.output,
            moved: None,
        }
    }
}

impl MicoApp {
    pub(super) fn cables_and_ports_layout(
        &self,
        graph: &Graph,
        positions: &HashMap<String, Pos2>,
    ) -> Vec<Port> {
        let bounds: HashMap<_, _> = graph
            .nodes
            .iter()
            .filter_map(|n| {
                let w = width_of(&self.desktop.widths, n);
                let size = if is_element(&n.kind) {
                    Vec2::splat(ELEMENT)
                } else {
                    vec2(w, self.patch.rects.get(&n.id).map_or(154., Rect::height))
                };
                Some((&n.id, Rect::from_min_size(*positions.get(&n.id)?, size)))
            })
            .collect();
        let mut out = vec![];
        for n in &graph.nodes {
            let Some(&rect) = bounds.get(&n.id) else {
                continue;
            };
            // Meter taps use the source picker and a dotted association, never audio jacks.
            if matches!(n.kind, mico_graph::NodeKind::Meter { .. }) {
                continue;
            }
            let mut slots = Vec::new();
            for (ports, output) in [(n.kind.inputs(), false), (n.kind.outputs(), true)] {
                for p in ports {
                    let end = Endpoint::new(&n.id, p.name);
                    let mut faces: Vec<(Face, Vec<String>)> = Vec::new();
                    for l in &graph.links {
                        let (here, peer) = if output {
                            (&l.from, &l.to)
                        } else {
                            (&l.to, &l.from)
                        };
                        if *here != end
                            || graph.node(&peer.node).is_some_and(|n| {
                                matches!(n.kind, mico_graph::NodeKind::Meter { .. })
                            })
                        {
                            continue;
                        }
                        let Some(&other) = bounds.get(&peer.node) else {
                            continue;
                        };
                        let side = Face::toward(rect, other);
                        if let Some((_, ids)) = faces.iter_mut().find(|(f, _)| *f == side) {
                            ids.push(l.id.clone());
                        } else {
                            faces.push((side, vec![l.id.clone()]));
                        }
                    }
                    if faces.is_empty() {
                        faces.push((if output { Face::Right } else { Face::Left }, vec![]));
                    }
                    for (side, links) in faces {
                        slots.push((
                            side,
                            Port {
                                end: end.clone(),
                                output,
                                center: rect.center(),
                                normal: side.normal(),
                                kind: n.kind.group(),
                                notes: p.channels == 0,
                                links,
                            },
                        ));
                    }
                }
            }
            for (i, (side, mut port)) in slots.iter().cloned().enumerate() {
                let on_side = |(f, _): &&(Face, Port)| *f == side;
                port.center = side.jack(
                    rect,
                    slots[..i].iter().filter(on_side).count(),
                    slots.iter().filter(on_side).count(),
                    is_element(&n.kind),
                );
                out.push(port);
            }
        }
        out
    }
}

impl Wire {
    /// Exclude cycles once per gesture frame, without cloning a graph per port.
    pub(super) fn targets(&self, g: &Graph, ports: &[Port]) -> HashSet<Endpoint> {
        let mut targets = HashSet::new();
        let Some(start) = ports
            .iter()
            .find(|p| p.end == self.from && p.output != self.reversed)
        else {
            return targets;
        };
        let mut blocked = HashSet::new();
        let mut stack = vec![&self.from.node];
        while let Some(node) = stack.pop() {
            if !blocked.insert(node) {
                continue;
            }
            for l in &g.links {
                if self.moved.as_ref() == Some(&l.id) {
                    continue;
                }
                let (a, b) = if self.reversed {
                    (&l.from, &l.to)
                } else {
                    (&l.to, &l.from)
                };
                if a.node == *node {
                    stack.push(&b.node);
                }
            }
        }
        for p in ports {
            if p.output != self.reversed || p.notes != start.notes || blocked.contains(&p.end.node)
            {
                continue;
            }
            let (a, b) = if self.reversed {
                (&p.end, &self.from)
            } else {
                (&self.from, &p.end)
            };
            if a.port == "tap"
                && !g
                    .node(&b.node)
                    .is_some_and(|n| matches!(n.kind, mico_graph::NodeKind::Meter { .. }))
            {
                continue;
            }
            if !g
                .links
                .iter()
                .any(|l| self.moved.as_ref() != Some(&l.id) && l.from == *a && l.to == *b)
            {
                targets.insert(p.end.clone());
            }
        }
        targets
    }

    pub(in crate::patch) fn connected(&self, g: &Graph, target: &Endpoint) -> Option<Graph> {
        let (from, to) = if self.reversed {
            (target, &self.from)
        } else {
            (&self.from, target)
        };
        if g.links
            .iter()
            .any(|l| self.moved.as_ref() != Some(&l.id) && l.from == *from && l.to == *to)
        {
            return None;
        }
        let mut next = g.clone();
        if let Some(id) = &self.moved {
            let l = next.link_mut(id)?;
            if (if self.reversed { &l.to } else { &l.from }) != &self.from {
                return None;
            }
            l.from = from.clone();
            l.to = to.clone();
        } else {
            next.connect(from, to);
        }
        mico_graph::validate(&next).is_empty().then_some(next)
    }
}

pub(super) fn bezier(a: &Port, b: &Port) -> [Pos2; 4] {
    let reach = (a.center.distance(b.center) * 0.45).clamp(12., 180.);
    [
        a.center,
        a.center + a.normal * reach,
        b.center + b.normal * reach,
        b.center,
    ]
}
