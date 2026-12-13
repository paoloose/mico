//! A voice compressor with a peak envelope and no lookahead.
use mico_clap::{Info, Param, Plugin, export_clap};

pub struct Compressor {
    peak: f32,
    attack: f32,
    release: f32,
    threshold: f32,
    exponent: f32,
}

impl Plugin for Compressor {
    const INFO: Info = Info {
        id: c"site.paoloose.apps.mico.compressor",
        name: c"Mico Compressor",
        vendor: c"Mico the Micophone",
        url: c"https://github.com/paoloose/mico-the-micophone",
        version: c"0.1.0",
        description: c"Reduce loud peaks in your voice",
    };
    const PARAMS: &'static [Param] = &[
        Param {
            id: 0,
            name: "Threshold",
            min: -60.0,
            max: 0.0,
            default: -18.0,
            stepped: false,
            unit: "dB",
        },
        Param {
            id: 1,
            name: "Ratio",
            min: 1.0,
            max: 12.0,
            default: 3.0,
            stepped: false,
            unit: ":1",
        },
    ];

    fn new(rate: f32, _: u32) -> Self {
        let coefficient = |seconds: f32| 1.0 - (-1.0 / (seconds * rate)).exp();
        let mut plugin = Self {
            peak: 0.0,
            attack: coefficient(0.005),
            release: coefficient(0.120),
            threshold: 1.0,
            exponent: 0.0,
        };
        for p in Self::PARAMS {
            plugin.set_param(p.id, p.default);
        }
        plugin
    }

    fn set_param(&mut self, id: u32, value: f64) {
        match id {
            0 => self.threshold = 10_f32.powf(value.clamp(-60.0, 0.0) as f32 / 20.0),
            1 => self.exponent = 1.0 / value.clamp(1.0, 12.0) as f32 - 1.0,
            _ => {}
        }
    }

    fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]]) {
        if let (Some(input), Some(output)) = (inputs.first(), outputs.first_mut()) {
            for (&x, y) in input.iter().zip(output.iter_mut()) {
                let delta = x.abs() - self.peak;
                self.peak += delta
                    * if delta > 0.0 {
                        self.attack
                    } else {
                        self.release
                    };
                *y = if self.peak > self.threshold {
                    x * (self.peak / self.threshold).powf(self.exponent)
                } else {
                    x
                };
            }
        }
    }

    fn reset(&mut self) {
        self.peak = 0.0;
    }
}

export_clap!(Compressor);

#[test]
fn softens_loud_words_and_passes_quiet_ones() {
    let mut c = Compressor::new(48000.0, 4096);
    let mut out = [0.0; 4096];
    c.process(&[&[1.0; 4096]], &mut [&mut out]);
    assert!((20.0 * out[4095].log10() + 12.0).abs() < 0.01);
    c.reset();
    c.process(&[&[-0.03; 4096]], &mut [&mut out]);
    assert_eq!(out, [-0.03; 4096]);
}
