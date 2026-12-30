// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_cl_gethostcachevalue, PF_cl_resethostcachemasks, PF_cl_sethostcachemaskstring, PF_cl_sethostcachemasknumber, PF_cl_resorthostcache, PF_cl_sethostcachesort, PF_cl_refreshhostcache, PF_cl_gethostcachenumber, PF_cl_gethostcachestring, PF_cl_gethostcacheindexforkey, PF_cl_addwantedhostcachekey, PF_cl_getextresponse
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/net_master.c, Master_KeyForName, Master_SetSortField, Master_ReadKeyFloat, Master_ReadKeyString

//! The list of servers that a program may show (CSM-26). This client asks no other computer for
//! servers, so the list is always empty.

use qc_builtins::fte::Function;
use qc_vm::RunError;
use qc_vm::convert::int_to_float;

use crate::fteqw::map::MapCall;
use crate::user_commands::atoi;

/// `Master_KeyForName`: what is known of a server, with the numbers of `hostcachekey_t`.
const KEYS: [(&[u8], i32); 26] = [
    (b"map", 1),
    (b"ping", 0),
    (b"name", 2),
    (b"hostname", 2),
    (b"address", 3),
    (b"cname", 3),
    (b"maxplayers", 5),
    (b"numplayers", 4),
    (b"freeplayers", 7),
    (b"freeslots", 7),
    (b"gamedir", 6),
    (b"game", 6),
    (b"*gamedir", 6),
    (b"basegame", 8),
    (b"flags", 9),
    (b"mod", 12),
    (b"protocol", 13),
    (b"numbots", 14),
    (b"numhumans", 16),
    (b"numspectators", 15),
    (b"qcstatus", 17),
    (b"isfavorite", 19),
    (b"islocal", 20),
    (b"isproxy", 21),
    (b"category", 18),
    (b"serverinfo", 22),
];
/// `SLKEY_TOOMANY`, `SLKEY_PLAYER0` and `SLKEY_CUSTOM`.
const TOO_MANY: i32 = 23;
const FIRST_PLAYER: i32 = 24;
const FIRST_CUSTOM: i32 = 279;
/// `SLIST_MAXKEYS`.
const MOST_KEYS: usize = 64;

/// `SLIST_SORTFIELD` and `SLIST_SORTDESCENDING`.
const SORT_FIELD: i32 = 6;
const SORT_DESCENDING: i32 = 7;

/// How the program wants the servers listed.
#[derive(Clone, Debug, Default)]
pub(super) struct ServerList {
    /// `slist_keyname`: the keys that programs have made numbers for.
    keys: Vec<Vec<u8>>,
    sort_field: i32,
    sort_flags: i32,
}

impl ServerList {
    /// `Master_KeyForName`: the number of `key`, which may be a new one.
    fn number(&mut self, key: &[u8]) -> i32 {
        if let Some((_, number)) = KEYS.iter().find(|(name, _)| *name == key) {
            return *number;
        }
        if let Some(player) = key.strip_prefix(b"player") {
            return atoi(player).wrapping_add(FIRST_PLAYER);
        }
        // A full list does not even know its own keys any more.
        if self.keys.len() == MOST_KEYS {
            return TOO_MANY;
        }
        let known = self.keys.iter().position(|name| name == key);
        let place = known.unwrap_or_else(|| {
            self.keys.push(key.to_vec());
            self.keys.len().saturating_sub(1)
        });
        i32::try_from(place).map_or(TOO_MANY, |place| place.saturating_add(FIRST_CUSTOM))
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one of the list of servers.
    pub(super) fn server_browser(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ClGethostcachevalue => self.gethostcachevalue(),
            Function::ClResethostcachemasks
            | Function::ClSethostcachemaskstring
            | Function::ClSethostcachemasknumber
            | Function::ClResorthostcache
            | Function::ClRefreshhostcache => Ok(()),
            Function::ClSethostcachesort => self.sethostcachesort(),
            Function::ClGethostcachenumber => self.give(-1.0),
            Function::ClGethostcachestring => self.give_text(Vec::new()),
            Function::ClGethostcacheindexforkey | Function::ClAddwantedhostcachekey => {
                self.gethostcacheindexforkey()
            }
            Function::ClGetextresponse => self.give_int(0),
            _ => return None,
        })
    }

    fn gethostcachevalue(&mut self) -> Result<(), RunError> {
        let asked = self.int_of(0)?;
        let mut world = self.world();
        let list = &world.side().server_list;
        let value = match asked {
            SORT_FIELD => list.sort_field,
            SORT_DESCENDING => list.sort_flags & 1,
            // There are no servers, and none was asked.
            _ => 0,
        };
        self.give(int_to_float(value))
    }

    fn sethostcachesort(&mut self) -> Result<(), RunError> {
        let (field, flags) = (self.int_of(0)?, self.int_of(1)?);
        let mut world = self.world();
        let list = &mut world.side().server_list;
        (list.sort_field, list.sort_flags) = (field, flags);
        Ok(())
    }

    fn gethostcacheindexforkey(&mut self) -> Result<(), RunError> {
        let key = self.text(0)?;
        let number = self.world().side().server_list.number(&key);
        self.give(int_to_float(number))
    }
}
