//! Controls in the Bespoke style: flat value bars with the name and value written on them,
//! enable lights, and level meters. Each reports itself to screen readers (and to the tests,
//! which find controls the same way).

use crate::theme::Hint as _;
use egui::{Color32, CornerRadius, FontId, Response, Sense, Stroke, Ui, Vec2, pos2};

use crate::theme;

/// Use relative motion so changing precision doesn't change the value.
pub(crate) fn drag_fraction(ui: &Ui, r: &Response) -> f32 {
    let distance = r.interact_pointer_pos().map_or(0., |p| {
        (p.y - r.rect.center().y).abs() - r.rect.height() / 2.
    });
    let precision = 1. / (1. + (distance.max(0.) / 55.).powi(2));
    let fine = if ui.input(|i| i.modifiers.shift) {
        0.1
    } else {
        1.
    };
    r.drag_delta().x / r.rect.width().max(1.) * precision.max(0.01) * fine
}

/// What a value bar shows and edits.
pub(crate) struct ValueBar<'a> {
    label: &'a str,
    value: &'a mut f32,
    min: f32,
    max: f32,
    /// The minimum means "off" (silence): shown as such and reported as -inf.
    off_at_min: bool,
    unit: &'a str,
    color: Color32,
    default: f32,
    /// Whole numbers only (a band count): dragging moves freely and lands on whole steps.
    integer: bool,
    drag_end: f32,
    log: bool,
    external_label: bool,
}

impl<'a> ValueBar<'a> {
    pub(crate) fn new(label: &'a str, value: &'a mut f32, min: f32, max: f32) -> Self {
        Self {
            label,
            value,
            min,
            max,
            off_at_min: false,
            unit: "",
            color: theme::accent(),
            default: min.max(0.0).min(max),
            integer: false,
            drag_end: max,
            log: false,
            external_label: false,
        }
    }

    /// A level in dB whose minimum is silence.
    pub(crate) fn db(label: &'a str, value: &'a mut f32, min: f32, max: f32) -> Self {
        Self {
            off_at_min: true,
            unit: "dB",
            default: 0.0,
            ..Self::new(label, value, min, max)
        }
    }

    pub(crate) fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }

    pub(crate) fn color(mut self, color: Color32) -> Self {
        self.color = color;
        self
    }

    pub(crate) fn external_label(mut self) -> Self {
        self.external_label = true;
        self
    }
    pub(crate) fn scale(mut self, end: f32, log: bool) -> Self {
        self.drag_end = end.clamp(self.min, self.max);
        self.log = log && self.min > 0. && self.drag_end > self.min;
        self
    }

    /// Whole numbers only.
    pub(crate) fn integer(mut self) -> Self {
        self.integer = true;
        self
    }

    pub(crate) fn default_value(mut self, v: f32) -> Self {
        self.default = v;
        self
    }

    /// The value as typed: the number without its unit, or `off`.
    fn number(&self, v: f32) -> String {
        if self.external_label && !self.integer {
            return v.to_string();
        }
        if self.off_at_min && (!v.is_finite() || v <= self.min + 1e-3) {
            "off".into()
        } else if self.unit == "dB" {
            format!("{v:.1}")
        } else if self.integer {
            format!("{v:.0}")
        } else {
            format!("{v:.2}")
        }
    }

    /// A typed value, with or without its unit; `off` (or `-inf`) for silence.
    fn parse(&self, text: &str) -> Option<f32> {
        let t = text.trim().to_lowercase();
        if self.off_at_min && (t == "off" || t == "-inf") {
            return Some(self.min);
        }
        let t = t
            .strip_suffix(&self.unit.to_lowercase())
            .unwrap_or(&t)
            .trim()
            .trim_start_matches('+');
        let x: f32 = t.parse().ok()?;
        let x = if self.integer { x.round() } else { x };
        x.is_finite().then(|| x.clamp(self.min, self.max))
    }

    fn text(&self, v: f32) -> String {
        if self.off_at_min && (!v.is_finite() || v <= self.min + 1e-3) {
            return "off".into();
        }
        let unit = if self.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", self.unit)
        };
        if self.unit == "dB" {
            format!("{v:+.1}{unit}")
        } else if self.integer {
            format!("{v:.0}{unit}")
        } else {
            format!("{v:.2}{unit}")
        }
    }

    /// Draws the bar; drag to change (Shift for fine steps), double-click or Enter to type a
    /// value, Ctrl+click for the default, arrow keys when focused. `response.changed()` means the value moved this frame;
    /// `drag_stopped()` ends a gesture.
    pub(crate) fn show(self, ui: &mut Ui) -> Response {
        let width = ui.available_width().max(60.0);
        let (rect, mut r) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::click_and_drag());
        let span = (self.max - self.min).max(1e-6);
        let mut v = if self.value.is_finite() {
            self.value.clamp(self.min, self.max)
        } else {
            self.min
        };
        let before = v;
        if r.dragged() {
            let delta = drag_fraction(ui, &r);
            let end = self.drag_end.max(self.min);
            let raw_id = r.id.with("raw");
            let raw = ui
                .data(|d| d.get_temp::<f32>(raw_id))
                .filter(|_| !r.drag_started())
                .unwrap_or(v);
            if delta != 0. {
                let next = if self.log {
                    raw * (end / self.min).powf(delta)
                } else {
                    raw + delta * (end - self.min)
                }
                .clamp(self.min, self.max);
                // A typed value can exceed the useful travel of a plugin slider.
                let next = next.min(end.max(raw));
                ui.data_mut(|d| d.insert_temp(raw_id, next));
                v = if self.integer { next.round() } else { next };
            } else if r.drag_started() {
                ui.data_mut(|d| d.insert_temp(raw_id, v));
            }
        }
        // Ctrl+click resets; double-click (or Enter while focused) types a value
        if r.clicked() && ui.input(|i| i.modifiers.command) {
            v = self.default;
        }
        let typing_id = r.id.with("typing");
        let field_id = r.id.with("field");
        let mut typing: Option<String> = ui.data(|d| d.get_temp(typing_id));
        let mut started = false;
        // the Enter that starts typing must not also reach (and close) the new field
        if typing.is_none()
            && (r.double_clicked()
                || (r.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))))
        {
            typing = Some(self.number(v));
            started = true;
        }
        let step = if self.integer { 1.0 } else { span / 100.0 };
        if r.has_focus() {
            // consumed, so the canvas does not also move the module
            ui.input_mut(|i| {
                use egui::{Key, Modifiers};
                for (key, sign) in [
                    (Key::ArrowRight, 1.0),
                    (Key::ArrowUp, 1.0),
                    (Key::ArrowLeft, -1.0),
                    (Key::ArrowDown, -1.0),
                ] {
                    if i.consume_key(Modifiers::NONE, key) {
                        v = (v + sign * step).clamp(self.min, self.max);
                    }
                }
            });
        }
        ui.input(|i| {
            use egui::accesskit::{Action, ActionData};
            if i.has_accesskit_action_request(r.id, Action::Increment) {
                v = (v + step).min(self.max);
            }
            if i.has_accesskit_action_request(r.id, Action::Decrement) {
                v = (v - step).max(self.min);
            }
            for req in i.accesskit_action_requests(r.id, Action::SetValue) {
                if let Some(ActionData::NumericValue(x)) = req.data {
                    v = (x as f32).clamp(self.min, self.max);
                }
            }
        });
        if v != before {
            *self.value = if self.off_at_min && v <= self.min + 1e-3 {
                f32::NEG_INFINITY
            } else {
                v
            };
            r.mark_changed();
        }
        if let Some(mut text) = typing {
            let field = ui.put(
                rect,
                egui::TextEdit::singleline(&mut text)
                    .align(egui::Align2::CENTER_CENTER)
                    .id(field_id)
                    .font(FontId::monospace(11.0))
                    .hint_text(self.label)
                    .margin(egui::Margin::symmetric(6, 1)),
            );
            let name = format!("{} value", self.label);
            ui.ctx()
                .accesskit_node_builder(field.id, |node| node.set_label(name));
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if started {
                // the click that started typing may also have cleared the focus
                ui.memory_mut(|m| m.request_focus(field_id));
                ui.data_mut(|d| d.insert_temp(typing_id, text));
                ui.ctx().request_repaint();
            } else if field.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(typing_id));
                if enter && let Some(x) = self.parse(&text) {
                    v = x;
                }
            } else {
                ui.data_mut(|d| d.insert_temp(typing_id, text));
            }
            if v != before {
                *self.value = if self.off_at_min && v <= self.min + 1e-3 {
                    f32::NEG_INFINITY
                } else {
                    v
                };
                r.mark_changed();
            }
            return r;
        }
        let shown = self.text(v);
        let painter = ui.painter_at(rect);
        let hovered = r.hovered() || r.dragged() || r.has_focus();
        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS), theme::CONTROL);
        let t = if self.log {
            (v / self.min).ln() / (self.drag_end / self.min).ln()
        } else {
            (v - self.min) / (self.drag_end - self.min).max(1e-6)
        }
        .clamp(0., 1.);
        let mut fill = rect;
        fill.set_width(rect.width() * t);
        painter.rect_filled(
            fill,
            CornerRadius::same(theme::RADIUS),
            theme::mix(
                theme::CONTROL,
                self.color,
                if hovered { 0.42 } else { 0.32 },
            ),
        );
        painter.line_segment(
            [
                pos2(fill.right(), rect.top()),
                pos2(fill.right(), rect.bottom()),
            ],
            Stroke::new(2.0, theme::mix(theme::CONTROL, self.color, 0.74)),
        );
        if r.has_focus() {
            painter.rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS),
                Stroke::new(1.0, theme::FOCUS),
                egui::StrokeKind::Inside,
            );
        }
        if !self.external_label {
            painter.text(
                rect.left_center() + Vec2::new(6.0, 0.0),
                egui::Align2::LEFT_CENTER,
                self.label,
                FontId::proportional(11.0),
                theme::TEXT,
            );
        }
        painter.text(
            rect.right_center() - Vec2::new(6.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            &shown,
            FontId::monospace(11.0),
            theme::TEXT,
        );
        let (label, min, max) = (self.label.to_string(), self.min, self.max);
        r.widget_info(|| {
            let mut info = egui::WidgetInfo::slider(true, v as f64, &label);
            info.value = Some(v as f64);
            info.current_text_value = Some(shown.clone());
            let _ = (min, max);
            info
        });
        let purpose = match self.label.to_lowercase().as_str() {
            "level" | "gain" => "0 dB keeps the original volume. Lower it if the meter turns red.",
            "pan" => "Move the sound between the left and right channels.",
            "threshold" => "Lower this to pick up quieter sounds.",
            "tempo" => "Sets the speed of tempo-synced effects in beats per minute.",
            "pitch" => "Raise or lower the note you hear.",
            "attack" => "How quickly processing starts when the signal gets louder.",
            "release" => "How gradually processing lets go after the signal falls.",
            "mix" | "wet" => "Blend the processed sound with the original.",
            _ => "Drag vertically away from the bar for finer adjustments.",
        };
        r.hint(format!(
            "{}  ·  {}\n{purpose}\nDouble-click to type  ·  Ctrl-click to reset",
            self.label,
            self.text(v)
        ))
    }
}

/// The light in a module's title bar: lit when the node is on. Click to toggle.
pub(crate) fn enable_light(ui: &mut Ui, on: bool, color: Color32, label: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
    let c = rect.center();
    let painter = ui.painter();
    if on {
        painter.circle_filled(c, 5.0, color);
        painter.circle_stroke(
            c,
            5.0,
            Stroke::new(1.0, theme::mix(color, Color32::WHITE, 0.3)),
        );
    } else {
        painter.circle_filled(c, 5.0, theme::LED_OFF);
        painter.circle_stroke(c, 5.0, Stroke::new(1.0, theme::LINE));
    }
    let label = label.to_string();
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &label));
    r.hint(if on {
        "On: click to turn off"
    } else {
        "Off: click to turn on"
    })
}

pub(crate) fn db_to_bar(db: f32) -> f32 {
    if !db.is_finite() {
        0.0
    } else {
        ((db + 60.0) / 60.0).clamp(0.0, 1.0)
    }
}

/// A thin flat level meter (-60…0 dBFS): RMS fill in green, amber near the top, red at the
/// end, and a peak tick.
pub(crate) fn meter(ui: &mut Ui, peak_db: f32, rms_db: f32, label: &str, height: f32) -> Response {
    let width = ui.available_width().max(40.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    paint_meter(ui, rect, peak_db, rms_db);
    let shown = if peak_db.is_finite() {
        format!("{label}: peak {peak_db:.1} dBFS")
    } else {
        format!("{label}: silent")
    };
    let text = shown.clone();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Meter, true, &text));
    r.hint(shown)
}

pub(crate) fn paint_meter(ui: &Ui, rect: egui::Rect, peak_db: f32, rms_db: f32) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(2), theme::LED_OFF);
    let level = db_to_bar(rms_db);
    if level > 0.0 {
        let color = crate::app::zone_color(rms_db);
        let mut fill = rect;
        fill.set_width(rect.width() * level);
        p.rect_filled(fill, CornerRadius::same(2), color);
    }
    if peak_db.is_finite() {
        let x = rect.left() + rect.width() * db_to_bar(peak_db);
        p.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.5, theme::TEXT),
        );
    }
}

/// The recent history of a level (RMS filled, peak as a line) from -60 to 0 dB, with lines
/// every 12 dB; newest on the right.
pub(crate) fn level_history(
    ui: &mut Ui,
    history: &std::collections::VecDeque<(f32, f32)>,
    color: Color32,
    height: f32,
) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(theme::RADIUS), theme::CANVAS);
    let y = |db: f32| {
        let t = if db.is_finite() {
            ((db + 60.0) / 60.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        rect.bottom() - t * rect.height()
    };
    for db in [-12.0, -24.0, -36.0, -48.0] {
        p.line_segment(
            [pos2(rect.left(), y(db)), pos2(rect.right(), y(db))],
            Stroke::new(1.0, theme::LINE),
        );
    }
    let n = history.len();
    if n > 1 {
        let step = rect.width() / (crate::app::METER_HISTORY - 1) as f32;
        let x0 = rect.right() - step * (n - 1) as f32;
        let fill = theme::mix(theme::CANVAS, color, 0.45);
        for (i, w) in history.iter().collect::<Vec<_>>().windows(2).enumerate() {
            let (a, b) = (x0 + step * i as f32, x0 + step * (i + 1) as f32);
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(a, rect.bottom()),
                    pos2(a, y(w[0].0)),
                    pos2(b, y(w[1].0)),
                    pos2(b, rect.bottom()),
                ],
                fill,
                Stroke::NONE,
            ));
            p.line_segment(
                [pos2(a, y(w[0].1)), pos2(b, y(w[1].1))],
                Stroke::new(1.0, color),
            );
        }
    }
    r
}

/// Use egui's painted arrow so the selector works with all bundled fonts.
pub(crate) fn mode_picker(
    ui: &mut Ui,
    label: &str,
    current: usize,
    choices: &[&str],
    color: Color32,
) -> Option<usize> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.label(theme::caption(label));
        ui.visuals_mut().selection.bg_fill = theme::mix(theme::CONTROL, color, 0.35);
        let picker = egui::ComboBox::from_id_salt(label)
            .selected_text(
                egui::RichText::new(choices.get(current).copied().unwrap_or("Select"))
                    .color(theme::mix(color, theme::TEXT, 0.32))
                    .strong(),
            )
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for (i, choice) in choices.iter().enumerate() {
                    if ui.selectable_label(i == current, *choice).clicked() && i != current {
                        picked = Some(i);
                    }
                }
            });
        ui.ctx()
            .accesskit_node_builder(picker.response.id, |n| n.set_label(label));
    });
    picked
}
