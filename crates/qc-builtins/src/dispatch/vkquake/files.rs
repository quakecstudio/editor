// SPDX-License-Identifier: GPL-3.0-or-later

//! vkQuake's builtins for files, and for lists of texts.

use qc_vm::Context;
use qc_vm::convert::{float_to_int, int_to_float};

use super::BaseBuiltins;
use crate::dispatch::parms::{
    PARM0, PARM1, PARM2, cstr, read_parm_float, read_parm_int, write_return_float,
    write_return_string,
};
use crate::error::BuiltinError;
use crate::files::which_pack;
use crate::strbuf::{BufferSlot, Placement, StringIndex};
use crate::vkstrings;

impl BaseBuiltins {
    /// `fopen(name, mode)`, vkQuake's `PF_fopen` (BUILTIN-18.52): `name` through `G_STRING`
    /// and the mode through `(int)`, then the handle, or -1.
    pub(super) fn b_fopen(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let mode = read_parm_int(context, PARM1)?;
        let system = self.engine.host.system();
        let handle = self.engine.files.open(system, cstr(&name), mode);
        write_return_float(context, handle)
    }

    /// `fgets(handle)`, vkQuake's `PF_fgets` (BUILTIN-18.53): the next line as a new string, or
    /// 0.
    pub(super) fn b_fgets(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let handle = read_parm_float(context, PARM0)?;
        let value = match self.engine.files.gets(handle) {
            Some(line) => self.engine.strings.make(line),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `fputs(handle, s, ...)`, vkQuake's `PF_fputs` (BUILTIN-18.53): the strings from the
    /// second joined (`PF_VarString (1)`), each checked, then written.
    pub(super) fn b_fputs(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let handle = read_parm_float(context, PARM0)?;
        let text = self.engine.joined_string(context, PARM1)?;
        self.engine.files.puts(handle, cstr(&text));
        Ok(())
    }

    /// `fclose(handle)`, vkQuake's `PF_fclose` (BUILTIN-18.53).
    pub(super) fn b_fclose(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let handle = read_parm_float(context, PARM0)?;
        self.engine.files.close(self.engine.host.system(), handle);
        Ok(())
    }

    /// `whichpack(name)`, vkQuake's `PF_whichpack` (BUILTIN-18.54): the game directory of a
    /// file that exists, as a new string, or 0.
    pub(super) fn b_whichpack(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let value = match which_pack(self.engine.host.system(), cstr(&name)) {
            Some(folder) => self.engine.strings.make(folder),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `buf_create(type)`, vkQuake's `PF_buf_create` (BUILTIN-18.39): the type `string` when
    /// the call passed none.
    pub(super) fn b_buf_create(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let string_type = if context.machine().argc() > 0 {
            self.engine.read_parm_string(context, PARM0)?
        } else {
            b"string".to_vec()
        };
        let handle = self.engine.string_buffers.create(cstr(&string_type));
        write_return_float(context, handle)
    }

    /// `buf_del(handle)`, vkQuake's `PF_buf_del` (BUILTIN-18.39).
    pub(super) fn b_buf_del(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let slot = BufferSlot::new(vkstrings::float_to_unsigned(
            read_parm_float(context, PARM0)? - 1.0,
        ));
        self.engine.string_buffers.delete(slot);
        Ok(())
    }

    /// `buf_getsize(handle)`, vkQuake's `PF_buf_getsize` (BUILTIN-18.39): the slot through
    /// `(int)`; a buffer not in use leaves the return value as it was.
    pub(super) fn b_buf_getsize(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let slot = float_to_int(read_parm_float(context, PARM0)? - 1.0);
        let slot = BufferSlot::new(u32::from_ne_bytes(slot.to_ne_bytes()));
        match self.engine.string_buffers.size(slot) {
            Some(size) => write_return_float(
                context,
                int_to_float(i32::try_from(size).unwrap_or(i32::MAX)),
            ),
            None => Ok(()),
        }
    }

    /// `bufstr_get(handle, index)`, vkQuake's `PF_bufstr_get` (BUILTIN-18.39): the string as a
    /// new temporary string, or 0.
    pub(super) fn b_bufstr_get(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let slot = BufferSlot::new(vkstrings::float_to_unsigned(
            read_parm_float(context, PARM0)? - 1.0,
        ));
        let index = StringIndex::new(vkstrings::float_to_unsigned(read_parm_float(
            context, PARM1,
        )?));
        let value = match self.engine.string_buffers.get(slot, index) {
            Some(text) => self.engine.strings.make(text),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `bufstr_add(handle, s, order)`, vkQuake's `PF_bufstr_add` (BUILTIN-18.39): `s` read
    /// first, `order` through `(int)`, true when not 0; a buffer not in use leaves the return
    /// value as it was.
    pub(super) fn b_bufstr_add(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let slot = BufferSlot::new(vkstrings::float_to_unsigned(
            read_parm_float(context, PARM0)? - 1.0,
        ));
        let text = self.engine.read_parm_string(context, PARM1)?;
        let placement = if float_to_int(read_parm_float(context, PARM2)?) == 0 {
            Placement::FirstHole
        } else {
            Placement::End
        };
        match self.engine.string_buffers.add(slot, cstr(&text), placement) {
            Some(index) => write_return_float(
                context,
                int_to_float(i32::try_from(index).unwrap_or(i32::MAX)),
            ),
            None => Ok(()),
        }
    }
}
