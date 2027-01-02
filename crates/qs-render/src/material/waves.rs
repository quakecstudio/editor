// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, FTableForFunc, GLBE_Init

//! The waves that the scripts of materials move things by (FTEMAT-9.1).

use core::cell::Cell;
use core::f64::consts::TAU;

use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use super::{Shape, Wave};

/// `FTABLE_SIZE`: how many values of a wave there are.
const VALUES: f32 = 1024.0;
const LAST_VALUE: i32 = 1023;

/// Numbers from 0 to 1 that seem to be random, `frand`.
#[derive(Debug)]
pub(crate) struct Noise(Cell<u32>);

impl Noise {
    /// The numbers of the frame at `time`, the same each time that it is drawn.
    pub(super) const fn at(time: f32) -> Self {
        Self(Cell::new(time.to_bits()))
    }

    fn next(&self) -> f32 {
        // The numbers of `rand` in ISO C's own example.
        const FACTOR: u32 = 1_103_515_245;
        const STEP: u32 = 12345;
        const HALF_BITS: u32 = 16;
        const MOST: u32 = 0x7fff;
        let state = self.0.get().wrapping_mul(FACTOR).wrapping_add(STEP);
        self.0.set(state);
        let drawn = state.wrapping_shr(HALF_BITS) & MOST;
        double_to_float(f64::from(drawn) / f64::from(MOST))
    }
}

/// How far `turns` is into its wave, as one of the 1024 places that a wave has a value for.
fn part_of_turn(turns: f32) -> f32 {
    int_to_float(float_to_int(turns * VALUES) & LAST_VALUE) / VALUES
}

/// `R_FastSin`: the sine of an angle in turns.
pub(super) fn sine(turns: f32) -> f32 {
    double_to_float((f64::from(part_of_turn(turns)) * TAU).sin())
}

impl Shape {
    /// `FTABLE_EVALUATE`: how high the wave is after so many `turns`.
    fn height(self, turns: f32, noise: &Noise) -> f32 {
        const QUARTER: f32 = 0.25;
        const HALF: f32 = 0.5;
        const THREE_QUARTERS: f32 = 0.75;
        const SLOPE: f32 = 4.0;
        let part = part_of_turn(turns);
        match self {
            Self::Sine => sine(turns),
            Self::Triangle if part < QUARTER => part * SLOPE,
            Self::Triangle if part < THREE_QUARTERS => 2.0 - part * SLOPE,
            Self::Triangle => (part - THREE_QUARTERS) * SLOPE - 1.0,
            Self::Square if part < HALF => 1.0,
            Self::Square => -1.0,
            Self::Sawtooth => part,
            Self::InverseSawtooth => 1.0 - part,
            Self::Noise => noise.next() * (turns - turns.floor()),
        }
    }
}

impl Wave {
    /// The value at `time`, for what is `ahead` of the rest by so many waves.
    pub(super) fn value(&self, time: f32, ahead: f32, noise: &Noise) -> f32 {
        let turns = ahead + self.phase + self.rate * time;
        self.shape.height(turns, noise) * self.size + self.base
    }
}

#[cfg(test)]
mod tests;
