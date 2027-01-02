// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_ModelIndex
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SV_BadField, SV_ParticlePrecache_Add, PF_sv_particleeffectnum, PF_precache_sound_Internal, PF_precache_sound, PF_getsoundindex, PF_soundnameforindex, PF_precache_model_Internal, PF_precache_model, PF_h2precache_puzzle_model, PF_getmodelindex, PF_modelnameforindex, PF_precache_vwep_model
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_Effectinfo_Enumerate

//! The lists of the models, sounds and effects that a level uses (FTEBI-30), and the names that are
//! added to them after it has started (FTEBI-23).

use qc_builtins::BaseBuiltins;
use qc_builtins::engine_state::Precache;
use qc_builtins::fte::{FteError, Function, MapKey, MapWord};
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

use super::waiting::Subject;
use crate::builtins::{PARM0, PARM1};
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// `MAX_QPATH-1`: the length from which a model's name is too long.
const LONG_NAME: usize = 127;
/// `MAX_SSPARTICLESPRE`, number 0 included, which is no effect's.
pub(super) const EFFECTS: usize = 1024;
/// `MAX_VWEP_MODELS`.
const WEAPON_MODELS: usize = 32;
const EFFECT_FILE: &str = "effectinfo.txt";
/// What starts the name of an effect that DarkPlaces' `effectinfo.txt` has.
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

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about the lists.
    pub(super) fn name_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::PrecacheSound => self.precache_sound(),
            Function::PrecacheModel => self.precache_model(),
            Function::H2precachePuzzleModel => self.precache_puzzle_model(),
            Function::PrecacheVwepModel => self.precache_vwep_model(),
            Function::Getsoundindex => self.number_for_name(Precache::Sound),
            Function::Getmodelindex => self.number_for_name(Precache::Model),
            Function::Soundnameforindex => self.name_for_number(Precache::Sound),
            Function::Modelnameforindex => self.name_for_number(Precache::Model),
            Function::SvParticleeffectnum => self.particleeffectnum(),
            _ => return None,
        })
    }

    fn return_number(&mut self, number: usize) -> Result<(), RunError> {
        self.set_return(u16::try_from(number).unwrap_or(0).into())
    }

    /// `PF_precache_sound` (FTEBI-30.2).
    fn precache_sound(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        let number = self.sound_number(&name, Missing::Added)?;
        if self.is_on("dpcompat_precachesoundhack") {
            self.return_number(number)
        } else {
            self.set_return_int(self.vm.parm_raw(PARM0))
        }
    }

    /// `PF_precache_model` (FTEBI-30.3).
    fn precache_model(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        self.model_number(&name, Missing::Added)?;
        self.set_return_int(self.vm.parm_raw(PARM0))
    }

    /// `PF_h2precache_puzzle_model`.
    fn precache_puzzle_model(&mut self) -> Result<(), RunError> {
        let name = puzzle_model(&self.parm_text(PARM0));
        self.model_number(&name, Missing::Added)?;
        Ok(())
    }

    /// `PF_getsoundindex` and `PF_getmodelindex` (FTEBI-30.4).
    fn number_for_name(&mut self, kind: Precache) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        let only_asks = self.argc() > 1 && self.vm.parm_float(PARM1) != 0.0;
        let missing = if only_asks {
            Missing::Left
        } else {
            Missing::Added
        };
        let number = match kind {
            Precache::Sound => self.sound_number(&name, missing)?,
            Precache::Model => self.model_number(&name, missing)?,
        };
        self.return_number(number)
    }

    /// `PF_soundnameforindex` and `PF_modelnameforindex` (FTEBI-30.5).
    fn name_for_number(&mut self, kind: Precache) -> Result<(), RunError> {
        let number = usize::try_from(float_to_int(self.vm.parm_float(PARM0))).ok();
        let names = self.server.builtins.engine().precache_names(kind);
        // Number 0 has the null string, and not an empty name.
        let name = number
            .filter(|number| *number > 0)
            .and_then(|number| names.get(number))
            .map(|name| name.as_bytes().to_vec());
        self.return_text(name)
    }

    /// `PF_precache_sound_Internal` (FTEBI-30.2).
    fn sound_number(&mut self, name: &[u8], missing: Missing) -> Result<usize, RunError> {
        if BaseBuiltins::bad_precache_string(name) {
            if !name.is_empty() {
                self.refuse(FteError::Refused("PF_precache_sound: Bad string"))?;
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
            self.refuse(FteError::Refused("PF_precache_sound: overflow"))?;
            return Ok(0);
        }
        self.tell_of_name(Precache::Sound, &text)
    }

    /// `PF_precache_model_Internal` (FTEBI-30.3).
    fn model_number(&mut self, name: &[u8], missing: Missing) -> Result<usize, RunError> {
        if BaseBuiltins::bad_precache_string(name) {
            self.con_dprintf(b"precache_model: empty string\n")?;
            return Ok(0);
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let engine = self.server.builtins.engine();
        if let Some(number) = engine.precache_index(Precache::Model, &text) {
            return Ok(number);
        }
        if name.len() >= LONG_NAME {
            self.refuse(FteError::Refused("Precache name too long"))?;
            return Ok(0);
        }
        if missing == Missing::Left {
            return Ok(0);
        }
        if self.add_model(&text).is_none() {
            self.refuse(FteError::Refused("PF_precache_model: overflow"))?;
            return Ok(0);
        }
        self.tell_of_name(Precache::Model, &text)
    }

    /// Adds the model `name` to the list and loads it, and gives its number; `None` when the list is
    /// full.
    pub(super) fn add_model(&mut self, name: &str) -> Option<usize> {
        let game = self.game();
        let engine = self.server.builtins.engine_mut();
        engine.precache(Precache::Model, name).ok()?;
        let number = engine.precache_index(Precache::Model, name)?;
        self.server.loaded(number, name, game);
        Some(number)
    }

    /// `SV_ModelIndex` for a name that is not in the list (FTEBI-23.2): the model's number, or the
    /// length of the list when that is full.
    pub(in crate::messages) fn late_model_number(&mut self, name: &str) -> Result<i32, RunError> {
        let number = match self.add_model(name) {
            Some(number) => {
                let warning = format!("WARNING: SV_ModelIndex: model {name} not precached\n");
                self.con_dprintf(warning.as_bytes())?;
                self.tell_all_of(&Subject::Model(number));
                number
            }
            None => {
                let engine = self.server.builtins.engine();
                engine.precache_names(Precache::Model).len()
            }
        };
        Ok(i32::try_from(number).unwrap_or(0))
    }

    /// The number of the name just added to list `kind`, which the clients are told of.
    pub(super) fn tell_of_name(&mut self, kind: Precache, name: &str) -> Result<usize, RunError> {
        let engine = self.server.builtins.engine();
        let number = engine.precache_index(kind, name).unwrap_or(0);
        // One that comes in later reads it in the lists.
        if engine.server_active {
            let (what, subject) = match kind {
                Precache::Sound => ("sound", Subject::Sound(number)),
                Precache::Model => ("model", Subject::Model(number)),
            };
            self.tell_all_of(&subject);
            self.con_dprintf(format!("Delayed {what} precache: {name}\n").as_bytes())?;
        }
        Ok(number)
    }

    /// `PF_precache_vwep_model` (FTEBI-30.6).
    fn precache_vwep_model(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        let is_bad = |byte: &u8| matches!(byte, b'"' | b';' | b'\t' | b'\n');
        let is_loading = !self.server.builtins.engine().server_active;
        let models = &mut self.server.fte.weapon_models;
        let known = models.iter().position(|model| *model == name);
        let complaint: &[u8] = if name.is_empty() || name.iter().any(is_bad) {
            b"PF_precache_vwep_model: bad string\n"
        } else if let Some(number) = known {
            return self.return_number(number);
        } else if models.len() >= WEAPON_MODELS {
            b"PF_precache_vwep_model: overflow\n"
        } else if is_loading {
            // The program gets no number the first time.
            models.push(name);
            return Ok(());
        } else {
            b"PF_precache_vwep_model: not spawn-time\n"
        };
        self.con_printf(complaint)?;
        self.return_number(0)
    }

    /// `PF_sv_particleeffectnum` (FTEBI-30.7).
    fn particleeffectnum(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        if BaseBuiltins::bad_precache_string(&name) {
            return self.return_number(0);
        }
        let is_first = self.server.fte.effects.is_empty();
        if is_first && (self.is_on("sv_listen_dp") || name.starts_with(FROM_EFFECT_FILE)) {
            self.add_darkplaces_effects()?;
        }
        match self.effect_number(&name)? {
            Some(number) => self.return_number(number),
            None => self.refuse(FteError::Refused("PF_precache_particles: overflow")),
        }
    }

    /// `COM_Effectinfo_Enumerate`: adds DarkPlaces' effects, in its order, when the game has an
    /// `effectinfo.txt` (FTEBI-30.8).
    fn add_darkplaces_effects(&mut self) -> Result<(), RunError> {
        let Some(file) = (self.server.files)(EFFECT_FILE) else {
            return Ok(());
        };
        let names = DARKPLACES_EFFECTS.into_iter().map(str::as_bytes);
        for name in names.chain(effects_of(&file)) {
            self.effect_number(name)?;
        }
        Ok(())
    }

    /// The words of `text`, as FTE's console cuts a text into words.
    pub(super) fn words_in(&self, text: &[u8]) -> Vec<Vec<u8>> {
        let engine = self.server.builtins.engine();
        let mut at = 0;
        core::iter::from_fn(|| {
            let (word, next) = engine.console_word(text, at)?;
            at = next;
            Some(word)
        })
        .filter(|word| word != b"\n")
        .collect()
    }

    /// The place that the first three words of `text` are.
    fn place_in(&self, text: &[u8]) -> Vec3 {
        let words = self.words_in(text);
        Vec3::from([0, 1, 2].map(|n| words.get(n).map_or(0.0, |word| c_atof(word))))
    }

    /// `SV_BadField`: takes what the texts of entities name that is the server's (FTEBI-49.5).
    pub(crate) fn take_map_words(&mut self) -> Result<(), RunError> {
        let words = core::mem::take(&mut self.server.builtins.engine_mut().fte.map_words);
        for MapWord { entity, key, text } in words {
            let field = match key {
                MapKey::Music(key) => {
                    self.server.messages.hexen2.music.set(key, &text);
                    continue;
                }
                MapKey::SkyRoom => {
                    self.server.fte.sky_room = Some(self.place_in(&text));
                    continue;
                }
                MapKey::TrailEffect => "traileffectnum",
                MapKey::EmitEffect => "emiteffectnum",
            };
            let number = self.effect_number(&text)?.unwrap_or(0);
            let number = f32::from(u16::try_from(number).unwrap_or(0));
            self.set_progs_field(entity.index(), field, Slot::from_f32(number));
        }
        Ok(())
    }

    /// `SV_ParticlePrecache_Add`: the number of an effect, which is added to the list when it is not
    /// there; `None` when that is full (FTEBI-30.7).
    fn effect_number(&mut self, name: &[u8]) -> Result<Option<usize>, RunError> {
        let effects = &mut self.server.fte.effects;
        if let Some(at) = effects.iter().position(|effect| effect == name) {
            return Ok(Some(at.saturating_add(1)));
        }
        let number = effects.len().saturating_add(1);
        if number >= EFFECTS {
            return Ok(None);
        }
        effects.push(name.to_vec());
        if self.server.builtins.engine().server_active {
            self.tell_all_of(&Subject::Effect(number));
            self.con_dprintf(&[b"Delayed particle precache: ", name, b"\n"].concat())?;
        }
        Ok(Some(number))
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
