// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_stof, PF_ftos, PF_ftou, PF_utof, PF_ftoi, PF_itof, PF_itos, PF_stoi, PF_htos, PF_stoh, PF_stov, PF_vtos, PF_Logarithm, PF_etos, PF_random, PF_bitshift, PF_min, PF_max, PF_bound, PF_mod, PF_Sin, PF_Cos, PF_Sqrt, PF_pow, PF_asin, PF_acos, PF_atan, PF_atan2, PF_tan, PF_fabs, PF_rint, PF_floor, PF_ceil, PF_anglemod, PF_anglesub, PF_vectorvectors, PF_crossproduct, PF_randomvector, PF_changeyaw, PF_changepitch, PF_vectoyaw, PF_vlen, PF_vhlen, PF_vectoangles, PF_normalize, PF_rotatevectorsbyangles, PF_rotatevectorsbymatrix

//! The builtins that compute (FTEBI-4, FTEBI-5).

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_vm::convert::{double_to_float, int_to_float};
use qs_bytes::atof::atof;

use super::{Call, Outcome};
use crate::dispatch::engine_vars::{
    checked_self, read_field_float, read_field_vector, read_system_vector, write_field_vector,
    write_system_vector,
};
use crate::error::BuiltinError;
use crate::fte::text::{ftos, stoh, stov, vtos};
use crate::fte::value::FieldSlot;
use crate::fte::vectors::{Axes, Vector, cross, dot, negate, turn, vector_angles, vector_vectors};
use crate::fte::{FteError, Function};
use crate::math;
use crate::userinfo::atoi;
use crate::vkstrings::{float_to_unsigned, modulo};

/// `rand () & 0x7fff`, and one more than the most of it.
const RANDOM_MASK: u32 = 0x7fff;
const RANDOM_VALUES: f32 = 32768.0;
/// The bits an `int` has.
const INT_BITS: u32 = 32;
const HALF_TURN: f32 = 180.0;
const TURN: f32 = 360.0;

/// `min` or `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Least,
    Most,
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn numbers(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Stof => self.stof(),
            Function::Ftos => self.ftos(),
            Function::Ftou => self.ftou(),
            Function::Ftoi => self.ftoi(),
            Function::Utof => self.part_of(|bits| f64::from(bits.cast_unsigned())),
            Function::Itof => self.part_of(f64::from),
            Function::Itos => self.itos(),
            Function::Stoi => self.stoi(),
            Function::Htos => self.htos(),
            Function::Stoh => self.stoh(),
            Function::Stov => self.stov(),
            Function::Vtos => self.vtos(),
            Function::Etos => self.etos(),
            Function::Logarithm => self.logarithm(),
            Function::Random => self.random(),
            Function::Bitshift => self.bitshift(),
            Function::Min => self.end(End::Least),
            Function::Max => self.end(End::Most),
            Function::Bound => self.bound(),
            Function::Mod => self.modulo(),
            Function::Sin => self.of_number(f64::sin),
            Function::Cos => self.of_number(f64::cos),
            Function::Sqrt => self.of_number(f64::sqrt),
            Function::Asin => self.of_number(f64::asin),
            Function::Acos => self.of_number(f64::acos),
            Function::Atan => self.of_number(f64::atan),
            Function::Tan => self.of_number(f64::tan),
            Function::Fabs => self.of_number(f64::abs),
            Function::Floor => self.of_number(f64::floor),
            Function::Ceil => self.of_number(f64::ceil),
            Function::Pow => self.of_two(f64::powf),
            Function::Atan2 => self.of_two(f64::atan2),
            Function::Rint => self.rint(),
            Function::Anglemod => self.anglemod(),
            Function::Anglesub => self.anglesub(),
            Function::Vectorvectors => self.vectorvectors(),
            Function::Crossproduct => self.crossproduct(),
            Function::Randomvector => self.randomvector(),
            Function::Changeyaw => self.changeyaw(),
            Function::Changepitch => self.changepitch(),
            Function::Vectoyaw => self.vectoyaw(),
            Function::Vlen => self.vlen(),
            Function::Vhlen => self.vhlen(),
            Function::Vectoangles => self.vectoangles(),
            Function::Normalize => self.normalize(),
            Function::Rotatevectorsbyangles => self.rotatevectorsbyangles(),
            Function::Rotatevectorsbymatrix => self.rotatevectorsbymatrix(),
            _ => return None,
        })
    }

    fn return_double(&mut self, value: f64) -> Outcome {
        self.return_float(double_to_float(value))
    }

    fn of_number(&mut self, of: fn(f64) -> f64) -> Outcome {
        let value = f64::from(self.float(0)?);
        self.return_double(of(value))
    }

    fn of_two(&mut self, of: fn(f64, f64) -> f64) -> Outcome {
        let (a, b) = (f64::from(self.float(0)?), f64::from(self.float(1)?));
        self.return_double(of(a, b))
    }

    fn stof(&mut self) -> Outcome {
        let text = self.string(0)?;
        self.return_double(atof(&text))
    }

    fn ftos(&mut self) -> Outcome {
        let value = self.float(0)?;
        let text = if self.setting("pr_brokenfloatconvert") == 0.0 {
            ftos(value)
        } else {
            math::ftos(value).into_bytes()
        };
        self.return_string(text)
    }

    fn ftou(&mut self) -> Outcome {
        let value = float_to_unsigned(self.float(0)?);
        self.return_int(value.cast_signed())
    }

    fn ftoi(&mut self) -> Outcome {
        let value = self.whole(0)?;
        self.return_int(value)
    }

    /// `PF_utof` and `PF_itof`: a number, or some of its bits (FTEBI-4.6).
    fn part_of(&mut self, whole: fn(i32) -> f64) -> Outcome {
        let value = self.int(0)?;
        if self.argc() <= 1 {
            return self.return_double(whole(value));
        }
        let shift = float_to_unsigned(self.float(1)?);
        let count = float_to_unsigned(self.float(2)?);
        let mut value = value.cast_unsigned().wrapping_shr(shift);
        if count != INT_BITS {
            value &= 1_u32.wrapping_shl(count).wrapping_sub(1);
        }
        self.return_double(f64::from(value))
    }

    fn itos(&mut self) -> Outcome {
        let value = self.int(0)?;
        self.return_string(value.to_string().into_bytes())
    }

    fn stoi(&mut self) -> Outcome {
        let text = self.string(0)?;
        self.return_int(atoi(&text))
    }

    fn htos(&mut self) -> Outcome {
        let value = self.int(0)?;
        self.return_string(format!("{value:08x}").into_bytes())
    }

    fn stoh(&mut self) -> Outcome {
        let text = self.string(0)?;
        self.return_int(stoh(&text))
    }

    fn stov(&mut self) -> Outcome {
        let text = self.var_string(0)?;
        self.return_vector(stov(&text))
    }

    fn vtos(&mut self) -> Outcome {
        let value = self.vector(0)?;
        self.return_string(vtos(value))
    }

    fn etos(&mut self) -> Outcome {
        let number = self.edict(0)?;
        self.return_string(format!("entity {}", number.index()).into_bytes())
    }

    fn logarithm(&mut self) -> Outcome {
        let mut value = f64::from(self.float(0)?).ln();
        if self.argc() > 1 {
            value /= f64::from(self.float(1)?).ln();
        }
        self.return_double(value)
    }

    /// A number between 0 and 1 that is neither (FTEBI-4.7).
    fn random(&mut self) -> Outcome {
        const HALF_A_STEP: f64 = 0.5;
        let drawn = self.engine().rng.next_rand() & RANDOM_MASK;
        let part = int_to_float(drawn.cast_signed()) / RANDOM_VALUES;
        let value = double_to_float(f64::from(part) + HALF_A_STEP / f64::from(RANDOM_VALUES));
        let value = match self.argc() {
            0 => value,
            1 => value * self.float(0)?,
            _ => {
                let (from, to) = (self.float(0)?, self.float(1)?);
                from + value * (to - from)
            }
        };
        self.return_float(value)
    }

    fn bitshift(&mut self) -> Outcome {
        let (value, shift) = (self.whole(0)?, self.whole(1)?);
        let value = if shift < 0 {
            value.wrapping_shr(shift.wrapping_neg().cast_unsigned())
        } else {
            value.wrapping_shl(shift.cast_unsigned())
        };
        self.return_float(int_to_float(value))
    }

    fn end(&mut self, end: End) -> Outcome {
        if self.argc() < 2 {
            // `PF_max`'s message names `PF_min` too.
            return self.fault(FteError::TooFewNumbers);
        }
        let mut found = self.float(0)?;
        for n in 1..self.argc() {
            let value = self.float(n)?;
            // With two parameters C's `min (a, b)` is `(a < b) ? a : b`.
            let better = match (end, self.argc()) {
                (End::Least, 2) => {
                    !matches!(found.partial_cmp(&value), Some(core::cmp::Ordering::Less))
                }
                (End::Most, 2) => !matches!(
                    found.partial_cmp(&value),
                    Some(core::cmp::Ordering::Greater)
                ),
                (End::Least, _) => value < found,
                (End::Most, _) => value > found,
            };
            if better {
                found = value;
            }
        }
        self.return_float(found)
    }

    fn bound(&mut self) -> Outcome {
        let [least, value, most] = [self.float(0)?, self.float(1)?, self.float(2)?];
        self.return_float(if value > most {
            most
        } else if value < least {
            least
        } else {
            value
        })
    }

    fn modulo(&mut self) -> Outcome {
        let (value, by) = (self.float(0)?, self.float(1)?);
        if by == 0.0 {
            self.warn("mod by zero\n");
        }
        self.return_float(modulo(value, by))
    }

    fn rint(&mut self) -> Outcome {
        let value = self.float(0)?;
        self.return_float(math::rint(value))
    }

    /// The angle from 0 to 360, not rounded as id's `anglemod` is (FTEBI-5.1). FTE takes 360 off
    /// again and again, which never ends for an angle too large to change.
    fn anglemod(&mut self) -> Outcome {
        let mut angle = self.float(0)?;
        while angle >= TURN {
            let less = angle - TURN;
            if less >= angle {
                break;
            }
            angle = less;
        }
        while angle < 0.0 {
            let more = angle + TURN;
            if more <= angle {
                break;
            }
            angle = more;
        }
        self.return_float(angle)
    }

    fn anglesub(&mut self) -> Outcome {
        let mut angle = self.float(0)? - self.float(1)?;
        while angle > HALF_TURN && angle - TURN < angle {
            angle -= TURN;
        }
        while angle < -HALF_TURN && angle + TURN > angle {
            angle += TURN;
        }
        self.return_float(angle)
    }

    fn vectorvectors(&mut self) -> Outcome {
        let forward = math::normalize(self.vector(0)?);
        let (right, up) = vector_vectors(forward);
        self.set_view([forward, right, up])
    }

    /// Stores `v_forward`, `v_right` and `v_up`.
    fn set_view(&mut self, [forward, right, up]: [Vector; 3]) -> Outcome {
        write_system_vector(self.context, SysGlobal::VForward, forward)?;
        write_system_vector(self.context, SysGlobal::VRight, right)?;
        write_system_vector(self.context, SysGlobal::VUp, up)
    }

    /// The axes of `v_forward`, `v_right` and `v_up`.
    fn view(&mut self) -> Result<Axes, BuiltinError> {
        let forward = read_system_vector(self.context, SysGlobal::VForward)?;
        let right = read_system_vector(self.context, SysGlobal::VRight)?;
        let up = read_system_vector(self.context, SysGlobal::VUp)?;
        Ok(Axes([forward, negate(right), up]))
    }

    fn crossproduct(&mut self) -> Outcome {
        let (a, b) = (self.vector(0)?, self.vector(1)?);
        self.return_vector(cross(a, b))
    }

    fn randomvector(&mut self) -> Outcome {
        let vector = loop {
            let mut part = || {
                let drawn = self.engine().rng.next_rand() & RANDOM_MASK;
                double_to_float(f64::from(drawn) * (2.0 / f64::from(RANDOM_MASK)) - 1.0)
            };
            let vector = [part(), part(), part()];
            if dot(vector, vector) < 1.0 {
                break vector;
            }
        };
        self.return_vector(vector)
    }

    /// The axes entity `number` falls along, when it has a `gravitydir`.
    pub fn gravity_axes(&mut self, number: EdictNumber) -> Option<Axes> {
        let gravity = self.named_vector(number, b"gravitydir")?;
        Axes::under_gravity(gravity)
    }

    fn changeyaw(&mut self) -> Outcome {
        let entity = checked_self(self.context)?;
        let mut angles = read_field_vector(self.context, entity, SysField::Angles)?;
        let ideal = read_field_float(self.context, entity, SysField::IdealYaw)?;
        let speed = read_field_float(self.context, entity, SysField::YawSpeed)?;
        if let Some(axes) = self.gravity_axes(entity) {
            (angles, _) = axes.change_yaw(angles, ideal, speed);
        } else {
            let yaw = math::anglemod(angles[1]);
            #[expect(clippy::float_cmp, reason = "spec FTEBI-5.6: `if (current == ideal)`")]
            if yaw == ideal {
                return Ok(());
            }
            angles[1] = math::anglemod(yaw + turn(yaw, ideal, speed));
        }
        write_field_vector(self.context, entity, SysField::Angles, angles)
    }

    fn changepitch(&mut self) -> Outcome {
        let entity = checked_self(self.context)?;
        let mut angles = read_field_vector(self.context, entity, SysField::Angles)?;
        let ideal = self.named_float(entity, b"idealpitch").unwrap_or(0.0);
        let speed = self.named_float(entity, b"pitch_speed").unwrap_or(0.0);
        let pitch = math::anglemod(angles[0]);
        #[expect(clippy::float_cmp, reason = "spec FTEBI-5.6: `if (current == ideal)`")]
        if pitch == ideal {
            return Ok(());
        }
        angles[0] = math::anglemod(pitch + turn(pitch, ideal, speed));
        write_field_vector(self.context, entity, SysField::Angles, angles)
    }

    fn vectoyaw(&mut self) -> Outcome {
        let mut vector = self.vector(0)?;
        if self.argc() >= 2 {
            let entity = self.edict(1)?;
            let Axes([forward, left, _]) = self.gravity_axes(entity).unwrap_or(Axes::WORLD);
            vector = [dot(vector, forward), dot(vector, left), 0.0];
        }
        self.return_float(math::vectoyaw(vector))
    }

    fn vlen(&mut self) -> Outcome {
        let vector = self.vector(0)?;
        self.return_double(f64::from(dot(vector, vector)).sqrt())
    }

    fn vhlen(&mut self) -> Outcome {
        let [x, y, _] = self.vector(0)?;
        self.return_double(f64::from(x * x + y * y).sqrt())
    }

    fn vectoangles(&mut self) -> Outcome {
        let forward = self.vector(0)?;
        let up = if self.argc() >= 2 {
            Some(self.vector(1)?)
        } else {
            None
        };
        self.return_vector(vector_angles(forward, up))
    }

    fn normalize(&mut self) -> Outcome {
        let vector = self.vector(0)?;
        self.return_vector(math::normalize(vector))
    }

    fn rotatevectorsbyangles(&mut self) -> Outcome {
        let turned = Axes::of_mesh_angles(self.vector(0)?);
        self.rotate_view(turned)
    }

    fn rotatevectorsbymatrix(&mut self) -> Outcome {
        let base = Axes([self.vector(0)?, negate(self.vector(1)?), self.vector(2)?]);
        let view = self.view()?;
        let Axes([forward, left, up]) = view.within(base);
        self.set_view([forward, negate(left), up])
    }

    /// The view turned by `turned`, which is one of its own directions.
    fn rotate_view(&mut self, turned: Axes) -> Outcome {
        let view = self.view()?;
        let Axes([forward, left, up]) = turned.within(view);
        self.set_view([forward, negate(left), up])
    }

    /// Where the field `name` of the program's is in an entity: one of those that FTE gives every
    /// entity, and that ours has when the program declares it.
    pub(super) fn named_slot(&self, name: &[u8]) -> Option<FieldSlot> {
        let def = {
            let progs = self.context.progs();
            self.context.machine_view().find_field(progs, name)?
        };
        usize::try_from(def.ofs).ok().map(FieldSlot::new)
    }

    /// The float in the field the program names `name`; `None` when it names none so.
    pub fn named_float(&self, number: EdictNumber, name: &[u8]) -> Option<f32> {
        let slot = self.named_slot(name)?;
        let edicts = self.context.machine_view().edicts();
        Some(edicts.field(number, slot.get())?.as_f32())
    }

    /// As [`Self::named_float`], a vector.
    pub fn named_vector(&self, number: EdictNumber, name: &[u8]) -> Option<Vector> {
        let slot = self.named_slot(name)?;
        let edicts = self.context.machine_view().edicts();
        let part = |n: usize| Some(edicts.field(number, slot.part(n).get())?.as_f32());
        Some([part(0)?, part(1)?, part(2)?])
    }
}
