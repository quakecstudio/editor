// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/write.cc, WriteLitFile, WriteLuxFile, GetFileSpace, WriteSingleLightmap, WriteSingleLightmap_FromDecoupled, SaveLightmapSurface, SaveLightmapSurfaces
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, LightWorld, SetLitNeeded, light_main
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/litfile.cc, HDR_PackE5BRG9

//! Where each face's finished lightmaps go (LIGHT-18.8 to LIGHT-18.12): their place in the
//! lighting lump, the BSPX lumps that give a face more styles or another scale than the BSP
//! holds, the `.lit` file in its three versions, the BSPX lumps of coloured and HDR light, and
//! the directions of the light in a `.lux` file or the `LIGHTINGDIR` lump (LIGHT-18.14).

use std::collections::BTreeSet;

use qs_bsp::{BSP_MAXLIGHTMAPS, Bspx};

use crate::extended::keys::World;
use crate::extended::math::normalize;
use crate::extended::options::{LitOutput, LuxOutput, Switch};
use crate::extended::output::{Dim, Finished, Keep, Styled, bytes_of};
use crate::lump::{LIT_IDENT, LIT_VERSION, Placed};
use crate::{AXES, LightError, LightWarning, NO_STYLE, Notice, Rgb, Vec3};

/// `MAXLIGHTMAPSSUP`: the styles a face's BSPX entry holds.
const MAX_STYLES_SUP: usize = 16;
/// `INVALID_LIGHTSTYLE`: no style, in a BSPX entry.
const NO_STYLE_SUP: u16 = 0xffff;
/// `INVALID_LIGHTSTYLE_OLD`: no style, in the BSP's faces.
const NO_STYLE_OLD: u16 = 0xff;
/// The `lightofs` of a face with no lightmap.
const UNLIT: i32 = -1;
/// `HDR_ONE`: the light HDR's 1 stands for (LIGHT-18.11).
const HDR_ONE: f32 = 128.0;
/// The bytes of a sample in the `.lit` and `RGBLIGHTING`.
const RGB_BYTES: usize = 3;
/// The bytes of a sample in `LIGHTING_E5BGR9` and an HDR `.lit`.
const HDR_BYTES: usize = 4;
/// `GetFileSpace` gives each face's lightmaps from a four-byte boundary.
const ALIGN: usize = 4;
/// The `.lit` versions besides `LIT_VERSION`: the second, and `LIT_VERSION_E5BGR9`.
const LIT_VERSION_2: i32 = 2;
const LIT_VERSION_E5BGR9: i32 = 0x0001_0001;
/// The styles a face of the BSP holds; `-facestyles` past it needs BSPX entries.
const BSP_STYLES: usize = BSP_MAXLIGHTMAPS;
/// The lump of each face's scale as a shift of 1.
const LMSHIFT: &[u8] = b"LMSHIFT";
/// E5BGR9's bits a channel, its exponent's bias and its highest exponent.
const E5_BITS: i32 = 9;
const E5_BIAS: i32 = 15;
const E5_MAX_EXPONENT: i32 = 31;
/// The highest channel E5BGR9 holds.
const E5_CHANNEL_MAX: i32 = 0x1ff;
/// Where E5BGR9 keeps green, blue and the exponent.
const E5_GREEN: u32 = 9;
const E5_BLUE: u32 = 18;
const E5_EXPONENT: u32 = 27;
/// What rounds to the nearest in `HDR_PackE5BRG9`.
const ROUND: f64 = 0.5;
/// A direction's component of -1 to 1 is written as a byte of `(c + 1) * 128` (LIGHT-18.14).
const LUX_HALF: f32 = 128.0;
/// The direction of a luxel no light reached: straight out of the face.
const LUX_NONE: Vec3 = Vec3::new(0.0, 0.0, 1.0);
/// The lump of each face's lightmap over the world (LIGHT-18.18).
const DECOUPLED_LM: &[u8] = b"DECOUPLED_LM";
/// The bytes of a face's record in `DECOUPLED_LM`.
const DECOUPLED_BYTES: usize = 40;
/// The last shift of `int`'s 1.
const MAX_SHIFT: u8 = 31;

/// A face's BSPX entry (`facesup_t`): its scale, its styles and where its lightmaps are, and
/// their size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    scale: f32,
    styles: [u16; MAX_STYLES_SUP],
    lightofs: i32,
    extent: [u16; 2],
}

impl Entry {
    /// The entry of a face no lightmap was written for: no style and no place (LIGHT-18.10).
    const fn unwritten(scale: f32) -> Self {
        Self {
            scale,
            styles: [NO_STYLE_SUP; MAX_STYLES_SUP],
            lightofs: UNLIT,
            extent: [0; 2],
        }
    }

    /// The least shift of 1 that is at least the entry's scale, as the second `.lit` gives
    /// it; at most 31, where `int`'s 1 shifted is negative (LIGHT-18.12).
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec LIGHT-18.12: ericw-tools compares the shifted int with the float scale"
    )]
    fn shift(&self) -> u8 {
        let mut shift = 0_u8;
        while shift < MAX_SHIFT && (1_i32.wrapping_shl(u32::from(shift)) as f32) < self.scale {
            shift = shift.saturating_add(1);
        }
        shift
    }
}

/// A face's record in `DECOUPLED_LM` (`bspx_decoupled_lm_perface`, LIGHT-18.18): its
/// lightmap's size, its place, and the world to its s and t.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Decoupled {
    extent: [u16; 2],
    offset: i32,
    world_to_lightmap: [[f32; 4]; 2],
}

impl Decoupled {
    /// The record of a face no lightmap was written for: no size, no place, and no
    /// matrix (LIGHT-18.18).
    const UNWRITTEN: Self = Self {
        extent: [0; 2],
        offset: UNLIT,
        world_to_lightmap: [[0.0; 4]; 2],
    };

    /// The record as the lump holds it, little-endian: the width and height in two bytes
    /// each, the place in four, then the matrix row by row as eight floats.
    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(DECOUPLED_BYTES);
        for extent in self.extent {
            out.extend_from_slice(&extent.to_le_bytes());
        }
        out.extend_from_slice(&self.offset.to_le_bytes());
        for value in self.world_to_lightmap.iter().flatten() {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }
}

/// How a face's lightmaps are written (`SaveLightmapSurfaces`' cases, LIGHT-18.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// In the BSP's own faces: there are no BSPX entries.
    Vanilla,
    /// In the face's BSPX entry, at the world's scale: the BSP's face shares its lightmaps.
    Shared,
    /// In the face's BSPX entry only, at its own scale, `-novanilla`.
    EntryOnly,
    /// At the face's own scale in its BSPX entry, and again at 16 texels a luxel for the
    /// BSP's face.
    Both,
    /// Over the world at `-world_units_per_luxel`, its place in `DECOUPLED_LM`, and unless
    /// `-novanilla` again at 16 texels a luxel for the BSP's face (LIGHT-18.18).
    Decoupled,
}

/// Whether a face lit at its own scale is also written to the BSP's face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BspFaces {
    /// Written there too, at 16 texels a luxel.
    Written,
    /// `-novanilla`: written to its BSPX entry only.
    Omitted,
}

/// What lightmaps are laid over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grid {
    /// Each face's texture axes.
    Faces,
    /// The world, at `-world_units_per_luxel`: `DECOUPLED_LM` is written (LIGHT-18.18).
    World,
}

/// The scale of each face's luxels, and whether BSPX entries are written (`faces_sup`,
/// `LightWorld`).
pub(crate) struct Scales {
    /// The world's scale (LIGHT-12.9).
    world: f32,
    /// Each face's scale from `LMSHIFT`, or the world's, when there are entries.
    entries: Option<Vec<f32>>,
    /// Whether a face at its own scale is written to the BSP's face too.
    bsp_faces: BspFaces,
    /// What the lightmaps are laid over.
    grid: Grid,
}

impl Scales {
    /// `LightWorld`: `-lightmap_scale` takes `LMSHIFT` out of `bspx`, else `-lmshift` writes
    /// one with its shift for each of `faces` faces; there are entries when the BSP has an
    /// `LMSHIFT`, `-lit2` is written or `-facestyles` is past 4 (LIGHT-18.8).
    pub(crate) fn new(world: &World, bspx: &mut Bspx, faces: usize) -> Self {
        let light = &world.light;
        if light.lightmap_scale.is_changed() {
            bspx.remove(LMSHIFT);
        } else if light.lmshift.is_changed() {
            let [shift, ..] = light.lmshift.get().to_le_bytes();
            bspx.set(LMSHIFT, vec![shift; faces]);
        }
        let shifts = bspx.get(LMSHIFT);
        let needed = shifts.is_some()
            || light.lit.contains(&LitOutput::Lit2)
            || usize::try_from(light.facestyles.get()).is_ok_and(|styles| styles > BSP_STYLES);
        let entries = needed.then(|| {
            (0..faces)
                .map(|face| {
                    shifts
                        .and_then(|shifts| shifts.get(face))
                        .map_or(world.luxel, |&shift| Self::nth_bit(shift))
                })
                .collect()
        });
        Self {
            world: world.luxel,
            entries,
            bsp_faces: if light.has(Switch::NoVanilla) {
                BspFaces::Omitted
            } else {
                BspFaces::Written
            },
            grid: if light.world_units_per_luxel.is_changed() {
                Grid::World
            } else {
                Grid::Faces
            },
        }
    }

    /// `nth_bit` of an `LMSHIFT` byte read as a signed `char`: 1 shifted by it as x86 shifts,
    /// by its low five bits (LIGHT-18.8).
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec LIGHT-18.8: ericw-tools stores the shifted int in a float"
    )]
    fn nth_bit(shift: u8) -> f32 {
        let shift = i32::from(i8::from_le_bytes([shift]));
        1_i32.wrapping_shl(u32::from_le_bytes(shift.to_le_bytes())) as f32
    }

    /// The scale face `face` is lit at: the smaller of its entry's and the world's
    /// (`CreateLightmapSurface`, LIGHT-18.8).
    pub(crate) fn luxel(&self, face: usize) -> f32 {
        match self.entry_scale(face) {
            Some(scale) if scale < self.world => scale,
            _ => self.world,
        }
    }

    /// Face `face`'s scale from its entry, when there are entries.
    fn entry_scale(&self, face: usize) -> Option<f32> {
        self.entries.as_ref()?.get(face).copied()
    }

    /// How face `face`'s lightmaps are written.
    fn layout(&self, face: usize) -> Layout {
        if self.grid == Grid::World {
            return Layout::Decoupled;
        }
        let Some(scale) = self.entry_scale(face) else {
            return Layout::Vanilla;
        };
        #[expect(
            clippy::float_cmp,
            reason = "spec LIGHT-18.8: ericw-tools compares the two scales exactly"
        )]
        let shared = scale == self.world;
        match (shared, self.bsp_faces) {
            (true, _) => Layout::Shared,
            (false, BspFaces::Omitted) => Layout::EntryOnly,
            (false, BspFaces::Written) => Layout::Both,
        }
    }

    /// What face `face` may keep (`CalculateLightmapStyles`, LIGHT-18.13): `-facestyles`
    /// styles, at most 16 in its entry or 4 in the BSP's face.
    pub(crate) fn keep(&self, face: usize, world: &World) -> Keep {
        let light = &world.light;
        let (most, named) = match self.layout(face) {
            Layout::Shared | Layout::EntryOnly => (MAX_STYLES_SUP, NO_STYLE_SUP),
            Layout::Vanilla | Layout::Both | Layout::Decoupled => (BSP_STYLES, NO_STYLE_OLD),
        };
        // A negative `-facestyles` is, as a `size_t`, past every other.
        let facestyles = usize::try_from(light.facestyles.get()).unwrap_or(usize::MAX);
        let hdr = light.lit.contains(&LitOutput::LitHdr) || light.lit.contains(&LitOutput::BspxHdr);
        Keep {
            styles: facestyles.min(most),
            named,
            notice: if self.entries.is_some() {
                Notice::Info
            } else {
                Notice::Warning
            },
            dim: if hdr { Dim::Kept } else { Dim::Dropped },
        }
    }

    /// `SaveLightmapSurfaces` and the end of `LightWorld`: `faces` placed in the lighting,
    /// each lit face's lightmaps written where its layout says, the `.lit` and `.lux` made
    /// and the BSPX lumps set in `bspx` (LIGHT-18.8 to LIGHT-18.14).
    pub(crate) fn save(
        &self,
        world: &World,
        faces: &[Option<Finished>],
        bspx: &mut Bspx,
    ) -> Result<Saved, LightError> {
        let light = &world.light;
        let mut lit_out = light.lit.clone();
        // `SetLitNeeded`: a coloured map writes a `.lit`, or `RGBLIGHTING` with -novanilla,
        // unless an output was asked for.
        if lit_out.is_empty() && faces.iter().flatten().any(|face| face.coloured) {
            lit_out.insert(if self.bsp_faces == BspFaces::Omitted {
                LitOutput::Bspx
            } else {
                LitOutput::Lit
            });
        }
        // Each face's place, and for a face written twice its place at 16 texels a luxel.
        let mut next = 0_usize;
        let mut places = Vec::with_capacity(faces.len());
        for (index, face) in faces.iter().enumerate() {
            let Some(face) = face else {
                places.push((None, None));
                continue;
            };
            let count = face.styles.len();
            let vanilla = if self.layout(index) == Layout::Both
                || (self.layout(index) == Layout::Decoupled && self.bsp_faces == BspFaces::Written)
            {
                let [width, height] = face.vanilla;
                let size = width.saturating_mul(height).saturating_mul(count);
                Some(file_space(&mut next, size)?)
            } else {
                None
            };
            let own = if count > 0 {
                let size = face.width.saturating_mul(face.height).saturating_mul(count);
                Some(file_space(&mut next, size)?)
            } else {
                None
            };
            places.push((own, vanilla));
        }
        let mut buffers = Buffers::new(next, &lit_out, world);
        let mut placed = vec![Placed::UNLIT; faces.len()];
        let mut entries: Option<Vec<Entry>> = self.entries.as_ref().map(|scales| {
            scales
                .iter()
                .map(|&scale| Entry::unwritten(scale))
                .collect()
        });
        let mut decoupled =
            (self.grid == Grid::World).then(|| vec![Decoupled::UNWRITTEN; faces.len()]);
        for (index, (face, &(own, vanilla))) in faces.iter().zip(&places).enumerate() {
            let (Some(face), Some(own), Some(slot)) = (face, own, placed.get_mut(index)) else {
                continue;
            };
            let layout = self.layout(index);
            let at = i32::try_from(own).map_err(|_| LightError::Overrun)?;
            let size = [face.width, face.height];
            let mut styles = [NO_STYLE_SUP; MAX_STYLES_SUP];
            for (style, styled) in styles.iter_mut().zip(&face.styles) {
                *style = styled.style;
            }
            if let Some(entry) = entries
                .as_mut()
                .filter(|_| layout != Layout::Decoupled)
                .and_then(|all| all.get_mut(index))
            {
                *entry = Entry {
                    scale: face.luxel,
                    styles,
                    lightofs: at,
                    extent: size.map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
                };
            }
            let lightofs = match layout {
                Layout::Vanilla | Layout::Shared => at,
                Layout::EntryOnly => UNLIT,
                Layout::Both => {
                    let vanilla = vanilla.unwrap_or(own);
                    buffers.write(vanilla, face, face.vanilla);
                    i32::try_from(vanilla).map_err(|_| LightError::Overrun)?
                }
                Layout::Decoupled => {
                    if let Some(record) = decoupled.as_mut().and_then(|all| all.get_mut(index)) {
                        *record = Decoupled {
                            extent: size.map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
                            offset: at,
                            world_to_lightmap: face.world_to_lightmap.unwrap_or_default(),
                        };
                    }
                    match vanilla {
                        Some(vanilla) => {
                            buffers.write_vanilla(vanilla, face);
                            i32::try_from(vanilla).map_err(|_| LightError::Overrun)?
                        }
                        None => UNLIT,
                    }
                }
            };
            *slot = Placed {
                styles: Self::bsp_styles(&styles),
                lightofs,
            };
            buffers.write(own, face, size);
        }
        if let Some(decoupled) = &decoupled {
            bspx.set(
                DECOUPLED_LM,
                decoupled.iter().flat_map(Decoupled::bytes).collect(),
            );
        }
        // `write_litfile == lightfile_t::lit2`: the second `.lit` is written only when it is
        // the one output asked for (LIGHT-18.12).
        if lit_out.len() == 1 && lit_out.contains(&LitOutput::Lit2) {
            let lit = Self::second_lit(entries.as_deref().unwrap_or_default(), &buffers);
            return Ok(Saved {
                placed,
                lighting: buffers.grey,
                lit: Some(lit),
                lux: None,
                warnings: Vec::new(),
                files: Files::Unchanged,
            });
        }
        let mut warnings = Vec::new();
        if let Some(entries) = &entries {
            Self::entry_lumps(
                entries,
                &placed,
                light.facestyles.get(),
                bspx,
                &mut warnings,
            );
        }
        let mut saved = self.outputs(world, &lit_out, buffers, bspx);
        saved.placed = placed;
        saved.warnings = warnings;
        Ok(saved)
    }

    /// What `-litonly` keeps of each face: every lightmap it has, none warned of, as
    /// `CalculateLightmapStyles` is not run (LIGHT-18.15).
    pub(crate) const fn keep_all() -> Keep {
        Keep {
            styles: usize::MAX,
            named: NO_STYLE_SUP,
            notice: Notice::Info,
            dim: Dim::Kept,
        }
    }

    /// `SaveLitOnlyLightmapSurface` for each face and the end of `SaveLightmapSurfaces`:
    /// `faces`' lightmaps written to the places and styles `old` gives each face in a
    /// lighting of `samples` bytes, a style no lightmap has left as nothing, and the `.lit`
    /// and `.lux` made; the BSP is left as it was (LIGHT-18.15).
    pub(crate) fn save_lit_only(
        &self,
        world: &World,
        faces: &[Option<Finished>],
        (old, samples): (&[Placed], usize),
    ) -> Result<Saved, LightError> {
        if samples == 0 {
            return Err(LightError::LitOnlyUnlit);
        }
        let lit_out = world.light.lit.clone();
        let mut buffers = Buffers::new(samples, &lit_out, world);
        for (face, place) in faces.iter().zip(old) {
            let (Some(face), Ok(at)) = (face, usize::try_from(place.lightofs)) else {
                continue;
            };
            let each = face.width.saturating_mul(face.height);
            for (j, &style) in place.styles.iter().enumerate() {
                if style == NO_STYLE {
                    break;
                }
                if let Some(styled) = face
                    .styles
                    .iter()
                    .find(|styled| styled.style == u16::from(style))
                {
                    let start = at.saturating_add(j.saturating_mul(each));
                    buffers.write_style(start, face, styled, [face.width, face.height]);
                }
            }
        }
        let mut saved = self.outputs(world, &lit_out, buffers, &mut Bspx::default());
        saved.files = Files::Unchanged;
        Ok(saved)
    }

    /// The end of `SaveLightmapSurfaces` and `light_main`: the `.lit` and `.lux` files and
    /// the BSPX lumps of `buffers` that `lit_out` and `-lux` ask for, and the files written:
    /// the BSP is left as it was with `-lit2` (LIGHT-18.12, LIGHT-18.14).
    fn outputs(
        &self,
        world: &World,
        lit_out: &BTreeSet<LitOutput>,
        mut buffers: Buffers,
        bspx: &mut Bspx,
    ) -> Saved {
        let light = &world.light;
        let mut lit = None;
        if lit_out.contains(&LitOutput::LitHdr) {
            let hdr = buffers.hdr.as_deref().unwrap_or_default();
            lit = Some(lit_file(LIT_VERSION_E5BGR9, &[hdr]));
        }
        // A `.lit` of colours is written after an HDR one, over it.
        if lit_out.contains(&LitOutput::Lit) {
            let rgb = buffers.rgb.as_deref().unwrap_or_default();
            lit = Some(lit_file(LIT_VERSION, &[rgb]));
        }
        if lit_out.contains(&LitOutput::Bspx) {
            bspx.set(b"RGBLIGHTING", buffers.rgb.clone().unwrap_or_default());
        }
        let lux = light
            .lux
            .contains(&LuxOutput::Lux)
            .then(|| lit_file(LIT_VERSION, &[buffers.lux.as_deref().unwrap_or_default()]));
        if light.lux.contains(&LuxOutput::Bspx) {
            bspx.set(b"LIGHTINGDIR", buffers.lux.clone().unwrap_or_default());
        }
        if lit_out.contains(&LitOutput::BspxHdr) {
            bspx.set(b"LIGHTING_E5BGR9", buffers.hdr.clone().unwrap_or_default());
        }
        // `-novanilla` with `RGBLIGHTING`: no grey lighting.
        if self.bsp_faces == BspFaces::Omitted && lit_out.contains(&LitOutput::Bspx) {
            buffers.grey.clear();
        }
        Saved {
            placed: Vec::new(),
            lighting: buffers.grey,
            lit,
            lux,
            warnings: Vec::new(),
            files: if lit_out.contains(&LitOutput::Lit2) {
                Files::Unchanged
            } else {
                Files::Bsp
            },
        }
    }

    /// The BSP face's styles: the first four of `styles`, each its low byte, no style written
    /// as 255.
    fn bsp_styles(styles: &[u16; MAX_STYLES_SUP]) -> [u8; BSP_MAXLIGHTMAPS] {
        let mut out = [NO_STYLE; BSP_MAXLIGHTMAPS];
        for (slot, &style) in out.iter_mut().zip(styles) {
            *slot = Self::low_style(style);
        }
        out
    }

    /// A style as a byte: its low byte, no style 255.
    fn low_style(style: u16) -> u8 {
        let [low, _] = style.to_le_bytes();
        if style == NO_STYLE_SUP { NO_STYLE } else { low }
    }

    /// `WriteLitFile` version 2: the header, the counts of faces and of samples, each face's
    /// entry, then the colours and the directions (LIGHT-18.12).
    fn second_lit(entries: &[Entry], buffers: &Buffers) -> Vec<u8> {
        let samples = buffers.grey.len();
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX).to_le_bytes();
        let mut head = Vec::new();
        head.extend_from_slice(&count(entries.len()));
        head.extend_from_slice(&count(samples));
        for entry in entries {
            head.extend_from_slice(&entry.lightofs.to_le_bytes());
            for style in entry.styles.iter().take(BSP_STYLES) {
                head.extend_from_slice(&style.to_le_bytes());
            }
            for extent in entry.extent {
                head.extend_from_slice(&extent.to_le_bytes());
            }
            head.push(entry.shift());
        }
        let colours = buffers
            .rgb
            .clone()
            .unwrap_or_else(|| vec![0; samples.saturating_mul(RGB_BYTES)]);
        let directions = buffers
            .lux
            .clone()
            .unwrap_or_else(|| vec![0; samples.saturating_mul(RGB_BYTES)]);
        lit_file(LIT_VERSION_2, &[&head, &colours, &directions])
    }

    /// The end of `LightWorld`: `LMSTYLE16`, or `LMSTYLE`, when an entry's styles are not its
    /// face's or a face has more than four, and `LMOFFSET` when an entry's place is not its
    /// face's (LIGHT-18.9).
    fn entry_lumps(
        entries: &[Entry],
        placed: &[Placed],
        facestyles: i32,
        bspx: &mut Bspx,
        warnings: &mut Vec<LightWarning>,
    ) {
        let mut offsets = false;
        let mut differ = false;
        let mut highest = 0_u16;
        let mut per_face = 0_usize;
        for (entry, face) in entries.iter().zip(placed) {
            offsets |= entry.lightofs != face.lightofs;
            let used = entry
                .styles
                .iter()
                .position(|&style| style == NO_STYLE_SUP)
                .unwrap_or(MAX_STYLES_SUP);
            for (j, &style) in entry.styles.iter().take(used).enumerate() {
                if let Some(&own) = face.styles.get(j) {
                    differ |= u16::from(own) != style;
                }
                highest = highest.max(style);
            }
            per_face = per_face.max(used);
        }
        if i32::try_from(per_face).unwrap_or(i32::MAX) >= facestyles {
            warnings.push(LightWarning::StylesPerFace {
                used: per_face,
                max: facestyles,
            });
            per_face = usize::try_from(facestyles).unwrap_or(0);
        }
        differ |= per_face > BSP_STYLES;
        if differ {
            let styles = entries
                .iter()
                .flat_map(|entry| entry.styles.iter().take(per_face).copied());
            if highest >= NO_STYLE_OLD {
                bspx.set(b"LMSTYLE16", styles.flat_map(u16::to_le_bytes).collect());
            } else {
                bspx.set(b"LMSTYLE", styles.map(Self::low_style).collect());
            }
        }
        if offsets {
            let lump = entries
                .iter()
                .flat_map(|entry| entry.lightofs.to_le_bytes())
                .collect();
            bspx.set(b"LMOFFSET", lump);
        }
    }
}

/// What the lighting writes: each BSP face's styles and place, its lighting lump, the
/// `.lit`, and which files are written.
pub(crate) struct Saved {
    pub(crate) placed: Vec<Placed>,
    pub(crate) lighting: Vec<u8>,
    pub(crate) lit: Option<Vec<u8>>,
    pub(crate) lux: Option<Vec<u8>>,
    pub(crate) warnings: Vec<LightWarning>,
    pub(crate) files: Files,
}

/// The files the lighting writes (LIGHT-18.12, LIGHT-18.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Files {
    /// The BSP, and the `.lit` and `.lux` if there are any.
    Bsp,
    /// `-lit2` or `-litonly`: the `.lit` and `.lux` alone, the BSP left as it was.
    Unchanged,
}

/// The lighting lump, the `.lit`'s colours, the HDR colours and the directions as they are
/// filled.
struct Buffers {
    grey: Vec<u8>,
    rgb: Option<Vec<u8>>,
    hdr: Option<Vec<u8>>,
    lux: Option<Vec<u8>>,
}

impl Buffers {
    /// The buffers of a lighting of `samples` bytes: the colours when any colour output is
    /// asked for in `lit_out`, the HDR colours for an HDR one, the directions for `-lux`.
    fn new(samples: usize, lit_out: &BTreeSet<LitOutput>, world: &World) -> Self {
        let hdr = lit_out.contains(&LitOutput::LitHdr) || lit_out.contains(&LitOutput::BspxHdr);
        Self {
            grey: vec![0; samples],
            rgb: (!lit_out.is_empty()).then(|| vec![0; samples.saturating_mul(RGB_BYTES)]),
            hdr: hdr.then(|| vec![0; samples.saturating_mul(HDR_BYTES)]),
            lux: (!world.light.lux.is_empty()).then(|| vec![0; samples.saturating_mul(RGB_BYTES)]),
        }
    }

    /// `WriteSingleLightmap` for each style of `face`, one after another from `at`.
    fn write(&mut self, at: usize, face: &Finished, size: [usize; 2]) {
        let [width, height] = size;
        let each = width.saturating_mul(height);
        for (index, styled) in face.styles.iter().enumerate() {
            let start = at.saturating_add(index.saturating_mul(each));
            self.write_style(start, face, styled, size);
        }
    }

    /// `WriteSingleLightmap`: `styled`, a lightmap of `face`, `size` luxels across and down,
    /// from `start` on, each luxel the one of the face's lightmap at the same fraction of
    /// its size.
    fn write_style(&mut self, start: usize, face: &Finished, styled: &Styled, size: [usize; 2]) {
        let [width, height] = size;
        for t in 0..height {
            for s in 0..width {
                let from = Self::nearest(t, height, face.height)
                    .saturating_mul(face.width)
                    .saturating_add(Self::nearest(s, width, face.width));
                let colour = styled.luxels.get(from).copied().unwrap_or(Vec3::ZERO);
                let place = start.saturating_add(t.saturating_mul(width).saturating_add(s));
                self.put(place, colour);
                if let Some(lux) = &mut self.lux {
                    let direction = styled.directions.get(from).copied().unwrap_or_default();
                    let at = place.saturating_mul(RGB_BYTES);
                    if let Some(slot) = lux.get_mut(at..at.saturating_add(RGB_BYTES)) {
                        slot.copy_from_slice(&Self::lux_bytes(direction, face.lux_axes));
                    }
                }
            }
        }
    }

    /// `WriteSingleLightmap_FromDecoupled` for each style of `face`, one after another from
    /// `at`: its lightmap at 16 texels a luxel, each luxel read from the lightmap over the
    /// world as [`Styled::vanilla`] gives it, with no grey and no direction (LIGHT-18.18).
    fn write_vanilla(&mut self, at: usize, face: &Finished) {
        let [width, height] = face.vanilla;
        let each = width.saturating_mul(height);
        for (index, styled) in face.styles.iter().enumerate() {
            let start = at.saturating_add(index.saturating_mul(each));
            for (luxel, &colour) in styled.vanilla.iter().enumerate() {
                let place = start.saturating_add(luxel);
                self.put(place, colour);
                if let Some(slot) = self.grey.get_mut(place) {
                    *slot = 0;
                }
                if let Some(lux) = &mut self.lux {
                    let at = place.saturating_mul(RGB_BYTES);
                    if let Some(slot) = lux.get_mut(at..at.saturating_add(RGB_BYTES)) {
                        slot.fill(0);
                    }
                }
            }
        }
    }

    /// `(int)((s / (float)output) * actual)`: the luxel of `actual` that luxel `s` of
    /// `output` reads.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "spec LIGHT-18.8: ericw-tools scales the luxel in float and casts it to int"
    )]
    fn nearest(s: usize, output: usize, actual: usize) -> usize {
        ((s as f32 / output as f32) * actual as f32) as usize
    }

    /// A luxel's direction as `.lux` bytes: along `axes`, made a unit, each component from -1
    /// to 1 as `(c + 1) * 128` cut to an `int` and held to 255; none is straight out of the
    /// face (LIGHT-18.14).
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec LIGHT-18.14: ericw-tools casts each component to int and stores its \
                  low byte"
    )]
    fn lux_bytes(direction: Vec3, axes: [Vec3; AXES]) -> Rgb {
        let along = Vec3::from(axes.map(|axis| direction.dot(axis)));
        let unit = if along.is_zero() {
            LUX_NONE
        } else {
            normalize(along)
        };
        unit.get().map(|c| {
            let v = ((c + 1.0) * LUX_HALF) as i32;
            if v > i32::from(u8::MAX) {
                u8::MAX
            } else {
                let [low, ..] = v.to_le_bytes();
                low
            }
        })
    }

    /// Luxel `place` of every buffer: its HDR colour, then its colour and grey byte.
    fn put(&mut self, place: usize, colour: Vec3) {
        if let Some(hdr) = &mut self.hdr {
            let packed = e5bgr9(colour.map(|c| c / HDR_ONE)).to_le_bytes();
            let at = place.saturating_mul(HDR_BYTES);
            if let Some(slot) = hdr.get_mut(at..at.saturating_add(HDR_BYTES)) {
                slot.copy_from_slice(&packed);
            }
        }
        let (rgb, grey) = bytes_of(colour);
        if let Some(lit) = &mut self.rgb {
            let at = place.saturating_mul(RGB_BYTES);
            if let Some(slot) = lit.get_mut(at..at.saturating_add(RGB_BYTES)) {
                slot.copy_from_slice(&rgb);
            }
        }
        if let Some(slot) = self.grey.get_mut(place) {
            *slot = grey;
        }
    }
}

/// `HDR_PackE5BRG9`: a colour as E5BGR9, three nine-bit channels sharing a five-bit exponent,
/// each channel held to what it holds and none under 0 (LIGHT-18.11).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "spec LIGHT-18.11: ericw-tools casts the floored exponent and channels to int"
)]
fn e5bgr9(rgb: Vec3) -> u32 {
    let power = |n: i32| 2.0_f32.powi(n);
    let one = f32::from(1_u16 << E5_BITS);
    let max_representable = (one - 1.0) / one * power(E5_MAX_EXPONENT.saturating_sub(E5_BIAS));
    // `std::max(0.0f, std::min(c, max))`, which makes a NaN 0.
    let [r, g, b] = rgb.get().map(|c| {
        let c = if max_representable < c {
            max_representable
        } else {
            c
        };
        if 0.0 < c { c } else { 0.0 }
    });
    let most = r.max(g).max(b);
    if most == 0.0 {
        return 0;
    }
    let prelim = (most.log2().floor() as i32)
        .max(E5_BIAS.saturating_neg().saturating_sub(1))
        .saturating_add(1)
        .saturating_add(E5_BIAS);
    let below = prelim.saturating_sub(E5_BIAS).saturating_sub(E5_BITS);
    let max_s = (f64::from(most / power(below)) + ROUND).floor() as i32;
    let exponent = if max_s < (1 << E5_BITS) {
        prelim
    } else {
        prelim.saturating_add(1)
    }
    .clamp(0, E5_MAX_EXPONENT);
    let scale = power(exponent.saturating_sub(E5_BIAS).saturating_sub(E5_BITS));
    let channel =
        |c: f32| ((f64::from(c / scale) + ROUND).floor() as i32).clamp(0, E5_CHANNEL_MAX) as u32;
    (exponent as u32) << E5_EXPONENT | channel(b) << E5_BLUE | channel(g) << E5_GREEN | channel(r)
}

/// `GetFileSpace`: `size` bytes from `next`, which moves on to the next four-byte boundary
/// after them; the place, or an error past `int`'s range.
fn file_space(next: &mut usize, size: usize) -> Result<usize, LightError> {
    let at = *next;
    if i32::try_from(at).is_err() {
        return Err(LightError::Overrun);
    }
    *next = at.saturating_add(size.next_multiple_of(ALIGN));
    Ok(at)
}

/// A `.lit` file of `version` with `parts` after its header.
fn lit_file(version: i32, parts: &[&[u8]]) -> Vec<u8> {
    let mut lit = LIT_IDENT.to_vec();
    lit.extend_from_slice(&version.to_le_bytes());
    for part in parts {
        lit.extend_from_slice(part);
    }
    lit
}

#[cfg(test)]
mod tests;
