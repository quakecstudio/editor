// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_StartSound
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SV_ParticlePrecache_Add, PF_sv_particleeffectnum, PF_precache_file, PF_precache_sound_Internal, PF_precache_sound, PF_getsoundindex, PF_soundnameforindex, PF_precache_model_Internal, PF_precache_model, PF_h2precache_puzzle_model, PF_getmodelindex, PF_modelnameforindex, PF_precache_vwep_model
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_Effectinfo_Enumerate

//! The lists of the models, sounds and effects that a level uses (FTEBI-30), and the names that are
//! added to them after it has started (FTEBI-23).

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::Function;
use qc_vm::RunError;

use super::map::MapCall;
use super::sending::{Audience, Delivery, Reach, Shared};
use crate::server::ServerCall;

/// `svcfte_precache`.
pub(super) const SVC_PRECACHE: u8 = 77;
/// `PC_SOUND`: the number after it is a sound's.
pub(super) const PRECACHE_SOUND: u16 = 0x8000;

/// `PC_PARTICLE`: the number after it is an effect's.
pub(super) const PRECACHE_PARTICLE: u16 = 0x4000;
/// `MAX_QPATH - 1`: the length from which a model's name is too long.
const LONG_NAME: usize = 127;
/// `MAX_SSPARTICLESPRE - 1`: the first effect is number 1.
const MOST_PARTICLES: usize = 1023;
/// The size of `vw_model_precache`.
const MOST_VWEPS: usize = 32;
/// What starts the name of an effect that DarkPlaces' `effectinfo.txt` has.
const EFFECT_FILE: &str = "effectinfo.txt";
const FROM_EFFECT_FILE: &[u8] = b"effectinfo.";

/// `dpnames`: the effects that DarkPlaces has before the ones of `effectinfo.txt`.
const DARKPLACES_EFFECTS: [&str; 35] = [
    "TE_GUNSHOT",
    "TE_GUNSHOTQUAD",
    "TE_SPIKE",
    "TE_SPIKEQUAD",
    "TE_SUPERSPIKE",
    "TE_SUPERSPIKEQUAD",
    "TE_WIZSPIKE",
    "TE_KNIGHTSPIKE",
    "TE_EXPLOSION",
    "TE_EXPLOSIONQUAD",
    "TE_TAREXPLOSION",
    "TE_TELEPORT",
    "TE_LAVASPLASH",
    "TE_SMALLFLASH",
    "TE_FLAMEJET",
    "EF_FLAME",
    "TE_BLOOD",
    "TE_SPARK",
    "TE_PLASMABURN",
    "TE_TEI_G3",
    "TE_TEI_SMOKE",
    "TE_TEI_BIGEXPLOSION",
    "TE_TEI_PLASMAHIT",
    "EF_STARDUST",
    "TR_ROCKET",
    "TR_GRENADE",
    "TR_BLOOD",
    "TR_WIZSPIKE",
    "TR_SLIGHTBLOOD",
    "TR_KNIGHTSPIKE",
    "TR_VORESPIKE",
    "TR_NEHAHRASMOKE",
    "TR_NEXUIZPLASMA",
    "TR_GLOWTRAIL",
    "SVC_PARTICLE",
];

/// Whether a name that is not in a list is added to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Missing {
    Added,
    Left,
}

/// `models/puzzle/%s.mdl`: the model of a piece of a puzzle.
pub(super) fn puzzle_model(name: &[u8]) -> Vec<u8> {
    [b"models/puzzle/".as_slice(), name, b".mdl"].concat()
}

/// The names that the lines of an `effectinfo.txt` give effects.
fn effects_of(file: &[u8]) -> impl Iterator<Item = &[u8]> {
    file.split(|byte| *byte == b'\n').filter_map(|line| {
        let mut words = line
            .split(u8::is_ascii_whitespace)
            .filter(|word| !word.is_empty());
        (words.next() == Some(b"effect"))
            .then(|| words.next())
            .flatten()
    })
}

/// A sound's place in the list.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found {
    pub(super) number: usize,
    /// Whether the clients have only now been told of it.
    pub(super) is_late: bool,
}

impl ServerCall<'_, '_, '_> {
    /// The number of the sound that starts, which is added to the list, with a warning, when no one
    /// has yet (FTEBI-23.1). `None` when the list is full: nothing plays.
    pub(super) fn sound_number(&mut self, sample: &[u8]) -> Result<Option<Found>, RunError> {
        let name = String::from_utf8_lossy(sample).into_owned();
        let engine = self.server.builtins.engine_mut();
        let known = engine.precache_index(Precache::Sound, &name);
        if let Some(number) = known.filter(|number| *number > 0) {
            return Ok(Some(Found {
                number,
                is_late: false,
            }));
        }
        let added = engine.precache(Precache::Sound, &name).ok();
        let Some(number) = added.and_then(|()| engine.precache_index(Precache::Sound, &name))
        else {
            let told = [b"SV_StartSound: ".as_slice(), sample, b" not precached\n"].concat();
            self.con_dprintf(&told)?;
            return Ok(None);
        };
        self.con_printf(
            &[
                b"WARNING: SV_StartSound: sound ".as_slice(),
                sample,
                b" not precached\n",
            ]
            .concat(),
        )?;
        self.tell_of_precache(Precache::Sound, &name)?;
        Ok(Some(Found {
            number,
            is_late: true,
        }))
    }

    /// `SV_ModelIndex` (FTEBI-23.2): a model's place in the list, which it is added to when it is
    /// not there; the list's length when that is full.
    pub(crate) fn late_model_index(&mut self, name: &[u8]) -> Result<i32, RunError> {
        let text = String::from_utf8_lossy(name).into_owned();
        let engine = self.server.builtins.engine_mut();
        let mut index = engine.precache_index(Precache::Model, &text);
        if index.is_none() {
            index = match engine.precache(Precache::Model, &text) {
                Ok(()) => engine.precache_index(Precache::Model, &text),
                Err(_) => Some(engine.precache_names(Precache::Model).len()),
            };
            self.con_dprintf(
                &[
                    b"WARNING: SV_ModelIndex: model ".as_slice(),
                    name,
                    b" not precached\n",
                ]
                .concat(),
            )?;
            self.tell_of_precache(Precache::Model, &text)?;
        }
        Ok(index
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(0))
    }

    /// Tells the clients of the name just added to list `kind`. A client that has not come in yet
    /// reads it in the lists.
    pub(super) fn tell_of_precache(&mut self, kind: Precache, name: &str) -> Result<(), RunError> {
        let engine = self.server.builtins.engine();
        let Some(number) = engine
            .server_active
            .then(|| engine.precache_index(kind, name))
            .flatten()
            .and_then(|number| u16::try_from(number).ok())
        else {
            return Ok(());
        };
        let number = match kind {
            Precache::Model => number,
            Precache::Sound => number | PRECACHE_SOUND,
        };
        self.share(Shared::All, &precache_message(number, name.as_bytes()))
    }

    /// The number of an effect, which is added to the list when it is not there: 0 when that is
    /// full (FTEBI-30.7).
    pub(super) fn particle_number(&mut self, name: &[u8]) -> Result<usize, RunError> {
        let particles = &mut self.server.fteqw.particles;
        if let Some(at) = particles.iter().position(|particle| particle == name) {
            return Ok(at.saturating_add(1));
        }
        if particles.len() >= MOST_PARTICLES {
            return Ok(0);
        }
        particles.push(name.to_vec());
        let number = particles.len();
        let wire = u16::try_from(number).unwrap_or(0) | PRECACHE_PARTICLE;
        let message = precache_message(wire, name);
        // Every client that comes in is told of the whole list.
        self.share(Shared::Init, &message)?;
        if self.server.builtins.engine().server_active {
            self.con_dprintf(&[b"Delayed particle precache: ", name, b"\n"].concat())?;
            let audience = Audience {
                reach: Reach::All,
                delivery: Delivery::Reliable,
                dimensions: self.sent_dimensions(),
            };
            self.send_to(audience, &message)?;
        }
        Ok(number)
    }

    /// `COM_Effectinfo_Enumerate`: adds DarkPlaces' effects, in its order, when the game has an
    /// `effectinfo.txt` (FTEBI-30.8).
    fn add_darkplaces_effects(&mut self) -> Result<(), RunError> {
        let Some(file) = (self.server.files)(EFFECT_FILE) else {
            return Ok(());
        };
        for name in DARKPLACES_EFFECTS.into_iter().map(str::as_bytes) {
            self.particle_number(name)?;
        }
        for name in effects_of(&file) {
            self.particle_number(name)?;
        }
        Ok(())
    }
}

fn precache_message(number: u16, name: &[u8]) -> Vec<u8> {
    let mut message = vec![SVC_PRECACHE];
    message.extend_from_slice(&number.to_le_bytes());
    message.extend_from_slice(name);
    message.push(0);
    message
}

/// A name that says nothing: it is empty, or starts with a blank.
fn is_blank(name: &[u8]) -> bool {
    name.first().is_none_or(|first| *first <= b' ')
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the lists.
    pub(super) fn precache(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::PrecacheFile => self.precache_file(),
            Function::PrecacheSound => self.precache_sound(),
            Function::PrecacheModel => self.precache_model(),
            Function::H2precachePuzzleModel => self.precache_puzzle_model(),
            Function::PrecacheVwepModel => self.precache_vwep_model(),
            Function::Getsoundindex => self.index(Precache::Sound),
            Function::Getmodelindex => self.index(Precache::Model),
            Function::Soundnameforindex => self.name_at(Precache::Sound),
            Function::Modelnameforindex => self.name_at(Precache::Model),
            Function::SvParticleeffectnum => self.particleeffectnum(),
            _ => return None,
        })
    }

    fn give_number(&mut self, number: usize) -> Result<(), RunError> {
        let number = u16::try_from(number).unwrap_or(0);
        self.read(|call| call.call().return_float(number.into()))
    }

    /// Gives the program its parameter back.
    pub(super) fn give_name(&mut self) -> Result<(), RunError> {
        self.read(|call| {
            let mut call = call.call();
            let name = call.int(0)?;
            call.return_int(name)
        })
    }

    /// `PF_precache_file`.
    fn precache_file(&mut self) -> Result<(), RunError> {
        self.text(0)?;
        self.give_name()
    }

    /// `PF_precache_sound` (FTEBI-30.2).
    fn precache_sound(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let number = self.sound_index(&name, Missing::Added)?;
        if self.world().is_on("dpcompat_precachesoundhack") {
            self.give_number(number)
        } else {
            self.give_name()
        }
    }

    /// `PF_precache_model` (FTEBI-30.3).
    fn precache_model(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        self.model_index(&name, Missing::Added)?;
        self.give_name()
    }

    /// `PF_h2precache_puzzle_model`.
    fn precache_puzzle_model(&mut self) -> Result<(), RunError> {
        let name = puzzle_model(&self.text(0)?);
        self.model_index(&name, Missing::Added)?;
        Ok(())
    }

    /// `PF_getsoundindex` and `PF_getmodelindex` (FTEBI-30.4).
    fn index(&mut self, kind: Precache) -> Result<(), RunError> {
        let name = self.text(0)?;
        let only_asks = self.optional(1)?.is_some_and(|asks| asks != 0.0);
        let missing = if only_asks {
            Missing::Left
        } else {
            Missing::Added
        };
        let number = match kind {
            Precache::Sound => self.sound_index(&name, missing)?,
            Precache::Model => self.model_index(&name, missing)?,
        };
        self.give_number(number)
    }

    /// `PF_soundnameforindex` and `PF_modelnameforindex` (FTEBI-30.5).
    fn name_at(&mut self, kind: Precache) -> Result<(), RunError> {
        let names = self.server.builtins.engine().precache_names(kind);
        let names = names.to_vec();
        let number = usize::try_from(self.int_of(0)?).ok();
        // Number 0 is no name.
        let name = number
            .filter(|number| *number > 0)
            .and_then(|number| names.into_iter().nth(number));
        self.read(|call| match name {
            Some(name) => call.call().return_string(name.into_bytes()),
            None => call.call().return_int(0),
        })
    }

    /// `PF_precache_sound_Internal` (FTEBI-30.2).
    fn sound_index(&mut self, name: &[u8], missing: Missing) -> Result<usize, RunError> {
        if is_blank(name) {
            if !name.is_empty() {
                self.refuse("PF_precache_sound: Bad string")?;
            }
            return Ok(0);
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let engine = self.server.builtins.engine_mut();
        if let Some(number) = engine.precache_index(Precache::Sound, &text) {
            return Ok(number);
        }
        if missing == Missing::Left {
            return Ok(0);
        }
        if engine.precache(Precache::Sound, &text).is_err() {
            self.refuse("PF_precache_sound: overflow")?;
            return Ok(0);
        }
        self.added(Precache::Sound, &text)
    }

    /// `PF_precache_model_Internal` (FTEBI-30.3).
    fn model_index(&mut self, name: &[u8], missing: Missing) -> Result<usize, RunError> {
        let mut world = self.world();
        if is_blank(name) {
            world.con_dprintf(b"precache_model: empty string\n")?;
            return Ok(0);
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let engine = world.server.builtins.engine();
        if let Some(number) = engine.precache_index(Precache::Model, &text) {
            return Ok(number);
        }
        if name.len() >= LONG_NAME {
            self.refuse("Precache name too long")?;
            return Ok(0);
        }
        if missing == Missing::Left {
            return Ok(0);
        }
        if world.add_model(&text).is_none() {
            self.refuse("PF_precache_model: overflow")?;
            return Ok(0);
        }
        self.added(Precache::Model, &text)
    }

    /// The number of the name just added to list `kind`, which the clients are told of.
    fn added(&mut self, kind: Precache, name: &str) -> Result<usize, RunError> {
        let mut world = self.world();
        let engine = world.server.builtins.engine();
        let number = engine.precache_index(kind, name).unwrap_or(0);
        if engine.server_active {
            let what = match kind {
                Precache::Sound => "sound",
                Precache::Model => "model",
            };
            world.con_dprintf(format!("Delayed {what} precache: {name}\n").as_bytes())?;
            world.tell_of_precache(kind, name)?;
        }
        Ok(number)
    }

    /// `PF_precache_vwep_model` (FTEBI-30.6).
    fn precache_vwep_model(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let is_bad = |byte: &u8| matches!(byte, b'"' | b';' | b'\t' | b'\n');
        let is_loading = !self.server.builtins.engine().server_active;
        let vweps = &mut self.server.fteqw.vweps;
        let known = vweps.iter().position(|vwep| *vwep == name);
        let complaint: &[u8] = if name.is_empty() || name.iter().any(is_bad) {
            b"PF_precache_vwep_model: bad string\n"
        } else if let Some(number) = known {
            return self.give_number(number);
        } else if vweps.len() >= MOST_VWEPS {
            b"PF_precache_vwep_model: overflow\n"
        } else if is_loading {
            // The program gets no number the first time.
            vweps.push(name);
            return Ok(());
        } else {
            b"PF_precache_vwep_model: not spawn-time\n"
        };
        self.world().con_printf(complaint)?;
        self.give_number(0)
    }

    /// `PF_sv_particleeffectnum` (FTEBI-30.7).
    fn particleeffectnum(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        if is_blank(&name) {
            return self.give_number(0);
        }
        let mut world = self.world();
        let is_first = world.server.fteqw.particles.is_empty();
        if is_first && (world.is_on("sv_listen_dp") || name.starts_with(FROM_EFFECT_FILE)) {
            world.add_darkplaces_effects()?;
        }
        let number = world.particle_number(&name)?;
        if number == 0 {
            self.refuse("PF_precache_particles: overflow")?;
        }
        self.give_number(number)
    }
}

#[cfg(test)]
mod tests {
    use super::effects_of;

    // spec FTEBI-30.8: each line that starts with `effect` names one
    #[test]
    fn a_line_of_the_file_names_an_effect() {
        let file = b"effect TE_ONE\ncount 3\n\n  effect\tTWO \r\neffect\n//effect three\n";
        let names: Vec<&[u8]> = effects_of(file).collect();
        assert_eq!(names, [b"TE_ONE".as_slice(), b"TWO"]);
    }
}
