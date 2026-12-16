//! Performance panel for the bundled mono processor. Address CLAP ids, not row order.
use crate::theme::Hint as _;
use crate::{
    app::MicoApp,
    theme::{self, Category},
    widgets::ValueBar,
};
use egui::{Align2, Color32, FontId, Sense, Stroke, Ui, vec2};
use mico_ipc::EffectInfo;

// Indexed by stable CLAP id. 5 and 6 were removed.
const PRESETS: &[(&str, [f32; 14])] = &[
    (
        "Clean",
        [0., 0., 0., 7., 0., 0., 0., 0., 0., 100., 0., 0., 0., 35.],
    ),
    (
        "Deep",
        [-4., -2., 0., 7., 0., 0., 0., 0., 12., 100., 0., 0., 0., 35.],
    ),
    (
        "Choir",
        [
            0., 0., 85., 7., 54., 0., 0., 12., 33., 100., 0., 1., 3., 35.,
        ],
    ),
    (
        "Hard tune",
        [0., 0., 100., 7., 0., 0., 0., 9., 15., 100., 0., 0., 0., 0.],
    ),
];

impl MicoApp {
    pub(super) fn voice_panel(&mut self, ui: &mut Ui, i: usize, e: &EffectInfo) {
        let tint = Category::Effects.color();
        ui.horizontal_wrapped(|ui| {
            for &(label, values) in PRESETS {
                let selected = e.params.iter().zip(&e.values).all(|(p, v)| {
                    p.key.parse::<usize>().ok().and_then(|k| values.get(k)) == Some(v)
                });
                if ui.selectable_label(selected, label).clicked() {
                    for (k, p) in e.params.iter().enumerate() {
                        if let Ok(key) = p.key.parse::<usize>()
                            && let Some(&v) = values.get(key)
                            && self.moved_by(&e.id, &p.key).is_none()
                        {
                            if let Some(x) = self.fx.effects[i].values.get_mut(k) {
                                *x = v;
                            }
                            self.send_param(&e.id, &p.key, v, true);
                        }
                    }
                }
            }
        });
        ui.add_space(2.);
        for key in ["0", "1"] {
            self.voice_control(ui, i, e, key, tint, false);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.spacing_mut().combo_width = 52.;
            self.voice_control(ui, i, e, "10", tint, false);
            ui.spacing_mut().combo_width = 108.;
            self.voice_control(ui, i, e, "11", tint, false);
        });
        self.voice_control(ui, i, e, "2", tint, false);
        self.voice_control(ui, i, e, "13", tint, false);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Harmony");
            self.voice_control(ui, i, e, "12", tint, false);
        });
        if e.params
            .iter()
            .position(|p| p.key == "12")
            .and_then(|k| e.values.get(k))
            .copied()
            .unwrap_or_default()
            == 0.
        {
            self.voice_control(ui, i, e, "3", tint, false);
        }
        ui.columns(3, |cols| {
            for (col, key) in cols.iter_mut().zip(["4", "7", "8"]) {
                self.voice_control(col, i, e, key, tint, true);
            }
        });
        self.voice_control(ui, i, e, "9", tint, false);
    }

    fn voice_control(
        &mut self,
        ui: &mut Ui,
        i: usize,
        e: &EffectInfo,
        key: &str,
        tint: Color32,
        dial: bool,
    ) {
        let Some(k) = e.params.iter().position(|p| p.key == key) else {
            return;
        };
        let p = &e.params[k];
        let mut v = e.values.get(k).copied().unwrap_or(p.default);
        let owner = self.moved_by(&e.id, key);
        if let Some(m) = &owner
            && let Some(live) = self.meters.modulators.get(&m.id)
        {
            v = live.value;
        }
        let r = ui
            .push_id(key, |ui| {
                ui.add_enabled_ui(owner.is_none(), |ui| {
                    let choices: &[&str] = match key {
                        "10" => &[
                            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                        ],
                        "11" => &["Chromatic", "Major", "Minor"],
                        "12" => &[
                            "Custom",
                            "Third",
                            "Perfect fifth",
                            "Triad",
                            "Open triad",
                            "Seventh",
                            "Open seventh",
                            "Octave up",
                            "Octave down",
                            "Octaves",
                            "Octaves + fifth",
                        ],
                        _ => &[],
                    };
                    if !choices.is_empty() {
                        let mut index = (v.round() as usize).min(choices.len() - 1);
                        let response = egui::ComboBox::from_id_salt(key).show_index(
                            ui,
                            &mut index,
                            choices.len(),
                            |n| choices[n],
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::ComboBox,
                                ui.is_enabled(),
                                &p.name,
                            )
                        });
                        if response.changed() {
                            v = index as f32;
                        }
                        return response.hint(&p.name);
                    }
                    if dial {
                        return knob(ui, &p.name, &mut v, tint);
                    }
                    let bar = ValueBar::new(&p.name, &mut v, p.min, p.max)
                        .unit(match key {
                            "9" | "2" => "%",
                            "13" => "ms",
                            _ => "st",
                        })
                        .default_value(p.default)
                        .color(tint);
                    if key == "3" {
                        bar.integer().show(ui)
                    } else {
                        bar.show(ui)
                    }
                })
                .inner
            })
            .inner;
        if self.patch.hint_param_shown.as_ref() == Some(&(e.id.clone(), p.key.clone())) {
            ui.painter().rect_stroke(
                r.rect.expand(2.),
                3.,
                Stroke::new(1.5, theme::FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        if let Some(node) = owner {
            r.on_disabled_hover_text(format!("Moved by {}", self.title(&node)));
        } else if r.changed() || r.drag_stopped() {
            if let Some(x) = self.fx.effects[i].values.get_mut(k) {
                *x = v;
            }
            self.send_param(&e.id, key, v, !r.dragged());
        }
    }
}

fn knob(ui: &mut Ui, name: &str, value: &mut f32, tint: Color32) -> egui::Response {
    let (rect, mut r) =
        ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::click_and_drag());
    let before = *value;
    if r.double_clicked() {
        *value = 0.;
    } else if r.dragged() {
        let d = r.drag_delta();
        *value += (d.x - d.y)
            * if ui.input(|i| i.modifiers.shift) {
                0.1
            } else {
                0.8
            };
    }
    if r.has_focus() {
        ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowUp) {
                *value += 1.;
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                *value -= 1.;
            }
        });
    }
    *value = value.clamp(0., 100.);
    if before != *value {
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(*value), name));
    let p = ui.painter();
    let c = rect.center_top() + vec2(0., 24.);
    let point = |t: f32| c + egui::Vec2::angled(std::f32::consts::PI * (0.75 + 1.5 * t)) * 19.;
    p.circle_filled(
        c,
        16.,
        if r.hovered() || r.has_focus() {
            theme::CONTROL_HOVER
        } else {
            theme::BG
        },
    );
    for (end, color) in [(1., theme::LINE), (*value / 100., tint)] {
        if end > 0. {
            let pts = (0..=36).map(|i| point(end * i as f32 / 36.)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(3., color)));
        }
    }
    p.circle_filled(point(*value / 100.), 2.5, tint);
    p.text(
        c,
        Align2::CENTER_CENTER,
        format!("{value:.0}"),
        FontId::monospace(11.),
        theme::TEXT,
    );
    p.text(
        rect.center_bottom() - vec2(0., 4.),
        Align2::CENTER_BOTTOM,
        name,
        FontId::proportional(11.),
        theme::TEXT,
    );
    r.hint(format!(
        "{name} · {value:.1}%\nDrag up or down · Shift for fine adjustment · Double-click to reset"
    ))
}
