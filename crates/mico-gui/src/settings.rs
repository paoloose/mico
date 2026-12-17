//! The Settings tab: what is not part of the patch. The microphone's behaviour, plugins and
//! where Mico looks for them, the session and diagnostics, and the window layout.

use crate::theme::Hint as _;
use egui::{RichText, Ui};
use mico_ipc::{Request, SettingsPatch};

use crate::app::MicoApp;
use crate::{icons::Icon, theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Page {
    #[default]
    Audio,
    Plugins,
    Appearance,
    Session,
}

fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::CARD)
        .corner_radius(7)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(15.0).strong());
            ui.add_space(4.0);
            body(ui);
        });
    ui.add_space(6.0);
}

const CHANNELS: [(&str, &str); 3] = [
    ("mono-mix", "Both channels mixed"),
    ("left", "Left channel only"),
    ("right", "Right channel only"),
];

/// Formats in the order shown.
const FORMATS: [(&str, &str); 4] = [
    ("clap", "CLAP"),
    ("lv2", "LV2"),
    ("vst3", "VST3"),
    ("ladspa", "LADSPA"),
];

impl MicoApp {
    pub(crate) fn open_plugins(&mut self) {
        self.view = crate::shell::View::Settings;
        self.settings_page = Page::Plugins;
        self.settings_asked = false;
    }
    pub(crate) fn settings_view(&mut self, ui: &mut Ui) {
        if !self.settings_asked {
            self.settings_asked = true;
            self.link.send(Request::GetSettings);
            if self.fx.plugins.is_none() {
                self.link.send(Request::ListPlugins);
            }
        }
        let narrow = ui.available_width() < 720.0;
        let margin = ((ui.available_width() - 990.0) * 0.5).max(0.0) as i8;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(margin, 10))
            .show(ui, |ui| {
                if narrow {
                    ui.horizontal_wrapped(|ui| {
                        self.settings_nav(ui, true);
                        if Icon::Info.mini(ui, "Getting started", theme::DIM).clicked() {
                            self.show_guide = true;
                        }
                    });
                    ui.add_space(10.0);
                    self.settings_page(ui);
                } else {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(174.0);
                            self.settings_nav(ui, false);
                            ui.add_space(10.);
                            ui.separator();
                            if ui.button("Getting started").clicked() {
                                self.show_guide = true;
                            }
                            ui.label(theme::caption(concat!("Mico ", env!("CARGO_PKG_VERSION"))));
                        });
                        ui.add_space(12.0);
                        ui.vertical(|ui| self.settings_page(ui));
                    });
                }
            });
    }

    fn settings_nav(&mut self, ui: &mut Ui, narrow: bool) {
        for (page, label, icon) in [
            (Page::Audio, "Audio", Icon::Signal),
            (Page::Appearance, "Appearance", Icon::Fit),
            (Page::Plugins, "Plugins", Icon::Import),
            (Page::Session, "Session", Icon::Power),
        ] {
            let selected = self.settings_page == page;
            let text = RichText::new(label).color(if selected {
                theme::accent()
            } else {
                theme::TEXT
            });
            let button = if narrow {
                egui::Button::new(text)
            } else {
                let image = icon.image(
                    ui,
                    if selected {
                        theme::accent()
                    } else {
                        theme::DIM
                    },
                    17.0,
                );
                egui::Button::image_and_text(image, text).min_size(egui::vec2(174.0, 36.0))
            };
            if ui
                .add(
                    button
                        .selected(selected)
                        .frame_when_inactive(selected)
                        .corner_radius(6),
                )
                .clicked()
            {
                self.settings_page = page;
            }
        }
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 7.0;
        if self.settings_page == Page::Session {
            // Session details already owns a scroll area.
            theme::card(ui, "", |ui| self.session_details(ui, false));
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(self.settings_page)
            .show(ui, |ui| match self.settings_page {
                Page::Audio => {
                    section(ui, "Devices", |ui| self.mic_settings(ui));
                    section(ui, "Tempo", |ui| self.tempo_settings(ui));
                }
                Page::Plugins => {
                    section(ui, "Installed plugins", |ui| self.plugin_settings(ui));
                }
                Page::Appearance => {
                    section(ui, "Color theme", |ui| self.theme_cards(ui));
                    section(ui, "Studio layout", |ui| self.layout_settings(ui));
                }
                Page::Session => unreachable!(),
            });
    }

    fn theme_cards(&mut self, ui: &mut Ui) {
        use theme::Palette::*;
        let gap = ui.spacing().item_spacing.x;
        let w = ((ui.available_width() - gap * 2.) / 3.).floor();
        ui.horizontal(|ui| {
            for (palette, label) in [(Mico, "Mico"), (Glacier, "Glacier"), (Classic, "Classic")] {
                let active = self.desktop.theme == palette;
                let (rect, r) = ui.allocate_exact_size(egui::vec2(w, 94.), egui::Sense::click());
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, label)
                });
                let p = ui.painter_at(rect);
                let accent = theme::palette_accent(palette);
                let base = if active {
                    theme::mix(theme::CANVAS, accent, 0.15)
                } else if r.hovered() {
                    theme::CONTROL_HOVER
                } else {
                    theme::CANVAS
                };
                p.rect_filled(rect, 6., base);
                let inner = rect.shrink(10.);
                let col = inner.width() / 5.;
                for (i, category) in theme::Category::ALL.into_iter().enumerate() {
                    let color = category.color_for(palette);
                    let x = inner.left() + i as f32 * col;
                    let slot = egui::Rect::from_min_size(
                        egui::pos2(x, inner.top()),
                        egui::vec2(col - 3., 42.),
                    );
                    p.rect_filled(slot, 3., theme::mix(theme::CANVAS, color, 0.18));
                    let h = [0.42, 0.66, 0.91, 0.55, 0.74][i];
                    let mut fill = slot;
                    fill.min.y = slot.bottom() - slot.height() * h;
                    p.rect_filled(fill, 3., color);
                }
                p.text(
                    inner.left_bottom(),
                    egui::Align2::LEFT_BOTTOM,
                    label,
                    egui::FontId::proportional(13.),
                    if active { accent } else { theme::TEXT },
                );
                let center = inner.right_bottom() - egui::vec2(6., 7.);
                p.circle_stroke(center, 5., (1., if active { accent } else { theme::DIM }));
                if active {
                    p.circle_filled(center, 2.5, accent);
                }
                if r.has_focus() {
                    p.rect_stroke(rect, 6., (1., theme::FOCUS), egui::StrokeKind::Inside);
                }
                if r.clicked() && !active {
                    self.desktop.theme = palette;
                    self.save_desktop();
                    ui.ctx().request_repaint();
                }
            }
        });
    }

    fn layout_settings(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(
            "Arrange sources, effects and outputs from left to right and restore default sizes. Your connections and audio settings stay the same.",
        ).color(theme::DIM));
        if ui.button("Reset studio layout").clicked() {
            self.patch.rects.clear();
            self.desktop.routing.clear();
            self.desktop.collapsed.clear();
            self.patch.collapsed.clear();
            self.desktop.widths.clear();
            self.desktop.heights.clear();
            self.desktop.patch_view = None;
            self.patch.view = egui::Rect::ZERO;
            self.save_desktop();
            self.toast("Studio layout reset");
        }
    }

    fn set_settings(&mut self, patch: SettingsPatch) {
        self.link.send(Request::SetSettings { patch });
    }

    fn mic_settings(&mut self, ui: &mut Ui) {
        let Some(s) = self.settings.clone() else {
            ui.spinner();
            return;
        };
        if let Some(status) = &self.status {
            let input = status.mic_selection.clone();
            let output = status.monitor_selection.clone();
            for (label, id, class, selection) in [
                ("Microphone", "mic-device", "source", input),
                ("Playback", "monitor-device", "sink", output),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [105., 25.],
                        egui::Label::new(label).halign(egui::Align::Min),
                    );
                    if let Some(device) = self.device_combo(ui, id, class, &selection, label) {
                        self.link.send(if class == "source" {
                            Request::SetMic { device }
                        } else {
                            Request::SetMonitor { device }
                        });
                    }
                });
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Stereo input");
            let current = CHANNELS
                .iter()
                .find(|(v, _)| *v == s.mic_channel_mode)
                .map_or(s.mic_channel_mode.as_str(), |(_, l)| l);
            egui::ComboBox::from_id_salt("mic-channel")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (value, text) in CHANNELS {
                        if ui
                            .selectable_label(s.mic_channel_mode == value, text)
                            .clicked()
                            && s.mic_channel_mode != value
                        {
                            self.set_settings(SettingsPatch {
                                mic_channel_mode: Some(value.into()),
                                ..Default::default()
                            });
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        });
    }

    fn tempo_settings(&mut self, ui: &mut Ui) {
        let Some(s) = self.settings.as_mut() else {
            ui.spinner();
            return;
        };
        let mut bpm = s.tempo_bpm as f32;
        let r = ui
            .allocate_ui(egui::vec2(260.0, 18.0), |ui| {
                crate::widgets::ValueBar::new("Tempo", &mut bpm, 20.0, 300.0)
                    .unit("BPM")
                    .default_value(120.0)
                    .show(ui)
            })
            .inner;
        if r.changed() {
            s.tempo_bpm = f64::from((bpm * 10.0).round() / 10.0);
        }
        let mut patch = None;
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            patch = Some(SettingsPatch {
                tempo_bpm: Some(s.tempo_bpm),
                ..Default::default()
            });
        }
        ui.horizontal(|ui| {
            let label = ui.label("Time signature");
            let current = format!("{}/{}", s.beats_per_bar, s.beat_unit);
            egui::ComboBox::from_id_salt("meter")
                .selected_text(&current)
                .show_ui(ui, |ui| {
                    for (n, d) in [(2, 4), (3, 4), (4, 4), (5, 4), (6, 8), (7, 8), (12, 8)] {
                        let text = format!("{n}/{d}");
                        if ui.selectable_label(current == text, &text).clicked() {
                            patch = Some(SettingsPatch {
                                beats_per_bar: Some(n),
                                beat_unit: Some(d),
                                ..Default::default()
                            });
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        });
        if let Some(p) = patch {
            self.set_settings(p);
        }
    }

    pub(crate) fn add_plugin_folder(&mut self, path: &std::path::Path) {
        self.open_plugins();
        self.link.send(Request::PluginFolder {
            path: path.display().to_string(),
            remove: false,
        });
    }
    fn plugin_settings(&mut self, ui: &mut Ui) {
        if let Some(rx) = &self.plugin_folder
            && let Ok(result) = rx.try_recv()
        {
            self.plugin_folder = None;
            match result {
                Ok(Some(p)) => self.add_plugin_folder(&p),
                Ok(None) => {}
                Err(e) => self.toast(e),
            }
        }

        let Some(list) = self.fx.plugins.clone() else {
            ui.spinner();
            return;
        };
        ui.horizontal(|ui| {
            let n = list.plugins.len();
            ui.label(if n == 1 {
                "1 plugin installed".to_string()
            } else {
                format!("{n} plugins installed")
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if list.scanning {
                    ui.spinner();
                    ui.label(RichText::new("Scanning…").color(theme::DIM));
                } else if ui
                    .button("Rescan")
                    .hint("Look for plugins installed since Mico started")
                    .clicked()
                {
                    self.link.send(Request::RescanPlugins);
                    if let Some(l) = &mut self.fx.plugins {
                        l.scanning = true;
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.plugin_folder.is_none(),
                    egui::Button::new("Add folder…"),
                )
                .clicked()
            {
                let (tx, rx) = std::sync::mpsc::channel();
                self.plugin_folder = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::recording::choose_folder(None));
                    ctx.request_repaint();
                });
            }
            ui.label(theme::caption(
                "Drop a trusted plugin or folder here to scan its folder in place.",
            ));
        });
        for path in &list.custom_folders {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Rescan folder").clicked() {
                    self.link.send(Request::RescanFolder { path: path.clone() });
                }
                if ui
                    .button("Forget")
                    .hint("Stop scanning this folder. Files stay on disk.")
                    .clicked()
                {
                    self.link.send(Request::PluginFolder {
                        path: path.clone(),
                        remove: true,
                    });
                }
                ui.label(path);
            });
        }
        for path in &list.excluded {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Restore").clicked() {
                    self.link.send(Request::ExcludePlugin {
                        path: path.clone(),
                        exclude: false,
                    });
                }
                ui.label(path);
            });
        }
        ui.horizontal_wrapped(|ui| {
            for (format, name) in FORMATS {
                let count = list
                    .plugins
                    .iter()
                    .filter(|p| p.reference.starts_with(&format!("{format}:")))
                    .count();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).strong());
                    match list.unavailable.get(format) {
                        Some(why) => {
                            ui.label(
                                RichText::new(format!("unavailable: {why}")).color(theme::WARN),
                            );
                        }
                        None => {
                            ui.label(RichText::new(count.to_string()).color(theme::DIM));
                        }
                    }
                });
            }
        });
        if let Some(why) = list.unavailable.get("all") {
            ui.label(RichText::new(why).color(theme::WARN));
        }
        if !list.folders.is_empty() {
            egui::CollapsingHeader::new("Folders searched")
                .id_salt("plugin-folders")
                .show(ui, |ui| {
                    for (format, name) in FORMATS {
                        let Some(dirs) = list.folders.get(format) else {
                            continue;
                        };
                        ui.label(RichText::new(name).strong());
                        for d in dirs {
                            ui.label(RichText::new(d).monospace().size(11.0).color(theme::DIM));
                        }
                    }
                    ui.label(theme::caption(
                        "Add folders with MICO_PLUGIN_PATH, or the format's own variable \
                         (CLAP_PATH, LV2_PATH, VST3_PATH, LADSPA_PATH), before starting Mico.",
                    ));
                });
        }
        if !list.problems.is_empty() {
            egui::CollapsingHeader::new(format!("{} files could not be read", list.problems.len()))
                .id_salt("plugin-problems")
                .show(ui, |ui| {
                    for p in &list.problems {
                        ui.label(RichText::new(&p.path).monospace().size(11.0));
                        ui.label(RichText::new(&p.error).color(theme::DIM));
                        if ui.button("Exclude file").clicked() {
                            self.link.send(Request::ExcludePlugin {
                                path: p.path.clone(),
                                exclude: true,
                            });
                        }
                    }
                });
        }

        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut self.plugin_search)
                .hint_text("Search name, format or vendor")
                .desired_width(f32::INFINITY),
        );
        let q = self.plugin_search.to_lowercase();
        for p in &list.plugins {
            let title = format!("{} · {} · {}", p.name, p.format.label(), p.vendor);
            if !title.to_lowercase().contains(&q) {
                continue;
            }
            ui.push_id(&p.reference, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(p.unsupported.is_none(), egui::Button::new("Add"))
                        .clicked()
                    {
                        self.add_local_plugin(&p.reference);
                    }
                    ui.collapsing(title, |ui| {
                        ui.label(&p.path);
                        if let Some(reason) = &p.unsupported {
                            ui.colored_label(theme::WARN, reason);
                        }
                        if let Some(parent) = std::path::Path::new(&p.path).parent() {
                            if ui.button("Show folder").clicked()
                                && let Err(e) = crate::open_external(&parent.display().to_string())
                            {
                                self.toast(e.to_string());
                            }
                            if !p.path.is_empty()
                                && ui
                                    .button("Exclude file")
                                    .hint("Hide all plugins from this file")
                                    .clicked()
                            {
                                self.link.send(Request::ExcludePlugin {
                                    path: p.path.clone(),
                                    exclude: true,
                                });
                            }
                        }
                    });
                });
            });
        }
    }
}
