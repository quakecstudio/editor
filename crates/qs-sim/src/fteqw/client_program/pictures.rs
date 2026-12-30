// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PF_SelectDPDrawFlag, PF_CL_drawfill, PF_CL_drawsetcliparea, PF_CL_drawresetcliparea, PF_CL_drawpic, PF_CL_drawrotpic, PF_CL_drawsubpic, PF_CL_drawrotsubpic, PF_CL_drawrotpic_dp, PF_CL_is_cached_pic, PF_CL_precache_pic, PF_CL_uploadimage, PF_CL_readimage, PF_CL_free_pic, PF_CL_drawline, PF_CL_drawgetimagesize
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PR_TranslateTextureFormat
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_BlockSizeForEncoding
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/r_2d.c, R2D_FillBlock, R2D_Image, R2D_Image2dQuad, R2D_Line

//! The pictures that a program draws on the screen (CSM-21).

use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::polygons::{Mixing, PolygonStyle, Shape, Sides, Vertex};
use super::scene::{Drawing, DrawnLast};
use super::side::Canvas;
use super::view::{Rect, TextureSlot};
use crate::builtins::{PARM3, PARM4, PARM5, PARM6, PARM7};
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;

/// How the pixels of an image are written, by the numbers that programs have for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Rgba8,
    Rgba16Float,
    Rgba32Float,
    Depth16,
    Depth24,
    Depth32,
    R8,
    R16Float,
    R32Float,
    A2Bgr10,
    Rgb565,
    Rgba4444,
    Rg8,
    Rgb32Float,
    /// A byte for each pixel, then the 256 colours of 3 or 4 bytes.
    Palette24,
    Palette32,
}

impl ImageFormat {
    /// Each at its number less 1, with the bytes of a pixel.
    const ALL: [(Self, usize); 16] = [
        (Self::Rgba8, 4),
        (Self::Rgba16Float, 8),
        (Self::Rgba32Float, 16),
        (Self::Depth16, 2),
        (Self::Depth24, 3),
        (Self::Depth32, 4),
        (Self::R8, 1),
        (Self::R16Float, 2),
        (Self::R32Float, 4),
        (Self::A2Bgr10, 4),
        (Self::Rgb565, 2),
        (Self::Rgba4444, 2),
        (Self::Rg8, 2),
        (Self::Rgb32Float, 12),
        (Self::Palette24, 1),
        (Self::Palette32, 1),
    ];

    /// `PR_TranslateTextureFormat`: `None` for a number that no format has.
    #[must_use]
    pub fn of(number: i32) -> Option<Self> {
        let place = usize::try_from(number).ok()?.checked_sub(1)?;
        Self::ALL.get(place).map(|(format, _)| *format)
    }

    /// `PR_UnTranslateTextureFormat`.
    fn number(self) -> i32 {
        let mut numbered = (1..).zip(Self::ALL);
        let found = numbered.find(|(_, (format, _))| *format == self);
        found.map_or(0, |(number, _)| number)
    }

    /// How many bytes an image of `width` by `height` has.
    fn bytes(self, width: usize, height: usize) -> usize {
        const PALETTE_24: usize = 768;
        const PALETTE_32: usize = 1024;
        let of_pixel = Self::ALL.iter().find(|(format, _)| *format == self);
        let of_pixel = of_pixel.map_or(0, |(_, bytes)| *bytes);
        let palette = match self {
            Self::Palette24 => PALETTE_24,
            Self::Palette32 => PALETTE_32,
            _ => 0,
        };
        width
            .saturating_mul(height)
            .saturating_mul(of_pixel)
            .saturating_add(palette)
    }
}

/// An image, from its upper left corner on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub format: ImageFormat,
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// The two corners of a picture that has been turned.
struct Turned {
    pivot: Vec3,
    mins: Vec3,
    maxs: Vec3,
    degrees: f32,
}

impl Turned {
    /// The place of each corner, clockwise from the first.
    fn corners(&self) -> [Vec3; 4] {
        use core::f64::consts::PI;
        const HALF_TURN: f64 = 180.0;
        let angle = f64::from(self.degrees) * PI / HALF_TURN;
        let [sine, cosine] = [angle.sin(), angle.cos()].map(double_to_float);
        let across = Vec3::new(cosine, sine, 0.0);
        let down = Vec3::new(-sine, cosine, 0.0);
        let (mins, maxs) = (self.mins, self.maxs);
        let ends = [
            (mins.x(), mins.y()),
            (maxs.x(), mins.y()),
            (maxs.x(), maxs.y()),
            (mins.x(), maxs.y()),
        ];
        ends.map(|(x, y)| self.pivot.with_z(0.0) + across * x + down * y)
    }
}

/// The corners of a rectangle, clockwise from the upper left one.
fn corners_of(place: Vec3, size: Vec3) -> [Vec3; 4] {
    let (left, top) = (place.x(), place.y());
    let (right, bottom) = (left + size.x(), top + size.y());
    [
        Vec3::new(left, top, 0.0),
        Vec3::new(right, top, 0.0),
        Vec3::new(right, bottom, 0.0),
        Vec3::new(left, bottom, 0.0),
    ]
}

/// All of a picture.
pub(super) const WHOLE: (Vec3, Vec3) = (Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0));

/// What a picture is drawn with.
pub(super) struct Paint {
    pub(super) color: Vec3,
    pub(super) alpha: f32,
    pub(super) mixing: Mixing,
}

impl Paint {
    pub(super) fn rgba(&self) -> [f32; 4] {
        let [red, green, blue] = self.color.get();
        [red, green, blue, self.alpha]
    }

    /// How a picture on the screen is drawn with it.
    const fn style(&self, shader: Vec<u8>) -> PolygonStyle {
        PolygonStyle {
            shader,
            mixing: self.mixing,
            sides: Sides::Both,
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that draws pictures; `None` when it is another's.
    pub(super) fn pictures(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CLDrawfill => self.drawfill(),
            Function::CLDrawsetcliparea => self.drawsetcliparea(),
            Function::CLDrawresetcliparea => {
                self.world().clip(None);
                self.give(1.0)
            }
            Function::CLDrawpic => self.drawpic(),
            Function::CLDrawsubpic => self.drawsubpic(),
            Function::CLDrawrotpic => self.drawrotpic(),
            Function::CLDrawrotpicDp => self.drawrotpic_dp(),
            Function::CLDrawrotsubpic => self.drawrotsubpic(),
            Function::CLDrawline => self.drawline(),
            Function::CLDrawgetimagesize => self.drawgetimagesize(),
            Function::CLIsCachedPic => self.iscachedpic(),
            Function::CLPrecachePic => self.precache_pic(),
            Function::CLUploadimage => self.uploadimage(),
            Function::CLReadimage => self.readimage(),
            // Another picture may be drawn from the same image.
            Function::CLFreePic => Ok(()),
            _ => return None,
        })
    }

    /// `PF_SelectDPDrawFlag`: how the flags in parameter `n`, which the call may not have, mix
    /// what is drawn (CSM-21.1).
    pub(super) fn mixing(&mut self, n: u16) -> Result<Mixing, RunError> {
        let flags = self.optional(n)?.map_or(0, float_to_int);
        self.mixing_of(flags)
    }

    fn mixing_of(&mut self, flags: i32) -> Result<Mixing, RunError> {
        const MODE: i32 = 3;
        let mut world = self.world();
        let side = world.side();
        side.drawn_last = DrawnLast::Flat;
        let has_target = side.view.textures.contains_key(&TextureSlot::Target(0));
        if side.canvas == Canvas::Missing && !has_target {
            // It is not said again before the next frame.
            side.canvas = Canvas::Screen;
            let text = "Detected attempt to draw to framebuffer where framebuffer is not valid\n";
            self.call().warn(text);
        }
        Ok(if flags & MODE == 1 {
            Mixing::Added
        } else {
            Mixing::Shaders
        })
    }

    /// The colour in parameter `n` and the alpha in the next, with the flags in the one after.
    fn paint(&mut self, n: u16) -> Result<Paint, RunError> {
        let color = self.point(n)?;
        let alpha = self.number_of(n.saturating_add(1))?;
        let mixing = self.mixing(n.saturating_add(2))?;
        Ok(Paint {
            color,
            alpha,
            mixing,
        })
    }

    fn drawfill(&mut self) -> Result<(), RunError> {
        let (place, size) = (self.point(0)?, self.point(1)?);
        let paint = self.paint(2)?;
        self.world().fill((place, size), &paint);
        self.give(1.0)
    }

    fn drawsetcliparea(&mut self) -> Result<(), RunError> {
        let area = Rect {
            corner: [self.number_of(0)?, self.number_of(1)?],
            size: [self.number_of(2)?, self.number_of(PARM3)?],
        };
        self.world().clip(Some(area));
        self.give(1.0)
    }

    /// `PF_CL_drawpic` (CSM-21.2).
    fn drawpic(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let name = self.text(1)?;
        let size = self.point(2)?;
        let paint = self.paint(PARM3)?;
        let mut world = self.world();
        // Only the name of a texture that the program made has a colon.
        let is_there = !name.contains(&b':') || world.picture_size(&name).is_some();
        let name = if is_there {
            name
        } else {
            b"no_texture".to_vec()
        };
        world.picture((place, size), (name, WHOLE), &paint);
        self.give(if is_there { 1.0 } else { 0.0 })
    }

    fn drawsubpic(&mut self) -> Result<(), RunError> {
        let (place, size) = (self.point(0)?, self.point(1)?);
        let name = self.text(2)?;
        let part = (self.point(PARM3)?, self.point(PARM4)?);
        let paint = self.paint(PARM5)?;
        self.world().picture((place, size), (name, part), &paint);
        self.give(1.0)
    }

    fn drawrotpic(&mut self) -> Result<(), RunError> {
        let (pivot, mins, maxs) = (self.point(0)?, self.point(1)?, self.point(2)?);
        let name = self.text(PARM3)?;
        let (color, alpha) = (self.point(PARM4)?, self.number_of(PARM5)?);
        let turned = Turned {
            pivot,
            mins,
            maxs,
            degrees: self.number_of(PARM6)?,
        };
        let mixing = self.mixing(PARM7)?;
        let paint = Paint {
            color,
            alpha,
            mixing,
        };
        self.turned_picture(&turned, (name, WHOLE), &paint)
    }

    fn drawrotpic_dp(&mut self) -> Result<(), RunError> {
        let pivot = self.point(0)?;
        let name = self.text(1)?;
        let (size, mins) = (self.point(2)?, self.point(PARM3)?);
        let turned = Turned {
            pivot,
            mins,
            maxs: size - mins,
            degrees: self.number_of(PARM4)?,
        };
        let paint = self.paint(PARM5)?;
        self.turned_picture(&turned, (name, WHOLE), &paint)
    }

    /// `PF_CL_drawrotsubpic`: the last parameter is the alpha, the angle and the flags.
    fn drawrotsubpic(&mut self) -> Result<(), RunError> {
        let (pivot, mins, maxs) = (self.point(0)?, self.point(1)?, self.point(2)?);
        let name = self.text(PARM3)?;
        let part = (self.point(PARM4)?, self.point(PARM5)?);
        let color = self.point(PARM6)?;
        let [alpha, degrees, flags] = self.point(PARM7)?.get();
        let turned = Turned {
            pivot,
            mins,
            maxs,
            degrees,
        };
        let mixing = self.mixing_of(float_to_int(flags))?;
        let paint = Paint {
            color,
            alpha,
            mixing,
        };
        self.turned_picture(&turned, (name, part), &paint)
    }

    fn turned_picture(
        &mut self,
        turned: &Turned,
        picture: (Vec<u8>, (Vec3, Vec3)),
        paint: &Paint,
    ) -> Result<(), RunError> {
        self.world().quad(turned.corners(), picture, paint);
        self.give(1.0)
    }

    fn drawline(&mut self) -> Result<(), RunError> {
        let ends = [self.point(1)?, self.point(2)?];
        let paint = self.paint(PARM3)?;
        let mut world = self.world();
        let vertices = ends.map(|place| Vertex {
            place: place.with_z(0.0),
            texture: [0.0; 2],
            color: paint.rgba(),
        });
        let style = paint.style(Vec::new());
        world.end_own_polygons();
        let side = world.side();
        side.draw_flat(style, Shape::Lines, (vertices.to_vec(), &[0, 1]));
        Ok(())
    }

    fn drawgetimagesize(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let mut world = self.world();
        world.know_picture(&name);
        let size = world.picture_size(&name);
        let [width, height] = size.unwrap_or_default().map(int_to_float);
        self.read(|call| call.call().return_vector([width, height, 0.0]))
    }

    fn iscachedpic(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let mut world = self.world();
        let side = world.side();
        let is_known = side.pictures.contains(&name) || side.devices.get().has_shader(&name);
        self.give(if is_known { 1.0 } else { 0.0 })
    }

    /// `PF_CL_precache_pic` (CSM-21.4).
    fn precache_pic(&mut self) -> Result<(), RunError> {
        const MUST_LOAD: i32 = 512;
        let name = self.text(0)?;
        let text = self.whole(0)?;
        let mut flags = self.optional(1)?.map_or(0, float_to_int);
        let mut world = self.world();
        if world.is_on("pr_precachepic_slow") {
            flags |= MUST_LOAD;
        }
        world.know_picture(&name);
        let is_there = flags & MUST_LOAD == 0 || world.picture_size(&name).is_some();
        self.give_int(if is_there { text } else { 0 })
    }

    /// `PF_CL_uploadimage` (CSM-21.5).
    fn uploadimage(&mut self) -> Result<(), RunError> {
        const LARGEST: i32 = 16384;
        const PIXEL: i32 = 4;
        let name = self.text(0)?;
        let (width, height) = (self.whole(1)?, self.whole(2)?);
        let address = self.whole(PARM3)?;
        let argc = self.call().argc();
        let size = if argc > PARM4 {
            self.whole(PARM4)?
        } else {
            width.wrapping_mul(height).wrapping_mul(PIXEL)
        };
        let format = if argc > PARM5 {
            ImageFormat::of(self.whole(PARM5)?)
        } else {
            Some(ImageFormat::Rgba8)
        };
        let sizes = 0..=LARGEST;
        if !sizes.contains(&width) || !sizes.contains(&height) {
            return self.refuse("PF_CL_uploadimage: dimensions are out of range\n");
        }
        let mut world = self.world();
        let bytes = u32::try_from(address)
            .ok()
            .filter(|address| *address != 0)
            .and_then(|address| {
                let size = usize::try_from(size).ok()?;
                world.vm.machine_view().read_memory(address, size)
            });
        let Some(pixels) = bytes else {
            return self.refuse("PF_CL_uploadimage: invalid source\n");
        };
        let image = match format {
            Some(format) => {
                let [across, down] = [width, height].map(|side| usize::try_from(side).unwrap_or(0));
                let is_whole = pixels.len() == format.bytes(across, down);
                is_whole.then_some(Image {
                    format,
                    width,
                    height,
                    pixels,
                })
            }
            // Without a format the bytes are those of a whole file.
            None => world.side().devices.get().image(&name, &pixels),
        };
        let is_image = image.is_some();
        if let Some(image) = image {
            world.upload(name, image);
        }
        self.give_int(i32::from(is_image))
    }

    /// `PF_CL_readimage` (CSM-21.6).
    fn readimage(&mut self) -> Result<(), RunError> {
        /// The address, the width, the height and the format.
        const ANSWERS: usize = 4;
        let name = self.text(0)?;
        let mut world = self.world();
        let file = world.server.builtins.engine().fte.host.system().read(&name);
        let image = file.and_then(|file| world.side().devices.get().image(&name, &file));
        let mut answers = [0; ANSWERS];
        if let Some(image) = image {
            let size = i32::try_from(image.pixels.len()).unwrap_or(i32::MAX);
            let mut call = self.call();
            let address = call.allocate(size);
            let written =
                address.and_then(|address| call.write_pointer(address, size, &image.pixels));
            if let (Some(address), Some(())) = (address, written) {
                answers = [address, image.width, image.height, image.format.number()];
            }
        }
        let [address, sizes @ ..] = answers;
        self.read(|call| {
            for (n, value) in (1..).zip(sizes) {
                call.call().set_parm(n, Slot::from_i32(value))?;
            }
            Ok(())
        })?;
        self.give_int(address)
    }
}

impl ServerCall<'_, '_, '_> {
    /// `BE_Scissor`: whatever is drawn next is seen only in `area`.
    fn clip(&mut self, area: Option<Rect>) {
        self.end_polygons();
        let side = self.side();
        side.drawn_last = DrawnLast::Flat;
        side.asked.drawings.push(Drawing::Clip(area));
    }

    /// `R2D_FillBlock`.
    pub(super) fn fill(&mut self, (place, size): (Vec3, Vec3), paint: &Paint) {
        self.quad(corners_of(place, size), (Vec::new(), WHOLE), paint);
    }

    /// `R2D_Image`: a size below 0 turns the picture over.
    pub(super) fn picture(
        &mut self,
        (place, size): (Vec3, Vec3),
        (name, (from, part)): (Vec<u8>, (Vec3, Vec3)),
        paint: &Paint,
    ) {
        let is_flipped = (size.x() < 0.0) != (size.y() < 0.0);
        if is_flipped {
            let area = (place + size, -size);
            self.quad(
                corners_of(area.0, area.1),
                (name, (from + part, -part)),
                paint,
            );
        } else {
            self.quad(corners_of(place, size), (name, (from, part)), paint);
        }
    }

    fn quad(
        &mut self,
        corners: [Vec3; 4],
        (name, (from, part)): (Vec<u8>, (Vec3, Vec3)),
        paint: &Paint,
    ) {
        /// The two triangles of a rectangle.
        const HALVES: [usize; 6] = [0, 1, 2, 0, 2, 3];
        let in_picture = corners_of(from, part);
        let vertices = corners.into_iter().zip(in_picture);
        let vertices = vertices.map(|(place, texture)| Vertex {
            place,
            texture: [texture.x(), texture.y()],
            color: paint.rgba(),
        });
        let vertices = vertices.collect();
        self.know_picture(&name);
        self.end_own_polygons();
        let style = paint.style(name);
        let side = self.side();
        side.draw_flat(style, Shape::Triangles, (vertices, &HALVES));
    }

    /// From now on the picture counts as one that has been asked for.
    fn know_picture(&mut self, name: &[u8]) {
        let side = self.side();
        if !name.is_empty() && !side.pictures.contains(name) {
            side.pictures.insert(name.to_vec());
        }
    }

    /// `R_GetShaderSizes`: `None` for a picture that is not there.
    pub(super) fn picture_size(&mut self, name: &[u8]) -> Option<[i32; 2]> {
        let side = self.side();
        let made = side.texture_sizes.get(name).copied();
        made.or_else(|| side.devices.get().picture_size(name))
    }

    fn upload(&mut self, name: Vec<u8>, image: Image) {
        self.end_polygons();
        let side = self.side();
        let size = [image.width, image.height];
        side.texture_sizes.insert(name.clone(), size);
        side.asked.drawings.push(Drawing::Image(name, image));
    }
}
