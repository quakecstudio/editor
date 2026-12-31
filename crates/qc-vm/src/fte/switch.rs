// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, casecmp_f, casecmp_i, casecmp_v, casecmp_s, casecmprange_f, casecmprange_i, casecmprange_v, casecmprange_bad

//! `switch` and its cases (FTEVM-14.4 to FTEVM-14.7).

use super::FteRun;
use super::fault::FteFault;
use super::operand::GlobalSlot;
use super::program::FteStatement;
use crate::error::RunError;

/// How the cases of a `switch` compare, `switchcomparison`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Comparison {
    /// As floats.
    #[default]
    Float,
    /// As vectors.
    Vector,
    /// As strings.
    String,
    /// As whole numbers, which entities and functions are too.
    Whole,
}

/// The value the cases are compared with: that of a global, read again at each case. Before any
/// `switch`, and after each call and return, it is global 0 as a float (FTEVM-14.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Switch {
    pub(super) slot: GlobalSlot,
    pub(super) comparison: Comparison,
}

impl FteRun<'_, '_> {
    /// `OP_CASE` (FTEVM-14.5): whether the value of the switch is a.
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEVM-14.5: casecmp_f and casecmp_v compare floats exactly"
    )]
    pub(super) fn case_matches(&mut self, st: &FteStatement) -> Result<bool, RunError> {
        let Switch { slot, comparison } = self.switch;
        Ok(match comparison {
            Comparison::Float => self.read::<f32>(slot)? == self.read::<f32>(st.a)?,
            Comparison::Whole => self.read::<i32>(slot)? == self.read::<i32>(st.a)?,
            Comparison::Vector => self.read_vector(slot)? == self.read_vector(st.a)?,
            Comparison::String => {
                let (value, case) = (self.read(slot)?, self.read(st.a)?);
                // casecmp_s reads the value's text before the case's.
                self.strcmp(case, value) == 0
            }
        })
    }

    /// `OP_CASERANGE` (FTEVM-14.6): whether the value of the switch is from a to b.
    pub(super) fn case_range_matches(&mut self, st: &FteStatement) -> Result<bool, RunError> {
        let Switch { slot, comparison } = self.switch;
        Ok(match comparison {
            Comparison::Float => {
                let value: f32 = self.read(slot)?;
                value >= self.read(st.a)? && value <= self.read(st.b)?
            }
            Comparison::Whole => {
                let value: i32 = self.read(slot)?;
                value >= self.read(st.a)? && value <= self.read(st.b)?
            }
            Comparison::Vector => {
                let least = self.read_vector(st.a)?;
                let most = self.read_vector(st.b)?;
                self.read_vector(slot)?
                    .into_iter()
                    .zip(least.into_iter().zip(most))
                    .all(|(value, (least, most))| value >= least && value <= most)
            }
            Comparison::String => return Err(self.fault(FteFault::CaseRangeType)),
        })
    }
}
