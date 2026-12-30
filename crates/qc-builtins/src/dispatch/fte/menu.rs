// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, RemapCvarNameFromDPToFTE, PF_menu_cvar, PF_menu_cvar_set, PF_menu_cvar_string, PF_nonfatalobjerror, PF_Remove_, PF_RemoveInstant, PF_CopyEntity, PF_menu_checkextension, PF_CL_precache_file, PF_menu_findchain, PF_menu_findchainfloat, PF_menu_findchainflags, PF_etof, PF_ftoe, PF_IsNotNull, PF_altstr_count, PF_altstr_prepare, PF_altstr_get, PF_altstr_set, PF_crash, PF_stackdump
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_StackTrace

//! The builtins that only a menu's program has, and those that it has in its own way (CSM-31).

use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::convert::{float_to_int, int_to_float};
use qc_vm::{ErrorKind, ProgramNumber};

use super::{Call, Outcome, called_name};
use crate::error::BuiltinError;
use crate::fte::extensions::Extension;
use crate::fte::{Fault, FteError, Function, ProgramKind};

/// `sizeof(outstr) - 1` of the builtins about lists in one text.
const LIST_TEXT: usize = 8191;

/// The names that DarkPlaces has for some of FTEQW's settings, and FTEQW's.
const DARKPLACES_SETTINGS: [(&str, &str); 8] = [
    ("vid_bitsperpixel", "vid_bpp"),
    ("_cl_playermodel", "model"),
    ("_cl_playerskin", "skin"),
    ("_cl_color", "topcolor"),
    ("_cl_name", "name"),
    ("v_hwgamma", "vid_hardwaregamma"),
    ("showfps", "show_fps"),
    ("sv_progs", "progs"),
];

/// `RemapCvarNameFromDPToFTE`.
fn of_fteqw(name: String) -> String {
    let mut known = DARKPLACES_SETTINGS.iter();
    match known.find(|(darkplaces, _)| name.eq_ignore_ascii_case(darkplaces)) {
        Some((_, fteqw)) => (*fteqw).to_owned(),
        None => name,
    }
}

/// Whether a trace of the functions that run shows what the innermost one holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Locals {
    Shown,
    Hidden,
}

/// Which entities a chain is made of.
enum Chained {
    /// Those whose field holds this text.
    Text(Vec<u8>),
    Float(f32),
    /// Those whose field has none of these bits.
    WithoutFlags(i32),
}

/// A list of texts in one text, each between two `'`. A `\` takes the next character as it is.
struct TextList<'t>(&'t [u8]);

impl TextList<'_> {
    /// `PF_altstr_count`: how many `'` there are.
    fn quotes(&self) -> usize {
        let mut count = 0_usize;
        let mut rest = self.0.iter();
        while let Some(byte) = rest.next() {
            match byte {
                b'\\' => drop(rest.next()),
                b'\'' => count = count.saturating_add(1),
                _ => {}
            }
        }
        count
    }

    /// Where text `number` starts: after its `'`. `None` when the list ends before.
    fn start_of(&self, number: i32) -> Option<usize> {
        let mut quotes = number.wrapping_mul(2).wrapping_add(1);
        let mut at = 0_usize;
        while quotes != 0 {
            match self.0.get(at)? {
                b'\\' => at = at.saturating_add(1),
                b'\'' => quotes = quotes.wrapping_sub(1),
                _ => {}
            }
            at = at.saturating_add(1);
        }
        Some(at)
    }

    /// `PF_altstr_get`: text `number`, empty when there is none.
    fn get(&self, number: i32) -> Vec<u8> {
        let mut out = Vec::new();
        let Some(start) = self.start_of(number) else {
            return out;
        };
        let mut rest = self.0.get(start..).unwrap_or_default().iter();
        while let Some(byte) = rest.next() {
            match byte {
                b'\'' => break,
                b'\\' => match rest.next() {
                    Some(escaped) => out.push(*escaped),
                    None => break,
                },
                byte => out.push(*byte),
            }
        }
        out.truncate(LIST_TEXT);
        out
    }

    /// `PF_altstr_set`: the list with `text` in place of text `number`. The `\` of the texts before
    /// that one are lost, as FTEQW loses them. A list that ends before gets `text` at its end.
    fn with(&self, number: i32, text: &[u8]) -> Vec<u8> {
        let mut quotes = number.wrapping_mul(2).wrapping_add(1);
        let mut out = Vec::new();
        let mut rest = self.0;
        while quotes != 0 {
            match rest {
                [b'\\', byte, after @ ..] => {
                    out.push(*byte);
                    rest = after;
                }
                [b'\\'] | [] => {
                    rest = &[];
                    break;
                }
                [byte, after @ ..] => {
                    if *byte == b'\'' {
                        quotes = quotes.wrapping_sub(1);
                    }
                    out.push(*byte);
                    rest = after;
                }
            }
        }
        out.extend_from_slice(text);
        rest = loop {
            rest = match rest {
                [b'\\', _, after @ ..] => after,
                [b'\\'] | [] => break &[],
                [b'\'', ..] => break rest,
                [_, after @ ..] => after,
            };
        };
        out.extend_from_slice(rest);
        out.truncate(LIST_TEXT);
        out
    }
}

/// `PF_altstr_prepare`: `text` with a `\` before each `'`.
fn prepared(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for byte in text {
        if *byte == b'\'' {
            out.push(b'\\');
        }
        out.push(*byte);
    }
    out.truncate(LIST_TEXT);
    out
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn menu_calls(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::MenuCheckextension => self.menu_checkextension(),
            Function::Nonfatalobjerror => self.nonfatal_objerror(),
            Function::MenuCvar => {
                let name = self.fteqws_setting();
                name.and_then(|name| self.cvar_value(&name))
            }
            Function::MenuCvarSet => self.menu_cvar_set(),
            Function::MenuCvarString => {
                let name = self.fteqws_setting();
                name.and_then(|name| {
                    self.text_of_setting(&name, |setting| Some(setting.text().to_owned()))
                })
            }
            Function::RemoveUnderscore => {
                let now = self.engine().entity_clock();
                self.remove_menus(now)
            }
            // The server's has the same name in FTEQW, and is another function.
            Function::RemoveInstant => match self.engine().fte.numbers.kind() {
                ProgramKind::Menu => self.remove_menus(0.0),
                ProgramKind::Server(_) | ProgramKind::Client => return None,
            },
            Function::CopyEntity => self.copy_menus(),
            Function::MenuFindchain => {
                let wanted = self.string(1).map(Chained::Text);
                self.menu_chain(wanted)
            }
            Function::MenuFindchainfloat => {
                let wanted = self.float(1).map(Chained::Float);
                self.menu_chain(wanted)
            }
            Function::MenuFindchainflags => {
                let wanted = self.whole(1).map(Chained::WithoutFlags);
                self.menu_chain(wanted)
            }
            Function::CLPrecacheFile => self.int(0).and_then(|name| self.return_int(name)),
            Function::Etof => {
                let entity = self.edict(0);
                entity.and_then(|entity| {
                    self.return_float(int_to_float(entity.to_i32().unwrap_or(0)))
                })
            }
            Function::Ftoe => self.ftoe(),
            Function::IsNotNull => {
                let string = self.int(0);
                string.and_then(|string| self.return_float(f32::from(u8::from(string != 0))))
            }
            Function::AltstrCount => self.string(0).and_then(|list| {
                let texts = TextList(&list).quotes() >> 1;
                self.return_float(int_to_float(i32::try_from(texts).unwrap_or(i32::MAX)))
            }),
            Function::AltstrPrepare => self
                .string(0)
                .and_then(|text| self.return_string(prepared(&text))),
            Function::AltstrGet => self.altstr_get(),
            Function::AltstrSet => self.altstr_set(),
            // FTEQW keeps no keys of players or servers for a menu.
            Function::CryptoGetkeyfp
            | Function::CryptoGetidfp
            | Function::CryptoGetidstatus
            | Function::CryptoGetencryptlevel
            | Function::CryptoGetmykeyfp
            | Function::CryptoGetmyidfp
            | Function::CryptoGetmyidstatus => self.return_int(0),
            Function::Crash => {
                let name = called_name(self.context);
                Err(BuiltinError::Fte(Fault::Run(FteError::Crash(name))))
            }
            Function::Stackdump => {
                self.stack_trace(Locals::Shown);
                Ok(())
            }
            _ => return None,
        })
    }

    /// `PF_menu_checkextension`: whether FTEQW knows the extension, whatever it needs.
    fn menu_checkextension(&mut self) -> Outcome {
        let name = self.string(0)?;
        let has = Extension::named(&name).is_some();
        self.return_float(f32::from(u8::from(has)))
    }

    /// The setting that parameter 0 names, by FTEQW's name of it.
    fn fteqws_setting(&mut self) -> Result<String, BuiltinError> {
        let name = self.string(0)?;
        Ok(of_fteqw(String::from_utf8_lossy(&name).into_owned()))
    }

    fn menu_cvar_set(&mut self) -> Outcome {
        let name = self.fteqws_setting()?;
        let value = self.string(1)?;
        self.store(&name, &String::from_utf8_lossy(&value))
    }

    /// `PF_nonfatalobjerror` (CSM-31.6).
    fn nonfatal_objerror(&mut self) -> Outcome {
        let message = self.var_string(0)?;
        let text = [b"======OBJECT ERROR======\n".as_slice(), &message, b"\n"].concat();
        self.stack_trace(Locals::Shown);
        let entity = self.self_entity();
        if entity != EdictNumber::WORLD {
            self.print_entity(entity);
            if self.setting("developer") != 0.0 {
                self.print(&text);
                self.stack_trace(Locals::Hidden);
                return Ok(());
            }
            let now = self.engine().entity_clock();
            self.free_menus(entity, now);
        }
        self.print(&text);
        Ok(())
    }

    /// `PF_Remove_` and `PF_RemoveInstant`: frees parameter 0, which counts as freed at `time`.
    fn remove_menus(&mut self, time: f64) -> Outcome {
        let entity = self.edict(0)?;
        if self.is_free(entity) {
            self.developer_print(b"Tried removing free entity\n");
            self.stack_trace(Locals::Hidden);
            return Ok(());
        }
        self.free_menus(entity, time);
        Ok(())
    }

    /// `ED_Free` in a menu, whose engine keeps nothing by its entities: the fields stay.
    fn free_menus(&mut self, entity: EdictNumber, time: f64) {
        self.context.machine().edicts_mut().free(entity, time);
        self.engine().fte.versions.next(entity);
    }

    /// `PF_CopyEntity`: the fields of parameter 0 in parameter 1.
    fn copy_menus(&mut self) -> Outcome {
        let (from, to) = (self.edict(0)?, self.edict(1)?);
        self.put_fields(from, to);
        Ok(())
    }

    /// `PF_menu_findchain` and the two like it (CSM-31.3). The entities are linked through the
    /// program's field `chain`, when it has one.
    fn menu_chain(&mut self, wanted: Result<Chained, BuiltinError>) -> Outcome {
        let wanted = wanted?;
        let Some(field) = self.field_parm(0)? else {
            return self.return_entity(EdictNumber::WORLD);
        };
        let mut chain = EdictNumber::WORLD;
        let mut at = EdictNumber::WORLD;
        while let Some(entity) = self.entity_after(at) {
            at = entity;
            let value = self.slot(entity, field);
            let is_found = match &wanted {
                Chained::Text(text) => value != Slot::ZERO && self.is_text(value.as_i32(), text),
                #[expect(
                    clippy::float_cmp,
                    reason = "spec CSM-31.3: findchainfloat finds the same number"
                )]
                Chained::Float(number) => value.as_f32() == *number,
                Chained::WithoutFlags(flags) => float_to_int(value.as_f32()) & flags == 0,
            };
            if is_found {
                let before = self.value_of(chain);
                self.set_named(entity, "chain", Slot::from_i32(before));
                chain = entity;
            }
        }
        self.return_entity(chain)
    }

    /// `PF_ftoe`: the entity of a number, the world for a number that none has.
    fn ftoe(&mut self) -> Outcome {
        let number = usize::try_from(self.whole(0)?).ok();
        let count = self.context.machine_view().edicts().num_edicts();
        let entity = number.filter(|number| *number < count);
        self.return_entity(entity.map_or(EdictNumber::WORLD, EdictNumber::new))
    }

    fn altstr_get(&mut self) -> Outcome {
        let list = self.string(0)?;
        let number = self.whole(1)?;
        self.return_string(TextList(&list).get(number))
    }

    fn altstr_set(&mut self) -> Outcome {
        let list = self.string(0)?;
        let number = self.whole(1)?;
        let text = self.string(2)?;
        self.return_string(TextList(&list).with(number, &text))
    }

    /// `PR_StackTrace`: prints the functions that run, the innermost first (CSM-31.7).
    fn stack_trace(&mut self, locals: Locals) {
        let stack = self.context.run_error(ErrorKind::Interrupted).trace;
        if stack.is_empty() {
            self.print(b"<NO STACK>\n");
            return;
        }
        let mut shown = None;
        for (depth, frame) in stack.iter().enumerate() {
            let number = ProgramNumber::of_function(frame.function);
            if shown.replace(number) != Some(number) {
                let name = self.program_name(number);
                self.developer_print(format!("<{name}>\n").as_bytes());
            }
            let (name, file) = (&frame.name, &frame.file);
            let line = if file.is_empty() {
                format!("unknown-file : {name}\n")
            } else {
                let (machine, progs) = self.context.program();
                let function = machine.function(progs, frame.function);
                let first = function.map_or(0, |function| function.first_statement);
                let at = frame.statement.saturating_sub(first);
                format!("{file:>12} : {name}+{at}\n")
            };
            self.print(line.as_bytes());
            if depth == 0 && locals == Locals::Shown {
                let lines = self.values().locals_shown(frame.function);
                for line in lines {
                    self.print(&line);
                }
            }
        }
    }

    /// The file that program `number` came from.
    fn program_name(&mut self, number: ProgramNumber) -> String {
        if number == ProgramNumber::FIRST {
            return self.engine().fte.program.clone();
        }
        let mut added = self.context.machine_view().added_programs();
        let named = added.find(|(other, _, _)| *other == number);
        named.map_or_default(|(_, name, _)| name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{LIST_TEXT, TextList, of_fteqw, prepared};

    // spec CSM-31.4: a list's texts are counted by their quotes, and a backslash hides one
    #[test]
    fn a_list_is_read_by_its_quotes() {
        let list = TextList(br"'one' 'it\'s two' 'three");
        assert_eq!(list.quotes(), 5);
        assert_eq!(list.get(0), b"one");
        assert_eq!(list.get(1), b"it's two");
        assert_eq!(list.get(2), b"three");
        assert_eq!(list.get(3), b"");
        assert_eq!(list.get(-1), b"");
        assert_eq!(TextList(br"'a\").get(0), b"a");
        assert_eq!(TextList(br"\").quotes(), 0);
        assert_eq!(TextList(br"\").get(0), b"");
    }

    // spec CSM-31.4: a text of the list is replaced, and those before it lose their backslashes
    #[test]
    fn a_text_of_a_list_is_replaced() {
        let list = TextList(br"'o\'ne' 't\'wo' 'th\'ree'");
        assert_eq!(list.with(0, b"new"), br"'new' 't\'wo' 'th\'ree'");
        assert_eq!(list.with(1, b""), br"'o'ne' '' 'th\'ree'");
        assert_eq!(list.with(7, b"end"), b"'o'ne' 't'wo' 'th'ree'end");
        assert_eq!(TextList(b"'open").with(0, b"new"), b"'new");
        assert_eq!(TextList(br"'open\").with(0, b"new"), b"'new");
        assert_eq!(TextList(br"a\").with(0, b"new"), b"anew");
    }

    // spec CSM-31.4: a quote of a text gets its backslash, and there is an end to the room
    #[test]
    fn a_text_is_prepared_for_a_list() {
        assert_eq!(prepared(b"it's"), br"it\'s");
        let long = vec![b'\''; LIST_TEXT];
        assert_eq!(prepared(&long).len(), LIST_TEXT);
        assert_eq!(prepared(&[b'a'; LIST_TEXT + 1]).len(), LIST_TEXT);
    }

    // spec CSM-31.2: DarkPlaces' names, in either case
    #[test]
    fn darkplaces_names_are_fteqws() {
        assert_eq!(of_fteqw("_CL_Name".to_owned()), "name");
        assert_eq!(of_fteqw("v_contrast".to_owned()), "v_contrast");
    }
}
