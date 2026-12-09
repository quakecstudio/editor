// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_CreateBaseline

//! The messages a Hexen II server writes where they are not Quake's (H2-13).

use qc_edict::EdictNumber;
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int};

use super::{Baseline, SVC_SPAWNBASELINE};
use crate::builtins::SimCall;
use crate::protocol::{EntAlpha, EntScale};

/// The low byte, what a `byte` field of `entity_state_t` keeps (H2-13.2).
const BYTE: i32 = 0xff;
/// `scale*100.0`: the byte's hundredths (H2-13.2).
const SCALE_STEPS: f64 = 100.0;
/// `abslight*255.0` (H2-13.2).
const ABSLIGHT_STEPS: f64 = 255.0;

/// Hexen II's `scale`, `drawflags` and `abslight` bytes of an `entity_state_t` (H2-13.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hexen2Look {
    scale: i32,
    drawflags: i32,
    abslight: i32,
}

impl SimCall<'_, '_, '_> {
    /// Hexen II's `SV_CreateBaseline` for edict `n` (H2-13.2): a client's slot has model 0 and
    /// its own colormap, another entity its model's index; the frame, skin, scale, drawflags
    /// and abslight are bytes, written to the signon after the colormap.
    pub(super) fn hexen2_baseline(&mut self, n: usize) -> Result<Baseline, RunError> {
        // `entnum > 0 && entnum <= svs.maxclients`
        let client = self
            .context
            .machine_view()
            .edicts()
            .is_client(EdictNumber::new(n));
        let (colormap, modelindex) = if client {
            (i32::try_from(n).unwrap_or(0) & BYTE, 0)
        } else {
            let model = self.string_text(self.entity_raw(n, "model"));
            (0, self.model_index(&model)?)
        };
        let byte = |v: f32| float_to_int(v) & BYTE;
        let look = Hexen2Look {
            scale: double_to_int(f64::from(self.float(n, "scale")) * SCALE_STEPS) & BYTE,
            drawflags: byte(self.float(n, "drawflags")),
            abslight: double_to_int(f64::from(self.float(n, "abslight")) * ABSLIGHT_STEPS) & BYTE,
        };
        let baseline = Baseline {
            origin: self.vector(n, "origin"),
            angles: self.vector(n, "angles"),
            modelindex,
            frame: byte(self.float(n, "frame")),
            colormap,
            skin: byte(self.float(n, "skin")),
            effects: 0,
            alpha: EntAlpha::DEFAULT,
            scale: EntScale::DEFAULT,
            hexen2: look,
        };
        let signon = &mut self.sim.messages.signon;
        signon.write_byte(SVC_SPAWNBASELINE);
        signon.write_short(i32::try_from(n).unwrap_or(0));
        signon.write_short(baseline.modelindex);
        for value in [
            baseline.frame,
            baseline.colormap,
            baseline.skin,
            look.scale,
            look.drawflags,
            look.abslight,
        ] {
            signon.write_byte(value);
        }
        for (o, a) in baseline.origin.into_iter().zip(baseline.angles) {
            signon.write_coord(o);
            signon.write_angle(a);
        }
        Ok(baseline)
    }
}
