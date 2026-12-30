// SPDX-License-Identifier: GPL-3.0-or-later

//! Dates and times as FTE writes them.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::Offset;

/// The date and time `zone` seconds ahead of UTC, `time` seconds after 1970 began; 1970 for a time
/// that is no date.
fn date_of(time: i64, zone: i32) -> DateTime {
    let time = Timestamp::from_second(time).unwrap_or(Timestamp::UNIX_EPOCH);
    Offset::from_seconds(zone)
        .unwrap_or(Offset::UTC)
        .to_datetime(time)
}

/// When a file was written, as `search_getfilemtime` gives it (FTEBI-12.4).
#[must_use]
pub fn written(time: i64, zone: i32) -> Vec<u8> {
    date_of(time, zone)
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
        .into_bytes()
}
