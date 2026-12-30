// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client's program may ask about the sounds, the light and the effects that its client
//! has (CSM-14).

use core::fmt;
use std::rc::Rc;

use qc_builtins::fte::funstring::Drawn;
use qc_edict::EdictNumber;
use qs_units::Vec3;

use super::pictures::Image;
use super::side::Clipboard;
use super::text::Font;
use super::videos::Video;

/// What the client answers for its program. A client without such a device keeps the answer that
/// is here.
pub trait Devices {
    /// How many seconds the sound `name` lasts, 0 when there is none.
    fn sound_length(&self, _name: &[u8]) -> f32 {
        0.0
    }

    /// How many seconds of its sound `channel` of the program's `entity` has played, `None` when
    /// it plays none.
    fn sound_time(&self, _entity: EdictNumber, _channel: i32) -> Option<f32> {
        None
    }

    /// How loud that sound is now, from 0 to 1.
    fn sound_level(&self, _entity: EdictNumber, _channel: i32) -> Option<f32> {
        None
    }

    /// How many seconds of the program's own samples are still to be played.
    fn queued_audio(&self) -> f32 {
        0.0
    }

    /// The light of the map at `point`, 256 of which is a surface as it is drawn.
    fn light_at(&self, _point: Vec3) -> Vec3 {
        Vec3::ZERO
    }

    /// What the particle effect `name` is written as, `None` when there is no such effect.
    fn effect_text(&self, _name: &[u8], _text: EffectText) -> Option<Vec<u8>> {
        None
    }

    /// `R_GetShaderSizes`: how large the picture or shader `name` is, `None` when there is none.
    fn picture_size(&self, _name: &[u8]) -> Option<[i32; 2]> {
        None
    }

    /// `R_RegisterCustom` of a name alone: whether a shader is already known as `name`.
    fn has_shader(&self, _name: &[u8]) -> bool {
        false
    }

    /// The image in `file`, whose name is `name`; `None` when it is of no kind that is known.
    fn image(&self, _name: &[u8], _file: &[u8]) -> Option<Image> {
        None
    }

    /// `c->advance`: how many pixels after `glyph` the next one starts.
    fn glyph_width(&self, font: &Font, _glyph: Drawn) -> i32 {
        font.height
    }

    /// The sizes that the screen can have, the smaller first; none when the system does not say.
    fn screen_sizes(&self) -> Vec<[i32; 2]> {
        Vec::new()
    }

    /// `Sys_GetDesktopParameters`: the size that the screen has when no game changes it.
    fn desktop_size(&self) -> Option<[i32; 2]> {
        None
    }

    /// What kind of game controller has the number `device`.
    fn controller(&self, _device: i32) -> Controller {
        Controller::Missing
    }

    /// A game that the client can change to, or the one that it plays.
    fn game_dir(&self, _place: GameDirPlace) -> Option<GameDir> {
        None
    }

    /// Has the shader `shader` show the video `file`; whether the client can show it.
    fn open_video(&self, _shader: &[u8], _file: &[u8]) -> bool {
        false
    }

    /// The video that `shader` shows, or the one that fills the screen.
    fn video(&self, _shader: Option<&[u8]>) -> Option<Rc<dyn Video>> {
        None
    }

    fn close_video(&self, _shader: &[u8]) {}

    /// `Cmd_Complete`: the commands and settings that a line may go on as, whatever the size of
    /// its letters.
    fn completions(&self, _line: &[u8]) -> Completions {
        Completions::default()
    }

    /// The text that was copied, or that is selected.
    fn copied_text(&self, _clipboard: Clipboard) -> Option<Vec<u8>> {
        None
    }
}

/// `cmd_completion_t`: what a line of the console may go on as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completions {
    /// The text that all of them start with, `None` when there are none.
    pub common: Option<Vec<u8>>,
    /// The first of them, in the order of the alphabet.
    pub found: Vec<Completion>,
    /// How many more there are.
    pub more: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    pub text: Vec<u8>,
    /// What is written in place of the text, when that is something else.
    pub replacement: Option<Vec<u8>>,
    pub description: Option<Vec<u8>>,
}

impl Completion {
    /// What is written on the line.
    pub(super) fn written(&self) -> &[u8] {
        self.replacement.as_deref().unwrap_or(&self.text)
    }
}

/// `controllertype_e`: which signs a game controller has on its buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Controller {
    #[default]
    Missing,
    Unknown,
    Xbox,
    PlayStation,
    Nintendo,
    Virtual,
}

impl Controller {
    pub(super) fn number(self) -> f32 {
        const PLAYSTATION: f32 = 3.0;
        const NINTENDO: f32 = 4.0;
        const VIRTUAL: f32 = 5.0;
        match self {
            Self::Missing => 0.0,
            Self::Unknown => 1.0,
            Self::Xbox => 2.0,
            Self::PlayStation => PLAYSTATION,
            Self::Nintendo => NINTENDO,
            Self::Virtual => VIRTUAL,
        }
    }
}

/// Which of the client's games is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameDirPlace {
    /// The one that is played.
    Current,
    /// One of the list, from 0.
    Listed(usize),
}

/// A game that a client can play, `struct modlist_s`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameDir {
    pub folder: Vec<u8>,
    /// All the folders that its files are in, with `;` between them.
    pub folders: Vec<u8>,
    pub description: Option<Vec<u8>>,
    /// The commands that set it up.
    pub settings: Option<Vec<u8>>,
    /// The name of a picture for it.
    pub icon: Option<Vec<u8>>,
}

/// What a program asks of a particle effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectText {
    /// Its file and its name.
    Name,
    /// The lines that describe it.
    Script,
}

struct NoDevices;

impl Devices for NoDevices {}

/// The [`Devices`] of a client.
#[derive(Clone)]
pub struct ClientDevices(Rc<dyn Devices>);

impl ClientDevices {
    #[must_use]
    pub fn new(devices: Rc<dyn Devices>) -> Self {
        Self(devices)
    }

    pub(super) fn get(&self) -> &dyn Devices {
        &*self.0
    }
}

impl Default for ClientDevices {
    fn default() -> Self {
        Self(Rc::new(NoDevices))
    }
}

impl fmt::Debug for ClientDevices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClientDevices")
    }
}
