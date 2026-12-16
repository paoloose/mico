//! The views a Meter module can show besides levels: a scope, a spectrum and a stereo image
//! (`mico_graph::MeterView`). The daemon computes them from the Meter's input; these draw
//! them. Flat, on the canvas color, with faint guide lines.

use crate::theme::Hint as _;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2};

use crate::theme;

fn frame(ui: &mut Ui, height: f32) -> (Rect, Response) {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS), theme::CANVAS);
    (rect, r)
}

fn guide(ui: &Ui, a: Pos2, b: Pos2) {
    ui.painter()
        .line_segment([a, b], Stroke::new(1.0, theme::LINE));
}

fn caption(ui: &Ui, at: Pos2, align: egui::Align2, text: &str) {
    ui.painter()
        .text(at, align, text, FontId::proportional(9.0), theme::DIM);
}

/// The waveform from -1 to 1 (`None`: no data yet).
pub(crate) fn scope(
    ui: &mut Ui,
    wave: Option<&[f32]>,
    color: Color32,
    label: &str,
    height: f32,
) -> Response {
    let (rect, r) = frame(ui, height);
    let plot = rect.shrink2(Vec2::new(4.0, 6.0));
    let y = |v: f32| plot.center().y - v.clamp(-1.0, 1.0) * plot.height() / 2.0;
    for v in [-0.5, 0.0, 0.5] {
        guide(ui, pos2(plot.left(), y(v)), pos2(plot.right(), y(v)));
    }
    if let Some(wave) = wave.filter(|w| w.len() > 1) {
        let step = plot.width() / (wave.len() - 1) as f32;
        let pts: Vec<Pos2> = wave
            .iter()
            .enumerate()
            .map(|(i, &v)| pos2(plot.left() + i as f32 * step, y(v)))
            .collect();
        ui.painter_at(rect)
            .add(egui::Shape::line(pts, Stroke::new(1.5, color)));
    }
    let text = format!("{label} scope");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &text));
    r
}

/// Bars per band from -90 to 0 dB with a peak tick each, and the frequencies under them.
pub(crate) fn spectrum(
    ui: &mut Ui,
    bands: Option<&[f32]>,
    peaks: Option<&[f32]>,
    color: Color32,
    label: &str,
    height: f32,
) -> Response {
    let (rect, r) = frame(ui, height);
    let plot = Rect::from_min_max(
        rect.min + Vec2::new(24.0, 6.0),
        rect.max - Vec2::new(4.0, 14.0),
    );
    let y = |db: f32| plot.bottom() - ((db + 90.0) / 90.0).clamp(0.0, 1.0) * plot.height();
    for db in [-18.0, -36.0, -54.0, -72.0] {
        caption(
            ui,
            pos2(plot.left() - 3.0, y(db)),
            egui::Align2::RIGHT_CENTER,
            &format!("{db:.0}"),
        );
        guide(ui, pos2(plot.left(), y(db)), pos2(plot.right(), y(db)));
    }
    // the band edges are log-spaced from 20 Hz to 20 kHz: mark 100 Hz, 1 kHz and 10 kHz
    let x_of_hz = |hz: f32| plot.left() + (hz / 20.0).log10() / 3.0 * plot.width();
    for (hz, name) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
        let x = x_of_hz(hz);
        guide(ui, pos2(x, plot.top()), pos2(x, plot.bottom()));
        caption(
            ui,
            pos2(x, rect.bottom() - 2.0),
            egui::Align2::CENTER_BOTTOM,
            name,
        );
    }
    if let Some(bands) = bands.filter(|b| !b.is_empty()) {
        let w = plot.width() / bands.len() as f32;
        let p = ui.painter_at(rect);
        for (i, &db) in bands.iter().enumerate() {
            let x = plot.left() + i as f32 * w;
            let top = y(db);
            if top < plot.bottom() {
                let bar = Rect::from_min_max(pos2(x + 0.5, top), pos2(x + w - 0.5, plot.bottom()));
                p.rect_filled(
                    bar,
                    0.0,
                    theme::mix(
                        theme::CANVAS,
                        color,
                        0.4 + 0.6 * ((db + 90.0) / 90.0).clamp(0.0, 1.0),
                    ),
                );
            }
            if let Some(&peak) = peaks.and_then(|p| p.get(i)) {
                let py = y(peak);
                if py < plot.bottom() {
                    p.line_segment(
                        [pos2(x + 0.5, py), pos2(x + w - 0.5, py)],
                        Stroke::new(1.5, theme::TEXT),
                    );
                }
            }
        }
    }
    let text = format!("{label} spectrum");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &text));
    r
}

/// Vectorscope points, correlation and left/right RMS levels of a stereo view.
pub(crate) type StereoData<'a> = (&'a [[f32; 2]], f32, [f32; 2]);

/// A vectorscope (mono is a vertical line, wide spreads sideways), with a correlation bar
/// under it and the left and right levels beside.
pub(crate) fn stereo(
    ui: &mut Ui,
    data: Option<StereoData<'_>>,
    color: Color32,
    label: &str,
    height: f32,
) -> Response {
    let (rect, r) = frame(ui, height);
    let side = (rect.height() - 22.0).min(rect.width() - 70.0);
    let scope = Rect::from_center_size(
        pos2(rect.center().x, rect.center().y - 9.0),
        Vec2::splat(side),
    );
    let c = scope.center();
    // the diamond where a full-scale signal stays, and the L, R and M/S axes
    let h = side / 2.0;
    for scale in [0.5, 1.0] {
        let h = h * scale;
        let diamond = [
            c + Vec2::new(0.0, -h),
            c + Vec2::new(h, 0.0),
            c + Vec2::new(0.0, h),
            c + Vec2::new(-h, 0.0),
            c + Vec2::new(0.0, -h),
        ];
        ui.painter().add(egui::Shape::line(
            diamond.to_vec(),
            Stroke::new(1.0, theme::LINE),
        ));
    }
    for sign in [-1.0, 1.0] {
        let d = Vec2::new(h * 0.5, h * 0.5 * sign);
        guide(ui, c - d, c + d);
    }
    guide(ui, c - Vec2::new(0.0, h), c + Vec2::new(0.0, h));
    guide(ui, c - Vec2::new(h, 0.0), c + Vec2::new(h, 0.0));
    caption(
        ui,
        c + Vec2::new(-h * 0.55, -h * 0.55),
        egui::Align2::CENTER_CENTER,
        "L",
    );
    caption(
        ui,
        c + Vec2::new(h * 0.55, -h * 0.55),
        egui::Align2::CENTER_CENTER,
        "R",
    );
    let bar = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.bottom() - 12.0),
        pos2(rect.right() - 8.0, rect.bottom() - 6.0),
    );
    ui.painter().rect_filled(bar, 2.0, theme::LED_OFF);
    caption(ui, bar.left_top(), egui::Align2::LEFT_BOTTOM, "−1");
    caption(ui, bar.right_top(), egui::Align2::RIGHT_BOTTOM, "+1");
    if let Some((points, correlation, rms)) = data {
        let p = ui.painter_at(scope.expand(2.0));
        // Estimate the peak in the original channels. The L1 norm of
        // (side, mid) equals sqrt(2) * max(abs(L), abs(R)).
        let peak = points
            .iter()
            .map(|[s, m]| s.abs() + m.abs())
            .fold(0.0, f32::max);
        let gain = (0.95 * std::f32::consts::SQRT_2 / peak.max(0.001)).clamp(1.0, 128.0);
        let gain = ui
            .ctx()
            .animate_value_with_time(r.id.with("display gain"), gain, 0.18);
        let scale = h * gain / std::f32::consts::SQRT_2;
        let mut last = None;
        for &[side, mid] in points {
            let at = c + Vec2::new(side, -mid) * scale;
            if let Some(prev) = last {
                p.line_segment([prev, at], Stroke::new(1.0, color.gamma_multiply(0.22)));
            }
            last = Some(at);
            p.circle_filled(at, 1.1, color);
        }
        caption(
            ui,
            bar.center_top() - Vec2::new(0.0, 1.0),
            egui::Align2::CENTER_BOTTOM,
            &format!("Correlation {correlation:+.2}"),
        );
        if peak > 0.0 {
            caption(
                ui,
                bar.left_top() - Vec2::new(0.0, 15.0),
                egui::Align2::LEFT_BOTTOM,
                &format!("×{gain:.1}"),
            );
        }
        let x = bar.center().x + correlation.clamp(-1.0, 1.0) * bar.width() / 2.0;
        let mark = if correlation < 0.0 {
            theme::LIVE
        } else {
            theme::OK
        };
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(x.min(bar.center().x), bar.top()),
                pos2(x.max(bar.center().x), bar.bottom()),
            ),
            2.0,
            mark,
        );
        for (k, db) in rms.iter().enumerate() {
            let text = if *db > -119.0 {
                format!("{}\n{db:.0} dB", ["L", "R"][k])
            } else {
                format!("{}\n—", ["L", "R"][k])
            };
            let (at, align) = if k == 0 {
                (
                    pos2(rect.left() + 6.0, rect.top() + 8.0),
                    egui::Align2::LEFT_TOP,
                )
            } else {
                (
                    pos2(rect.right() - 6.0, rect.top() + 8.0),
                    egui::Align2::RIGHT_TOP,
                )
            };
            ui.painter()
                .text(at, align, text, FontId::monospace(10.0), theme::TEXT);
        }
    }
    let text = match data {
        Some((_, corr, _)) => format!("{label} stereo, correlation {corr:+.2}"),
        None => format!("{label} stereo"),
    };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &text));
    r.hint(
        "Automatic magnification affects only the display. A mono signal is a vertical line; wider sound spreads sideways. \
         The bar is the correlation: right of the middle is in phase, left of it cancels in mono",
    )
}

/// One column per meter event, independent of the UI refresh rate.
/// Keep the history bounded and upload at most one texture per visible meter per frame.
const COLUMNS: usize = 180;
#[derive(Default)]
pub(crate) struct Spectrogram {
    image: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
    dirty: bool,
}

fn heat(db: f32) -> Color32 {
    let stops = [
        theme::CANVAS,
        Color32::from_rgb(49, 35, 99),
        Color32::from_rgb(119, 67, 185),
        Color32::from_rgb(230, 82, 122),
        Color32::from_rgb(255, 171, 59),
        Color32::from_rgb(255, 249, 199),
    ];
    let v = ((db + 90.0) / 18.0).clamp(0.0, 5.0);
    let i = (v as usize).min(stops.len() - 2);
    theme::mix(stops[i], stops[i + 1], v - i as f32)
}

impl Spectrogram {
    pub fn push(&mut self, bands: &[f32]) {
        if bands.is_empty() {
            return;
        }
        let size = [COLUMNS, bands.len()];
        if self
            .image
            .as_ref()
            .is_some_and(|im| im.resolution() != size)
        {
            self.image = None;
        }
        let image = self
            .image
            .get_or_insert_with(|| egui::ColorImage::filled(size, theme::CANVAS));
        for (row, &db) in image
            .pixels_mut()
            .chunks_exact_mut(COLUMNS)
            .zip(bands.iter().rev())
        {
            row.copy_within(1.., 0);
            row[COLUMNS - 1] = heat(db);
        }
        self.dirty = true;
    }

    pub fn draw(&mut self, ui: &mut Ui, title: &str, height: f32) {
        let (rect, r) = frame(ui, height);
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, format!("{title} spectrogram"))
        });
        let plot = Rect::from_min_max(
            rect.min + Vec2::new(28.0, 8.0),
            rect.max - Vec2::new(6.0, 21.0),
        );
        if self.dirty
            && let Some(image) = &self.image
        {
            let opts = egui::TextureOptions::LINEAR;
            match &mut self.texture {
                Some(tex) => tex.set(image.clone(), opts),
                None => {
                    self.texture = Some(ui.ctx().load_texture("spectrogram", image.clone(), opts))
                }
            }
            self.dirty = false;
        }
        if let Some(texture) = &self.texture {
            ui.painter().image(
                texture.id(),
                plot,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        for (hz, name) in [
            (20.0_f32, "20"),
            (100.0, "100"),
            (1000.0, "1k"),
            (10000.0, "10k"),
            (20000.0, "20k"),
        ] {
            if plot.height() < 100.0 && hz == 10000.0 {
                continue;
            }
            let y = plot.bottom() - plot.height() * (hz / 20.0).log10() / 3.0;
            caption(
                ui,
                pos2(plot.left() - 4.0, y),
                egui::Align2::RIGHT_CENTER,
                name,
            );
            ui.painter().hline(
                plot.x_range(),
                y,
                Stroke::new(1.0, Color32::from_white_alpha(24)),
            );
        }
        let y = rect.bottom() - 9.0;
        caption(ui, pos2(plot.left(), y), egui::Align2::LEFT_CENTER, "−90");
        for i in 0..40 {
            let x = plot.left() + 21.0 + i as f32 * 1.6;
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(x, y - 2.0), Vec2::new(1.7, 4.0)),
                0.0,
                heat(-90.0 + 90.0 * i as f32 / 39.0),
            );
        }
        caption(
            ui,
            pos2(plot.left() + 89.0, y),
            egui::Align2::LEFT_CENTER,
            "0 dB",
        );
        caption(ui, pos2(plot.right(), y), egui::Align2::RIGHT_CENTER, "Now");
        if let Some(p) = r.hover_pos().filter(|p| plot.contains(*p)) {
            let hz = 20.0 * 1000.0f32.powf((plot.bottom() - p.y) / plot.height());
            let ago = (plot.right() - p.x) / plot.width() * COLUMNS as f32 * 0.033;
            r.hint(format!("{hz:.0} Hz · ~{ago:.1} s ago"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spectrogram_scrolls_with_low_frequencies_at_the_bottom() {
        let mut s = Spectrogram::default();
        s.push(&[-10.0, -90.0]);
        s.push(&[-90.0, -20.0]);
        let pixels = s.image.as_ref().unwrap().pixels();
        assert_eq!(pixels[COLUMNS - 1], heat(-20.0));
        assert_eq!(pixels[2 * COLUMNS - 2], heat(-10.0));
        for _ in 0..COLUMNS {
            s.push(&[-120.0; 2]);
        }
        assert_eq!(s.image.unwrap().pixels(), vec![theme::CANVAS; 2 * COLUMNS]);
    }
}
