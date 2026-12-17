//! Shared dynamics and equalizer math for audio processing and display.
use super::Param;
pub const fn control(
    id: u32,
    name: &'static str,
    min: f64,
    max: f64,
    default: f64,
    unit: &'static str,
) -> Param {
    Param {
        id,
        name,
        min,
        max,
        default,
        stepped: false,
        unit,
    }
}
pub const fn switch(id: u32, name: &'static str) -> Param {
    Param {
        stepped: true,
        ..control(id, name, 0., 1., 0., "")
    }
}
pub fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}
pub fn reduction(level: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let x = level - threshold;
    let above = if x <= -knee * 0.5 {
        0.
    } else if x >= knee * 0.5 {
        x
    } else {
        (x + 0.5 * knee).powi(2) / (2. * knee)
    };
    above * (1. - ratio.recip())
}

pub const CENTERS: [f64; 8] = [60., 120., 250., 500., 1000., 2500., 5000., 10000.];
pub const FILTERS: [&str; 6] = [
    "Bell",
    "Low shelf",
    "High shelf",
    "High-pass",
    "Low-pass",
    "Notch",
];
/// Normalised biquad coefficients, following the RBJ Audio EQ Cookbook.
#[derive(Clone, Copy)]
pub struct Biquad(pub [f64; 5]);
impl Biquad {
    pub const FLAT: Self = Self([1., 0., 0., 0., 0.]);
    pub fn design(p: &[f32], rate: f32) -> Self {
        if p[0] < 0.5 {
            return Self::FLAT;
        }
        let (sin, c) =
            (std::f64::consts::TAU * (p[2].min(rate * 0.49) as f64) / rate as f64).sin_cos();
        let alpha = sin / (2. * p[4] as f64);
        let a = 10f64.powf(p[3] as f64 / 40.);
        let (u, v, b) = (a + 1., a - 1., 2. * a.sqrt() * alpha);
        let [x, y, z, d, e, f] = match p[1] as usize {
            1 => [
                a * (u - v * c + b),
                2. * a * (v - u * c),
                a * (u - v * c - b),
                u + v * c + b,
                -2. * (v + u * c),
                u + v * c - b,
            ],
            2 => [
                a * (u + v * c + b),
                -2. * a * (v + u * c),
                a * (u + v * c - b),
                u - v * c + b,
                2. * (v - u * c),
                u - v * c - b,
            ],
            3 => [
                (1. + c) / 2.,
                -1. - c,
                (1. + c) / 2.,
                1. + alpha,
                -2. * c,
                1. - alpha,
            ],
            4 => [
                (1. - c) / 2.,
                1. - c,
                (1. - c) / 2.,
                1. + alpha,
                -2. * c,
                1. - alpha,
            ],
            5 => [1., -2. * c, 1., 1. + alpha, -2. * c, 1. - alpha],
            _ => [
                1. + alpha * a,
                -2. * c,
                1. - alpha * a,
                1. + alpha / a,
                -2. * c,
                1. - alpha / a,
            ],
        };
        Self([x / d, y / d, z / d, e / d, f / d])
    }
    pub fn db(self, hz: f32, rate: f32) -> f32 {
        let [a, b, c, d, e] = self.0;
        let (s, k) = (std::f64::consts::TAU * hz as f64 / rate as f64).sin_cos();
        let norm = |x: f64, y: f64, z: f64| ((x + z) * k + y).hypot((x - z) * s);
        (20. * (norm(a, b, c) / norm(1., d, e)).max(1e-8).log10()) as f32
    }
}
