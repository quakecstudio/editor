// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, DrawPass, DrawMeshes, Shader_BindTextureForPass, BE_SendPassBlendDepthMask, GLBE_Scissor
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, R_GetShaderSizes, R_BuildDefaultTexnums, R_RemapShader
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_DrawScaleChar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/r_2d.c, R2D_Init, R2D_SafePicFromWad
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PF_CL_drawpic

//! Turns what a game's programs draw into triangles and lines that the GPU draws (FTEMAT-10).

use core::ops::Range;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use qc_builtins::engine_state::Cvars;
use qc_builtins::fte::funstring::Drawn;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_client::{DrawnParts, Scene};
use qs_sim::client_program::{
    Drawing, Font, Image as MadeImage, ImageFormat, Mixing, Polygons, Rect, Screen, Shape, Sides,
    Text,
};
use qs_units::Vec3;

use crate::fonts::{Fonts, GlyphColors, GlyphImage, PageNumber};
use crate::gpu::View;
use crate::images::{GameFiles, GameImages, Levels, PaintImage};
use crate::material::{
    AlphaTest, Blend, Channels, DepthTest, DepthWrite, Dialect, Factor, Filter, Hidden, ImageUse,
    Material, MaterialFiles, Pass, Source, Usual, Wrap, without_extension,
};
use crate::mesh::{Image, Palette};
use crate::{RGB, RGBA_BYTES};

mod batches;
mod pixels;
mod scenes;
mod surface;
mod view;
mod waves;

use batches::{Batch, Forced, Seen, Walls};
pub(crate) use scenes::MapSeen;
pub use scenes::map_scene;
use surface::{Surface, Wearer};
use waves::Noise;

/// A corner as the GPU draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintVertex {
    /// Where it is in clip space.
    pub clip: [f32; 4],
    pub texture: [f32; 2],
    pub color: [f32; RGBA_BYTES],
}

/// How the GPU mixes what it draws with what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaintState {
    /// `None` when it takes the place of what is there.
    pub blend: Option<Blend>,
    pub test: AlphaTest,
    pub depth: DepthTest,
    pub write: DepthWrite,
    pub channels: Channels,
    pub hidden: Hidden,
    pub shape: Shape,
    pub nearer: Nearer,
}

/// `polyoffset_t`: how much nearer than its place something is drawn, so that what it lies on does
/// not hide it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Nearer {
    #[default]
    NotAtAll,
    /// By this many of the smallest steps of depth, and more where it is steep.
    By(i32),
}

impl Nearer {
    /// `Shader_PolygonOffset`: what `polygonoffset` asks for.
    fn of(offset: Option<f32>) -> Self {
        const STEPS: f32 = 25.0;
        offset.map_or(Self::NotAtAll, |by| Self::By(float_to_int(STEPS * by)))
    }

    /// How much is added to the depth.
    pub(crate) const fn steps(self) -> i32 {
        match self {
            Self::NotAtAll => 0,
            Self::By(steps) => steps.wrapping_neg(),
        }
    }

    pub(crate) const fn slope(self) -> f32 {
        const SLOPE: f32 = -0.05;
        match self {
            Self::NotAtAll => 0.0,
            Self::By(_) => SLOPE,
        }
    }
}

/// When something is drawn, of the parts of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    /// Before the map.
    Behind,
    /// With the solid parts of the map.
    Solid,
    /// After the water.
    Blended,
    /// Over all of the view.
    #[default]
    Screen,
}

/// Corners that are drawn in one way.
#[derive(Clone, Debug)]
pub struct PaintDraw {
    /// Which of the frame's corners.
    pub vertices: Range<u32>,
    pub image: Arc<PaintImage>,
    pub filter: Filter,
    pub wrap: Wrap,
    pub state: PaintState,
    /// The part of the screen that it is seen in, its corner and its size as shares of the whole.
    pub clip: Option<Rect>,
    pub layer: Layer,
}

/// What a program has drawn of a frame, in its order.
#[derive(Clone, Debug, Default)]
pub struct PaintFrame {
    pub vertices: Vec<PaintVertex>,
    pub draws: Vec<PaintDraw>,
    pub(crate) seen: MapSeen,
}

/// Who draws the view of a frame.
#[derive(Clone, Copy, Debug)]
pub enum DrawnView<'a> {
    /// The client, as this has it, along these angles.
    Client(&'a View, [f32; 3]),
    /// A program, with a scene if it wants one.
    Program,
}

/// What there is to paint in a frame.
#[derive(Clone, Copy, Debug)]
pub struct PaintRequest<'a> {
    pub drawings: &'a [Drawing],
    pub screen: &'a Screen,
    /// Seconds since the start.
    pub time: f64,
    pub view: DrawnView<'a>,
    /// The client's own scene, or what the program's scene that shows the map has made of it.
    pub scene: &'a Scene,
    /// What each scene among `drawings` shows, in their order.
    pub parts: &'a [DrawnParts],
}

/// The image of a draw while its frame is made: the page of a font may still get characters.
#[derive(Clone, Debug)]
enum FrameImage {
    Whole(Arc<PaintImage>),
    Page(PageNumber),
}

impl FrameImage {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Whole(one), Self::Whole(other)) => Arc::ptr_eq(one, other),
            (Self::Page(one), Self::Page(other)) => one == other,
            (Self::Whole(_), Self::Page(_)) | (Self::Page(_), Self::Whole(_)) => false,
        }
    }
}

/// How the image of a draw is read.
#[derive(Clone, Debug)]
struct Look {
    image: FrameImage,
    filter: Filter,
    wrap: Wrap,
}

impl Look {
    /// `image` as it is.
    const fn plain(image: Arc<PaintImage>) -> Self {
        Self {
            image: FrameImage::Whole(image),
            filter: Filter::Usual,
            wrap: Wrap::Clamp,
        }
    }

    /// A skin, read as `material` has its own image read.
    fn of_skin(image: Arc<PaintImage>, material: &Material) -> Self {
        let asked = material.images.diffuse.as_ref();
        Self {
            image: FrameImage::Whole(image),
            filter: asked.map_or(Filter::Usual, |asked| asked.filter),
            wrap: asked.map_or(Wrap::Repeat, |asked| asked.wrap),
        }
    }
}

#[derive(Clone, Debug)]
struct FrameDraw {
    vertices: Range<u32>,
    look: Look,
    state: PaintState,
    clip: Option<Rect>,
    layer: Layer,
}

/// A frame while it is made.
#[derive(Debug, Default)]
struct Sheet {
    vertices: Vec<PaintVertex>,
    draws: Vec<FrameDraw>,
    clip: Option<Rect>,
    layer: Layer,
    /// How many scenes there are already.
    scenes: usize,
    seen: MapSeen,
}

impl Sheet {
    /// Adds `vertices`, to the last draw when that is of the same kind.
    fn add(
        &mut self,
        vertices: impl IntoIterator<Item = PaintVertex>,
        look: Look,
        state: PaintState,
    ) {
        let count = |list: &[PaintVertex]| u32::try_from(list.len()).unwrap_or(u32::MAX);
        let first = count(&self.vertices);
        self.vertices.extend(vertices);
        let end = count(&self.vertices);
        if first == end {
            return;
        }
        if let Some(last) = self.draws.last_mut()
            && last.state == state
            && last.clip == self.clip
            && last.layer == self.layer
            && last.look.image.is(&look.image)
            && last.look.filter == look.filter
            && last.look.wrap == look.wrap
        {
            last.vertices.end = end;
            return;
        }
        self.draws.push(FrameDraw {
            vertices: first..end,
            look,
            state,
            clip: self.clip,
            layer: self.layer,
        });
    }
}

/// What a material is asked for, which says what it is when no script does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Purpose {
    Picture,
    /// `R_RegisterShader` for polygons in the map.
    Polygon,
    /// Polygons with no picture, in their colours alone: `fill_trans`.
    Plain,
}

impl Purpose {
    const PLAIN: &str = "{
        program defaultfill
        { map $whiteimage\n rgbgen vertex\n alphagen vertex\n blendfunc blend\n maskalpha\n }
    }";

    const fn usual(self) -> Usual<'static> {
        match self {
            Self::Picture => Usual::Picture,
            Self::Polygon => Usual::Polygon,
            Self::Plain => Usual::Script(Self::PLAIN),
        }
    }

    const fn levels(self) -> Levels {
        match self {
            Self::Picture | Self::Plain => Levels::One,
            Self::Polygon => Levels::Mipmapped,
        }
    }
}

/// `R_RemapShader`: another material that a material looks like.
#[derive(Clone, Debug, PartialEq)]
struct Remap {
    from: String,
    to: String,
    /// How many seconds its time is behind.
    behind: f32,
}

impl Remap {
    /// The name that `name` has by it, with what is behind a `#` kept.
    fn renamed(&self, name: &str) -> Option<String> {
        let rest = name.strip_prefix(&*self.from)?;
        (rest.is_empty() || rest.starts_with('#')).then(|| format!("{}{rest}", self.to))
    }
}

/// Draws the pictures, the polygons and the text of a game's programs.
pub struct Painter {
    materials: MaterialFiles,
    images: GameImages,
    fonts: Fonts,
    settings: Cvars,
    known: HashMap<(String, Purpose), Rc<Material>>,
    remaps: Vec<Remap>,
    noise: Rc<Noise>,
}

impl Painter {
    /// A painter with the images and fonts among `files`, 8-bit ones in the colours of `palette`.
    #[must_use]
    pub fn new(files: Rc<dyn GameFiles>, palette: Palette, settings: Cvars) -> Self {
        let is_smooth = settings
            .value("r_font_linear")
            .is_none_or(|value| value != 0.0);
        let filter = if is_smooth {
            Filter::Linear
        } else {
            Filter::Nearest
        };
        Self {
            materials: MaterialFiles::default(),
            images: GameImages::new(files, palette),
            fonts: Fonts::new(filter),
            settings,
            known: HashMap::new(),
            remaps: Vec::new(),
            noise: Rc::default(),
        }
    }

    /// The settings that scripts ask for and that text is drawn by.
    pub const fn settings_mut(&mut self) -> &mut Cvars {
        &mut self.settings
    }

    pub const fn images_mut(&mut self) -> &mut GameImages {
        &mut self.images
    }

    /// Takes in a file of materials.
    pub fn add_materials(&mut self, text: Vec<u8>, dialect: Dialect) {
        self.materials.add(text, dialect);
        self.known.clear();
    }

    /// `R_GetShaderSizes`: how large the picture `name` is, `None` when there is none.
    pub fn picture_size(&mut self, name: &[u8]) -> Option<[i32; 2]> {
        let material = self.material(&String::from_utf8_lossy(name), Purpose::Picture);
        self.size_of(&material, Purpose::Picture)
    }

    /// The image in `file`, `None` when it is of no kind that is known.
    #[must_use]
    pub fn read_image(&self, file: &[u8]) -> Option<MadeImage> {
        let image = Image::of_file(file, self.images.palette())?;
        Some(MadeImage {
            format: ImageFormat::Rgba8,
            width: i32::try_from(image.width).ok()?,
            height: i32::try_from(image.height).ok()?,
            pixels: image.rgba,
        })
    }

    /// Whether a material is already known as `name`.
    #[must_use]
    pub fn knows(&self, name: &[u8]) -> bool {
        let name = String::from_utf8_lossy(name);
        self.known.keys().any(|(known, _)| *known == name)
    }

    /// `c->advance`: how many pixels after `glyph` the next one starts.
    pub fn glyph_width(&mut self, font: &Font, glyph: Drawn) -> i32 {
        let shown = self.fonts.character(&mut self.images, font, glyph);
        shown.glyph.advance
    }

    /// Draws a frame.
    pub fn paint(&mut self, request: &PaintRequest<'_>) -> PaintFrame {
        let mut sheet = Sheet::default();
        match request.view {
            DrawnView::Client(..) => {}
            DrawnView::Program => {
                sheet.seen = MapSeen::Nothing;
                if map_scene(request.drawings).is_some() {
                    sheet.layer = Layer::Behind;
                }
            }
        }
        let flat = Flat {
            screen: request.screen,
            time: request.time,
        };
        let mut parts = request.parts.iter();
        for drawing in request.drawings {
            match drawing {
                Drawing::Polygons(polygons) => self.polygons(&mut sheet, polygons, flat),
                Drawing::Text(text) => self.text(&mut sheet, text, flat),
                Drawing::Clip(clip) => sheet.clip = clip.map(|rect| flat.share(rect)),
                Drawing::Image(..) | Drawing::Remap(..) => {
                    self.pass_over(core::slice::from_ref(drawing));
                }
                Drawing::Scene(scene) => {
                    let parts = parts.next();
                    self.scene(&mut sheet, (scene, parts), request);
                }
                Drawing::Texture(_) => {}
            }
        }
        let missing = self.images.missing();
        let mut finish = |draw: FrameDraw| {
            let image = match draw.look.image {
                FrameImage::Whole(image) => image,
                FrameImage::Page(number) => self
                    .fonts
                    .page(number)
                    .unwrap_or_else(|| Arc::clone(&missing)),
            };
            PaintDraw {
                vertices: draw.vertices,
                image,
                filter: draw.look.filter,
                wrap: draw.look.wrap,
                state: draw.state,
                clip: draw.clip,
                layer: draw.layer,
            }
        };
        let draws = sheet.draws.into_iter().map(&mut finish).collect();
        self.fonts.end_frame();
        PaintFrame {
            vertices: sheet.vertices,
            draws,
            seen: sheet.seen,
        }
    }

    /// Takes in what `drawings` say of the frames after them, and draws nothing.
    pub fn pass_over(&mut self, drawings: &[Drawing]) {
        for drawing in drawings {
            match drawing {
                Drawing::Image(name, image) => {
                    let name = String::from_utf8_lossy(name);
                    self.images.give(&name, Image::from(image));
                }
                Drawing::Remap(from, to, behind) => self.remap(from, to, *behind),
                Drawing::Scene(_)
                | Drawing::Polygons(_)
                | Drawing::Text(_)
                | Drawing::Clip(_)
                | Drawing::Texture(_) => {}
            }
        }
    }

    fn remap(&mut self, from: &[u8], to: &[u8], behind: f32) {
        let [from, to] = [from, to].map(|name| String::from_utf8_lossy(name).into_owned());
        self.remaps.retain(|remap| remap.from != from);
        if from != to {
            self.remaps.push(Remap { from, to, behind });
        }
    }

    /// The material `name` as it is asked for, before any remap.
    fn material(&mut self, name: &str, purpose: Purpose) -> Rc<Material> {
        let key = (name.to_owned(), purpose);
        if let Some(known) = self.known.get(&key) {
            return Rc::clone(known);
        }
        let files = self.images.files();
        let settings = &self.settings;
        let material = Rc::new(self.materials.material(
            name,
            purpose.usual(),
            (&|name| files.read(name), &|name| {
                settings.text(name).map(str::to_owned)
            }),
        ));
        self.known.insert(key, Rc::clone(&material));
        material
    }

    /// The material that `name` is drawn with, and how many seconds behind its time is.
    fn shown_material(&mut self, name: &str, purpose: Purpose) -> (Rc<Material>, f32) {
        let mut remaps = self.remaps.iter();
        let remap = remaps.find_map(|remap| Some((remap.renamed(name)?, remap.behind)));
        match remap {
            Some((other, behind)) => (self.material(&other, purpose), behind),
            None => (self.material(name, purpose), 0.0),
        }
    }

    /// `R_GetShaderSizes`: the size of the first image of `material`.
    fn size_of(&mut self, material: &Material, purpose: Purpose) -> Option<[i32; 2]> {
        /// The size of a material that has no image.
        const PLAIN: [i32; 2] = [64, 64];
        let levels = purpose.levels();
        let uses_own = |pass: &Pass| pass.source == Source::Diffuse;
        let image = if material.passes.iter().any(uses_own) {
            self.own_image(material, (levels, ""))?
        } else {
            let mut named = material
                .passes
                .iter()
                .filter_map(|pass| match &pass.source {
                    Source::Image(image) => Some(image),
                    _ => None,
                });
            match named.next() {
                Some(image) => self.images.image(image, "", levels)?,
                None => return Some(PLAIN),
            }
        };
        Some(image.size.map(|side| i32::try_from(side).unwrap_or(0)))
    }

    /// `R_BuildDefaultTexnums`: the image that `$diffuse` is in `material`.
    fn own_image(
        &mut self,
        material: &Material,
        (levels, folder): (Levels, &str),
    ) -> Option<Arc<PaintImage>> {
        let said = material.images.diffuse.as_ref();
        let found = said.and_then(|image| self.images.image(image, folder, levels));
        found.or_else(|| {
            let named = ImageUse {
                name: material.clean_name().to_owned(),
                ..said.cloned().unwrap_or_default()
            };
            self.images.image(&named, folder, levels)
        })
    }

    /// The image that a pass draws and how it is read, `None` for a pass that draws nothing.
    fn look_of(
        &mut self,
        pass: &Pass,
        material: &Material,
        (levels, folder): (Levels, &str),
        time: f32,
    ) -> Option<Look> {
        let own_reading = material.images.diffuse.as_ref();
        let read = |image: Arc<PaintImage>, asked: Option<&ImageUse>| Look {
            image: FrameImage::Whole(image),
            filter: asked.map_or(Filter::Usual, |asked| asked.filter),
            wrap: asked.map_or(Wrap::Repeat, |asked| asked.wrap),
        };
        let stem = without_extension(material.clean_name()).to_owned();
        let mut beside = |said: Option<&ImageUse>, names: String| {
            let asked = said.cloned().unwrap_or_else(|| ImageUse::new(&names));
            let image = self.images.image(&asked, folder, levels)?;
            Some(read(image, Some(&asked)))
        };
        match &pass.source {
            Source::Missing => None,
            Source::Image(asked) => {
                let image = self.images.image(asked, folder, levels);
                // Nothing is bound for an image that is not there, and that is black.
                let image = image.unwrap_or_else(|| self.images.black());
                Some(read(image, Some(asked)))
            }
            Source::Frames { rate, images } => {
                let count = i32::try_from(images.len()).ok()?;
                let frame = float_to_int(rate * time).checked_rem(count)?;
                let asked = images.get(usize::try_from(frame).unwrap_or(0))?;
                let image = self.images.image(asked, folder, levels);
                let image = image.unwrap_or_else(|| self.images.black());
                Some(read(image, Some(asked)))
            }
            Source::Diffuse => {
                let image = self.own_image(material, (levels, folder));
                let image = image.unwrap_or_else(|| self.images.missing());
                Some(read(image, own_reading))
            }
            Source::Fullbright => beside(
                material.images.fullbright.as_ref(),
                format!("{stem}_luma:{stem}_glow"),
            ),
            Source::Shirt => beside(material.images.shirt.as_ref(), format!("{stem}_shirt")),
            Source::Trousers => beside(material.images.trousers.as_ref(), format!("{stem}_pants")),
            Source::Lightmap => Some(read(self.images.white(), None)),
            Source::Screen | Source::ViewImage => None,
        }
    }

    /// Polygons on the screen, or a picture.
    fn polygons(&mut self, sheet: &mut Sheet, polygons: &Polygons, flat: Flat<'_>) {
        let style = &polygons.style;
        let name = String::from_utf8_lossy(&style.shader);
        let (name, purpose) = self.picture_named(&name);
        let (material, behind) = self.shown_material(&name, purpose);
        let mut batch = Batch::new(Surface::of_polygons(polygons), (material, behind));
        batch.levels = purpose.levels();
        batch.forced = Forced {
            mixing: style.mixing,
            sides: style.sides,
            walls: Walls::Hide,
        };
        let seen = Seen::Flat(flat.screen.size);
        self.draw_batch(sheet, batch, (seen, double_to_float(flat.time)));
    }

    /// The material that a program means by `name`: one of its name, or a picture of `gfx.wad`.
    fn picture_named(&mut self, name: &str) -> (String, Purpose) {
        const NONE: &str = "no_texture";
        if name.is_empty() {
            return ("fill_trans".to_owned(), Purpose::Plain);
        }
        let material = self.material(name, Purpose::Picture);
        let name = if self.size_of(&material, Purpose::Picture).is_some() {
            name.to_owned()
        } else if name.contains(':') {
            NONE.to_owned()
        } else {
            format!("gfx/{name}")
        };
        (name, Purpose::Picture)
    }

    /// `Font_DrawScaleChar`: each character of `text`, over what is behind it.
    fn text(&mut self, sheet: &mut Sheet, text: &Text, flat: Flat<'_>) {
        const BEHIND: f32 = 192.0 / 255.0;
        const HALF_SHOWN: f32 = 127.0 / 255.0;
        const BLINKS_A_SECOND: f64 = 3.0;
        let [wide, high] = text.scale;
        let [red, green, blue, alpha] = text.color;
        let own_size = flat.unit();
        let state = |mixing| {
            let pass = Pass {
                blend: Some(Blend::MULTIPLIED),
                ..Pass::default()
            };
            let forced = Forced {
                mixing,
                sides: Sides::Both,
                walls: Walls::Hide,
            };
            PaintState::of(&pass, &Material::default(), Shape::Triangles, forced).on_screen()
        };
        let is_dark = double_to_int(flat.time * BLINKS_A_SECOND) & 1 != 0
            && self
                .settings
                .value("cl_noblink")
                .is_none_or(|value| value == 0.0);
        let filter = self.fonts.filter();
        let white = Look::plain(self.images.white());
        let mut shown = Vec::new();
        for placed in &text.glyphs {
            let drawn = placed.glyph;
            let character = self.fonts.character(&mut self.images, &text.font, drawn);
            if is_dark && drawn.blinks() {
                continue;
            }
            if let Some([r, g, b]) = drawn.background() {
                let [across, down] = own_size;
                let size = [
                    int_to_float(character.glyph.advance) * across,
                    int_to_float(character.height) * down,
                ];
                let color = [r * BEHIND, g * BEHIND, b * BEHIND, BEHIND];
                let quad = flat.quad((placed.corner, size), [[0.0; 2], [1.0; 2]], color);
                sheet.add(quad, white.clone(), state(text.mixing));
            }
            shown.push((placed, character));
        }
        for (placed, character) in shown {
            let glyph = character.glyph;
            let size = match glyph.image {
                GlyphImage::Nothing => continue,
                GlyphImage::Page(_) => glyph.size,
                GlyphImage::Sheet(_) => [character.height; 2],
            };
            let look = Look {
                image: match glyph.image {
                    GlyphImage::Nothing => continue,
                    GlyphImage::Page(number) => FrameImage::Page(number),
                    GlyphImage::Sheet(sheet) => FrameImage::Whole(sheet),
                },
                filter,
                wrap: Wrap::Clamp,
            };
            let drawn = placed.glyph;
            let share = if drawn.is_half_alpha() {
                HALF_SHOWN
            } else {
                1.0
            };
            let ink = match glyph.colors {
                GlyphColors::Texts => drawn.colour(),
                GlyphColors::Own => [1.0; RGB],
            };
            let [r, g, b] = ink;
            let [tint_r, tint_g, tint_b] = character.tint;
            let color = [
                r * tint_r * red * alpha * share,
                g * tint_g * green * alpha * share,
                b * tint_b * blue * alpha * share,
                alpha * share,
            ]
            .map(|channel| channel.min(1.0));
            let [x, y] = placed.corner;
            let corner = [
                x + int_to_float(glyph.left) * wide,
                y + int_to_float(glyph.top) * high,
            ];
            let [width, height] = size.map(int_to_float);
            let quad = flat.quad(
                (corner, [width * wide, height * high]),
                glyph.texture,
                color,
            );
            sheet.add(quad, look, state(text.mixing));
        }
    }
}

/// The screen that a frame is drawn on, and when.
#[derive(Clone, Copy)]
struct Flat<'a> {
    screen: &'a Screen,
    time: f64,
}

impl Flat<'_> {
    /// How large a pixel is in the units that pictures are drawn in.
    fn unit(self) -> [f32; 2] {
        let ([width, height], [across, down]) = (self.screen.size, self.screen.pixels);
        [width / across, height / down]
    }

    /// `rect` as shares of the screen.
    fn share(self, rect: Rect) -> Rect {
        let [width, height] = self.screen.size;
        let of = |[across, down]: [f32; 2]| [across / width, down / height];
        Rect {
            corner: of(rect.corner),
            size: of(rect.size),
        }
    }

    /// The two triangles of a rectangle in one colour.
    fn quad(
        self,
        ([left, top], [wide, high]): ([f32; 2], [f32; 2]),
        [[s, t], [s_end, t_end]]: [[f32; 2]; 2],
        color: [f32; RGBA_BYTES],
    ) -> impl Iterator<Item = PaintVertex> {
        let (right, bottom) = (left + wide, top + high);
        let corner = |x, y, s, t| PaintVertex {
            clip: on_flat(self.screen.size, Vec3::new(x, y, 0.0)),
            texture: [s, t],
            color,
        };
        let first = corner(left, top, s, t);
        let last = corner(right, bottom, s_end, t_end);
        [
            first,
            corner(right, top, s_end, t),
            last,
            first,
            last,
            corner(left, bottom, s, t_end),
        ]
        .into_iter()
    }
}

/// Where `place` on a screen of `size` is in clip space.
fn on_flat([width, height]: [f32; 2], place: Vec3) -> [f32; 4] {
    [
        place.x() / width * 2.0 - 1.0,
        1.0 - place.y() / height * 2.0,
        0.0,
        1.0,
    ]
}

impl PaintState {
    /// `BE_SendPassBlendDepthMask`: how `pass` is drawn when `forced` changes what it says.
    fn of(pass: &Pass, material: &Material, shape: Shape, forced: Forced) -> Self {
        let mut state = Self {
            blend: pass.blend,
            test: pass.test,
            depth: pass.depth,
            write: pass.write,
            channels: pass.channels,
            hidden: match forced.sides {
                Sides::Front => material.hidden,
                Sides::Both => Hidden::Neither,
            },
            shape,
            nearer: Nearer::of(material.offset),
        };
        match forced.walls {
            Walls::Hide => {}
            Walls::Show => state.depth = DepthTest::Always,
        }
        match forced.mixing {
            Mixing::Shaders => {}
            Mixing::Added => {
                state.blend = Some(Blend::of(Factor::SourceAlpha, Factor::One));
                state.test = AlphaTest::All;
                state.write = DepthWrite::Leaves;
            }
            Mixing::Blended => {
                let replaces = matches!(state.blend, None | Some(Blend::OPAQUE));
                if replaces || state.test == AlphaTest::From128 {
                    state.blend = Some(Blend::ALPHA);
                    state.test = AlphaTest::Above0;
                }
            }
        }
        state
    }

    /// The same on the screen, where there is no depth.
    const fn on_screen(mut self) -> Self {
        self.depth = DepthTest::Always;
        self.write = DepthWrite::Leaves;
        self
    }
}

impl Wearer {
    /// How solid the entity is.
    const fn alpha(&self) -> f32 {
        let [_, _, _, alpha] = self.color;
        alpha
    }
}

#[cfg(test)]
mod tests;
