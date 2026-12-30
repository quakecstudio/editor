// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_sqlconnect, PF_sqldisconnect, PF_sqlopenquery, PF_sqlclosequery, PF_sqlreadfield, PF_sqlreadfloat, PF_sqlreadblob, PF_sqlescapeblob, PF_sqlerror, PF_sqlescape, PF_sqlversion

//! The builtins for a database, on a server that has none (FTEBI-41).

use core::fmt::Write as _;

use super::{Call, Outcome};
use crate::fte::{FteError, Function};

/// What a builtin gives for a connection or a query that it could not make.
const FAILED: f32 = -1.0;
/// Where `sqlreadblob` has the place for the bytes, and its size.
const BLOB: u16 = 4;
const BLOB_SIZE: u16 = 5;

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn sql(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Sqlconnect | Function::Sqlopenquery => self.return_float(FAILED),
            Function::Sqldisconnect | Function::Sqlclosequery => Ok(()),
            Function::Sqlreadfield => self.return_int(0),
            Function::Sqlreadfloat => self.return_float(0.0),
            Function::Sqlreadblob => self.sqlreadblob(),
            Function::Sqlescapeblob => self.sqlescapeblob(),
            Function::Sqlerror | Function::Sqlescape | Function::Sqlversion => {
                self.return_string(Vec::new())
            }
            _ => return None,
        })
    }

    fn sqlreadblob(&mut self) -> Outcome {
        let (pointer, size) = (self.int(BLOB)?, self.int(BLOB_SIZE)?);
        let has_room = usize::try_from(size).is_ok_and(|size| self.has_room(pointer, size));
        if pointer <= 0 || !has_room {
            return self.fault(FteError::Refused("PF_sqlreadblob: invalid dest\n"));
        }
        self.return_int(0)
    }

    /// The bytes as the text that a database takes for them.
    fn sqlescapeblob(&mut self) -> Outcome {
        let (pointer, size) = (self.int(1)?, self.int(2)?);
        let bytes = match pointer {
            ..=0 => None,
            _ => self.read_pointer(pointer, size.max(0)),
        };
        let Some(bytes) = bytes else {
            return self.fault(FteError::Refused("PF_sqlescapeblob: invalid blob\n"));
        };
        let mut text = "x'".to_owned();
        for byte in bytes {
            _ = write!(text, "{byte:02x}");
        }
        text.push('\'');
        self.return_string(text.into_bytes())
    }
}
