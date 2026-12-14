//! Illustrative UI outside Mico. All motion uses the renderer clock.
use crate::{
    audio::Frame,
    film::{cursor, ease},
};
use egui::{
    Align2, Color32 as Color, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId,
    Ui, pos2, vec2,
};

const BLUE: Color = Color::from_rgb(168, 199, 250);
const WHITE: Color = Color::from_rgb(237, 240, 246);
const INK: Color = Color::from_rgb(32, 33, 36);

pub fn audio_file(p: &Painter, pos: Pos2) {
    let at = pos - vec2(26., 41.);
    let outline = [(0., 0.), (34., 0.), (52., 18.), (52., 66.), (0., 66.)];
    for (dy, fill) in [(3., Color::from_black_alpha(90)), (0., WHITE)] {
        p.add(Shape::convex_polygon(
            outline.map(|(x, y)| at + vec2(x, y + dy)).to_vec(),
            fill,
            Stroke::NONE,
        ));
    }
    p.add(Shape::convex_polygon(
        vec![at + vec2(34., 0.), at + vec2(52., 18.), at + vec2(34., 18.)],
        Color::from_rgb(175, 184, 209),
        Stroke::NONE,
    ));
    for (i, h) in [7., 16., 29., 13., 21., 11., 5.].into_iter().enumerate() {
        p.rect_filled(
            Rect::from_center_size(at + vec2(11. + i as f32 * 5., 38.), vec2(3., h)),
            2.,
            Color::from_rgb(113, 77, 156),
        );
    }
    let label = pos + vec2(0., 39.);
    p.rect_filled(
        Rect::from_center_size(label, vec2(113., 23.)),
        5.,
        Color::from_rgb(66, 65, 98),
    );
    p.text(
        label,
        Align2::CENTER_CENTER,
        "applause.wav",
        FontId::proportional(14.),
        WHITE,
    );
}

fn microphone(p: &Painter, c: Pos2, color: Color) {
    p.rect_filled(
        Rect::from_center_size(c - vec2(0., 3.), vec2(7., 13.)),
        4.,
        color,
    );
    let stroke = Stroke::new(1.8, color);
    let arc = (0..=16)
        .map(|i| {
            let a = i as f32 * std::f32::consts::PI / 16.;
            c + vec2(7. * a.cos(), 7. * a.sin() - 1.)
        })
        .collect();
    p.add(Shape::line(arc, stroke));
    p.line_segment([c + vec2(0., 6.), c + vec2(0., 10.)], stroke);
}

fn picker(ui: &Ui, t: f32, alpha: f32) {
    let mut p = ui.painter().clone();
    p.set_opacity(alpha);
    let c = ui.ctx().content_rect().center() + vec2(0., 18. * (1. - alpha));
    let left = c - vec2(195., 131.);
    let panel = Rect::from_min_size(left, vec2(390., 279.));
    p.rect_filled(
        panel.translate(vec2(0., 6.)).expand(3.),
        25.,
        Color::from_black_alpha(50),
    );
    p.rect_filled(panel, 22., Color::from_rgb(41, 42, 46));
    p.rect_stroke(
        panel,
        22.,
        Stroke::new(1., Color::from_gray(84)),
        StrokeKind::Inside,
    );
    let text = |x, y, label: &str, size, color| {
        p.text(
            left + vec2(x, y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(size),
            color,
        );
    };
    let line = Stroke::new(1.6, WHITE);
    let close = left + vec2(360., 30.);
    for sign in [-1., 1.] {
        let v = vec2(5., sign * 5.);
        p.line_segment([close - v, close + v], line);
    }
    text(22., 31., "meet.google.com", 19., WHITE);
    p.line_segment(
        [left + vec2(0., 59.), left + vec2(390., 59.)],
        Stroke::new(1., Color::from_gray(74)),
    );
    microphone(&p, left + vec2(34., 91.), WHITE);
    text(58., 91., "Microphone", 17., WHITE);
    p.rect_filled(
        Rect::from_center_size(left + vec2(346., 91.), vec2(38., 22.)),
        12.,
        BLUE,
    );
    p.circle_filled(left + vec2(354., 91.), 8., Color::from_rgb(20, 64, 116));
    let selected = t >= 5.84;
    let open = (5.04..5.92).contains(&t);
    let field = Rect::from_min_size(left + vec2(22., 122.), vec2(346., 45.));
    p.rect_stroke(
        field,
        9.,
        Stroke::new(
            1.5,
            if open || selected {
                BLUE
            } else {
                Color::from_gray(121)
            },
        ),
        StrokeKind::Inside,
    );
    text(
        39.,
        144.,
        if selected {
            "Mico Mic"
        } else {
            "Default – Blue Snowball"
        },
        16.,
        WHITE,
    );
    let arrow = left + vec2(343., 144.);
    p.add(Shape::line(
        vec![
            arrow - vec2(5., 2.),
            arrow + vec2(0., 3.),
            arrow + vec2(5., -2.),
        ],
        line,
    ));
    if open {
        let menu = Rect::from_min_size(left + vec2(22., 172.), vec2(346., 94.));
        p.rect_filled(menu, 10., Color::from_rgb(59, 60, 65));
        p.rect_stroke(
            menu,
            10.,
            Stroke::new(1., Color::from_gray(99)),
            StrokeKind::Inside,
        );
        if t > 5.53 {
            p.rect_filled(
                menu.shrink(5.).with_min_y(menu.top() + 47.),
                6.,
                Color::from_rgb(70, 88, 115),
            );
        }
        text(61., 197., "Default – Blue Snowball", 16., WHITE);
        text(61., 239., "Mico Mic", 16., WHITE);
        let check = left + vec2(43., if selected { 239. } else { 197. });
        p.add(Shape::line(
            vec![
                check - vec2(6., 0.),
                check + vec2(-2., 4.),
                check + vec2(6., -5.),
            ],
            Stroke::new(2., BLUE),
        ));
    } else {
        text(
            23.,
            212.,
            "Microphone access is allowed",
            15.,
            Color::from_gray(193),
        );
    }
    let at = left
        + vec2(
            333. - 177. * ease(t, 5.1, 0.56),
            144. + 96. * ease(t, 5.1, 0.56),
        );
    cursor(ui, at, alpha * (1. - ease(t, 5.88, 0.15)));
}

pub fn call(ui: &Ui, t: f32, logo: TextureId) {
    let r = ui.ctx().content_rect();
    let mut p = ui.painter().clone();
    let appear = ease(t, 4.66, 0.32);
    let reveal = ease(t, 6.12, 0.32);
    p.set_opacity(appear);
    p.rect_filled(r, 0., Color::from_rgb(17, 18, 20));
    let tile = Rect::from_center_size(r.center(), vec2(r.width() - 58., r.height() - 60.));
    let c = tile.center();
    p.rect_filled(tile, 19., Color::from_rgb(57, 45, 62));
    // Short RMS windows give the avatar a soft release between syllables.
    let activity = |delay: f32| {
        let db = Frame::at(t - 1.2 - delay).level(2).rms;
        ((db + 43.) / 25.).clamp(0., 1.) * reveal
    };
    let level = (0..7)
        .map(|i| activity(i as f32 / 30.) * (1. - i as f32 / 7.))
        .fold(0., f32::max);
    let peach = Color::from_rgb(255, 205, 175);
    p.rect_stroke(
        tile,
        19.,
        Stroke::new(3., peach.gamma_multiply(level)),
        StrokeKind::Inside,
    );
    let radius = tile.height().min(tile.width()) * 0.193;
    for i in 1..=3 {
        p.circle_filled(
            c,
            radius * (1. + level * 0.16 * i as f32),
            Color::from_rgba_unmultiplied(246, 199, 219, 19),
        );
    }
    p.circle_filled(c, radius, Color::from_rgb(136, 115, 141));
    p.image(
        logo,
        Rect::from_center_size(c, vec2(1.57, 1.57) * radius),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color::WHITE,
    );
    let badge = tile.right_top() + vec2(-32., 32.);
    p.circle_filled(badge, 16., Color::from_rgb(44, 111, 215));
    for i in -1..=1 {
        let h = if i == 0 { 16. } else { 10. };
        p.rect_filled(
            Rect::from_center_size(
                badge + vec2(i as f32 * 5., 0.),
                vec2(3., 3. + h * activity((i + 1) as f32 * 0.05)),
            ),
            2.,
            WHITE,
        );
    }
    p.text(
        tile.left_bottom() + vec2(21., -19.),
        Align2::LEFT_BOTTOM,
        "You",
        FontId::proportional(18.),
        WHITE,
    );
    if reveal < 1. {
        p.rect_filled(r, 0., INK.gamma_multiply(0.83 * (1. - reveal)));
        picker(ui, t, appear * (1. - reveal));
    }
}
