//! Mono vocal processor. All storage is allocated on activation.
use mico_clap::{Info, Param, Plugin, export_clap};
use mico_core::dsp::vocoder::Vocoder;

const fn control(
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
        stepped: id == 3,
        unit,
    }
}

// Two pitch-synchronous grains per voice. At each synthesis epoch, advance
// the source by a whole number of input periods to keep it near the dry tap.
// Reading faster within a grain raises the spectral envelope independently.
#[derive(Default)]
struct Head {
    phase: f32,
    previous: f32,
    next: f32,
    hop: f32,
}
impl Head {
    fn sample(&mut self, line: &Line, latency: f32, period: f32, ratio: f32, color: f32) -> f32 {
        if self.phase >= 1. || self.hop == 0. {
            self.phase = self.phase.fract();
            self.hop = period / ratio;
            self.previous = self.next;
            let advance = self.previous + self.hop;
            self.next = advance - (advance / period).round() * period;
        }
        let drift = self.hop * (1. - ratio * color);
        let a = line.read(latency + self.previous + self.phase * drift);
        let b = line.read(latency + self.next + (self.phase - 1.) * drift);
        let w = self.phase * self.phase * (3. - 2. * self.phase);
        self.phase += self.hop.recip();
        a + (b - a) * w
    }
}

struct Line {
    data: Vec<f32>,
    at: usize,
}
impl Line {
    fn new(len: usize) -> Self {
        Self {
            data: vec![0.; len.next_power_of_two()],
            at: 0,
        }
    }
    fn push(&mut self, x: f32) {
        self.at = (self.at + 1) & (self.data.len() - 1);
        self.data[self.at] = x;
    }
    fn get(&self, delay: usize) -> f32 {
        self.data[self.at.wrapping_sub(delay) & (self.data.len() - 1)]
    }
    fn read(&self, d: f32) -> f32 {
        let i = d as usize;
        let a = self.get(i);
        a + (self.get(i + 1) - a) * d.fract()
    }
    // Normalized autocorrelation of low-passed speech at about 8 kHz.
    // Prefer the earliest strong local maximum to avoid octave errors.
    fn period(&self, rate: f32) -> Option<f32> {
        let step = (rate / 8000.).round().max(1.) as usize;
        let hz = rate / step as f32;
        let n = (hz / 65.) as usize;
        let mut scores = [0.; 256];
        let mut best = 0;
        let start = (hz / 550.) as usize;
        for lag in start.saturating_sub(1)..=n + 1 {
            let (mut dot, mut energy) = (0., 0.);
            for i in 0..n {
                let a = self.get(i * step);
                let b = self.get((i + lag) * step);
                dot += a * b;
                energy += a * a + b * b;
            }
            scores[lag] = 2. * dot / (energy + 1e-7);
            if lag > start {
                let k = lag - 1;
                if scores[k] > 0.65
                    && scores[k] > scores[k - 1]
                    && scores[k] >= scores[lag]
                    && scores[k] > scores[best] + 0.06
                {
                    best = k;
                }
            }
        }
        if best == 0 {
            return None;
        }
        let (a, b, c) = (scores[best - 1], scores[best], scores[best + 1]);
        let fraction = 0.5 * (a - c) / (a - 2. * b + c);
        Some((best as f32 + fraction) * step as f32)
    }
}

pub struct Voice {
    rate: f32,
    latency: usize,
    input: Line,
    filtered: Line,
    echo: Line,
    room: [Line; 4],
    heads: [Head; 2],
    vocoder: Vocoder,
    phase: f32,
    countdown: usize,
    period: f32,
    voiced: f32,
    target: f32,
    ratios: [f32; 2],
    color: f32,
    values: [f32; 10],
    smooth: [f32; 10],
}

impl Plugin for Voice {
    const INFO: Info = Info {
        id: c"site.paoloose.apps.mico.voice",
        name: c"Voice Tweaker",
        vendor: c"Mico the Micophone",
        url: c"https://github.com/paoloose/mico-the-micophone",
        version: c"0.1.0",
        description: c"Live vocal pitch, harmony and character",
    };
    const PARAMS: &'static [Param] = &[
        control(0, "Pitch", -12., 12., 0., "st"),
        control(1, "Formant", -7., 7., 0., "st"),
        control(2, "Tune", 0., 100., 0., "%"),
        control(3, "Interval", -12., 12., 7., "st"),
        control(4, "Harmony", 0., 100., 0., "%"),
        control(5, "Robot", 0., 100., 0., "%"),
        control(6, "Vocoder", 0., 100., 0., "%"),
        control(7, "Echo", 0., 100., 0., "%"),
        control(8, "Room", 0., 100., 0., "%"),
        control(9, "Mix", 0., 100., 100., "%"),
    ];
    fn new(rate: f32, _: u32) -> Self {
        let rate = rate.clamp(8000., 384000.);
        let values = std::array::from_fn(|i| Self::PARAMS[i].default as f32);
        Self {
            rate,
            latency: (rate * 0.032).round() as usize,
            input: Line::new((rate * 0.09) as usize),
            filtered: Line::new((rate * 0.05) as usize),
            echo: Line::new((rate * 0.25) as usize),
            room: std::array::from_fn(|_| Line::new((rate * 0.05) as usize)),
            heads: Default::default(),
            vocoder: Vocoder::voice(rate),
            phase: 0.,
            countdown: 0,
            period: rate / 160.,
            voiced: 0.,
            target: 0.,
            ratios: [1.; 2],
            color: 1.,
            values,
            smooth: values,
        }
    }
    fn latency(&self) -> u32 {
        self.latency as u32
    }
    fn tail(&self) -> u32 {
        (self.rate * 3.) as u32
    }
    fn set_param(&mut self, id: u32, v: f64) {
        if let Some(p) = Self::PARAMS.get(id as usize)
            && v.is_finite()
        {
            let v = v.clamp(p.min, p.max);
            self.values[id as usize] = if p.stepped { v.round() } else { v } as f32;
        }
    }
    fn reset(&mut self) {
        for line in [&mut self.input, &mut self.filtered, &mut self.echo]
            .into_iter()
            .chain(&mut self.room)
        {
            line.data.fill(0.);
            line.at = 0;
        }
        self.heads = Default::default();
        self.vocoder.reset();
        self.phase = 0.;
        self.countdown = 0;
        self.period = self.rate / 160.;
        self.voiced = 0.;
        self.target = 0.;
        self.smooth = self.values;
    }
    fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]]) {
        let (Some(input), Some(out)) = (inputs.first(), outputs.first_mut()) else {
            return;
        };
        let slew = 1. - (-200. / self.rate).exp();
        let low = 1. - (-10000. / self.rate).exp();
        for (&x, y) in input.iter().zip(out.iter_mut()) {
            self.input.push(x);
            let prev = self.filtered.get(0);
            self.filtered.push(prev + low * (x - prev));
            for (s, t) in self.smooth.iter_mut().zip(self.values) {
                *s += slew * (t - *s);
            }
            if self.countdown == 0 {
                self.countdown = (self.rate / 125.) as usize;
                let found = self.filtered.period(self.rate);
                self.target = f32::from(found.is_some());
                if let Some(p) = found {
                    self.period = p;
                }
                let midi = 69. + 12. * (self.rate / (440. * self.period)).log2();
                let correction = (midi.round() - midi) * self.smooth[2] * 0.01;
                let pitch = self.smooth[0] + correction;
                self.ratios =
                    [pitch, pitch + self.smooth[3]].map(|s| (s.clamp(-12., 12.) / 12.).exp2());
                self.color = (self.smooth[1] / 12.).exp2();
            }
            self.countdown -= 1;
            self.voiced += slew * (self.target - self.voiced);
            let dry = self.input.get(self.latency);
            let [lead, second] = &mut self.heads;
            let mut voice = lead.sample(
                &self.input,
                self.latency as f32,
                self.period,
                self.ratios[0],
                self.color,
            );
            // A transposition can leave a fractional cycle of offset. Fade back
            // to the exact dry tap when the pitch controls return to neutral.
            let amount = ((self.ratios[0] - 1.).abs() + (self.color - 1.).abs()) * 1000.;
            voice = dry + (voice - dry) * amount.min(1.);
            let backing = second.sample(
                &self.input,
                self.latency as f32,
                self.period,
                self.ratios[1],
                self.color,
            );
            let harmony = self.smooth[4] * 0.01;
            voice = (voice + backing * harmony) / (1. + harmony * 0.6);
            voice = dry + self.voiced * (voice - dry);
            self.phase = (self.phase + 110. * self.ratios[0] / self.rate).fract();
            let carrier = self.phase * 2. - 1.;
            let synth = self.vocoder.sample(voice, [carrier; 2])[0];
            voice += self.smooth[5] * 0.01 * (voice * carrier * 1.7 - voice);
            voice += self.smooth[6] * 0.01 * (synth - voice);
            let echo = self.echo.get((self.rate * 0.24) as usize - 1);
            self.echo.push(voice + echo * 0.36);
            voice += echo * self.smooth[7] * 0.007;
            let mut room = 0.;
            for (line, d) in self.room.iter_mut().zip([0.0297, 0.0331, 0.0371, 0.0411]) {
                let tap = line.get((self.rate * d) as usize - 1);
                line.push(voice + tap * 0.72);
                room += tap;
            }
            voice += room * self.smooth[8] * 0.0015;
            *y = dry + (voice - dry) * self.smooth[9] * 0.01;
        }
    }
}
export_clap!(Voice);

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;
    fn tone(hz: f32, controls: &[(u32, f64)]) -> Vec<f32> {
        let mut v = Voice::new(48000., 256);
        for &(key, value) in controls {
            v.set_param(key, value);
        }
        v.reset();
        let input: Vec<_> = (0..48000)
            .map(|i| 0.4 * (TAU * hz * i as f32 / 48000.).sin())
            .collect();
        let mut out = vec![0.; input.len()];
        for (x, y) in input.chunks(127).zip(out.chunks_mut(127)) {
            v.process(&[x], &mut [y]);
        }
        out.split_off(24000)
    }
    fn amplitude(x: &[f32], hz: f32) -> f32 {
        let (mut a, mut b) = (0., 0.);
        for (i, y) in x.iter().enumerate() {
            let (sin, cos) = (TAU * hz * i as f32 / 48000.).sin_cos();
            a += sin * y;
            b += cos * y;
        }
        a.hypot(b) * 2. / x.len() as f32
    }
    #[test]
    fn octave_and_fifth_transpose_in_both_directions() {
        for (st, hz) in [(-12., 110.), (7., 329.63), (12., 440.)] {
            let out = tone(220., &[(0, st)]);
            assert!(amplitude(&out, hz) > 0.28, "{st} {}", amplitude(&out, hz));
            assert!(amplitude(&out, 220.) < 0.035);
        }
    }
    #[test]
    fn correction_and_harmony() {
        let out = tone(216., &[(2, 100.), (4, 75.)]);
        assert!(amplitude(&out, 220.) > 0.2);
        assert!(amplitude(&out, 329.63) > 0.12);
    }
    #[test]
    fn neutral_latency_reset_and_tail() {
        let mut v = Voice::new(48000., 4096);
        let mut x = [0.; 4096];
        x[0] = 0.5;
        let mut out = [0.; 4096];
        v.process(&[&x], &mut [&mut out]);
        assert_eq!(out[v.latency() as usize], 0.5);
        assert_eq!(out.iter().sum::<f32>(), 0.5);
        for p in Voice::PARAMS {
            v.set_param(p.id, p.max);
        }
        v.reset();
        v.process(&[&[0.; 4096]], &mut [&mut out]);
        assert_eq!(out, [0.; 4096]);
        for _ in 0..5 {
            v.process(&[&[0.15; 4096]], &mut [&mut out]);
            assert!(out.iter().all(|x| x.is_finite()));
        }
        v.process(&[&[0.; 4096]], &mut [&mut out]);
        assert!(out.iter().any(|x| x.abs() > 0.0001));
    }
}
