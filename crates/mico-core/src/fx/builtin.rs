//! Processors shipped with v0.1. They exist mainly to exercise the [`Processor`] contract.

use super::{
    AudioBlock, ParamDescriptor, ParamId, ProcessConfig, ProcessContext, Processor,
    ProcessorDescriptor, ProcessorKind, Unit,
};
use crate::dsp::{LimiterConfig, LookaheadLimiter, SmoothedGain, db_to_lin};
use crate::ms_to_frames;

/// A smoothed gain.
#[derive(Debug)]
pub struct Gain {
    gain_db: f32,
    gain: SmoothedGain,
    ramp: u32,
}

impl Gain {
    pub const PARAM_GAIN_DB: ParamId = 0;

    const PARAMS: [ParamDescriptor; 1] = [ParamDescriptor {
        id: Self::PARAM_GAIN_DB,
        key: "gain_db",
        name: "Gain",
        min: -48.0,
        max: 24.0,
        default: 0.0,
        unit: Unit::Decibels,
    }];

    pub const DESCRIPTOR: ProcessorDescriptor = ProcessorDescriptor {
        type_id: "gain",
        name: "Gain",
        kind: ProcessorKind::Sync,
        params: &Self::PARAMS,
    };

    /// Jumps to the target gain without ramping (for tests and initial setup).
    pub fn snap(&mut self) {
        let t = self.gain.target();
        self.gain.set_now(t);
    }
}

impl Default for Gain {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            gain: SmoothedGain::new(1.0),
            ramp: ms_to_frames(20.0),
        }
    }
}

impl Processor for Gain {
    fn descriptor(&self) -> &'static ProcessorDescriptor {
        &Self::DESCRIPTOR
    }

    fn prepare(&mut self, _cfg: &ProcessConfig) {}

    fn reset(&mut self) {
        self.snap();
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        if id == Self::PARAM_GAIN_DB {
            let p = &Self::PARAMS[0];
            self.gain_db = value.clamp(p.min, p.max);
            self.gain.set(db_to_lin(self.gain_db), self.ramp);
        }
    }

    fn param(&self, id: ParamId) -> Option<f32> {
        (id == Self::PARAM_GAIN_DB).then_some(self.gain_db)
    }

    fn process(&mut self, block: &mut AudioBlock<'_, '_>, _ctx: &ProcessContext<'_>) {
        let n = block.frames();
        self.gain.apply_multi(block.raw_mut(), n);
    }
}

/// The lookahead peak limiter as an insertable processor.
#[derive(Debug, Default)]
pub struct Limiter {
    cfg: LimiterConfig,
    inner: Option<LookaheadLimiter>,
}

impl Limiter {
    pub const PARAM_CEILING_DB: ParamId = 0;
    pub const PARAM_RELEASE_MS: ParamId = 1;

    const PARAMS: [ParamDescriptor; 2] = [
        ParamDescriptor {
            id: Self::PARAM_CEILING_DB,
            key: "ceiling_db",
            name: "Ceiling",
            min: -48.0,
            max: 0.0,
            default: -1.0,
            unit: Unit::Decibels,
        },
        ParamDescriptor {
            id: Self::PARAM_RELEASE_MS,
            key: "release_ms",
            name: "Release",
            min: 1.0,
            max: 2000.0,
            default: 80.0,
            unit: Unit::Milliseconds,
        },
    ];

    pub const DESCRIPTOR: ProcessorDescriptor = ProcessorDescriptor {
        type_id: "limiter",
        name: "Limiter",
        kind: ProcessorKind::Sync,
        params: &Self::PARAMS,
    };
}

impl Processor for Limiter {
    fn descriptor(&self) -> &'static ProcessorDescriptor {
        &Self::DESCRIPTOR
    }

    fn prepare(&mut self, cfg: &ProcessConfig) {
        self.inner = Some(LookaheadLimiter::new(cfg.channels, self.cfg));
    }

    fn reset(&mut self) {
        if let Some(l) = &mut self.inner {
            l.reset();
        }
    }

    fn latency(&self) -> u32 {
        self.cfg.lookahead as u32
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        match id {
            Self::PARAM_CEILING_DB => {
                self.cfg.ceiling_db = value.clamp(-48.0, 0.0);
                if let Some(l) = &mut self.inner {
                    l.set_ceiling_db(self.cfg.ceiling_db);
                }
            }
            Self::PARAM_RELEASE_MS => {
                self.cfg.release_ms = value.clamp(1.0, 2000.0);
                if let Some(l) = &mut self.inner {
                    l.set_release_ms(self.cfg.release_ms);
                }
            }
            _ => {}
        }
    }

    fn param(&self, id: ParamId) -> Option<f32> {
        match id {
            Self::PARAM_CEILING_DB => Some(self.cfg.ceiling_db),
            Self::PARAM_RELEASE_MS => Some(self.cfg.release_ms),
            _ => None,
        }
    }

    fn process(&mut self, block: &mut AudioBlock<'_, '_>, _ctx: &ProcessContext<'_>) {
        if let Some(l) = &mut self.inner {
            let n = block.frames();
            l.process(block.raw_mut(), n);
        }
    }
}
