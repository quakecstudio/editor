// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_CommandLinePrecompilerOptions, QCC_SetDefaultProperties
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags

//! `qcc_framerate`, the rate a state function's frames are written for (FTEF-14.88): 0, the
//! engine's own, unless `#pragma framerate`, `-state-fps=`, `-Femulate-state` or `-std=hcc` set
//! it. Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

use qc_progs::TargetFormat;
use qs_bytes::atof::atof;

/// The frame rate `OP_STATE` runs at in Quake's engine, `0.1` seconds a frame.
const QUAKE_RATE: f32 = 10.0;
/// The frame rate `OP_STATE` runs at in Hexen II's engine.
const HEXEN2_RATE: f32 = 20.0;

/// `qcc_framerate`, a C `float`; kept as its bits so that a mark of it compares and hashes
/// whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FrameRate(u32);

impl FrameRate {
    /// 0: the target's own `OP_STATE` (`qcc_framerate = 0; //depends on target`).
    pub const ENGINE: Self = Self(0);

    /// `#pragma framerate`'s: `qcc_framerate = atof(msg); if (qcc_framerate < 0) qcc_framerate =
    /// 0;`.
    #[must_use]
    pub fn of_pragma(message: &[u8]) -> Self {
        let rate = Self::of_option(message);
        if rate.rate() < 0.0 {
            Self::ENGINE
        } else {
            rate
        }
    }

    /// `-state-fps=`'s: `qcc_framerate = atof(myargv[i]+11);`, a negative rate kept.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec FTEF-14.88: atof's double is stored in the float qcc_framerate"
    )]
    pub fn of_option(text: &[u8]) -> Self {
        Self::of_rate(atof(text) as f32)
    }

    /// `-std=hcc`'s, Hexen II's rate.
    pub(crate) fn hexen2() -> Self {
        Self::of_rate(HEXEN2_RATE)
    }

    /// `-Femulate-state` after this rate: `if (qcc_framerate>0 && state) ; else qcc_framerate =
    /// state?10:0;`, so a rate above 0 is kept and Quake's set otherwise; `-Fno-emulate-state`
    /// is [`Self::ENGINE`].
    #[must_use]
    pub(crate) fn emulated(self) -> Self {
        if self.positive() {
            self
        } else {
            Self::of_rate(QUAKE_RATE)
        }
    }

    /// A rate's mark; -0, which every use reads as 0 (`qcc_framerate>0`), is the mark of 0.
    fn of_rate(rate: f32) -> Self {
        if rate.to_bits() == (-0.0_f32).to_bits() {
            Self::ENGINE
        } else {
            Self(rate.to_bits())
        }
    }

    /// The rate, frames a second.
    #[must_use]
    pub fn rate(self) -> f32 {
        f32::from_bits(self.0)
    }

    /// `qcc_framerate>0`: false for 0, a negative rate and NaN.
    fn positive(self) -> bool {
        self.rate() > 0.0
    }

    /// The rate `OP_STATE` runs at for a target, `qcc_targetformat_ishexen2()?20:10`: Hexen
    /// II's engine's, or Quake's.
    fn engine_rate(format: TargetFormat) -> f32 {
        if format.targets_hexen2_engine() {
            HEXEN2_RATE
        } else {
            QUAKE_RATE
        }
    }

    /// For `OP_STATE` on the target `format`: the interval `self.nextthink` is set
    /// to after `time` when the opcode cannot be used, a rate other than the engine's (`if
    /// (qcc_framerate>0 && qcc_framerate != (qcc_targetformat_ishexen2()?20:10))`, then
    /// `QCC_MakeFloatConst(1/qcc_framerate)`); `None` when it can.
    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEF-14.88: FTEQCC compares the float rate exactly"
    )]
    pub fn state_interval(self, format: TargetFormat) -> Option<f32> {
        (self.positive() && self.rate() != Self::engine_rate(format)).then(|| 1.0 / self.rate())
    }

    /// For `OP_WSTATE`, which no engine has: the interval after `time`, `1/framerate` of
    /// `(qcc_framerate>0)?qcc_framerate:(qcc_targetformat_ishexen2()?20:10)`.
    #[must_use]
    pub fn weapon_interval(self, format: TargetFormat) -> f32 {
        let rate = if self.positive() {
            self.rate()
        } else {
            Self::engine_rate(format)
        };
        1.0 / rate
    }
}

#[cfg(test)]
mod tests {
    use super::FrameRate;
    use qc_progs::TargetFormat::{Hexen2, Standard};

    // spec FTEF-14.88: `#pragma framerate` is `atof` of its text, a negative rate 0
    #[test]
    fn the_pragma_reads_its_rate_with_atof() {
        assert_eq!(FrameRate::of_pragma(b"20").rate(), 20.0);
        assert_eq!(FrameRate::of_pragma(b" 12.5fps").rate(), 12.5);
        assert_eq!(FrameRate::of_pragma(b"0x10").rate(), 16.0);
        assert_eq!(FrameRate::of_pragma(b"-5"), FrameRate::ENGINE);
        assert_eq!(FrameRate::of_pragma(b"-0"), FrameRate::ENGINE);
        assert_eq!(FrameRate::of_option(b"-0"), FrameRate::ENGINE);
        assert_eq!(FrameRate::of_pragma(b"junk").rate(), 0.0);
        assert!(FrameRate::of_pragma(b"nan").rate().is_nan());
        assert_eq!(FrameRate::of_option(b"-5").rate(), -5.0);
    }

    // spec FTEF-14.88: `OP_STATE` is kept for no rate, a rate not above 0 and the engine's own,
    // 10 or Hexen II's 20; another rate sets `nextthink` to `time + 1/rate`
    #[test]
    fn a_state_is_the_engines_unless_its_rate_differs() {
        let rate = |text: &[u8]| FrameRate::of_option(text);
        assert_eq!(FrameRate::ENGINE.state_interval(Standard), None);
        assert_eq!(rate(b"-5").state_interval(Standard), None);
        assert_eq!(rate(b"nan").state_interval(Standard), None);
        assert_eq!(rate(b"10").state_interval(Standard), None);
        assert_eq!(rate(b"20").state_interval(Hexen2), None);
        assert_eq!(rate(b"20").state_interval(Standard), Some(0.05));
        assert_eq!(rate(b"10").state_interval(Hexen2), Some(0.1));
        assert_eq!(rate(b"3").state_interval(Standard), Some(1.0_f32 / 3.0));
    }

    // spec FTEF-14.88: `OP_WSTATE` takes the rate, else the target's engine's
    #[test]
    fn a_weapon_state_takes_the_rate_or_the_engines() {
        assert_eq!(FrameRate::ENGINE.weapon_interval(Standard), 0.1);
        assert_eq!(FrameRate::ENGINE.weapon_interval(Hexen2), 0.05);
        assert_eq!(FrameRate::of_option(b"-1").weapon_interval(Hexen2), 0.05);
        assert_eq!(FrameRate::of_option(b"4").weapon_interval(Standard), 0.25);
    }

    // spec FTEF-14.88: `-Femulate-state` keeps a rate above 0, else sets 10
    #[test]
    fn emulate_state_sets_quakes_rate() {
        let twenty = FrameRate::of_option(b"20");
        assert_eq!(twenty.emulated(), twenty);
        assert_eq!(FrameRate::ENGINE.emulated().rate(), 10.0);
        assert_eq!(FrameRate::of_option(b"-3").emulated().rate(), 10.0);
        assert_eq!(FrameRate::of_option(b"nan").emulated().rate(), 10.0);
        assert_eq!(FrameRate::hexen2().rate(), 20.0);
    }
}
