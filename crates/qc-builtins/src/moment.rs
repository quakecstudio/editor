// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! A date and time as C's `strftime` writes it.

use jiff::tz::Offset;
use jiff::{Timestamp, ZonedDateTime};

/// The conversions that stand for others in the C locale, and those.
const COMBINED: [(u8, &[u8]); 9] = [
    (b'c', b"%a %b %e %H:%M:%S %Y"),
    (b'D', b"%m/%d/%y"),
    (b'F', b"%Y-%m-%d"),
    (b'h', b"%b"),
    (b'r', b"%I:%M:%S %p"),
    (b'R', b"%H:%M"),
    (b'T', b"%H:%M:%S"),
    (b'x', b"%m/%d/%y"),
    (b'X', b"%H:%M:%S"),
];

/// The conversions that give one part of a date or a time.
const PARTS: &[u8] = b"aAbBCdegGHIjklmMpSuUVwWyYz";

/// How a place tells the time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    /// How many seconds it is ahead of UTC.
    pub ahead: i32,
    /// What `%Z` gives.
    pub name: String,
}

impl Default for Zone {
    /// UTC, by the name that C's `gmtime` gives it.
    fn default() -> Self {
        Self {
            ahead: 0,
            name: "GMT".to_owned(),
        }
    }
}

/// A moment, as a place tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// In seconds since 1970.
    pub time: i64,
    pub zone: Zone,
}

impl Moment {
    /// The date and the time of day; the start of 1970 for a time that is no date.
    #[must_use]
    pub fn date(&self) -> ZonedDateTime {
        let time = Timestamp::from_second(self.time).unwrap_or(Timestamp::UNIX_EPOCH);
        let ahead = Offset::from_seconds(self.zone.ahead).unwrap_or(Offset::UTC);
        time.to_zoned_datetime(ahead.to_time_zone())
    }

    /// C's `strftime` in the C locale into `room` bytes: each conversion its text, `%%` a `%`, and
    /// any other `%` sequence as written. Empty when the text and its end do not fit, as `strftime`
    /// then returns 0.
    #[must_use]
    pub fn strftime(&self, format: &[u8], room: usize) -> Vec<u8> {
        let mut text = Vec::new();
        self.write(format, &mut text);
        if text.len() >= room {
            text.clear();
        }
        text
    }

    fn write(&self, format: &[u8], text: &mut Vec<u8>) {
        let mut bytes = format.iter().copied();
        while let Some(byte) = bytes.next() {
            if byte != b'%' {
                text.push(byte);
                continue;
            }
            let Some(conversion) = bytes.next() else {
                text.push(b'%');
                return;
            };
            let combined = COMBINED.iter().find(|(own, _)| *own == conversion);
            match (conversion, combined) {
                (_, Some((_, parts))) => self.write(parts, text),
                (b'%', _) => text.push(b'%'),
                (b'n', _) => text.push(b'\n'),
                (b't', _) => text.push(b'\t'),
                (b's', _) => text.extend(self.time.to_string().into_bytes()),
                (b'Z', _) => text.extend_from_slice(self.zone.name.as_bytes()),
                (part, _) if PARTS.contains(&part) => {
                    let format = format!("%{}", char::from(part));
                    text.extend(self.date().strftime(&format).to_string().into_bytes());
                }
                (other, _) => text.extend([b'%', other]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2024-02-03 04:05:06 in a place an hour ahead.
    fn february() -> Moment {
        Moment {
            time: 1_706_929_506,
            zone: Zone {
                ahead: 3600,
                name: "CET".to_owned(),
            },
        }
    }

    // spec BUILTIN-18.7: every conversion of a date that has no part twice
    #[test]
    fn conversions_of_a_date() {
        let written = |format: &str| {
            String::from_utf8_lossy(&february().strftime(format.as_bytes(), 200)).into_owned()
        };
        assert_eq!(written("%a %A %b %B %h"), "Sat Saturday Feb February Feb");
        assert_eq!(
            written("%c|%x|%X"),
            "Sat Feb  3 04:05:06 2024|02/03/24|04:05:06"
        );
        assert_eq!(written("%C %d %e %j %m %y %Y"), "20 03  3 034 02 24 2024");
        assert_eq!(written("%D %F %R %T"), "02/03/24 2024-02-03 04:05 04:05:06");
        assert_eq!(
            written("%H %I %k %l %M %p %S %r"),
            "04 04  4  4 05 AM 06 04:05:06 AM"
        );
        assert_eq!(written("%g %G %u %U %V %w %W"), "24 2024 6 04 05 6 05");
        assert_eq!(written("%s %z %Z%n%t%%"), "1706929506 +0100 CET\n\t%");
        assert_eq!(written("%Q %"), "%Q %");
    }

    // spec BUILTIN-18.7: a text that does not fit is empty
    #[test]
    fn a_text_that_does_not_fit() {
        assert_eq!(february().strftime(b"%F", 11), b"2024-02-03");
        assert_eq!(february().strftime(b"%F", 10), b"");
    }

    // spec BUILTIN-18.7: a time that is no date is the start of 1970
    #[test]
    fn a_time_that_is_no_date() {
        let moment = Moment {
            time: i64::MAX,
            zone: Zone::default(),
        };
        assert_eq!(moment.strftime(b"%F %Z", 20), b"1970-01-01 GMT");
    }
}
