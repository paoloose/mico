//! A movable tour so the studio stays usable while following each step.
use crate::{MicoApp, patch::Spawn, shell::View, theme};
use egui::{RichText, vec2};

const STEPS: [(&str, &str); 5] = [
    (
        "Start with your voice",
        "Pick your input on the Microphone card and speak. Follow the cable to Mico Mic. Choose Mico Mic in your call app. Anyone already listening can hear your mix.",
    ),
    (
        "Add your first effect",
        "Choose Noise Suppression for background noise or Compressor for uneven speech. Select the effect, then click to place it on the highlighted microphone cable. Use the power switch to compare.",
    ),
    (
        "Check the call mix",
        "The dotted line shows what the meter hears. Try Spectrum in View. Choose Record, then Record Mico Mic. Stop to listen privately before saving. Your call app may process the sound further.",
    ),
    (
        "Bring in a sound",
        "Drop a file into Sound Library. Only me previews it privately. In the default scene, a pad plays to your headphones and the call.",
    ),
    (
        "Keep a setup",
        "Open Scene and check Copy current studio to save this mix under a name. Select it and choose Go live to switch. Live Deck keeps the mix, effects and playback queue together.",
    ),
];

impl MicoApp {
    pub(crate) fn guide(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut done = false;
        let step = self.guide_step;
        let (title, body) = STEPS[step];
        egui::Window::new("Getting started")
            .default_pos(ctx.content_rect().right_bottom() - vec2(372., 320.))
            .default_width(318.)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::from_texture(self.logo(ctx)).fit_to_exact_size(vec2(28., 28.)),
                    );
                    ui.label(RichText::new(title).strong().size(16.));
                });
                ui.label(body);
                ui.add_space(6.);
                match step {
                    0 if self.view != View::Patch => {
                        if ui.button("Open Studio").clicked() {
                            self.view = View::Patch;
                        }
                    }
                    1 => {
                        ui.horizontal_wrapped(|ui| {
                            for query in ["Noise Suppression", "Compressor"] {
                                if ui.button(query).clicked() {
                                    self.view = View::Patch;
                                    let mut spawn = Spawn::new(
                                        self.patch.view.center(),
                                        ctx.content_rect().left_top() + vec2(42., 72.),
                                    );
                                    spawn.query = query.into();
                                    if let Some(g) = self.patch.graph() {
                                        let mut links = g.links_from(mico_graph::MIC).filter(|l| {
                                            g.reaches(&l.from, mico_graph::CALL)
                                                && l.to.port == "in"
                                                && !g.node(&l.to.node).is_some_and(|n| {
                                                    matches!(
                                                        n.kind,
                                                        mico_graph::NodeKind::Meter { .. }
                                                    )
                                                })
                                        });
                                        if let Some(link) = links.next()
                                            && links.next().is_none()
                                        {
                                            spawn.on_cable = Some(link.id.clone());
                                        }
                                    }
                                    self.open_spawn(spawn);
                                }
                            }
                        });
                    }
                    3 => {
                        if let Some(board) = self.default_board()
                            && ui.button("Open library").clicked()
                        {
                            self.open_board(&board);
                        }
                    }
                    4 => {
                        if ui.button("Open Live Deck").clicked() {
                            self.open_live_deck();
                        }
                    }
                    _ => {}
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(theme::caption(&format!("{} / {}", step + 1, STEPS.len())));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let last = step + 1 == STEPS.len();
                        if ui.button(if last { "Finish" } else { "Next" }).clicked() {
                            if last {
                                done = true;
                            } else {
                                self.guide_step += 1;
                            }
                            self.view = View::Patch;
                        }
                        if step > 0 && ui.button("Back").clicked() {
                            self.guide_step -= 1;
                        }
                    });
                });
            });
        if !open || done {
            self.show_guide = false;
            self.guide_step = 0;
        }
    }
}
