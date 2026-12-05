// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, StringToFilter, SV_AddIP_f, SV_RemoveIP_f, SV_ListIP_f, SV_WriteIP_f, SV_SendBan, SV_FilterPacket

//! QuakeWorld's address filters (`docs/spec/quakeworld.md`, QW-23.3): the operator's
//! `addip`, `removeip`, `listip` and `writeip`, and the check every packet the server reads
//! passes, which bans the addresses listed, or with `filterban` 0 every other.

use super::World;
use crate::clients::connection::NetAdr;
use crate::host_commands::{Words, atoi};
use qc_vm::convert::float_to_int;

/// `MAX_IPFILTERS`.
const MAX_IPFILTERS: usize = 1024;
/// `0xffffffff`, the `compare` of a free entry, `addip`'s to take.
const FREE: [u8; 4] = [u8::MAX; 4];
/// A byte the mask keeps, `m[i] = 255;`.
const KEPT: u8 = u8::MAX;

/// `ipfilter_t`: the bytes of an address an entry compares, and what it compares them with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct IpFilter {
    mask: [u8; 4],
    compare: [u8; 4],
}

impl IpFilter {
    /// `(in & ipfilters[i].mask) == ipfilters[i].compare` of the address `ip`.
    fn matches(self, ip: [u8; 4]) -> bool {
        ip.iter()
            .zip(self.mask)
            .map(|(byte, mask)| byte & mask)
            .eq(self.compare)
    }

    /// `StringToFilter (s, f)`: up to four numbers, each the digits at the text's start, `atoi`
    /// of them cut to a byte and masked when not 0, then any one byte passed over; text that does
    /// not start with a digit where a number is wanted is bad.
    fn from_text(text: &[u8]) -> Result<Self, BadFilter<'_>> {
        let mut filter = Self::default();
        let mut rest = text;
        for (b, m) in filter.compare.iter_mut().zip(&mut filter.mask) {
            if !rest.first().is_some_and(u8::is_ascii_digit) {
                return Err(BadFilter(rest));
            }
            let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
            let (number, after) = rest.split_at(digits);
            // `b[i] = atoi(num);`: a byte's store keeps the low eight bits.
            *b = atoi(number).to_le_bytes().first().copied().unwrap_or(0);
            if *b != 0 {
                *m = KEPT;
            }
            let Some((_, after)) = after.split_first() else {
                break;
            };
            rest = after;
        }
        Ok(filter)
    }
}

/// `ipfilters` up to `numipfilters`, which no level clears.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IpFilters(Vec<IpFilter>);

/// Why `StringToFilter` read no filter: the text left where a number was wanted.
struct BadFilter<'a>(&'a [u8]);

impl BadFilter<'_> {
    /// `"Bad filter address: %s\n"` of the text left.
    fn message(&self) -> Vec<u8> {
        let mut line = b"Bad filter address: ".to_vec();
        line.extend_from_slice(self.0);
        line.push(b'\n');
        line
    }
}

impl IpFilters {
    /// `SV_FilterPacket` (QW-23.3): whether a packet from `from` is refused, `return
    /// filterban.value;` for an address an entry matches, the float truncated to the
    /// `qboolean`, and `return !filterban.value;` for any other.
    pub(crate) fn refuses(&self, from: NetAdr, filterban: f32) -> bool {
        if self.0.iter().any(|filter| filter.matches(from.ip())) {
            return float_to_int(filterban) != 0;
        }
        filterban == 0.0
    }
}

impl World {
    /// `SV_FilterPacket` and `SV_SendBan` (QW-23.3): whether a packet from `from` is
    /// refused, which is then answered `"\nbanned.\n"` as `A2C_PRINT` and read no further.
    pub(super) fn filtered(&mut self, from: NetAdr) -> bool {
        let filterban = self.setting_value("filterban");
        if !self.builtins.quakeworld.filters.refuses(from, filterban) {
            return false;
        }
        self.print_back(from, b"\nbanned.\n");
        true
    }

    /// `SV_AddIP_f` (QW-23.3): the first free entry, or a new one while there are fewer
    /// than 1024, set to the argument's filter, or freed again when it is bad.
    pub(super) fn addip_operator(&mut self, words: &Words) {
        let filters = &mut self.builtins.quakeworld.filters.0;
        let at = match filters.iter().position(|f| f.compare == FREE) {
            Some(at) => at,
            None if filters.len() == MAX_IPFILTERS => {
                self.print("IP filter list is full\n");
                return;
            }
            None => {
                filters.push(IpFilter::default());
                filters.len().saturating_sub(1)
            }
        };
        let text = words.argv.get(1).map_or(&b""[..], Vec::as_slice);
        let filter = match IpFilter::from_text(text) {
            Ok(filter) => filter,
            Err(bad) => {
                self.print(bad.message());
                // `ipfilters[i].compare = 0xffffffff;`, its mask as it was.
                let mut freed = self
                    .builtins
                    .quakeworld
                    .filters
                    .0
                    .get(at)
                    .copied()
                    .unwrap_or_default();
                freed.compare = FREE;
                freed
            }
        };
        if let Some(entry) = self.builtins.quakeworld.filters.0.get_mut(at) {
            *entry = filter;
        }
    }

    /// `SV_RemoveIP_f` (QW-23.3): the first entry with the argument's mask and compare
    /// removed, the rest moved down, or `"Didn't find %s.\n"`.
    pub(super) fn removeip_operator(&mut self, words: &Words) {
        let text = words.argv.get(1).map_or(&b""[..], Vec::as_slice);
        let filter = match IpFilter::from_text(text) {
            Ok(filter) => filter,
            Err(bad) => {
                self.print(bad.message());
                return;
            }
        };
        let filters = &mut self.builtins.quakeworld.filters.0;
        if let Some(at) = filters.iter().position(|f| *f == filter) {
            filters.remove(at);
            self.print("Removed.\n");
            return;
        }
        let mut line = b"Didn't find ".to_vec();
        line.extend_from_slice(text);
        line.extend_from_slice(b".\n");
        self.print(line);
    }

    /// `SV_ListIP_f` (QW-23.3): `"Filter list:\n"`, then each entry's compare,
    /// `"%3i.%3i.%3i.%3i\n"`.
    pub(super) fn listip_operator(&mut self) {
        self.print("Filter list:\n");
        let lines: Vec<String> = self
            .builtins
            .quakeworld
            .filters
            .0
            .iter()
            .map(|f| {
                let [a, b, c, d] = f.compare;
                format!("{a:3}.{b:3}.{c:3}.{d:3}\n")
            })
            .collect();
        for line in lines {
            self.print(line);
        }
    }

    /// `SV_WriteIP_f` (QW-23.3): `listip.cfg` under `com_gamedir` written with an `addip`
    /// line of each entry's compare, `"Couldn't open %s\n"` when it cannot be.
    pub(super) fn writeip_operator(&mut self) {
        let name = format!("{}/listip.cfg", self.builtins.quakeworld.gamedir.path());
        self.print(format!("Writing {name}.\n"));
        let files = &self.builtins.quakeworld.files.0;
        if files.create(&name).is_err() {
            self.print(format!("Couldn't open {name}\n"));
            return;
        }
        for filter in &self.builtins.quakeworld.filters.0 {
            let [a, b, c, d] = filter.compare;
            files.append(&name, format!("addip {a}.{b}.{c}.{d}\n").as_bytes());
        }
    }
}

#[cfg(test)]
mod tests;
