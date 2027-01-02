// SPDX-License-Identifier: GPL-3.0-or-later

//! Opening a level's sound: the device it plays on, and its music, from the CD, music files or
//! Hexen II's MIDI songs.

use std::path::PathBuf;
use std::rc::Rc;

use qs_bsp::PathId;
use qs_sound::SoundRules;
use qs_vfs::{StdFs, Vfs};

use super::files::{GameFiles, Ranker, Reader};
use crate::args::Args;
use crate::audio::{Audio, CdImage, Device, MusicFiles, MusicPlace, NoMusic, RootMusic};

/// The mission packs' CDs in GOG's release, by the game directory that plays each (SND-6.5),
/// Scourge of Armagon's first.
const CD_SHEETS: [(&str, &str); 2] = [("hipnotic", "gamea.cue"), ("rogue", "gamed.cue")];

/// The music files of a game's search path, then Hexen II's install's own `music/` (RRE-3.5,
/// H2-26.6), each ranked by where it is found (H2-18.15).
pub(super) struct GameMusic {
    pub(super) read: Reader,
    pub(super) rank: Ranker,
    /// The path id of each search-path element, by the element's index as `rank` gives it;
    /// both are of the same search path, opened from the same arguments.
    pub(super) path_ids: Vec<PathId>,
    pub(super) root: Option<RootMusic>,
}

impl MusicFiles for GameMusic {
    fn place(&self, name: &str) -> Option<MusicPlace> {
        match (self.rank)(name) {
            Some(element) => self
                .path_ids
                .get(element)
                .copied()
                .map(MusicPlace::SearchPath),
            None => self
                .root
                .as_ref()
                .is_some_and(|root| root.contains(name))
                .then_some(MusicPlace::InstallRoot),
        }
    }

    /// The search path's file, else the install root's, as the music read before H2-18.15's
    /// ranking: a file the search path finds but cannot read still plays from the root.
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        (self.read)(name).or_else(|| self.root.as_ref()?.read(name))
    }
}

impl Args {
    /// Opens the sound of a level whose files are `files`. A view script's is kept rather than
    /// played, and has no music.
    pub(super) fn open_sound(&self, search_path: &Vfs<StdFs>, files: &GameFiles) -> Audio {
        let output = if self.view_script.is_some() {
            Device::Capture
        } else if self.nosound {
            Device::None
        } else {
            Device::Default
        };
        // SND-6.4, SND-6.5: the CD's music, the mission pack's own CD for its game, never in a
        // capture, which id's engine has none of to compare.
        let cd = match output {
            Device::Capture => None,
            Device::Default | Device::None if self.nocdaudio => None,
            Device::Default | Device::None => self
                .cd_image
                .clone()
                .or_else(|| {
                    let base = self.basedir.clone().unwrap_or_else(|| PathBuf::from("."));
                    Some(base.join(cd_sheet(search_path.game_names()))).filter(|cue| cue.is_file())
                })
                .and_then(|cue| CdImage::open(&cue)),
        };
        // RRE-3.5: the music files, from the same search path, and never in a capture, as the CD;
        // H2-26.6: then Hexen II's install's own `music/`; H2-18.15: each with where it was
        // found, for a song's players to be ranked by it.
        let music: Box<dyn MusicFiles> = match output {
            Device::Capture => Box::new(NoMusic),
            Device::Default | Device::None => {
                let base = self.basedir.clone().unwrap_or_else(|| PathBuf::from("."));
                Box::new(GameMusic {
                    read: Rc::clone(&files.read),
                    rank: Rc::clone(&files.rank),
                    path_ids: search_path.path_ids(),
                    root: RootMusic::open(self.profile.game(), &base),
                })
            }
        };
        let read = Rc::clone(&files.read);
        let rules = if self.profile.starts_as_fte() {
            SoundRules::Fteqw
        } else {
            SoundRules::Id
        };
        let audio = Audio::open(
            Box::new(move |name: &str| read(name)),
            rules,
            output,
            cd,
            music,
        );
        // H2-18.16: only Hexen II plays MIDI songs, on the SoundFont read while the map loads.
        match self.profile.game() {
            qc_progs::Game::Hexen2 => {
                if let Err(error) = qs_sound::MidiStream::prepare() {
                    tracing::debug!(%error, "the SoundFont is read with the first song");
                }
            }
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => {}
        }
        audio
    }
}

/// The cue sheet in the game root whose CD the game's music plays from (SND-6.4, SND-6.5):
/// GOG's `gamea.cue` for Scourge of Armagon when a game directory (FS-1.13) is `hipnotic`,
/// `gamed.cue` for Dissolution of Eternity when one is `rogue`, without case, else
/// `game.cue`, Quake's own.
pub(super) fn cd_sheet<S: AsRef<str>>(game_names: &[S]) -> &'static str {
    CD_SHEETS
        .iter()
        .find(|(dir, _)| {
            game_names
                .iter()
                .any(|name| name.as_ref().eq_ignore_ascii_case(dir))
        })
        .map_or("game.cue", |&(_, sheet)| sheet)
}
