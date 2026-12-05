// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/write.cc, WriteLitFile, GetFileSpace, WriteSingleLightmap, SaveLightmapSurface, SaveLightmapSurfaces
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, LightWorld, SetLitNeeded, light_main
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/litfile.cc, HDR_PackE5BRG9

//! Where each face's finished lightmaps go (LIGHT-18.8 to LIGHT-18.12): their place in the
//! lighting lump, the BSPX lumps that give a face more styles or another scale than the BSP
//! holds, the `.lit` file in its three versions, and the BSPX lumps of coloured and HDR light.

use qs_bsp::{BSP_MAXLIGHTMAPS, Bspx};

use crate::extended::keys::World;
use crate::extended::options::{LitOutput, Switch};
use crate::extended::output::{Dim, Finished, Keep, bytes_of};
use crate::lump::{LIT_IDENT, LIT_VERSION, Placed};
use crate::{AXES, LightError, LightWarning, NO_STYLE, Notice, Vec3};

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
}

/// The scale of each face's luxels, and whether BSPX entries are written (`faces_sup`,
/// `LightWorld`).
pub(crate) struct Scales {
    /// The world's scale (LIGHT-12.9).
    world: f32,
    /// Each face's scale from `LMSHIFT`, or the world's, when there are entries.
    entries: Option<Vec<f32>>,
    novanilla: bool,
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
            novanilla: light.has(Switch::NoVanilla),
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
        let Some(scale) = self.entry_scale(face) else {
            return Layout::Vanilla;
        };
        #[expect(
            clippy::float_cmp,
            reason = "spec LIGHT-18.8: ericw-tools compares the two scales exactly"
        )]
        let shared = scale == self.world;
        if shared {
            Layout::Shared
        } else if self.novanilla {
            Layout::EntryOnly
        } else {
            Layout::Both
        }
    }

    /// What face `face` may keep (`CalculateLightmapStyles`, LIGHT-18.13): `-facestyles`
    /// styles, at most 16 in its entry or 4 in the BSP's face.
    pub(crate) fn keep(&self, face: usize, world: &World) -> Keep {
        let light = &world.light;
        let (most, named) = match self.layout(face) {
            Layout::Shared | Layout::EntryOnly => (MAX_STYLES_SUP, NO_STYLE_SUP),
            Layout::Vanilla | Layout::Both => (BSP_STYLES, NO_STYLE_OLD),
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
    /// each lit face's lightmaps written where its layout says, the `.lit` made and the BSPX
    /// lumps set in `bspx` (LIGHT-18.8 to LIGHT-18.12).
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
            lit_out.insert(if self.novanilla {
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
            let vanilla = if self.layout(index) == Layout::Both {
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
        let hdr = lit_out.contains(&LitOutput::LitHdr) || lit_out.contains(&LitOutput::BspxHdr);
        let mut buffers = Buffers {
            grey: vec![0; next],
            rgb: (!lit_out.is_empty()).then(|| vec![0; next.saturating_mul(RGB_BYTES)]),
            hdr: hdr.then(|| vec![0; next.saturating_mul(HDR_BYTES)]),
        };
        let mut placed = vec![Placed::UNLIT; faces.len()];
        let mut entries: Option<Vec<Entry>> = self.entries.as_ref().map(|scales| {
            scales
                .iter()
                .map(|&scale| Entry::unwritten(scale))
                .collect()
        });
        for (index, (face, &(own, vanilla))) in faces.iter().zip(&places).enumerate() {
            let (Some(face), Some(own), Some(slot)) = (face, own, placed.get_mut(index)) else {
                continue;
            };
            let at = i32::try_from(own).map_err(|_| LightError::Overrun)?;
            let size = [face.width, face.height];
            let mut styles = [NO_STYLE_SUP; MAX_STYLES_SUP];
            for (style, styled) in styles.iter_mut().zip(&face.styles) {
                *style = styled.style;
            }
            if let Some(entry) = entries.as_mut().and_then(|all| all.get_mut(index)) {
                *entry = Entry {
                    scale: face.luxel,
                    styles,
                    lightofs: at,
                    extent: size.map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
                };
            }
            let lightofs = match self.layout(index) {
                Layout::Vanilla | Layout::Shared => at,
                Layout::EntryOnly => UNLIT,
                Layout::Both => {
                    let vanilla = vanilla.unwrap_or(own);
                    buffers.write(vanilla, face, face.vanilla);
                    i32::try_from(vanilla).map_err(|_| LightError::Overrun)?
                }
            };
            *slot = Placed {
                styles: Self::bsp_styles(&styles),
                lightofs,
            };
            buffers.write(own, face, size);
        }
        let mut warnings = Vec::new();
        if lit_out.contains(&LitOutput::Lit2) {
            let lit = Self::second_lit(entries.as_deref().unwrap_or_default(), &buffers);
            return Ok(Saved {
                placed,
                lighting: buffers.grey,
                lit: Some(lit),
                warnings,
                files: Files::LitOnly,
            });
        }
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
        if lit_out.contains(&LitOutput::BspxHdr) {
            bspx.set(b"LIGHTING_E5BGR9", buffers.hdr.clone().unwrap_or_default());
        }
        if let Some(entries) = &entries {
            Self::entry_lumps(
                entries,
                &placed,
                light.facestyles.get(),
                bspx,
                &mut warnings,
            );
        }
        // `-novanilla` with `RGBLIGHTING`: no grey lighting.
        if self.novanilla && lit_out.contains(&LitOutput::Bspx) {
            buffers.grey.clear();
        }
        Ok(Saved {
            placed,
            lighting: buffers.grey,
            lit,
            warnings,
            files: Files::Bsp,
        })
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
        let directions = vec![0; samples.saturating_mul(RGB_BYTES)];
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
    pub(crate) warnings: Vec<LightWarning>,
    pub(crate) files: Files,
}

/// The files the lighting writes (LIGHT-18.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Files {
    /// The BSP, and the `.lit` if there is one.
    Bsp,
    /// `-lit2`: the `.lit` alone, the BSP left as it was.
    LitOnly,
}

/// The lighting lump, the `.lit`'s colours and the HDR colours as they are filled.
struct Buffers {
    grey: Vec<u8>,
    rgb: Option<Vec<u8>>,
    hdr: Option<Vec<u8>>,
}

impl Buffers {
    /// `WriteSingleLightmap`: each style of `face`, `size` luxels across and down, from
    /// `at` on, each luxel the one of the face's lightmap at the same fraction of its size.
    fn write(&mut self, at: usize, face: &Finished, size: [usize; 2]) {
        let [width, height] = size;
        let each = width.saturating_mul(height);
        for (index, styled) in face.styles.iter().enumerate() {
            let start = at.saturating_add(index.saturating_mul(each));
            for t in 0..height {
                for s in 0..width {
                    let from = Self::nearest(t, height, face.height)
                        .saturating_mul(face.width)
                        .saturating_add(Self::nearest(s, width, face.width));
                    let colour = styled.luxels.get(from).copied().unwrap_or([0.0; AXES]);
                    let place = start.saturating_add(t.saturating_mul(width).saturating_add(s));
                    self.put(place, colour);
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
    let [r, g, b] = rgb.map(|c| {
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
