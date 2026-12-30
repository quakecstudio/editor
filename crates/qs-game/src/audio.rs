// SPDX-License-Identifier: GPL-3.0-or-later

//! The game's sound: the client's sound events started on `qs-sound`'s mixer, the mixer
//! updated once a host frame from the player's eye as `S_Update` is (SND-3 to SND-5), and its
//! frames played on the system's sound device through `cpal`.

mod fteqw;

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use crate::Error;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use qc_progs::Game;
use qs_bsp::{Bsp, PathId};
use qs_client::{Event, SoundEntity, SoundRef, SoundStart};
use qs_sound::{
    CueSheet, CueTrack, Listener, ListenerLeaf, MidiStream, Mixer, MixerSpec, Music, MusicStream,
    NullOutput, OggStream, Output, RRE_MUSIC_DIR, Random, Read, Repeat, SND_CD_RATE, SfxId,
    SoundRules, SoundTable, Start, track_files,
};
use qs_units::Vec3;

pub(crate) use fteqw::Hearing;

/// A 16-bit sample's scale to a float from -1 to 1.
const SAMPLE_SCALE: f32 = 32768.0;
/// A CD frame's bytes less one, two 16-bit samples, the mask a read rounds down by.
const FRAME_MASK: usize = 3;

/// The CD tracks' file extensions this host decodes, of QuakeSpasm's `RRE_MUSIC_EXTENSIONS`
/// (RRE-3.5).
const MUSIC_CODECS: [&str; 1] = [Codec::Vorbis.extension()];

/// uHexen2's `midi` directory, "`#define MIDI_DIRNAME "midi"`" (`engine/h2shared/bgmusic.c`).
const MIDI_DIR: &str = "midi";

/// A song's player, of uHexen2's `music_handlers` (H2-18.15): the streaming codecs this host
/// decodes, then MIDI, "`/* midi must be last before NULL terminator. */`".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    /// Ogg Vorbis from `music/`, `CODECTYPE_VORBIS`.
    Vorbis,
    /// A standard MIDI file from `midi/`, played on the bundled SoundFont (H2-18.16) where
    /// uHexen2 has its MIDI driver and `CODECTYPE_MID` streamer.
    Midi,
}

impl Codec {
    /// The players in `music_handlers`' order.
    const ALL: [Self; 2] = [Self::Vorbis, Self::Midi];

    /// The handler's `ext`.
    const fn extension(self) -> &'static str {
        match self {
            Self::Vorbis => "ogg",
            Self::Midi => "mid",
        }
    }

    /// The handler's `dir`.
    const fn directory(self) -> &'static str {
        match self {
            Self::Vorbis => RRE_MUSIC_DIR,
            Self::Midi => MIDI_DIR,
        }
    }

    /// Whether `bgm_extmusic` 0 leaves it out: "`if (! MIDITYPE(handler->type) && (no_extmusic
    /// || !bgm_extmusic.value)) goto _next;`" (H2-27.14).
    const fn is_extmusic(self) -> bool {
        match self {
            Self::Vorbis => true,
            Self::Midi => false,
        }
    }

    /// The file `bytes` opened as this player's stream.
    fn open(self, bytes: Vec<u8>) -> Result<Box<dyn MusicStream>, Box<dyn std::error::Error>> {
        Ok(match self {
            Self::Vorbis => Box::new(OggStream::new(bytes)?),
            Self::Midi => Box::new(MidiStream::new(&bytes)?),
        })
    }
}

/// Where a music file is found, in rising priority (H2-18.15): the install's own `music/`
/// (H2-26.6), below every game directory, then each game directory by its path id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MusicPlace {
    /// `music/` at the install's root.
    InstallRoot,
    /// The search path, in the game directory of this path id.
    SearchPath(PathId),
}

/// The music files a host reads (RRE-3.5, H2-26.6): where a file is found, asked without
/// reading it so a song's players are ranked before one file is read (H2-18.15), and the
/// file itself.
pub(crate) trait MusicFiles {
    /// Where `name` is found; `None` when nowhere.
    fn place(&self, name: &str) -> Option<MusicPlace>;

    /// The bytes of `name`; `None` when it is nowhere or does not read.
    fn read(&self, name: &str) -> Option<Vec<u8>>;
}

/// No music files: a capture's, which plays no music (RRE-3.5).
pub(crate) struct NoMusic;

impl MusicFiles for NoMusic {
    fn place(&self, _: &str) -> Option<MusicPlace> {
        None
    }

    fn read(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}

/// What the search path has for a track (RRE-3.5).
enum TrackFile {
    /// Its file, opened.
    Found(Box<dyn MusicStream>),
    /// No file: "Couldn't find a cdrip for track <n>".
    Missing,
    /// A file that does not open: "Couldn't handle music file <name>".
    Undecodable(String),
}

/// Hexen II's `bgmtype` (H2-26.10), "`{"bgmtype", "cd", CVAR_ARCHIVE}; // cd or midi`"
/// (`engine/h2shared/snd_dma.c`): which of the server's two music messages plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BgmType {
    /// `cd`: `svc_cdtrack`'s track; Quake and QuakeWorld, which have no `bgmtype`, play it.
    Cd,
    /// `midi`: `svc_midi_name`'s song.
    Midi,
    /// Any other text: neither.
    Neither,
}

impl BgmType {
    /// The setting's text compared as `q_strcasecmp` compares it; no setting is the CD.
    pub(crate) fn read(text: Option<&str>) -> Self {
        match text {
            None => Self::Cd,
            Some(text) if text.eq_ignore_ascii_case("cd") => Self::Cd,
            Some(text) if text.eq_ignore_ascii_case("midi") => Self::Midi,
            Some(_) => Self::Neither,
        }
    }
}

/// uHexen2's `bgm_extmusic` (H2-27.14), "`{"bgm_extmusic", "1", CVAR_ARCHIVE}`": whether
/// music plays from files other than MIDI's, which the options menu's MIDI ONLY turns off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtMusic {
    /// On, as Quake and QuakeWorld, which have no such setting, always are.
    On,
    /// Off, "`!bgm_extmusic.value`": a song with no extension and a CD track with no CD
    /// play no file.
    Off,
}

impl ExtMusic {
    /// The setting's value, none for a game without it.
    pub(crate) fn read(value: Option<f32>) -> Self {
        // C's `!bgm_extmusic.value`: zero, either sign, is off.
        match value {
            Some(0.0) => Self::Off,
            Some(_) | None => Self::On,
        }
    }
}

/// What the music plays (H2-26.10): uHexen2 keeps the CD (`CDAudio_*`) apart from the
/// background music (`BGM_*`), so stopping one leaves the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Playing {
    /// Nothing.
    Nothing,
    /// The CD's track, from the CD image or a track's file.
    CdTrack,
    /// A song by name, Hexen II's `BGM_PlayMIDIorMusic`.
    Song,
}

/// The music files in `music/` at an install's root, outside every game directory, where the
/// GOG release of Hexen II keeps the CD's tracks as `Track02.ogg` to `Track17.ogg`
/// (H2-26.6): read by name with its case ignored, after the search path.
pub(crate) struct RootMusic {
    /// Each file's name in lower case and its path.
    files: HashMap<String, PathBuf>,
}

impl RootMusic {
    /// The root `music/` of `definition`'s install at `basedir`: Hexen II's only, and `None`
    /// when the directory does not list.
    pub(crate) fn open(definition: Game, basedir: &Path) -> Option<Self> {
        match definition {
            Game::Hexen2 => {}
            Game::Quake | Game::QuakeWorld => return None,
        }
        let mut files = HashMap::new();
        for entry in std::fs::read_dir(basedir.join(RRE_MUSIC_DIR))
            .ok()?
            .flatten()
        {
            if let Some(name) = entry.file_name().to_str() {
                files.insert(name.to_ascii_lowercase(), entry.path());
            }
        }
        Some(Self { files })
    }

    /// Whether the directory has the file `music/<name>` names, its case ignored.
    pub(crate) fn contains(&self, path: &str) -> bool {
        self.file(path).is_some()
    }

    /// The file `music/<name>` names, its case ignored; `None` for another directory, a name
    /// the directory has not, or a file that does not read.
    pub(crate) fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.file(path)?).ok()
    }

    fn file(&self, path: &str) -> Option<&PathBuf> {
        let name = path
            .strip_prefix(RRE_MUSIC_DIR)?
            .strip_prefix('/')?
            .to_ascii_lowercase();
        self.files.get(&name)
    }
}

/// The most seconds of mixed sound waiting for the device; past it new frames are dropped,
/// so a stall never builds up delay.
const MOST_QUEUED: f64 = 0.25;

/// Whether the sound plays on a device, the engine's `-nosound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    /// The system's default output device.
    Default,
    /// None: the mixer runs and its frames are dropped.
    None,
    /// None: the mixer runs at the oracle's rate and its frames are kept, for
    /// `--view-script` (P3-28).
    Capture,
}

/// Where the mixed frames go.
enum Sink {
    /// The system's sound device, fed from a queue its callback empties.
    Device {
        queue: Queue,
        /// Kept so the stream plays; dropping it stops the sound.
        _stream: cpal::Stream,
    },
    /// No device: the frames are counted and dropped.
    Silent(NullOutput),
    /// No device: the frames are kept, left and right interleaved.
    Capture(Captured),
}

/// The frames a capture keeps.
#[derive(Default)]
struct Captured(Vec<i16>);

impl Output for Captured {
    fn write(&mut self, frames: &[i16]) {
        self.0.extend_from_slice(frames);
    }
}

/// The mixed frames waiting for the device, left and right interleaved, and how many samples
/// it may hold.
#[derive(Clone)]
struct Queue {
    samples: Arc<Mutex<VecDeque<i16>>>,
    most: usize,
}

impl Output for Queue {
    fn write(&mut self, frames: &[i16]) {
        let mut samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        let room = self.most.saturating_sub(samples.len());
        samples.extend(frames.iter().take(room));
    }
}

/// The sound of one map: the mixer, the sounds it knows and the device it plays on.
pub(crate) struct Audio {
    mixer: Mixer,
    table: SoundTable,
    /// The server's sound precache, index 1 first (CLIENT-1.1).
    precache: Vec<Option<SfxId>>,
    /// Where a program of FTEQW's has put its ears since the last frame, and whose they are.
    placed: Option<(SoundEntity, Listener)>,
    sink: Sink,
    /// The CD music and where its tracks come from (SND-6).
    music: Music,
    cd: Option<CdImage>,
    /// Reads `music/track<NN>.ogg` and Hexen II's songs from the game's search path (RRE-3.5,
    /// H2-18.15).
    music_files: Box<dyn MusicFiles>,
    /// `bgmvolume` (CON-7.4).
    music_volume: f32,
    /// Hexen II's `bgmtype` (H2-26.10).
    bgmtype: BgmType,
    /// Hexen II's `bgm_extmusic` (H2-27.14).
    extmusic: ExtMusic,
    /// Whether the music is the CD's or a song (H2-26.10).
    playing: Playing,
}

/// A CD image: its cue sheet and the binary file the sheet names (SND-6.4).
pub(crate) struct CdImage {
    sheet: CueSheet,
    file: PathBuf,
}

impl CdImage {
    /// The cue sheet at `cue` and its binary file beside it; `None` when it does not read.
    pub(crate) fn open(cue: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(cue).ok()?;
        let sheet = CueSheet::read(&text)?;
        let file = cue
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(&sheet.file);
        Some(Self { sheet, file })
    }

    /// Track `number`'s audio as a stream, if the image has it.
    fn stream(&self, number: u8) -> Option<CdTrackStream> {
        let track = self.sheet.track(number)?;
        let mut file = File::open(&self.file).ok()?;
        file.seek(SeekFrom::Start(track.start)).ok()?;
        Some(CdTrackStream {
            file,
            track,
            at: track.start,
        })
    }
}

/// One CD track read from the image: 16-bit little-endian stereo at 44100 Hz (SND-6.4).
struct CdTrackStream {
    file: File,
    track: CueTrack,
    at: u64,
}

impl MusicStream for CdTrackStream {
    fn rate(&self) -> u32 {
        SND_CD_RATE
    }

    fn channels(&self) -> u16 {
        2
    }

    fn read(&mut self, out: &mut [i16]) -> Read {
        let wanted = u64::try_from(out.len().saturating_mul(2)).unwrap_or(u64::MAX);
        let left = self
            .track
            .end
            .map_or(wanted, |end| end.saturating_sub(self.at));
        let bytes = usize::try_from(wanted.min(left)).unwrap_or(0) & !FRAME_MASK;
        if bytes == 0 {
            return Read::End;
        }
        // Whole stereo frames only: a short read keeps the frames it got and goes back over
        // the part of one it did not finish, so the left and right samples stay in step.
        let mut raw = Vec::with_capacity(bytes);
        let wanted = u64::try_from(bytes).unwrap_or(0);
        let got = match (&mut self.file).take(wanted).read_to_end(&mut raw) {
            Ok(0) => return Read::End,
            Ok(got) => got,
            Err(_) => return Read::Failed(-1),
        };
        let read = got & !FRAME_MASK;
        if read == 0 {
            return Read::End;
        }
        let over = i64::try_from(got.saturating_sub(read)).unwrap_or(0);
        if over > 0
            && self
                .file
                .seek(SeekFrom::Current(over.saturating_neg()))
                .is_err()
        {
            return Read::Failed(-1);
        }
        let (pairs, _) = raw.get(..read).unwrap_or_default().as_chunks::<2>();
        for (sample, pair) in out.iter_mut().zip(pairs) {
            *sample = i16::from_le_bytes(*pair);
        }
        self.at = self.at.saturating_add(u64::try_from(read).unwrap_or(0));
        Read::Samples(read >> 1)
    }

    fn rewind(&mut self) -> bool {
        self.at = self.track.start;
        self.file.seek(SeekFrom::Start(self.track.start)).is_ok()
    }
}

impl Audio {
    /// The sound of a map whose files `read` reads, mixed by `rules`, on `output`, silent when it
    /// does not open, with its music from the CD image `cd` or the files `music_files` reads.
    pub(crate) fn open(
        read: qs_sound::Reader,
        rules: SoundRules,
        output: Device,
        cd: Option<CdImage>,
        music_files: Box<dyn MusicFiles>,
    ) -> Self {
        let opened = match output {
            Device::Default => device(),
            Device::None => Err(Error::Sound("-nosound".to_owned())),
            Device::Capture => Ok((
                qs_sound::SND_ORACLE_SPEED,
                Sink::Capture(Captured::default()),
            )),
        };
        let (speed, sink) = match opened {
            Ok((speed, sink)) => (speed, sink),
            Err(error) => {
                tracing::warn!(%error, "no sound");
                (
                    qs_sound::SND_ORACLE_SPEED,
                    Sink::Silent(NullOutput::default()),
                )
            }
        };
        let mut table = SoundTable::new(speed, read).with_rules(rules);
        let mut mixer = Mixer::new(MixerSpec {
            speed,
            rules,
            ..MixerSpec::default()
        });
        mixer.precache_ambients(&mut table);
        Self {
            mixer,
            table,
            precache: Vec::new(),
            placed: None,
            sink,
            music: Music::new(),
            cd,
            music_files,
            music_volume: 1.0,
            bgmtype: BgmType::Cd,
            extmusic: ExtMusic::On,
            playing: Playing::Nothing,
        }
    }

    /// `S_StopAllSounds`, as `SCR_BeginLoadingPlaque` calls it (VIEW-7.7).
    pub(crate) fn stop_all(&mut self) {
        self.mixer.stop_all();
    }

    /// Starts and stops what the client's `events` ask for (CLIENT-4, SND-2, SND-4.1).
    pub(crate) fn handle(&mut self, events: &[Event], rand: &mut dyn Random) {
        for event in events {
            match event {
                Event::NewMap { sounds, .. } => {
                    self.mixer.stop_all();
                    self.precache = sounds
                        .iter()
                        .map(|name| self.table.precache(name).ok())
                        .collect();
                }
                // `S_StopAllSounds (true);` (CLIENT-1.10, QW-21.13, QW-22.6).
                Event::StopAllSounds => self.mixer.stop_all(),
                Event::Sound(start) => self.start(start, rand),
                Event::StopSound { entity, channel } => self.mixer.stop_sound(*entity, *channel),
                // `BGM_PlayCDtrack ((byte)cl.cdtrack, true)` (RRE-3.5); Hexen II's
                // "`if (q_strcasecmp(bgmtype.string,"cd") != 0) CDAudio_Stop ();`" (H2-26.10).
                Event::CdTrack { track, .. } => match self.bgmtype {
                    BgmType::Cd => self.play_track(*track, Repeat::Loop),
                    BgmType::Midi | BgmType::Neither => self.stop(Playing::CdTrack),
                },
                // Hexen II's `S_UpdateSoundPos` (H2-18.14).
                Event::SoundPosition {
                    entity,
                    channel,
                    origin,
                } => self.mixer.update_sound_pos(*entity, *channel, *origin),
                // H2-26.10: "`if (q_strcasecmp(bgmtype.string,"midi") != 0) BGM_Stop();`".
                Event::Music(name) => match self.bgmtype {
                    BgmType::Midi => self.play_music(name),
                    BgmType::Cd | BgmType::Neither => self.stop(Playing::Song),
                },
                Event::Effect(shower, effect) => self.hear(*shower, effect, rand),
                Event::PrecacheSound { number, name } => self.name_sound(*number, name),
                Event::LocalSound(index) => {
                    if let Some(name) = self
                        .sound(*index)
                        .and_then(|id| self.table.name(id))
                        .map(str::to_owned)
                    {
                        self.mixer.local_sound(&mut self.table, rand, &name);
                    }
                }
                Event::StaticSound {
                    origin,
                    sound,
                    volume,
                    attenuation,
                } => {
                    // `S_StaticSound (cl.sound_precache[sound_num], org, vol, atten)`, the
                    // bytes as they were read (SND-4.1).
                    if let Some(id) = self.sound(*sound) {
                        self.mixer.static_sound(
                            &mut self.table,
                            id,
                            *origin,
                            int_to_f32(*volume),
                            int_to_f32(*attenuation),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    /// `S_Update` for a host frame of `frametime` seconds, the listener at `origin` looking
    /// along `angles` in the map `bsp` (SND-4.3, SND-4.4, SND-5.6), and `hearing` has where the
    /// sounds of FTEQW's games come from.
    pub(crate) fn update(
        &mut self,
        bsp: &Bsp<'_>,
        (origin, angles): (Vec3, [f32; 3]),
        frametime: f64,
        hearing: &Hearing<'_>,
    ) {
        let listener = self.listen(Listener::looking(origin, angles), hearing);
        let origin = listener.origin;
        // `S_UpdateAmbientSounds`: `Mod_PointInLeaf (listener_origin, cl.worldmodel)`
        // (BSP-21.1).
        let leaf = bsp
            .point_in_leaf(origin.get())
            .and_then(|leaf| bsp.leafs.get(leaf))
            .map_or(ListenerLeaf::Outside, |leaf| {
                ListenerLeaf::In(leaf.ambient_level)
            });
        let output: &mut dyn Output = match &mut self.sink {
            Sink::Device { queue, .. } => queue,
            Sink::Silent(null) => null,
            Sink::Capture(captured) => captured,
        };
        // `BGM_Update` before `S_Update` (SND-6.2).
        for message in self.music.update(&mut self.mixer, self.music_volume) {
            tracing::info!(%message, "music");
        }
        self.mixer
            .update(&mut self.table, listener, leaf, frametime, output);
        for message in self.mixer.take_messages() {
            tracing::debug!(%message, "sound");
        }
    }

    /// `BGM_PlayCDtrack (track, true)` (RRE-3.5): the CD image's track, looping, else the file
    /// `music/track<NN>.ogg` from the search path, else nothing, the music before it stopped.
    fn play_track(&mut self, track: i32, repeat: Repeat) {
        self.music.stop(&mut self.mixer);
        self.playing = Playing::Nothing;
        // `(byte)cl.cdtrack`.
        let number = track.to_le_bytes()[0];
        if let Some(stream) = self.cd.as_ref().and_then(|cd| cd.stream(number)) {
            tracing::info!(track = number, "music: the CD image's track");
            self.music.play(&mut self.mixer, Box::new(stream), repeat);
            self.playing = Playing::CdTrack;
            return;
        }
        // `BGM_PlayCDtrack`: "`if (no_extmusic || !bgm_extmusic.value) return;`" (H2-27.14).
        if self.extmusic == ExtMusic::Off {
            return;
        }
        match self.track_file(number) {
            TrackFile::Found(stream) => {
                self.music.play(&mut self.mixer, stream, repeat);
                self.playing = Playing::CdTrack;
            }
            TrackFile::Missing => {
                tracing::info!(track = number, "Couldn't find a cdrip for track {number}");
            }
            TrackFile::Undecodable(name) => tracing::info!("Couldn't handle music file {name}"),
        }
    }

    /// Hexen II's `BGM_PlayMIDIorMusic (name)` (H2-18.15): the music stops; a name with an
    /// extension plays from its player's directory as `BGM_Play` plays it, and one without
    /// plays the file of the highest search path among `<dir>/<name>.<ext>` for each player,
    /// the first player's on a tie.
    fn play_music(&mut self, name: &[u8]) {
        self.music.stop(&mut self.mixer);
        self.playing = Playing::Nothing;
        if name.is_empty() {
            tracing::debug!("null music file name");
            return;
        }
        let name = String::from_utf8_lossy(name).into_owned();
        let found = match Path::new(&name).extension().and_then(|ext| ext.to_str()) {
            Some(ext) => {
                // `BGM_Play`: "`if (handler->is_available && !q_strcasecmp(ext, handler->ext))`".
                let Some(codec) = Codec::ALL
                    .into_iter()
                    .find(|codec| codec.extension().eq_ignore_ascii_case(ext))
                else {
                    tracing::info!("Unhandled extension for {name}");
                    return;
                };
                Some((codec, format!("{}/{name}", codec.directory())))
            }
            None => self.highest_song(&name),
        };
        let Some((codec, path, bytes)) = found.and_then(|(codec, path)| {
            let bytes = self.music_files.read(&path)?;
            Some((codec, path, bytes))
        }) else {
            tracing::info!("Couldn't handle music file {name}");
            return;
        };
        match codec.open(bytes) {
            Ok(stream) => {
                tracing::info!(%path, "music");
                self.music.play(&mut self.mixer, stream, Repeat::Loop);
                self.playing = Playing::Song;
            }
            Err(error) => {
                tracing::debug!(%path, %error, "music");
                tracing::info!("Couldn't handle music file {path}");
            }
        }
    }

    /// `BGM_PlayMIDIorMusic`'s search for the song `name`: each player's file in turn, kept
    /// when "`if (path_id > prev_id)`", so a later player's file wins only from a higher search
    /// path; with `bgm_extmusic` off only MIDI is tried (H2-27.14). Only where each file is
    /// found is asked; the chosen one is read after.
    fn highest_song(&self, name: &str) -> Option<(Codec, String)> {
        let mut best: Option<(Codec, String, MusicPlace)> = None;
        for codec in Codec::ALL {
            if codec.is_extmusic() && self.extmusic == ExtMusic::Off {
                continue;
            }
            let path = format!("{}/{name}.{}", codec.directory(), codec.extension());
            let Some(place) = self.music_files.place(&path) else {
                continue;
            };
            if best.as_ref().is_none_or(|(_, _, kept)| place > *kept) {
                best = Some((codec, path, place));
            }
        }
        best.map(|(codec, path, _)| (codec, path))
    }

    /// The file of track `number`: `music/track<NN>.<ext>` for the first extension this host
    /// decodes that the search path has, opened (RRE-3.5).
    fn track_file(&mut self, number: u8) -> TrackFile {
        for name in track_files(number, &MUSIC_CODECS) {
            let Some(bytes) = self.music_files.read(&name) else {
                continue;
            };
            return match OggStream::new(bytes) {
                Ok(stream) => {
                    tracing::info!(track = number, %name, "music: the track's file");
                    TrackFile::Found(Box::new(stream))
                }
                Err(error) => {
                    tracing::debug!(%name, %error, "music");
                    TrackFile::Undecodable(name)
                }
            };
        }
        TrackFile::Missing
    }

    /// `CDAudio_Stop` for [`Playing::CdTrack`] and `BGM_Stop` for [`Playing::Song`]: the
    /// music stops when it is `which` (H2-26.10).
    fn stop(&mut self, which: Playing) {
        if self.playing == which {
            self.music.stop(&mut self.mixer);
            self.playing = Playing::Nothing;
        }
    }

    /// Hexen II's `bgmtype` and `bgm_extmusic` (H2-26.10, H2-27.14) as `world`'s settings
    /// hold them: read before a loaded map's first events, so the song the map names plays by
    /// the type the startup configuration left, and again each frame and after the menus.
    pub(crate) fn follow_settings(&mut self, world: &qs_sim::World) {
        self.set_bgmtype(
            BgmType::read(world.setting_text("bgmtype")),
            ExtMusic::read(world.setting("bgm_extmusic")),
        );
        self.follow_fteqw_settings(world);
    }

    const fn set_bgmtype(&mut self, bgmtype: BgmType, extmusic: ExtMusic) {
        self.bgmtype = bgmtype;
        self.extmusic = extmusic;
    }

    /// `CL_Disconnect`'s "`S_StopAllSounds (true); BGM_Stop(); CDAudio_Stop();`" (H2-27.15):
    /// every sound and the music stopped.
    pub(crate) fn stop_everything(&mut self) {
        self.mixer.stop_all();
        self.stop(Playing::CdTrack);
        self.stop(Playing::Song);
    }

    /// `CDAudio_Play (track, false)`, as the quit menu's credits play the mission pack's
    /// track 12 (H2-27.10): the track as [`Self::play_track`] finds it, played once.
    pub(crate) fn play_cd_once(&mut self, track: u8) {
        self.play_track(i32::from(track), Repeat::Once);
    }

    /// uHexen2's `BGM_RestartMusic`, which the main menu calls on Escape when `bgmtype` changed
    /// while it was open (H2-26.10): the song `midi_name` under `midi`, the track `cdtrack`
    /// under `cd`, and neither otherwise.
    pub(crate) fn restart_music(&mut self, cdtrack: i32, midi_name: &[u8]) {
        match self.bgmtype {
            BgmType::Midi => {
                self.stop(Playing::CdTrack);
                self.play_music(midi_name);
            }
            BgmType::Cd => {
                self.stop(Playing::Song);
                self.play_track(cdtrack, Repeat::Loop);
            }
            BgmType::Neither => {
                self.stop(Playing::CdTrack);
                self.stop(Playing::Song);
            }
        }
    }

    /// The `bgmvolume` setting (SND-6.2, CON-7.4).
    pub(crate) const fn set_music_volume(&mut self, volume: f32) {
        self.music_volume = volume;
    }

    /// The `volume` setting, the master volume (SND-5.4, CON-7.4).
    pub(crate) const fn set_volume(&mut self, volume: f32) {
        let mut settings = *self.mixer.settings();
        settings.volume = volume;
        self.mixer.set_settings(settings);
    }

    /// `S_LocalSound` of the sound named `name`, as the menu plays its clicks (MENU-1.3).
    pub(crate) fn local(&mut self, name: &str, rand: &mut dyn Random) {
        self.mixer.local_sound(&mut self.table, rand, name);
    }

    /// Whether the mixed frames are kept, for `--view-script`.
    pub(crate) const fn captures(&self) -> bool {
        match self.sink {
            Sink::Capture(_) => true,
            Sink::Device { .. } | Sink::Silent(_) => false,
        }
    }

    /// The frames painted since the last call, left and right interleaved, when the sound is
    /// captured; none otherwise.
    pub(crate) fn take_captured(&mut self) -> Vec<i16> {
        match &mut self.sink {
            Sink::Capture(captured) => core::mem::take(&mut captured.0),
            Sink::Device { .. } | Sink::Silent(_) => Vec::new(),
        }
    }

    /// The server's precached sound `index`, counted from 1.
    fn sound(&self, index: usize) -> Option<SfxId> {
        self.precache.get(index.checked_sub(1)?).copied().flatten()
    }

    fn start(&mut self, start: &SoundStart, rand: &mut dyn Random) {
        let sfx = match start.sound {
            SoundRef::Index(index) => self.sound(index),
            SoundRef::Name(name) => self.table.precache(name).ok(),
        };
        let Some(sfx) = sfx else {
            return;
        };
        self.mixer.start_sound(
            &mut self.table,
            rand,
            Start {
                entnum: start.entity,
                entchannel: start.channel,
                sfx,
                origin: start.origin,
                fvol: start.volume,
                attenuation: start.attenuation,
                playing: qs_sound::Playing::default(),
            },
        );
    }
}

/// The default output device's rate and a stream playing a queue on it.
fn device() -> Result<(u32, Sink), Error> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no output device")
        .map_err(|reason| Error::Sound(reason.to_owned()))?;
    let config = device
        .default_output_config()
        .map_err(|e| Error::Sound(e.to_string()))?;
    let speed = config.sample_rate();
    let channels = usize::from(config.channels());
    let most = seconds_of_samples(MOST_QUEUED, speed);
    let queue = Queue {
        samples: Arc::new(Mutex::new(VecDeque::with_capacity(most))),
        most,
    };
    let errors = |error: cpal::Error| tracing::warn!(%error, "the sound device");
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            let queue = queue.clone();
            device.build_output_stream(
                config.config(),
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    queue.fill(data, channels, |s| f32::from(s) / SAMPLE_SCALE);
                },
                errors,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let queue = queue.clone();
            device.build_output_stream(
                config.config(),
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    queue.fill(data, channels, |s| s);
                },
                errors,
                None,
            )
        }
        other => return Err(Error::Sound(format!("the device takes {other} samples"))),
    }
    .map_err(|e| Error::Sound(e.to_string()))?;
    stream.play().map_err(|e| Error::Sound(e.to_string()))?;
    Ok((
        speed,
        Sink::Device {
            queue,
            _stream: stream,
        },
    ))
}

impl Queue {
    /// Fills the device's `data`, `channels` samples a frame, from the queue's stereo frames: left
    /// to the first channel, right to the second, silence to the rest and when the queue is empty.
    fn fill<T: Copy + Default>(&self, data: &mut [T], channels: usize, convert: impl Fn(i16) -> T) {
        let queue = self;
        let mut samples = queue.samples.lock().unwrap_or_else(PoisonError::into_inner);
        for frame in data.chunks_mut(channels.max(1)) {
            let left = samples.pop_front();
            let right = samples.pop_front();
            for (i, out) in frame.iter_mut().enumerate() {
                *out = match i {
                    0 => left.map_or_else(T::default, &convert),
                    1 => right.map_or_else(T::default, &convert),
                    _ => T::default(),
                };
            }
            // A mono device hears the left channel.
        }
    }
}

/// The samples of `seconds` of stereo sound at `speed` frames a second.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a quarter second of samples at an audio rate, positive and small"
)]
fn seconds_of_samples(seconds: f64, speed: u32) -> usize {
    (seconds * f64::from(speed) * 2.0) as usize
}

/// An `int` as C converts it to a `float`.
#[expect(clippy::cast_precision_loss, reason = "a byte's value, exact in f32")]
const fn int_to_f32(value: i32) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests;
