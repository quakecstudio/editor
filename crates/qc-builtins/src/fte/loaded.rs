// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_ProgsAdded, PR_FoundAutoCvarGlobal, PR_FoundDoTranslateGlobal, PR_AutoCvar, PR_AutoCvarApply
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_Get2

//! What the engine does with a program's globals once it is loaded, by how their names start: those
//! that hold a setting, and those with a text for the player's language (FTEBI-51).

use std::borrow::Cow;

use qc_progs::{Def, Progs};
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::convert::{double_to_float, float_to_int};
use qc_vm::{InProgram, Machine, ProgramNumber};
use qs_bytes::atof::atof;
use qs_bytes::unicode::Encoding;

use super::parse::{Escapes, Words};
use super::settings::{REFUSED, second_name};
use super::translation::Translations;
use super::value::{FteType, Value};
use crate::engine_state::{Access, EngineState};
use crate::math::q_atof;
use crate::printf::convert::general;
use crate::userinfo::atoi;

/// How the name of a global that holds a setting starts.
const SETTING: &[u8] = b"autocvar_";
/// How the name of a global with a text to translate starts.
const TRANSLATED: &[u8] = b"dotranslate_";

/// `CVAR_TELLGAMECODE`: the settings that a program's globals hold, each with the text that they
/// have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeldSettings {
    settings: Vec<(String, String)>,
    /// How many times any setting had been set when these were read.
    sets: u64,
}

/// The globals of a program whose names start with `prefix`, with the rest of their names.
fn prefixed(
    machine: &Machine,
    progs: &Progs<'_>,
    number: ProgramNumber,
    prefix: &[u8],
) -> Vec<(Vec<u8>, Def)> {
    // The first one is no global's.
    let defs = machine.global_defs(progs, number).into_iter().skip(1);
    defs.filter_map(|def| {
        let name = machine.string(progs, def.s_name)?;
        Some((name.strip_prefix(prefix)?.to_vec(), def))
    })
    .collect()
}

/// The slots of the global `def`.
fn read(machine: &Machine, def: Def) -> Value {
    let slots = (def.ofs..).take(FteType::of(def).slots()).map(|slot| {
        let slot = i32::try_from(slot).unwrap_or(-1);
        machine.global(slot).unwrap_or(Slot::ZERO)
    });
    Value::new(&slots.collect::<Vec<Slot>>())
}

fn write(machine: &mut Machine, def: Def, value: Value) {
    for (slot, value) in (def.ofs..).zip(value.slots(FteType::of(def))) {
        // The loader checks where a global is.
        let _written = machine.set_global(i32::try_from(slot).unwrap_or(-1), *value);
    }
}

impl EngineState {
    /// `PR_ProgsAdded`: program `number`, from the file `name`, has been loaded into `machine`,
    /// whose first program is `progs`.
    pub fn program_loaded(
        &mut self,
        machine: &mut Machine,
        progs: &Progs<'_>,
        number: ProgramNumber,
        name: &str,
    ) {
        if number == ProgramNumber::FIRST {
            self.fte.held = HeldSettings::default();
        }
        self.translate(machine, progs, number, name);
        for (name, def) in prefixed(machine, progs, number, SETTING) {
            self.found_setting(machine, progs, &name, def);
        }
    }

    /// Puts the texts of the player's language in the globals for them (FTEBI-51.4).
    fn translate(
        &mut self,
        machine: &mut Machine,
        progs: &Progs<'_>,
        number: ProgramNumber,
        name: &str,
    ) {
        let globals = prefixed(machine, progs, number, TRANSLATED);
        if globals.is_empty() {
            return;
        }
        let encoding = self.cvars.value("com_parseutf8").unwrap_or(0.0);
        let encoding = Encoding::from_setting(float_to_int(encoding));
        let mut texts = Translations::default();
        for module in [name, "common"] {
            if let Some(file) = self.translation_file(module) {
                texts.read(&file, encoding);
            }
        }
        for (_, def) in globals {
            match FteType::of(def) {
                FteType::String => {}
                _ => continue,
            }
            let text = machine.string(progs, read(machine, def).int());
            let text = text.map_or_default(Cow::into_owned);
            if let Some(translated) = texts.of(&text) {
                let string = self.strings.set_temp(translated.to_vec());
                write(machine, def, Value::of_int(string));
            }
        }
    }

    /// The translations of `module` in the player's language: for `de_AT` those for `de_AT`, for
    /// `de`, or the default ones, the first that there are.
    fn translation_file(&self, module: &str) -> Option<Vec<u8>> {
        let language = self.cvars.text("lang").unwrap_or_default();
        let language = language.replace('-', "_");
        let wider = language.split('_').next().unwrap_or_default();
        let system = self.host.system();
        // Only the first `_` cuts a part off, and with it all that is after.
        [&*language, wider, "default"]
            .into_iter()
            .filter(|language| !language.is_empty())
            .find_map(|language| system.read(format!("{module}.{language}.po").as_bytes()))
    }

    /// `PR_FoundAutoCvarGlobal`: the global `def` holds the setting `name`, which is made with the
    /// global's own value when there is none (FTEBI-51.1).
    fn found_setting(&mut self, machine: &mut Machine, progs: &Progs<'_>, name: &[u8], def: Def) {
        let value = read(machine, def);
        let text = match FteType::of(def) {
            // The vector does this for its parts.
            FteType::Float if matches!(name, [.., b'_', b'x'..=b'z']) => return,
            FteType::Float => general(f64::from(value.float())).into_bytes(),
            FteType::Integer => value.int().to_string().into_bytes(),
            FteType::Vector => {
                let parts = value.slots(FteType::Vector).iter();
                let parts = parts.map(|part| general(f64::from(part.as_f32())));
                parts.collect::<Vec<String>>().join(" ").into_bytes()
            }
            FteType::String => {
                let text = machine.string(progs, value.int());
                let text = text.map_or_default(Cow::into_owned);
                write(machine, def, Value::default());
                text
            }
            _ => return,
        };
        let name = String::from_utf8_lossy(name);
        if self.cvars.setting(&name).is_none() {
            if name.is_empty() || name.bytes().any(|byte| REFUSED.contains(&byte)) {
                return;
            }
            let text = String::from_utf8_lossy(&text);
            self.cvars.create_for_game(&name, &text, Access::Open);
        }
        let Some(setting) = self.cvars.setting(&name).cloned() else {
            return;
        };
        if setting.is_hidden() {
            return;
        }
        self.hold(machine, def, setting.text());
        let held = &mut self.fte.held.settings;
        if !held.iter().any(|(name, _)| name == setting.name()) {
            held.push((setting.name().to_owned(), setting.text().to_owned()));
        }
    }

    /// `PR_AutoCvarApply`: the global `def` has the value of a setting of the text `text`
    /// (FTEBI-51.2).
    fn hold(&mut self, machine: &mut Machine, def: Def, text: &str) {
        let etype = FteType::of(def);
        let value = match etype {
            FteType::Float => Value::new(&[Slot::from_f32(q_atof(text))]),
            FteType::Integer => Value::of_int(atoi(text.as_bytes())),
            FteType::String if text.is_empty() => Value::default(),
            FteType::String => Value::of_int(self.strings.set_temp(text.as_bytes().to_vec())),
            FteType::Vector => {
                let mut at = 0;
                let parts = [(); PROGS_VECTOR_SLOTS].map(|()| {
                    let word = Words::Console.next(text.as_bytes(), at, Escapes::None);
                    let (word, end) = word.unwrap_or((Vec::new(), text.len()));
                    at = end;
                    Slot::from_f32(double_to_float(atof(&word)))
                });
                Value::new(&parts)
            }
            _ => return,
        };
        write(machine, def, value);
    }

    /// `PR_AutoCvar`: gives the globals of every program the settings that have changed since the
    /// last time (FTEBI-51.3).
    pub fn follow_settings(&mut self, machine: &mut Machine, progs: &Progs<'_>) {
        let sets = self.cvars.all_sets();
        if self.fte.held.sets == sets || self.fte.held.settings.is_empty() {
            return;
        }
        self.fte.held.sets = sets;
        let mut changed = Vec::new();
        for (name, held) in &mut self.fte.held.settings {
            let text = self.cvars.text(name).unwrap_or_default();
            if text != held {
                text.clone_into(held);
                changed.push((name.clone(), text.to_owned()));
            }
        }
        let added = machine.added_programs().map(|(number, _, _)| number);
        let programs: Vec<ProgramNumber> = core::iter::once(ProgramNumber::FIRST)
            .chain(added)
            .collect();
        for (name, text) in changed {
            for name in [Some(&*name), second_name(&name)].into_iter().flatten() {
                let global = [SETTING, name.as_bytes()].concat();
                for number in &programs {
                    let within = InProgram::Number(*number);
                    if let Some(def) = machine.find_global(progs, &global, within) {
                        self.hold(machine, def, &text);
                    }
                }
            }
        }
    }
}
