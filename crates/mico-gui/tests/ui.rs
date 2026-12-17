//! UI tests: the window is driven through AccessKit (like a screen reader would) against a
//! mock daemon connection that records the requests it is asked to send.
//!
//! Controls on the Patch canvas are activated through their accessibility actions: the canvas
//! zooms, and egui reports their positions before its transform.
//!
//! These fixtures start on Patch: modules with their controls, an on/off light each, the
//! add menu, cables between ports. Sound Library shares sounds across nodes.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT, Queryable};
use mico_graph::{Endpoint, Graph, Node, NodeKind};
use mico_gui::{DaemonLink, Incoming, LinkState, MicoApp};
use mico_ipc::{
    ClipInfo, Device, EffectInfo, EffectStatus, Event, GraphInfo, Level, NodePatch, ParamInfo,
    ParamKind, Request, Response, RetriggerName, Status, Target, Widget,
};

#[derive(Clone, Default)]
struct Mock {
    sent: Rc<RefCell<Vec<Request>>>,
    inbox: Rc<RefCell<VecDeque<Incoming>>>,
    state: Rc<RefCell<Option<LinkState>>>,
}

impl DaemonLink for Mock {
    fn send(&mut self, req: Request) {
        self.sent.borrow_mut().push(req);
    }
    fn poll(&mut self) -> Vec<Incoming> {
        self.inbox.borrow_mut().drain(..).collect()
    }
    fn state(&self) -> LinkState {
        self.state.borrow().clone().unwrap_or(LinkState::Connected {
            backend: "mock".into(),
        })
    }
    fn set_power(&mut self, on: bool) {
        *self.state.borrow_mut() = Some(if on {
            LinkState::Connecting
        } else {
            LinkState::Off
        });
    }
}

impl Mock {
    fn push(&self, i: Incoming) {
        self.inbox.borrow_mut().push_back(i);
    }
    fn sent(&self) -> Vec<Request> {
        self.sent.borrow().clone()
    }
}

fn dev(name: &str, desc: &str, class: &str, api: &str) -> Device {
    Device {
        name: name.into(),
        description: desc.into(),
        class: class.into(),
        api: api.into(),
        is_default: false,
        kind: if name == "bluez_output.q30" {
            mico_graph::DeviceKind::Headphones
        } else {
            mico_graph::DeviceKind::infer(desc, name)
        },
    }
}

fn status(consumers: u32, warnings: Vec<String>) -> Status {
    Status {
        daemon_version: "0.1.0".into(),
        backend: "pipewire".into(),
        server: "PipeWire 1.6.9".into(),
        virtual_mic: "Mico Mic".into(),
        virtual_mic_node: "mico_mic".into(),
        virtual_mic_available: None,
        mic: Some(dev(
            "alsa_input.snowball",
            "Blue Snowball",
            "source",
            "alsa",
        )),
        monitor: Some(dev("bluez_output.q30", "soundcore Q30", "sink", "bluez5")),
        mic_muted: false,
        clips_muted: false,
        monitor_muted: false,
        levels: Target::ALL
            .iter()
            .map(|t| Level {
                target: *t,
                db: 0.0,
            })
            .collect(),
        consumers,
        mic_selection: "default".into(),
        monitor_selection: "default".into(),
        mic_listeners: vec![],
        latency_ms: 6.8,
        playing: vec![],
        warnings,
        mic_held: false,
    }
}

fn clip(id: &str, name: &str) -> ClipInfo {
    ClipInfo {
        bank: String::new(),
        emoji: None,
        id: id.into(),
        name: name.into(),
        file: format!("{id}.wav"),
        gain_db: 0.0,
        retrigger: RetriggerName::Restart,
        board: "board".into(),
        hotkey: Some("Ctrl+Alt+1".into()),
        color: Some("#ff8800".into()),
        duration_secs: 1.5,
        loaded: true,
        error: None,
        playing: false,
        preparing: None,
        streamed: false,
        favorite: None,
    }
}

/// The reference laptop size.
const LAPTOP: egui::Vec2 = egui::Vec2::new(1280.0, 800.0);

fn harness(mock: &Mock) -> Harness<'static, MicoApp> {
    harness_with(MicoApp::new(Box::new(mock.clone())), LAPTOP)
}

fn harness_with(app: MicoApp, size: egui::Vec2) -> Harness<'static, MicoApp> {
    let mut h = Harness::builder()
        .with_size(size)
        .build_ui_state(|ui, app: &mut MicoApp| app.draw(ui), app);
    h.run_steps(2);
    h
}

/// Mico's Input Sensitivity, as the daemon describes an instance of it.
fn gate(id: &str, threshold: f32, enabled: bool) -> EffectInfo {
    let p = |key: &str, name: &str, min: f32, max: f32, kind| ParamInfo {
        slider_max: None,
        key: key.into(),
        name: name.into(),
        min,
        max,
        default: min,
        unit: String::new(),
        kind,
        choices: vec![],
        widget: None,
        log: false,
    };
    let mut thr = p("0", "Threshold", -80.0, 0.0, ParamKind::Float);
    thr.widget = Some(Widget::Threshold);
    EffectInfo {
        note_input: false,
        native_editor: false,
        id: id.into(),
        plugin: "clap:site.paoloose.apps.mico.input-sensitivity".into(),
        name: "Input Sensitivity".into(),
        enabled,
        status: EffectStatus::Running,
        held_notes: vec![],
        params: vec![thr, p("1", "Automatic", 0.0, 1.0, ParamKind::Toggle)],
        values: vec![threshold, 0.0],
        meters: vec![],
    }
}

/// Two Input Sensitivity instances: B at −38 dB, C at −50 dB and bypassed.
fn with_gates(mock: &Mock) {
    mock.push(Incoming::Event(Event::Effects {
        effects: vec![gate("B", -38.0, true), gate("C", -50.0, false)],
    }));
}

/// The threshold bars (not their row labels).
fn thresholds() -> By<'static> {
    By::new()
        .label("Threshold")
        .role(egui::accesskit::Role::Slider)
}

/// The default patch with the two gates on the mic (Gate, then Gate 2, which is off).
fn patch() -> Graph {
    let mut g = mico_graph::default_graph();
    for (i, (id, name, on)) in [("B", "Gate", true), ("C", "Gate 2", false)]
        .into_iter()
        .enumerate()
    {
        let mut n = Node::new(
            id,
            NodeKind::plugin("clap:site.paoloose.apps.mico.input-sensitivity"),
        )
        .labelled(name);
        n.enabled = on;
        mico_graph::chain_insert(&mut g, i, n).unwrap();
    }
    g
}

fn graph_info(graph: Graph) -> GraphInfo {
    GraphInfo {
        graph,
        latency_ms: 6.8,
        problems: vec![],
        applications: vec![],
    }
}

fn loaded_with(
    mock: &Mock,
    consumers: u32,
    graph: Graph,
    clips: Vec<ClipInfo>,
) -> Harness<'static, MicoApp> {
    mock.push(Incoming::Event(Event::Status(status(consumers, vec![]))));
    mock.push(Incoming::Event(Event::Clips { clips }));
    mock.push(Incoming::Event(Event::Devices {
        devices: vec![
            dev("alsa_input.snowball", "Blue Snowball", "source", "alsa"),
            dev("bluez_output.q30", "soundcore Q30", "sink", "bluez5"),
        ],
    }));
    mock.push(Incoming::Event(Event::Graph(graph_info(graph))));
    with_gates(mock);
    harness(mock)
}

fn loaded(mock: &Mock, consumers: u32) -> Harness<'static, MicoApp> {
    loaded_with(
        mock,
        consumers,
        patch(),
        vec![clip("A1", "airhorn"), clip("B2", "bruh")],
    )
}

/// Shows the Soundboard tab called `name`.
fn tab(h: &mut Harness<'static, MicoApp>, name: &str) {
    h.get(By::new().role(egui::accesskit::Role::Tab).label(name))
        .click();
    h.run_steps(3);
}

/// The last `apply_graph` sent.
fn applied(mock: &Mock) -> Graph {
    mock.sent()
        .into_iter()
        .rev()
        .find_map(|r| match r {
            Request::ApplyGraph { graph, .. } => Some(graph),
            _ => None,
        })
        .expect("an apply_graph was sent")
}

/// Answers the last `apply_graph` as the daemon would.
fn accept(mock: &Mock, h: &mut Harness<'static, MicoApp>) {
    let mut g = applied(mock);
    g.revision += 1;
    mock.push(Incoming::GraphApplied(Ok(graph_info(g))));
    h.run_steps(3);
}

fn set_nodes(mock: &Mock) -> Vec<(String, NodePatch)> {
    mock.sent()
        .into_iter()
        .filter_map(|r| match r {
            Request::SetNode { node, patch } => Some((node, patch)),
            _ => None,
        })
        .collect()
}

// ------------------------------------------------------------------ patch

#[test]
fn the_patch_shows_every_node_as_a_module() {
    let mock = Mock::default();
    let h = loaded(&mock, 0);
    for name in [
        "Microphone",
        "Gate",
        "Gate 2",
        "Soundboard",
        "Mico Mic",
        "Headphones",
    ] {
        h.get_by_label(&format!("{name} module"));
    }
    // plugin controls are inside their modules
    assert_eq!(h.query_all(thresholds()).count(), 2);
    // cables end at labelled ports
    h.get_by_label("Microphone output");
    h.get_by_label("Mico Mic input");
}

#[test]
fn a_control_an_lfo_moves_is_locked_until_the_lfo_is_off() {
    let mock = Mock::default();
    let mut g = patch();
    let mut lfo = Node::new(
        "lfo-1",
        NodeKind::Lfo {
            target: mico_graph::ModTarget {
                target_node: Some("B".into()),
                target_param: Some("0".into()),
                min: -60.0,
                max: -30.0,
            },
            rate_hz: 1.0,
            shape: mico_graph::LfoShape::Sine,
            phase: 0.0,
            skew: 0.5,
        },
    );
    g.nodes.push(lfo.clone());
    let mut h = loaded_with(&mock, 0, g.clone(), vec![]);
    h.get_by_label("moved by LFO");
    let locked = |h: &Harness<'static, MicoApp>| {
        h.query_all(thresholds())
            .filter(|n| n.accesskit_node().is_disabled())
            .count()
    };
    // Gate 2 is off, so its threshold is disabled too; Gate's is now the LFO's
    assert_eq!(locked(&h), 2);
    h.get_by_label("LFO curve");
    // an LFO that is off lets go
    lfo.enabled = false;
    g.nodes.retain(|n| n.id != "lfo-1");
    g.nodes.push(lfo);
    mock.push(Incoming::Event(Event::Graph(graph_info(g))));
    h.run_steps(3);
    assert!(h.query_by_label("moved by LFO").is_none());
    assert_eq!(locked(&h), 1);
}

#[test]
fn the_light_turns_a_node_off_and_on() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Headphones on").click_accesskit();
    h.run_steps(2);
    assert_eq!(
        set_nodes(&mock),
        vec![(
            "headphones".to_string(),
            NodePatch {
                enabled: Some(false),
                ..NodePatch::default()
            }
        )]
    );
    // the bypassed gate shows as off and turns on
    let gate2 = h.get_by_label("Gate 2 on");
    assert_eq!(
        gate2.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    gate2.click_accesskit();
    h.run_steps(2);
    assert!(set_nodes(&mock).contains(&(
        "C".to_string(),
        NodePatch {
            enabled: Some(true),
            ..NodePatch::default()
        }
    )));
}

#[test]
fn a_level_changes_live_and_undo_restores_it() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    // the first Level bar is the microphone's
    // canvas controls are used through their accessibility actions (as a screen reader does)
    h.get_all_by_label("Level")
        .next()
        .unwrap()
        .increment_accesskit();
    h.run_steps(2);
    let sent = set_nodes(&mock);
    let (node, patch) = sent.last().expect("a level was sent");
    assert_eq!(node, "mic");
    assert!((patch.gain_db.unwrap() - 0.72).abs() < 0.001, "{patch:?}");
    h.get_by_label("Undo").click();
    h.run_steps(2);
    assert_eq!(
        set_nodes(&mock).last().unwrap(),
        &(
            "mic".to_string(),
            NodePatch {
                gain_db: Some(0.0),
                ..NodePatch::default()
            }
        )
    );
}

#[test]
fn the_add_menu_adds_any_module_and_undo_takes_it_away() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Add").click();
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::ListPlugins));
    h.get_by_label("Search modules").type_text("gain");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    h.key_press(egui::Key::Enter); // confirm placement
    h.run_steps(3);
    let g = applied(&mock);
    let gain = g
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Gain { .. }))
        .expect("a Gain node");
    assert!(g.links_to(&gain.id).next().is_none(), "added unconnected");
    accept(&mock, &mut h);
    h.get_by_label("Gain module");
    // the module has a position (desktop.toml), so it stays where it was added
    assert!(h.state().desktop.routing.contains_key(&gain.id));
    h.get_by_label("Undo").click();
    h.run_steps(2);
    assert!(
        applied(&mock)
            .nodes
            .iter()
            .all(|n| !matches!(n.kind, NodeKind::Gain { .. }))
    );
}

#[test]
fn the_add_menu_scrolls_freely_with_the_wheel() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    // a long list: thirty installed plugins
    let plugin = |i: usize| mico_ipc::PluginInfo {
        reference: format!("clap:test.fx{i}"),
        format: mico_ipc::PluginFormat::Clap,
        name: format!("Effect {i:02}"),
        vendor: "Test".into(),
        path: format!("/x/fx{i}.clap"),
        note_input: false,
        native_editor: false,
        audio_inputs: 2,
        sidechain_inputs: 0,
        audio_outputs: 2,
        params: vec![],
        meters: vec![],
        unsupported: None,
    };
    mock.push(Incoming::Reply(Response::Plugins(mico_ipc::PluginList {
        plugins: (0..30).map(plugin).collect(),
        ..Default::default()
    })));
    h.get_by_label("Add").click();
    h.run_steps(3);
    h.get_by_label("Effects").click_accesskit();
    h.run_steps(3);
    let entry = || {
        By::new()
            .role(egui::accesskit::Role::Button)
            .predicate(|n| n.label().is_some_and(|l| l.starts_with("Effect 00")))
    };
    let top = h.get(entry()).rect();
    h.hover_at(top.center());
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(10);
    let scrolled = h.get(entry()).rect();
    assert!(
        scrolled.top() < top.top() - 200.0,
        "the list stays where the wheel put it: {top:?} then {scrolled:?}"
    );
}

#[test]
fn a_renamed_module_keeps_its_name_on_enter_or_a_click_elsewhere() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    let rename = |h: &mut Harness<'static, MicoApp>, module: &str| {
        h.get_by_label(&format!("{module} actions"))
            .click_accesskit();
        h.run_steps(3);
        h.get_by_label("Rename").click();
        h.run_steps(3);
        let field = h.get(By::new().role(egui::accesskit::Role::TextInput));
        assert!(field.is_focused(), "the name field takes the keyboard");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run_steps(1);
    };
    let labels = |mock: &Mock| -> Vec<(String, Option<String>)> {
        set_nodes(mock)
            .into_iter()
            .filter_map(|(id, p)| p.label.map(|l| (id, l)))
            .collect()
    };

    rename(&mut h, "Gate");
    h.get(By::new().role(egui::accesskit::Role::TextInput))
        .type_text("Voice gate");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(labels(&mock), [("B".into(), Some("Voice gate".into()))]);
    assert!(
        h.query(By::new().role(egui::accesskit::Role::TextInput))
            .is_none()
    );

    rename(&mut h, "Soundboard");
    h.get(By::new().role(egui::accesskit::Role::TextInput))
        .type_text("Jingles");
    h.run_steps(2);
    // a click on empty canvas ends the edit and keeps the name
    h.get_by_label("Mico Mic module").click();
    h.run_steps(3);
    assert_eq!(
        labels(&mock).last(),
        Some(&("board".into(), Some("Jingles".into())))
    );
}

#[test]
fn several_instances_of_one_plugin_are_added_with_their_own_names() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    mock.push(Incoming::Reply(Response::Plugins(mico_ipc::PluginList {
        plugins: vec![mico_ipc::PluginInfo {
            reference: "clap:test.delay".into(),
            format: mico_ipc::PluginFormat::Clap,
            name: "Delay".into(),
            vendor: "Test".into(),
            path: "/x/delay.clap".into(),
            note_input: false,
            native_editor: false,
            audio_inputs: 2,
            sidechain_inputs: 0,
            audio_outputs: 2,
            params: vec![],
            meters: vec![],
            unsupported: None,
        }],
        ..Default::default()
    })));
    for expected in ["Delay", "Delay 2"] {
        h.get_by_label("Add").click();
        h.run_steps(3);
        h.get_by_label("Search modules").type_text("delay");
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(2);
        h.key_press(egui::Key::Enter); // confirm placement
        h.run_steps(3);
        let g = applied(&mock);
        assert!(g.nodes.iter().any(|n| n.title() == expected), "{expected}");
        accept(&mock, &mut h);
    }
}

#[test]
fn clicking_an_output_then_an_input_connects_them() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Microphone output").click_accesskit();
    h.run_steps(2);
    h.get_by_label("Headphones input").click_accesskit();
    h.run_steps(2);
    let g = applied(&mock);
    assert!(g.reaches(&Endpoint::new("mic", "out"), "headphones"));
    assert!(
        g.links
            .iter()
            .any(|l| l.from == Endpoint::new("mic", "out") && l.to.node == "headphones")
    );
}

#[test]
fn delete_removes_the_selected_module_and_bridges_its_cables() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Gate 2 module").click_accesskit();
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    let g = applied(&mock);
    assert!(g.node("C").is_none());
    assert!(
        g.reaches(&Endpoint::new("B", "out"), "call"),
        "the voice still reaches Mico Mic"
    );
    // Mico Mic cannot be deleted
    let before = mock.sent().len();
    accept(&mock, &mut h);
    h.get_by_label("Mico Mic module").click_accesskit();
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert!(
        !mock.sent()[before..]
            .iter()
            .any(|r| matches!(r, Request::ApplyGraph { .. })),
        "{:?}",
        &mock.sent()[before..]
    );
}

#[test]
fn a_collapsed_module_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("desktop.toml");
    let mock = Mock::default();
    mock.push(Incoming::Event(Event::Status(status(0, vec![]))));
    mock.push(Incoming::Event(Event::Graph(graph_info(patch()))));
    with_gates(&mock);
    let app = MicoApp::new(Box::new(mock.clone())).with_desktop_file(path.clone());
    let mut h = harness_with(app, LAPTOP);

    h.get_by_label("Collapse Gate").click_accesskit();
    h.run_steps(2);
    assert_eq!(
        h.query_all(thresholds()).count(),
        1,
        "its controls are hidden"
    );
    let saved = mico_gui::desktop::Desktop::load(&path);
    assert!(saved.collapsed.contains("B"));
    h.get_by_label("Expand Gate");
}

#[test]
fn a_refused_edit_shows_the_daemon_patch_again() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Gate 2 module").click_accesskit();
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    mock.push(Incoming::GraphApplied(Err("the routing changed".into())));
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::GetGraph));
    h.get_by_label("Gate 2 module");
    h.get_by_label_contains("the routing changed");
}

// ------------------------------------------------------------------ soundboards

#[test]
fn preview_only_requests_local_playback() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    tab(&mut h, "Sound Library");
    h.get_by_label("Only me").click();
    h.run_steps(2);
    h.get_by_label("Only me · airhorn").click_accesskit();
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::Record {
        action: mico_ipc::RecordAction::PreviewClip {
            clip: "A1".into(),
            monitor: "bluez_output.q30".into()
        }
    }));
    assert!(
        !mock
            .sent()
            .iter()
            .any(|r| matches!(r, Request::Play { .. }))
    );
}

#[test]
fn favorites_are_starred_on_pads_and_played_from_the_module() {
    let mock = Mock::default();
    let mut horn = clip("A1", "airhorn");
    horn.favorite = Some(0);
    let mut h = loaded_with(&mock, 0, patch(), vec![horn, clip("B2", "bruh")]);
    // the module plays a favorite
    h.get_by_label("airhorn").click_accesskit();
    h.run_steps(2);
    assert!(mock.sent().iter().any(|r| matches!(
        r,
        Request::Play { clip, .. } if clip == "A1"
    )));
    assert!(
        h.query_by_label("bruh").is_none(),
        "only favorites are in the module"
    );
    // a pad's star marks it
    tab(&mut h, "Sound Library");
    h.get_by_label("Favorite bruh").click_accesskit();
    h.run_steps(2);
    assert!(mock.sent().iter().any(|r| matches!(
        r,
        Request::UpdateClip { clip, patch } if clip == "B2" && patch.favorite == Some(true)
    )));
    h.get_all_by_label("Favorite airhorn")
        .next()
        .unwrap()
        .click_accesskit();
    h.run_steps(2);
    assert!(mock.sent().iter().any(|r| matches!(
        r,
        Request::UpdateClip { clip, patch } if clip == "A1" && patch.favorite == Some(false)
    )));
}

#[test]
fn library_plays_legacy_sounds_through_the_default_board() {
    let mock = Mock::default();
    let mut g = patch();
    g.nodes
        .push(Node::new("private", NodeKind::soundboard()).labelled("Private"));
    let mut secret = clip("P1", "whisper");
    secret.board = "private".into();
    let mut h = loaded_with(&mock, 0, g, vec![clip("A1", "airhorn"), secret]);
    tab(&mut h, "Sound Library");
    h.get_by_label("airhorn");
    h.get_by_label("whisper").click();
    h.run_steps(2);
    assert!(mock.sent().contains(&Request::Play {
        clip: "P1".into(),
        gain_db: None,
        board: Some("board".into())
    }));
    h.state_mut().desktop.last_board = Some("private".into());
    h.run_steps(2);
    h.get_by_label("airhorn").click();
    h.run_steps(2);
    assert!(mock.sent().contains(&Request::Play {
        clip: "A1".into(),
        gain_db: None,
        board: Some("private".into())
    }));
}

#[test]
fn empty_library_explains_how_to_add_clips() {
    let mock = Mock::default();
    let mut h = loaded_with(&mock, 0, patch(), vec![]);
    tab(&mut h, "Sound Library");
    h.get_by_label_contains("Drop audio, video or a folder");
    assert!(h.query_by_label_contains("Add applause").is_none());
    h.get_by_label("Add sounds…");
}

#[test]
fn clicking_a_pad_plays_the_clip() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    tab(&mut h, "Sound Library");
    h.get_by_label("airhorn").click();
    h.run_steps(2);
    assert!(
        mock.sent().contains(&Request::Play {
            clip: "A1".into(),
            gain_db: None,
            board: Some("board".into())
        }),
        "{:?}",
        mock.sent()
    );
}

#[test]
fn stop_all_button_stops_everything() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    tab(&mut h, "Sound Library");
    h.get_by_label("Stop all").click();
    h.run_steps(2);
    assert!(mock.sent().contains(&Request::StopAll));
}

#[test]
fn shows_whether_apps_are_using_the_virtual_mic() {
    let mock = Mock::default();
    let h = loaded(&mock, 0);
    h.get_by_label("Mico Mic ready");
    drop(h);
    let mock = Mock::default();
    let h = loaded(&mock, 2);
    h.get_by_label("Mico Mic in use");
    h.get_by_label_contains("In use · 2 apps");
}

#[test]
fn the_status_opens_session_details() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 1);
    h.get_by_label("Mico Mic in use").click();
    h.run_steps(3);
    h.get_by_label("Session details");
    h.get_by_label("1 app is using Mico Mic");
    h.get_by_label("6.8 ms engine latency");
    assert!(mock.sent().contains(&Request::Doctor));
    h.get_by_label("Close").click();
    h.run_steps(2);
    assert!(!h.state().session_open);
}

#[test]
fn settings_has_the_session_details() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 1);
    tab(&mut h, "Settings");
    h.get_by_label("Session").click();
    h.run_steps(3);
    h.get_by_label("Session details");
    assert!(h.query_by_label("Close").is_none(), "a tab, not a window");
}

#[test]
fn daemon_warnings_are_shown() {
    let mock = Mock::default();
    mock.push(Incoming::Event(Event::Status(status(
        0,
        vec!["Monitor output 'soundcore Q30' is Bluetooth".into()],
    ))));
    let h = harness(&mock);
    h.get_by_label_contains("is Bluetooth");
}

#[test]
fn disconnected_state_is_visible() {
    let mock = Mock::default();
    *mock.state.borrow_mut() = Some(LinkState::Disconnected(
        "the Mico daemon is not running".into(),
    ));
    let h = harness(&mock);
    h.get_by_label("Not connected");
}

#[test]
fn default_devices_keep_the_selection_and_identify_the_active_device() {
    let mock = Mock::default();
    let h = loaded(&mock, 0);
    for name in [
        "System default · Blue Snowball",
        "System default · soundcore Q30",
    ] {
        assert!(
            h.query_by_value(name).is_some() || h.query_by_label_contains(name).is_some(),
            "{name} not shown"
        );
    }
}

#[test]
fn playing_clips_are_tracked() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    mock.push(Incoming::Event(Event::ClipStarted { clip: "B2".into() }));
    h.run_steps(2);
    assert!(
        h.state()
            .clips
            .iter()
            .find(|c| c.id == "B2")
            .unwrap()
            .playing
    );
    assert!(h.query_by_label_contains("1 playing").is_none());
    mock.push(Incoming::Event(Event::ClipEnded { clip: "B2".into() }));
    h.run_steps(2);
    assert!(!h.state().clips.iter().any(|c| c.playing));
}

#[test]
fn editing_a_clip_sends_an_update() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    tab(&mut h, "Sound Library");
    h.get_by_label("bruh").click_secondary();
    h.run_steps(2);
    h.get_by_label("Edit…").click();
    h.run_steps(2);
    h.ctx
        .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    h.get_by_label("Choose emoji…").click();
    h.run_steps(2);
    let search = h.get(
        By::new()
            .role(egui::Role::TextInput)
            .predicate(|node| node.placeholder() == Some("Search emoji by name")),
    );
    search.click();
    search.type_text("woman singer: medium skin tone");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    h.get_by_label("Save").click();
    h.run_steps(2);
    let update = mock
        .sent()
        .into_iter()
        .find(|r| matches!(r, Request::UpdateClip { .. }))
        .expect("update sent");
    match update {
        Request::UpdateClip { clip, patch } => {
            assert_eq!(clip, "B2");
            assert_eq!(patch.name.as_deref(), Some("bruh"));
            assert_eq!(patch.emoji, Some(Some("👩🏽‍🎤".into())));
            assert_eq!(patch.board, None);
        }
        _ => unreachable!(),
    }
    assert!(h.state().editor.is_none());
}

#[test]
fn removing_a_clip_asks_for_confirmation() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    tab(&mut h, "Sound Library");
    h.get_by_label("airhorn").click_secondary();
    h.run_steps(2);
    h.get_by_label("Remove sound…").click();
    h.run_steps(2);
    assert!(
        !mock
            .sent()
            .iter()
            .any(|r| matches!(r, Request::RemoveClip { .. })),
        "removed without asking"
    );
    h.get_by_label("Remove").click();
    h.run_steps(2);
    assert!(
        mock.sent()
            .contains(&Request::RemoveClip { clip: "A1".into() })
    );
    assert_eq!(h.state().clips.len(), 1);
}

#[test]
fn only_audio_files_are_imported() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.state_mut()
        .import(vec!["/tmp/song.mp3".into(), "/tmp/notes.txt".into()]);
    h.run_steps(2);
    let imports: Vec<_> = mock
        .sent()
        .into_iter()
        .filter(|r| matches!(r, Request::ImportClip { .. }))
        .collect();
    assert_eq!(
        imports,
        vec![Request::ImportClip {
            path: "/tmp/song.mp3".into(),
            name: None,
            board: None,
        }]
    );
    h.get_by_label_contains("not a supported audio file");
}

#[test]
fn imported_clip_reply_adds_a_pad() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    tab(&mut h, "Sound Library");
    mock.push(Incoming::Reply(Response::Clip(clip("C3", "applause"))));
    h.run_steps(2);
    h.get_by_label("applause");
    h.get_by_label_contains("Added 'applause'");
}

#[test]
fn daemon_errors_are_reported() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    mock.push(Incoming::Error(
        "clip 'x' is not playable: still loading".into(),
    ));
    h.run_steps(2);
    h.get_by_label_contains("still loading");
}

#[test]
fn a_plugin_opens_in_its_own_window() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Gate actions").click_accesskit();
    h.run_steps(2);
    h.get_by_label("Open in a window").click();
    h.run_steps(3);
    assert!(h.state().fx.inspectors.contains("B"));
    assert_eq!(h.query_all(thresholds()).count(), 3);
}

#[test]
fn settings_change_the_mic_rescan_plugins_and_reset_the_layout() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.state_mut()
        .desktop
        .routing
        .insert("mic".into(), mico_gui::desktop::NodePos { x: 9.0, y: 9.0 });
    tab(&mut h, "Settings");
    let sent = mock.sent();
    assert!(sent.contains(&Request::GetSettings), "{sent:?}");
    assert!(sent.contains(&Request::ListPlugins), "{sent:?}");
    mock.push(Incoming::Reply(Response::Settings(mico_ipc::Settings {
        mic_open: "on-demand".into(),
        mic_channel_mode: "mono-mix".into(),
        log_level: "info".into(),
        config_file: "/home/u/.config/mico/config.toml".into(),
        log_file: None,
        tempo_bpm: 120.0,
        beats_per_bar: 4,
        beat_unit: 4,
    })));
    mock.push(Incoming::Reply(Response::Plugins(mico_ipc::PluginList {
        folders: [("clap".to_string(), vec!["/home/u/.clap".to_string()])].into(),
        ..Default::default()
    })));
    h.run_steps(3);

    assert!(h.query_by_label("Only while needed").is_none());
    h.get(By::new().role(egui::accesskit::Role::Slider).label("Tempo"))
        .increment_accesskit();
    h.run_steps(2);
    assert!(
        mock.sent().iter().any(|r| matches!(r,
            Request::SetSettings { patch } if patch.tempo_bpm.is_some_and(|t| t > 120.0))),
        "{:?}",
        mock.sent()
    );
    h.get_by_label("Plugins").click();
    h.run_steps(3);
    h.get_by_label("Rescan").click();
    h.run_steps(2);
    assert!(mock.sent().contains(&Request::RescanPlugins));
    h.get_by_label("Folders searched").click();
    h.run_steps(2);
    h.get_by_label("/home/u/.clap");

    h.get_by_label("Appearance").click();
    h.run_steps(3);
    h.get_by_label("Reset studio layout").click_accesskit();
    h.run_steps(2);
    assert!(h.state().desktop.routing.is_empty());
}

#[test]
fn a_value_can_be_typed_into_a_level_bar() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    // the first Level bar is the microphone's
    h.get_all_by_label("Level").next().unwrap().focus();
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let field = h.get_by_label("Level value");
    assert!(field.is_focused());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.get_by_label("Level value").type_text("-12 dB");
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let sent = set_nodes(&mock);
    let (node, patch) = sent.last().expect("a level was sent");
    assert_eq!(node, "mic");
    assert_eq!(patch.gain_db, Some(-12.0));
    assert!(h.query_by_label("Level value").is_none(), "typing ended");
}

#[test]
fn a_keyboard_module_sends_notes_from_its_keys() {
    let mock = Mock::default();
    let mut g = mico_graph::default_graph();
    g.nodes.push(Node::new("keys-1", NodeKind::Keyboard));
    let mut h = loaded_with(&mock, 0, g, vec![]);
    h.get_by_label("Keyboard module");
    // tapped as a screen reader would: a short note
    h.get_by_label("Keyboard C4").click_accesskit();
    h.run_steps(2);
    let notes: Vec<_> = mock
        .sent()
        .into_iter()
        .filter_map(|r| match r {
            Request::KeyboardNote {
                keyboard,
                pitch,
                velocity,
            } => Some((keyboard, pitch, velocity)),
            _ => None,
        })
        .collect();
    assert_eq!(
        notes,
        [
            ("keys-1".to_string(), 60, 100),
            ("keys-1".to_string(), 60, 0)
        ]
    );
}

#[test]
fn player_plays_only_one_sound_selected_across_collections() {
    let mock = Mock::default();
    let mut g = patch();
    g.nodes.push(Node::new("player-1", NodeKind::player()));
    let song = clip("S1", "first song");
    let mut other = clip("S2", "second song");
    other.bank = "Music".into();
    let mut h = loaded_with(&mock, 0, g, vec![song, other]);
    h.get_by_label("Choose a sound…").click_accesskit();
    h.run_steps(3);
    let search = h.get(
        By::new()
            .role(egui::Role::TextInput)
            .predicate(|node| node.placeholder() == Some("Search all sounds")),
    );
    search.type_text("music");
    h.run_steps(2);
    h.get(
        By::new()
            .label("second song")
            .predicate(|node| node.toggled().is_some()),
    )
    .click_accesskit();
    h.run_steps(3);
    assert_eq!(h.state().desktop.player_sounds["player-1"], "S2");
    h.get_by_label("Loop track").click_accesskit();
    h.run_steps(2);
    assert!(!mock.sent().iter().any(|r| matches!(
        r,
        Request::Play { .. } | Request::PlayTrack { .. } | Request::PlayPaused { .. }
    )));
    h.get_by_label("Play").click_accesskit();
    h.run_steps(2);
    assert!(mock.sent().contains(&Request::PlayTrack {
        clip: "S2".into(),
        board: "player-1".into(),
        secs: 0.,
        looping: true
    }));
}

#[test]
fn listening_apps_follow_the_current_reader_list() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 2);
    let mut live = status(2, vec![]);
    live.mic_listeners = vec!["Firefox".into(), "Discord".into()];
    mock.push(Incoming::Event(Event::Status(live)));
    h.run_steps(3);
    h.get_by_label("Listening apps").click_accesskit();
    h.run_steps(4);
    h.get_by_label("Firefox");
    h.get_by_label("Discord");
    mock.push(Incoming::Event(Event::Status(status(0, vec![]))));
    h.run_steps(3);
    h.get_by_label("No apps are listening right now.");
}

#[test]
fn record_from_module_uses_its_own_output() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Microphone actions").click_accesskit();
    h.run_steps(4);
    h.get_by_label("Record output").click();
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::Record {
        action: mico_ipc::RecordAction::Start {
            node: mico_graph::MIC.into()
        }
    }));
}

#[test]
fn recorder_picks_the_call_and_reviews_before_saving() {
    use mico_ipc::{RecordAction as A, Recording};
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Mico Mic actions").click_accesskit();
    h.run_steps(4);
    h.get_by_label("Record output").click();
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::Record {
        action: A::Start {
            node: mico_graph::CALL.into()
        }
    }));
    let mut t = Recording {
        node: mico_graph::CALL.into(),
        recording: true,
        paused: false,
        duration: 3.2,
        playing: false,
        position: 0.0,
        peaks: vec![],
        saving: false,
        saved: None,
        notice: None,
    };
    mock.push(Incoming::Event(Event::Recording {
        take: Some(t.clone()),
    }));
    h.run_steps(3);
    for paused in [true, false] {
        h.get_by_label(if paused {
            "Pause capture"
        } else {
            "Resume capture"
        })
        .click_accesskit();
        h.run_steps(3);
        assert!(mock.sent().contains(&Request::Record {
            action: A::SetPaused { paused }
        }));
        t.paused = paused;
        mock.push(Incoming::Event(Event::Recording {
            take: Some(t.clone()),
        }));
        h.run_steps(3);
    }
    h.get_by_label("Stop capture").click_accesskit();
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::Record { action: A::Stop }));
    t.recording = false;
    mock.push(Incoming::Event(Event::Recording { take: Some(t) }));
    h.run_steps(4);
    h.get_by_label("Seek recording");
    h.get_by_label("Play recording").click();
    h.run_steps(3);
    assert!(mock.sent().contains(&Request::Record { action: A::Play }));
    h.get_by_label("Save as…");
    assert!(h.query_by_label("Choose folder…").is_none());
    h.get_by_label("Discard").click_accesskit();
    h.run_steps(2);
    assert!(
        mock.sent()
            .contains(&Request::Record { action: A::Discard })
    );
}

#[test]
fn stale_daemon_requires_explicit_restart() {
    let mock = Mock::default();
    *mock.state.borrow_mut() = Some(LinkState::Incompatible("older daemon".into()));
    let mut h = harness(&mock);
    h.run_steps(3);
    h.get_by_label("older daemon");
    assert!(h.query_by_label("Record").is_none());
    assert!(mock.sent().is_empty());
    h.get_by_label("Restart audio server").click();
    h.run_steps(3);
    assert_eq!(mock.state(), LinkState::Connecting);
}

#[test]
fn spectrogram_is_a_live_meter_choice() {
    let mock = Mock::default();
    let mut g = mico_graph::default_graph();
    let id = g.add_node(NodeKind::meter());
    let mut h = loaded_with(&mock, 0, g, vec![]);
    h.get_by_value("Levels").click_accesskit();
    h.run_steps(3);
    h.get_by_label("Spectrogram").click_accesskit();
    h.run_steps(4);
    assert!(matches!(
        applied(&mock).node(&id).unwrap().kind,
        NodeKind::Meter {
            view: mico_graph::MeterView::Spectrogram
        }
    ));
    h.get_by_label("Meter spectrogram");
}

#[test]
fn voice_presets_address_clap_ids_even_if_the_host_sorts_controls() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    let mut voice = gate("B", 0., true);
    voice.plugin = "clap:site.paoloose.apps.mico.voice".into();
    voice.name = "Voice Tweaker".into();
    voice.params = (0..14)
        .filter(|i| !matches!(i, 5 | 6))
        .rev()
        .map(|i| {
            let mut p = voice.params[0].clone();
            p.key = i.to_string();
            p.name = format!("Voice control {i}");
            p.min = -12.;
            p.max = 100.;
            p
        })
        .collect();
    voice.values = vec![0.; 12];
    mock.push(Incoming::Event(Event::Effects {
        effects: vec![voice],
    }));
    h.run_steps(4);
    h.get_by_label("Choir").click_accesskit();
    h.run_steps(3);
    for (key, value) in [
        ("2", 85.),
        ("3", 7.),
        ("4", 54.),
        ("9", 100.),
        ("11", 1.),
        ("12", 3.),
    ] {
        assert!(mock.sent().contains(&Request::SetEffectParam {
            effect: "B".into(),
            key: key.into(),
            value
        }));
    }
}

#[test]
fn copying_a_plugin_uses_its_live_values_and_bypass_state() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Gate 2 module").click_accesskit();
    h.run_steps(2);
    h.event(egui::Event::Copy);
    h.run_steps(2);
    h.event(egui::Event::Paste("Mico patch selection".into()));
    h.run_steps(2);
    let g = applied(&mock);
    let copy = g.nodes.last().unwrap();
    assert_ne!(copy.id, "C");
    assert!(!copy.enabled);
    let NodeKind::Plugin { params, .. } = &copy.kind else {
        panic!("expected plugin")
    };
    assert_eq!(params["0"], -50.);
    assert!(
        g.links
            .iter()
            .all(|l| l.to.node != copy.id && l.from.node != copy.id)
    );
}

#[test]
fn patch_controls_mute_the_selected_scope_without_a_check_mode() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 1);
    assert!(h.query_by_label("Check level").is_none());
    assert!(h.query_by_label("Mute Mico Mic").is_none());
    h.get_by_label("Record");
    assert!(h.query_by_label("Mix").is_none());
    h.get_by_label("Studio Mode").click();
    h.run_steps(3);
    h.get_by_label("Mute voice").click();
    h.run_steps(2);
    assert!(mock.sent().iter().any(|r|matches!(r,Request::SetNode{node,patch} if node==mico_graph::MIC && patch.enabled==Some(false))));
    assert!(
        !mock
            .sent()
            .iter()
            .any(|r| matches!(r, Request::HoldMic { .. }))
    );
    h.get_by_label("Mute output").click();
    h.run_steps(2);
    assert!(mock.sent().iter().any(|r|matches!(r,Request::SetNode{node,patch} if node==mico_graph::CALL && patch.enabled==Some(false))));
    assert!(h.query_by_label("Unmute Mico Mic").is_none());
    h.get_by_label("Turn off").click();
    h.run_steps(2);
    h.get_by_label("Turn off device");
}

#[test]
fn fresh_profile_starts_in_patch_and_restores_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("desktop.toml");
    let mock = Mock::default();
    let app = || MicoApp::new(Box::new(mock.clone())).with_desktop_file(path.clone());
    mock.push(Incoming::Event(Event::Status(status(0, vec![]))));
    mock.push(Incoming::Event(Event::Graph(graph_info(patch()))));
    let mut h = harness_with(app(), egui::vec2(480., 420.));
    assert_eq!(h.state().view, mico_gui::shell::View::Patch);
    assert!(h.query_by_label("Mix").is_none());
    h.get_by_label("Studio Mode").click();
    h.run_steps(3);
    assert_eq!(app().view, mico_gui::shell::View::Patch);
}

#[test]
fn module_picker_searches_by_purpose_and_remembers_favorites() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Add").click();
    h.run_steps(3);
    h.get_by_label("Search modules").type_text("visualizer");
    h.run_steps(3);
    h.get_by_label("Favorite Meter").click_accesskit();
    h.run_steps(2);
    assert!(h.state().desktop.favorite_modules.contains("Meter"));
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    h.key_press(egui::Key::Enter); // confirm placement
    h.run_steps(3);
    assert!(
        applied(&mock)
            .nodes
            .iter()
            .any(|n| matches!(n.kind, NodeKind::Meter { .. }))
    );
}

#[test]
fn named_output_does_not_borrow_the_previous_headphones_label() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Headphones on");
    let speakers = dev("alsa.speakers", "Desk speakers", "sink", "alsa");
    let mut selected = status(0, vec![]);
    selected.monitor_selection = speakers.name.clone();
    // The active endpoint can lag behind selection while the stream changes.
    mock.push(Incoming::Event(Event::Devices {
        devices: vec![speakers],
    }));
    mock.push(Incoming::Event(Event::Status(selected)));
    h.run_steps(3);
    h.get_by_label("Speakers on");
    assert!(h.query_by_label("Headphones on").is_none());
}

#[test]
fn creating_and_selecting_scenes_switches_immediately() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Scene: Default").click();
    h.run_steps(3);
    let field = || {
        By::new()
            .role(egui::Role::TextInput)
            .predicate(|n| n.placeholder() == Some("Scene name"))
    };
    h.get(field()).click();
    h.run_steps(2);
    h.get(field()).type_text("Voice session");
    h.run_steps(2);
    h.get_by_label("Create").click_accesskit();
    h.run_steps(2);
    assert!(mock.sent().iter().any(
        |r| matches!(r, Request::RecallScene { graph,.. } if *graph==mico_graph::studio_graph())
    ));
    assert!(h.state().desktop.previous_scene.is_none());
    h.get_by_label("Scene: Default");
    mock.push(Incoming::GraphApplied(Ok(graph_info(
        mico_graph::studio_graph(),
    ))));
    h.run_steps(2);
    assert!(h.state().desktop.previous_scene.is_some());
    h.get_by_label("Scene: Voice session").click();
    h.run_steps(3);
    h.get_by_label("Default").click_accesskit();
    h.run_steps(2);
    assert!(
        matches!(mock.sent().iter().rev().find(|r|matches!(r,Request::RecallScene{..})),Some(Request::RecallScene{graph,..}) if *graph==patch())
    );
}

#[test]
fn unplugged_device_keeps_its_friendly_name() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    let mut s = status(0, vec![]);
    s.monitor_selection = s.monitor.take().unwrap().name;
    mock.push(Incoming::Event(Event::Devices { devices: vec![] }));
    mock.push(Incoming::Event(Event::Status(s)));
    h.run_steps(3);
    assert!(
        h.query_by_value("soundcore Q30").is_some()
            || h.query_by_label_contains("soundcore Q30").is_some()
    );
    assert!(h.query_by_label_contains("bluez_output.q30").is_none());
}

#[test]
fn toolbar_records_the_call_bus() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Record").click();
    h.run_steps(3);
    h.get_by_label("Record Mico Mic").click_accesskit();
    h.run_steps(2);
    assert!(mock.sent().contains(&Request::Record {
        action: mico_ipc::RecordAction::Start {
            node: mico_graph::CALL.into()
        }
    }));
}

#[test]
fn live_deck_moves_effects_in_the_running_graph() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Studio Mode").click();
    h.run_steps(3);
    h.get_by_label("Move Gate later").click_accesskit();
    h.run_steps(3);
    assert_eq!(mico_graph::mic_chain(&applied(&mock)).unwrap(), ["C", "B"]);
}

#[test]
fn meter_selection_only_changes_analysis() {
    let mock = Mock::default();
    let graph = mico_graph::studio_graph();
    let mut h = loaded_with(&mock, 0, graph, vec![]);
    h.get_by_label("Meter sources").click_accesskit();
    h.run_steps(3);
    h.get(By::new().role(egui::Role::Button).label("Mico Mic"))
        .click_accesskit();
    h.run_steps(2);
    let applied = applied(&mock);
    assert!(applied.links_from(mico_graph::CALL).next().is_none());
    assert_eq!(applied.links, mico_graph::default_graph().links);
}

#[test]
fn tour_opens_the_effect_browser_without_changing_the_patch() {
    let mock = Mock::default();
    let mut h = loaded_with(&mock, 0, mico_graph::studio_graph(), vec![]);
    h.state_mut().show_guide = true;
    h.run_steps(4);
    h.get_by_label("Next").click_accesskit();
    h.run_steps(3);
    h.get_by_label("Compressor").click_accesskit();
    h.run_steps(4);
    h.get_by_label("Search modules");
    assert!(mock.sent().contains(&Request::ListPlugins));
    assert!(
        !mock
            .sent()
            .iter()
            .any(|r| matches!(r, Request::ApplyGraph { .. }))
    );
}

#[test]
fn missing_external_rnnoise_requires_an_explicit_replacement() {
    let mock = Mock::default();
    let mut g = patch();
    let old = "lv2:https://github.com/werman/noise-suppression-for-voice#mono";
    let bundled = "clap:site.paoloose.apps.mico.noise";
    let n = g.node_mut("B").unwrap();
    n.kind = NodeKind::plugin(old);
    n.enabled = false;
    let mut h = loaded_with(&mock, 0, g.clone(), vec![]);
    let mut missing = gate("B", 0., false);
    missing.plugin = old.into();
    missing.status = EffectStatus::Missing;
    mock.push(Incoming::Event(Event::Effects {
        effects: vec![missing],
    }));
    mock.push(Incoming::Reply(Response::Plugins(mico_ipc::PluginList{
        plugins:vec![serde_json::from_value(serde_json::json!({
            "reference":bundled, "format":"clap","name":"Noise Suppression","path":"noise.clap","audio_inputs":1,"audio_outputs":1,"params":[]
        })).unwrap()],..Default::default()
    })));
    h.run_steps(4);
    assert!(
        !mock
            .sent()
            .iter()
            .any(|r| matches!(r, Request::ApplyGraph { .. }))
    );
    h.get_by_label("Use Mico Noise Suppression")
        .click_accesskit();
    h.run_steps(2);
    let next = applied(&mock);
    assert_eq!(next.links, g.links);
    assert!(!next.node("B").unwrap().enabled);
    assert_eq!(next.node("B").unwrap().kind, NodeKind::plugin(bundled));
}

#[test]
fn rename_current_keeps_the_running_audio_graph() {
    let mock = Mock::default();
    let mut h = loaded(&mock, 0);
    h.get_by_label("Scene: Default").click();
    h.run_steps(3);
    h.get_by_label("Rename current").click_accesskit();
    h.run_steps(2);
    let field = || By::new().role(egui::Role::TextInput);
    h.get(field()).click();
    h.run_steps(2);
    h.get(field()).type_text("Voice");
    h.run_steps(2);
    h.get_by_label("Rename").click_accesskit();
    h.run_steps(3);
    assert_ne!(h.state().desktop.active_scene, "Default");
    assert!(
        !mock
            .sent()
            .iter()
            .any(|r| matches!(r, Request::RecallScene { .. }))
    );
}
