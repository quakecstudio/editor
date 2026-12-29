// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/skin.c, Skin_Find, Skin_Cache, Skin_NextDownload, Skin_Skins_f, Skin_AllSkins_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_rmisc.c, R_TranslatePlayerSkin
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_rmain.c, R_DrawAliasModel

//! QuakeWorld's player skins (`docs/spec/quakeworld.md`, QW-25): each player's `skin` from its
//! userinfo, or `allskins`, or `baseskin`, found in a cache of 128 names, its `skins/*.pcx`
//! downloaded when it is not there and read as id reads it, and the texture GLQuakeWorld's
//! `R_TranslatePlayerSkin` makes of it in the player's colours, which the renderer draws.

use std::sync::Arc;

use qc_vm::convert::float_to_int;

use qs_sim::protocol::quakeworld::MAX_CLIENTS;

use super::download::{DownloadType, Fetch, strip_extension};
use super::{PLAYER_MODEL, Stage};
use crate::client::{Client, Event, GameState, ModelIndex};
use crate::models::Models;
use crate::scene::{PlayerTexture, SkinSource, TextureUpload, Wearing};

/// `cvar_t baseskin = {"baseskin", "base"};`.
pub(super) const BASESKIN: &[u8] = b"base";
/// `#define MAX_CACHED_SKINS 128`.
const MAX_CACHED_SKINS: usize = 128;
/// `char name[16]` of `skin_t`, `strncpy(skin->name, name, sizeof(skin->name) - 1);`.
const SKIN_NAME: usize = 15;
/// A skin's pixels, `Cache_Alloc (&skin->cache, 320*200, skin->name);`.
pub const SKIN_WIDTH: usize = 320;
/// See [`SKIN_WIDTH`].
pub const SKIN_HEIGHT: usize = 200;
/// `pcx_t`'s size before `data`.
const PCX_HEADER: usize = 128;
/// `pcx->manufacturer != 0x0a`.
const PCX_MANUFACTURER: u8 = 0x0a;
/// `pcx->version != 5`.
const PCX_VERSION: u8 = 5;
/// `pcx->encoding != 1`.
const PCX_ENCODING: u8 = 1;
/// `pcx->bits_per_pixel != 8`.
const PCX_BITS: u8 = 8;
/// `pcx_t`'s `bits_per_pixel`, its fourth byte.
const PCX_BITS_AT: usize = 3;
/// `pcx_t`'s `xmax` and `ymax`, unsigned shorts after the four bytes and `xmin`, `ymin`.
const PCX_XMAX: usize = 8;
/// See [`PCX_XMAX`].
const PCX_YMAX: usize = 10;
/// "`if((dataByte & 0xC0) == 0xC0)`": a run's byte.
const RUN_BITS: u8 = 0xC0;
/// "`runLength = dataByte & 0x3F;`".
const RUN_LENGTH: u8 = 0x3F;
/// "`if (runLength + x > pcx->xmax + 2)`": how far past `xmax` a run may write.
const RUN_SLACK: usize = 2;
/// The highest colour row a translated texture takes, `(top > 13) ? 13 : top`.
const MAX_COLOR: i32 = 13;
/// The shirt's row in a texture's colours, high.
const COLOR_SHIFT: u32 = 4;

/// A skin's pixels as `Skin_Cache` reads them, 320 by 200 palette indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinPic(Vec<u8>);

/// Why `Skin_Cache` could not read a skin (QW-25.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinFault {
    /// Not an 8-bit RLE PCX of version 5 within 320 by 200: "`Bad skin %s`".
    Bad,
    /// A run past the file or its row: "`Skin %s was malformed.  You should delete it.`".
    Malformed,
}

impl SkinPic {
    /// The pixels, row by row.
    #[must_use]
    pub fn texels(&self) -> &[u8] {
        &self.0
    }

    /// `Skin_Cache`'s PCX read (QW-25.3) of `raw`: its header checked, then rows 0 to below
    /// `ymax`, each run of a row from 0 to `xmax` written on, a run ending up to two past `xmax`
    /// spilling into the next row; a read is refused once past the file's end, the byte at
    /// the end read as `COM_LoadTempFile`'s NUL.
    ///
    /// # Errors
    ///
    /// [`SkinFault::Bad`] for a header that is not a skin's, [`SkinFault::Malformed`] for a
    /// run past the file or its row.
    pub fn decode(raw: &[u8]) -> Result<Self, SkinFault> {
        let byte = |at: usize| raw.get(at).copied().unwrap_or(0);
        let short =
            |at: usize| usize::from(u16::from_le_bytes([byte(at), byte(at.saturating_add(1))]));
        let (xmax, ymax) = (short(PCX_XMAX), short(PCX_YMAX));
        if byte(0) != PCX_MANUFACTURER
            || byte(1) != PCX_VERSION
            || byte(2) != PCX_ENCODING
            || byte(PCX_BITS_AT) != PCX_BITS
            || xmax >= SKIN_WIDTH
            || ymax >= SKIN_HEIGHT
        {
            return Err(SkinFault::Bad);
        }
        let mut out = vec![0; SKIN_WIDTH.saturating_mul(SKIN_HEIGHT)];
        let filesize = raw.len();
        let mut at = PCX_HEADER;
        let next = |at: &mut usize| {
            if *at > filesize {
                return Err(SkinFault::Malformed);
            }
            let data = byte(*at);
            *at = at.saturating_add(1);
            Ok(data)
        };
        for y in 0..ymax {
            let row = y.saturating_mul(SKIN_WIDTH);
            let mut x = 0_usize;
            while x <= xmax {
                let mut data = next(&mut at)?;
                let run = if data & RUN_BITS == RUN_BITS {
                    let run = data & RUN_LENGTH;
                    data = next(&mut at)?;
                    usize::from(run)
                } else {
                    1
                };
                // "skin sanity check"
                if run.saturating_add(x) > xmax.saturating_add(RUN_SLACK) {
                    return Err(SkinFault::Malformed);
                }
                for texel in out.iter_mut().skip(row.saturating_add(x)).take(run) {
                    *texel = data;
                }
                x = x.saturating_add(run);
            }
        }
        if at > filesize {
            return Err(SkinFault::Malformed);
        }
        Ok(Self(out))
    }
}

/// What a cached skin holds (QW-25.3): unread, its read failed, `skin->failedload`, or its
/// pixels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Cached {
    #[default]
    Unread,
    Failed,
    Read(Arc<SkinPic>),
}

/// A cached skin, `skin_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Skin {
    /// Its name, at most 15 characters.
    name: Vec<u8>,
    cached: Cached,
}

/// The players' skins: `skin.c`'s statics (QW-25.1), and the textures made from them. All of it
/// outlasts a level.
#[derive(Clone, Debug)]
pub(super) struct Skins {
    /// `skins` and `numskins`.
    cache: Vec<Skin>,
    allskins: Vec<u8>,
    /// Each player's texture, `playertextures + i`, as `R_TranslatePlayerSkin` last made it
    /// (QW-25.6).
    pub(super) textures: Vec<Option<PlayerTexture>>,
    /// The client's settings that are text: `baseskin` (QW-25.2).
    pub(super) baseskin: Vec<u8>,
    /// The textures made so far, which numbers the next (QW-25.6).
    pub(super) uploads: u32,
}

impl Default for Skins {
    fn default() -> Self {
        Self {
            cache: Vec::new(),
            allskins: Vec::new(),
            textures: vec![None; MAX_CLIENTS],
            baseskin: BASESKIN.to_vec(),
            uploads: 0,
        }
    }
}

impl Skins {
    /// `COM_Gamedir`'s `Cache_Flush` (QW-24.6): every skin's pixels freed, to be read again;
    /// a failed read stays failed.
    pub(super) fn flush(&mut self) {
        for skin in &mut self.cache {
            if matches!(skin.cached, Cached::Read(_)) {
                skin.cached = Cached::Unread;
            }
        }
    }
}

impl super::QuakeWorld {
    /// How the scene's players wear their colours: each player's texture (QW-25.7).
    pub(in crate::client) fn wearing(&self) -> Wearing {
        Wearing::Textures(self.skins.textures.clone())
    }
}

/// What `Skin_Find` did with a player (QW-25.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// The player wears the cache's skin at this place.
    At(usize),
    /// The cache was full, so every skin was found again, `Skin_Skins_f`.
    Flushed,
}

impl Client {
    /// The client's `baseskin` (QW-25.2), which the host gives each frame. Nothing for a
    /// client of Quake's protocol.
    pub fn set_base_skin(&mut self, baseskin: &[u8]) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            baseskin.clone_into(&mut qw.skins.baseskin);
        }
    }

    /// `skins`, `Skin_Skins_f` (QW-25.4), from the console: what it printed. Nothing for a
    /// client of Quake's protocol.
    pub fn skins_command(&mut self, models: &mut dyn Models) -> Vec<Event> {
        let mut events = Vec::new();
        if match &self.state {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            self.skins_quakeworld(models, &mut events);
            self.forward_server_commands(&events);
        }
        events
    }

    /// `allskins <name>`, `Skin_AllSkins_f` (QW-25.4), from the console: what it printed.
    /// Nothing for a client of Quake's protocol.
    pub fn allskins_command(&mut self, words: &[Vec<u8>], models: &mut dyn Models) -> Vec<Event> {
        let mut events = Vec::new();
        if match &self.state {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            let word = words.get(1).cloned().unwrap_or_default();
            self.allskins(&word, models, &mut events);
            self.forward_server_commands(&events);
        }
        events
    }

    /// The string commands among `events` written on the reliable message, as id's console
    /// commands write them.
    fn forward_server_commands(&mut self, events: &[Event]) {
        let Some(qw) = self.qw_mut() else {
            return;
        };
        for event in events {
            if let Event::ServerCommand(text) = event {
                qw.forward(text);
            }
        }
    }

    /// `Skin_AllSkins_f` (QW-25.4): `allskins` set to the word, then `Skin_Skins_f`.
    pub(super) fn allskins(
        &mut self,
        word: &[u8],
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        if let Some(qw) = self.qw_mut() {
            word.clone_into(&mut qw.skins.allskins);
        }
        self.skins_quakeworld(models, events);
    }

    /// `Skin_Skins_f` (QW-25.4): the cache emptied and `Skin_NextDownload` from the first
    /// player.
    pub(super) fn skins_quakeworld(&mut self, models: &mut dyn Models, events: &mut Vec<Event>) {
        let Some(qw) = self.qw_mut() else {
            return;
        };
        qw.skins.cache.clear();
        qw.download.number = 0;
        qw.download.kind = DownloadType::Skin;
        self.skin_next_download(models, events);
    }

    /// `Skin_NextDownload` (QW-25.4): "`Checking skins...`" from the first player; each player
    /// with a name from the one it is at finds its skin and, unless `noskins`, checks
    /// `skins/<name>.pcx`, stopping at one that starts a download. With every one there, each
    /// named player's skin is read and forgotten, GLQuakeWorld's `sc->skin = NULL;`, and a
    /// client not yet active asks to begin.
    pub(super) fn skin_next_download(&mut self, models: &mut dyn Models, events: &mut Vec<Event>) {
        let Some(qw) = self.qw_mut() else {
            return;
        };
        if qw.download.number == 0 {
            events.push(Event::Print(b"Checking skins...\n".to_vec()));
        }
        qw.download.kind = DownloadType::Skin;
        while let Some(i) = self
            .qw_mut()
            .map(|qw| qw.download.number)
            .filter(|&i| i != MAX_CLIENTS)
        {
            if self.has_name(i) {
                let found = self.skin_find(i, models, events);
                // A full cache ran `Skin_Skins_f`, whose own `Skin_NextDownload` went through
                // every player; id goes on with `sc->skin` NULL (QW-25.4).
                let Found::At(at) = found else {
                    return;
                };
                if self.qw_mut().is_some_and(|qw| qw.settings.noskins == 0.0) {
                    let name = self
                        .qw_mut()
                        .and_then(|qw| qw.skins.cache.get(at))
                        .map_or_default(|s| s.name.clone());
                    let file = format!("skins/{}.pcx", String::from_utf8_lossy(&name));
                    if self.check_or_download(&file, models, events) == Fetch::Started {
                        return;
                    }
                }
            }
            let Some(qw) = self.qw_mut() else {
                return;
            };
            qw.download.number = qw.download.number.saturating_add(1);
        }
        if let Some(qw) = self.qw_mut() {
            qw.download.kind = DownloadType::None;
        }
        // "now load them in for real"
        for i in 0..MAX_CLIENTS {
            if !self.has_name(i) {
                continue;
            }
            if let Some(at) = self
                .qw_mut()
                .and_then(|qw| qw.players.get(i))
                .and_then(|p| p.skin)
            {
                let _pic = self.skin_cache(at, models, events);
            }
            if let Some(player) = self.qw_mut().and_then(|qw| qw.players.get_mut(i)) {
                player.skin = None;
            }
        }
        let Some(qw) = self.qw_mut() else {
            return;
        };
        if qw.connection.stage != Stage::Active {
            // "get next signon phase"
            events.push(Event::ServerCommand(
                format!("begin {}", qw.servercount).into_bytes(),
            ));
        }
    }

    /// Whether player `i` has a name, `if (!sc->name[0])`.
    fn has_name(&self, i: usize) -> bool {
        self.level
            .scores
            .get(i)
            .is_some_and(|score| !score.name.is_empty())
    }

    /// `Skin_Find (sc)` (QW-25.2): `allskins`, else the userinfo's `skin`, else `baseskin`,
    /// `base` for a name with `..` or starting with `.`, to its first `.`; the cache's skin of
    /// that name, compared whole with the cache's 15 characters, or a new one at its end; a
    /// full cache is emptied and every skin found again, `Skin_Skins_f`. Another game's
    /// client has no skin cache: it finds nothing and reports the cache flushed.
    pub(super) fn skin_find(
        &mut self,
        i: usize,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Found {
        let Some(qw) = self.qw_mut() else {
            return Found::Flushed;
        };
        let Some(player) = qw.players.get(i) else {
            return Found::Flushed;
        };
        let mut name = if qw.skins.allskins.is_empty() {
            let skin = player.userinfo.value_for_key(b"skin");
            if skin.is_empty() {
                qw.skins.baseskin.clone()
            } else {
                skin
            }
        } else {
            qw.skins.allskins.clone()
        };
        if name.windows(2).any(|w| w == b"..") || name.first() == Some(&b'.') {
            name = BASESKIN.to_vec();
        }
        let name = strip_extension(&name).to_vec();
        if let Some(at) = qw.skins.cache.iter().position(|skin| skin.name == name) {
            if let Some(player) = qw.players.get_mut(i) {
                player.skin = Some(at);
            }
            let _pic = self.skin_cache(at, models, events);
            return Found::At(at);
        }
        if qw.skins.cache.len() == MAX_CACHED_SKINS {
            // "ran out of spots, so flush everything"
            self.skins_quakeworld(models, events);
            return Found::Flushed;
        }
        let at = qw.skins.cache.len();
        qw.skins.cache.push(Skin {
            name: name.get(..SKIN_NAME).unwrap_or(&name).to_vec(),
            cached: Cached::Unread,
        });
        if let Some(player) = qw.players.get_mut(i) {
            player.skin = Some(at);
        }
        Found::At(at)
    }

    /// `Skin_Cache (skin)` (QW-25.3): none while a skin downloads, under `noskins 1`, or once
    /// its read failed; else its pixels, read from `skins/<name>.pcx`, or when that is not
    /// there "`Couldn't load skin %s`" and `baseskin`'s, which when not there either fails the
    /// skin; a file that is not a skin fails it, printing why.
    fn skin_cache(
        &mut self,
        at: usize,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Option<Arc<SkinPic>> {
        let qw = self.qw_mut()?;
        if qw.download.kind == DownloadType::Skin {
            // "use base until downloaded"
            return None;
        }
        // "JACK: So NOSKINS > 1 will show skins, but not download new ones."
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-25.3: `noskins.value==1`, an exact comparison"
        )]
        if qw.settings.noskins == 1.0 {
            return None;
        }
        let skin = qw.skins.cache.get_mut(at)?;
        match &skin.cached {
            Cached::Failed => return None,
            Cached::Read(pic) => return Some(Arc::clone(pic)),
            Cached::Unread => {}
        }
        let mut name = format!("skins/{}.pcx", String::from_utf8_lossy(&skin.name));
        let raw = match models.load(&name) {
            Some(raw) => raw,
            None => {
                events.push(Event::Print(
                    format!("Couldn't load skin {name}\n").into_bytes(),
                ));
                name = format!("skins/{}.pcx", String::from_utf8_lossy(&qw.skins.baseskin));
                let Some(raw) = models.load(&name) else {
                    skin.cached = Cached::Failed;
                    return None;
                };
                raw
            }
        };
        match SkinPic::decode(&raw) {
            Ok(pic) => {
                let pic = Arc::new(pic);
                skin.cached = Cached::Read(Arc::clone(&pic));
                Some(pic)
            }
            Err(fault) => {
                skin.cached = Cached::Failed;
                let text = match fault {
                    SkinFault::Bad => format!("Bad skin {name}\n"),
                    SkinFault::Malformed => {
                        format!("Skin {name} was malformed.  You should delete it.\n")
                    }
                };
                events.push(Event::Print(text.into_bytes()));
                None
            }
        }
    }

    /// GLQuakeWorld's `R_TranslatePlayerSkin (playernum)` (QW-25.6): nothing for a player with
    /// no name; a skin whose name is the userinfo's `skin` to its first `.`, without case, is
    /// forgotten; then, when the player's colours are not those last made or it has no skin,
    /// its texture is made again, from its skin's pixels, found again when it has none, or
    /// with none read the player model's own, in its colours each within 0 and 13.
    pub(super) fn translate_player_skin(
        &mut self,
        i: usize,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        if !self.has_name(i) {
            return;
        }
        let Some(qw) = self.qw_mut() else {
            return;
        };
        let Some(player) = qw.players.get_mut(i) else {
            return;
        };
        let wanted = player.userinfo.value_for_key(b"skin");
        let wanted = strip_extension(&wanted);
        if let Some(at) = player.skin
            && qw
                .skins
                .cache
                .get(at)
                .is_some_and(|skin| skin.name.eq_ignore_ascii_case(wanted))
        {
            player.skin = None;
        }
        let colors = [player.topcolor, player.bottomcolor];
        if player.translated == colors && player.skin.is_some() {
            return;
        }
        player.translated = colors;
        let [top, bottom] = colors.map(|c| c.clamp(0, MAX_COLOR));
        if player.skin.is_none() {
            let _found = self.skin_find(i, models, events);
        }
        let pic = match self
            .qw_mut()
            .and_then(|qw| qw.players.get(i))
            .and_then(|p| p.skin)
        {
            Some(at) => self.skin_cache(at, models, events),
            None => None,
        };
        let Some(qw) = self.qw_mut() else {
            return;
        };
        qw.skins.uploads = qw.skins.uploads.wrapping_add(1);
        let texture = PlayerTexture {
            source: pic.map_or(SkinSource::Base, SkinSource::Pic),
            colors: (top << COLOR_SHIFT) | bottom,
            // `scaled_width >>= (int)gl_playermip.value;`
            mip: float_to_int(qw.settings.playermip),
            upload: TextureUpload::new(qw.skins.uploads),
        };
        if let Some(slot) = qw.skins.textures.get_mut(i) {
            *slot = Some(texture);
        }
    }

    /// `R_DrawAliasModel`'s player (QW-25.7): a player's entity drawn with `progs/player.mdl`
    /// whose player has no skin, under `gl_nocolors 0`, finds one and makes its texture.
    pub(super) fn draw_player_skin(
        &mut self,
        i: usize,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let Some(qw) = self.qw_mut() else {
            return;
        };
        if qw.settings.nocolors != 0.0 || qw.players.get(i).is_none_or(|p| p.skin.is_some()) {
            return;
        }
        let _found = self.skin_find(i, models, events);
        self.translate_player_skin(i, models, events);
    }

    /// Whether model `index` is `progs/player.mdl`, `cl_playerindex`.
    pub(super) fn is_player_model(&self, index: ModelIndex) -> bool {
        self.level.model_names.get(index.get()).map(String::as_str) == Some(PLAYER_MODEL)
    }
}

#[cfg(test)]
mod tests;
