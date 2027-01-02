// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, Info_ValueForKey, Info_RemoveKey, Info_SetValueForStarKey, Info_SetValueForKey
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, InfoBuf_IsLarge, InfoBuf_ValueForKey, InfoBuf_BlobForKey, InfoBuf_SetStarBlobKey

//! QuakeWorld's info strings (QW-9.1 to QW-9.4): the `\key\value` text the server keeps for
//! itself, `svs.info`, for the game, `localinfo`, and for each client, its `userinfo`, which
//! `infokey` reads.

use std::collections::{BTreeMap, BTreeSet};

use qc_progs::GameProfile;

use crate::userinfo::ClientSlot;

/// `MAX_INFO_STRING`, the most a client's `userinfo` holds.
pub const MAX_INFO_STRING: usize = 196;
/// `MAX_SERVERINFO_STRING`, the most the server's `svs.info` holds.
pub const MAX_SERVERINFO_STRING: usize = 512;
/// `MAX_LOCALINFO_STRING`, the most `localinfo` holds.
pub const MAX_LOCALINFO_STRING: usize = 32768;
/// The longest key or value `Info_SetValueForStarKey` takes: `if (strlen(key) > 63 ||
/// strlen(value) > 63)` refuses.
const MAX_KEY_OR_VALUE: usize = 63;
/// The separator between keys and values.
const SEPARATOR: u8 = b'\\';
/// The first byte of a key only the server sets.
const STAR: u8 = b'*';
/// `c &= 127`, the low seven bits.
const ASCII_MASK: u8 = 127;
/// The lowest byte kept when high characters are filtered, `if (c < 32 || c > 127)`.
const FIRST_PRINTABLE: u8 = 32;
/// The bytes up to this one are dropped from a new pair, `if (c > 13)`.
const LAST_DROPPED: u8 = 13;
/// A key or a value of this length is one that QuakeWorld's own messages do not carry.
const LARGE: usize = 64;
/// `sizeof(value[0])` of `InfoBuf_ValueForKey`, less the end of the text.
const LONGEST_TEXT: usize = 1023;

/// `InfoBuf_IsLarge`: whether QuakeWorld's own messages cannot carry it.
#[must_use]
pub fn is_large(part: &[u8]) -> bool {
    let is_unsafe =
        |byte: &u8| matches!(byte, 0 | 255 | b'\\' | b'"' | b'\n' | b'\r' | b'$' | b';');
    part.len() >= LARGE || part.iter().any(is_unsafe)
}

/// What a server lets a key and its value be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limits {
    /// What id's info string can hold.
    Ids,
    /// Any bytes, and as many of them as there are, as FTEQW's may be (FTEBI-34.2).
    Nothing,
}

impl Limits {
    const fn of(profile: GameProfile) -> Self {
        if profile.starts_as_fte() {
            Self::Nothing
        } else {
            Self::Ids
        }
    }
}

/// Whether a new pair keeps bytes above 127, the server's `sv_highchars` (QW-9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighChars {
    /// `sv_highchars` 0: each byte masked to seven bits and kept only from 32 to 127.
    Filtered,
    /// `sv_highchars` not 0: every byte kept.
    Kept,
    /// The client's build, `#ifndef SERVERONLY` (QW-14.4): every byte of a `name` kept; any
    /// other key's masked and kept only from 32, as [`HighChars::Filtered`] keeps them, and a
    /// `team`'s lowered.
    Client,
}

/// Why a key was not set, each `Con_Printf` of `Info_SetValueForStarKey` and
/// `Info_SetValueForKey` (QW-9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoRefusal {
    /// "Can't use keys or values with a \\".
    Backslash,
    /// "Can't use keys or values with a \"".
    Quote,
    /// "Keys and values must be < 64 characters.".
    TooLong,
    /// "Info string length exceeded".
    Exceeded,
    /// "Can't set * keys".
    StarKey,
}

impl InfoRefusal {
    /// The line id's code prints.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Backslash => "Can't use keys or values with a \\\n",
            Self::Quote => "Can't use keys or values with a \"\n",
            Self::TooLong => "Keys and values must be < 64 characters.\n",
            Self::Exceeded => "Info string length exceeded\n",
            Self::StarKey => "Can't set * keys\n",
        }
    }
}

/// What `Info_ValueForKey`'s scan found and left in its buffer.
struct Scan<'a> {
    found: Option<&'a [u8]>,
    written: Option<&'a [u8]>,
}

/// One info string and the most it holds (QW-9.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoString {
    text: Vec<u8>,
    max_size: usize,
}

impl InfoString {
    /// An empty info string that holds at most `max_size` bytes.
    #[must_use]
    pub const fn new(max_size: usize) -> Self {
        Self {
            text: Vec::new(),
            max_size,
        }
    }

    /// The info string `text`, as a client sends it, its NUL and anything after it dropped.
    #[must_use]
    pub fn of(text: &[u8], max_size: usize) -> Self {
        let end = text
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(text.len());
        Self {
            text: text.get(..end).unwrap_or_default().to_vec(),
            max_size,
        }
    }

    /// The text.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.text
    }

    /// `Info_ValueForKey` (QW-9.2): the value of the first pair whose key is `key`, compared
    /// with `strcmp`; empty when there is none, or when the text ends inside a key.
    #[must_use]
    pub fn value_for_key(&self, key: &[u8]) -> Vec<u8> {
        self.scan(key).found.map_or_default(<[u8]>::to_vec)
    }

    /// `Info_ValueForKey`'s scan for `key` (QW-9.2): the matching pair's value, and the last
    /// value it copied into its buffer, which it does for every pair it reads, the match or
    /// not; none when the text ends inside the first key.
    fn scan(&self, key: &[u8]) -> Scan<'_> {
        let mut rest = self.text.strip_prefix(&[SEPARATOR]).unwrap_or(&self.text);
        let mut written = None;
        loop {
            // A key runs to the next separator; the text ending first ends the search.
            let Some(key_end) = rest.iter().position(|&byte| byte == SEPARATOR) else {
                return Scan {
                    found: None,
                    written,
                };
            };
            let (pkey, after) = rest.split_at(key_end);
            let after = after.get(1..).unwrap_or_default();
            let value_end = after
                .iter()
                .position(|&byte| byte == SEPARATOR)
                .unwrap_or(after.len());
            let (value, tail) = after.split_at(value_end);
            written = Some(value);
            if pkey == key {
                return Scan {
                    found: Some(value),
                    written,
                };
            }
            let Some(tail) = tail.get(1..) else {
                return Scan {
                    found: None,
                    written,
                };
            };
            rest = tail;
        }
    }

    /// `Info_SetValueForStarKey`'s checks of `key` and `value` before it looks the key up.
    fn check(key: &[u8], value: &[u8]) -> Result<(), InfoRefusal> {
        if key.contains(&SEPARATOR) || value.contains(&SEPARATOR) {
            return Err(InfoRefusal::Backslash);
        }
        if key.contains(&b'"') || value.contains(&b'"') {
            return Err(InfoRefusal::Quote);
        }
        if key.len() > MAX_KEY_OR_VALUE || value.len() > MAX_KEY_OR_VALUE {
            return Err(InfoRefusal::TooLong);
        }
        Ok(())
    }

    /// `Info_RemoveKey` (QW-9.3): the first pair whose key is `key` taken out, from the
    /// separator before its key to the one after its value; nothing for a key holding a
    /// separator, which `Con_Printf ("Can't use a key with a \\\n")` refuses.
    pub fn remove_key(&mut self, key: &[u8]) {
        if key.contains(&SEPARATOR) {
            return;
        }
        let mut start = 0;
        loop {
            let mut at = start;
            if self.text.get(at) == Some(&SEPARATOR) {
                at = at.saturating_add(1);
            }
            let rest = self.text.get(at..).unwrap_or_default();
            let Some(key_end) = rest.iter().position(|&byte| byte == SEPARATOR) else {
                return;
            };
            let pkey_matches = rest.get(..key_end) == Some(key);
            let value_start = at.saturating_add(key_end).saturating_add(1);
            let after = self.text.get(value_start..).unwrap_or_default();
            let value_end = value_start.saturating_add(
                after
                    .iter()
                    .position(|&byte| byte == SEPARATOR)
                    .unwrap_or(after.len()),
            );
            if pkey_matches {
                // `strcpy (start, s);`
                self.text.drain(start..value_end);
                return;
            }
            if value_end >= self.text.len() {
                return;
            }
            start = value_end;
        }
    }

    /// `Info_RemovePrefixedKeys (start, prefix)` (QW-9.3): each pair whose key starts with
    /// `prefix` removed with [`InfoString::remove_key`], the scan starting over after each;
    /// the text ending inside a key ends it.
    pub fn remove_prefixed_keys(&mut self, prefix: u8) {
        let mut at = 0;
        loop {
            if self.text.get(at) == Some(&SEPARATOR) {
                at = at.saturating_add(1);
            }
            let rest = self.text.get(at..).unwrap_or_default();
            let Some(key_end) = rest.iter().position(|&byte| byte == SEPARATOR) else {
                return;
            };
            let key = rest.get(..key_end).unwrap_or_default().to_vec();
            let value_start = at.saturating_add(key_end).saturating_add(1);
            let after = self.text.get(value_start..).unwrap_or_default();
            at = value_start.saturating_add(
                after
                    .iter()
                    .position(|&byte| byte == SEPARATOR)
                    .unwrap_or(after.len()),
            );
            if key.first() == Some(&prefix) {
                self.remove_key(&key);
                at = 0;
            }
            if at >= self.text.len() {
                return;
            }
        }
    }

    /// `Info_SetValueForStarKey` (QW-9.3): `key` set to `value`, any star key among them. A
    /// key or value holding a separator or a quote, or longer than 63 bytes, is refused; so is
    /// a new value that would take the text past its size. The old pair is removed and, for a
    /// value that is not empty, `\key\value` added at the end, its bytes up to 13 dropped and,
    /// with `high` [`HighChars::Filtered`], each masked to seven bits and kept only from 32.
    ///
    /// # Errors
    ///
    /// The [`InfoRefusal`] id's code prints. The text is then unchanged but for a new pair
    /// that does not fit, refused after the old pair is removed, so the key is then gone.
    pub fn set_value_for_star_key(
        &mut self,
        key: &[u8],
        value: &[u8],
        high: HighChars,
    ) -> Result<(), InfoRefusal> {
        Self::check(key, value)?;
        let old = self.value_for_key(key);
        // `strlen(value) - strlen(v) + strlen(s) > maxsize`, in size_t: the old value is part
        // of the text, so the sum never wraps below zero.
        let replaced = self
            .text
            .len()
            .saturating_sub(old.len())
            .saturating_add(value.len());
        if !old.is_empty() && replaced > self.max_size {
            return Err(InfoRefusal::Exceeded);
        }
        self.remove_key(key);
        if value.is_empty() {
            return Ok(());
        }
        let mut pair = Vec::with_capacity(key.len().saturating_add(value.len()).saturating_add(2));
        pair.push(SEPARATOR);
        pair.extend_from_slice(key);
        pair.push(SEPARATOR);
        pair.extend_from_slice(value);
        if pair.len().saturating_add(self.text.len()) > self.max_size {
            return Err(InfoRefusal::Exceeded);
        }
        for byte in pair {
            let byte = match high {
                HighChars::Kept => byte,
                // "client only allows highbits on name"
                HighChars::Client if key.eq_ignore_ascii_case(b"name") => byte,
                HighChars::Filtered | HighChars::Client => {
                    let low = byte & ASCII_MASK;
                    if low < FIRST_PRINTABLE {
                        continue;
                    }
                    // "auto lowercase team"
                    if high == HighChars::Client && key.eq_ignore_ascii_case(b"team") {
                        low.to_ascii_lowercase()
                    } else {
                        low
                    }
                }
            };
            if byte > LAST_DROPPED {
                self.text.push(byte);
            }
        }
        Ok(())
    }

    /// The pair of `key` and `value` at the end of the text, as it is.
    fn add(&mut self, key: &[u8], value: &[u8]) {
        for part in [key, value] {
            self.text.push(SEPARATOR);
            self.text.extend_from_slice(part);
        }
    }

    /// `Info_SetValueForKey` (QW-9.3): [`InfoString::set_value_for_star_key`] for a key that
    /// does not start with `*`.
    ///
    /// # Errors
    ///
    /// [`InfoRefusal::StarKey`] for a star key, or the refusal of the star key's setter.
    pub fn set_value_for_key(
        &mut self,
        key: &[u8],
        value: &[u8],
        high: HighChars,
    ) -> Result<(), InfoRefusal> {
        if key.first() == Some(&STAR) {
            return Err(InfoRefusal::StarKey);
        }
        self.set_value_for_star_key(key, value, high)
    }
}

/// Which of the server's info strings (QW-9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InfoTable {
    /// `svs.info`, the serverinfo.
    Server,
    /// `localinfo`, for the game.
    Local,
    /// Client slot `n`'s `userinfo`, from 0.
    User(ClientSlot),
    /// `SVC_DirectConnect`'s own `userinfo`, the text a connecting client sent, before it is
    /// copied to the client's slot.
    Connecting,
}

/// Whether a set changed the value a key has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoChange {
    /// The value is another one.
    Changed,
    /// It had that value already.
    Same,
}

/// `Info_ValueForKey`'s answer (QW-9.2): where id's code returns its text from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InfoValue {
    /// No pair has the key: the constant `""`.
    Missing,
    /// The pair's value, copied into `value[buffer]`, one of the four `static char
    /// value[4][512]` the lookups take in turn.
    Found {
        /// Which of the four buffers holds it.
        buffer: usize,
        /// The value.
        text: Vec<u8>,
    },
}

impl InfoValue {
    /// The text, empty when missing.
    #[must_use]
    pub fn text(&self) -> &[u8] {
        match self {
            Self::Missing => &[],
            Self::Found { text, .. } => text,
        }
    }
}

/// `SV_CalcPing`'s answer for a client with no ping yet.
const NO_PING: i32 = 9999;

/// `Info_ValueForKey`'s buffers: four, taken in turn by every lookup.
pub const INFO_VALUE_BUFFERS: usize = 4;

/// QuakeWorld's server's info strings (QW-9.1): `svs.info`, `localinfo` and each client slot's
/// `userinfo`, with the turn of `Info_ValueForKey`'s four buffers, which every lookup in any of
/// them takes (QW-9.2). The settings keep them, as `Cvar_Set` writes the serverinfo, and a level
/// change keeps them, as id's are server statics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuakeWorldInfo {
    limits: Limits,
    server: InfoString,
    local: InfoString,
    users: BTreeMap<ClientSlot, InfoString>,
    connecting: InfoString,
    pings: BTreeMap<ClientSlot, i32>,
    /// `valueindex`, the buffer the last lookup took.
    value_index: usize,
    /// `value[4][512]`'s text.
    buffers: [Vec<u8>; INFO_VALUE_BUFFERS],
    /// The values under FTEQW that QuakeWorld's messages cannot carry. No info string has them
    /// (FTEBI-34.2).
    blobs: BTreeMap<(InfoTable, Vec<u8>), Vec<u8>>,
    /// The keys with another value since [`QuakeWorldInfo::take_changes`] was last called, which
    /// FTEQW tells its clients (FTEBI-34.10).
    changes: BTreeSet<(InfoTable, Vec<u8>)>,
}

impl Default for QuakeWorldInfo {
    fn default() -> Self {
        Self {
            limits: Limits::Ids,
            server: InfoString::new(MAX_SERVERINFO_STRING),
            local: InfoString::new(MAX_LOCALINFO_STRING),
            users: BTreeMap::new(),
            connecting: InfoString::new(MAX_INFO_STRING),
            pings: BTreeMap::new(),
            value_index: 0,
            buffers: Default::default(),
            blobs: BTreeMap::new(),
            changes: BTreeSet::new(),
        }
    }
}

impl QuakeWorldInfo {
    /// The empty info strings of a server of `profile`.
    #[must_use]
    pub fn of(profile: GameProfile) -> Self {
        Self {
            limits: Limits::of(profile),
            ..Self::default()
        }
    }

    /// The info string `table`; a client slot never connected has an empty one.
    #[must_use]
    pub fn table(&self, table: InfoTable) -> &InfoString {
        static EMPTY_USER: InfoString = InfoString::new(MAX_INFO_STRING);
        match table {
            InfoTable::Server => &self.server,
            InfoTable::Local => &self.local,
            InfoTable::User(slot) => self.users.get(&slot).unwrap_or(&EMPTY_USER),
            InfoTable::Connecting => &self.connecting,
        }
    }

    fn table_mut(&mut self, table: InfoTable) -> &mut InfoString {
        match table {
            InfoTable::Server => &mut self.server,
            InfoTable::Local => &mut self.local,
            InfoTable::User(slot) => self
                .users
                .entry(slot)
                .or_insert_with(|| InfoString::new(MAX_INFO_STRING)),
            InfoTable::Connecting => &mut self.connecting,
        }
    }

    /// The info string `table` replaced by `text`: `SVC_DirectConnect` taking the text a
    /// client sent, and copying it to the client's slot.
    pub fn replace(&mut self, table: InfoTable, text: InfoString) {
        self.blobs.retain(|(of, _), _| *of != table);
        *self.table_mut(table) = text;
    }

    /// `InfoBuf_BlobForKey`: the value that FTEQW has for `key`, any bytes among them, and
    /// `None` when it has none (FTEBI-34.2).
    #[must_use]
    pub fn blob_for_key(&self, table: InfoTable, key: &[u8]) -> Option<Vec<u8>> {
        let blob = self.blobs.get(&(table, key.to_vec()));
        blob.cloned()
            .or_else(|| self.table(table).scan(key).found.map(<[u8]>::to_vec))
    }

    /// `InfoBuf_ValueForKey`: the value that FTEQW has for `key` as a text, up to its end.
    #[must_use]
    pub fn text_for_key(&self, table: InfoTable, key: &[u8]) -> Vec<u8> {
        let mut text = self.blob_for_key(table, key).unwrap_or_default();
        let end = text.iter().position(|byte| *byte == 0);
        text.truncate(end.unwrap_or(text.len()).min(LONGEST_TEXT));
        text
    }

    /// Every key of `table` and its value, those that only FTEQW can have last.
    #[must_use]
    pub fn pairs(&self, table: InfoTable) -> Vec<(Vec<u8>, Vec<u8>)> {
        let text = self.table(table).as_bytes();
        let text = text.strip_prefix(&[SEPARATOR]).unwrap_or(text);
        let mut parts = text.split(|&byte| byte == SEPARATOR);
        let mut pairs = Vec::new();
        while let (Some(key), Some(value)) = (parts.next(), parts.next()) {
            pairs.push((key.to_vec(), value.to_vec()));
        }
        let blobs = self.blobs.iter().filter(|((of, _), _)| *of == table);
        pairs.extend(blobs.map(|((_, key), value)| (key.clone(), value.clone())));
        pairs
    }

    /// The keys that have had another value since the last call. A string that was replaced whole
    /// counts for none.
    pub fn take_changes(&mut self) -> BTreeSet<(InfoTable, Vec<u8>)> {
        core::mem::take(&mut self.changes)
    }

    /// `InfoBuf_SetStarBlobKey`: `key` set to `value`, which may be any bytes, and no value to
    /// take the key out (FTEBI-34.2).
    pub fn set_blob_for_key(&mut self, table: InfoTable, key: &[u8], value: &[u8]) -> InfoChange {
        if self.blob_for_key(table, key).unwrap_or_default() == value {
            return InfoChange::Same;
        }
        self.blobs.remove(&(table, key.to_vec()));
        self.changes.insert((table, key.to_vec()));
        let is_plain = !is_large(key)
            && !is_large(value)
            && key.iter().chain(value).all(|&byte| byte > LAST_DROPPED);
        let info = self.table_mut(table);
        info.remove_key(key);
        if value.is_empty() {
            return InfoChange::Changed;
        }
        if is_plain {
            info.add(key, value);
        } else {
            self.blobs.insert((table, key.to_vec()), value.to_vec());
        }
        InfoChange::Changed
    }

    /// `SV_DropClient`'s `memset (drop->userinfo, 0, sizeof(drop->userinfo));`.
    pub fn clear_user(&mut self, slot: ClientSlot) {
        self.replace(InfoTable::User(slot), InfoString::new(MAX_INFO_STRING));
    }

    /// `Info_ValueForKey` on `table` (QW-9.2): the next of the four buffers taken, `valueindex
    /// = (valueindex + 1) % 4;`, and the value of `key` copied into it when a pair has it.
    pub fn value_for_key(&mut self, table: InfoTable, key: &[u8]) -> InfoValue {
        self.take_buffer();
        self.scan_into_buffer(table, key)
    }

    /// The scan of `table` for `key` into the buffer last taken.
    fn scan_into_buffer(&mut self, table: InfoTable, key: &[u8]) -> InfoValue {
        let buffer = self.value_index;
        let scan = self.table(table).scan(key);
        let found = match self.limits {
            Limits::Ids => scan.found.map(<[u8]>::to_vec),
            Limits::Nothing => {
                let text = self.text_for_key(table, key);
                (!text.is_empty()).then_some(text)
            }
        };
        let written = scan.written.map(<[u8]>::to_vec);
        if let Some(written) = found.clone().or(written)
            && let Some(held) = self.buffers.get_mut(buffer)
        {
            *held = written;
        }
        match found {
            Some(text) => InfoValue::Found { buffer, text },
            None => InfoValue::Missing,
        }
    }

    /// The text of `Info_ValueForKey`'s buffer `buffer`.
    #[must_use]
    pub fn buffer(&self, buffer: usize) -> &[u8] {
        self.buffers.get(buffer).map_or(&[], Vec::as_slice)
    }

    /// Buffer `buffer` cut to `len` bytes, as `SV_ExtractFromUserinfo` writes a zero into the
    /// value it looked up (QW-9.5).
    pub fn truncate_buffer(&mut self, buffer: usize, len: usize) {
        if let Some(held) = self.buffers.get_mut(buffer) {
            held.truncate(len);
        }
    }

    /// `Info_SetValueForStarKey` on `table` (QW-9.3), whose own lookup of the old value takes a
    /// buffer once the key and value pass their checks. FTEQW's refuses nothing (FTEBI-34.2).
    ///
    /// # Errors
    ///
    /// The [`InfoRefusal`] id's code prints.
    pub fn set_value_for_star_key(
        &mut self,
        table: InfoTable,
        key: &[u8],
        value: &[u8],
        high: HighChars,
    ) -> Result<(), InfoRefusal> {
        match self.limits {
            Limits::Ids => {}
            Limits::Nothing => {
                let _change = self.set_blob_for_key(table, key, value);
                return Ok(());
            }
        }
        InfoString::check(key, value)?;
        // `if (*(v = Info_ValueForKey(s, key)))`: the lookup takes a buffer.
        self.take_buffer();
        let _old = self.scan_into_buffer(table, key);
        self.table_mut(table)
            .set_value_for_star_key(key, value, high)
    }

    /// `Info_SetValueForKey` on `table` (QW-9.3): a star key refused, any other set through
    /// [`QuakeWorldInfo::set_value_for_star_key`].
    ///
    /// # Errors
    ///
    /// [`InfoRefusal::StarKey`], or the star setter's refusal.
    pub fn set_value_for_key(
        &mut self,
        table: InfoTable,
        key: &[u8],
        value: &[u8],
        high: HighChars,
    ) -> Result<(), InfoRefusal> {
        if key.first() == Some(&STAR) {
            return Err(InfoRefusal::StarKey);
        }
        self.set_value_for_star_key(table, key, value, high)
    }

    /// `Info_RemoveKey` on `table` (QW-9.3), which looks nothing up.
    pub fn remove_key(&mut self, table: InfoTable, key: &[u8]) {
        match self.limits {
            Limits::Ids => self.table_mut(table).remove_key(key),
            Limits::Nothing => {
                let _change = self.set_blob_for_key(table, key, b"");
            }
        }
    }

    /// Client slot `slot`'s address as `NET_BaseAdrToString` prints it (QW-9.6): the loopback's
    /// for a client that has connected, as the simulation's clients are local, and `0.0.0.0`
    /// for a slot never used, whose `client_t` is zeroed.
    #[must_use]
    pub fn address(&self, slot: ClientSlot) -> &'static [u8] {
        if self.users.contains_key(&slot) {
            b"127.0.0.1"
        } else {
            b"0.0.0.0"
        }
    }

    /// Client slot `slot`'s `SV_CalcPing` (QW-9.6), as the server's connection keeps it:
    /// 9999 for a client none of whose frames has a ping, `if (!count) return 9999;`.
    #[must_use]
    pub fn ping(&self, slot: ClientSlot) -> i32 {
        self.pings.get(&slot).copied().unwrap_or(NO_PING)
    }

    /// Client slot `slot`'s ping, `SV_CalcPing`'s answer as its frames now stand.
    pub fn set_ping(&mut self, slot: ClientSlot, ping: i32) {
        self.pings.insert(slot, ping);
    }

    /// The buffer the last lookup took.
    #[must_use]
    pub const fn value_index(&self) -> usize {
        self.value_index
    }

    fn take_buffer(&mut self) {
        self.value_index = self.value_index.wrapping_add(1) % INFO_VALUE_BUFFERS;
    }
}

#[cfg(test)]
mod tests;
