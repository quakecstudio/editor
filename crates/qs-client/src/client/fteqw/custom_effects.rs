// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_ParseCustomTEnt, CL_SpawnCustomTEnt, CL_RunPCustomTEnts
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_ReadDir

//! The effects that a server's program has made itself, as the client shows them (FTENET-8).

use std::collections::BTreeMap;

use qc_vm::convert::int_to_float;
use qs_mdl::mdl::MDL_VERTEX_NORMALS;
use qs_sim::protocol::fteqw::{EFFECT_GONE, EFFECT_LOOKS, EffectStyle, SVC_CUSTOM_EFFECT};
use qs_units::Vec3;

use super::Subject;
use super::effects::Flash;
use crate::client::{Client, ParseError};
use crate::message::{Reader, SHORT_BITS};
use crate::models::Random;
use crate::particles::classic::Classic;
use crate::scene::EntitySlot;
use crate::view::AXES;

const COLOR_SCALE: f32 = 255.0;
const TIME_SCALE: f32 = 16.0;
const FADE_SCALE: f32 = 64.0;
const RADIUS_SCALE: f32 = 4.0;
/// `RAND_MAX` of id's engine, which `frandom` is a part of.
const DRAW_MASK: i32 = 0x7fff;
/// An effect that stays is shown again after this many seconds.
const AGAIN: f32 = 1.0 / 60.0;

/// `clcustomtents_t`: how an effect looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Looks {
    style: EffectStyle,
    /// What the client has of its name.
    effect: Option<Classic>,
    /// Its light, at no place.
    light: Option<Flash>,
}

/// `custtentinst_t`: an effect that is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Showing {
    kind: u8,
    entity: EntitySlot,
    place: Vec3,
    end: Vec3,
    direction: Vec3,
    count: i32,
}

/// What a client knows of the program's own effects.
#[derive(Clone, Debug, Default)]
pub(super) struct CustomEffects {
    looks: BTreeMap<u8, Looks>,
    /// The ones that stay until the server takes them away.
    staying: Vec<Showing>,
    shown_at: f32,
}

impl Looks {
    /// The looks of an effect, which its message has after the number (FTENET-8.1).
    fn read(r: &mut Reader<'_>) -> Self {
        let style = EffectStyle::from_bits(r.byte());
        let effect = Classic::named(&r.string());
        // The mark that it leaves shows nothing, but the light fades by the size of it.
        let mark = if style.has(EffectStyle::STAINS) {
            r.bytes(AXES);
            int_to_float(r.byte())
        } else {
            0.0
        };
        let light = style.has(EffectStyle::GLOWS).then(|| {
            let color = Vec3::from([(); AXES].map(|()| int_to_float(r.byte()) / COLOR_SCALE));
            let radius = int_to_float(r.byte()) * RADIUS_SCALE;
            let seconds = int_to_float(r.byte()) / TIME_SCALE;
            let fade = if style.has(EffectStyle::FADES) {
                Vec3::from([(); AXES].map(|()| int_to_float(r.byte()) / FADE_SCALE))
            } else {
                Vec3::ZERO
            };
            Flash {
                decay: mark / seconds,
                color,
                fade,
                ..Flash::new(Vec3::ZERO, radius, seconds)
            }
        });
        Self {
            style,
            effect,
            light,
        }
    }

    /// Whether each showing says which way it goes.
    const fn has_way(self) -> bool {
        self.style.has(EffectStyle::VELOCITY) || self.style.has(EffectStyle::DIRECTION)
    }

    fn read_showing(self, r: &mut Reader<'_>, kind: u8, entity: EntitySlot) -> Showing {
        let place = r.coords();
        Showing {
            kind,
            entity,
            place,
            end: if self.style.has(EffectStyle::BEAM) {
                r.coords()
            } else {
                place
            },
            count: if self.style.has(EffectStyle::COUNT) {
                r.byte()
            } else {
                1
            },
            direction: if self.style.has(EffectStyle::VELOCITY) {
                r.coords()
            } else if self.style.has(EffectStyle::DIRECTION) {
                r.dir()
            } else {
                Vec3::ZERO
            },
        }
    }
}

impl Reader<'_> {
    /// `MSG_ReadDir`: one of the normals of a model's corners.
    fn dir(&mut self) -> Vec3 {
        let normal = MDL_VERTEX_NORMALS.get(usize::from(self.byte_u8()));
        normal.map_or(Vec3::ZERO, |normal| Vec3::from(*normal))
    }
}

/// `frandom`: a number from 0 to 1.
fn draw(rand: &mut dyn Random) -> f32 {
    int_to_float(rand.rand() & DRAW_MASK) / int_to_float(DRAW_MASK)
}

impl Client {
    /// `CL_ParseCustomTEnt`.
    pub(super) fn read_custom_effect(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        let body = r.rest();
        let kind = r.byte_u8();
        let Some(told) = &mut self.fteqw else {
            return Ok(());
        };
        if i32::from(kind) == EFFECT_LOOKS {
            let number = r.byte_u8();
            if i32::from(number) == EFFECT_LOOKS {
                return Err(ParseError::CustomEffect);
            }
            told.custom.looks.insert(number, Looks::read(r));
            let subject = Subject::CustomEffect(number);
            told.keep(subject, SVC_CUSTOM_EFFECT, r.read_since(body));
            return Ok(());
        }
        let looks = told.custom.looks.get(&kind).copied().unwrap_or_default();
        if !looks.style.has(EffectStyle::PERSISTS) {
            let showing = looks.read_showing(r, kind, EntitySlot::NONE);
            self.show_custom(looks, showing, rand);
            return Ok(());
        }
        let entity = r.short() & SHORT_BITS;
        let owner = EntitySlot::new(usize::try_from(entity & !EFFECT_GONE).unwrap_or(0));
        if entity & EFFECT_GONE == 0 {
            let showing = looks.read_showing(r, kind, owner);
            let staying = &mut told.custom.staying;
            let before = staying.iter().filter(|shown| shown.entity == owner);
            let subject = Subject::Staying(owner, before.count());
            staying.push(showing);
            told.keep(subject, SVC_CUSTOM_EFFECT, r.read_since(body));
        } else {
            told.custom.staying.retain(|shown| shown.entity != owner);
            told.forget(|subject| match subject {
                Subject::Staying(entity, _) => *entity == owner,
                _ => false,
            });
        }
        Ok(())
    }

    /// `CL_SpawnCustomTEnt`.
    fn show_custom(&mut self, looks: Looks, showing: Showing, rand: &mut dyn Random) {
        let Showing {
            place,
            end,
            direction,
            count,
            ..
        } = showing;
        let is_beam = looks.style.has(EffectStyle::BEAM);
        match looks.effect {
            None => {}
            Some(effect) if !is_beam => {
                self.show_burst(effect, (place, direction), int_to_float(count), rand);
            }
            Some(effect) if looks.has_way() => {
                for _ in 0..count {
                    let along = Vec3::from([(); AXES].map(|()| draw(rand)));
                    let at = place + (end - place).mul_each(along);
                    self.show_burst(effect, (at, direction), 1.0, rand);
                }
            }
            Some(effect) => self.show_trail(EntitySlot::NONE, effect, (place, end), rand),
        }
        if let Some(light) = looks.light {
            self.show_flash(&Flash { place, ..light });
        }
    }

    /// `CL_RunPCustomTEnts`: the effects that stay, up to 60 times in a second (FTENET-8.3).
    pub(in crate::client) fn show_staying_effects(&mut self, rand: &mut dyn Random) {
        let time = self.clock.time;
        let Some(told) = &mut self.fteqw else {
            return;
        };
        let custom = &mut told.custom;
        if (0.0..AGAIN).contains(&(time - custom.shown_at)) {
            return;
        }
        custom.shown_at = time;
        let looks = |showing: &Showing| custom.looks.get(&showing.kind).copied();
        let staying: Vec<(Looks, Showing)> = custom
            .staying
            .iter()
            .filter_map(|showing| Some((looks(showing)?, *showing)))
            .collect();
        for (looks, showing) in staying {
            self.show_custom(looks, showing, rand);
        }
    }
}

#[cfg(test)]
mod tests;
