//! Linked stereo feedforward compressor. See plugins/CREDITS.md.
use mico_clap::{Info, Param, Plugin, dsp::*, export_clap};
#[derive(Default)]
pub struct Compressor {
    rate: f32,
    p: [f32; 11],
    power: f32,
    hp: [f32; 2],
    gr: f32,
    makeup: f32,
    peak: f32,
}
impl Plugin for Compressor {
    const INFO: Info = Info {
        id: c"site.paoloose.apps.mico.compressor",
        name: c"Mico Compressor",
        vendor: c"Mico the Micophone",
        url: c"https://github.com/paoloose/mico",
        version: c"0.2.0",
        description: c"Linked stereo speech compressor",
    };
    const CHANNELS: u32 = 2;
    const SIDECHAIN: bool = true;
    const METERS: &'static [Param] = &[control(100, "Gain reduction", 0., 60., 0., "dB")];
    const PARAMS: &'static [Param] = &[
        control(0, "Threshold", -60., 0., -24., "dB"),
        control(1, "Ratio", 1., 20., 4., ":1"),
        control(2, "Attack", 0.1, 100., 10., "ms"),
        control(3, "Release", 10., 1000., 100., "ms"),
        control(4, "Knee", 0., 24., 6., "dB"),
        control(5, "Makeup", -12., 24., 0., "dB"),
        switch(6, "Auto makeup"),
        control(7, "Mix", 0., 100., 100., "%"),
        switch(8, "Peak detection"),
        control(9, "Detector high-pass", 0., 500., 80., "Hz"),
        switch(10, "External sidechain"),
    ];
    fn new(rate: f32, _: u32) -> Self {
        Self {
            rate,
            p: std::array::from_fn(|i| Self::PARAMS[i].default as f32),
            ..Default::default()
        }
    }
    fn reset(&mut self) {
        *self = Self {
            rate: self.rate,
            p: self.p,
            ..Default::default()
        }
    }
    fn meter(&self, _: u32) -> f64 {
        self.peak.into()
    }
    fn set_param(&mut self, id: u32, v: f64) {
        if let Some(p) = Self::PARAMS.get(id as usize) {
            self.p[id as usize] = v.clamp(p.min, p.max) as f32;
        }
    }
    fn process(&mut self, input: &[&[f32]], out: &mut [&mut [f32]]) {
        let [
            threshold,
            ratio,
            a,
            r,
            knee,
            makeup,
            auto,
            mix,
            peak,
            hz,
            aux,
        ] = self.p;
        let coeff = |ms: f32| 1. - (-1000. / (ms * self.rate)).exp();
        let (attack, release, rms, slew) = (coeff(a), coeff(r), coeff(10.), coeff(5.));
        let hp = 1. - (-std::f32::consts::TAU * hz / self.rate).exp();
        let makeup = makeup
            + if auto > 0.5 {
                reduction(-12., threshold, ratio, knee).min(12.)
            } else {
                0.
            };
        let detector = if aux > 0.5 && input.len() >= 4 {
            &input[2..]
        } else {
            input
        };
        self.peak = 0.;
        for i in 0..input[0].len() {
            let mut level = 0f32;
            for (x, lp) in detector.iter().zip(&mut self.hp) {
                *lp += hp * (x[i] - *lp);
                level = level.max((x[i] - if hz > 0. { *lp } else { 0. }).abs());
            }
            self.power += rms * (level * level - self.power);
            let db = 10.
                * (if peak > 0.5 {
                    level * level
                } else {
                    self.power
                })
                .max(1e-12)
                .log10();
            let want = reduction(db, threshold, ratio, knee);
            self.gr += (want - self.gr) * if want > self.gr { attack } else { release };
            self.peak = self.peak.max(self.gr);
            self.makeup += slew * (makeup - self.makeup);
            let g = 1. + (gain(self.makeup - self.gr) - 1.) * mix / 100.;
            for (x, y) in input.iter().zip(out.iter_mut()) {
                y[i] = x[i] * g;
            }
        }
    }
}
export_clap!(Compressor);
#[test]
fn ratio_and_link() {
    let mut c = Compressor::new(48000., 256);
    c.set_param(9, 0.);
    let mut l = [0.; 9600];
    let mut r = l;
    c.process(&[&[1.; 9600], &[0.1; 9600]], &mut [&mut l, &mut r]);
    assert!((20. * l[9599].log10() + 18.).abs() < 0.02);
    assert!((r[9599] / l[9599] - 0.1).abs() < 1e-6);
    assert!(l[0] > l[9599]);
}
