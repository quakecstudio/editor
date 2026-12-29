// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_makevectors, PF_random, PF_normalize, PF_vlen, PF_vectoyaw, PF_vectoangles, PF_rint, PF_floor, PF_ceil, PF_fabs, PF_ftos, PF_vtos
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_cmds.c, PF_stof

//! Computing with numbers and vectors, and turning them into text and back.

use qc_edict::system::SysGlobal;
use qc_vm::Context;
use qs_bytes::atof::atof;

use super::BaseBuiltins;
use super::engine_vars::write_system_vector;
use super::parms::{
    PARM0, read_parm_float, read_parm_vector, write_return_float, write_return_string,
    write_return_vector,
};
use crate::error::BuiltinError;
use crate::math;

impl BaseBuiltins {
    pub(super) fn b_makevectors(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let ang = read_parm_vector(context, PARM0)?;
        let (forward, right, up) = math::makevectors(ang);
        write_system_vector(context, SysGlobal::VForward, forward)?;
        write_system_vector(context, SysGlobal::VRight, right)?;
        write_system_vector(context, SysGlobal::VUp, up)?;
        Ok(())
    }

    pub(super) fn b_random(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let rand_value = self.engine.rng.next_rand();
        write_return_float(context, math::random(rand_value))
    }

    pub(super) fn b_normalize(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_vector(context, math::normalize(v))
    }

    pub(super) fn b_vlen(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_float(context, math::vlen(v))
    }

    pub(super) fn b_vectoyaw(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_float(context, math::vectoyaw(v))
    }

    pub(super) fn b_vectoangles(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_vector(context, math::vectoangles(v))
    }

    pub(super) fn b_rint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::rint(f))
    }

    pub(super) fn b_floor(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::floor(f))
    }

    pub(super) fn b_ceil(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::ceil(f))
    }

    pub(super) fn b_fabs(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::fabs(f))
    }

    /// `ftos(f)` (BUILTIN-7.1): the text goes in the one engine buffer, whose value is returned.
    pub(super) fn b_ftos(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        let value = self.engine.strings.set_temp(math::ftos(f).into_bytes());
        write_return_string(context, value)
    }

    /// `vtos(v)` (BUILTIN-7.2): the text goes in the one engine buffer, whose value is returned.
    pub(super) fn b_vtos(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        let value = self.engine.strings.set_temp(math::vtos(v).into_bytes());
        write_return_string(context, value)
    }

    /// `stof(s)`, vkQuake's and QuakeWorld's `PF_stof` (BUILTIN-18.25, QW-3.3): C's `atof` of
    /// `s`, as a float.
    pub(super) fn b_stof(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "BUILTIN-18.25: G_FLOAT of a double rounds it to the nearest float, as here"
        )]
        let value = atof(&text) as f32;
        write_return_float(context, value)
    }
}
