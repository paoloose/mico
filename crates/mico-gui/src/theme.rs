//! Design tokens and the global style (ADR 0002, *Visual system*).
//!
//! Flat and dark: Bespoke's modules on GarageBand's charcoal. No gradients or shadows,
//! 3 px corners, 1 px lines. One warm accent for selection and focus, green meters, and one
//! hue per node category, used only on module title bars, outlines and cables.

use egui::{Color32, CornerRadius, Margin, Shadow, Stroke, Theme, Vec2};

/// Window background and bars.
pub const BG: Color32 = Color32::from_rgb(0x14, 0x14, 0x16);
/// The patch canvas behind the modules.
pub const CANVAS: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x1e);
/// Dots of the canvas grid.
pub const CANVAS_DOT: Color32 = Color32::from_rgb(0x26, 0x27, 0x2b);
/// Module bodies, panels and windows.
pub const CARD: Color32 = Color32::from_rgb(0x23, 0x24, 0x27);
/// Controls at rest.
pub const CONTROL: Color32 = Color32::from_rgb(0x2c, 0x2d, 0x31);
/// Controls under the pointer.
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(0x36, 0x37, 0x3c);
/// Hairlines between things.
pub const LINE: Color32 = Color32::from_rgb(0x34, 0x36, 0x3b);
pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe6, 0xe6);
pub const DIM: Color32 = Color32::from_rgb(0x8a, 0x8d, 0x93);
/// Focus rings and favorite stars stay gold across palettes.
pub const FOCUS: Color32 = Color32::from_rgb(0xf2, 0xc2, 0x30);

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    #[default]
    Mico,
    Classic,
    Glacier,
}

// The desktop paints on one thread. Resolve tokens once per frame for
// all patch widgets, including detached windows and custom painters.
thread_local! { static PALETTE: std::cell::Cell<Palette> = const { std::cell::Cell::new(Palette::Mico) }; }

pub fn select(ctx: &egui::Context, palette: Palette) {
    PALETTE.set(palette);
    let id = egui::Id::unique("mico-palette");
    if ctx.data(|d| d.get_temp::<Palette>(id)) != Some(palette) {
        ctx.data_mut(|d| d.insert_temp(id, palette));
        apply(ctx);
    }
}

pub fn accent() -> Color32 {
    match PALETTE.get() {
        Palette::Classic => FOCUS,
        Palette::Mico => Color32::from_rgb(0xc6, 0xa6, 0xf5),
        Palette::Glacier => Color32::from_rgb(0x74, 0xe2, 0xda),
    }
}
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1a, 0x14, 0x04);
/// Tally light: something is recording Mico Mic.
pub const LIVE: Color32 = Color32::from_rgb(0xe8, 0x4a, 0x3c);
/// Meters and healthy state.
pub const OK: Color32 = Color32::from_rgb(0x3c, 0xcf, 0x5a);
pub const WARN: Color32 = Color32::from_rgb(0xf0, 0xa2, 0x30);
/// Unlit LED segment.
pub const LED_OFF: Color32 = Color32::from_rgb(0x2a, 0x2b, 0x2e);

/// The category of a patch node: its spawn-menu group and its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Inputs,
    Sources,
    Effects,
    Utilities,
    Outputs,
}

impl Category {
    pub const ALL: [Category; 5] = [
        Category::Inputs,
        Category::Sources,
        Category::Effects,
        Category::Utilities,
        Category::Outputs,
    ];

    /// Title bar, outline and cable color.
    pub fn color(self) -> Color32 {
        if PALETTE.get() == Palette::Classic {
            return match self {
                Category::Inputs => Color32::from_rgb(0xd9, 0x8a, 0x3a),
                Category::Sources => Color32::from_rgb(0xc9, 0xa9, 0x3a),
                Category::Effects => Color32::from_rgb(0x3a, 0xa6, 0xa0),
                Category::Utilities => Color32::from_rgb(0x8a, 0x6f, 0xd1),
                Category::Outputs => Color32::from_rgb(0x5a, 0xa8, 0x4f),
            };
        }
        if PALETTE.get() == Palette::Glacier {
            return match self {
                Self::Inputs => Color32::from_rgb(112, 205, 246),
                Self::Sources => Color32::from_rgb(141, 164, 235),
                Self::Effects => Color32::from_rgb(202, 157, 228),
                Self::Utilities => Color32::from_rgb(224, 161, 121),
                Self::Outputs => Color32::from_rgb(92, 200, 182),
            };
        }
        match self {
            Category::Inputs => Color32::from_rgb(0x81, 0xc8, 0xf5),
            Category::Sources => Color32::from_rgb(0x89, 0x9f, 0xf0),
            Category::Effects => Color32::from_rgb(0x3a, 0xa6, 0xa0),
            Category::Utilities => Color32::from_rgb(0x8a, 0x6f, 0xd1),
            Category::Outputs => Color32::from_rgb(0x5a, 0xa8, 0x4f),
        }
    }

    /// The color darkened for a title bar background.
    pub fn title_fill(self) -> Color32 {
        mix(CARD, self.color(), 0.35)
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Inputs => "inputs",
            Category::Sources => "sources",
            Category::Effects => "effects",
            Category::Utilities => "utilities",
            Category::Outputs => "outputs",
        }
    }
}

impl From<mico_graph::Group> for Category {
    fn from(g: mico_graph::Group) -> Self {
        match g {
            mico_graph::Group::Inputs => Category::Inputs,
            mico_graph::Group::Sources => Category::Sources,
            mico_graph::Group::Effects => Category::Effects,
            mico_graph::Group::Utilities => Category::Utilities,
            mico_graph::Group::Outputs => Category::Outputs,
        }
    }
}

/// Only the virtual mic uses the brand color. Other sinks keep their output hue.
pub fn node_color(kind: &mico_graph::NodeKind) -> Color32 {
    if PALETTE.get() != Palette::Classic && matches!(kind, mico_graph::NodeKind::MicoMic { .. }) {
        accent()
    } else {
        Category::from(kind.group()).color()
    }
}

/// Linear blend from `a` (t = 0) to `b` (t = 1), opaque.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Corner radius of controls and modules.
pub const RADIUS: u8 = 3;

/// Installs the dark style for every theme the platform may ask for.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(Theme::Dark, visuals());
    ctx.all_styles_mut(|s| {
        s.interaction.tooltip_delay = 0.;
        s.interaction.show_tooltips_only_when_still = false;
        s.spacing.item_spacing = Vec2::new(6.0, 4.0);
        s.spacing.button_padding = Vec2::new(7.0, 3.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.slider_rail_height = 4.0;
        s.spacing.window_margin = Margin::same(12);
        s.spacing.menu_margin = Margin::same(4);
        s.spacing.combo_width = 150.0;
        s.visuals = visuals();
    });
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    let r = CornerRadius::same(RADIUS);
    v.override_text_color = Some(TEXT);
    v.weak_text_color = Some(DIM);
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = CornerRadius::same(4);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.menu_corner_radius = r;
    v.extreme_bg_color = Color32::from_rgb(0x10, 0x10, 0x12);
    v.faint_bg_color = CARD;
    v.selection.bg_fill = mix(CARD, accent(), 0.35);
    v.selection.stroke = Stroke::new(1.0, FOCUS);
    v.hyperlink_color = accent();
    v.warn_fg_color = WARN;
    v.error_fg_color = LIVE;
    v.slider_trailing_fill = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = CARD;
    w.noninteractive.weak_bg_fill = CARD;
    w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = CONTROL;
    w.inactive.weak_bg_fill = CONTROL;
    w.inactive.bg_stroke = Stroke::new(1.0, LINE);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = CONTROL_HOVER;
    w.hovered.weak_bg_fill = CONTROL_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, mix(LINE, accent(), 0.45));
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = CONTROL_HOVER;
    w.active.weak_bg_fill = CONTROL_HOVER;
    w.active.bg_stroke = Stroke::new(1.0, FOCUS);
    w.active.fg_stroke = Stroke::new(1.5, TEXT);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open = w.hovered;
    v
}

/// A flat panel with a small caption.
pub fn card<R>(
    ui: &mut egui::Ui,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(caption(title));
                ui.add_space(2.0);
            }
            add(ui)
        })
}

/// Compact label used for field names.
pub fn caption(s: &str) -> egui::RichText {
    egui::RichText::new(s).size(11.0).color(DIM)
}

/// Compact help with the same accessible description as other egui controls.
/// Keep the frame on the widget's layer so it follows the canvas at any zoom.
pub(crate) trait Hint {
    fn hint(self, text: impl AsRef<str>) -> Self;
}
impl Hint for egui::Response {
    fn hint(self, text: impl AsRef<str>) -> Self {
        if self.hovered() && !self.dragged() {
            self.ctx
                .layer_painter(self.layer_id)
                .with_clip_rect(self.interact_rect)
                .rect_stroke(
                    self.rect,
                    RADIUS,
                    Stroke::new(1., mix(LINE, accent(), 0.38)),
                    egui::StrokeKind::Inside,
                );
        }
        let text = text.as_ref();
        if self.ctx.has_accesskit_node(self.id) {
            self.ctx.accesskit_node_builder(self.id, |n| {
                if n.description().is_none() {
                    n.set_description(text);
                }
                if n.role() != egui::Role::Label
                    && n.labelled_by().is_empty()
                    && n.label().is_none_or(str::is_empty)
                {
                    n.set_label(text);
                }
            });
        }
        if !self.dragged() {
            egui::Tooltip::for_enabled(&self)
                .gap(6.)
                .width(270.)
                .show(|ui| {
                    ui.set_max_width(270.);
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(5, 3))
                        .show(ui, |ui| {
                            let mut lines = text.lines();
                            if let Some(title) = lines.next() {
                                ui.label(egui::RichText::new(title).color(TEXT).size(12.));
                            }
                            for line in lines {
                                ui.label(egui::RichText::new(line).color(DIM).size(11.));
                            }
                        });
                });
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_blends_endpoints() {
        assert_eq!(mix(BG, accent(), 0.0), BG);
        assert_eq!(mix(BG, accent(), 1.0), accent());
    }
}
