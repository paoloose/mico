//! Quantized 30 Hz analysis from scripts/showcase-audio.py. No PCM in the films.
use mico_ipc::{MeterPair, MeterViewData};

const STRIDE: usize = 461;
const DATA: &[u8; STRIDE * 240] = include_bytes!("meters.bin");
pub struct Frame(&'static [u8]);
fn signed(x: u8) -> f32 {
    (x as f32 - 128.) / 127.
}
impl Frame {
    pub fn at(t: f32) -> Self {
        let start = (t * 30.) as usize % 240 * STRIDE;
        Self(&DATA[start..start + STRIDE])
    }
    pub fn level(&self, index: usize) -> MeterPair {
        MeterPair {
            peak: self.0[index * 2] as f32 * -0.5,
            rms: self.0[index * 2 + 1] as f32 * -0.5,
        }
    }
    pub fn spectrum(&self, index: usize) -> MeterViewData {
        let start = 10 + index * 64;
        MeterViewData::Spectrum {
            bands: self.0[start..start + 64]
                .iter()
                .map(|&x| x as f32 * -0.5)
                .collect(),
        }
    }
    pub fn scope(&self) -> MeterViewData {
        MeterViewData::Scope {
            wave: self.0[202..330].iter().copied().map(signed).collect(),
        }
    }
    pub fn note(&self) -> u8 {
        self.0[330]
    }
    pub fn stereo(&self) -> MeterViewData {
        MeterViewData::Stereo {
            points: self.0[332..460]
                .chunks_exact(2)
                .map(|p| [signed(p[0]), signed(p[1])])
                .collect(),
            correlation: signed(self.0[331]),
            rms_db: [self.level(4).rms, -0.5 * self.0[460] as f32],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn processing_reduces_noise_and_peak_to_average_ratio() {
        let gap = Frame::at(0.15);
        assert!(gap.level(1).rms < gap.level(0).rms - 6.);
        let crest = |source| {
            let mut peak = -120f32;
            let mut energy = 0.;
            for i in 0..240 {
                let pair = Frame::at((i as f32 + 0.5) / 30.).level(source);
                peak = peak.max(pair.peak);
                energy += 10f32.powf(pair.rms / 10.);
            }
            peak - 10. * (energy / 240.).log10()
        };
        assert!(crest(2) < crest(1));
    }
}
