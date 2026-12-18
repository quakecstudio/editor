// SPDX-License-Identifier: GPL-3.0-or-later

//! The `sprite.*` commands (L-237): a sprite made from PNG pictures and a sprite read. A
//! sprite is the flat model of a flame, an explosion or a bubble: frames of palette pixels,
//! colour 255 left out, shown one at a time or in turn (SPR-1 to SPR-3).

use std::fmt;
use std::path::PathBuf;

use qs_commands::{Access, Command, Outcome, Precondition, RegisterError, Registry};
use qs_map_edit::HasMap;
use qs_mdl::spr::{
    SPR_FACING_UPRIGHT, SPR_ORIENTED, SPR_ST_RAND, SPR_ST_SYNC, SPR_VP_PARALLEL,
    SPR_VP_PARALLEL_ORIENTED, SPR_VP_PARALLEL_UPRIGHT, SprError, SprWriteError, Sprite,
    SpriteFrame, SpriteFrameEntry, SpriteGroup,
};
use qs_wad::texture::{Palette, PaletteIndex};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::HasWorkbench;
use crate::models::palette;

/// The id of `sprite.import`.
pub(crate) const SPRITE_IMPORT: &str = "sprite.import";
/// The id of `sprite.inspect`.
pub(crate) const SPRITE_INSPECT: &str = "sprite.inspect";

/// The palette index the engine leaves out of a sprite's frame (REND-11.2).
const TRANSPARENT: u8 = 255;

/// The last index a pixel that shows may take: every one but [`TRANSPARENT`].
const SHOWN_LAST: u8 = TRANSPARENT - 1;

/// A pixel of a PNG whose alpha is below this is left out of the frame.
const OPAQUE_FROM: u8 = 128;

/// Bytes in a PNG pixel once decoded: red, green, blue and alpha.
const RGBA: usize = 4;

/// How long a frame of a group shows when the caller does not say, sprgen's default.
const DEFAULT_SECONDS: f32 = 0.1;

/// Why a `sprite.*` command failed.
#[derive(Debug)]
pub enum SpriteError {
    /// A file could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A PNG could not be decoded.
    Image {
        /// The file.
        path: PathBuf,
        /// Why.
        error: image::ImageError,
    },
    /// A PNG is too large for a frame, whose sides are 32-bit counts.
    TooLarge {
        /// The file.
        path: PathBuf,
    },
    /// The game's palette was not found in the project or the game.
    NoPalette,
    /// The frames given make no sprite the engine loads.
    Unwritable(SprWriteError),
    /// The sprite to make is there already.
    Exists {
        /// The file.
        path: PathBuf,
    },
    /// The sprite could not be written.
    Write {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A file is not a sprite the engine loads.
    Sprite {
        /// The file.
        path: PathBuf,
        /// Why.
        error: SprError,
    },
}

impl fmt::Display for SpriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, error } => write!(f, "{}: cannot be read: {error}", path.display()),
            Self::Image { path, error } => write!(f, "{}: not a PNG: {error}", path.display()),
            Self::TooLarge { path } => {
                write!(f, "{}: too large for a sprite frame", path.display())
            }
            Self::NoPalette => f.write_str(
                "the game's palette, gfx/palette.lmp, was not found in the project or the game",
            ),
            Self::Unwritable(error) => write!(f, "the sprite cannot be written: {error}"),
            Self::Exists { path } => write!(
                f,
                "{} is there already: name a new file, or remove that one",
                path.display()
            ),
            Self::Write { path, error } => {
                write!(f, "{}: cannot be written: {error}", path.display())
            }
            Self::Sprite { path, error } => write!(f, "{} {error}", path.display()),
        }
    }
}

impl std::error::Error for SpriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { error, .. } | Self::Write { error, .. } => Some(error),
            Self::Image { error, .. } => Some(error),
            Self::Unwritable(error) => Some(error),
            Self::Sprite { error, .. } => Some(error),
            Self::TooLarge { .. } | Self::NoPalette | Self::Exists { .. } => None,
        }
    }
}

/// How a sprite faces the eye: id's sprite types (SPR-1.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpriteOrientation {
    /// `SPR_VP_PARALLEL_UPRIGHT`: faces the eye, upright, turning only about the vertical.
    ParallelUpright,
    /// `SPR_FACING_UPRIGHT`: faces the eye's position, upright.
    FacingUpright,
    /// `SPR_VP_PARALLEL`: faces the eye whatever its angle, as id's flames and explosions do.
    #[default]
    Parallel,
    /// `SPR_ORIENTED`: lies at the entity's own angles, as a decal.
    Oriented,
    /// `SPR_VP_PARALLEL_ORIENTED`: faces the eye, turned by the entity's roll.
    ParallelOriented,
}

impl SpriteOrientation {
    /// Its stored sprite type.
    const fn value(self) -> i32 {
        match self {
            Self::ParallelUpright => SPR_VP_PARALLEL_UPRIGHT,
            Self::FacingUpright => SPR_FACING_UPRIGHT,
            Self::Parallel => SPR_VP_PARALLEL,
            Self::Oriented => SPR_ORIENTED,
            Self::ParallelOriented => SPR_VP_PARALLEL_ORIENTED,
        }
    }

    /// The orientation a stored sprite type names; none for a type id's renderer does not
    /// know.
    const fn of(value: i32) -> Option<Self> {
        match value {
            SPR_VP_PARALLEL_UPRIGHT => Some(Self::ParallelUpright),
            SPR_FACING_UPRIGHT => Some(Self::FacingUpright),
            SPR_VP_PARALLEL => Some(Self::Parallel),
            SPR_ORIENTED => Some(Self::Oriented),
            SPR_VP_PARALLEL_ORIENTED => Some(Self::ParallelOriented),
            _ => None,
        }
    }
}

/// When a sprite's groups start their animations: id's sync types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpriteSync {
    /// `ST_SYNC`: every entity of the sprite shows the same frame at once.
    Together,
    /// `ST_RAND`: each entity starts at a time of its own, sprgen's default.
    #[default]
    Random,
}

impl SpriteSync {
    /// Its stored sync type.
    const fn value(self) -> i32 {
        match self {
            Self::Together => SPR_ST_SYNC,
            Self::Random => SPR_ST_RAND,
        }
    }

    /// The sync a stored sync type names; none for any other value.
    const fn of(value: i32) -> Option<Self> {
        match value {
            SPR_ST_SYNC => Some(Self::Together),
            SPR_ST_RAND => Some(Self::Random),
            _ => None,
        }
    }
}

/// One picture of `sprite.import`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureParams {
    /// The PNG: each pixel whose alpha is below 128 is left out (colour 255), and each other
    /// pixel becomes the nearest of the palette's colours 0 to 254.
    pub png_path: PathBuf,
    /// The pixel, from the picture's top left, that sits at the entity's origin; the middle
    /// when not given, as sprgen places a frame.
    #[serde(default)]
    pub centre: Option<[i32; 2]>,
    /// For a frame of a group, how many seconds it shows; 0.1 when not given.
    #[serde(default)]
    pub seconds: Option<f32>,
}

/// One frame entry of `sprite.import`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "entry", rename_all = "snake_case", deny_unknown_fields)]
pub enum EntryParams {
    /// One frame, which QuakeC chooses with `self.frame`.
    Single {
        /// Its picture.
        picture: PictureParams,
    },
    /// A group of frames the engine shows in turn, each for its seconds.
    Group {
        /// Its pictures, in order.
        pictures: Vec<PictureParams>,
    },
}

/// The parameters of `sprite.import`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportParams {
    /// The `.spr` file to make, in the project; one that is there already is refused.
    pub path: PathBuf,
    /// The frame entries, in the order QuakeC numbers them.
    pub frames: Vec<EntryParams>,
    /// How it faces the eye; `parallel` when not given.
    #[serde(default)]
    pub orientation: SpriteOrientation,
    /// When its groups start; `random` when not given.
    #[serde(default)]
    pub sync: SpriteSync,
}

/// A picture read and matched to the palette.
struct Picture {
    origin: [i32; 2],
    width: i32,
    height: i32,
    pixels: Vec<u8>,
    seconds: f32,
}

impl Picture {
    /// The picture `params` names, its pixels matched to `palette`.
    fn read(params: &PictureParams, palette: &Palette) -> Result<Self, SpriteError> {
        let path = &params.png_path;
        let png = qs_paths::read_regular_file(path).map_err(|error| SpriteError::Read {
            path: path.clone(),
            error,
        })?;
        let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .map_err(|error| SpriteError::Image {
                path: path.clone(),
                error,
            })?
            .into_rgba8();
        let too_large = || SpriteError::TooLarge { path: path.clone() };
        let width = i32::try_from(image.width()).map_err(|_| too_large())?;
        let height = i32::try_from(image.height()).map_err(|_| too_large())?;
        let [x, y] = params.centre.unwrap_or([width >> 1, height >> 1]);
        let (colours, _) = image.as_raw().as_chunks::<RGBA>();
        let pixels = colours
            .iter()
            .map(|[red, green, blue, alpha]| {
                if *alpha < OPAQUE_FROM {
                    TRANSPARENT
                } else {
                    palette
                        .nearest([*red, *green, *blue], 0..=SHOWN_LAST)
                        .map_or(0, PaletteIndex::get)
                }
            })
            .collect();
        Ok(Self {
            // sprgen's `origin[0] = -x` and `origin[1] = y` (SPR-2.3).
            origin: [x.saturating_neg(), y],
            width,
            height,
            pixels,
            seconds: params.seconds.unwrap_or(DEFAULT_SECONDS),
        })
    }

    /// Its frame, borrowing its pixels.
    fn frame(&self) -> SpriteFrame<'_> {
        SpriteFrame {
            origin: self.origin,
            width: self.width,
            height: self.height,
            pixels: &self.pixels,
        }
    }
}

/// What `sprite.import` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpriteImported {
    /// The sprite written.
    pub path: PathBuf,
    /// Its frame entries.
    pub frames: usize,
    /// Its largest frame's width and height.
    pub size: [i32; 2],
    /// How many pixels of all its frames are left out, colour 255.
    pub transparent: usize,
}

/// `sprite.import`.
struct SpriteImport;

impl<C: HasWorkbench + HasMap + 'static> Command<C> for SpriteImport {
    const ID: &'static str = SPRITE_IMPORT;
    // The pictures are read where they are; the sprite is written in the project.
    const READS: &'static [&'static str] = &["png_path"];
    const SUMMARY: &'static str = "Makes a .spr sprite from PNG pictures, one to a frame, or \
        groups of them the engine shows in turn. Each pixel is matched to the game's palette, \
        and a pixel whose alpha is below 128 is left out.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = ImportParams;
    type Output = SpriteImported;
    type Error = SpriteError;

    fn run(
        &self,
        context: &mut C,
        params: ImportParams,
    ) -> Result<Outcome<SpriteImported, C>, SpriteError> {
        let palette = palette(context).map_err(|_| SpriteError::NoPalette)?;
        let pictures = params
            .frames
            .iter()
            .map(|entry| match entry {
                EntryParams::Single { picture } => Ok(vec![Picture::read(picture, &palette)?]),
                EntryParams::Group { pictures } => pictures
                    .iter()
                    .map(|picture| Picture::read(picture, &palette))
                    .collect(),
            })
            .collect::<Result<Vec<Vec<Picture>>, SpriteError>>()?;
        let entries = params
            .frames
            .iter()
            .zip(&pictures)
            .map(|(entry, read)| match (entry, read.as_slice()) {
                (EntryParams::Single { .. }, [picture]) => {
                    Ok(SpriteFrameEntry::Single(picture.frame()))
                }
                _ => SpriteGroup::timed(
                    read.iter()
                        .map(|picture| (picture.frame(), picture.seconds))
                        .collect(),
                )
                .map(SpriteFrameEntry::Group),
            })
            .collect::<Result<Vec<_>, SprWriteError>>()
            .map_err(SpriteError::Unwritable)?;
        let sprite = Sprite::made(params.orientation.value(), params.sync.value(), entries)
            .map_err(SpriteError::Unwritable)?;
        let bytes = sprite.to_bytes().map_err(SpriteError::Unwritable)?;
        let wrote = |error| SpriteError::Write {
            path: params.path.clone(),
            error,
        };
        if let Some(folder) = params.path.parent() {
            std::fs::create_dir_all(folder).map_err(wrote)?;
        }
        let mut made = match std::fs::File::create_new(&params.path) {
            Ok(made) => made,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(SpriteError::Exists { path: params.path });
            }
            Err(error) => return Err(wrote(error)),
        };
        std::io::Write::write_all(&mut made, &bytes).map_err(wrote)?;
        let transparent = pictures
            .iter()
            .flatten()
            .flat_map(|picture| &picture.pixels)
            .filter(|pixel| **pixel == TRANSPARENT)
            .count();
        Ok(Outcome::outside_history(SpriteImported {
            path: params.path,
            frames: sprite.frames.len(),
            size: [sprite.header.width, sprite.header.height],
            transparent,
        }))
    }
}

/// The parameters of `sprite.inspect`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectParams {
    /// The `.spr` file.
    pub path: PathBuf,
}

/// One frame of a sprite, as `sprite.inspect` answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FrameShown {
    /// Its width and height.
    pub size: [i32; 2],
    /// The pixel, from its top left, at the entity's origin.
    pub centre: [i32; 2],
    /// How many of its pixels are left out, colour 255.
    pub transparent: usize,
}

/// One frame entry of a sprite, as `sprite.inspect` answers it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntryShown {
    /// Its frames: one, or a group's.
    pub frames: Vec<FrameShown>,
    /// For a group, the time in seconds each frame ends, as stored; empty for one frame.
    pub ends: Vec<f32>,
}

/// What `sprite.inspect` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpriteInspected {
    /// Its stored sprite type.
    pub sprite_type: i32,
    /// How it faces the eye; none for a type the renderer does not know, which it does not
    /// draw.
    pub orientation: Option<SpriteOrientation>,
    /// Its stored sync type.
    pub sync_type: i32,
    /// When its groups start; none for any other value.
    pub sync: Option<SpriteSync>,
    /// Its header's width and height: the largest frame's.
    pub size: [i32; 2],
    /// Its header's bounding radius.
    pub bounding_radius: f32,
    /// Its frame entries, in the order QuakeC numbers them.
    pub entries: Vec<EntryShown>,
}

/// `sprite.inspect`.
struct SpriteInspect;

impl<C: 'static> Command<C> for SpriteInspect {
    const ID: &'static str = SPRITE_INSPECT;
    const ACCESS: Access = Access::Read;
    const SUMMARY: &'static str = "Reads a .spr sprite as the engine loads it. It answers its \
        type and sync, its size, and each frame entry: its frames' sizes and centres and, for a \
        group, the time each frame ends.";
    type Params = InspectParams;
    type Output = SpriteInspected;
    type Error = SpriteError;

    fn run(
        &self,
        _: &mut C,
        params: InspectParams,
    ) -> Result<Outcome<SpriteInspected, C>, SpriteError> {
        let path = params.path;
        let bytes = qs_paths::read_regular_file(&path).map_err(|error| SpriteError::Read {
            path: path.clone(),
            error,
        })?;
        let sprite = Sprite::read(&bytes).map_err(|error| SpriteError::Sprite {
            path: path.clone(),
            error,
        })?;
        let shown = |frame: &SpriteFrame<'_>| FrameShown {
            size: [frame.width, frame.height],
            centre: [frame.left().saturating_neg(), frame.up()],
            transparent: frame
                .pixels
                .iter()
                .map(|pixel| usize::from(*pixel == TRANSPARENT))
                .sum(),
        };
        let entries = sprite
            .frames
            .iter()
            .map(|entry| EntryShown {
                frames: entry.frames().iter().map(shown).collect(),
                ends: match entry {
                    SpriteFrameEntry::Single(_) => Vec::new(),
                    SpriteFrameEntry::Group(group) => group.intervals.clone(),
                },
            })
            .collect();
        let header = sprite.header;
        Ok(Outcome::outside_history(SpriteInspected {
            sprite_type: header.sprite_type,
            orientation: SpriteOrientation::of(header.sprite_type),
            sync_type: header.sync_type,
            sync: SpriteSync::of(header.sync_type),
            size: [header.width, header.height],
            bounding_radius: header.bounding_radius,
            entries,
        }))
    }
}

/// Registers the `sprite.*` commands.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub(crate) fn register_sprites<C: HasWorkbench + HasMap + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(SpriteImport)?;
    registry.register(SpriteInspect)
}

#[cfg(test)]
mod tests;
