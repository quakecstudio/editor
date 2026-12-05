// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_CurrentTime, QCC_PR_PopenMacro, QCC_PR_CheckBuiltinCompConst

//! What a build reads of the machine it runs on: the time `__TIME__` and `__DATE__` are written
//! from, the C library's `rand ()` that `__RAND__` draws, and the `git` commands the `__GIT...__`
//! constants run (FTEF-14.83 to FTEF-14.87).

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// The environment variable that fixes a build's time, as seconds from the epoch shown in UTC
/// (FTEF-14.84).
const SOURCE_DATE_EPOCH: &str = "SOURCE_DATE_EPOCH";

/// `"\"%H:%M\""` (FTEF-14.83).
const TIME_FORMAT: &str = "\"%H:%M\"";
/// `"\"%a %d %b %Y\""` (FTEF-14.83).
const DATE_FORMAT: &str = "\"%a %d %b %Y\"";

/// The time a build's `__TIME__` and `__DATE__` are written from (FTEF-14.83).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildTime(jiff::civil::DateTime);

impl BuildTime {
    /// The time `at`, as it is shown.
    #[must_use]
    pub const fn new(at: jiff::civil::DateTime) -> Self {
        Self(at)
    }

    /// `QCC_CurrentTime`: the seconds `SOURCE_DATE_EPOCH` gives, read as `strtoull (env, NULL,
    /// 0)` reads them, shown in UTC when they are not 0; else the time now, shown in the
    /// machine's own time zone (FTEF-14.84).
    #[must_use]
    pub fn of_machine() -> Self {
        let fixed = std::env::var(SOURCE_DATE_EPOCH)
            .ok()
            .and_then(|text| Self::of_epoch_text(&text));
        fixed.unwrap_or_else(|| Self(jiff::ZonedDateTime::now().datetime()))
    }

    /// The time `SOURCE_DATE_EPOCH`'s `text` gives, none when it is empty or reads as 0. A time
    /// past what a calendar holds is none too: `gmtime` gives no time for it, and FTEQCC then
    /// reads through a null pointer (FTEF-14.84).
    fn of_epoch_text(text: &str) -> Option<Self> {
        let seconds = i64::from_ne_bytes(strtoull(text.as_bytes()).to_ne_bytes());
        if seconds == 0 {
            return None;
        }
        let at = jiff::Timestamp::from_second(seconds).ok()?;
        Some(Self(
            at.to_zoned_datetime(jiff::tz::TimeZone::UTC).datetime(),
        ))
    }

    /// `__TIME__`'s text: `"HH:MM"`.
    fn time_text(self) -> Vec<u8> {
        self.0.strftime(TIME_FORMAT).to_string().into_bytes()
    }

    /// `__DATE__`'s text: `"Ddd DD Mmm YYYY"`.
    fn date_text(self) -> Vec<u8> {
        self.0.strftime(DATE_FORMAT).to_string().into_bytes()
    }
}

/// The base after a `0x` or `0X`.
const HEXADECIMAL: u32 = 16;
/// The base after a leading `0`.
const OCTAL: u32 = 8;
/// The base of any other number.
const DECIMAL: u32 = 10;

/// `strtoull (s, NULL, 0)`: leading white space, a sign, then a base read from the prefix
/// (`0x` or `0X` hexadecimal, `0` octal, else decimal), as many digits as the base takes, a
/// value past the range saturating, and a `-` negating it modulo 2 to the 64th.
fn strtoull(text: &[u8]) -> u64 {
    let mut rest = text
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
        .and_then(|start| text.get(start..))
        .unwrap_or_default();
    let negative = rest.first() == Some(&b'-');
    if matches!(rest.first(), Some(b'-' | b'+')) {
        rest = rest.get(1..).unwrap_or_default();
    }
    let hex_digits = rest
        .get(2..)
        .filter(|after| after.first().is_some_and(u8::is_ascii_hexdigit));
    let (base, digits) = match (rest, hex_digits) {
        ([b'0', b'x' | b'X', ..], Some(after)) => (HEXADECIMAL, after),
        ([b'0', ..], _) => (OCTAL, rest),
        _ => (DECIMAL, rest),
    };
    let mut value: u64 = 0;
    let mut saturated = false;
    for &byte in digits {
        let Some(digit) = char::from(byte).to_digit(base) else {
            break;
        };
        match value
            .checked_mul(u64::from(base))
            .and_then(|scaled| scaled.checked_add(u64::from(digit)))
        {
            Some(next) => value = next,
            None => saturated = true,
        }
    }
    match (saturated, negative) {
        (true, _) => u64::MAX,
        (false, true) => value.wrapping_neg(),
        (false, false) => value,
    }
}

/// The words of glibc's `random` state for its default `TYPE_3` generator (`DEG_3`).
const GLIBC_DEGREE: usize = 31;
/// glibc's `SEP_3`: how far behind the newest word the other word added is.
const GLIBC_SEPARATION: usize = 3;
/// The outputs `__srandom_r` discards after seeding: `10 * DEG_3`.
const GLIBC_DISCARDED: usize = 310;
/// The Park-Miller multiplier both glibc's seeding and Apple's `rand` use.
const PARK_MILLER: i64 = 16_807;
/// 2 to the 31st less 1, their modulus.
const PARK_MILLER_MODULUS: i64 = 2_147_483_647;
/// The modulus divided by the multiplier, Schrage's `q`.
const SCHRAGE_Q: i64 = 127_773;
/// The modulus modulo the multiplier, Schrage's `r`.
const SCHRAGE_R: i64 = 2_836;
/// The seed Apple's `rand` takes in place of 0.
const APPLE_ZERO_SEED: u32 = 123_459_876;
/// MSVC's `rand` multiplier.
const MSVC_MULTIPLIER: u32 = 214_013;
/// MSVC's `rand` increment.
const MSVC_INCREMENT: u32 = 2_531_011;
/// MSVC's `RAND_MAX`, the mask on its output.
const MSVC_RAND_MAX: u32 = 0x7fff;
/// The bits MSVC's output is taken above.
const MSVC_SHIFT: u32 = 16;

/// The C library's `rand ()` unseeded, which FTEQCC never seeds: the one an FTEQCC built on this
/// machine's system calls (FTEF-14.85).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CRandom {
    /// glibc's `random_r` with its `TYPE_3` additive feedback generator, seeded with 1: the
    /// words in a ring and the next to write.
    Glibc {
        /// The last [`GLIBC_DEGREE`] words.
        ring: [u32; GLIBC_DEGREE],
        /// The oldest word, which the next output replaces.
        next: usize,
    },
    /// Apple's libc: Park-Miller's minimal standard generator, seeded with 1.
    Apple(u32),
    /// MSVC's UCRT: a linear congruential generator, seeded with 1.
    Msvc(u32),
}

impl CRandom {
    /// The C library of this machine's system: MSVC's on Windows, Apple's on macOS and glibc's
    /// elsewhere.
    #[must_use]
    pub fn of_host() -> Self {
        if cfg!(windows) {
            Self::Msvc(1)
        } else if cfg!(target_vendor = "apple") {
            Self::Apple(1)
        } else {
            Self::glibc()
        }
    }

    /// glibc's generator as `srandom (1)` leaves it: the first word the seed, each next one
    /// 16807 times the one before modulo 2 to the 31st less 1, then [`GLIBC_DISCARDED`]
    /// outputs drawn and dropped.
    #[must_use]
    pub fn glibc() -> Self {
        let mut ring = [0_u32; GLIBC_DEGREE];
        let mut word: i64 = 1;
        for (at, slot) in ring.iter_mut().enumerate() {
            if at > 0 {
                word = Self::park_miller(word);
            }
            *slot = u32::try_from(word).unwrap_or(0);
        }
        // `fptr = &state[SEP_3]`, `rptr = &state[0]`: the word written is three ahead of the one
        // added to it.
        let mut random = Self::Glibc {
            ring,
            next: GLIBC_SEPARATION,
        };
        for _ in 0..GLIBC_DISCARDED {
            random.draw();
        }
        random
    }

    /// `16807 * word mod (2^31 - 1)` by Schrage's method, as glibc's seeding and Apple's
    /// `do_rand` write it: never past the range of 32 bits, and kept positive.
    fn park_miller(word: i64) -> i64 {
        let (hi, lo) = (word.div_euclid(SCHRAGE_Q), word.rem_euclid(SCHRAGE_Q));
        let next = PARK_MILLER
            .saturating_mul(lo)
            .saturating_sub(SCHRAGE_R.saturating_mul(hi));
        if next < 0 {
            next.saturating_add(PARK_MILLER_MODULUS)
        } else {
            next
        }
    }

    /// The next value `rand ()` returns.
    pub fn draw(&mut self) -> i32 {
        match self {
            Self::Glibc { ring, next } => {
                let behind = next
                    .checked_add(GLIBC_DEGREE)
                    .and_then(|at| at.checked_sub(GLIBC_SEPARATION))
                    .and_then(|at| at.checked_rem(GLIBC_DEGREE))
                    .unwrap_or(0);
                let word = ring
                    .get(*next)
                    .copied()
                    .unwrap_or(0)
                    .wrapping_add(ring.get(behind).copied().unwrap_or(0));
                if let Some(slot) = ring.get_mut(*next) {
                    *slot = word;
                }
                *next = next
                    .checked_add(1)
                    .and_then(|at| at.checked_rem(GLIBC_DEGREE))
                    .unwrap_or(0);
                i32::try_from(word >> 1).unwrap_or(0)
            }
            Self::Apple(state) => {
                let seed = if *state == 0 { APPLE_ZERO_SEED } else { *state };
                let word = Self::park_miller(i64::from(seed));
                *state = u32::try_from(word).unwrap_or(0);
                i32::try_from(word).unwrap_or(0)
            }
            Self::Msvc(state) => {
                *state = state
                    .wrapping_mul(MSVC_MULTIPLIER)
                    .wrapping_add(MSVC_INCREMENT);
                i32::try_from((*state >> MSVC_SHIFT) & MSVC_RAND_MAX).unwrap_or(0)
            }
        }
    }
}

/// The `__GIT...__` constants and the `git` command each runs (FTEF-14.86).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitConstant {
    /// `__GITURL__`: `git remote get-url origin`.
    Url,
    /// `__GITHASH__`: `git log -1 --format=%H`.
    Hash,
    /// `__GITDATE__`: `git log -1 --format=%cs`.
    Date,
    /// `__GITDATETIME__`: `git log -1 --format=%ci`.
    DateTime,
    /// `__GITDESC__`: `git describe`.
    Describe,
}

impl GitConstant {
    /// The constant a name is, none for another name.
    fn of_name(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"__GITURL__" => Self::Url,
            b"__GITHASH__" => Self::Hash,
            b"__GITDATE__" => Self::Date,
            b"__GITDATETIME__" => Self::DateTime,
            b"__GITDESC__" => Self::Describe,
            _ => return None,
        })
    }

    /// The arguments `git` is run with.
    const fn args(self) -> &'static [&'static str] {
        match self {
            Self::Url => &["remote", "get-url", "origin"],
            Self::Hash => &["log", "-1", "--format=%H"],
            Self::Date => &["log", "-1", "--format=%cs"],
            Self::DateTime => &["log", "-1", "--format=%ci"],
            Self::Describe => &["describe"],
        }
    }
}

/// Where the `__GIT...__` constants' text comes from (FTEF-14.86).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitSource {
    /// None: FTEQCC built where `popen` is not declared, as on macOS, knows no such constant.
    Unknown,
    /// `git` run in the build's working directory, as `popen` runs it.
    Run,
    /// What each command printed, given; a command not listed printed nothing.
    Given(BTreeMap<GitConstant, Vec<u8>>),
}

impl GitSource {
    /// The source on this machine's system: `git` run, except on macOS, where FTEQCC is built
    /// with no `popen`.
    #[must_use]
    pub fn of_host() -> Self {
        if cfg!(target_vendor = "apple") {
            Self::Unknown
        } else {
            Self::Run
        }
    }

    /// What `constant`'s command prints, run in `dir`; none when the constant is unknown. A
    /// `git` that cannot be run prints nothing, as the shell `popen` starts prints nothing to
    /// the pipe when it finds no `git`.
    fn output(&self, constant: GitConstant, dir: &Path) -> Option<Vec<u8>> {
        match self {
            Self::Unknown => None,
            Self::Run => {
                let mut git = Command::new("git");
                git.args(constant.args());
                if !dir.as_os_str().is_empty() {
                    git.current_dir(dir);
                }
                Some(git.output().map_or_else(|_| Vec::new(), |out| out.stdout))
            }
            Self::Given(outputs) => Some(outputs.get(&constant).cloned().unwrap_or_default()),
        }
    }
}

/// The bytes `QCC_PR_PopenMacro` reads at a time, its `temp` buffer.
const POPEN_CHUNK: usize = 65_536;
/// `retbufsize-=3; // '""\0'`, of the 256 the caller gives (FTEF-14.74).
const POPEN_ROOM: usize = 253;

/// `QCC_PR_PopenMacro`'s text of a command's `output`: in quotes, a `"`, line feed, carriage
/// return and `#` written escaped, while more than one byte of room is left; a byte 0 ends its
/// chunk of 65536; then one escaped line feed and one escaped carriage return taken off the end,
/// in that order (FTEF-14.86).
fn popen_text(output: &[u8]) -> Vec<u8> {
    let mut text = vec![b'"'];
    let mut room = POPEN_ROOM;
    for chunk in output.chunks(POPEN_CHUNK) {
        for &byte in chunk {
            if byte == 0 || room <= 1 {
                break;
            }
            let escaped = match byte {
                b'"' => b'"',
                b'\n' => b'n',
                b'\r' => b'r',
                b'#' => b'#',
                _ => {
                    text.push(byte);
                    room = room.saturating_sub(1);
                    continue;
                }
            };
            text.extend_from_slice(&[b'\\', escaped]);
            room = room.saturating_sub(2);
        }
    }
    for letter in *b"nr" {
        if text.ends_with(&[b'\\', letter]) {
            text.truncate(text.len().saturating_sub(2));
        }
    }
    text.push(b'"');
    text
}

/// What a build reads of the machine: its time, the C library's random numbers, as many drawn
/// as `__RAND__` has been used, and where the git constants come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildEnv {
    time: BuildTime,
    random: CRandom,
    git: GitSource,
}

impl BuildEnv {
    /// A build at `time` drawing from `random`, its git constants from `git`.
    #[must_use]
    pub const fn new(time: BuildTime, random: CRandom, git: GitSource) -> Self {
        Self { time, random, git }
    }

    /// This machine's: its time or `SOURCE_DATE_EPOCH`'s, its C library's `rand`, and `git`
    /// where FTEQCC runs it.
    #[must_use]
    pub fn of_machine() -> Self {
        Self::new(
            BuildTime::of_machine(),
            CRandom::of_host(),
            GitSource::of_host(),
        )
    }

    /// The text of the machine's built-in constant `name`, read in `dir`, none for another name
    /// (FTEF-14.83 to FTEF-14.87); `__RAND__` draws the next number.
    pub(crate) fn builtin_text(&mut self, name: &[u8], dir: &Path) -> Option<Vec<u8>> {
        match name {
            b"__TIME__" => Some(self.time.time_text()),
            b"__DATE__" => Some(self.time.date_text()),
            b"__RAND__" => Some(self.random.draw().to_string().into_bytes()),
            b"__QCCVER__" => Some(QCC_VERSION.as_bytes().to_vec()),
            _ => {
                let constant = GitConstant::of_name(name)?;
                self.git
                    .output(constant, dir)
                    .map(|output| popen_text(&output))
            }
        }
    }
}

/// `__QCCVER__`'s text: the compiler and its version, in quotes, where FTEQCC writes its
/// revision and build date (FTEF-14.87).
const QCC_VERSION: &str = concat!("\"QuakeC Studio ", env!("CARGO_PKG_VERSION"), "\"");

#[cfg(test)]
mod tests;
