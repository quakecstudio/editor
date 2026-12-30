// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_buf_create, PF_buf_del, PF_buf_getsize, PF_buf_copy, PF_buf_sort, PF_buf_implode, PF_bufstr_get, PF_bufstr_set, PF_bufstr_add, PF_bufstr_free, PF_buf_cvarlist, PF_bufstr_find, PF_hash_createtab, PF_hash_destroytab, PF_hash_add, PF_hash_get, PF_hash_getkey, PF_hash_delete, PF_hash_getcb

//! The builtins of string buffers and hash tables (FTEBI-6, FTEBI-7).

use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::convert::{float_to_int, int_to_float};

use super::super::parms::{PARM3, PARM4};
use super::{Call, Outcome};
use crate::error::BuiltinError;
use crate::fte::buffers::{Buffer, Kept, Match, Order, Place, number_of, wildcmp};
use crate::fte::hash::{Value, ValueType};
use crate::fte::{FteError, Function};

/// `BUFFLAG_SAVED`.
const SAVED: i32 = 1;
/// The bits of `hash_add`'s flags: the value's type, then `HASH_REPLACE` and `HASH_ADD`.
const TYPE_BITS: i32 = 0xff;
const REPLACE: i32 = 256;
const ADD: i32 = 512;

fn number(of: usize) -> f32 {
    int_to_float(i32::try_from(of).unwrap_or(i32::MAX))
}

/// Whether the name of a setting matches: a pattern when `wanted` has a wildcard, else its start.
fn names(wanted: &[u8], name: &[u8]) -> bool {
    if wanted.iter().any(|byte| matches!(byte, b'*' | b'?')) {
        wildcmp(wanted, name)
    } else {
        name.starts_with(wanted)
    }
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn stores(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::BufCreate => self.buf_create(),
            Function::BufDel => self.buf_del(),
            Function::BufGetsize => self.buf_getsize(),
            Function::BufCopy => self.buf_copy(),
            Function::BufSort => self.buf_sort(),
            Function::BufImplode => self.buf_implode(),
            Function::BufstrGet => self.bufstr_get(),
            Function::BufstrSet => self.bufstr_set(),
            Function::BufstrAdd => self.bufstr_add(),
            Function::BufstrFree => self.bufstr_free(),
            Function::BufCvarlist => self.buf_cvarlist(),
            Function::BufstrFind => self.bufstr_find(),
            Function::HashCreatetab => self.hash_createtab(),
            Function::HashDestroytab => self.hash_destroytab(),
            Function::HashAdd => self.hash_add(),
            Function::HashGet => self.hash_get(),
            Function::HashGetkey => self.hash_getkey(),
            Function::HashDelete => self.hash_delete(),
            // FTE's does nothing.
            Function::HashGetcb => Ok(()),
            _ => return None,
        })
    }

    /// The buffer that parameter `n` is the handle of.
    fn buffer(&mut self, n: u16) -> Result<Option<&mut Buffer>, BuiltinError> {
        let handle = self.float(n)?;
        Ok(self.engine().fte.buffers.get_mut(handle))
    }

    fn buf_create(&mut self) -> Outcome {
        if self.argc() > 0 && !self.string(0)?.eq_ignore_ascii_case(b"string") {
            return self.return_float(-1.0);
        }
        let kept = if self.whole_or(1, SAVED)? & SAVED == 0 {
            Kept::ForNow
        } else {
            Kept::InSaves
        };
        let handle = self.engine().fte.buffers.create(kept);
        self.return_float(handle)
    }

    fn buf_del(&mut self) -> Outcome {
        let handle = self.float(0)?;
        self.engine().fte.buffers.delete(handle);
        Ok(())
    }

    fn buf_getsize(&mut self) -> Outcome {
        match self.buffer(0)?.map(|buffer| buffer.entries().len()) {
            Some(size) => self.return_float(number(size)),
            None => Ok(()),
        }
    }

    fn buf_copy(&mut self) -> Outcome {
        let from = self.buffer(0)?.map(|buffer| buffer.entries().to_vec());
        if let (Some(entries), Some(to)) = (from, self.buffer(1)?) {
            to.copy(&entries);
        }
        Ok(())
    }

    fn buf_sort(&mut self) -> Outcome {
        let length = usize::try_from(self.whole(1)?).unwrap_or(0);
        let length = if length == 0 { usize::MAX } else { length };
        let order = if self.whole(2)? == 0 {
            Order::Ascending
        } else {
            Order::Descending
        };
        if let Some(buffer) = self.buffer(0)? {
            buffer.sort(length, order);
        }
        Ok(())
    }

    fn buf_implode(&mut self) -> Outcome {
        let glue = self.string(1)?;
        match self.buffer(0)?.map(|buffer| buffer.join(&glue)) {
            Some(text) => self.return_string(text),
            None => Ok(()),
        }
    }

    fn bufstr_get(&mut self) -> Outcome {
        let place = number_of(self.float(1)?, 0.0);
        let text = self
            .buffer(0)?
            .and_then(|buffer| buffer.entries().get(place?)?.clone());
        match text {
            Some(text) => self.return_string(text),
            None => self.return_int(0),
        }
    }

    fn bufstr_set(&mut self) -> Outcome {
        let place = number_of(self.float(1)?, 0.0).unwrap_or(usize::MAX);
        let text = self.string(2)?;
        let Some(buffer) = self.buffer(0)? else {
            return Ok(());
        };
        if buffer.set(place, text).is_none() {
            self.warn("index outside sanity range\n");
        }
        Ok(())
    }

    fn bufstr_add(&mut self) -> Outcome {
        let text = self.string(1)?;
        let place = if self.whole(2)? == 0 {
            Place::FirstEmpty
        } else {
            Place::End
        };
        match self.buffer(0)?.map(|buffer| buffer.add(text, place)) {
            Some(place) => self.return_float(number(place)),
            None => Ok(()),
        }
    }

    fn bufstr_free(&mut self) -> Outcome {
        let place = number_of(self.float(1)?, 0.0);
        if let (Some(buffer), Some(place)) = (self.buffer(0)?, place) {
            buffer.free(place);
        }
        Ok(())
    }

    fn buf_cvarlist(&mut self) -> Outcome {
        let (wanted, unwanted) = (self.string(1)?, self.string(2)?);
        let mut found: Vec<_> = self
            .engine()
            .cvars
            .all()
            .iter()
            .map(|setting| setting.name().as_bytes())
            .filter(|name| names(&wanted, name))
            .filter(|name| unwanted.is_empty() || !names(&unwanted, name))
            .map(|name| Some(name.to_vec()))
            .collect();
        found.sort();
        if let Some(buffer) = self.buffer(0)? {
            buffer.copy(&found);
        }
        Ok(())
    }

    fn bufstr_find(&mut self) -> Outcome {
        let wanted = self.string(1)?;
        let how = Match::from_parm(self.whole(2)?);
        let from = usize::try_from(self.whole_or(PARM3, 0)?);
        let step = usize::try_from(self.whole_or(PARM4, 1)?);
        self.return_float(-1.0)?;
        let (Ok(from), Ok(step @ 1..)) = (from, step) else {
            return Ok(());
        };
        let found = self
            .buffer(0)?
            .and_then(|buffer| buffer.find(&wanted, how, from, step));
        match found {
            Some(place) => self.return_float(number(place)),
            None => Ok(()),
        }
    }

    fn hash_createtab(&mut self) -> Outcome {
        let size = self.whole(0)?;
        let usual = ValueType::from_parm(self.whole_or(1, 0)?).unwrap_or(ValueType::VECTOR);
        let handle = self.engine().fte.tables.create(size, usual);
        self.return_float(handle)
    }

    fn hash_destroytab(&mut self) -> Outcome {
        let handle = self.float(0)?;
        if self.engine().fte.tables.get_mut(handle).is_none() {
            return self.no_table();
        }
        self.engine().fte.tables.destroy(handle);
        Ok(())
    }

    fn no_table(&mut self) -> Outcome {
        self.fault(FteError::Refused("PF_hash_findtab: invalid hash table\n"))
    }

    /// The three slots of parameter `n`.
    pub(super) fn slots(&mut self, n: u16) -> Result<[Slot; 3], BuiltinError> {
        Ok(self.vector(n)?.map(Slot::from_f32))
    }

    fn return_value(&mut self, value: Value) -> Outcome {
        match value {
            Value::Text(text) => {
                self.return_slots([Slot::ZERO; PROGS_VECTOR_SLOTS])?;
                self.return_string(text)
            }
            Value::Slots(slots) => self.return_slots(slots),
        }
    }

    fn hash_add(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let name = self.string(1)?;
        let flags = self.whole_or(PARM3, 0)?;
        let Some(table) = self.engine().fte.tables.get_mut(handle) else {
            return self.no_table();
        };
        if name.is_empty() {
            return Ok(());
        }
        let of = ValueType::from_parm(flags & TYPE_BITS).unwrap_or_else(|| table.usual());
        if flags & ADD == 0 || flags & REPLACE != 0 {
            table.delete(&name);
        }
        let value = if of == ValueType::STRING {
            Value::Text(self.string(2)?)
        } else {
            Value::Slots(self.slots(2)?)
        };
        if let Some(table) = self.engine().fte.tables.get_mut(handle) {
            table.add(name, of, value);
        }
        Ok(())
    }

    fn hash_get(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let name = self.string(1)?;
        let without = if self.argc() > 2 {
            self.slots(2)?
        } else {
            [Slot::ZERO; PROGS_VECTOR_SLOTS]
        };
        let of = ValueType::from_parm(self.whole_or(PARM3, 0)?);
        let skip = usize::try_from(self.whole_or(PARM4, 0)?).unwrap_or(0);
        let Some(table) = self.engine().fte.tables.get_mut(handle) else {
            self.no_table()?;
            return self.return_slots(without);
        };
        let found = table.get(&name, of, skip).cloned();
        self.return_value(found.unwrap_or(Value::Slots(without)))
    }

    fn hash_getkey(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let place = usize::try_from(float_to_int(self.float(1)?));
        let Some(table) = self.engine().fte.tables.get_mut(handle) else {
            return self.no_table();
        };
        match place.ok().and_then(|place| table.name(place)) {
            Some(name) => {
                let name = name.to_vec();
                self.return_string(name)
            }
            None => self.return_int(0),
        }
    }

    fn hash_delete(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let name = self.string(1)?;
        let Some(table) = self.engine().fte.tables.get_mut(handle) else {
            return self.no_table();
        };
        let found = table.delete(&name);
        self.return_value(found.unwrap_or(Value::Slots([Slot::ZERO; PROGS_VECTOR_SLOTS])))
    }
}
