//! Timelines use absolute seconds, with positions in desktop points relative
//! to the camera. Shots can overlap without depending on host frame times.
use crate::{audio::Frame, support};
use egui::{Color32, Pos2, Rect, Ui, vec2};
use mico_graph::{Endpoint, LfoShape, MeterView, ModTarget};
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
        let u = ((self.t - start) / 0.32).clamp(0., 1.) - 1.;
        let shown = 1. + u * u * (2.6 * u + 1.6);
        if self.t >= start {
            self.positions
                .insert(id.into(), self.origin + vec2(x, y + 36. * (1. - shown)));
        }
    }
    fn connect(&mut self, from: &str, to: &str, port: &str, start: f32) {
        if self.t < start {
            return;
        }
        self.links.push(Link::new(
            &format!("{from}-{to}"),
            (from, if from == "keys" { "notes" } else { "out" }),
            (to, port),
        ));
        self.progress.push(ease(self.t, start, 0.36));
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
        app.showcase_starters();
        app.fx.plugins = Some(support::plugin_list());
        graph.nodes.push(Node::new(
            "voc",
            NodeKind::Vocoder {
                settings: Default::default(),
            },
        ));
        if scene == "voice" {
            graph.nodes.push(Node::new(
                "before",
                NodeKind::Meter {
                    view: MeterView::Spectrogram,
                },
            ));
        }
        if scene == "creative" {
            graph.nodes.push(Node::new("keys", NodeKind::Keyboard));
        }
        if scene == "lfo" {
            graph.nodes.push(Node::new(
                "lfo",
                NodeKind::Lfo {
                    target: ModTarget {
                        target_node: Some("B".into()),
                        target_param: Some("0".into()),
                        min: 18.,
                        max: 82.,
                    },
                    shape: LfoShape::Sine,
                    rate_hz: 0.5,
                    phase: 0.,
                    skew: 0.5,
                },
            ));
        }
        for e in &mut app.fx.effects {
            let node = graph.nodes.iter_mut().find(|n| n.id == e.id).unwrap();
            let (id, name, key, value) = match (scene, e.id.as_str()) {
                ("creative" | "lfo", "B") => ("vital", "Vital", "Cutoff", 62.),
                (_, "B") => ("rnnoise-ladspa", "RNNoise", "VAD threshold", 74.25),
                _ => ("lsp-compressor-mono", "Compressor Mono", "Threshold", -24.),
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
            if let NodeKind::Plugin {
                plugin,
                source,
                notes,
                ..
            } = &mut node.kind
            {
                let catalog = mico_registry::bundled();
                let entry = catalog
                    .plugins
                    .iter()
                    .find(|p| p.id == id)
                    .expect("showcase plugin in registry");
                plugin.clone_from(&entry.reference);
                e.plugin.clone_from(plugin);
                *source = Some(id == "vital");
                *notes = id == "vital";
                e.note_input = *notes;
            }
        }
        Self {
            app,
            clock,
            graph,
            scene: scene.into(),
            seconds: match scene {
                "hero" => 8,
                "drop" | "lfo" => 4,
                _ => 7,
            },
        }
    }
    pub fn width(&self, t: f32, portrait: bool) -> f32 {
        let t = if self.seconds as f32 - t < 0.22 {
            0.
        } else {
            t
        };
        if portrait {
            return match self.scene.as_str() {
                "hero" => 535. + 105. * ease(t, 0.6, 0.48) - 135. * ease(t, 5., 0.5),
                "board" | "drop" => 450.,
                "apps" => 565.,
                "creative" => 645.,
                "voice" => 645.,
                "lfo" => 495.,
                _ => 520.,
            };
        }
        match self.scene.as_str() {
            "hero" => 670. + 460. * ease(t, 0.6, 0.52) - 390. * ease(t, 5., 0.55),
            "voice" => 1130.,
            "creative" => 1140.,
            "board" => 520. + 240. * ease(t, 0.76, 0.44),
            "drop" => 485.,
            "apps" => 875.,
            "lfo" => 645.,
            "library" => 650.,
            "window" => 1280.,
            "record" => 790.,
            "meter" => 520.,
            _ => unreachable!(),
        }
    }

    fn measurements(&mut self, t: f32, sample: f32) {
        let frame = Frame::at(sample);
        let mic = frame.level(0);
        let clean = frame.level(1);
        let comp = frame.level(2);
        let synth = frame.level(3);
        let music = frame.level(4);
        let creative = self.scene == "creative";
        let apps = self.scene == "apps";
        let (clean_at, compress_at) = if self.scene == "hero" {
            (1.6, 2.75)
        } else {
            (1.8, 3.9)
        };
        let stage = if t < clean_at {
            0
        } else if t < compress_at {
            1
        } else {
            2
        };
        let output = if apps {
            music
        } else if creative {
            synth
        } else {
            frame.level(stage)
        };
        let m = &mut self.app.meters;
        m.mic = mic;
        m.output = output;
        m.monitor = music;
        m.clips = music;
        m.effects.clear();
        for (id, level) in [
            ("mic", mic),
            ("board", music),
            ("browser", music),
            ("voc", synth),
            ("B", if creative { synth } else { clean }),
            ("C", comp),
        ] {
            m.ports.insert(Endpoint::new(id, "out"), level);
        }
        for (id, level) in [
            ("before", mic),
            ("meter", if self.scene == "meter" { mic } else { output }),
            ("call", output),
            ("headphones", music),
            ("B", mic),
            ("C", clean),
        ] {
            m.ports.insert(Endpoint::new(id, "in"), level);
        }
        m.mixes.insert("call".into(), output);
        m.mixes.insert("headphones".into(), music);
        for (id, source) in [("before", 0), ("meter", 1)] {
            let Some(node) = self.graph.node_mut(id) else {
                continue;
            };
            let (view, data) = match self.scene.as_str() {
                "voice" => {
                    node.label = Some(
                        if source == 0 {
                            "Your mic"
                        } else if stage == 2 {
                            "Compressed"
                        } else {
                            "Noise reduced"
                        }
                        .into(),
                    );
                    (
                        if stage == 2 {
                            MeterView::Levels
                        } else {
                            MeterView::Spectrogram
                        },
                        frame.spectrum(source),
                    )
                }
                "creative" => (MeterView::Spectrum, frame.spectrum(2)),
                "apps" => (MeterView::Stereo, frame.stereo()),
                _ => (MeterView::Scope, frame.scope()),
            };
            node.kind = NodeKind::Meter { view };
            m.views.insert(id.into(), data);
        }
        if self.scene == "lfo" {
            let phase = (t * 0.5).fract();
            let value = 18. + 64. * LfoShape::Sine.at(phase.into()) as f32;
            m.modulators
                .insert("lfo".into(), mico_ipc::ModulatorMeter { phase, value });
            self.app
                .fx
                .effects
                .iter_mut()
                .find(|e| e.id == "B")
                .unwrap()
                .values[0] = value;
        }
        self.app
            .showcase_meters(&self.graph, (creative && t > 1.).then(|| frame.note()));
    }

    pub fn draw(&mut self, ui: &mut Ui, t: f32, transparent: bool) {
        let r = ui.ctx().content_rect();
        let c = r.center();
        let end = self.seconds as f32 - t;
        // Dissolve through the canvas at the loop boundary. Reset at full opacity
        // so clips and cursor gestures never run backwards.
        let t = if end < 0.22 { 0. } else { t };
        self.clock.set(t);
        let portrait = r.height() > r.width();

        if self.scene == "library" {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(Rect::from_center_size(c, vec2(625., 274.))),
                |ui| {
                    self.app
                        .showcase_library(ui, &mico_registry::bundled().plugins)
                },
            );
            return;
        }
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
        let play = match self.scene.as_str() {
            "hero" => (t - 3.25).max(0.),
            "board" if t > 3.35 => t - 3.35,
            _ => (t - 0.6).max(0.),
        };

        let drop = self.scene == "drop";
        let clip_time = |i| {
            play - if drop {
                1.1
            } else if i == 2 {
                0.1
            } else {
                1.05
            }
        };
        let mut playing = vec![];
        for (i, clip) in self.app.clips.iter_mut().enumerate() {
            let time = clip_time(i);
            clip.playing = ((i == 0 && self.scene != "drop") || i == 2)
                && time > 0.
                && time < clip.duration_secs as f32;
            if clip.playing {
                playing.push(PlaybackInfo {
                    id: i as u64 + 1,
                    clip: clip.id.clone(),
                    state: PlaybackState::Playing,
                    position_secs: time.into(),
                    duration_secs: clip.duration_secs,
                    looping: false,
                    gain_db: -3. - 24. * ease(play, 1.42, 0.6),
                    board: "board".into(),
                    underruns: 0,
                });
            }
        }
        self.app.showcase_playbacks(playing);
        if self.scene == "window" {
            self.app.draw(ui);
            return;
        }
        match self.scene.as_str() {
            "hero" | "voice" => {
                let hero = self.scene == "hero";
                let first = ease(t, if hero { 0.6 } else { 0.8 }, 0.46);
                let second = ease(t, if hero { 1.75 } else { 3. }, 0.42);
                let mid = if hero { 2.12 } else { 3.37 };
                let first_at = if hero { 1.00 } else { 1.15 };
                if portrait {
                    s.reveal("mic", -244. - 35. * first, -140. - 190. * first, -1.);
                    s.reveal("B", 12., -330., first_at);
                    s.reveal("C", -273., -114., mid);
                    s.reveal(
                        "call",
                        42.,
                        -63. + (if hero { 159. } else { 0. }) * second,
                        -1.,
                    );
                    if hero {
                        s.reveal("board", -277., 105., 2.8);
                    } else {
                        s.reveal("before", -282., 83., 0.33);
                        s.reveal("meter", 24., 83., 1.8);
                    }
                } else {
                    let y = if hero {
                        -70. - 126. * first
                    } else {
                        -225. - 22. * first
                    };
                    s.reveal("mic", -273. - 246. * first, y, -1.);
                    s.reveal("B", -125. - 144. * second, y, first_at);
                    s.reveal("C", 29., y, mid);
                    s.reveal(
                        "call",
                        74. + 250. * first,
                        y + if hero { 110. * second } else { 0. },
                        -1.,
                    );
                    if hero {
                        s.reveal("board", -141., 46., 2.8);
                    } else {
                        s.reveal("before", -334., -26., 0.33);
                        s.reveal("meter", 68., -26., 1.8);
                    }
                }
                if t < first_at {
                    s.connect("mic", "call", "in", -1.);
                } else {
                    s.connect("mic", "B", "in", first_at);
                    if t < mid {
                        s.connect("B", "call", "in", first_at + 0.3);
                    } else {
                        s.connect("B", "C", "in", mid);
                        s.connect("C", "call", "in", mid + 0.3);
                    }
                }
                if hero {
                    s.connect("board", "call", "in", 3.1);
                } else {
                    s.connect("mic", "before", "in", 0.4);
                    s.connect(
                        if t < mid { "B" } else { "C" },
                        "meter",
                        "in",
                        if t < mid { 1.83 } else { 3.69 },
                    );
                }
            }
            "apps" => {
                if portrait {
                    s.reveal("browser", -248., -267., -1.);
                    s.reveal("call", 22., -280., 0.3);
                    s.reveal("headphones", 22., -21., 1.55);
                    s.reveal("meter", -258., -11., 2.7);
                } else {
                    s.reveal("browser", -401., -73., -1.);
                    s.reveal("call", 181., -205., 0.3);
                    s.reveal("headphones", 181., 40., 1.55);
                    s.reveal("meter", -132., -129., 2.7);
                }
                s.connect("browser", "call", "in", 0.6);
                s.connect("browser", "headphones", "in", 1.85);
                s.connect("browser", "meter", "in", 2.94);
            }
            "creative" => {
                if portrait {
                    s.reveal("keys", -286., -332., -1.);
                    s.reveal("B", 1., -335., 0.4);
                    s.reveal("mic", -282., -101., 1.1);
                    s.reveal("voc", 49., -106., 1.48);
                    s.reveal("call", 62., 161., 2.36);
                    s.reveal("meter", -245., 87., 2.93);
                } else {
                    s.reveal("keys", -533., -8., -1.);
                    s.reveal("B", -275., 15., 0.4);
                    s.reveal("mic", -275., -227., 1.1);
                    s.reveal("voc", 44., -191., 1.48);
                    s.reveal("call", 321., -182., 2.36);
                    s.reveal("meter", 98., -13., 2.93);
                }
                s.connect("keys", "B", "notes", 0.66);
                s.connect("mic", "voc", "voice", 1.62);
                s.connect("B", "voc", "carrier", 1.98);
                s.connect("voc", "call", "in", 2.59);
                s.connect("B", "meter", "in", 3.12);
            }
            "lfo" => {
                if portrait {
                    s.reveal("lfo", -175., -271., -1.);
                    s.reveal("B", -72., 66., -1.);
                } else {
                    s.reveal("lfo", -284., -145., -1.);
                    s.reveal("B", 31., -55., -1.);
                }
            }
            "board" => {
                let slide = ease(t, 0.76, 0.44);
                if portrait {
                    pads = Some(c + vec2(-198., -102. - 142. * slide));
                    s.reveal("board", -130., -18., 1.05);
                } else {
                    pads = Some(c + vec2(-198. - 157. * slide, -102.));
                    s.reveal("board", 90., -125., 1.05);
                }
            }
            "drop" => pads = Some(c + vec2(-198., -100.)),
            "meter" => s.reveal("meter", -130., -125., -1.),
            "record" => {
                let peaks: Vec<u8> = (0..240)
                    .map(|i| {
                        (255. * 10f32.powf(Frame::at(i as f32 / 30.).level(0).peak / 20.)) as u8
                    })
                    .collect();
                self.app.showcase_record(ui, t, &peaks);
            }
            _ => unreachable!(),
        }
        self.graph.links = s.links;
        // Rebuild both histories from the same preceding three seconds on
        // a view change, so the comparison is aligned from the first frame.
        if (t == 0. || (t - 3.9).abs() < 0.005) && self.scene == "voice" {
            self.app.showcase_reset();
            for i in 0..180 {
                self.measurements(t, (t + 5. + i as f32 / 60.) % 8.);
            }
        }
        self.measurements(t, t);
        self.app
            .showcase_patch(ui, &self.graph, &s.positions, &s.progress);
        if let Some(at) = pads {
            for i in 0..5 {
                if drop && i == 2 && t < 1.25 {
                    continue;
                }
                let pt = at + vec2((i % 3) as f32 * 134., (i / 3) as f32 * 102.);
                let time = clip_time(i);
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_size(pt, vec2(128., 96.))),
                    |ui| {
                        self.app.showcase_pad(
                            ui,
                            i,
                            (self.app.clips[i].playing)
                                .then_some(time / self.app.clips[i].duration_secs as f32),
                        )
                    },
                );
            }
            if drop {
                let pos = (at + vec2(64., 152.)).lerp(at + vec2(332., 46.), ease(t, 0.25, 0.93));
                if t < 1.25 {
                    let file = Rect::from_center_size(pos, vec2(138., 39.));
                    p.rect_filled(file, 9., theme::ACCENT);
                    p.text(
                        pos,
                        egui::Align2::CENTER_CENTER,
                        "applause.wav",
                        egui::FontId::proportional(16.),
                        theme::BG,
                    );
                }
                cursor(ui, pos + vec2(39., 10.), 1.);
            } else {
                cursor(
                    ui,
                    at + vec2(332. - 268. * ease(play, 0.5, 0.46), 58.),
                    ease(t, 0., 0.28),
                );
            }
        }
        if self.scene == "hero" {
            let appear = ease(t, 5.13, 0.34);
            if appear > 0. {
                p.rect_filled(r, 0., Color32::from_black_alpha((appear * 172.) as u8));
                let rect =
                    Rect::from_center_size(c + vec2(0., (1. - appear) * 44.), vec2(368., 151.));
                p.rect_filled(rect, 17., theme::CARD);
                let left = rect.min + vec2(24., 24.);
                for (i, label) in ["Microphone", "System default", "Mico Mic"]
                    .iter()
                    .enumerate()
                {
                    let selected = i == 2 && t > 6.12;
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
                cursor(
                    ui,
                    left + vec2(200., 45. + 55. * ease(t, 5.63, 0.45)),
                    appear,
                );
            }
        }
        if !transparent && end < 0.44 {
            p.rect_filled(
                r,
                0.,
                theme::CANVAS.gamma_multiply(1. - ease((end - 0.22).abs(), 0., 0.22)),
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
            "hero", "voice", "apps", "creative", "board", "meter", "record", "window", "drop",
            "lfo", "library",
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

    #[test]
    fn native_patches_route_each_stage() {
        let ctx = egui::Context::default();
        mico_gui::theme::apply(&ctx);
        for scene in ["voice", "creative", "apps", "hero", "lfo"] {
            let mut film = Film::new(scene);
            for t in [0., 2., 4.5] {
                ctx.run_ui(Default::default(), |ui| film.draw(ui, t, false))
                    .textures_delta
                    .clear();
                let graph = &film.graph;
                for problem in mico_graph::validate(graph) {
                    assert_ne!(
                        problem.severity,
                        mico_graph::Severity::Error,
                        "{scene} at {t}: {problem}"
                    );
                }
                let wired = |from: &str, to: &str| {
                    graph
                        .links
                        .iter()
                        .any(|link| link.from.node == from && link.to.node == to)
                };
                match scene {
                    "voice" if t == 0. => assert!(wired("mic", "call")),
                    "voice" if t == 2. => {
                        assert!(wired("mic", "B") && wired("B", "call") && !wired("mic", "call"))
                    }
                    "voice" => assert!(
                        wired("B", "C")
                            && wired("C", "call")
                            && wired("C", "meter")
                            && !wired("B", "call")
                    ),
                    "creative" if t > 4. => assert!(
                        wired("keys", "B")
                            && wired("B", "voc")
                            && wired("mic", "voc")
                            && wired("voc", "call")
                    ),
                    _ => {}
                }
            }
        }
    }
}
