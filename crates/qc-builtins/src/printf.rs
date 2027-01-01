// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2016      Spike
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, PF_sprintf_internal, PF_sprintf

//! vkQuake's `sprintf` builtin: its directive reader and the C `printf` conversions it hands
//! each directive to (BUILTIN-18.8).
//!
//! The directive reader follows `PF_sprintf_internal`: an argument position `N$`, flags, a
//! width and precision that may come from arguments, length letters that choose between a
//! float and an integer argument, and FTE's `%S` and `%v`. Each conversion is then written as
//! glibc's `printf` writes it, into vkQuake's 1024-byte temporary string.

pub(crate) mod convert;
mod directive;

use directive::Reader;

use crate::{BuiltinError, STRINGTEMP_LENGTH};

/// The arguments `sprintf` reads, `OFS_PARM0 + 3 * n` and the slots after it.
pub(crate) trait Args {
    /// The call's argument count, `qcvm->argc`.
    fn count(&self) -> usize;
    /// The bits of slot `offset` of argument `arg`, 0 for a slot the progs does not have.
    fn word(&self, arg: usize, offset: usize) -> u32;
    /// Argument `arg` as a string, `G_STRING`.
    ///
    /// # Errors
    ///
    /// The error for a value that is no string (BUILTIN-2.8).
    fn string(&mut self, arg: usize) -> Result<Vec<u8>, BuiltinError>;

    /// The bytes of the buffer written to, its terminator included.
    fn size(&self) -> usize {
        STRINGTEMP_LENGTH
    }

    /// `%S`'s argument, quoted for tokenizing.
    fn quoted(&mut self, text: &[u8]) -> Vec<u8> {
        convert::quoted(text)
    }

    /// The text of the character `code`, `%c`'s.
    fn character(&mut self, code: u32) -> Vec<u8> {
        vec![code.to_le_bytes()[0]]
    }

    /// `text` where a width counts characters; `None` where it counts bytes.
    fn aligned(&mut self, _text: &[u8], _how: Aligned) -> Option<Vec<u8>> {
        None
    }

    /// Told that the format is wrong, from its directive `rest` on.
    fn refuse(&mut self, _rest: &[u8]) {}
}

/// How a text is made as wide as its directive says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Aligned {
    pub(crate) side: Side,
    pub(crate) width: usize,
    /// The most of the text that is written.
    pub(crate) precision: Option<usize>,
}

/// Where a text stands in its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

impl Side {
    /// `text` with `spaces` on its other side.
    pub(crate) fn pad(self, text: &[u8], spaces: usize) -> Vec<u8> {
        let spaces = vec![b' '; spaces];
        match self {
            Self::Left => [text, &spaces].concat(),
            Self::Right => [&spaces, text].concat(),
        }
    }
}

/// The output buffer, which keeps what fits before its terminator, as `q_snprintf` and the
/// verbatim copy do.
struct Out {
    size: usize,
    bytes: Vec<u8>,
}

impl Out {
    /// Whether a directive is written: `if (o < end - 1)`.
    fn has_room(&self) -> bool {
        self.bytes.len() < self.size.saturating_sub(1)
    }

    /// Appends what `q_snprintf (o, end - o, ...)` then `o += strlen (o)` keep of `text`: as
    /// much as fits before the terminator, up to its first NUL.
    fn write(&mut self, text: &[u8]) {
        let room = self.size.saturating_sub(1).saturating_sub(self.bytes.len());
        let kept = text.get(..room.min(text.len())).unwrap_or(text);
        let end = kept.iter().position(|&b| b == 0).unwrap_or(kept.len());
        self.bytes
            .extend_from_slice(kept.get(..end).unwrap_or(kept));
    }
}

/// `sprintf(format, ...)`'s text, `PF_sprintf_internal (format, firstarg, ...)` (BUILTIN-18.8).
///
/// # Errors
///
/// The string error of a `%s` or `%S` argument that is no string.
pub(crate) fn sprintf(
    format: &[u8],
    first: usize,
    args: &mut dyn Args,
) -> Result<Vec<u8>, BuiltinError> {
    let mut out = Out {
        size: args.size(),
        bytes: Vec::new(),
    };
    let mut reader = Reader {
        format,
        at: 0,
        first,
        next_arg: first,
    };
    loop {
        match reader.peek() {
            0 => break,
            b'%' => {
                let from = reader.at;
                reader.at = reader.at.saturating_add(1);
                if reader.peek() == b'%' {
                    if out.has_room() {
                        out.bytes.push(b'%');
                    }
                    reader.at = reader.at.saturating_add(1);
                    continue;
                }
                let is_written = match reader.directive(args) {
                    Some(directive) if out.has_room() => {
                        directive.convert(&reader, args, &mut out)?
                    }
                    Some(_) => true,
                    None => false,
                };
                if !is_written {
                    args.refuse(format.get(from..).unwrap_or_default());
                    break;
                }
                reader.at = reader.at.saturating_add(1);
            }
            byte => {
                if out.has_room() {
                    out.bytes.push(byte);
                }
                reader.at = reader.at.saturating_add(1);
            }
        }
    }
    Ok(out.bytes)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use super::{Args, sprintf};
    use crate::{BuiltinError, RuntimeError};

    /// Arguments 1 and up, each a float, an integer, a vector or a string.
    #[derive(Clone, Copy)]
    enum Arg {
        F(f32),
        I(i32),
        V([f32; 3]),
        S(&'static str),
        Bad,
    }

    struct Fixed(Vec<Arg>);

    impl Args for Fixed {
        fn count(&self) -> usize {
            self.0.len() + 1
        }

        fn word(&self, arg: usize, offset: usize) -> u32 {
            match self.0[arg - 1] {
                Arg::F(f) if offset == 0 => f.to_bits(),
                Arg::I(i) if offset == 0 => i.cast_unsigned(),
                Arg::V(v) => v[offset].to_bits(),
                Arg::F(_) | Arg::I(_) | Arg::S(_) | Arg::Bad => 0,
            }
        }

        fn string(&mut self, arg: usize) -> Result<Vec<u8>, BuiltinError> {
            match self.0[arg - 1] {
                Arg::S(s) => Ok(s.as_bytes().to_vec()),
                Arg::F(_) | Arg::I(_) | Arg::V(_) | Arg::Bad => {
                    Err(BuiltinError::from(RuntimeError::InvalidString))
                }
            }
        }
    }

    fn print(format: &str, args: &[Arg]) -> String {
        let text = sprintf(format.as_bytes(), 1, &mut Fixed(args.to_vec())).unwrap();
        String::from_utf8(text).unwrap()
    }

    // spec BUILTIN-18.8: each conversion is written as C's printf writes it (the expected texts
    // are a C program's output for the format vkQuake builds), a numeric argument a float unless
    // `l`, `i` or `p` makes it an integer
    #[test]
    fn conversions_are_written_as_c_writes_them() {
        use Arg::{F, I, S, V};
        for (format, args, expected) in [
            ("%5.2f", vec![F(3.25)], " 3.25"),
            ("%-5d|", vec![F(42.0)], "42   |"),
            ("%05d", vec![F(-42.0)], "-0042"),
            ("%x", vec![F(255.0)], "ff"),
            ("%#x", vec![F(255.0)], "0xff"),
            ("%#o", vec![F(8.0)], "010"),
            ("%e", vec![F(12345.678)], "1.234568e+04"),
            ("%g", vec![F(0.0001)], "0.0001"),
            ("%g", vec![F(0.00001)], "1e-05"),
            ("%g", vec![F(1.25e8)], "1.25e+08"),
            ("%.3s", vec![S("abcdef")], "abc"),
            ("%c", vec![F(65.0)], "A"),
            ("%+d", vec![F(5.0)], "+5"),
            ("% d", vec![F(5.0)], " 5"),
            ("%.0f", vec![F(2.5)], "2"),
            ("%.0f", vec![F(3.5)], "4"),
            ("%v", vec![V([1.0, 2.5, -3.0])], "1 2.5 -3"),
            ("%f", vec![F(f32::NAN)], "nan"),
            ("%f", vec![F(-f32::NAN)], "-nan"),
            ("%f", vec![F(f32::NEG_INFINITY)], "-inf"),
            ("%08f", vec![F(f32::INFINITY)], "     inf"),
            ("%.0d", vec![F(0.0)], ""),
            ("%6.3d", vec![F(7.0)], "   007"),
            ("%.0e", vec![F(1.5)], "2e+00"),
            ("%#.0e", vec![F(1.5)], "2.e+00"),
            ("%#.3g", vec![F(1.0)], "1.00"),
            ("%.3g", vec![F(1.0)], "1"),
            ("%G", vec![F(1e-10)], "1E-10"),
            ("%E", vec![F(0.0)], "0.000000E+00"),
            ("%g", vec![F(100_000.0)], "100000"),
            ("%g", vec![F(1_000_000.0)], "1e+06"),
            ("%.1f", vec![F(0.25)], "0.2"),
            ("%lu", vec![I(-1)], "4294967295"),
            ("%#10lX", vec![I(48879)], "    0XBEEF"),
            ("%-12.2e|", vec![F(-0.0)], "-0.00e+00   |"),
            ("%i", vec![I(-7)], "-7"),
            ("%d", vec![F(3.9)], "3"),
            ("%p", vec![I(255)], "000000ff"),
        ] {
            assert_eq!(print(format, &args), expected, "{format}");
        }
    }

    // spec BUILTIN-18.8: `N$` names an argument, `*` takes the width or precision from one, a
    // negative width is left-justified, and a missing argument is 0 or empty
    #[test]
    fn arguments_are_taken_by_position_and_star() {
        use Arg::{F, S};
        assert_eq!(print("%2$s %1$s", &[S("a"), S("b")]), "b a");
        assert_eq!(print("%*d|", &[F(4.0), F(7.0)]), "   7|");
        assert_eq!(print("%*d|", &[F(-4.0), F(7.0)]), "7   |");
        assert_eq!(print("%.*f", &[F(1.0), F(2.25)]), "2.2");
        assert_eq!(print("%*1$d|", &[F(3.0)]), "  3|");
        assert_eq!(print("%d %s|", &[]), "0 |");
        assert_eq!(print("%0d", &[F(5.0)]), "5");
        assert_eq!(print("%3$d", &[F(1.0), F(2.0), F(3.0)]), "3");
    }

    // spec BUILTIN-18.8: `%%` is a `%`; an invalid directive, an unknown letter and a
    // trailing `%` end the text there
    #[test]
    fn a_bad_directive_ends_the_text() {
        use Arg::F;
        assert_eq!(print("100%%", &[]), "100%");
        assert_eq!(print("a%.fb", &[F(1.0)]), "a");
        assert_eq!(print("a%Qb", &[F(1.0)]), "a");
        assert_eq!(print("a%Ib", &[F(1.0)]), "a");
        assert_eq!(print("a%", &[]), "a");
        assert_eq!(print("a%*5d", &[F(1.0)]), "a");
    }

    // spec BUILTIN-18.8: %S quotes its string, escaping a line break or quote; %c of 0 writes
    // only the padding before it; the text stops short of 1024 bytes
    #[test]
    fn quoting_nul_and_the_buffer() {
        use Arg::{F, S};
        assert_eq!(print("%S", &[S("ab")]), "\"ab\"");
        assert_eq!(print("%S", &[S("a\"b\n")]), "\\\"a\\\"b\\n\"");
        assert_eq!(print("[%3c]", &[F(0.0)]), "[  ]");
        let long = "x".repeat(1100);
        let long: &'static str = Box::leak(long.into_boxed_str());
        assert_eq!(print("%s", &[S(long)]).len(), 1023);
        assert_eq!(print("%2000d", &[F(1.0)]).len(), 1023);
        // The digits of a number below 0.1 start later, and its places are still no more than Rust takes.
        for format in ["%.65535g", "%.99999g"] {
            assert!(print(format, &[F(0.01)]).starts_with("0.0099999997"));
            assert!(print(format, &[F(0.000_123)]).starts_with("0.000123"));
        }
        // A directive that has no room left is not looked at.
        assert_eq!(print("%2000d%s", &[F(1.0), Arg::Bad]).len(), 1023);
    }

    // spec BUILTIN-18.8: the reader's corners: a `0` width is no width, so the flags still
    // follow it; a `0` among the flags zero-pads; `h`, `q` and the C length letters choose the
    // argument's kind without ending the directive; a wide integer is two argument slots; a
    // `*` width of 0 leaves `%p` at no width; a precision of 0 clears only a zero; `%v` is
    // three `%g` and `%V` three `%G`; and `%S` escapes a carriage return
    #[test]
    fn the_reader_s_corners() {
        use Arg::{F, I, S, V};
        let wide = V([f32::from_bits(1), f32::from_bits(2), 0.0]);
        for (format, args, expected) in [
            ("%0-3d|", vec![F(5.0)], "5  |"),
            ("% 05d", vec![F(5.0)], " 0005"),
            ("%hi", vec![F(3.0)], "3"),
            ("%zd%jd%td", vec![F(1.0), F(2.0), F(3.0)], "123"),
            ("%qld", vec![wide], "8589934593"),
            ("%qlx", vec![wide], "200000001"),
            ("%*p|", vec![F(0.0), I(255)], "ff|"),
            ("%*p|", vec![F(-3.0), I(255)], "ff |"),
            ("%.0d", vec![F(5.0)], "5"),
            ("%.0u", vec![F(5.0)], "5"),
            ("%.0x", vec![F(0.0)], ""),
            ("%#x", vec![F(0.0)], "0"),
            ("%u", vec![F(1e19)], "9999999980506447872"),
            (
                "%v",
                vec![V([1e-10, f32::NAN, f32::INFINITY])],
                "1e-10 nan inf",
            ),
            (
                "%V",
                vec![V([1e-10, f32::NAN, f32::INFINITY])],
                "1E-10 NAN INF",
            ),
            ("%S", vec![S("a\rb")], "\\\"a\\rb\""),
        ] {
            assert_eq!(print(format, &args), expected, "{format}");
        }
    }

    // spec BUILTIN-18.8: a `%%` or a plain byte at the buffer's end is dropped like a
    // conversion: the text never passes 1023 bytes
    #[test]
    fn the_buffer_s_end_drops_every_kind_of_byte() {
        let full = "x".repeat(1023);
        let over = "x".repeat(1030);
        assert_eq!(print(&format!("{full}%%"), &[]).len(), 1023);
        assert_eq!(print(&format!("{full}y"), &[]).len(), 1023);
        assert_eq!(print(&over, &[]).len(), 1023);
        assert!(print(&format!("{full}%%"), &[]).ends_with('x'));
    }

    // spec BUILTIN-18.8: a string argument that is no string is the string error
    #[test]
    fn a_bad_string_is_an_error() {
        let error = sprintf(b"%s", 1, &mut Fixed(vec![Arg::Bad])).unwrap_err();
        assert_eq!(error, BuiltinError::from(RuntimeError::InvalidString));
    }
}
