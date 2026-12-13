//! Timelines use absolute seconds, with positions in desktop points relative
//! to the camera. Shots can overlap without depending on host frame times.
use crate::support;
use egui::{Color32, Pos2, Rect, Ui, vec2};
use mico_graph::{Graph, Link, Node, NodeKind};
use mico_gui::{MicoApp, theme};
use mico_ipc::{ParamKind, PlaybackInfo, PlaybackState};
use std::{cell::Cell, collections::HashMap, rc::Rc};

pub struct Film {
    app: MicoApp,
    clock: Rc<Cell<f32>>,
    graph: Graph,
    scene: String,
    pub seconds: u32,
}
fn ease(t: f32, start: f32, duration: f32) -> f32 {
    let x = ((t - start) / duration).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

struct Shot {
    origin: Pos2,
    t: f32,
    positions: HashMap<String, Pos2>,
    links: Vec<Link>,
    progress: Vec<f32>,
}
impl Shot {
    fn reveal(&mut self, id: &str, x: f32, y: f32, start: f32) {
        let shown = ease(self.t, start, 0.85);
        if shown > 0. {
            self.positions
                .insert(id.into(), self.origin + vec2(x, y + 800. * (1. - shown)));
        }
    }
    fn connect(&mut self, from: &str, to: &str, port: &str, start: f32) {
        self.links.push(Link::new(
            &format!("{from}-{to}"),
            (from, "out"),
            (to, port),
        ));
        self.progress.push(ease(self.t, start, 0.7));
    }
}
impl Film {
    pub fn new(scene: &str) -> Self {
        let clock = Rc::new(Cell::new(0.));
        let modes = if scene == "window" || scene == "record" {
            vec!["live".to_owned(), "nofx".to_owned()]
        } else {
            vec!["scope".to_owned(), "apps".to_owned(), "live".to_owned()]
        };
        let fake = support::fixture(&modes, Some(clock.clone()));
        let mut graph = fake.graph().graph;
        let mut app = MicoApp::new(Box::new(fake));
        app.pump();
        app.fx.plugins = Some(support::plugin_list());
        graph.nodes.push(Node::new(
            "voc",
            NodeKind::Vocoder {
                settings: Default::default(),
            },
        ));
        for e in &mut app.fx.effects {
            let node = graph.nodes.iter_mut().find(|n| n.id == e.id).unwrap();
            let (name, key, value) = match (scene, e.id.as_str()) {
                ("creative", "B") => ("Vital", "Cutoff", 62.),
                (_, "B") => ("RNNoise", "VAD threshold", 48.),
                _ => ("Compressor Mono", "Threshold", -24.),
            };
            node.enabled = true;
            node.label = Some(name.into());
            e.enabled = true;
            e.name = name.into();
            e.params = vec![support::param(
                "0",
                key,
                if value < 0. { -60. } else { 0. },
                if value < 0. { 0. } else { 100. },
                if value < 0. { "dB" } else { "%" },
                ParamKind::Float,
            )];
            e.values = vec![value];
            if name == "Vital"
                && let NodeKind::Plugin { source, .. } = &mut node.kind
            {
                *source = Some(true);
            }
        }
        Self {
            app,
            clock,
            graph,
            scene: scene.into(),
            seconds: if scene == "hero" { 12 } else { 7 },
        }
    }
    pub fn width(&self, t: f32, portrait: bool) -> f32 {
        let t = if self.seconds as f32 - t < 0.5 { 0. } else { t };
        if portrait {
            return match self.scene.as_str() {
                "hero" => 375. + 280. * ease(t, 0.3, 1.2) - 160. * ease(t, 7., 1.7),
                "board" => 450.,
                "apps" => 525.,
                "voice" | "creative" => 620.,
                _ => 520.,
            };
        }
        match self.scene.as_str() {
            "hero" => 430. + 640. * ease(t, 0.4, 2.7) - 180. * ease(t, 7., 1.7),
            "voice" => 530. + 450. * ease(t, 0.4, 2.6),
            "board" => 530. + 235. * ease(t, 1., 2.),
            "apps" => 560. + 270. * ease(t, 0.3, 2.),
            "creative" => 630. + 330. * ease(t, 0.5, 2.),
            "meter" => 520.,
            "window" => 1280.,
            "record" => 790.,
            _ => panic!("unknown scene"),
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, t: f32, transparent: bool) {
        let r = ui.ctx().content_rect();
        let c = r.center();
        let end = self.seconds as f32 - t;
        // Dissolve through the canvas at the loop boundary. Reset at full opacity
        // so clips and cursor gestures never run backwards.
        let t = if end < 0.5 { 0. } else { t };
        self.clock.set(t);
        let portrait = r.height() > r.width();

        self.app.pump();
        let p = ui.painter().clone();
        if !transparent {
            p.rect_filled(r, 0., theme::CANVAS);
            for i in -25..=25 {
                for j in -24..=24 {
                    p.circle_filled(
                        c + vec2(i as f32 * 24., j as f32 * 24.),
                        1.,
                        theme::CANVAS_DOT,
                    );
                }
            }
        }

        let mut s = Shot {
            origin: c,
            t,
            positions: HashMap::new(),
            links: vec![],
            progress: vec![],
        };
        let mut pads = None;
        // Pan from the source towards the destination after the chain settles.
        s.origin.x += 13. * (ease(t, 1., 1.5) - ease(t, 3., 1.5));
        let move_out = ease(t, 0.4, 2.7);
        let (clean, compress) = (ease(t, 1.95, 0.85), ease(t, 3.15, 1.1));
        if let Some(mico_ipc::MeterViewData::Scope { wave }) =
            self.app.meters.views.get_mut("meter")
        {
            for (i, x) in wave.iter_mut().enumerate() {
                let phase = i as f32 / 256.;
                let env = (phase * 13. + t * 2.).sin().max(0.);
                *x = (*x * env * (1.6 - compress * 0.5)
                    + (i as f32 * 42. + t * 8.).sin() * 0.14 * (1. - clean))
                    .clamp(-1., 1.);
            }
        }
        for e in &mut self.app.fx.effects {
            let a = if e.id == "B" { clean } else { compress };
            e.values[0] = if e.id == "B" {
                68. - a * 24. + (t * 3.).sin() * 3.
            } else {
                -10. - a * 14.
            };
        }
        let play = (t - if self.scene == "hero" { 4.15 } else { 1.4 }).max(0.);
        let m = &mut self.app.meters;
        m.monitor = m.clips;
        for (id, meter) in [("mic", m.mic), ("board", m.clips), ("voc", m.output)] {
            m.ports.insert(mico_graph::Endpoint::new(id, "out"), meter);
        }
        let peaks: Vec<u8> = (0..256)
            .map(|i| (((i * 83 % 145) + 80) as f32 * (i as f32 * 0.08).sin().abs()) as u8)
            .collect();
        let mut playing = vec![];
        for (i, clip) in self.app.clips.iter_mut().enumerate() {
            let time = play - if i == 2 { 0.1 } else { 1.25 };
            clip.playing = (i == 0 || i == 2) && time > 0. && time < clip.duration_secs as f32;
            if clip.playing {
                playing.push(PlaybackInfo {
                    id: i as u64 + 1,
                    clip: clip.id.clone(),
                    state: PlaybackState::Playing,
                    position_secs: time.into(),
                    duration_secs: clip.duration_secs,
                    looping: false,
                    gain_db: -3. - 24. * ease(play, 2.2, 1.),
                    board: "board".into(),
                    underruns: 0,
                });
            }
        }
        self.app.showcase_playbacks(playing, &peaks);
        if self.scene == "window" {
            self.app.draw(ui);
            return;
        }
        match self.scene.as_str() {
            "hero" => {
                let x = -100. - 385. * move_out;
                s.reveal("mic", x, -82. - 80. * move_out, -1.);
                s.reveal("B", -217., -202., 1.2);
                s.reveal("C", 90., -63., 2.3);
                s.reveal("board", -263., -10., 3.1);
                s.reveal("call", 277., 113., 4.);
                s.connect("mic", "B", "in", 1.95);
                s.connect("B", "C", "in", 3.05);
                s.connect("C", "call", "in", 4.7);
                s.connect("board", "call", "in", 5.2);
            }
            "voice" => {
                s.reveal("mic", -245. - 205. * move_out, -83., -1.);
                s.reveal("B", -197., -166., 1.14);
                s.reveal("C", -97., 24., 1.95);
                s.reveal("meter", -14. + 213. * move_out, -116., -1.);
                s.connect("mic", "B", "in", 1.86);
                s.connect("B", "C", "in", 2.7);
                s.connect("C", "meter", "in", 3.25);
            }
            "apps" => {
                s.reveal("browser", -100. - 259. * move_out, -60., -1.);
                s.reveal("call", 65. + 70. * move_out, -152., 0.55);
                s.reveal("headphones", 65. + 70. * move_out, 29., 1.8);
                s.connect("browser", "call", "in", 1.33);
                s.connect("browser", "headphones", "in", 2.55);
            }
            "creative" => {
                s.reveal("mic", -100. - 340. * move_out, -64. - 129. * move_out, -1.);
                s.reveal("B", -265. - 175. * move_out, 23., 0.65);
                s.reveal("voc", -90., -145., 1.);
                s.reveal("call", 245., -78., 2.);
                s.connect("mic", "voc", "voice", 1.65);
                s.connect("B", "voc", "carrier", 2.2);
                s.connect("voc", "call", "in", 2.85);
                if let NodeKind::Vocoder { settings } =
                    &mut self.graph.nodes.last_mut().unwrap().kind
                {
                    settings.bands = (14. + 10. * (t * 2.).sin()) as u8;
                }
            }
            "board" => {
                let slide = ease(t, 1., 1.7);
                pads = Some(c + vec2(-198. - 157. * slide, -102.));
                s.reveal("board", 90., -125., 1.85);
            }
            "meter" => s.reveal("meter", -130., -125., -1.),
            "record" => {
                self.app.showcase_record(ui, t, &peaks);
            }
            _ => unreachable!(),
        }
        if portrait {
            // Separate blocking for phones. Arrange the same live nodes in two
            // columns and keep the bottom-right playback control clear.
            s.positions.clear();
            s.origin = c;
            match self.scene.as_str() {
                "hero" => {
                    let m = ease(t, 0.35, 1.25);
                    s.reveal("mic", -100. - 195. * m, -66. - 207. * m, -1.);
                    s.reveal("B", 30., -305., 1.2);
                    s.reveal("C", -219., -119., 2.3);
                    s.reveal("board", -276., 57., 3.1);
                    s.reveal("call", 99., 90., 4.);
                }
                "voice" => {
                    s.reveal("mic", -275., -265., -1.);
                    s.reveal("B", 20., -290., 1.14);
                    s.reveal("C", -222., -82., 1.95);
                    s.reveal("meter", 15., 78., -1.);
                }
                "apps" => {
                    s.reveal(
                        "browser",
                        -100. - 125. * move_out,
                        -46. - 21. * move_out,
                        -1.,
                    );
                    s.reveal("call", 29., -226., 0.55);
                    s.reveal("headphones", 29., 85., 1.8);
                }
                "creative" => {
                    s.reveal("mic", -270., -287., -1.);
                    s.reveal("B", -270., -55., 0.65);
                    s.reveal("voc", 55., -155., 1.);
                    s.reveal("call", 60., 106., 2.);
                }
                "board" => {
                    pads = Some(c + vec2(-198., -102. - 139. * ease(t, 1., 1.7)));
                    s.reveal("board", -130., -21., 1.85);
                }
                _ => {}
            }
        }
        self.graph.links = s.links;
        self.app
            .showcase_patch(ui, &self.graph, &s.positions, &s.progress);
        if let Some(at) = pads {
            for i in 0..5 {
                let pt = at + vec2((i % 3) as f32 * 134., (i / 3) as f32 * 102.);
                let time = play - if i == 2 { 0.1 } else { 1.25 };
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_size(pt, vec2(128., 96.))),
                    |ui| {
                        self.app.showcase_pad(
                            ui,
                            i,
                            Some(time / self.app.clips[i].duration_secs as f32),
                        )
                    },
                );
            }
            cursor(
                ui,
                at + vec2(332. - 268. * ease(t, 1.8, 0.85), 58.),
                ease(t, 0., 0.8),
            );
        }
        if self.scene == "hero" {
            let appear = ease(t, 7.3, 0.85);
            if appear > 0. {
                p.rect_filled(r, 0., Color32::from_black_alpha((appear * 172.) as u8));
                let rect =
                    Rect::from_center_size(c + vec2(0., (1. - appear) * 350.), vec2(368., 151.));
                p.rect_filled(rect, 17., theme::CARD);
                let left = rect.min + vec2(24., 24.);
                for (i, label) in ["Microphone", "System default", "Mico Mic"]
                    .iter()
                    .enumerate()
                {
                    let selected = i == 2 && t > 8.65;
                    let at = left + vec2(0., i as f32 * 45.);
                    if selected {
                        p.rect_filled(
                            Rect::from_min_size(at - vec2(10., 10.), vec2(336., 39.)),
                            8.,
                            theme::ACCENT,
                        );
                    }
                    p.text(
                        at,
                        egui::Align2::LEFT_TOP,
                        *label,
                        egui::FontId::proportional(16.),
                        if selected { theme::BG } else { theme::TEXT },
                    );
                    if selected {
                        p.circle_filled(at + vec2(302., 10.), 5., theme::BG);
                    }
                }
                cursor(ui, left + vec2(200., 45. + 55. * ease(t, 8., 0.65)), appear);
            }
        }
        if !transparent && end < 1. {
            p.rect_filled(
                r,
                0.,
                theme::CANVAS.gamma_multiply(1. - ease((end - 0.5).abs(), 0., 0.5)),
            );
        }
    }
}

fn cursor(ui: &Ui, at: Pos2, alpha: f32) {
    let pts = [vec2(0., 0.), vec2(3., 23.), vec2(10., 16.), vec2(20., 14.)];
    ui.painter().add(egui::Shape::convex_polygon(
        pts.map(|d| at + d).to_vec(),
        Color32::WHITE.gamma_multiply(alpha),
        egui::Stroke::new(1., Color32::BLACK.gamma_multiply(alpha)),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shots_are_driven_by_absolute_time() {
        assert_eq!(ease(0., 1., 1.), 0.);
        assert_eq!(ease(1.5, 1., 1.), 0.5);
        assert_eq!(ease(3., 1., 1.), 1.);
        for scene in [
            "hero", "voice", "apps", "creative", "board", "meter", "record", "window",
        ] {
            let film = Film::new(scene);
            for portrait in [true, false] {
                assert_eq!(
                    film.width(0., portrait),
                    film.width(film.seconds as f32 - 1. / 60., portrait)
                );
            }
        }
    }
}
