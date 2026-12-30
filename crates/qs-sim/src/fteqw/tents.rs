// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_RegisterTEnt, PF_CustomTEnt
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SendClientPrespawnInfo

//! The effects that a program makes itself (FTEBI-28).

use qc_builtins::fte::Function;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

use super::map::MapCall;
use super::sending::{Audience, Delivery, Reach, Shared};

/// `svcfte_customtempent`, and the number in one that defines an effect.
pub(super) const SVC_CUSTOM_EFFECT: i32 = 67;
pub(super) const DEFINES: i32 = 255;
/// The most effects of a level.
const MOST_EFFECTS: usize = 255;
/// The most letters of an effect's name.
const NAME_LENGTH: usize = 63;

/// `CTE_*`: what an effect has beside its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Style(i32);

impl Style {
    pub(super) const COUNT: Self = Self(1);
    pub(super) const DIRECTION: Self = Self(1 << 1);
    pub(super) const STAINS: Self = Self(1 << 2);
    pub(super) const GLOWS: Self = Self(1 << 3);
    pub(super) const FADES: Self = Self(1 << 4);
    pub(super) const VELOCITY: Self = Self(1 << 5);
    pub(super) const PERSISTS: Self = Self(1 << 6);
    pub(super) const BEAM: Self = Self(1 << 7);

    pub(super) const fn from_bits(bits: i32) -> Self {
        Self(bits)
    }

    pub(super) const fn has(self, part: Self) -> bool {
        self.0 & part.0 != 0
    }
}

/// The bit of an effect's number that takes the effect away.
pub(super) const GONE: i32 = 0x8000;

const COLOR_SCALE: f32 = 255.0;
const RADIUS_SCALE: f32 = 0.25;
const TIME_SCALE: f32 = 16.0;
const FADE_SCALE: f32 = 64.0;

/// An effect that a program has made, `svcustomtents_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CustomEffect {
    name: Vec<u8>,
    style: Style,
}

/// The parameters of a call, read in their order.
struct Parameters<'a, 'c, 'm, 'p> {
    call: &'a mut MapCall<'c, 'm, 'p>,
    next: u16,
}

impl Parameters<'_, '_, '_, '_> {
    const fn take(&mut self) -> u16 {
        let n = self.next;
        self.next = n.saturating_add(1);
        n
    }

    fn point(&mut self) -> Result<Vec3, RunError> {
        let n = self.take();
        self.call.point(n)
    }

    fn number(&mut self) -> Result<f32, RunError> {
        let n = self.take();
        self.call.number_of(n)
    }

    /// Tells the console when the call has other parameters than its effect has parts.
    fn end(self, complaint: &[u8]) -> Result<(), RunError> {
        if self.next == self.call.call().argc() {
            return Ok(());
        }
        self.call.world().con_printf(complaint)
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the program's own effects.
    pub(super) fn custom_effect(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::RegisterTEnt => self.register_effect(),
            Function::CustomTEnt => self.show_custom(),
            _ => return None,
        })
    }

    /// `PF_RegisterTEnt` (FTEBI-28.1): the effect's number.
    fn register_effect(&mut self) -> Result<(), RunError> {
        let style = Style::from_bits(self.int_of(0)?);
        let mut name = self.text(1)?;
        name.truncate(NAME_LENGTH);
        if self.server.builtins.engine().server_active {
            self.refuse("PF_RegisterTEnt: Registration can only be done in spawn functions")?;
            return self.read(|call| call.call().return_float(-1.0));
        }
        let effects = &self.server.fteqw.effects;
        let known = effects.iter().position(|effect| effect.name == name);
        let number = known.unwrap_or(effects.len());
        if number >= MOST_EFFECTS {
            self.world().con_printf(b"Too many custom effects\n")?;
            return self.read(|call| call.call().return_float(-1.0));
        }
        let effect = CustomEffect { name, style };
        let looks = self.looks_of(&effect)?;
        self.define(number, &effect, &looks)?;
        let effects = &mut self.server.fteqw.effects;
        match effects.get_mut(number) {
            Some(slot) => *slot = effect,
            None => effects.push(effect),
        }
        let number = u8::try_from(number).unwrap_or(u8::MAX);
        self.read(|call| call.call().return_float(f32::from(number)))
    }

    /// The bytes of an effect's stain, glow and fade, from the third parameter on.
    fn looks_of(&mut self, effect: &CustomEffect) -> Result<Vec<i32>, RunError> {
        let mut looks = Vec::new();
        let mut parameters = Parameters {
            call: self,
            next: 2,
        };
        if effect.style.has(Style::STAINS) {
            looks.extend(parameters.point()?.get().map(float_to_int));
            looks.push(float_to_int(parameters.number()?));
        }
        if effect.style.has(Style::GLOWS) {
            let color = parameters.point()?.get();
            looks.extend(color.map(|part| float_to_int(part * COLOR_SCALE)));
            looks.push(float_to_int(parameters.number()? * RADIUS_SCALE));
            looks.push(float_to_int(parameters.number()? * TIME_SCALE));
            if effect.style.has(Style::FADES) {
                let fade = parameters.point()?.get();
                looks.extend(fade.map(|part| float_to_int(part * FADE_SCALE)));
            }
        }
        parameters.end(b"Bad argument count\n")?;
        Ok(looks)
    }

    /// Tells each client of an effect as it comes in (FTEBI-28.2).
    fn define(
        &mut self,
        number: usize,
        effect: &CustomEffect,
        looks: &[i32],
    ) -> Result<(), RunError> {
        let mut world = self.world();
        let message = world.message_of(|message| {
            message.write_byte(SVC_CUSTOM_EFFECT);
            message.write_byte(DEFINES);
            message.write_byte(i32::try_from(number).unwrap_or(DEFINES));
            message.write_byte(effect.style.0);
            message.write_string(&effect.name);
            for look in looks {
                message.write_byte(*look);
            }
        });
        world.share(Shared::Init, &message)
    }

    /// `PF_CustomTEnt` (FTEBI-28.3).
    fn show_custom(&mut self) -> Result<(), RunError> {
        // What the program has written for `multicast` is for the clients that do not know these
        // effects, and ours all do.
        self.server.fteqw.outbox.multicast = None;
        let number = self.int_of(0)?;
        let Ok(place_of) = usize::try_from(number) else {
            return Ok(());
        };
        if place_of >= MOST_EFFECTS {
            return Ok(());
        }
        let effect = self.server.fteqw.effects.get(place_of).cloned();
        let effect = effect.unwrap_or(CustomEffect {
            name: Vec::new(),
            style: Style::default(),
        });
        let mut kept = None;
        let mut next = 1;
        if effect.style.has(Style::PERSISTS) {
            let n = i32::try_from(self.entity(next)?).unwrap_or(0);
            next = 2;
            kept = Some(n);
            if self.call().argc() == next {
                let message = self.world().message_of(|message| {
                    message.write_byte(SVC_CUSTOM_EFFECT);
                    message.write_byte(number);
                    message.write_short(n | GONE);
                });
                return self.send_custom(Vec3::ZERO, kept, &message);
            }
        }
        let mut parameters = Parameters { call: self, next };
        let place = parameters.point()?;
        let end = effect
            .style
            .has(Style::BEAM)
            .then(|| parameters.point())
            .transpose()?;
        let count = effect
            .style
            .has(Style::COUNT)
            .then(|| parameters.number())
            .transpose()?;
        let turned = effect.style.has(Style::VELOCITY) || effect.style.has(Style::DIRECTION);
        let way = turned.then(|| parameters.point()).transpose()?;
        parameters.end(b"PF_CusromTEnt: bad number of arguments for particle type\n")?;
        let message = self.world().message_of(|message| {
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
                Some(velocity) if effect.style.has(Style::VELOCITY) => {
                    message.write_place(velocity)
                }
                Some(direction) => message.write_dir(direction.normalize().0),
                None => {}
            }
        });
        self.send_custom(place, kept, &message)
    }

    /// An effect that stays goes to everyone and is not lost; one that does not goes to the clients
    /// that may see it.
    fn send_custom(
        &mut self,
        place: Vec3,
        kept: Option<i32>,
        message: &[u8],
    ) -> Result<(), RunError> {
        let mut world = self.world();
        let (reach, delivery) = match kept {
            Some(_) => (Reach::All, Delivery::Reliable),
            None => (Reach::Seen(place), Delivery::Datagram),
        };
        let audience = Audience {
            reach,
            delivery,
            dimensions: world.sent_dimensions(),
        };
        world.send_to(audience, message)
    }
}
