// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_CreateBaseline, SV_SendServerinfo, SV_GetLevelname

//! The messages a Hexen II server writes where they are not Quake's (H2-13).

use qc_edict::EdictNumber;
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int};

use super::{Baseline, SVC_SPAWNBASELINE};
use crate::builtins::SimCall;
use crate::protocol::{EntAlpha, EntScale};
use crate::spawn::Music;
use qs_vfs::MissionPack;

/// `ENGINE_VERSION`, 1.29, as `%4.2f` prints it (H2-13.5).
pub(super) const H2_ENGINE_VERSION: &str = "1.29";
/// `svc_midi_name`: `[string] name` (H2-13.5).
pub(super) const H2_SVC_MIDI_NAME: i32 = 36;
/// `svc_updateclass`: `[byte] [byte]` (H2-13.6).
pub(crate) const H2_SVC_UPDATECLASS: i32 = 37;
/// `sv_kingofhill`, which only `SV_Init` sets, to 0 (H2-13.5).
pub(super) const H2_KING_OF_HILL: i32 = 0;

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

/// What a Hexen II server keeps beside Quake's (H2-13).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hexen2Server {
    /// `sv.midi_name` and `sv.cd_track` (H2-13.4).
    pub(crate) music: Music,
    /// Whether the host's search path holds the mission pack, `gameflags & GAME_PORTALS`
    /// (H2-13.6).
    pub(crate) mission_pack: MissionPack,
}

impl SimCall<'_, '_, '_> {
    /// `SV_GetLevelname` (H2-13.5): `(int)` of the world's float `message`, when it is from 1
    /// to `host_string_count`, names that line of `strings.txt`, counted from 1; otherwise
    /// the world's `netname`.
    pub(super) fn hexen2_level_name(&self) -> Vec<u8> {
        let index = float_to_int(self.float(0, "message"));
        let strings = &self.sim.mock.engine().host_strings;
        let line = usize::try_from(index)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| strings.lines().nth(n));
        match line {
            Some(line) => line.to_vec(),
            None => self.string_text(self.entity_raw(0, "netname")),
        }
    }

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
