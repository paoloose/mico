use mico_clap::{Info, Param, Plugin, dsp::*, export_clap};
const fn controls() -> [Param; 40] {
    let mut params = [switch(0, "Enabled"); 40];
    let mut i = 0;
    while i < 8 {
        let n = i * 5;
        let k = n as u32;
        params[n] = Param {
            default: 1.,
            ..switch(k, "Enabled")
        };
        params[n + 1] = Param {
            stepped: true,
            ..control(k + 1, "Filter", 0., 5., 0., "")
        };
        params[n + 2] = control(k + 2, "Frequency", 20., 20000., CENTERS[i], "Hz");
        params[n + 3] = control(k + 3, "Gain", -18., 18., 0., "dB");
        params[n + 4] = control(k + 4, "Q", 0.15, 18., 0.707, "");
        i += 1;
    }
    params
}
pub struct Eq {
    rate: f32,
    params: [f32; 40],
    current: [Biquad; 8],
    history: [[[f64; 2]; 2]; 8],
    energy: [f32; 8],
}
impl Plugin for Eq {
    const INFO: Info = Info {
        id: c"site.paoloose.apps.mico.eq",
        name: c"Mico Equalizer",
        vendor: c"Mico the Micophone",
        url: c"https://github.com/paoloose/mico",
        version: c"0.1.0",
        description: c"Eight-band parametric EQ",
    };
    const CHANNELS: u32 = 2;
    const PARAMS: &'static [Param] = &controls();
    const METERS: &'static [Param] = &{
        let mut bins = [control(100, "Spectrum", -120., 12., -120., "dB"); 8];
        let mut i = 0;
        while i < 8 {
            bins[i].id += i as u32;
            i += 1;
        }
        bins
    };
    fn new(rate: f32, _: u32) -> Self {
        Self {
            rate,
            params: std::array::from_fn(|i| Self::PARAMS[i].default as f32),
            current: [Biquad::FLAT; 8],
            history: Default::default(),
            energy: [0.; 8],
        }
    }
    fn set_param(&mut self, id: u32, v: f64) {
        if let Some(p) = Self::PARAMS.get(id as usize) {
            self.params[id as usize] = v.clamp(p.min, p.max) as f32;
        }
    }
    fn reset(&mut self) {
        self.history = Default::default();
        self.energy = [0.; 8];
    }
    fn meter(&self, id: u32) -> f64 {
        20. * self.energy[id as usize - 100].max(1e-6).log10() as f64
    }
    fn process(&mut self, input: &[&[f32]], out: &mut [&mut [f32]]) {
        let n = input[0].len();
        for (x, y) in input.iter().zip(out.iter_mut()) {
            y.copy_from_slice(x);
        }
        for (b, p) in self.params.chunks_exact(5).enumerate() {
            let target = Biquad::design(p, self.rate);
            let current = &mut self.current[b].0;
            for i in 0..n {
                for (a, t) in current.iter_mut().zip(target.0) {
                    *a += (t - *a) * 0.005;
                }
                let [a, b1, c, d, e] = *current;
                for (ch, buf) in out.iter_mut().enumerate() {
                    let h = &mut self.history[b][ch];
                    let x = buf[i] as f64;
                    let y = a * x + h[0];
                    h[0] = b1 * x - d * y + h[1];
                    h[1] = c * x - e * y;
                    buf[i] = y as f32;
                }
            }
        }
        for (k, hz) in CENTERS.iter().enumerate() {
            let (sin, cos) = (std::f64::consts::TAU * hz / self.rate as f64).sin_cos();
            let (mut re, mut im) = (0., 0.);
            for &x in out[0].iter() {
                (re, im) = (re * cos - im * sin + x as f64, im * cos + re * sin);
            }
            self.energy[k] =
                (self.energy[k] * 0.94).max((2. * re.hypot(im) / n.max(1) as f64) as f32);
        }
    }
}
export_clap!(Eq);
#[test]
fn center_gain() {
    let b = Biquad::design(&[1., 0., 1000., 6., 1.], 48000.);
    assert!((b.db(1000., 48000.) - 6.).abs() < 0.001);
}
