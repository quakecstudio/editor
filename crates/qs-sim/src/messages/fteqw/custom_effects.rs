// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_RegisterTEnt, PF_CustomTEnt
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SendClientPrespawnInfo
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_WriteDir

//! The effects that a program makes itself (FTEBI-28).

use qc_builtins::fte::{FteError, Function};
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_mdl::mdl::MDL_VERTEX_NORMALS;
use qs_units::Vec3;

use super::Delivery;
use super::sending::{Audience, Reach};
use super::waiting::Subject;
use crate::builtins::{PARM0, PARM1, PARM2};
use crate::messages::Message;
use crate::protocol::fteqw::{EFFECT_GONE, EFFECT_LOOKS, EffectStyle, SVC_CUSTOM_EFFECT};
use crate::server::ServerCall;

/// The most effects of a level.
const MOST_EFFECTS: usize = 255;
/// The most letters of an effect's name.
const NAME_LENGTH: usize = 63;

const COLOR_SCALE: f32 = 255.0;
const RADIUS_SCALE: f32 = 0.25;
const TIME_SCALE: f32 = 16.0;
const FADE_SCALE: f32 = 64.0;

/// An effect that a program has made, `svcustomtents_t`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CustomEffect {
    name: Vec<u8>,
    style: EffectStyle,
    /// The bytes of its stain, glow and fade.
    looks: Vec<i32>,
}

/// The parameters of a call, read in their order.
struct Parameters<'a, 's, 'm, 'p> {
    call: &'a ServerCall<'s, 'm, 'p>,
    next: u16,
}

impl Parameters<'_, '_, '_, '_> {
    const fn take(&mut self) -> u16 {
        let n = self.next;
        self.next = n.saturating_add(1);
        n
    }

    fn place(&mut self) -> Vec3 {
        let n = self.take();
        self.call.parm_place(n)
    }

    fn number(&mut self) -> f32 {
        let n = self.take();
        self.call.vm.parm_float(n)
    }
}

impl Message {
    /// `MSG_WriteDir`: the number of the normal that is nearest to `direction`.
    fn write_dir(&mut self, direction: Vec3) {
        let mut best = (0, 0.0);
        for (number, normal) in (0_u8..).zip(MDL_VERTEX_NORMALS) {
            let near = direction.dot(Vec3::from(normal));
            if near > best.1 {
                best = (number, near);
            }
        }
        self.write_bytes(&[best.0]);
    }
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about the program's own effects.
    pub(super) fn custom_effect_builtin(
        &mut self,
        function: Function,
    ) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::RegisterTEnt => self.registertempent(),
            Function::CustomTEnt => self.customtempent(),
            _ => return None,
        })
    }

    /// `PF_RegisterTEnt` (FTEBI-28.1): the effect's number.
    fn registertempent(&mut self) -> Result<(), RunError> {
        let style = EffectStyle::from_bits(self.parm_int(PARM0));
        let mut name = self.parm_text(PARM1);
        name.truncate(NAME_LENGTH);
        if self.server.builtins.engine().server_active {
            self.refuse(FteError::Refused(
                "PF_RegisterTEnt: Registration can only be done in spawn functions",
            ))?;
            return self.set_return(-1.0);
        }
        let effects = &self.server.fte.custom_effects;
        let known = effects.iter().position(|effect| effect.name == name);
        let number = known.unwrap_or(effects.len());
        if number >= MOST_EFFECTS {
            self.con_printf(b"Too many custom effects\n")?;
            return self.set_return(-1.0);
        }
        let mut parameters = Parameters {
            call: self,
            next: PARM2,
        };
        let looks = Self::looks_of(style, &mut parameters);
        let read = parameters.next;
        self.check_argc(read, b"Bad argument count\n")?;
        // Each client is told of it as it comes in (FTEBI-28.2).
        let effect = CustomEffect { name, style, looks };
        let effects = &mut self.server.fte.custom_effects;
        match effects.get_mut(number) {
            Some(slot) => *slot = effect,
            None => effects.push(effect),
        }
        self.set_return(u16::try_from(number).unwrap_or(0).into())
    }

    /// What tells a client of effect `number`.
    pub(super) fn looks_message(&self, number: usize) -> Option<Vec<u8>> {
        let effect = self.server.fte.custom_effects.get(number)?;
        Some(self.message_of(|message| {
            message.write_byte(SVC_CUSTOM_EFFECT);
            message.write_byte(EFFECT_LOOKS);
            message.write_byte(i32::try_from(number).unwrap_or(0));
            message.write_byte(effect.style.bits());
            message.write_string(&effect.name);
            for look in &effect.looks {
                message.write_byte(*look);
            }
        }))
    }

    /// The bytes of an effect's stain, glow and fade.
    fn looks_of(style: EffectStyle, parameters: &mut Parameters<'_, '_, '_, '_>) -> Vec<i32> {
        let mut looks = Vec::new();
        if style.has(EffectStyle::STAINS) {
            looks.extend(parameters.place().get().map(float_to_int));
            looks.push(float_to_int(parameters.number()));
        }
        if style.has(EffectStyle::GLOWS) {
            let color = parameters.place() * COLOR_SCALE;
            looks.extend(color.get().map(float_to_int));
            looks.push(float_to_int(parameters.number() * RADIUS_SCALE));
            looks.push(float_to_int(parameters.number() * TIME_SCALE));
            if style.has(EffectStyle::FADES) {
                let fade = parameters.place() * FADE_SCALE;
                looks.extend(fade.get().map(float_to_int));
            }
        }
        looks
    }

    /// Tells the console `complaint` when the call has other parameters than the `read` ones.
    fn check_argc(&mut self, read: u16, complaint: &[u8]) -> Result<(), RunError> {
        if self.argc() == usize::from(read) {
            return Ok(());
        }
        self.con_printf(complaint)
    }

    /// `PF_CustomTEnt` (FTEBI-28.3).
    fn customtempent(&mut self) -> Result<(), RunError> {
        // What the program has written for `multicast` is for the clients that do not know these
        // effects, and ours all do.
        self.take_multicast();
        let number = self.parm_int(PARM0);
        let Some(place_of) = usize::try_from(number).ok().filter(|n| *n < MOST_EFFECTS) else {
            return Ok(());
        };
        let effect = self.server.fte.custom_effects.get(place_of);
        let style = effect.map_or_default(|effect| effect.style);
        let mut next = PARM1;
        let mut kept = None;
        if style.has(EffectStyle::PERSISTS) {
            let n = i32::try_from(self.vm.parm_edict(PARM1)?).unwrap_or(0);
            next = PARM2;
            kept = Some(n);
            if self.argc() == usize::from(next) {
                let message = self.message_of(|message| {
                    message.write_byte(SVC_CUSTOM_EFFECT);
                    message.write_byte(number);
                    message.write_short(n | EFFECT_GONE);
                });
                return self.send_custom_effect(
                    place_of,
                    (Reach::All, Delivery::Reliable),
                    &message,
                );
            }
        }
        let mut parameters = Parameters { call: self, next };
        let place = parameters.place();
        let end = style.has(EffectStyle::BEAM).then(|| parameters.place());
        let count = style.has(EffectStyle::COUNT).then(|| parameters.number());
        let is_fast = style.has(EffectStyle::VELOCITY);
        let way = (is_fast || style.has(EffectStyle::DIRECTION)).then(|| parameters.place());
        let read = parameters.next;
        self.check_argc(
            read,
            b"PF_CusromTEnt: bad number of arguments for particle type\n",
        )?;
        let message = self.message_of(|message| {
            message.write_byte(SVC_CUSTOM_EFFECT);
            message.write_byte(number);
            if let Some(n) = kept {
                message.write_short(n);
            }
            message.write_place(place);
            if let Some(end) = end {
                message.write_place(end);
            }
            if let Some(count) = count {
                message.write_byte(float_to_int(count));
            }
            match way {
                Some(velocity) if is_fast => message.write_place(velocity),
                Some(direction) => message.write_dir(direction.normalize().0),
                None => {}
            }
        });
        match kept {
            Some(_) => {
                self.send_custom_effect(place_of, (Reach::All, Delivery::Reliable), &message)
            }
            None => self.send_custom_effect(
                place_of,
                (Reach::Seen(place), Delivery::Datagram),
                &message,
            ),
        }
    }

    /// Sends a message about effect `number`.
    fn send_custom_effect(
        &mut self,
        number: usize,
        (reach, delivery): (Reach, Delivery),
        message: &[u8],
    ) -> Result<(), RunError> {
        let audience = Audience {
            reach,
            delivery,
            dimensions: self.sent_dimensions(),
        };
        let looks = Subject::CustomEffect(number);
        for id in self.clients_of(&audience) {
            // A client reads the message by the looks of the effect. One that has not been told
            // them yet is told them first, and what may be lost would come before them.
            let slot = self.server.clients.get(id);
            let delivery = if slot.is_some_and(|slot| slot.fte.waiting.contains(&looks)) {
                Delivery::Reliable
            } else {
                delivery
            };
            self.tell_now(id, &looks)?;
            self.send(id, delivery, message)?;
        }
        Ok(())
    }
}
