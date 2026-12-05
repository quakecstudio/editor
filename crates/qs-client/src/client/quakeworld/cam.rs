// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_cam.c, Cam_DrawViewModel, Cam_DrawPlayer, Cam_Unlock, Cam_Lock, Cam_DoTrace, Cam_TryFlyby, Cam_IsVisible, InitFlyby, Cam_CheckHighTarget, Cam_Track, Cam_FinishMove, Cam_Reset

//! QuakeWorld's spectator camera (`docs/spec/quakeworld.md`, QW-19): a spectator's attack
//! button turns the camera on, which follows a player from a place it can see the player from,
//! or from the player's own eyes under `cl_chasecam`; its jump button moves to the next player,
//! and `cl_hightrack` follows the one with the most frags.

use qc_builtins::math::{makevectors, vectoangles, vector_normalize, vlen};
use qc_vm::convert::float_to_int;
use qs_sim::protocol::quakeworld::{CLC_TMOVE, MAX_CLIENTS};
use qs_sim::quakeworld_client::{CollisionError, MoveCmd, PlayerMove, Trace};

use super::predict::WORLD_MODEL;
use super::{Event, PlayerState, QuakeWorld, Role, Stage};
use crate::client::Score;
use crate::hud::Autocam;
use crate::view::AXES;

/// `BUTTON_ATTACK`.
const BUTTON_ATTACK: u8 = 1;
/// `BUTTON_JUMP`.
const BUTTON_JUMP: u8 = 2;
/// `VectorMA(player->origin, 800, vec, v);`: how far from the player a flyby looks.
const FLYBY_REACH: f32 = 800.0;
/// `if (len < 32 || len > 800) return 9999;`: the nearest and furthest a flyby may be.
const FLYBY_RANGE: (f32, f32) = (32.0, 800.0);
/// "Returns distance or 9999 if invalid for some reason".
const NO_FLYBY: f32 = 9999.0;
/// `max = 1000;`: no flyby found.
const FLYBY_MAX: f32 = 1000.0;
/// `if (d < 16) return false;` and `if (len > 16) { // close enough?`.
const CLOSE_ENOUGH: f32 = 16.0;
/// `for (i = 0, max = -9999; ...`.
const NO_FRAGS: i32 = -9999;
/// `if (!locked || realtime - cam_lastviewtime > 0.1)`: how long a player lost from view is
/// waited for before a new place is found.
const LOOK_AGAIN: f64 = 0.1;
/// `MSG_WriteCoord`'s `(int)(f*8)`.
const COORD_SCALE: f32 = 8.0;

/// `autocam`: whether the camera follows a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CamMode {
    /// `CAM_NONE`.
    #[default]
    None,
    /// `CAM_TRACK`.
    Track,
}

/// `locked`: whether the camera has found its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Lock {
    /// Not yet, or lost.
    #[default]
    Free,
    /// At `desired_position`.
    Locked,
}

/// Whether a flyby must be seen from where the spectator is, `InitFlyby`'s `checkvis`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sight {
    /// `true`.
    Checked,
    /// `false`.
    Unchecked,
}

/// Whether `Cam_Track` took the command's moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Moves {
    /// The input's.
    Kept,
    /// `cmd->forwardmove = cmd->sidemove = cmd->upmove = 0;`.
    Stopped,
}

/// `cl_cam.c`'s statics: kept from level to level, as they are not `cl`'s (QW-19.1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Cam {
    /// `desired_position`, "where the camera wants to be".
    desired_position: [f32; AXES],
    locked: Lock,
    /// `oldbuttons`, the buttons held last command.
    oldbuttons: u8,
    /// `cam_lastviewtime`.
    lastviewtime: f64,
    /// `spec_track`, "player# of who we are tracking".
    spec_track: usize,
    autocam: CamMode,
}

impl Cam {
    /// `Cam_Reset` (QW-19.7): from `CL_Disconnect`, following no one from slot 0.
    pub(super) fn reset(&mut self) {
        self.autocam = CamMode::None;
        self.spec_track = 0;
    }

    /// What `Sbar_Draw` reads (QW-16.1, QW-16.4): the player followed under `CAM_TRACK`.
    pub(super) const fn bar(&self) -> Autocam {
        match self.autocam {
            CamMode::Track => Autocam::Track(self.spec_track),
            CamMode::None => Autocam::Free,
        }
    }

    /// Whether the camera looks from the followed player's eyes: `autocam && locked &&
    /// cl_chasecam.value`.
    fn chasing(&self, chasecam: f32) -> bool {
        self.autocam == CamMode::Track && self.locked == Lock::Locked && chasecam != 0.0
    }

    /// `InitFlyby` (QW-19.4): of the twelve directions around `player`'s view, without its
    /// pitch, the one whose flyby is nearest under 1000, its place where the camera goes and
    /// `locked`; whether one was found.
    fn init_flyby(
        &mut self,
        tracer: &Tracer<'_>,
        (me, player): (&PlayerState, &PlayerState),
        sight: Sight,
    ) -> Result<bool, CollisionError> {
        let [_, yaw, roll] = player.viewangles;
        let (forward, right, up) = makevectors([0.0, yaw, roll]);
        let zero = [0.0; AXES];
        let directions = [
            sum(sum(forward, up), right),
            difference(sum(forward, up), right),
            sum(forward, right),
            difference(forward, right),
            sum(forward, up),
            difference(forward, up),
            difference(sum(up, right), forward),
            difference(difference(up, right), forward),
            // "invert"
            difference(zero, forward),
            forward,
            // "invert"
            difference(zero, right),
            right,
        ];
        let mut max = FLYBY_MAX;
        let mut best = None;
        for direction in directions {
            let (f, place) = tracer.try_flyby((me, player), direction, sight)?;
            if f < max {
                max = f;
                best = Some(place);
            }
        }
        // "ack, can't find him"
        let Some(place) = best else {
            return Ok(false);
        };
        self.locked = Lock::Locked;
        self.desired_position = place;
        Ok(true)
    }
}

/// The traces the camera makes: `Cam_DoTrace`, "`VectorCopy (vec1, pmove.origin); return
/// PM_PlayerMove(pmove.origin, vec2);`", through the physents `CL_SetSolidEntities` left
/// (QW-19.4).
struct Tracer<'a>(PlayerMove<'a>);

impl Tracer<'_> {
    /// `Cam_DoTrace (start, end)`.
    fn trace(&self, start: [f32; AXES], end: [f32; AXES]) -> Result<Trace, CollisionError> {
        self.0.player_trace(start, end)
    }

    /// `Cam_TryFlyby` (QW-19.4): a player move 800 units from `player` along `direction`, its
    /// end the flyby's place; how far it is, from the spectator when `sight` is checked, or 9999
    /// when it ends in liquid, nearer than 32 or further than 800 from `player`, or, checked,
    /// the spectator cannot move to it.
    fn try_flyby(
        &self,
        (me, player): (&PlayerState, &PlayerState),
        direction: [f32; AXES],
        sight: Sight,
    ) -> Result<(f32, [f32; AXES]), CollisionError> {
        let (vec, _) = vector_normalize(direction);
        let end = core::array::from_fn(|i| {
            player.origin.get(i).copied().unwrap_or(0.0)
                + FLYBY_REACH * vec.get(i).copied().unwrap_or(0.0)
        });
        // "fake a player move"
        let trace = self.trace(player.origin, end)?;
        if trace.inwater {
            return Ok((NO_FLYBY, vec));
        }
        let place = trace.endpos;
        let mut len = vlen(difference(place, player.origin));
        if len < FLYBY_RANGE.0 || len > FLYBY_RANGE.1 {
            return Ok((NO_FLYBY, place));
        }
        if sight == Sight::Checked {
            len = vlen(difference(place, me.origin));
            let trace = self.trace(me.origin, place)?;
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-19.4: `trace.fraction != 1`, an exact comparison"
            )]
            if trace.fraction != 1.0 || trace.inwater {
                return Ok((NO_FLYBY, place));
            }
        }
        Ok((len, place))
    }

    /// `Cam_IsVisible` (QW-19.4): whether a player move from `player` reaches `place` whole,
    /// not through liquid, and `place` is 16 units or more from it.
    fn is_visible(&self, player: &PlayerState, place: [f32; AXES]) -> Result<bool, CollisionError> {
        let trace = self.trace(player.origin, place)?;
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-19.4: `trace.fraction != 1`, an exact comparison"
        )]
        if trace.fraction != 1.0 || trace.inwater {
            return Ok(false);
        }
        // "check distance, don't let the player get too far away or too close"
        Ok(vlen(difference(player.origin, place)) >= CLOSE_ENOUGH)
    }
}

/// `VectorAdd (a, b, ...)`.
fn sum(a: [f32; AXES], b: [f32; AXES]) -> [f32; AXES] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `VectorSubtract (a, b, ...)`.
fn difference(a: [f32; AXES], b: [f32; AXES]) -> [f32; AXES] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl QuakeWorld {
    /// Whether slot `i` may be followed: `s->name[0] && !s->spectator`.
    fn is_target(&self, scores: &[Score], i: usize) -> bool {
        let named = scores
            .get(i)
            .and_then(|s| s.name.first())
            .is_some_and(|&c| c != 0);
        named
            && self
                .players
                .get(i)
                .is_some_and(|p| p.role() == Role::Player)
    }

    /// `Cam_Unlock` (QW-19.3): under `autocam`, `ptrack` alone on the reliable message, and the
    /// camera off.
    fn cam_unlock(&mut self) {
        if self.cam.autocam != CamMode::None {
            self.forward(b"ptrack");
            self.cam.autocam = CamMode::None;
            self.cam.locked = Lock::Free;
        }
    }

    /// `Cam_Lock (playernum)` (QW-19.3): `ptrack <playernum>` on the reliable message, the
    /// player followed, its place to be found.
    fn cam_lock(&mut self, playernum: usize) {
        self.forward(format!("ptrack {playernum}").as_bytes());
        self.cam.spec_track = playernum;
        self.cam.locked = Lock::Free;
    }

    /// `Cam_CheckHighTarget` (QW-19.5): the first player with the most frags, above -9999,
    /// followed when the camera has no place or it has more than the one followed; with none,
    /// the camera off.
    fn check_high_target(&mut self, scores: &[Score]) {
        let frags = |i: usize| scores.get(i).map_or(0, |s| s.frags);
        let mut max = NO_FRAGS;
        let mut best = None;
        for i in 0..MAX_CLIENTS {
            if self.is_target(scores, i) && frags(i) > max {
                max = frags(i);
                best = Some(i);
            }
        }
        match best {
            Some(j) => {
                if self.cam.locked == Lock::Free || frags(j) > frags(self.cam.spec_track) {
                    self.cam_lock(j);
                }
            }
            None => self.cam_unlock(),
        }
    }

    /// `clc_tmove` and `place`'s coordinates on the reliable message, `MSG_WriteCoord`'s short
    /// `(int)(f*8)`.
    fn write_tmove(&mut self, place: [f32; AXES]) {
        let mut msg = vec![CLC_TMOVE];
        for coord in place {
            let [low, high, ..] = float_to_int(coord * COORD_SCALE).to_le_bytes();
            msg.extend([low, high]);
        }
        self.netchan.write_reliable(&msg);
    }

    /// `Cam_Track` (QW-19.2): for a spectator, `cl_hightrack`'s player looked for while the
    /// camera has no place; then, for an active client under `autocam`, the camera's place
    /// found again when it has none, or `player` has been out of its sight for over a tenth of
    /// a second; with one, the spectator moved there at once and the server told by
    /// `clc_tmove`, and `viewangles` made to look at the player, or under `cl_chasecam` the
    /// player's own; the command's moves then stopped.
    ///
    /// # Errors
    ///
    /// A clipnode outside a hull, `Sys_Error`.
    pub(super) fn cam_track(
        &mut self,
        scores: &[Score],
        viewangles: &mut [f32; AXES],
    ) -> Result<Moves, CollisionError> {
        if self.role != Role::Spectator {
            return Ok(Moves::Kept);
        }
        if self.settings.hightrack != 0.0 && self.cam.locked == Lock::Free {
            self.check_high_target(scores);
        }
        if self.cam.autocam == CamMode::None || self.stage != Stage::Active {
            return Ok(Moves::Kept);
        }
        let spec_track = self.cam.spec_track;
        if self.cam.locked == Lock::Locked && !self.is_target(scores, spec_track) {
            self.cam.locked = Lock::Free;
            if self.settings.hightrack == 0.0 {
                self.cam_unlock();
            } else {
                self.check_high_target(scores);
            }
            return Ok(Moves::Kept);
        }
        let incoming = self.netchan.incoming();
        let state = |i: usize| {
            self.frame(incoming)
                .and_then(|f| f.playerstate.get(i))
                .copied()
                .unwrap_or_default()
        };
        let (player, me) = (state(spec_track), state(self.playernum.index()));
        let Some(collision) = self.collision.as_ref() else {
            return Ok(Moves::Kept);
        };
        let Some(world) = collision.model(WORLD_MODEL).copied() else {
            return Ok(Moves::Kept);
        };
        let mut pmove = PlayerMove::new(collision, world, &self.pmove);
        pmove.physents.clone_from(&self.physents);
        let tracer = Tracer(pmove);
        let mut cam = self.cam;
        let realtime = self.realtime;
        if cam.locked == Lock::Free || !tracer.is_visible(&player, cam.desired_position)? {
            if cam.locked == Lock::Free || realtime - cam.lastviewtime > LOOK_AGAIN {
                if !cam.init_flyby(&tracer, (&me, &player), Sight::Checked)? {
                    cam.init_flyby(&tracer, (&me, &player), Sight::Unchecked)?;
                }
                cam.lastviewtime = realtime;
            }
        } else {
            cam.lastviewtime = realtime;
        }
        self.cam = cam;
        // "couldn't track for some reason"
        if cam.locked == Lock::Free {
            return Ok(Moves::Kept);
        }
        let playernum = self.playernum;
        let mut moved = me;
        if self.settings.chasecam == 0.0 {
            // "Ok, move to our desired position and set our angles to view the player"
            if vlen(difference(cam.desired_position, me.origin)) > CLOSE_ENOUGH {
                self.write_tmove(cam.desired_position);
            }
            // "move there locally immediately"
            moved.origin = cam.desired_position;
            let [pitch, yaw, roll] = vectoangles(difference(player.origin, cam.desired_position));
            *viewangles = [-pitch, yaw, roll];
        } else {
            *viewangles = player.viewangles;
            self.cam.desired_position = player.origin;
            // `memcmp`: the bits of each coordinate.
            if player.origin.map(f32::to_bits) != me.origin.map(f32::to_bits) {
                self.write_tmove(player.origin);
                // "move there locally immediately"
                moved.origin = player.origin;
            }
            moved.weaponframe = player.weaponframe;
        }
        if let Some(kept) = self
            .frame_mut(incoming)
            .and_then(|f| f.playerstate.get_mut(playernum.index()))
        {
            *kept = moved;
        }
        Ok(Moves::Stopped)
    }

    /// `Cam_FinishMove` (QW-19.6): for an active spectator, a new press of attack turns the
    /// camera on, or off with `cmd`'s angles `viewangles`; under `cl_hightrack` the high
    /// fragger is followed, else, with the camera on and placed, a new press of jump moves to
    /// the next player, and with it not placed the player from `spec_track` on is looked for;
    /// "No target found ..." when there is none.
    pub(super) fn cam_finish_move(
        &mut self,
        cmd: &mut MoveCmd,
        viewangles: [f32; AXES],
        scores: &[Score],
    ) -> Option<Event> {
        if self.stage != Stage::Active || self.role != Role::Spectator {
            return None;
        }
        if cmd.buttons & BUTTON_ATTACK == 0 {
            self.cam.oldbuttons &= !BUTTON_ATTACK;
            if self.cam.autocam == CamMode::None {
                return None;
            }
        } else {
            if self.cam.oldbuttons & BUTTON_ATTACK != 0 {
                return None;
            }
            self.cam.oldbuttons |= BUTTON_ATTACK;
            // `autocam++; if (autocam > CAM_TRACK)`.
            match self.cam.autocam {
                CamMode::None => self.cam.autocam = CamMode::Track,
                CamMode::Track => {
                    self.cam_unlock();
                    cmd.angles = viewangles;
                    return None;
                }
            }
        }
        if self.settings.hightrack != 0.0 {
            self.check_high_target(scores);
            return None;
        }
        if self.cam.locked == Lock::Locked {
            let jump = cmd.buttons & BUTTON_JUMP != 0;
            if jump && self.cam.oldbuttons & BUTTON_JUMP != 0 {
                // "don't pogo stick"
                return None;
            }
            if !jump {
                self.cam.oldbuttons &= !BUTTON_JUMP;
                return None;
            }
            // "don't jump again until released"
            self.cam.oldbuttons |= BUTTON_JUMP;
        }
        let next = |i: usize| i.saturating_add(1).checked_rem(MAX_CLIENTS).unwrap_or(0);
        let spec_track = self.cam.spec_track;
        let end = if self.cam.locked == Lock::Locked {
            next(spec_track)
        } else {
            spec_track
        };
        let mut i = end;
        loop {
            if self.is_target(scores, i) {
                self.cam_lock(i);
                return None;
            }
            i = next(i);
            if i == end {
                break;
            }
        }
        // "stay on same guy?"
        if self.is_target(scores, spec_track) {
            self.cam_lock(spec_track);
            return None;
        }
        self.cam.autocam = CamMode::None;
        self.cam.locked = Lock::Free;
        Some(Event::Print(b"No target found ...\n".to_vec()))
    }

    /// `Cam_DrawViewModel` (QW-19.8): a player's weapon is drawn; a spectator's only from the
    /// followed player's eyes.
    pub(in crate::client) fn cam_draw_view_model(&self) -> bool {
        self.role == Role::Player || self.cam.chasing(self.settings.chasecam)
    }

    /// `Cam_DrawPlayer (playernum)` (QW-19.8): every player is drawn but the one a spectator
    /// looks from the eyes of.
    pub(super) fn cam_draw_player(&self, playernum: usize) -> bool {
        !(self.role == Role::Spectator
            && self.cam.chasing(self.settings.chasecam)
            && self.cam.spec_track == playernum)
    }
}

#[cfg(test)]
pub(in crate::client) mod tests;
