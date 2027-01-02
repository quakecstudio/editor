// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, AddProgs, PF_addprogs, Q_InitProgs, PR_SSQC_CheckHeaderCrc, PR_LoadGlabalStruct
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, version_number

//! The programs that run beside the first: those that the game's files and settings name, and those
//! that a program adds itself (FTEBI-52).

use qc_builtins::engine_state::MapOrigin;
use qc_builtins::fte::Function;
use qc_progs::{Game, PROGS_VERSION, Progs, ReadError, ReadOptions};
use qc_types::Slot;
use qc_vm::convert::float_to_int;
use qc_vm::{ErrorKind, FTE_MAX_PROGS, FieldRoom, InProgram, NewProgram, ProgramNumber, RunError};

use super::ServerCall;
use crate::builtins::PARM0;

/// `version_number()`: version 1.7, as a program is told it.
const ENGINE_VERSION: f32 = 10700.0;
/// `MAX_QPATH`: a name as long as this has no room.
const LONGEST_NAME: usize = 128;
/// `MAXADDONS`: the settings `addon0` and on, each with the name of a program.
const ADDONS: usize = 16;
/// The file that lists programs, and the buffer that it is read to.
const MOD_LIST: &str = "mod.gam";
const MOD_GAM: usize = 2048;
/// How much of `mod.gam` is passed over from where the list's name starts: the length of
/// `extraqwprogs=`, also for the shorter `extraprogs=`.
const LIST_STARTS: usize = 13;
/// A control character ends the list.
const PRINTABLE: core::ops::RangeInclusive<u8> = b' '..=0x7f;
/// The globals that `PR_LoadGlabalStruct` gives every program of the server's, by the first one's
/// slots.
const SHARED: [&[u8]; 3] = [b"self", b"other", b"time"];
/// What `addprogs` gives when there is no program.
const NO_PROGRAM: f32 = -1.0;
/// The program that every level has beside the first, and the one that a level of Half-Life has.
const FTE_ADDS: &str = "fteadd.dat";
const HALF_LIFE: &str = "hlbsp.dat";

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is the one that adds a program.
    pub(crate) fn program_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Addprogs => self.addprogs(),
            _ => return None,
        })
    }

    /// `PF_addprogs` (FTEBI-52.1).
    fn addprogs(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        let number = if name.is_empty() {
            None
        } else {
            self.add_once(&String::from_utf8_lossy(&name))?
        };
        self.set_return(number.map_or(NO_PROGRAM, ProgramNumber::as_f32))
    }

    /// The number of the program that was loaded from the file `name`.
    fn loaded_as(&self, name: &str) -> Option<ProgramNumber> {
        if self.server.builtins.engine().fte.program == name {
            return Some(ProgramNumber::FIRST);
        }
        let mut added = self.vm.machine_view().added_programs();
        let found = added.find(|(_, other, _)| *other == name);
        found.map(|(number, _, _)| number)
    }

    /// `PR_LoadProgs` and `PR_ProgsAdded`: adds the program in the file `name`. `None` when it
    /// cannot be added, which the console says why.
    fn load_program(&mut self, name: &str) -> Result<Option<ProgramNumber>, RunError> {
        let Some(bytes) = (self.server.files)(name) else {
            return Ok(None);
        };
        let added = match Progs::read_with(&bytes, ReadOptions::UNCHECKED) {
            Ok(added) => added,
            Err(error) => {
                self.con_printf(&unreadable(name, &error))?;
                return Ok(None);
            }
        };
        if !self.accepts(name, added.header().crc)? {
            return Ok(None);
        }
        let new = NewProgram {
            name,
            progs: &added,
            room: self.server.fte.field_room,
        };
        let engine = self.server.builtins.engine_mut();
        let (machine, progs) = self.vm.program();
        let mut numbers = engine.fte_numbers.take();
        let done = machine.add_program(progs, new, |name| numbers.as_mut()?.map_named(name).ok());
        engine.fte_numbers = numbers;
        match done {
            Ok(added) => {
                engine.program_loaded(machine, progs, added.number, name);
                for warning in added.warnings {
                    self.con_printf(&warning)?;
                }
                Ok(Some(added.number))
            }
            Err(error) if error.stops_the_game() => Err(self.end_game(error.to_string())),
            Err(error) => {
                self.con_printf(error.to_string().as_bytes())?;
                Ok(None)
            }
        }
    }

    fn end_game(&self, message: String) -> RunError {
        self.vm.run_error(ErrorKind::Fatal { message })
    }

    /// `PR_SSQC_CheckHeaderCrc`: whether a program with the header CRC `crc` is for this game
    /// (FTEBI-52.4).
    fn accepts(&mut self, name: &str, crc: i32) -> Result<bool, RunError> {
        let is_fit = crc == 0 || self.game().definitions_of(crc).is_some();
        if !is_fit {
            let message =
                format!("Unable to load \"{name}\" due to mismatched gametype/progdefs\n");
            self.con_printf(message.as_bytes())?;
        }
        Ok(is_fit)
    }

    /// `AddProgs`: the program in the file `name`, which is added when it has not been yet
    /// (FTEBI-52.2).
    fn add_once(&mut self, name: &str) -> Result<Option<ProgramNumber>, RunError> {
        if name.len() >= LONGEST_NAME {
            return Ok(None);
        }
        if let Some(number) = self.loaded_as(name) {
            return Ok(Some(number));
        }
        if self.vm.machine_view().programs().len() >= FTE_MAX_PROGS {
            return Ok(None);
        }
        let Some(number) = self.load_program(name)? else {
            self.con_printf(format!("Failed to load {name}\n").as_bytes())?;
            return Ok(None);
        };
        self.con_dprintf(format!("Loaded progs {name}\n").as_bytes())?;
        self.tell_version(number)?;
        Ok(Some(number))
    }

    /// Calls program `number`'s function `name` with one parameter; whether it has one.
    fn call_own(
        &mut self,
        number: ProgramNumber,
        name: &[u8],
        parm: f32,
    ) -> Result<bool, RunError> {
        let (machine, progs) = (self.vm.machine_view(), self.vm.progs());
        let function = machine.find_function(progs, name, InProgram::Number(number));
        let Some(function) = function else {
            return Ok(false);
        };
        self.vm.set_parm(PARM0, Slot::from_f32(parm));
        self.run(function)?;
        Ok(true)
    }

    /// Tells program `number` the engine's version, and asks for its own (FTEBI-52.5).
    fn tell_version(&mut self, number: ProgramNumber) -> Result<(), RunError> {
        if self.call_own(number, b"VersionChat", ENGINE_VERSION)? {
            let version = self.returned();
            if version < 0.0 {
                let message = "PR_LoadProgs: progs.dat is not compatible with EXE version";
                return Err(self.end_game(message.to_owned()));
            }
            let ours = float_to_int(ENGINE_VERSION);
            if float_to_int(version) != ours {
                let message = format!(
                    "Warning: Progs may not be fully compatible\n ({version:4.2} != {ours})\n"
                );
                self.con_dprintf(message.as_bytes())?;
            }
        }
        self.call_own(number, b"FTE_init", ENGINE_VERSION)
            .map(|_| ())
    }

    /// The end of `Q_InitProgs`, once the first program is there: the programs that the game's
    /// files and settings name, and each one's `init` (FTEBI-52.6).
    pub(crate) fn start_programs(&mut self) -> Result<(), RunError> {
        self.server.fte.field_room = FieldRoom::Open;
        let (machine, progs) = self.vm.program();
        for name in SHARED {
            if let Some(def) = progs.ed_find_global(name) {
                machine.share_global(&def);
            }
        }
        self.tell_version(ProgramNumber::FIRST)?;

        let mut last = ProgramNumber::FIRST;
        for name in self.listed_programs() {
            self.add_beside(&name, &mut last)?;
        }
        if (self.server.files)(FTE_ADDS).is_some()
            && let Some(number) = self.add_once(FTE_ADDS)?
        {
            self.init_program(number, &mut last)?;
        }
        let of_map = match self.server.builtins.engine().map_origin {
            MapOrigin::HalfLife if (self.server.files)(HALF_LIFE).is_some() => {
                self.add_once(HALF_LIFE)?
            }
            MapOrigin::HalfLife | MapOrigin::Quake => Some(ProgramNumber::FIRST),
        };
        if let Some(number) = of_map {
            self.init_program(number, &mut last)?;
        }
        for addon in 0..ADDONS {
            let cvars = &self.server.builtins.engine().cvars;
            let name = cvars.text(&format!("addon{addon}")).unwrap_or_default();
            if !name.is_empty() {
                let name = name.to_owned();
                self.add_beside(&name, &mut last)?;
            }
        }
        self.server.fte.field_room = FieldRoom::Full;
        Ok(())
    }

    /// Program `number`'s `init`, which is given the number of the program before it.
    fn init_program(
        &mut self,
        number: ProgramNumber,
        last: &mut ProgramNumber,
    ) -> Result<(), RunError> {
        self.call_own(number, b"init", last.as_f32())?;
        *last = number;
        Ok(())
    }

    /// Adds the program `name` when it is not there. The first program does so itself when it has
    /// the function `AddAddonProgs`.
    fn add_beside(&mut self, name: &str, last: &mut ProgramNumber) -> Result<(), RunError> {
        if self.loaded_as(name).is_some() {
            return Ok(());
        }
        let (machine, progs) = (self.vm.machine_view(), self.vm.progs());
        let first = InProgram::Number(ProgramNumber::FIRST);
        if let Some(function) = machine.find_function(progs, b"AddAddonProgs", first) {
            let strings = &mut self.server.builtins.engine_mut().strings;
            let name = strings.set_temp(name.as_bytes().to_vec());
            self.vm.set_parm(PARM0, Slot::from_i32(name));
            return self.run(function);
        }
        match self.add_once(name)? {
            Some(number) => self.init_program(number, last),
            None => Ok(()),
        }
    }

    /// The programs that `mod.gam` lists. Each name ends with a `;`.
    fn listed_programs(&self) -> Vec<String> {
        let key: &[u8] = match self.game() {
            Game::QuakeWorld => b"extraqwprogs=",
            Game::Quake | Game::Hexen2 => b"extraprogs=",
        };
        let Some(mut text) = (self.server.files)(MOD_LIST) else {
            return Vec::new();
        };
        text.truncate(MOD_GAM);
        let Some(at) = text.windows(key.len()).position(|part| part == key) else {
            return Vec::new();
        };
        let list = text.iter().skip(at.saturating_add(LIST_STARTS));
        let list: Vec<u8> = list
            .copied()
            .take_while(|byte| PRINTABLE.contains(byte))
            .collect();
        let mut names: Vec<String> = list
            .split(|byte| *byte == b';')
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect();
        // What is after the last `;` is no name.
        names.pop();
        names
    }
}

/// What FTE says of a file that is no program.
fn unreadable(name: &str, error: &ReadError) -> Vec<u8> {
    let message = match error {
        ReadError::WrongVersion { version } => {
            format!("{name} has wrong version number ({version} should be {PROGS_VERSION})\n")
        }
        error => format!("{name}: {error}\n"),
    };
    message.into_bytes()
}
