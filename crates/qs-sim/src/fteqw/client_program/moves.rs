// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, cs_set_input_state, cs_get_input_state, PF_cs_getinputstate, PF_cl_RotateMoves, PF_cl_setpause, PF_cs_setsensitivityscaler

//! What the player asks for, which a client's program reads and changes in the `input_` globals
//! (CSM-8).

use qc_builtins::fte::Function;
use qc_builtins::fte::vectors::view_angles;
use qc_types::{DefType, Slot};
use qc_vm::RunError;
use qc_vm::convert::{
    double_to_float, double_to_int, double_to_ulong, float_to_int, float_to_uint, int_to_float,
};
use qs_units::Vec3;

use super::frame::{ClientFrame, DEVICES, Device, MAX_SEATS, Move, Pause, SentMoves};
use crate::angle_vectors;
use crate::fteqw::map::MapCall;
use crate::fteqw::placing::Answer;
use crate::player::UserCmd;
use crate::pmove::MoveCmd;
use crate::server::ServerCall;

/// `SHORT2ANGLE`'s and `ANGLE2SHORT`'s: the steps of a whole turn, and its degrees.
const STEPS: f64 = 65536.0;
const DEGREES: f64 = 360.0;
/// The milliseconds of a second.
const MS: f32 = 1000.0;
/// `ev_uint64`: the only type that a global of 64 bits may have.
const UINT64: DefType = DefType::Unknown(11);
/// The names of `usercmd_t.vr`'s, in its order.
const DEVICE_NAMES: [&str; DEVICES] = ["left", "right", "head"];
/// The globals of 64 bits.
const WIDE_GLOBALS: [&str; 7] = [
    "input_weapon",
    "input_head_status",
    "input_head_weapon",
    "input_left_status",
    "input_left_weapon",
    "input_right_status",
    "input_right_weapon",
];

/// `SHORT2ANGLE`.
fn degrees(steps: i16) -> f32 {
    double_to_float(f64::from(steps) * (DEGREES / STEPS))
}

/// `ANGLE2SHORT`, whose low 16 bits a `short` keeps.
fn steps(degrees: f32) -> i16 {
    let [low, high, ..] = double_to_int(f64::from(degrees) * (STEPS / DEGREES)).to_le_bytes();
    i16::from_le_bytes([low, high])
}

/// A number of 64 bits as the nearest float.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec CSM-8.1: the global is a float, which has the number's first 24 bits"
)]
const fn wide_to_float(value: u64) -> f32 {
    value as f32
}

fn wide_slots(value: u64) -> [Slot; 2] {
    let [a, b, c, d, e, f, g, h] = value.to_le_bytes();
    [[a, b, c, d], [e, f, g, h]].map(|half| Slot::from_bits(u32::from_le_bytes(half)))
}

impl ServerCall<'_, '_, '_> {
    /// Says which globals of 64 bits the program has with another type. FTE does not use them.
    pub(super) fn check_wide_globals(&mut self) -> Result<(), RunError> {
        for name in WIDE_GLOBALS {
            let Some(def) = self.vm.progs().ed_find_global(name.as_bytes()) else {
                continue;
            };
            if def.def_type() != UINT64 {
                let number = def.type_bits & TYPE_BITS;
                self.con_printf(
                    format!("csqc global {name} wrongly defined as type {number}\n").as_bytes(),
                )?;
            }
        }
        Ok(())
    }

    /// Whether the program has the global `name` of 64 bits.
    fn has_wide(&self, name: &str) -> bool {
        let def = self.vm.progs().ed_find_global(name.as_bytes());
        def.is_some_and(|def| def.def_type() == UINT64)
    }

    fn show_wide(&mut self, name: &str, value: u64) {
        if self.has_wide(name) {
            self.show_slots(name, wide_slots(value));
        }
    }

    fn asked_wide(&self, name: &str) -> Option<u64> {
        if !self.has_wide(name) {
            return None;
        }
        let [low, high] = self.named_global_wide(name)?.map(Slot::bits);
        Some((u64::from(high) << u32::BITS) | u64::from(low))
    }

    fn show_vector(&mut self, name: &str, value: [f32; 3]) {
        self.show_slots(name, value.map(Slot::from_f32));
    }

    /// `cs_set_input_state`: the globals of a move (CSM-8.1).
    pub(super) fn show_move(&mut self, asked: &Move) {
        let speed = self.side().frame.game_speed;
        self.show_number("input_sequence", asked.sequence);
        let lasts = asked.milliseconds / MS * speed;
        self.show_time("input_timelength", f64::from(lasts));
        self.show_vector("input_angles", asked.angles.map(degrees));
        let moves = [asked.forward, asked.side, asked.up];
        self.show_vector("input_movevalues", moves.map(int_to_float));
        self.show_time("input_buttons", f64::from(wide_to_float(asked.buttons)));
        self.show_time("input_impulse", f64::from(wide_to_float(asked.impulse)));
        self.show_time("input_lightlevel", f64::from(asked.light_level));
        self.show_wide("input_weapon", asked.weapon);
        self.show_time("input_servertime", asked.server_time);
        self.show_time("input_clienttime", asked.client_time);
        let [across, down] = asked.cursor;
        self.show_vector("input_cursor_screen", [across, down, 0.0]);
        self.show_vector("input_cursor_trace_start", asked.cursor_start.get());
        self.show_vector("input_cursor_trace_endpos", asked.cursor_end.get());
        self.show_time("input_cursor_entitynumber", f64::from(asked.cursor_entity));
        for (name, device) in DEVICE_NAMES.into_iter().zip(&asked.devices) {
            let named = |part: &str| format!("input_{name}_{part}");
            self.show_wide(&named("status"), device.status.into());
            self.show_vector(&named("origin"), device.origin.get());
            self.show_vector(&named("velocity"), device.velocity.get());
            self.show_vector(&named("angles"), device.angles.map(degrees));
            self.show_vector(&named("avelocity"), device.turning.map(degrees));
            self.show_wide(&named("weapon"), device.weapon);
        }
    }

    /// `cs_get_input_state`: the move that the globals ask for. What the program has no global for
    /// stays as it was in `asked` (CSM-8.2).
    pub(super) fn asked_move(&self, mut asked: Move) -> Move {
        let number = |name: &str| self.named_global(name).map(Slot::as_f32);
        let vector = |name: &str| self.named_global_vector(name).map(Vec3::get);
        if let Some(lasts) = number("input_timelength") {
            asked.milliseconds = lasts * MS;
        }
        if let Some(angles) = vector("input_angles") {
            asked.angles = angles.map(steps);
        }
        if let Some(moves) = vector("input_movevalues") {
            [asked.forward, asked.side, asked.up] = moves.map(float_to_int);
        }
        if let Some(buttons) = number("input_buttons") {
            asked.buttons = double_to_ulong(buttons.into());
        }
        if let Some(impulse) = number("input_impulse") {
            asked.impulse = double_to_ulong(impulse.into());
        }
        if let Some(level) = number("input_lightlevel") {
            asked.light_level = float_to_uint(level);
        }
        if let Some(weapon) = self.asked_wide("input_weapon") {
            asked.weapon = weapon;
        }
        if let Some(time) = number("input_servertime") {
            asked.server_time = time.into();
        }
        if let Some(time) = number("input_clienttime") {
            asked.client_time = time.into();
        }
        if let Some([across, down, _]) = vector("input_cursor_screen") {
            asked.cursor = [across, down];
        }
        if let Some(start) = vector("input_cursor_trace_start") {
            asked.cursor_start = start.into();
        }
        if let Some(end) = vector("input_cursor_trace_endpos") {
            asked.cursor_end = end.into();
        }
        if let Some(entity) = number("input_cursor_entitynumber") {
            asked.cursor_entity = float_to_uint(entity);
        }
        for (name, device) in DEVICE_NAMES.into_iter().zip(&mut asked.devices) {
            self.asked_device(name, device);
        }
        asked
    }

    fn asked_device(&self, name: &str, device: &mut Device) {
        let named = |part: &str| format!("input_{name}_{part}");
        let vector = |part: &str| self.named_global_vector(&named(part));
        if let Some(status) = self.asked_wide(&named("status")) {
            let [a, b, c, d, ..] = status.to_le_bytes();
            device.status = u32::from_le_bytes([a, b, c, d]);
        }
        if let Some(origin) = vector("origin") {
            device.origin = origin;
        }
        if let Some(velocity) = vector("velocity") {
            device.velocity = velocity;
        }
        if let Some(angles) = vector("angles") {
            device.angles = angles.get().map(steps);
        }
        if let Some(turning) = vector("avelocity") {
            device.turning = turning.get().map(steps);
        }
        if let Some(weapon) = self.asked_wide(&named("weapon")) {
            device.weapon = weapon;
        }
    }
}

impl Move {
    /// A move of QuakeWorld's protocol, which was sent as number `sequence`.
    #[must_use]
    pub fn of_sent(sequence: i32, sent: &MoveCmd) -> Self {
        let [forward, side, up] = sent.moves.map(i32::from);
        Self {
            sequence,
            milliseconds: sent.msec.into(),
            angles: sent.angles.map(steps),
            forward,
            side,
            up,
            buttons: sent.buttons.into(),
            impulse: sent.impulse.into(),
            ..Self::default()
        }
    }

    /// What the player's keys and mouse ask for in a frame of `milliseconds`.
    #[must_use]
    pub fn of_input(sequence: i32, milliseconds: f32, input: &UserCmd) -> Self {
        let [forward, side, up] = [input.forward, input.side, input.up].map(float_to_int);
        Self {
            sequence,
            milliseconds,
            angles: input.angles.map(steps),
            forward,
            side,
            up,
            buttons: input.buttons.into(),
            impulse: input.impulse.into(),
            light_level: input.light_level.into(),
            ..Self::default()
        }
    }

    /// Has `sent` ask for what this move does. QuakeWorld's protocol has room for the first 8
    /// buttons, for an impulse up to 255 and for a short of each way to move.
    pub fn change_sent(&self, sent: &mut MoveCmd) {
        let [buttons, ..] = self.buttons.to_le_bytes();
        let [impulse, ..] = self.impulse.to_le_bytes();
        sent.angles = self.angles.map(degrees);
        sent.moves = [self.forward, self.side, self.up].map(|part| {
            let [low, high, ..] = part.to_le_bytes();
            i16::from_le_bytes([low, high])
        });
        sent.buttons = buttons;
        sent.impulse = impulse;
        sent.msec = u8::try_from(float_to_int(self.milliseconds)).unwrap_or(u8::MAX);
    }

    /// Has `input` ask for what this move does. The game's own protocol has room for the first 8
    /// buttons, and for an impulse up to 255.
    pub fn change_input(&self, input: &mut UserCmd) {
        let [buttons, ..] = self.buttons.to_le_bytes();
        let [impulse, ..] = self.impulse.to_le_bytes();
        input.angles = self.angles.map(degrees);
        [input.forward, input.side, input.up] =
            [self.forward, self.side, self.up].map(int_to_float);
        input.buttons = buttons;
        input.impulse = impulse;
        input.light_level = u8::try_from(self.light_level).unwrap_or(u8::MAX);
    }
}

/// `etype_t`'s bits of a definition's type.
const TYPE_BITS: u32 = 0xfff;

impl ClientFrame {
    /// Move `sequence` of player `seat`, whose view is at `looks`: `None` for one that the client
    /// does not have (CSM-8.3).
    fn move_of(&self, sequence: i32, seat: usize, looks: [f32; 3]) -> Option<Move> {
        match self.pause {
            Pause::Paused if sequence >= self.answered => return None,
            Pause::Paused | Pause::Running => {}
        }
        let of_seat = |sent: &SentMoves| sent.moves.get(seat).copied().unwrap_or_default();
        if sequence != self.sequence {
            return self.sent_as(sequence).map(of_seat);
        }
        // The move that is being made is not whole yet.
        let before = self.sent_as(sequence.wrapping_sub(1));
        let pending = self.pending.get(seat).copied().unwrap_or_default();
        let mut asked = if pending.milliseconds == 0.0 {
            before.map_or_default(of_seat)
        } else {
            Move {
                angles: looks.map(steps),
                ..pending
            }
        };
        let sent_at = before.map_or(0.0, |sent| sent.sent_at);
        asked.milliseconds = double_to_float((self.now - sent_at) * f64::from(MS));
        asked.sequence = sequence;
        Some(asked)
    }

    /// Turns the moves of `seat` that the server has not answered yet, as something turned the
    /// player (CSM-8.4).
    fn turn_moves(&mut self, seat: usize, turned: [f32; 3]) {
        let (forward, right, up) = angle_vectors(turned);
        let left = -right;
        let axes = [forward, left, up];
        let answered = self.answered;
        let later = self.sent.iter_mut().filter(|sent| sent.sequence > answered);
        for asked in later.filter_map(|sent| sent.moves.get_mut(seat)) {
            let (forward, _, up) = angle_vectors(asked.angles.map(degrees));
            let turn = |v: Vec3| axes.map(|axis| v.dot(axis));
            asked.angles = view_angles(turn(forward), Some(turn(up))).map(steps);
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` about the player's moves; `None` when it is another's.
    pub(in crate::fteqw) fn moves(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsGetinputstate => self.getinputstate(),
            Function::ClRotateMoves => self.rotate_moves(),
            Function::ClSetpause => self.ask_pause(),
            Function::CsSetsensitivityscaler => self.set_sensitivity(),
            _ => return None,
        })
    }

    /// The player that parameter `n` names, or the one at whose view the program is.
    pub(super) fn seat_of(&mut self, n: u16) -> Result<Option<usize>, RunError> {
        let named = self.optional(n)?.map(float_to_int);
        let mut world = self.world();
        Ok(match named {
            Some(seat) => usize::try_from(seat).ok().filter(|seat| *seat < MAX_SEATS),
            None => world.side().seat,
        })
    }

    fn getinputstate(&mut self) -> Result<(), RunError> {
        let sequence = self.int_of(0)?;
        let Some(seat) = self.seat_of(1)? else {
            return self.answer(Answer::No);
        };
        let mut world = self.world();
        let side = world.side();
        let looks = side.player().map_or_default(|player| player.view_angles);
        let Some(mut asked) = side.frame.move_of(sequence, seat, looks) else {
            return self.answer(Answer::No);
        };
        if sequence == side.frame.sequence {
            asked.devices = side.player().map_or_default(|player| player.devices);
        }
        world.show_move(&asked);
        self.answer(Answer::Yes)
    }

    fn rotate_moves(&mut self) -> Result<(), RunError> {
        let turned = self.point(0)?.get();
        match self.seat_of(1)? {
            Some(seat) => {
                self.world().side().frame.turn_moves(seat, turned);
                Ok(())
            }
            None => self.answer(Answer::No),
        }
    }

    fn ask_pause(&mut self) -> Result<(), RunError> {
        let pause = if self.number_of(0)? == 0.0 {
            Pause::Running
        } else {
            Pause::Paused
        };
        self.world().side().asked.pause = pause;
        Ok(())
    }

    fn set_sensitivity(&mut self) -> Result<(), RunError> {
        let scale = self.number_of(0)?;
        self.world().side().asked.sensitivity = scale;
        Ok(())
    }
}
