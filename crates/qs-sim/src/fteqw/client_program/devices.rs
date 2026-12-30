// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client's program may ask about the sounds, the light and the effects that its client
//! has (CSM-14).

use core::fmt;
use std::rc::Rc;

use qc_builtins::fte::funstring::Drawn;
use qc_edict::EdictNumber;
use qs_units::Vec3;

use super::pictures::Image;
use super::text::Font;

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
