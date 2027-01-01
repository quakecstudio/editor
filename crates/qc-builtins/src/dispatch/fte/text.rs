// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_dprint, PF_print, PF_strncasecmp, PF_strncmp, PF_infoget, PF_infoadd, PF_strpad, PF_strtrim, PF_strconv, PF_chr2str, PF_str2chr, PF_strstrofs, PF_strunzone, PF_strzone, PF_createbuffer, PF_strcat, PF_substring, PF_strlen, PF_instr, PF_strreplace, PF_strireplace, PF_strlennocol, PF_strdecolorize, PF_strtolower, PF_strtoupper

//! The builtins that make and read text (FTEBI-3).

use qc_vm::StringValue;
use qc_vm::convert::int_to_float;

use super::{Call, Outcome};
use crate::cstring::{strncmp, strstr};
use crate::dispatch::parms::{PARM3, PARM4};
use crate::error::BuiltinError;
use crate::fte::Function;
use crate::fte::funstring::{Ampersands, shown_text};
use crate::fte::info;
use crate::fte::text::{
    Characters, LONGEST_RESULT, Matching, Pad, chr2str, compare_ignoring_case, replace,
};
use crate::strconv::strconv;
use qs_bytes::unicode::{Case, Encoding, change_case, unicode_decode};

/// `conchar_t flagged[8192]`: the glyphs a text without its colours is read into.
const GLYPHS: usize = 8192;

/// What a position in a text counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    /// `utf8_enable` 0: bytes.
    Bytes,
    /// `utf8_enable` 1: characters.
    Characters(Encoding),
}

impl Unit {
    /// `unicode_charcount`, or `strlen`.
    pub(super) fn count(self, text: &[u8]) -> usize {
        match self {
            Self::Bytes => text.len(),
            Self::Characters(encoding) => {
                let mut rest = text;
                let mut count = 0_usize;
                while !rest.is_empty() {
                    let (_, length) = unicode_decode(rest, encoding);
                    rest = rest.get(length..).unwrap_or_default();
                    count = count.saturating_add(1);
                }
                count
            }
        }
    }

    /// `unicode_byteofsfromcharofs`: the byte that character `at` starts at. A place before the
    /// text is an `unsigned` far past it.
    pub(super) fn byte(self, text: &[u8], at: i32) -> usize {
        let at = usize::try_from(at).unwrap_or(usize::MAX);
        let Self::Characters(encoding) = self else {
            return at.min(text.len());
        };
        let mut byte = 0_usize;
        for _ in 0..at {
            let rest = text.get(byte..).unwrap_or_default();
            if rest.is_empty() {
                break;
            }
            byte = byte.saturating_add(unicode_decode(rest, encoding).1);
        }
        byte.min(text.len())
    }
}

fn length(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// `text` from byte `at`.
fn from(text: &[u8], at: usize) -> &[u8] {
    text.get(at..).unwrap_or_default()
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn text(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Print => self.pf_print(),
            Function::Dprint => self.pf_dprint(),
            Function::Strncasecmp => self.compare(compare_ignoring_case),
            Function::Strncmp => self.pf_strncmp(),
            Function::Infoget => self.infoget(),
            Function::Infoadd => self.infoadd(),
            Function::Strpad => self.strpad(),
            Function::Strtrim => self.strtrim(),
            Function::Strconv => self.strconv(),
            Function::Chr2str => self.chr2str(),
            Function::Str2chr => self.str2chr(),
            Function::Strstrofs => self.strstrofs(),
            // The strings no word of the program names are freed (FTEVM-20.2).
            Function::Strunzone => Ok(()),
            Function::Strzone | Function::Strcat => self.strcat(),
            Function::Createbuffer => self.createbuffer(),
            Function::Substring => self.substring(),
            Function::Strlen => self.strlen(),
            Function::Instr => self.instr(),
            Function::Strreplace => self.strreplace(Matching::Exact),
            Function::Strireplace => self.strreplace(Matching::AnyCase),
            Function::Strlennocol => self.strlennocol(),
            Function::Strdecolorize => self.strdecolorize(),
            Function::Strtolower => self.change_case(Case::Lower),
            Function::Strtoupper => self.change_case(Case::Upper),
            _ => return None,
        })
    }

    /// `com_parseutf8`.
    fn encoding(&self) -> Encoding {
        Encoding::from_setting(self.setting("com_parseutf8"))
    }

    /// `VMUTF8`: what the program's positions count.
    pub(super) fn unit(&self) -> Unit {
        if self.setting("utf8_enable") == 0 {
            Unit::Bytes
        } else {
            Unit::Characters(self.encoding())
        }
    }

    fn pf_print(&mut self) -> Outcome {
        let text = self.var_string(0)?;
        self.engine.print(text);
        Ok(())
    }

    fn pf_dprint(&mut self) -> Outcome {
        let text = self.var_string(0)?;
        self.engine.print_for_developer(text);
        Ok(())
    }

    /// The two texts, from the places parameters 3 and 4 give, and how much of them to compare.
    fn compared(&mut self) -> Result<(Vec<u8>, Vec<u8>, i32), BuiltinError> {
        let (mut a, mut b) = (self.string(0)?, self.string(1)?);
        let mut length = self.whole_or(2, i32::MAX)?;
        let (from_a, from_b) = (self.whole_or(PARM3, 0)?, self.whole_or(PARM4, 0)?);
        let unit = self.unit();
        for (text, start) in [(&mut a, from_a), (&mut b, from_b)] {
            let start = unit.byte(text, start);
            text.drain(..start);
        }
        if let Unit::Characters(_) = unit {
            let longest = unit.byte(&a, length).max(unit.byte(&b, length));
            length = i32::try_from(longest).unwrap_or(i32::MAX);
        }
        Ok((a, b, length))
    }

    fn compare(&mut self, with: impl Fn(&[u8], &[u8], i32) -> i32) -> Outcome {
        let (a, b, length) = self.compared()?;
        self.return_float(int_to_float(with(&a, &b, length)))
    }

    /// FTEBI-3.5: FTE leaves the second text's place out.
    fn pf_strncmp(&mut self) -> Outcome {
        let whole = self.string(1)?;
        self.compare(|a, _, length| strncmp(a, &whole, usize::try_from(length).ok()))
    }

    fn infoget(&mut self) -> Outcome {
        let (text, key) = (self.string(0)?, self.string(1)?);
        self.return_string(info::value_for_key(&text, &key))
    }

    fn infoadd(&mut self) -> Outcome {
        let (mut text, key) = (self.string(0)?, self.string(1)?);
        let value = self.var_string(2)?;
        let size = self.longest_string();
        text.truncate(size.saturating_sub(1));
        if let Err(refused) = info::set_value_for_star_key(&mut text, &key, &value, size) {
            self.engine.print(refused.to_string());
        }
        self.return_string(text)
    }

    /// `MAXTEMPBUFFERLEN`.
    fn longest_string(&self) -> usize {
        usize::try_from(self.setting("pr_tempstringsize")).unwrap_or(0)
    }

    fn strpad(&mut self) -> Outcome {
        let pad = Pad::from_parm(self.whole(0)?);
        let text = self.var_string(1)?;
        self.return_string(pad.applied(&text))
    }

    fn strtrim(&mut self) -> Outcome {
        let text = self.string(0)?;
        let is_space = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\n' | b'\r');
        let start = text.iter().position(|byte| !is_space(byte));
        let end = text.iter().rposition(|byte| !is_space(byte));
        let trimmed = start
            .zip(end)
            .and_then(|(start, end)| text.get(start..=end))
            .unwrap_or_default();
        self.return_string(trimmed.to_vec())
    }

    fn strconv(&mut self) -> Outcome {
        let [case, letters, digits] = [self.whole(0)?, self.whole(1)?, self.whole(2)?];
        let mut text = self.var_string(PARM3)?;
        text.truncate(self.longest_string().saturating_sub(1));
        self.return_string(strconv(case, letters, digits, &text))
    }

    fn chr2str(&mut self) -> Outcome {
        let unit = self.unit();
        let encoding = self.encoding();
        let mut codes = Vec::new();
        for n in 0..self.argc() {
            codes.push(self.whole(n)?);
        }
        let characters = match unit {
            Unit::Bytes => Characters::Bytes,
            Unit::Characters(_) => Characters::Encoded,
        };
        self.return_string(chr2str(&codes, encoding, characters))
    }

    fn str2chr(&mut self) -> Outcome {
        let text = self.string(0)?;
        let mut at = self.whole_or(1, 0)?;
        let unit = self.unit();
        if at < 0 {
            at = length(unit.count(&text)).wrapping_add(at);
        }
        if let Unit::Characters(encoding) = unit {
            let (code, _) = unicode_decode(from(&text, unit.byte(&text, at)), encoding);
            return self.return_float(int_to_float(code.cast_signed()));
        }
        let byte = usize::try_from(at).ok().and_then(|at| text.get(at));
        self.return_float(f32::from(byte.copied().unwrap_or(0)))
    }

    fn strstrofs(&mut self) -> Outcome {
        let (text, wanted) = (self.string(0)?, self.string(1)?);
        let start = self.whole_or(2, 0)?;
        let unit = self.unit();
        let start = match unit {
            Unit::Bytes if start < 0 || start > length(text.len()) => {
                return self.return_float(-1.0);
            }
            Unit::Bytes | Unit::Characters(_) => unit.byte(&text, start),
        };
        let found = strstr(from(&text, start), &wanted).map(|at| {
            let before = text.get(..at.saturating_add(start)).unwrap_or(&text);
            length(unit.count(before))
        });
        self.return_float(int_to_float(found.unwrap_or(-1)))
    }

    fn strcat(&mut self) -> Outcome {
        let mut text = Vec::new();
        for n in 0..self.argc() {
            text.extend(self.string(n)?);
        }
        let limit = self.setting("dpcompat_strcat_limit");
        if let Ok(limit) = usize::try_from(limit)
            && limit > 0
        {
            text.truncate(limit);
        }
        self.return_string(text)
    }

    fn createbuffer(&mut self) -> Outcome {
        let size = usize::try_from(self.int(0)?).unwrap_or(0);
        let value = if size == 0 {
            0
        } else {
            self.engine.strings.set_temp(vec![0; size])
        };
        self.return_int(value)
    }

    fn substring(&mut self) -> Outcome {
        let text = self.string(0)?;
        let (mut start, mut wanted) = (self.whole(1)?, self.whole(2)?);
        let unit = self.unit();
        let whole = length(unit.count(&text));
        if start < 0 {
            start = whole.wrapping_add(start);
        }
        if wanted < 0 {
            wanted = whole
                .wrapping_sub(start)
                .wrapping_add(wanted.wrapping_add(1));
        }
        start = start.max(0);
        if start >= whole || wanted <= 0 {
            return self.return_string(Vec::new());
        }
        let rest = from(&text, unit.byte(&text, start));
        let part = rest.get(..unit.byte(rest, wanted)).unwrap_or(rest);
        self.return_string(part.to_vec())
    }

    fn strlen(&mut self) -> Outcome {
        let text = self.string(0)?;
        let unit = self.unit();
        self.return_float(int_to_float(length(unit.count(&text))))
    }

    /// The part of the first text from where the second is. FTE returns the place in the first
    /// text, which is what a program sees when that text is in its memory.
    fn instr(&mut self) -> Outcome {
        let value = self.int(0)?;
        let text = self.text_of(value);
        let wanted = self.var_string(1)?;
        let Some(at) = strstr(&text, &wanted) else {
            return self.return_int(0);
        };
        match StringValue::of(value) {
            StringValue::Address => self.return_int(value.wrapping_add(length(at))),
            StringValue::Temporary | StringValue::Static => {
                self.return_string(from(&text, at).to_vec())
            }
        }
    }

    fn strreplace(&mut self, matching: Matching) -> Outcome {
        let [wanted, with, text] = [self.string(0)?, self.string(1)?, self.string(2)?];
        self.return_string(replace(&text, &wanted, &with, matching))
    }

    /// The text with its marks read and left out.
    fn without_marks(&mut self) -> Result<Vec<u8>, BuiltinError> {
        let text = self.string(0)?;
        let encoding = self.encoding();
        let ampersands = match self.setting("ezcompat_markup") {
            0 => Ampersands::Text,
            _ => Ampersands::Marks,
        };
        Ok(shown_text(
            &text,
            GLYPHS,
            encoding,
            ampersands,
            self.engine.escapes(),
        ))
    }

    fn strlennocol(&mut self) -> Outcome {
        let text = self.without_marks()?;
        self.return_float(int_to_float(length(text.len())))
    }

    fn strdecolorize(&mut self) -> Outcome {
        let text = self.without_marks()?;
        self.return_string(text)
    }

    fn change_case(&mut self, case: Case) -> Outcome {
        let text = self.string(0)?;
        let encoding = self.encoding();
        self.return_string(change_case(&text, case, LONGEST_RESULT, encoding))
    }
}
