// SPDX-License-Identifier: GPL-3.0-or-later

//! What the client hands the renderer each frame: the entities to draw with their
//! interpolation, the dynamic lights, the particles, the eye and the weapon, and the blend
//! over the view.

use qs_mdl::animated::{BoneMatrix, BoneSpace, FrameState, PlacedBones, Region};
use qs_units::Vec3;
use std::sync::Arc;

use crate::client::{ModelIndex, SkinPic};
use crate::view::{Refdef, Stereo};
use qs_sim::protocol::{EntAlpha, EntScale};

/// How an alias model's poses blend this frame (CLIENT-7.3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PoseBlend {
    /// The pose blended from.
    pub previous: usize,
    /// The pose blended to.
    pub current: usize,
    /// How far from `previous` to `current`, 0 to 1.
    pub blend: f32,
}

/// An entity's slot, `cl_entities`' index; 0 for a temporary or a static entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntitySlot(usize);

impl EntitySlot {
    /// The slot of a temporary or a static entity.
    pub const NONE: Self = Self(0);

    /// Slot `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// The slot's index.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }

    /// The player's index, 0 for slot 1, when the slot is a client's of `maxclients`.
    #[must_use]
    pub fn player(self, maxclients: usize) -> Option<usize> {
        (1..=maxclients)
            .contains(&self.0)
            .then(|| self.0.saturating_sub(1))
    }
}

/// What an IQM or a Half-Life model shows (FTEMDL-16.1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Animation {
    /// What the first bones show, and how many those are.
    pub base: Region,
    pub base_bones: u8,
    /// What the other bones show.
    pub regular: Region,
    /// The bones that the server moves, each from its parent. They take the place of the
    /// animations.
    pub bones: Vec<BoneMatrix>,
}

impl Animation {
    /// What of the model it shows.
    #[must_use]
    pub fn state(&self) -> FrameState<'_> {
        FrameState {
            base: self.base,
            base_bones: self.base_bones.into(),
            regular: self.regular,
            placed: (!self.bones.is_empty()).then_some(PlacedBones {
                bones: &self.bones,
                space: BoneSpace::Relative,
            }),
            ..FrameState::default()
        }
    }
}

/// The looks that FTE's server gives any entity (FTENET-10.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    /// What its colours are multiplied by.
    pub tint: [f32; 3],
    /// The colours that its player's texels are drawn in, as [`Scene::colors`] has them.
    pub colors: Option<i32>,
    pub glare: Glare,
    pub mixing: Mixing,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            tint: [1.0, 1.0, 1.0],
            colors: None,
            glare: Glare::default(),
            mixing: Mixing::default(),
        }
    }
}

/// Whether the light around an entity falls on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Glare {
    #[default]
    Lit,
    /// `RF_FULLBRIGHT`: it is as bright as its skin.
    Full,
}

/// How an entity is put over what is behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mixing {
    /// As its game has its kind of model.
    #[default]
    Over,
    /// `RF_TRANSLUCENT`: by its alpha, a sprite too.
    Through,
    /// `RF_ADDITIVE`: its light is added.
    Added,
}

/// One entity to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneEntity {
    /// Its slot.
    pub entity: EntitySlot,
    /// Its model precache index.
    pub model: ModelIndex,
    /// Where it is drawn, interpolated (CLIENT-5.4, CLIENT-7.4).
    pub origin: Vec3,
    /// Its angles, interpolated.
    pub angles: [f32; 3],
    /// Its frame, for a sprite or a brush model; an alias model draws `poses`.
    pub frame: i32,
    /// The client slot whose colours it wears, 0 for none (CLIENT-1.6).
    pub colormap: i32,
    /// Its skin.
    pub skin: i32,
    /// `syncbase` for a sprite's or an alias skin's animation (CLIENT-2.4).
    pub syncbase: f32,
    /// The poses an alias model blends (CLIENT-7.3); `None` for another model.
    pub poses: Option<PoseBlend>,
    /// The animations that an IQM or a Half-Life model blends (FTEMDL-16.1). Without them it
    /// shows `frame` at the scene's time.
    pub animation: Option<Animation>,
    /// Its alpha and scale, as the server sent them (CLIENT-9.3, CLIENT-9.4).
    pub alpha: EntAlpha,
    pub scale: EntScale,
    /// Hexen II's looks, `None` for Quake's entities.
    pub looks: Option<DrawLooks>,
    /// FTE's looks.
    pub paint: Paint,
}

/// Hexen II's `entity_t` looks: `scale`, `drawflags`, `abslight` and `colorshade`, each an
/// `int` but the colour shade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawLooks {
    /// A hundredth of the model's size, 0 read as 100.
    pub scale: i32,
    /// The `DRF_*`, `MLS_*` and `SCALE_*` bits.
    pub drawflags: i32,
    /// The light of `MLS_ABSLIGHT`, of 255.
    pub abslight: i32,
    /// The colormap byte; 0 draws the model in its own or its player's colours.
    pub colorshade: u8,
}

/// A dynamic light, `dlight_t` (CLIENT-5.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicLight {
    /// Its origin.
    pub origin: Vec3,
    /// Its radius.
    pub radius: f32,
    /// `minlight`: the light below which it adds nothing (REND-7.2).
    pub minlight: f32,
    /// QuakeSpasm's `color`, white but for the rerelease's power-up lights (CLIENT-5.8).
    pub color: [f32; 3],
    /// Whether it lights or darkens the faces it reaches, uHexen2's `dark` (H2-20.6).
    pub kind: LightKind,
}

/// What a dynamic light does to the lightmaps it reaches: uHexen2's `dl->dark`, which
/// `R_AddDynamicLights` reads (H2-20.6). Quake's lights all add.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightKind {
    /// It adds its light.
    #[default]
    Bright,
    /// It takes its light away, down to none: Hexen II's `EF_DARKLIGHT`.
    Dark,
}

impl Default for DynamicLight {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            radius: 0.0,
            minlight: 0.0,
            color: WHITE_LIGHT,
            kind: LightKind::Bright,
        }
    }
}

/// "`dl->color[0] = dl->color[1] = dl->color[2] = 1; //johnfitz -- lit support via
/// lordhavoc`": the colour `CL_AllocDlight` gives every light (CLIENT-5.8).
pub const WHITE_LIGHT: [f32; 3] = [1.0; 3];

/// A particle to draw (PART-3.2, H2-19.12).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneParticle {
    /// Its origin.
    pub origin: Vec3,
    /// Its colour, in the table its shade names.
    pub color: u8,
    /// Which table the colour is of.
    pub shade: ParticleShade,
    /// Its shape.
    pub sprite: ParticleSprite,
}

/// The table a particle's colour is of (H2-19.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleShade {
    /// The palette, `d_8to24table`.
    #[default]
    Palette,
    /// Hexen II's colours 256 to 511, `d_8to24TranslucentTable`.
    Translucent,
}

/// Which particle texture a frame's particles are drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleTexture {
    /// GLQuake's 8 by 8 dot, the whole texture to each particle (PART-3.2).
    #[default]
    Quake,
    /// Hexen II's 16 by 16 dot and flakes, a corner of it to each particle (H2-19.13).
    Hexen2,
}

/// A particle's shape (H2-19.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleSprite {
    /// The dot: Quake's whole texture, or Hexen II's first corner of it.
    #[default]
    Dot,
    /// A Hexen II snowflake of this `count`, whose tenth is its scale and which picks its
    /// flake.
    Flake(u8),
}

/// A frame's scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// The client's clock.
    pub time: f32,
    /// `cl.maxclients`: entities 1 to this are players (REND-4.11).
    pub maxclients: usize,
    /// The entities in the visible list, the temporary entities last (CLIENT-5.6, CLIENT-6.4).
    pub entities: Vec<SceneEntity>,
    /// The static entities (CLIENT-1.3).
    pub statics: Vec<SceneEntity>,
    /// The models that FTE's server puts in the player's hand, drawn with the weapon
    /// (FTENET-10.2).
    pub held: Vec<SceneEntity>,
    /// The eye and the weapon (VIEW-3).
    pub view: Refdef,
    /// Quake's two interleaved views with `lcd_x` set (VIEW-6.8), none for one view.
    pub stereo: Option<Stereo>,
    /// The weapon's pose blend, when it has a model.
    pub weapon_poses: Option<PoseBlend>,
    /// The weapon's animations, when it is an IQM or a Half-Life model (FTEMDL-16.1).
    pub weapon_animation: Option<Animation>,
    /// The weapon's alpha, `cl.viewent.alpha` (CLIENT-9.6).
    pub weapon_alpha: EntAlpha,
    /// Hexen II's `cl.viewent` looks: its draw flags and colour shade; `None` for Quake.
    pub weapon_looks: Option<DrawLooks>,
    /// The blend over the view, RGBA (VIEW-4.6).
    pub blend: [f32; 4],
    /// The live dynamic lights (CLIENT-5.7).
    pub lights: Vec<DynamicLight>,
    /// The live particles (PART-3).
    pub particles: Vec<SceneParticle>,
    /// The texture they are drawn with.
    pub particle_texture: ParticleTexture,
    /// Each light style's string (CLIENT-1.4, REND-5), empty when unset.
    pub lightstyles: Vec<Vec<u8>>,
    /// How the light style strings animate.
    pub style_rates: StyleRates,
    /// The light styles that are not white, each with its colour (FTEBI-32.2).
    pub style_colors: Vec<(usize, Vec3)>,
    /// Each client slot's colours, shirt high and trousers low, `cl.scores[i].colors`
    /// (CLIENT-1.6), which its player's skin is drawn in (REND-4.13).
    pub colors: Vec<i32>,
    /// How the players wear their colours.
    pub wearing: Wearing,
}

/// How a light style's string animates, by the game's `R_AnimateLight`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StyleRates {
    /// id's (REND-5.3): every letter held for a tenth of a second.
    #[default]
    Quake,
    /// Hexen II's (H2-4.18): a string starting `1`, `2` or `3` steps through the letters
    /// after it 10, 20 or 30 times a second, any other at 10.
    Hexen2,
    /// FTE's for any game (FTEBI-32.8): id's rate, or `=` and a brightness.
    Fteqw,
}

/// How the drawn players wear their colours.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Wearing {
    /// Quake's (REND-4.13): a player's entity, 1 to `maxclients`, with a colormap draws its own
    /// skin in its slot's [`Scene::colors`].
    #[default]
    Colors,
    /// GLQuakeWorld's (QW-25.7): an entity whose colormap is `n`, 1 to 32, draws slot `n - 1`'s
    /// texture, `playertextures + i`, as `R_TranslatePlayerSkin` last made it; the model's own
    /// skin while it has made none.
    Textures(Vec<Option<PlayerTexture>>),
    /// Hexen II's (H2-22.9): a player's entity, 1 to `maxclients`, with a colormap, of one of
    /// the class models, draws its slot's class skin in its [`Scene::colors`]; `None` for a
    /// slot of class 0, which `CL_NewTranslation` leaves untranslated.
    Classes(Vec<Option<ClassSkin>>),
}

/// A Hexen II player's skin as `R_TranslatePlayerSkin` makes it (H2-22.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassSkin {
    /// `cl.scores[playernum].playerclass`, whose `color_offsets[playerclass-1]` the colours
    /// are translated by, 1 on.
    pub class: u8,
    /// Which class's `player_8bit_texels` it is drawn from, 1 to 5: its own class within the
    /// classes the game has, else 1.
    pub texels: u8,
}

/// Which of `R_TranslatePlayerSkin`'s uploads a texture is, a new one each time it runs
/// (QW-25.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureUpload(u32);

impl TextureUpload {
    /// Upload `n`.
    #[must_use]
    pub const fn new(n: u32) -> Self {
        Self(n)
    }
}

/// What a player's texture is made from (QW-25.6).
#[derive(Clone, Debug, PartialEq)]
pub enum SkinSource {
    /// `player_8bit_texels`: `progs/player.mdl`'s last single skin, read 296 wide.
    Base,
    /// The player's skin, `Skin_Cache`'s 320 by 200 pixels.
    Pic(Arc<SkinPic>),
}

/// A QuakeWorld player's texture as GLQuakeWorld's `R_TranslatePlayerSkin` made it (QW-25.6):
/// the top-left 296 by 194 of its source, in its colours, scaled to 512 by 256 and shrunk by
/// `gl_playermip`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerTexture {
    /// What it is made from.
    pub source: SkinSource,
    /// Its colours, the shirt's row in the high four bits and the trousers' in the low, each
    /// 0 to 13.
    pub colors: i32,
    /// `(int)gl_playermip.value` when it was made.
    pub mip: i32,
    /// Which upload it is.
    pub upload: TextureUpload,
}
