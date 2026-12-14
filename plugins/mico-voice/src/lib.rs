//! Mono vocal processor. All storage is allocated on activation.
use mico_clap::{Info, Param, Plugin, export_clap};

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
        stepped: matches!(id, 3 | 10..=12),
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
    drift: f32,
}
impl Head {
    fn sample(&mut self, line: &Line, latency: f32, period: f32, ratio: f32, color: f32) -> f32 {
        if self.phase >= 1. || self.hop == 0. {
            let remainder = self.phase.fract() * self.hop;
            self.hop = period / ratio;
            self.phase = remainder / self.hop;
            // Keep the read slope fixed throughout each crossfade. Tracker updates
            // between epochs must never move a tap instantaneously.
            self.drift = (self.hop * (1. - ratio * color)).clamp(-latency * 0.72, latency * 0.72);
            self.previous = self.next;
            let advance = self.previous + self.hop;
            self.next = advance - (advance / period).round() * period;
        }
        let drift = self.drift;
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
    // YIN: the first sufficiently deep trough in the cumulative mean
    // normalized difference, refined to sub-sample accuracy. Compare a
    // window centred close to the delayed dry tap. Ignore silence and hiss.
    fn period(&self, rate: f32) -> Option<f32> {
        let stride = (rate / 8000.).round().max(1.) as usize;
        let hz = rate / stride as f32;
        let n = (hz / 65.) as usize;
        let start = (hz / 550.) as usize;
        let offset = (rate * 0.018) as usize;
        let mut signal = [0.; 384];
        for (i, x) in signal[..2 * n + 1].iter_mut().enumerate() {
            *x = self.get(offset + i * stride);
        }
        if signal[..n].iter().map(|x| x * x).sum::<f32>() < n as f32 * 1e-7 {
            return None;
        }
        let mut total = 0.;
        let (mut a, mut b) = (1., 1.);
        for lag in 1..=n + 1 {
            let diff = signal[..n]
                .iter()
                .zip(&signal[lag..])
                .map(|(x, y)| (x - y) * (x - y))
                .sum::<f32>();
            total += diff;
            let c = if total > 1e-12 {
                diff * lag as f32 / total
            } else {
                1.
            };
            if lag > start && b < 0.15 && b < a && b <= c {
                let fraction = 0.5 * (a - c) / (a - 2. * b + c);
                return Some(((lag - 1) as f32 + fraction) * stride as f32);
            }
            (a, b) = (b, c);
        }
        None
    }
}

fn allowed(note: i32, key: i32, scale: i32) -> bool {
    let degree = (note - key).rem_euclid(12);
    match scale {
        1 => matches!(degree, 0 | 2 | 4 | 5 | 7 | 9 | 11),
        2 => matches!(degree, 0 | 2 | 3 | 5 | 7 | 8 | 10),
        _ => true,
    }
}

fn nearest(midi: f32, key: i32, scale: i32, held: Option<i32>) -> i32 {
    let base = midi.round() as i32;
    let distance = |n: i32| (n as f32 - midi).abs() - if Some(n) == held { 0.18 } else { 0. };
    (base - 2..=base + 2)
        .filter(|&n| allowed(n, key, scale))
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(base)
}

// Diatonic intervals follow the sung degree. Chromatic mode uses fixed
// semitone distances. Zero denotes an unused voice except for Custom.
fn chord(kind: i32, custom: f32, note: i32, key: i32, scale: i32) -> [f32; 3] {
    let degree = |steps: usize, fixed: f32| {
        if scale == 0 {
            return fixed;
        }
        (1..=12)
            .filter(|d| allowed(note + d, key, scale))
            .nth(steps - 1)
            .unwrap_or(12) as f32
    };
    let third = degree(2, 4.);
    let fifth = degree(4, 7.);
    let seventh = degree(6, 11.);
    match kind {
        1 => [third, 0., 0.],
        2 => [7., 0., 0.],
        3 => [third, fifth, 0.],
        4 => [third, fifth - 12., 0.],
        5 => [third, fifth, seventh],
        6 => [third, fifth, seventh - 12.],
        7 => [12., 0., 0.],
        8 => [-12., 0., 0.],
        9 => [12., -12., 0.],
        10 => [12., -12., 7.],
        _ => [custom, 0., 0.],
    }
}

pub struct Voice {
    rate: f32,
    latency: usize,
    input: Line,
    filtered: Line,
    echo: Line,
    reverb: [Line; 4],
    damping: [f32; 4],
    diffusion: [Line; 3],
    heads: [Head; 4],
    held: Option<i32>,
    correction: f32,
    backing: [f32; 3],
    gains: [f32; 3],
    countdown: usize,
    period: f32,
    voiced: f32,
    lead_mix: f32,
    target: f32,
    ratios: [f32; 4],
    color: f32,
    values: [f32; 14],
    smooth: [f32; 14],
}

impl Plugin for Voice {
    const INFO: Info = Info {
        id: c"site.paoloose.apps.mico.voice",
        name: c"Voice Tweaker",
        vendor: c"Mico the Micophone",
        url: c"https://github.com/paoloose/mico-the-micophone",
        version: c"0.2.0",
        description: c"Live vocal pitch, harmony and character",
    };
    const PARAMS: &'static [Param] = &[
        control(0, "Pitch", -12., 12., 0., "st"),
        control(1, "Formant", -7., 7., 0., "st"),
        control(2, "Auto Pitch", 0., 100., 0., "%"),
        control(3, "Interval", -12., 12., 7., "st"),
        control(4, "Harmony", 0., 100., 0., "%"),
        // IDs 5 and 6 are retired. Never reinterpret saved modulation.
        control(7, "Delay", 0., 100., 0., "%"),
        control(8, "Reverb", 0., 100., 0., "%"),
        control(9, "Mix", 0., 100., 100., "%"),
        control(10, "Key", 0., 11., 0., ""),
        control(11, "Scale", 0., 2., 0., ""),
        control(12, "Voicing", 0., 10., 0., ""),
        control(13, "Retune", 0., 200., 35., "ms"),
    ];
    fn new(rate: f32, _: u32) -> Self {
        let rate = rate.clamp(8000., 384000.);
        let mut values = [0.; 14];
        for p in Self::PARAMS {
            values[p.id as usize] = p.default as f32;
        }
        Self {
            rate,
            latency: (rate * 0.032).round() as usize,
            input: Line::new((rate * 0.09) as usize),
            filtered: Line::new((rate * 0.05) as usize),
            echo: Line::new((rate * 0.25) as usize),
            damping: [0.; 4],
            diffusion: std::array::from_fn(|_| Line::new((rate * 0.009) as usize)),
            reverb: std::array::from_fn(|_| Line::new((rate * 0.05) as usize)),
            heads: Default::default(),
            held: None,
            correction: 0.,
            backing: [0.; 3],
            gains: [0.; 3],
            countdown: 0,
            period: rate / 160.,
            voiced: 0.,
            lead_mix: 0.,
            target: 0.,
            ratios: [1.; 4],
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
        if let Some(p) = Self::PARAMS.iter().find(|p| p.id == id)
            && v.is_finite()
        {
            let v = v.clamp(p.min, p.max);
            self.values[id as usize] = if p.stepped { v.round() } else { v } as f32;
        }
    }
    fn reset(&mut self) {
        for line in [&mut self.input, &mut self.filtered, &mut self.echo]
            .into_iter()
            .chain(&mut self.reverb)
            .chain(&mut self.diffusion)
        {
            line.data.fill(0.);
            line.at = 0;
        }
        self.damping = [0.; 4];
        self.heads = Default::default();
        self.held = None;
        self.correction = 0.;
        self.gains = [0.; 3];
        self.countdown = 0;
        self.period = self.rate / 160.;
        self.voiced = 0.;
        self.lead_mix = 0.;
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
                let midi = 69. + 12. * (self.rate / (440. * self.period)).log2() + self.smooth[0];
                let key = self.values[10] as i32;
                let scale = self.values[11] as i32;
                let note = nearest(midi, key, scale, self.held);
                let error = (note as f32 - midi) * self.smooth[2] * 0.01;
                let speed = 1. - (-8. / self.values[13].max(0.01)).exp();
                if found.is_none() {
                    self.held = None;
                    self.correction = 0.;
                } else {
                    self.correction += speed * (error - self.correction);
                    self.held = Some(note);
                }
                let pitch = self.smooth[0] + self.correction;
                let kind = self.values[12] as i32;
                let intervals = chord(kind, self.values[3], note, key, scale);
                self.ratios[0] = (pitch / 12.).exp2();
                for (i, d) in intervals.into_iter().enumerate() {
                    self.backing[i] = f32::from(d != 0. || (i == 0 && kind == 0));
                    if self.backing[i] > 0. {
                        self.ratios[i + 1] = ((pitch + d) / 12.).exp2();
                    }
                }
                self.color = (self.smooth[1] / 12.).exp2();
            }
            self.countdown -= 1;
            self.voiced += slew * (self.target - self.voiced);
            let dry = self.input.get(self.latency);
            let [lead, rest @ ..] = &mut self.heads;
            let mut voice = lead.sample(
                &self.input,
                self.latency as f32,
                self.period,
                self.ratios[0],
                self.color,
            );
            // A transposition can leave a fractional cycle of offset. Fade back
            // to the exact dry tap when the pitch controls return to neutral.
            // Stay on the same phase even as a tuned voice passes through
            // unity. Switching taps there can jump nearly a whole waveform.
            let active = self.values[0] != 0. || self.values[1] != 0. || self.values[2] > 0.;
            self.lead_mix += slew * (f32::from(active) - self.lead_mix);
            voice = dry + (voice - dry) * self.lead_mix;
            let mut backing = 0.;
            let mut power = 0.;
            for (i, head) in rest.iter_mut().enumerate() {
                self.gains[i] += slew * (self.backing[i] - self.gains[i]);
                if self.gains[i] > 0.0001 && self.smooth[4] > 0.001 {
                    backing += self.gains[i]
                        * head.sample(
                            &self.input,
                            self.latency as f32,
                            self.period,
                            self.ratios[i + 1],
                            self.color,
                        );
                    power += self.gains[i] * self.gains[i];
                }
            }
            let harmony = self.smooth[4] * 0.01;
            voice = (voice + backing * harmony / power.max(1.).sqrt()) / (1. + harmony * 0.6);
            voice = dry + self.voiced * (voice - dry);
            let echo = self.echo.get((self.rate * 0.24) as usize - 1);
            self.echo.push(voice + echo * 0.36);
            voice += echo * self.smooth[7] * 0.007;
            // Parallel damped combs followed by all-pass diffusion. Keep
            // the dry lead outside this path so consonants stay distinct.
            let mut wet = 0.;
            for ((line, lp), d) in self
                .reverb
                .iter_mut()
                .zip(&mut self.damping)
                .zip([0.0297, 0.0331, 0.0371, 0.0411])
            {
                let tap = line.get((self.rate * d) as usize - 1);
                *lp += low * (tap - *lp);
                line.push(voice + *lp * 0.72);
                wet += tap;
            }
            for (line, d) in self.diffusion.iter_mut().zip([0.0083, 0.0051, 0.0017]) {
                let tap = line.get((self.rate * d) as usize - 1);
                let diffused = tap - 0.55 * wet;
                line.push(wet + 0.55 * diffused);
                wet = diffused;
            }
            voice += wet * self.smooth[8] * 0.0015;
            *y = dry + (voice - dry) * self.smooth[9] * 0.01;
        }
    }
}
export_clap!(Voice);

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;
    #[test]
    fn pitch_sweep_does_not_click_at_note_or_grain_boundaries() {
        // A legato sweep crosses several scale boundaries and unity ratios.
        let mut v = Voice::new(48000., 128);
        v.set_param(2, 100.);
        v.reset();
        let mut phase = 0f64;
        let input: Vec<_> = (0..96000)
            .map(|i| {
                phase += std::f64::consts::TAU * (180. + i as f64 / 1200.) / 48000.;
                0.4 * phase.sin() as f32
            })
            .collect();
        let mut out = vec![0.; input.len()];
        v.process(&[&input], &mut [&mut out]);
        let max = out[4800..]
            .windows(2)
            .map(|s| (s[1] - s[0]).abs())
            .fold(0f32, f32::max);
        assert!(max < 0.02, "peak step {max}");
    }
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
    fn stable_scale_and_chord_tracking() {
        assert_eq!(nearest(60.55, 0, 0, Some(60)), 60);
        assert_eq!(nearest(60.7, 0, 0, Some(60)), 61);
        assert_eq!(nearest(61.2, 0, 1, None), 62);
        assert_eq!(nearest(61.2, 2, 1, None), 61);
        assert_eq!(chord(5, 0., 60, 0, 1), [4., 7., 11.]);
        assert_eq!(chord(5, 0., 62, 0, 1), [3., 7., 10.]);
        assert_eq!(chord(3, 0., 60, 0, 2), [3., 7., 0.]);
        let out = tone(220., &[(12, 3.), (4, 100.), (11, 2.), (10, 9.)]);
        for f in [220., 261.63, 329.63] {
            assert!(amplitude(&out, f) > 0.12);
        }
    }
    #[test]
    fn tuning_rejects_silence_and_unvoiced_noise() {
        for rate in [8000., 11999., 44100., 48000., 96000., 192000.] {
            let mut line = Line::new((rate * 0.05) as usize);
            assert_eq!(line.period(rate), None);
            let mut x = 7u32;
            for _ in 0..line.data.len() {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                line.push(x as f32 / u32::MAX as f32 - 0.5);
            }
            assert_eq!(line.period(rate), None);
        }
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
