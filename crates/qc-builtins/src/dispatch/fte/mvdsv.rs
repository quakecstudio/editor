// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_substr, PF_str2byte, PF_str2short, PF_mvdsv_newstring, PF_mvdsv_freestring, PF_MVDSV_strcpy, PF_MVDSV_strncpy, PF_strstr, PF_logtext, PF_forcedemoframe

//! The builtins that MVDSV's programs have (FTEBI-37).

use qc_vm::StringValue;

use super::{Call, Outcome};
use crate::fte::files::clean_path;
use crate::fte::unicode::{unicode_decode, utf8_encode};
use crate::fte::{FteError, Function};

/// `char dest[4096]` of `substr`, less its end.
const LONGEST_PART: usize = 4095;
/// `char unitext[8192]` of `logtext`, less its end.
const LONGEST_LINE: usize = 8191;
/// `MAX_OSPATH`, less the end of the name.
const LONGEST_NAME: usize = 127;
/// Quake's own characters in Unicode.
const QUAKES: core::ops::Range<u32> = 0xe000..0xe100;
/// `readable2`: what a log has for the first 32 of Quake's characters, and for the 32 after the
/// first set.
const FIRST: &[u8; 32] = b".____.____\n_\n>..[]0123456789.___";
const SECOND: &[u8; 32] = b"_____._______>..[]0123456789.___";
/// The last character of a set, which has no picture.
const DELETE: u8 = 0x7f;

/// The plain character for one of Quake's.
fn readable(byte: u8) -> u8 {
    let plain = byte & DELETE;
    let table = if plain == byte { FIRST } else { SECOND };
    match table.get(usize::from(plain)) {
        Some(found) => *found,
        None if plain == DELETE => b'_',
        None => plain,
    }
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn mvdsv(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Substr => self.substr(),
            Function::Str2byte => self.str2byte(),
            Function::Str2short => self.str2short(),
            Function::MvdsvNewstring => self.newstring(),
            Function::MvdsvFreestring => self.memfree(),
            Function::MVDSVStrcpy => self.strcpy(),
            Function::MVDSVStrncpy => self.strncpy(),
            Function::Strstr => self.strstr(),
            Function::Logtext => self.logtext(),
            // FTEBI-37.7: no demo is recorded.
            Function::Forcedemoframe => Ok(()),
            _ => return None,
        })
    }

    fn substr(&mut self) -> Outcome {
        let text = self.string(0)?;
        let (start, len) = (self.whole(1)?, self.whole(2)?);
        // FTEBI-37.1: FTE reads what is before the text for a start below 0.
        let start = usize::try_from(start).unwrap_or(0);
        let len = usize::try_from(len).unwrap_or(0).min(LONGEST_PART);
        let part = text.iter().skip(start).take(len).copied().collect();
        self.return_string(part)
    }

    fn str2byte(&mut self) -> Outcome {
        let text = self.string(0)?;
        let first = text.first().copied().unwrap_or(0);
        self.return_float(f32::from(first.cast_signed()))
    }

    fn str2short(&mut self) -> Outcome {
        let text = self.string(0)?;
        let mut bytes = text.iter().copied().chain([0, 0]);
        let pair = [bytes.next().unwrap_or(0), bytes.next().unwrap_or(0)];
        self.return_float(f32::from(i16::from_le_bytes(pair)))
    }

    fn newstring(&mut self) -> Outcome {
        let mut text = self.string(0)?;
        text.push(0);
        let len = i32::try_from(text.len()).unwrap_or(i32::MAX);
        let asked = if self.argc() == 2 { self.whole(1)? } else { 0 };
        let address = self.allocate(asked.max(len)).unwrap_or(0);
        if address != 0 {
            _ = self.write_pointer(address, len, &text);
        }
        self.return_int(address)
    }

    /// Writes `text` at the address in parameter 0.
    fn copy_text(&mut self, text: &[u8], error: &'static str) -> Outcome {
        let pointer = self.int(0)?;
        let is_there = match StringValue::of(pointer) {
            StringValue::Address => {
                let size = i32::try_from(text.len()).unwrap_or(i32::MAX);
                pointer != 0 && self.write_pointer(pointer, size, text).is_some()
            }
            StringValue::Temporary | StringValue::Static => false,
        };
        if is_there {
            Ok(())
        } else {
            self.fault(FteError::Refused(error))
        }
    }

    fn strcpy(&mut self) -> Outcome {
        let mut text = self.string(1)?;
        text.push(0);
        self.copy_text(&text, "PF_strcpy: invalid dest\n")
    }

    fn strncpy(&mut self) -> Outcome {
        const ERROR: &str = "PF_strncpy: invalid dest\n";
        let mut text = self.string(1)?;
        let pointer = self.int(0)?;
        let size = usize::try_from(self.whole(2)?).unwrap_or(usize::MAX);
        if !self.has_room(pointer, size) {
            return self.fault(FteError::Refused(ERROR));
        }
        text.resize(size, 0);
        self.copy_text(&text, ERROR)
    }

    /// `strstr`: the rest of the text from where the other text is in it.
    fn strstr(&mut self) -> Outcome {
        let (text, part) = (self.string(0)?, self.string(1)?);
        let at =
            (0..=text.len()).find(|at| text.get(*at..).is_some_and(|rest| rest.starts_with(&part)));
        let Some(at) = at else {
            return self.return_int(0);
        };
        let value = self.int(0)?;
        match StringValue::of(value) {
            StringValue::Address => {
                self.return_int(value.wrapping_add(i32::try_from(at).unwrap_or(i32::MAX)))
            }
            StringValue::Temporary | StringValue::Static => {
                self.return_string(text.get(at..).unwrap_or_default().to_vec())
            }
        }
    }

    /// `PF_logtext`: adds a line to one of the program's logs.
    fn logtext(&mut self) -> Outcome {
        let mut name = self.string(0)?;
        name.extend_from_slice(b".log");
        name.truncate(LONGEST_NAME);
        let text = self.var_string(2)?;
        let encoding = self.encoding();
        let mut line = Vec::new();
        let mut rest = &*text;
        while !rest.is_empty() {
            let (mut code, length) = unicode_decode(rest, encoding);
            if QUAKES.contains(&code) || code == u32::from(b'\r') {
                code = readable(code.to_le_bytes()[0]).into();
            }
            let written = utf8_encode(code);
            if line.len().saturating_add(written.len()) <= LONGEST_LINE {
                line.extend(written);
            }
            rest = rest.get(length.max(1)..).unwrap_or_default();
        }
        line.push(0);
        let system = self.engine().fte.host.system();
        let is_kept = clean_path(&name).is_some_and(|path| {
            let before = system.read(&path).unwrap_or_default();
            system.write(&path, &[before, line].concat()).is_ok()
        });
        if !is_kept {
            self.print(&[b"coldn't open log file ", &*name, b"\n"].concat());
        }
        if self.float(1)? != 0.0 {
            self.print(&text);
        }
        Ok(())
    }
}
