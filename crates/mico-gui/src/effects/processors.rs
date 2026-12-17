//! Interactive response curves use the same transfer functions as the DSP.
use super::*;
use egui::{Rect, Sense, Stroke, pos2, vec2};
use mico_clap::dsp::{Biquad, CENTERS, FILTERS, reduction};

fn graph(ui: &mut Ui) -> Rect {
    let (r, _) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            if ui.available_width() > 400. {
                194.
            } else {
                120.
            },
        ),
        Sense::hover(),
    );
    ui.painter().rect_filled(r, 6., theme::BG);
    let r = r.shrink(9.);
    for j in 1..6 {
        let x = r.left() + r.width() * j as f32 / 6.;
        let y = r.top() + r.height() * j as f32 / 6.;
        ui.painter()
            .vline(x, r.y_range(), Stroke::new(1., theme::LINE));
        ui.painter()
            .hline(r.x_range(), y, Stroke::new(1., theme::LINE));
    }
    r
}
fn curve(ui: &Ui, r: Rect, eval: impl Fn(f32) -> f32) {
    let points = (0..=200)
        .map(|j| {
            let t = j as f32 / 200.;
            pos2(
                r.left() + t * r.width(),
                r.bottom() - r.height() * eval(t).clamp(0., 1.),
            )
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(2., theme::accent())));
}
impl MicoApp {
    pub(super) fn adjust(&mut self, i: usize, k: usize, v: f32, force: bool) {
        let e = &self.fx.effects[i];
        let (id, key) = (e.id.clone(), e.params[k].key.clone());
        if self.moved_by(&id, &key).is_some() {
            return;
        }
        self.fx.effects[i].values[k] = v;
        self.send_param(&id, &key, v, force);
    }
    fn presets(&mut self, ui: &mut Ui, i: usize, e: &EffectInfo, names: &[&str]) {
        let picker = egui::ComboBox::from_id_salt("presets")
            .selected_text("Presets")
            .show_ui(ui, |ui| {
                for name in names {
                    if ui.button(*name).clicked()
                        && let Some(p) = mico_ipc::fx::preset(&e.plugin, &name.to_lowercase())
                    {
                        for (k, param) in e.params.iter().enumerate() {
                            if let Some(v) = p.get(&param.key) {
                                self.adjust(i, k, *v, true);
                            }
                        }
                        ui.close();
                    }
                }
            });
        ui.ctx()
            .accesskit_node_builder(picker.response.id, |n| n.set_label("Presets"));
    }
    pub(super) fn compressor(&mut self, ui: &mut Ui, i: usize, e: &EffectInfo) {
        self.presets(ui, i, e, &["Speech", "Broadcast", "Gentle", "Strong"]);
        let v = &e.values;
        let m = self.meters.effects.iter().find(|m| m.id == e.id);
        let gr = m.and_then(|m| m.meters.first()).copied().unwrap_or(0.);
        let input = self.effect_input_level(&e.id);
        let output = m
            .and_then(|m| m.output.as_ref())
            .map_or(f32::NEG_INFINITY, |v| v.rms);
        let r = graph(ui);
        curve(ui, r, |t| {
            t - reduction(t * 60. - 60., v[0], v[1], v[4]) / 60.
        });
        let x = |db: f32| r.left() + r.width() * (1. + db / 60.).clamp(0., 1.);
        ui.painter()
            .vline(x(v[0]), r.y_range(), Stroke::new(1., theme::DIM));
        if input.is_finite() {
            ui.painter().circle_filled(
                pos2(
                    x(input),
                    r.bottom() - r.height() * (1. + (input - gr) / 60.).clamp(0., 1.),
                ),
                4.,
                theme::WARN,
            );
        }
        let response = ui.interact(r, ui.scope_id().with("threshold"), Sense::click_and_drag());
        if let Some(p) = response.interact_pointer_pos().or_else(|| {
            response
                .drag_stopped()
                .then(|| ui.ctx().pointer_latest_pos())
                .flatten()
        }) {
            self.adjust(
                i,
                0,
                60. * ((p.x - r.left()) / r.width()).clamp(0., 1.) - 60.,
                !response.dragged(),
            );
        }
        ui.label(format!("In {input:.1}   Out {output:.1} dBFS"));
        ui.add(
            egui::ProgressBar::new((gr / 24.).clamp(0., 1.))
                .fill(theme::WARN)
                .text(format!("Reduction {gr:.1} dB")),
        );
    }
    pub(super) fn equalizer(&mut self, ui: &mut Ui, i: usize, e: &EffectInfo) {
        self.presets(
            ui,
            i,
            e,
            &["Flat", "Clarity", "Warmth", "Rumble", "Harshness"],
        );
        let id = ui.scope_id().with("band");
        let mut band = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(4);
        let r = graph(ui);
        let x = |hz: f32| r.left() + r.width() * (hz / 20.).log10() / 3.;
        if let Some(m) = self.meters.effects.iter().find(|m| m.id == e.id) {
            for (&hz, level) in CENTERS.iter().zip(&m.meters) {
                let h = ((level + 72.) / 72.).clamp(0., 1.) * r.height();
                ui.painter().rect_filled(
                    Rect::from_center_size(
                        pos2(x(hz as f32), r.bottom() - h / 2.),
                        vec2(r.width() / 12., h),
                    ),
                    2.,
                    theme::accent().gamma_multiply(0.25),
                );
            }
        }
        let filters: [Biquad; 8] =
            std::array::from_fn(|b| Biquad::design(&e.values[5 * b..], 48000.));
        curve(ui, r, |t| {
            0.5 + filters
                .iter()
                .map(|b| b.db(20. * 1000f32.powf(t), 48000.))
                .sum::<f32>()
                / 36.
        });
        for (b, v) in e.values.chunks_exact(5).enumerate() {
            let p = pos2(x(v[2]), r.center().y - r.height() * v[3] / 36.);
            let hit = ui.interact(
                Rect::from_center_size(p, vec2(16., 16.)),
                id.with(b),
                Sense::click_and_drag(),
            );
            ui.painter().circle_filled(
                p,
                if band == b { 6. } else { 4. },
                if v[0] < 0.5 {
                    theme::DIM
                } else if band == b {
                    theme::WARN
                } else {
                    theme::accent()
                },
            );
            if hit.clicked() || hit.dragged() {
                band = b;
            }
            if (hit.dragged() || hit.drag_stopped())
                && let Some(pos) = ui.ctx().pointer_latest_pos()
            {
                self.adjust(
                    i,
                    5 * b + 2,
                    20. * 1000f32.powf(((pos.x - r.left()) / r.width()).clamp(0., 1.)),
                    hit.drag_stopped(),
                );
                self.adjust(
                    i,
                    5 * b + 3,
                    ((r.center().y - pos.y) * 36. / r.height()).clamp(-18., 18.),
                    hit.drag_stopped(),
                );
            }
        }
        ui.horizontal_wrapped(|ui| {
            for b in 0..8 {
                ui.selectable_value(&mut band, b, (b + 1).to_string());
            }
        });
        ui.data_mut(|d| d.insert_temp(id, band));
        let k = 5 * band;
        ui.horizontal_wrapped(|ui| {
            let mut enabled = e.values[k] > 0.5;
            if ui.checkbox(&mut enabled, "Enabled").changed() {
                self.adjust(i, k, u8::from(enabled) as f32, true);
            }
            let mut kind = (e.values[k + 1] as usize).min(5);
            egui::ComboBox::from_id_salt("type")
                .selected_text(FILTERS[kind])
                .show_ui(ui, |ui| {
                    for (j, name) in FILTERS.iter().enumerate() {
                        if ui.selectable_value(&mut kind, j, *name).clicked() {
                            self.adjust(i, k + 1, j as f32, true);
                        }
                    }
                });
        });
        for j in [2, 3, 4] {
            if j != 3 || e.values[k + 1] < 3. {
                self.param_row(ui, i, k + j);
            }
        }
    }
}
