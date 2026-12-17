//! A stereo-linked lookahead peak limiter with a guaranteed sample-peak ceiling.
//!
//! Design: the required gain `g_req(n) = min(1, ceiling / peak(n))` is passed through
//! 1. a sliding minimum over `D + 1` frames,
//! 2. an exponential release (instant attack, so it never exceeds the minimum), and
//! 3. a moving average over `D + 1` frames,
//!
//! and then applied to the input delayed by `D` frames. Every value averaged for the output
//! frame `t` is a minimum over a window that contains `t`, so the applied gain is never larger
//! than `g_req(t)`: the ceiling holds by construction, and the attack is a smooth linear-ish
//! fade over the lookahead instead of a step. A final clamp guards against rounding error.

use super::gain::db_to_lin;
use crate::ENGINE_RATE;

/// Limiter settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimiterConfig {
    /// Output ceiling in dBFS (sample peak).
    pub ceiling_db: f32,
    /// Time for the gain to recover by ~63 % after a peak, in milliseconds.
    pub release_ms: f32,
    /// Lookahead in frames; also the latency the limiter adds.
    pub lookahead: usize,
}

impl Default for LimiterConfig {
    fn default() -> Self {
        Self {
            ceiling_db: -1.0,
            release_ms: 80.0,
            lookahead: 72,
        }
    }
}

const MAX_CH: usize = 2;

#[derive(Debug, Clone)]
pub struct LookaheadLimiter {
    channels: usize,
    ceiling: f32,
    release_coef: f32,
    lookahead: usize,
    // delay line, one ring of `lookahead` frames per channel
    delay: [Vec<f32>; MAX_CH],
    delay_pos: usize,
    // monotonic deque for the sliding minimum (ring of capacity window + 1)
    dq_val: Vec<f32>,
    dq_idx: Vec<u64>,
    dq_head: usize,
    dq_len: usize,
    window: u64,
    t: u64,
    release: f32,
    // moving average
    box_buf: Vec<f32>,
    box_pos: usize,
    box_sum: f64,
    since_resum: usize,
    // metering: lowest applied gain since last `take_min_gain`
    min_gain: f32,
}

impl LookaheadLimiter {
    /// Creates a limiter for 1 or 2 channels. Allocates; call off the real-time thread.
    pub fn new(channels: usize, cfg: LimiterConfig) -> Self {
        assert!(
            (1..=MAX_CH).contains(&channels),
            "limiter supports 1 or 2 channels"
        );
        let d = cfg.lookahead.max(1);
        let window = d + 1;
        let mut lim = Self {
            channels,
            ceiling: 1.0,
            release_coef: 0.0,
            lookahead: d,
            delay: [vec![0.0; d], vec![0.0; d]],
            delay_pos: 0,
            dq_val: vec![1.0; window + 1],
            dq_idx: vec![0; window + 1],
            dq_head: 0,
            dq_len: 0,
            window: window as u64,
            t: 0,
            release: 1.0,
            box_buf: vec![1.0; window],
            box_pos: 0,
            box_sum: window as f64,
            since_resum: 0,
            min_gain: 1.0,
        };
        lim.set_ceiling_db(cfg.ceiling_db);
        lim.set_release_ms(cfg.release_ms);
        lim
    }

    pub fn set_ceiling_db(&mut self, db: f32) {
        self.ceiling = db_to_lin(db.min(0.0)).max(1e-6);
    }

    pub fn set_release_ms(&mut self, ms: f32) {
        let frames = (ms.max(1.0) * ENGINE_RATE as f32 / 1000.0).max(1.0);
        // macOS expf rounds the 80 ms coefficient one ULP low. That error
        // accumulates across thousands of frames during gain recovery.
        self.release_coef = (-1.0 / f64::from(frames)).exp() as f32;
    }

    pub fn ceiling(&self) -> f32 {
        self.ceiling
    }

    /// Latency added by the limiter, in frames.
    pub fn latency(&self) -> u32 {
        self.lookahead as u32
    }

    /// Clears all state (silence history, unity gain).
    pub fn reset(&mut self) {
        for d in &mut self.delay {
            d.fill(0.0);
        }
        self.delay_pos = 0;
        self.dq_head = 0;
        self.dq_len = 0;
        self.t = 0;
        self.release = 1.0;
        self.box_buf.fill(1.0);
        self.box_pos = 0;
        self.box_sum = self.box_buf.len() as f64;
        self.since_resum = 0;
        self.min_gain = 1.0;
    }

    /// Returns the lowest gain applied since the previous call (1.0 = no reduction).
    pub fn take_min_gain(&mut self) -> f32 {
        std::mem::replace(&mut self.min_gain, 1.0)
    }

    #[inline]
    fn push_min(&mut self, v: f32) -> f32 {
        let cap = self.dq_val.len();
        // pop back while back >= v
        while self.dq_len > 0 {
            let back = (self.dq_head + self.dq_len - 1) % cap;
            if self.dq_val[back] >= v {
                self.dq_len -= 1;
            } else {
                break;
            }
        }
        let slot = (self.dq_head + self.dq_len) % cap;
        self.dq_val[slot] = v;
        self.dq_idx[slot] = self.t;
        self.dq_len += 1;
        // drop entries that left the window
        while self.dq_idx[self.dq_head] + self.window <= self.t {
            self.dq_head = (self.dq_head + 1) % cap;
            self.dq_len -= 1;
        }
        // Frames before the first input count as silence (gain 1.0).
        self.dq_val[self.dq_head]
    }

    /// Processes `frames` frames of the given channels in place.
    pub fn process(&mut self, chans: &mut [&mut [f32]], frames: usize) {
        debug_assert_eq!(chans.len(), self.channels);
        let ceiling = self.ceiling;
        let b = self.box_buf.len();
        for i in 0..frames {
            let mut peak = 0.0f32;
            for ch in chans.iter() {
                peak = peak.max(ch[i].abs());
            }
            let req = if peak > ceiling { ceiling / peak } else { 1.0 };
            let m = self.push_min(req);
            self.t += 1;

            self.release = if m <= self.release {
                m
            } else {
                m + (self.release - m) * self.release_coef
            };

            let r = self.release;
            self.box_sum += r as f64 - self.box_buf[self.box_pos] as f64;
            self.box_buf[self.box_pos] = r;
            self.box_pos += 1;
            if self.box_pos == b {
                self.box_pos = 0;
            }
            self.since_resum += 1;
            if self.since_resum >= 1 << 16 {
                self.box_sum = self.box_buf.iter().map(|&x| x as f64).sum();
                self.since_resum = 0;
            }
            let gain = (self.box_sum / b as f64) as f32;
            if gain < self.min_gain {
                self.min_gain = gain;
            }

            let p = self.delay_pos;
            for (c, ch) in chans.iter_mut().enumerate() {
                let delayed = self.delay[c][p];
                self.delay[c][p] = ch[i];
                ch[i] = (delayed * gain).clamp(-ceiling, ceiling);
            }
            self.delay_pos += 1;
            if self.delay_pos == self.lookahead {
                self.delay_pos = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(lim: &mut LookaheadLimiter, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut chans: [&mut [f32]; 2] = [l, r];
        lim.process(&mut chans, n);
    }

    #[test]
    fn quiet_signal_is_only_delayed() {
        let cfg = LimiterConfig::default();
        let mut lim = LookaheadLimiter::new(2, cfg);
        let input: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let mut l = input.clone();
        let mut r = input.clone();
        run(&mut lim, &mut l, &mut r);
        let d = cfg.lookahead;
        for i in d..1000 {
            assert!((l[i] - input[i - d]).abs() < 1e-6, "frame {i}");
        }
        assert!(l[..d].iter().all(|&x| x == 0.0));
        assert_eq!(lim.take_min_gain(), 1.0);
    }

    #[test]
    fn loud_signal_never_exceeds_ceiling() {
        let mut lim = LookaheadLimiter::new(2, LimiterConfig::default());
        let mut l: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin() * 4.0).collect();
        let mut r = l.clone();
        run(&mut lim, &mut l, &mut r);
        let ceil = lim.ceiling();
        assert!(l.iter().chain(r.iter()).all(|x| x.abs() <= ceil + 1e-6));
        assert!(lim.take_min_gain() < 0.3);
    }

    #[test]
    fn gain_recovers_after_peak() {
        let mut lim = LookaheadLimiter::new(1, LimiterConfig::default());
        let mut buf = vec![0.1f32; 48_000];
        buf[100] = 2.0;
        let n = buf.len();
        let mut chans: [&mut [f32]; 1] = [&mut buf];
        lim.process(&mut chans, n);
        // one second later the 0.1 signal passes at full level again
        assert!((buf[n - 1] - 0.1).abs() < 1e-4);
    }

    #[test]
    fn attack_is_smooth_not_a_step() {
        let mut lim = LookaheadLimiter::new(1, LimiterConfig::default());
        let mut buf = vec![0.5f32; 400];
        for x in &mut buf[200..] {
            *x = 2.0;
        }
        let n = buf.len();
        let mut chans: [&mut [f32]; 1] = [&mut buf];
        lim.process(&mut chans, n);
        // Before the loud part arrives at the output (frame 272) the gain fades gradually:
        // no two consecutive output frames of the steady 0.5 region differ by much.
        let d = 72;
        for i in d + 1..200 + d {
            assert!(
                (buf[i] - buf[i - 1]).abs() < 0.02,
                "jump at {i}: {} -> {}",
                buf[i - 1],
                buf[i]
            );
        }
    }
}
