// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_crc16, PF_digest_hex, PF_digest_ptr, PF_base64encode, PF_base64decode, PF_uri_escape, PF_uri_unescape, PR_GetReadQCPtr
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_sj_strhash

//! The builtins that give digests of bytes and write bytes as text (FTEBI-13).

use qc_types::Slot;
use qc_vm::StringValue;
use qc_vm::convert::double_to_float;
use qs_bytes::crc::crc_block;

use super::super::parms::PARM3;
use super::memory::Span;
use super::{Call, Outcome};
use crate::fte::digest::{digest, md4_number};
use crate::fte::encoding::{base64, from_base64, uri_escape, uri_unescape};
use crate::fte::{FteError, Function};

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn encodings(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Crc16 => self.crc16(),
            Function::SjStrhash => self.strhash(),
            Function::DigestHex => self.digest_hex(),
            Function::DigestPtr => self.digest_ptr(),
            Function::Base64encode => self.base64encode(),
            Function::Base64decode => self.base64decode(),
            Function::UriEscape => self.rewritten(uri_escape),
            Function::UriUnescape => self.rewritten(uri_unescape),
            _ => return None,
        })
    }

    fn rewritten(&mut self, rewrite: fn(&[u8]) -> Vec<u8>) -> Outcome {
        let text = self.string(0)?;
        self.return_string(rewrite(&text))
    }

    fn crc16(&mut self) -> Outcome {
        let ignores_case = self.whole(0)? != 0;
        let mut text = self.var_string(1)?;
        if ignores_case {
            text.make_ascii_lowercase();
        }
        self.return_float(f32::from(crc_block(&text)))
    }

    /// `PF_sj_strhash`.
    fn strhash(&mut self) -> Outcome {
        let text = self.var_string(0)?;
        self.return_float(double_to_float(md4_number(&text).into()))
    }

    fn digest_hex(&mut self) -> Outcome {
        let name = self.string(0)?;
        let text = self.var_string(1)?;
        self.return_digest(&name, &text)
    }

    fn digest_ptr(&mut self) -> Outcome {
        let name = self.string(0)?;
        let span = Span {
            pointer: self.int(1)?,
            offset: if self.argc() > PARM3 {
                self.int(PARM3)?
            } else {
                0
            },
            size: usize::try_from(self.int(2)?).unwrap_or(usize::MAX),
        };
        match self.read_span(span) {
            Some(bytes) => self.return_digest(&name, &bytes),
            None => {
                self.return_int(0)?;
                self.fault(FteError::Refused("PF_digest_ptr: invalid pointer\n"))
            }
        }
    }

    fn return_digest(&mut self, name: &[u8], bytes: &[u8]) -> Outcome {
        match digest(name, bytes) {
            Some(text) => self.return_string(text),
            None => self.return_int(0),
        }
    }

    /// `PR_GetReadQCPtr`: `size` bytes that a program's pointer or string names.
    pub fn read_pointer(&mut self, pointer: i32, size: i32) -> Option<Vec<u8>> {
        let size = usize::try_from(size).ok()?;
        match StringValue::of(pointer) {
            StringValue::Address => self
                .context
                .machine_view()
                .read_memory(pointer.cast_unsigned(), size),
            StringValue::Temporary | StringValue::Static => {
                let text = self.text_of(pointer);
                // FTE has the last byte out of reach.
                text.get(..size)
                    .filter(|_| size < text.len())
                    .map(<[u8]>::to_vec)
            }
        }
    }

    /// `PR_GetWriteQCPtr` and the store: `bytes` where a program's pointer names room for `size`,
    /// and `None` when it names none.
    pub fn write_pointer(&mut self, pointer: i32, size: i32, bytes: &[u8]) -> Option<()> {
        let address = u32::try_from(pointer)
            .ok()
            .filter(|address| *address != 0)?;
        let size = usize::try_from(size).ok()?;
        let machine = self.context.machine();
        machine.read_memory(address, size)?;
        machine.write_memory(address, bytes.get(..size).unwrap_or(bytes))
    }

    fn base64encode(&mut self) -> Outcome {
        let (pointer, size) = (self.int(0)?, self.int(1)?);
        // FTEBI-13.4: FTE reads from address 0 for bytes that are not there.
        let bytes = self.read_pointer(pointer, size).unwrap_or_default();
        self.return_string(base64(&bytes))
    }

    fn base64decode(&mut self) -> Outcome {
        let bytes = from_base64(&self.string(0)?);
        let size = i32::try_from(bytes.len()).unwrap_or(i32::MAX);
        let with_end = [&*bytes, &[0]].concat();
        let address = self.allocate(size.saturating_add(1)).unwrap_or(0);
        _ = self
            .context
            .machine()
            .write_memory(address.cast_unsigned(), &with_end);
        self.return_int(address)?;
        self.set_parm(1, Slot::from_i32(size))
    }
}
