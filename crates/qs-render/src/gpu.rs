// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rsurf.c, R_DrawWaterSurfaces

//! A [`MapMesh`] on the GPU, drawn inside egui's render pass through a paint callback
//! (ADR-0003): the map view and the preview host share it. The frame is drawn in GLQuake's
//! order (`R_RenderView`): the world, the alias models and brush entities, the sprites, the
//! particles, the view model, the water, the view blend and the 2D layer.

use egui_wgpu::wgpu::util::{BufferInitDescriptor, DeviceExt, TextureDataOrder};
use egui_wgpu::wgpu::{
    self, BindGroup, BindGroupLayout, Buffer, Device, Queue, RenderPipeline, Sampler, TextureFormat,
};
use std::sync::Arc;

use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use qs_sim::client_program::Rect;
use qs_units::Vec3;

mod painted;

use painted::{Making, Painted};

use crate::alias::AliasVertex;
use crate::hexen2::{ClassKey, GlowVertex, SkinBlend};
use crate::look::Look;
use crate::mesh::{
    Animation, Batch, Image, LightmapPatch, Liquid, LitWater, MapMesh, ModelIndex, Surface,
    TextureIndex, frame, mip_levels,
};
use crate::painter::{Layer, MapSeen, PaintFrame};
use crate::particles::{ParticleFrame, ParticleVertex, particle_texture};
use crate::skybox::Skybox;
use crate::sprite::SpriteVertex;
use crate::surfaces::{Fullbrights, Surfaces};
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};
use qs_client::{ParticleTexture, TextureUpload};

/// The world bind group's skybox binding, the shader's `@binding(3)` (REND-8.2).
const SKYBOX_BINDING: u32 = 3;
/// The skybox's sampler, `@binding(4)`, filtered as the texture mode says (REND-13.18).
const SKYBOX_SAMPLER_BINDING: u32 = 4;
/// A sampler's most level of detail with no mip levels to take, the first alone.
const FIRST_LEVEL_ONLY: f32 = 0.0;
/// The sky uniform with no skybox: its flag, width and height 0, and its pad (REND-8.2).
const NO_SKYBOX: [f32; 4] = [0.0; 4];
/// The console's height over its width, 4:3, when no screen size is given.
const CONSOLE_ASPECT: f32 = 0.75;
/// The bytes of a [`crate::mesh::Vertex`] on the GPU: position, texture and light coordinates.
const VERTEX_BYTES: u64 = 7 * 4;
/// The bytes of an [`AliasVertex`] on the GPU: position, skin coordinates, shade and alpha.
const ALIAS_VERTEX_BYTES: u64 = 9 * 4;
/// The alpha pass's alias pipeline of each [`SkinBlend`].
struct AliasAlphaPipelines {
    entity: RenderPipeline,
    texture: RenderPipeline,
    inverted: RenderPipeline,
}

impl AliasAlphaPipelines {
    /// The pipeline `blend` draws with.
    const fn of(&self, blend: SkinBlend) -> &RenderPipeline {
        match blend {
            SkinBlend::Entity => &self.entity,
            SkinBlend::Texture => &self.texture,
            SkinBlend::Inverted => &self.inverted,
        }
    }
}

/// The pipeline of each [`SpritePass`].
struct SpritePipelines {
    opaque: RenderPipeline,
    decal: RenderPipeline,
    blended: RenderPipeline,
}

impl SpritePipelines {
    /// The pipeline `pass` draws with.
    const fn of(&self, pass: SpritePass) -> &RenderPipeline {
        match pass {
            SpritePass::Opaque => &self.opaque,
            SpritePass::Decal => &self.decal,
            SpritePass::Blended => &self.blended,
        }
    }
}

/// The bytes of a [`SpriteVertex`]: position, texture coordinates and alpha.
const SPRITE_VERTEX_BYTES: u64 = 6 * 4;
/// The bytes of a [`ParticleVertex`]: position, texture coordinates and colour.
const PARTICLE_VERTEX_BYTES: u64 = 9 * 4;
/// The bytes of a [`GlowVertex`]: position and colour.
const GLOW_VERTEX_BYTES: u64 = 6 * 4;
/// The bytes of a [`FlatVertex`]: position, texture coordinates and colour.
const FLAT_VERTEX_BYTES: u64 = 8 * 4;
/// The bytes of the view's uniform: a 4 by 4 matrix, the eye's position and the time, the
/// fog, the parameters and the skybox's.
const VIEW_BYTES: u64 = 40 * 4;
/// A skybox's faces, one texture layer each (REND-8.2).
const SKY_FACES: u32 = 6;
/// `glDepthRange (gldepthmin, gldepthmin + 0.3*(gldepthmax-gldepthmin))`: the view model is
/// drawn in the nearest 0.3 of the depth range, so it never pokes into walls (REND-4.11).
const VIEW_MODEL_DEPTH: f32 = 0.3;
/// The whole depth range.
const FULL_DEPTH: (f32, f32) = (0.0, 1.0);
/// `GL_PolygonOffset (OFFSET_DECAL)`, `glPolygonOffset (-1, -1)`: an oriented sprite is
/// pulled toward the eye so it sits on the wall it is placed on (REND-11.2).
const DECAL_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: -1,
    slope_scale: -1.0,
    clamp: 0.0,
};

/// A map's buffers, textures and pipeline, kept in egui's callback resources.
pub struct MapRenderer {
    /// The pipelines of lit, turbulent and sky surfaces.
    pipelines: [RenderPipeline; 4],
    /// The lit surfaces of a brush entity with an alpha below 1 (REND-14.2).
    lit_alpha_pipeline: RenderPipeline,
    vertices: Buffer,
    indices: Buffer,
    /// The view drawn on every row, or on the even rows of two (VIEW-6.9).
    first: EyeBuffers,
    /// The second of two views, on the odd rows (VIEW-6.9).
    second: EyeBuffers,
    /// Whether this frame draws one view or two.
    views: Views,
    textures: Vec<BindGroup>,
    batches: Vec<Batch>,
    animations: Vec<Option<Animation>>,
    /// The pipelines of alias models (REND-4), opaque and in the alpha pass (REND-14.2).
    alias_pipeline: RenderPipeline,
    /// The alpha pass's alias pipelines, one for each [`SkinBlend`] (REND-14.2, H2-22.7).
    alias_alpha_pipelines: AliasAlphaPipelines,
    /// Each alias skin image, bound as a surface texture, then [`PLAYER_SKINS`] player skins,
    /// each a client slot's skin in its colours (REND-4.13).
    skins: Vec<BindGroup>,
    /// What the world's shader multiplies a lightmap texel by (REND-13.19).
    light_scale: f32,
    /// The skins' layout and sampler, as the look filters a skin (REND-13.18), and the glow of
    /// a skin with none (REND-13.24).
    skin_binding: (BindGroupLayout, Sampler, wgpu::TextureView),
    /// Each model skin's glow, black for one with none or when fullbrights are lit
    /// (REND-13.24), which a player's translated skin adds (REND-13.23).
    skin_glows: Vec<wgpu::TextureView>,
    /// What each player skin slot holds, `None` while it is the white placeholder.
    player_keys: [Option<SkinKey>; PLAYER_SKINS],
    /// This frame's alias triangles, and the view model's.
    alias: Grown,
    alias_draws: Vec<AliasDraw>,
    weapon: Grown,
    weapon_draws: Vec<AliasDraw>,
    /// The pipelines of sprites, one for each [`SpritePass`] (REND-11.2, H2-22.4).
    sprite_pipelines: SpritePipelines,
    /// Each sprite frame image.
    frames: Vec<BindGroup>,
    /// The pipeline of particles, Quake's particle texture and Hexen II's (PART-3.2, H2-19.13).
    particle_pipeline: RenderPipeline,
    quake_particles: BindGroup,
    hexen2_particles: BindGroup,
    /// Which of the two this frame's particles are drawn with.
    particle_texture: ParticleTexture,
    /// The pipeline of Hexen II's glows (H2-22.11).
    glow_pipeline: RenderPipeline,
    /// The 2D layer's pipelines: pictures with the alpha test, and blends (HUD-1, VIEW-4.6).
    flat_pipelines: [RenderPipeline; 2],
    /// Each picture, and the white texel for fills and blends.
    pics: Vec<BindGroup>,
    white: BindGroup,
    /// The net graph's texture among `pics`, which each frame drawing it writes (QW-17.2).
    net_graph: Option<wgpu::Texture>,
    flat: Grown,
    flat_draws: Vec<FlatDraw>,
    /// How many of them are on the view, under what the game's programs draw.
    flat_on_view: usize,
    painted: Painted,
    /// Each model's matrix, one every [`MODEL_STRIDE`] bytes, the world's first (REND-1.9).
    models: Buffer,
    model_group: BindGroup,
    model_count: usize,
    /// Whether each model is drawn this frame: a brush entity not in the visible list is not.
    shown: Vec<bool>,
    /// Which pass draws each model's lit faces this frame (REND-14.1).
    passes: Vec<EntityPass>,
    /// The lightmap atlas, written again as the light styles change (REND-5.5).
    lightmap: wgpu::Texture,
    /// The skybox's face size, `None` for the scrolling layers (REND-8.2).
    skybox: Option<[u32; 2]>,
}

/// What one view's 3D part is drawn with (VIEW-6.9): its uniform and the bind group holding
/// it, and the sprites (REND-11) and particles (PART-3.2), which face its eye.
struct EyeBuffers {
    view: Buffer,
    shared: BindGroup,
    sprites: Grown,
    sprite_draws: Vec<SpriteDraw>,
    particles: Grown,
    particle_count: u32,
    glows: Grown,
    glow_count: u32,
}

impl EyeBuffers {
    /// Sets the sprites drawn next (REND-11).
    fn set_sprites(&mut self, device: &Device, queue: &Queue, sprites: &SpriteFrame) {
        let bytes: Vec<u8> = sprites
            .vertices
            .iter()
            .flat_map(|v| {
                let [x, y, z] = v.position;
                let [s, t] = v.texture;
                [x, y, z, s, t, v.alpha]
            })
            .flat_map(f32::to_ne_bytes)
            .collect();
        self.sprites.write(device, queue, &bytes);
        self.sprite_draws.clone_from(&sprites.draws);
        let bytes: Vec<u8> = sprites
            .glows
            .iter()
            .flat_map(|v| {
                let [x, y, z] = v.position;
                let [r, g, b] = v.color;
                [x, y, z, r, g, b]
            })
            .flat_map(f32::to_ne_bytes)
            .collect();
        self.glows.write(device, queue, &bytes);
        self.glow_count = u32::try_from(sprites.glows.len()).unwrap_or(u32::MAX);
    }

    /// Sets the particles drawn next (PART-3.2).
    fn set_particles(&mut self, device: &Device, queue: &Queue, particles: &[ParticleVertex]) {
        let bytes: Vec<u8> = particles
            .iter()
            .flat_map(|v| {
                let [x, y, z] = v.position;
                let [s, t] = v.texture;
                let [r, g, b, a] = v.color;
                [x, y, z, s, t, r, g, b, a]
            })
            .flat_map(f32::to_ne_bytes)
            .collect();
        self.particles.write(device, queue, &bytes);
        self.particle_count = u32::try_from(particles.len()).unwrap_or(u32::MAX);
    }
}

/// How many views a frame draws (VIEW-6.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Views {
    /// One, on every row.
    One,
    /// Two, on the even and the odd rows.
    Two,
}

/// The rows of the window a view is drawn on (VIEW-6.9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rows {
    /// Every row: one view.
    #[default]
    All,
    /// The even rows, counted from the top: the first of `lcd_x`'s two views.
    Even,
    /// The odd rows: the second.
    Odd,
}

impl Rows {
    /// Its code in the shader's `view.look.w`: `ALL_ROWS` 0, then 1 and `ODD_ROWS` 2.
    const fn code(self) -> f32 {
        match self {
            Self::All => 0.0,
            Self::Even => 1.0,
            Self::Odd => 2.0,
        }
    }
}

/// A vertex buffer that grows to what a frame needs.
struct Grown {
    label: &'static str,
    buffer: Option<(Buffer, u64)>,
    /// The bytes of one vertex, the least a buffer holds.
    vertex: u64,
}

impl Grown {
    const fn new(label: &'static str, vertex: u64) -> Self {
        Self {
            label,
            buffer: None,
            vertex,
        }
    }

    /// Writes `bytes`, making a larger buffer first when the one there is too small.
    fn write(&mut self, device: &Device, queue: &Queue, bytes: &[u8]) {
        let needed = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if let Some(size) = grown(
            self.buffer.as_ref().map(|(_, size)| *size),
            needed,
            self.vertex,
        ) {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.buffer = Some((buffer, size));
        }
        if let Some((buffer, _)) = &self.buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    fn slice(&self) -> Option<wgpu::BufferSlice<'_>> {
        self.buffer.as_ref().map(|(buffer, _)| buffer.slice(..))
    }
}

/// The bytes between two models' matrices: the dynamic offset alignment every device allows.
const MODEL_STRIDE: u64 = 256;
/// The bytes of one model's uniform: its matrix, then its depth bias in a `vec4`.
const MODEL_BYTES: u64 = 20 * 4;
/// Ironwail's `ZBIAS`, "`1./1024`", added to a brush entity's clip depth (REND-1.16).
const ZFIX_BIAS: f32 = 1.0 / 1024.0;

/// Where one of the mesh's models is drawn this frame: its matrix and its depth (REND-1.9,
/// REND-1.16).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelPlacement {
    /// The column-major matrix that moves its vertices (REND-1.9).
    pub matrix: [[f32; 4]; 4],
    /// Whether its depth is pushed back behind faces it is flush with (REND-1.16).
    pub depth: ModelDepth,
    /// Its entity's alpha, `None` for `ENTALPHA_DEFAULT` (REND-14.2).
    pub alpha: Option<f32>,
    /// Hexen II's light given its faces in place of their lightmaps, `None` for the
    /// lightmaps (H2-22.14).
    pub light: Option<f32>,
}

impl ModelPlacement {
    /// The world's: unmoved, its depth as drawn.
    pub const WORLD: Self = Self {
        matrix: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        depth: ModelDepth::AsDrawn,
        alpha: None,
        light: None,
    };

    /// Which pass draws its lit faces (REND-14.1).
    #[must_use]
    pub fn pass(&self) -> EntityPass {
        EntityPass::of(self.alpha.unwrap_or(1.0))
    }
}

/// A model's depth (REND-1.16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelDepth {
    /// As GLQuake rasterizes it, and the world always.
    #[default]
    AsDrawn,
    /// Ironwail's z-fighting work-around, `CF_USE_POLYGON_OFFSET`: the clip depth moved back
    /// by `ZFIX_BIAS`, so of a brush entity's face and a world face at one depth the world's
    /// is seen.
    Behind,
}

impl ModelDepth {
    /// What is added to the clip space depth of every vertex.
    const fn bias(self) -> f32 {
        match self {
            Self::AsDrawn => 0.0,
            Self::Behind => ZFIX_BIAS,
        }
    }
}

/// The player skins the renderer keeps after the models' skins, one per client slot,
/// `playertextures`: GLQuakeWorld's for its `MAX_CLIENTS` 32 (QW-25.7), of which Quake's
/// `MAX_SCOREBOARD` 16 use the first (REND-4.13).
pub(crate) const PLAYER_SKINS: usize = 32;

/// One run of a frame's alias vertices, drawn with one skin image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AliasDraw {
    /// The index of its image among the skins the renderer was made with.
    pub skin: usize,
    /// Its first vertex.
    pub first: u32,
    /// Its vertices, three a triangle.
    pub count: u32,
    /// Which pass draws it (REND-14.1).
    pub pass: EntityPass,
    /// How the alpha pass blends it (H2-22.7).
    pub blend: SkinBlend,
}

/// QuakeSpasm's two passes of `R_DrawEntitiesOnList` (REND-14.1): the opaque entities after
/// the world, those with an alpha below 1 after its water.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntityPass {
    /// `alphapass` false: drawn opaque, writing depth.
    #[default]
    Opaque,
    /// `alphapass` true: blended by its alpha, `glDepthMask(GL_FALSE)`.
    Alpha,
}

impl EntityPass {
    /// The pass of an entity of alpha `alpha`: "`ENTALPHA_DECODE(currententity->alpha) < 1`"
    /// is the alpha pass's.
    #[must_use]
    pub fn of(alpha: f32) -> Self {
        if alpha < 1.0 {
            Self::Alpha
        } else {
            Self::Opaque
        }
    }
}

/// What a player slot's translated skin was made from (REND-4.13).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkinKey {
    /// The model's precache index.
    pub model: usize,
    /// The skin.
    pub skin: usize,
    /// The slot's colours, shirt high and trousers low.
    pub colors: i32,
    /// For a QuakeWorld player's texture, which of `R_TranslatePlayerSkin`'s uploads it is
    /// (QW-25.6); `None` for Quake's skin in its slot's colours.
    pub upload: Option<TextureUpload>,
    /// The model skin image drawn this frame whose fullbright glow is added over the
    /// translated skin, by its index among the renderer's skins (REND-13.23); `None` for none.
    pub glow: Option<usize>,
    /// For a Hexen II player's skin, its class and `gl_playermip` (H2-22.9); `None` for the
    /// other games'.
    pub class: Option<ClassKey>,
}

/// A client's slot among the player skins, 0 to 15, a player entity's number less 1
/// (REND-4.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSlot(usize);

impl PlayerSlot {
    /// Slot `slot`.
    #[must_use]
    pub const fn new(slot: usize) -> Self {
        Self(slot)
    }

    /// The slot.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// A player slot's translated skin, sent with every frame that draws the player; the
/// renderer uploads it when its key is not the one the slot holds (REND-4.13).
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSkin {
    /// The client slot.
    pub slot: PlayerSlot,
    /// What the image was made from.
    pub key: SkinKey,
    /// The skin in the slot's colours.
    pub image: Arc<Image>,
    /// Whether it is mipmapped as any skin is (REND-4.3), or drawn from its one level as
    /// GLQuakeWorld's player textures are, `GL_LINEAR` (QW-25.6).
    pub levels: SkinLevels,
}

/// How a player skin's texture is filtered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinLevels {
    /// Mipmapped, as any skin (REND-4.3).
    Mipmapped,
    /// Its one level.
    Single,
}

/// The alias models of one frame: their vertices and the runs drawn with each skin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelFrame {
    /// Every model's vertices, three a triangle.
    pub vertices: Vec<AliasVertex>,
    /// The runs of `vertices`.
    pub draws: Vec<AliasDraw>,
}

/// One sprite's quad, drawn with one frame image (REND-11.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteDraw {
    /// The index of its image among the sprite frames the renderer was made with.
    pub image: usize,
    /// Its first vertex.
    pub first: u32,
    /// Its vertices, six.
    pub count: u32,
    /// How it is drawn.
    pub pass: SpritePass,
}

/// How a sprite is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpritePass {
    /// With the opaque entities, its transparent texels cut (REND-11.2).
    #[default]
    Opaque,
    /// A decal on a wall, pulled toward the eye (REND-11.2).
    Decal,
    /// Hexen II's: after the water, far to near, writing no depth, blended by its texels'
    /// alpha times its vertices' (H2-22.4).
    Blended,
}

impl SpritePass {
    /// The entity pass it is drawn in.
    const fn entity_pass(self) -> EntityPass {
        match self {
            Self::Opaque | Self::Decal => EntityPass::Opaque,
            Self::Blended => EntityPass::Alpha,
        }
    }
}

/// The sprites of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpriteFrame {
    /// Every sprite's vertices, three a triangle.
    pub vertices: Vec<SpriteVertex>,
    /// The runs of `vertices`.
    pub draws: Vec<SpriteDraw>,
    /// Hexen II's glows, three corners a triangle, added over the frame (H2-22.11).
    pub glows: Vec<GlowVertex>,
}

/// One corner of the 2D layer's quads: a picture, a character, a fill or a blend (HUD-1 to
/// HUD-3, VIEW-4.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatVertex {
    /// Its position in the layer's units, from the top left (`glOrtho`).
    pub position: [f32; 2],
    /// Its texture coordinates.
    pub texture: [f32; 2],
    /// Its colour, which the texel is multiplied by.
    pub color: [f32; 4],
}

/// How a 2D draw meets the screen: alpha tested, or blended with no alpha test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatBlend {
    /// A picture, a character or a fill: its transparent texels cut.
    AlphaTest,
    /// The view blend or `Draw_FadeScreen`: blended over the screen.
    Blended,
}

impl FlatBlend {
    /// The 2D pipeline it is drawn with, the alpha-tested one first.
    const fn pipeline(self) -> usize {
        match self {
            Self::AlphaTest => 0,
            Self::Blended => 1,
        }
    }
}

/// One run of the 2D layer's vertices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlatDraw {
    /// The picture it is drawn with, an index among the pictures the renderer was made with;
    /// `None` for the white texel, a fill or a blend.
    pub pic: Option<usize>,
    /// Whether it is blended over the screen with no alpha test (the view blend,
    /// `Draw_FadeScreen`) or alpha tested (a picture, a character, a fill).
    pub blend: FlatBlend,
    /// Its first vertex.
    pub first: u32,
    /// Its vertices, six a quad.
    pub count: u32,
}

/// The 2D layer of one frame, in drawing order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlatFrame {
    /// Every quad's vertices, three a triangle.
    pub vertices: Vec<FlatVertex>,
    /// The runs of `vertices`.
    pub draws: Vec<FlatDraw>,
    /// How many of them, from the first, are on the view and under what the game's programs draw.
    pub on_view: usize,
    /// The net graph's texels this frame, `glTexImage2D` of `ngraph_pixels` (QW-17.2), when
    /// it is drawn.
    pub net_graph: Option<Image>,
}

/// The images the renderer is made with besides the mesh's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assets<'a> {
    /// Every alias model's skin images (REND-4.3).
    pub skins: &'a [Image],
    /// Each skin with fullbright texels split in two, its texels with them black and its glow
    /// of them alone, in the order of [`Assets::skins`], drawn when they glow; a skin past its
    /// end or with `None` has none (REND-13.24, REND-13.15).
    pub skin_splits: &'a [Option<[Image; 2]>],
    /// Every sprite's frame images (REND-11.2).
    pub frames: &'a [Image],
    /// The 2D pictures: `gfx.wad`'s, the `gfx/*.lmp` files and the console characters
    /// (HUD-1 to HUD-3).
    pub pics: &'a [Image],
    /// Which of [`Assets::pics`] is `conchars`, filtered as the look filters it (REND-13.18).
    pub conchars: Option<usize>,
    /// Which of [`Assets::pics`] is the net graph's texture, linearly filtered and written
    /// again each frame that draws it (QW-17.2).
    pub net_graph: Option<usize>,
    /// The map's skybox, drawn where the sky faces are; `None` for the scrolling layers
    /// (REND-8.2).
    pub skybox: Option<&'a Skybox>,
}

/// The lit surfaces' pipeline, an index into [`MapRenderer`]'s pipelines.
const LIT_PIPELINE: usize = 0;
/// The blended liquids' pipeline, at the water's alpha (REND-9.1).
const BLENDED_LIQUID_PIPELINE: usize = 1;
/// The sky's pipeline.
const SKY_PIPELINE: usize = 2;
/// The opaque liquids' pipeline, Hexen II's liquids but two (H2-22.14).
const OPAQUE_LIQUID_PIPELINE: usize = 3;

/// The pipeline of each kind of surface, an index into [`MapRenderer`]'s pipelines.
const fn pipeline_of(surface: Surface) -> usize {
    match surface {
        Surface::Lit => LIT_PIPELINE,
        Surface::Turbulent(Liquid::Blended) => BLENDED_LIQUID_PIPELINE,
        Surface::Sky => SKY_PIPELINE,
        Surface::Turbulent(Liquid::Opaque) => OPAQUE_LIQUID_PIPELINE,
    }
}

/// How a pipeline writes its fragments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    /// Opaque, writing depth.
    Opaque,
    /// `glBlendFunc (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)`, writing depth: the water.
    Blended,
    /// Blended, with `glDepthMask (GL_FALSE)`: the particles.
    BlendedNoDepthWrite,
    /// Blended, with `glDepthMask (GL_FALSE)` and the faces culled as an opaque model's: an
    /// entity in the alpha pass (REND-14.2).
    Translucent,
    /// Blended, with no depth test: the 2D layer.
    Flat,
    /// Opaque, pulled toward the eye: a decal.
    Decal,
    /// Hexen II's `EF_SPECIAL_TRANS`: "`glBlendFunc_fp (GL_ONE_MINUS_SRC_ALPHA,
    /// GL_SRC_ALPHA)`", writing depth, "`glDisable_fp (GL_CULL_FACE)`" (H2-22.7).
    Inverted,
    /// Hexen II's glows: "`glBlendFunc_fp (GL_ONE, GL_ONE)`" with "`glDepthMask_fp (0)`"
    /// (H2-22.11), the fan facing the eye either way.
    Added,
}

impl MapRenderer {
    /// Uploads `mesh` and `assets`, and builds the pipelines for a target of `format` with a
    /// depth buffer of `depth` (the format egui's render pass was made with).
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "one pipeline's layouts, buffers and bind groups read best in the order wgpu needs them"
    )]
    pub fn new(
        device: &Device,
        queue: &Queue,
        (format, depth): (TextureFormat, TextureFormat),
        mesh: &MapMesh,
        assets: &Assets<'_>,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qs-render world"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let shared_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qs-render view and lightmap"),
            entries: &[
                // The matrix is read by the vertex stage, the eye and the time by the water's and
                // the sky's fragments (REND-2.2, REND-2.3).
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                sampler_entry(2),
                // The skybox's six faces (REND-8.2).
                wgpu::BindGroupLayoutEntry {
                    binding: SKYBOX_BINDING,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                sampler_entry(SKYBOX_SAMPLER_BINDING),
            ],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qs-render surface texture"),
            // A surface's texture and its sampler; for the sky, its solid layer, and its alpha
            // layer at 2 (REND-2.3).
            entries: &[texture_entry(0), sampler_entry(1), texture_entry(2)],
        });
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qs-render model"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(MODEL_BYTES),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qs-render world"),
            bind_group_layouts: &[
                Some(&shared_layout),
                Some(&texture_layout),
                Some(&model_layout),
            ],
            immediate_size: 0,
        });
        let model_count = mesh.models.len().max(1);
        let models = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qs-render models"),
            size: MODEL_STRIDE.saturating_mul(u64::try_from(model_count).unwrap_or(1)),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let model_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qs-render model"),
            layout: &model_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &models,
                    offset: 0,
                    size: wgpu::BufferSize::new(MODEL_BYTES),
                }),
            }],
        });
        let placed: Vec<ModelPlacement> = mesh
            .models
            .iter()
            .map(|p| ModelPlacement {
                matrix: p.matrix(),
                ..ModelPlacement::WORLD
            })
            .collect();
        queue.write_buffer(&models, 0, &model_bytes(&placed));
        let world_vertex = wgpu::VertexBufferLayout {
            array_stride: VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2],
        };
        let alias_vertex = wgpu::VertexBufferLayout {
            array_stride: ALIAS_VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x2,
                2 => Float32x3,
                3 => Float32
            ],
        };
        let sprite_vertex = wgpu::VertexBufferLayout {
            array_stride: SPRITE_VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32],
        };
        let particle_vertex = wgpu::VertexBufferLayout {
            array_stride: PARTICLE_VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4],
        };
        let glow_vertex = wgpu::VertexBufferLayout {
            array_stride: GLOW_VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let flat_vertex = wgpu::VertexBufferLayout {
            array_stride: FLAT_VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
        };
        let pipeline = |(vertex, layout_of): (&str, &wgpu::VertexBufferLayout<'_>),
                        entry: &str,
                        pass: Pass| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("qs-render world"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(layout_of.clone())],
                },
                primitive: pass.primitive(),
                depth_stencil: Some(depth_stencil(depth, pass)),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: pass.blend(),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let world = ("vertex", &world_vertex);
        let pipelines = [
            pipeline(("lit_vertex", &world_vertex), "fragment", Pass::Opaque),
            pipeline(world, "turbulent", Pass::Blended),
            pipeline(world, "sky", Pass::Opaque),
            pipeline(world, "liquid", Pass::Blended),
        ];
        let alias_pipeline = pipeline(
            ("alias_vertex", &alias_vertex),
            "alias_fragment",
            Pass::Opaque,
        );
        let alias = ("alias_vertex", &alias_vertex);
        let alias_alpha_pipelines = AliasAlphaPipelines {
            entity: pipeline(alias, "alias_fragment", Pass::Translucent),
            texture: pipeline(alias, "alias_texture_fragment", Pass::Blended),
            inverted: pipeline(alias, "alias_inverted_fragment", Pass::Inverted),
        };
        let lit_alpha_pipeline =
            pipeline(("lit_vertex", &world_vertex), "fragment", Pass::Translucent);
        let sprite = ("sprite_vertex", &sprite_vertex);
        let sprite_pipelines = SpritePipelines {
            opaque: pipeline(sprite, "sprite_fragment", Pass::Opaque),
            decal: pipeline(sprite, "sprite_fragment", Pass::Decal),
            blended: pipeline(sprite, "sprite_blended_fragment", Pass::BlendedNoDepthWrite),
        };
        let particle_pipeline = pipeline(
            ("particle_vertex", &particle_vertex),
            "particle_fragment",
            Pass::BlendedNoDepthWrite,
        );
        let glow_pipeline = pipeline(("glow_vertex", &glow_vertex), "glow_fragment", Pass::Added);
        let flat = ("flat_vertex", &flat_vertex);
        let flat_pipelines = [
            pipeline(flat, "flat_fragment", Pass::Flat),
            pipeline(flat, "blend_fragment", Pass::Flat),
        ];
        let vertex_bytes: Vec<u8> = mesh
            .vertices
            .iter()
            .flat_map(|v| {
                [
                    v.position[0],
                    v.position[1],
                    v.position[2],
                    v.texture[0],
                    v.texture[1],
                    v.light[0],
                    v.light[1],
                ]
            })
            .flat_map(f32::to_ne_bytes)
            .collect();
        let index_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
        let vertices = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("qs-render vertices"),
            contents: &vertex_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("qs-render indices"),
            contents: &index_bytes,
            usage: wgpu::BufferUsages::INDEX,
        });
        // REND-13.18: each kind of texture filtered as the look's texture manager filters it,
        // in the texture mode; the lightmap is smoothed, as both draw it.
        let (look, surfaces) = (mesh.look, mesh.surfaces);
        let filtered = |kind: Filtered, address: wgpu::AddressMode| {
            device.create_sampler(&surfaces.sampler(look, kind, address))
        };
        let mipmapped = filtered(Filtered::Mipmapped, wgpu::AddressMode::Repeat);
        let skin_sampler = filtered(Filtered::skin(look), wgpu::AddressMode::Repeat);
        let sky_sampler = filtered(Filtered::Sky, wgpu::AddressMode::Repeat);
        let plain_sampler = filtered(Filtered::Plain, wgpu::AddressMode::ClampToEdge);
        let characters = filtered(Filtered::Characters, wgpu::AddressMode::ClampToEdge);
        let linear = sampler(
            device,
            wgpu::FilterMode::Linear,
            wgpu::AddressMode::ClampToEdge,
        );
        let lightmap_texture = upload_texture(
            device,
            queue,
            core::slice::from_ref(&mesh.lightmap),
            // COPY_DST to write it again as the styles change; COPY_SRC so it can be read
            // back, as the tests do.
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
        );
        let lightmap = lightmap_texture.create_view(&wgpu::TextureViewDescriptor::default());
        // REND-8.2: a box whose faces the device cannot hold keeps the scrolling layers.
        let limit = device.limits().max_texture_dimension_2d;
        let fitting = assets
            .skybox
            .filter(|skybox| skybox.size().iter().all(|&side| side <= limit));
        let skybox = upload_skybox(device, queue, fitting);
        let eye = || {
            let view = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("qs-render view"),
                size: VIEW_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let shared = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("qs-render view and lightmap"),
                layout: &shared_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: view.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&lightmap),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&linear),
                    },
                    wgpu::BindGroupEntry {
                        binding: SKYBOX_BINDING,
                        resource: wgpu::BindingResource::TextureView(&skybox),
                    },
                    wgpu::BindGroupEntry {
                        binding: SKYBOX_SAMPLER_BINDING,
                        resource: wgpu::BindingResource::Sampler(&plain_sampler),
                    },
                ],
            });
            EyeBuffers {
                view,
                shared,
                sprites: Grown::new("qs-render sprite vertices", SPRITE_VERTEX_BYTES),
                sprite_draws: Vec::new(),
                particles: Grown::new("qs-render particle vertices", PARTICLE_VERTEX_BYTES),
                particle_count: 0,
                glows: Grown::new("qs-render glow vertices", GLOW_VERTEX_BYTES),
                glow_count: 0,
            }
        };
        let first = eye();
        let second = eye();
        let bind =
            |texture: &wgpu::TextureView, filter: &wgpu::Sampler, second: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("qs-render surface texture"),
                    layout: &texture_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(texture),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(filter),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(second),
                        },
                    ],
                })
            };
        // The glow of a texture with no fullbright texels (REND-13.24).
        let black = (Image {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        })
        .upload(device, queue);
        // REND-4.3: a skin is mipmapped, and filtered as the look filters one (REND-13.18);
        // REND-13.24: its split drawn when its fullbrights glow.
        let mut skin_glows = Vec::with_capacity(assets.skins.len());
        let mut skins: Vec<BindGroup> = assets
            .skins
            .iter()
            .enumerate()
            .map(|(n, image)| {
                let split = match surfaces.fullbrights {
                    Fullbrights::Glow => assets.skin_splits.get(n).and_then(Option::as_ref),
                    Fullbrights::Lit => None,
                };
                let (image, glow) = match split {
                    Some([lit, glow]) => (lit, Some(glow)),
                    None => (image, None),
                };
                let texture = upload_levels(device, queue, &mip_levels(image));
                let glow = glow.map_or_else(
                    || black.clone(),
                    |glow| upload_levels(device, queue, &mip_levels(glow)),
                );
                let group = bind(&texture, &skin_sampler, &glow);
                skin_glows.push(glow);
                group
            })
            .collect();
        // REND-4.13: each player skin starts white, until its slot's colours set it.
        let blank = Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        for _ in 0..PLAYER_SKINS {
            let texture = upload_levels(device, queue, &mip_levels(&blank));
            skins.push(bind(&texture, &skin_sampler, &black));
        }
        // A sprite frame and a picture keep their transparent texels: no mipmaps, filtered as
        // the texture mode magnifies (REND-13.18); `conchars` as the look filters it.
        let unmipped = |image: &Image, filter: &wgpu::Sampler| {
            let texture = image.upload(device, queue);
            bind(&texture, filter, &texture)
        };
        let plain = |image: &Image| unmipped(image, &plain_sampler);
        let frames = assets.frames.iter().map(plain).collect();
        // QW-17.2: the net graph's texture "`GL_LINEAR`" both ways, written each frame.
        let mut net_graph = None;
        let pics = assets
            .pics
            .iter()
            .enumerate()
            .map(|(index, image)| {
                if assets.net_graph == Some(index) {
                    let texture = upload_texture(
                        device,
                        queue,
                        core::slice::from_ref(image),
                        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    );
                    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                    net_graph = Some(texture);
                    return bind(&view, &linear, &view);
                }
                let filter = if assets.conchars == Some(index) {
                    &characters
                } else {
                    &plain_sampler
                };
                unmipped(image, filter)
            })
            .collect();
        // The particles' texture is `TEXPREF_LINEAR` in QuakeSpasm, linear in GLQuake.
        let quake_particles = unmipped(&particle_texture(ParticleTexture::Quake), &linear);
        let hexen2_particles = unmipped(&particle_texture(ParticleTexture::Hexen2), &linear);
        let white = plain(&Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        });
        let textures = mesh
            .textures
            .iter()
            .enumerate()
            .map(|(slot, image)| {
                let sky = mesh.skies.get(slot).and_then(Option::as_ref);
                // A sky's two layers, each repeating on its own, filtered as the look filters
                // them (REND-13.18); any other texture is its own second binding.
                let (texture, second, filter) = match (sky, mesh.texture(TextureIndex::new(slot))) {
                    (Some([solid, alpha]), _) => (
                        solid.upload(device, queue),
                        alpha.upload(device, queue),
                        &sky_sampler,
                    ),
                    // REND-13.24: a texture's glow is its second binding, black when it has
                    // none, filtered and mipmapped as the texture is.
                    (None, drawn) => {
                        let (image, glow) = drawn.unwrap_or((image, None));
                        let texture = upload_levels(device, queue, &mip_levels(image));
                        let glow = glow.map_or_else(
                            || black.clone(),
                            |glow| upload_levels(device, queue, &mip_levels(glow)),
                        );
                        (texture, glow, &mipmapped)
                    }
                };
                bind(&texture, filter, &second)
            })
            .collect();
        Self {
            pipelines,
            vertices,
            indices,
            first,
            second,
            views: Views::One,
            textures,
            batches: mesh.batches.clone(),
            animations: mesh.animations.clone(),
            alias_pipeline,
            alias_alpha_pipelines,
            lit_alpha_pipeline,
            skins,
            light_scale: surfaces.overbright.light_scale(),
            skin_binding: (texture_layout.clone(), skin_sampler, black),
            skin_glows,
            player_keys: [None; PLAYER_SKINS],
            alias: Grown::new("qs-render alias vertices", ALIAS_VERTEX_BYTES),
            alias_draws: Vec::new(),
            weapon: Grown::new("qs-render view model vertices", ALIAS_VERTEX_BYTES),
            weapon_draws: Vec::new(),
            sprite_pipelines,
            frames,
            particle_pipeline,
            quake_particles,
            hexen2_particles,
            particle_texture: ParticleTexture::Quake,
            glow_pipeline,
            flat_pipelines,
            pics,
            white,
            net_graph,
            flat: Grown::new("qs-render 2D vertices", FLAT_VERTEX_BYTES),
            flat_draws: Vec::new(),
            flat_on_view: 0,
            painted: Painted::new(Making {
                shader,
                layout,
                textures: texture_layout,
                format,
                depth,
            }),
            models,
            model_group,
            model_count,
            shown: vec![true; model_count],
            passes: vec![EntityPass::Opaque; model_count],
            lightmap: lightmap_texture,
            skybox: fitting.map(Skybox::size),
        }
    }

    /// Moves the models to `placements`, the world's first, as the entities stand now
    /// (REND-1.9), each at its depth (REND-1.16); a model given `None` is not drawn, and a
    /// placement past the mesh's models is left out.
    pub(crate) fn set_placements(&mut self, queue: &Queue, placements: &[Option<ModelPlacement>]) {
        let take = placements.len().min(self.model_count);
        let placements = placements.get(..take).unwrap_or(&[]);
        for (shown, placement) in self.shown.iter_mut().zip(placements) {
            *shown = placement.is_some();
        }
        for (pass, placement) in self.passes.iter_mut().zip(placements) {
            *pass = placement.map_or(EntityPass::Opaque, |p| p.pass());
        }
        let placed: Vec<ModelPlacement> = placements
            .iter()
            .map(|p| p.unwrap_or(ModelPlacement::WORLD))
            .collect();
        queue.write_buffer(&self.models, 0, &model_bytes(&placed));
    }

    /// Sets the alias models drawn next, growing their buffer when they need more room.
    pub fn set_models(&mut self, device: &Device, queue: &Queue, models: &ModelFrame) {
        self.alias
            .write(device, queue, &alias_bytes(&models.vertices));
        self.alias_draws.clone_from(&models.draws);
    }

    /// Sets player skin `skin.slot`, a client slot's skin in its colours (REND-4.13), to its
    /// image, mipmapped and filtered as any skin is (REND-4.3), unless the slot already holds
    /// its key. The skin a draw names is the models' skins' count plus the slot.
    pub(crate) fn set_player_skin(&mut self, device: &Device, queue: &Queue, skin: &PlayerSkin) {
        let Some(held) = self.player_keys.get_mut(skin.slot.get()) else {
            return;
        };
        if *held == Some(skin.key) {
            return;
        }
        *held = Some(skin.key);
        let (layout, sampler, black) = &self.skin_binding;
        // REND-13.23: the model skin's glow added over the translated skin.
        let glow = skin
            .key
            .glow
            .and_then(|n| self.skin_glows.get(n))
            .unwrap_or(black);
        let at = self
            .skins
            .len()
            .saturating_sub(PLAYER_SKINS)
            .saturating_add(skin.slot.get());
        let levels = match skin.levels {
            SkinLevels::Mipmapped => mip_levels(&skin.image),
            SkinLevels::Single => vec![(*skin.image).clone()],
        };
        let texture = upload_levels(device, queue, &levels);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qs-render player skin"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&texture),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(glow),
                },
            ],
        });
        if let Some(entry) = self.skins.get_mut(at) {
            *entry = group;
        }
    }

    /// Sets the view model drawn next, in the nearest 0.3 of the depth range (REND-4.11).
    pub(crate) fn set_weapon(&mut self, device: &Device, queue: &Queue, weapon: &ModelFrame) {
        self.weapon
            .write(device, queue, &alias_bytes(&weapon.vertices));
        self.weapon_draws.clone_from(&weapon.draws);
    }

    /// Sets the 2D layer drawn next (HUD-1 to HUD-3, VIEW-4.6).
    pub(crate) fn set_flat(&mut self, device: &Device, queue: &Queue, flat: &FlatFrame) {
        self.flat.write(device, queue, &flat_bytes(&flat.vertices));
        self.flat_draws.clone_from(&flat.draws);
        self.flat_on_view = flat.on_view;
        if let (Some(texture), Some(image)) = (&self.net_graph, &flat.net_graph) {
            image.write(queue, texture, [0, 0]);
        }
    }

    /// Writes `patch`, one face's lightmap a relight made again
    /// ([`crate::MapMesh::relight`]), over the texels drawn (REND-5.5, REND-5.7). A patch
    /// reaching past the lightmap's edge, or whose texels are not its width by its height, is
    /// not written.
    pub(crate) fn set_lightmap(&self, queue: &Queue, patch: &LightmapPatch) {
        patch.image.write(queue, &self.lightmap, patch.at);
    }

    /// Sets the view for the next draw: the matrix from map coordinates to clip space, the
    /// eye's position (REND-2.3), the time in seconds (REND-2.2, REND-2.3), the fog
    /// (REND-10), the water alpha (REND-9), the sky's fog (REND-8), the 2D layer's size and
    /// the rows it is drawn on (VIEW-6.9), into the first view's uniform.
    pub(crate) fn set_view(&self, queue: &Queue, view: &View) {
        self.write_view(queue, &self.first, view);
    }

    /// Writes `view` into `eye`'s uniform.
    fn write_view(&self, queue: &Queue, eye: &EyeBuffers, view: &View) {
        let [x, y, z] = view.eye.get();
        let eye_time = [x, y, z, view.time];
        let [r, g, b] = view.fog.color;
        let fog = [r, g, b, view.fog.density / REND_FOG_DENSITY_SCALE];
        // REND-8.1: the fog's share of the sky only while there is fog.
        let skyfog = if view.fog.density > 0.0 {
            view.skyfog.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let params = [view.water_alpha, skyfog, view.screen[0], view.screen[1]];
        // REND-8.2: whether the sky is the box, and its faces' size.
        let sky = self
            .skybox
            .map_or(NO_SKYBOX, |[w, h]| [1.0, f32_of_u32(w), f32_of_u32(h), 0.0]);
        // REND-13.19: what a lightmap texel is multiplied by, the mesh's look's.
        // REND-13.14: the gamma every fragment is raised to.
        let lit_water = match view.water {
            LitWater::Lit => 1.0,
            LitWater::Unlit => 0.0,
        };
        let look = [self.light_scale, view.gamma, lit_water, view.rows.code()];
        // REND-13.14: the contrast every fragment is multiplied by.
        let tone = [view.contrast, 0.0, 0.0, 0.0];
        let bytes: Vec<u8> = view
            .clip_from_world
            .iter()
            .flatten()
            .chain(&eye_time)
            .chain(&fog)
            .chain(&params)
            .chain(&sky)
            .chain(&look)
            .chain(&tone)
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        queue.write_buffer(&eye.view, 0, &bytes);
    }

    /// Draws the frame into `pass` in `R_RenderView`'s order, each animated texture at its
    /// frame for `time` seconds (REND-2.1); `viewport` is the pass's viewport in pixels,
    /// which the view model's depth range is set on, and `place` where in it the 3D view is
    /// drawn, the 2D layer over the whole of it (VIEW-6.6).
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        time: f32,
        viewport: Option<[f32; 4]>,
        place: ViewPlace,
    ) {
        let world = viewport.map(|full| place.viewport(full));
        let part = match place {
            ViewPlace::Whole | ViewPlace::Vrect(_) => None,
            ViewPlace::Part(part) => Some(part),
        };
        if let Some(full) = viewport {
            pass.set_bind_group(0, &self.first.shared, &[]);
            self.painted.draw(pass, full, (Layer::Behind, part));
        }
        self.draw_view(pass, time, (world, viewport, part), &self.first);
        // VIEW-6.8: the second view, on the rows the first left (VIEW-6.9).
        if self.views == Views::Two {
            self.draw_view(pass, time, (world, viewport, part), &self.second);
        }
        // `GL_Set2D`: "`glViewport (glx, gly, glwidth, glheight);`".
        if let Some(full) = viewport {
            let [x, y, w, h] = full;
            pass.set_viewport(x, y, w, h, FULL_DEPTH.0, FULL_DEPTH.1);
            if part.is_some() {
                Painted::limit(pass, None, full);
            }
        }
        let (on_view, after) = self
            .flat_draws
            .split_at_checked(self.flat_on_view)
            .unwrap_or((&self.flat_draws, &[]));
        pass.set_bind_group(2, &self.model_group, &[0]);
        self.draw_flat(pass, on_view);
        if let Some(full) = viewport {
            self.painted.draw(pass, full, (Layer::Screen, None));
        }
        self.draw_flat(pass, after);
    }

    /// `R_RenderView`'s 3D part from `eye` in the `world` viewport, and what the programs draw in
    /// it, whose places are of the `whole` one, in `part` of that.
    fn draw_view(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        time: f32,
        (world, whole, part): (Option<[f32; 4]>, Option<[f32; 4]>, Option<Rect>),
        eye: &EyeBuffers,
    ) {
        let painted = |pass: &mut wgpu::RenderPass<'_>, layer| {
            let (Some(whole), Some([x, y, w, h])) = (whole, world) else {
                return;
            };
            let [left, top, width, height] = whole;
            pass.set_viewport(left, top, width, height, FULL_DEPTH.0, FULL_DEPTH.1);
            self.painted.draw(pass, whole, (layer, part));
            pass.set_viewport(x, y, w, h, FULL_DEPTH.0, FULL_DEPTH.1);
        };
        if let Some([x, y, w, h]) = world {
            pass.set_viewport(x, y, w, h, FULL_DEPTH.0, FULL_DEPTH.1);
        }
        pass.set_bind_group(0, &eye.shared, &[]);
        self.draw_world(pass, time, (Surface::Lit, EntityPass::Opaque));
        self.draw_world(pass, time, (Surface::Sky, EntityPass::Opaque));
        self.draw_alias(pass, (&self.alias, &self.alias_draws), EntityPass::Opaque);
        self.draw_sprites(pass, eye, EntityPass::Opaque);
        self.draw_glows(pass, eye);
        self.draw_particles(pass, eye);
        // REND-4.11: the view model in the nearest 0.3 of the depth range.
        let weapon = |pass: &mut wgpu::RenderPass<'_>, entity_pass| {
            if let Some([x, y, w, h]) = world {
                pass.set_viewport(x, y, w, h, FULL_DEPTH.0, VIEW_MODEL_DEPTH);
                self.draw_alias(pass, (&self.weapon, &self.weapon_draws), entity_pass);
                pass.set_viewport(x, y, w, h, FULL_DEPTH.0, FULL_DEPTH.1);
            }
        };
        weapon(pass, EntityPass::Opaque);
        painted(pass, Layer::Solid);
        // REND-9.1: the water after everything else, blended; H2-22.14: Hexen II's liquids
        // not blended in the same pass, at their full alpha.
        for liquid in [Liquid::Opaque, Liquid::Blended] {
            self.draw_world(pass, time, (Surface::Turbulent(liquid), EntityPass::Opaque));
        }
        // REND-14.1: "R_DrawEntitiesOnList (true)", the entities with an alpha, after the water.
        self.draw_world(pass, time, (Surface::Lit, EntityPass::Alpha));
        self.draw_alias(pass, (&self.alias, &self.alias_draws), EntityPass::Alpha);
        self.draw_sprites(pass, eye, EntityPass::Alpha);
        weapon(pass, EntityPass::Alpha);
        painted(pass, Layer::Blended);
    }

    /// The batches of `kind` whose model `entity_pass` draws (REND-1.11, REND-14.1): a
    /// turbulent or sky face in the first, of every model.
    fn draw_world(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        time: f32,
        (kind, entity_pass): (Surface, EntityPass),
    ) {
        // A world with no face to draw has empty buffers, which wgpu refuses to bind.
        if self.vertices.size() == 0 || self.indices.size() == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for batch in self.batches.iter().filter(|b| b.surface == kind) {
            if !self.shown.get(batch.model.get()).copied().unwrap_or(true) {
                continue;
            }
            let model_pass = match kind {
                Surface::Lit => self
                    .passes
                    .get(batch.model.get())
                    .copied()
                    .unwrap_or_default(),
                Surface::Turbulent(_) | Surface::Sky => EntityPass::Opaque,
            };
            if model_pass != entity_pass {
                continue;
            }
            let frame = frame(&self.animations, batch.texture, time);
            let pipeline = match entity_pass {
                EntityPass::Opaque => self.pipelines.get(pipeline_of(batch.surface)),
                EntityPass::Alpha => Some(&self.lit_alpha_pipeline),
            };
            if let (Some(texture), Some(pipeline)) = (self.textures.get(frame.get()), pipeline) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, texture, &[]);
                pass.set_bind_group(2, &self.model_group, &[batch.model.matrix_offset()]);
                pass.draw_indexed(
                    batch.first..batch.first.saturating_add(batch.count),
                    0,
                    0..1,
                );
            }
        }
    }

    /// The alias draws of `buffer` that `entity_pass` draws (REND-14.1).
    fn draw_alias(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (buffer, draws): (&Grown, &[AliasDraw]),
        entity_pass: EntityPass,
    ) {
        let Some(slice) = buffer.slice() else {
            return;
        };
        if !draws.iter().any(|d| d.pass == entity_pass) {
            return;
        }
        pass.set_vertex_buffer(0, slice);
        // Alias vertices are already where they are drawn: the world's matrix.
        pass.set_bind_group(2, &self.model_group, &[0]);
        for draw in draws.iter().filter(|d| d.pass == entity_pass) {
            pass.set_pipeline(match entity_pass {
                EntityPass::Opaque => &self.alias_pipeline,
                EntityPass::Alpha => self.alias_alpha_pipelines.of(draw.blend),
            });
            if let Some(skin) = self.skins.get(draw.skin) {
                pass.set_bind_group(1, skin, &[]);
                pass.draw(draw.first..draw.first.saturating_add(draw.count), 0..1);
            }
        }
    }

    /// The sprites `entity_pass` draws, in their order.
    fn draw_sprites(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        eye: &EyeBuffers,
        entity_pass: EntityPass,
    ) {
        let Some(slice) = eye.sprites.slice() else {
            return;
        };
        pass.set_vertex_buffer(0, slice);
        pass.set_bind_group(2, &self.model_group, &[0]);
        let drawn = eye
            .sprite_draws
            .iter()
            .filter(|d| d.pass.entity_pass() == entity_pass);
        for draw in drawn {
            if let Some(image) = self.frames.get(draw.image) {
                pass.set_pipeline(self.sprite_pipelines.of(draw.pass));
                pass.set_bind_group(1, image, &[]);
                pass.draw(draw.first..draw.first.saturating_add(draw.count), 0..1);
            }
        }
    }

    /// Hexen II's glows (H2-22.11), after the entities and before the particles as
    /// `R_RenderScene` calls `R_DrawAllGlows`.
    fn draw_glows(&self, pass: &mut wgpu::RenderPass<'_>, eye: &EyeBuffers) {
        let Some(slice) = eye.glows.slice() else {
            return;
        };
        if eye.glow_count == 0 {
            return;
        }
        pass.set_pipeline(&self.glow_pipeline);
        pass.set_vertex_buffer(0, slice);
        pass.set_bind_group(1, &self.white, &[]);
        pass.set_bind_group(2, &self.model_group, &[0]);
        pass.draw(0..eye.glow_count, 0..1);
    }

    fn draw_particles(&self, pass: &mut wgpu::RenderPass<'_>, eye: &EyeBuffers) {
        let Some(slice) = eye.particles.slice() else {
            return;
        };
        if eye.particle_count == 0 {
            return;
        }
        pass.set_pipeline(&self.particle_pipeline);
        pass.set_vertex_buffer(0, slice);
        let texture = match self.particle_texture {
            ParticleTexture::Quake => &self.quake_particles,
            ParticleTexture::Hexen2 => &self.hexen2_particles,
        };
        pass.set_bind_group(1, texture, &[]);
        pass.set_bind_group(2, &self.model_group, &[0]);
        pass.draw(0..eye.particle_count, 0..1);
    }

    fn draw_flat(&self, pass: &mut wgpu::RenderPass<'_>, draws: &[FlatDraw]) {
        let Some(slice) = self.flat.slice() else {
            return;
        };
        pass.set_vertex_buffer(0, slice);
        for draw in draws {
            let pic = match draw.pic {
                Some(index) => self.pics.get(index),
                None => Some(&self.white),
            };
            let pipeline = self.flat_pipelines.get(draw.blend.pipeline());
            if let (Some(pic), Some(pipeline)) = (pic, pipeline) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, pic, &[]);
                pass.draw(draw.first..draw.first.saturating_add(draw.count), 0..1);
            }
        }
    }

    /// Draws `view`'s map in `info`'s viewport, none when it has no area.
    fn draw_in(
        &self,
        info: &epaint::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        view: &View,
    ) {
        let viewport = info.viewport_in_pixels();
        let viewport = [
            viewport.left_px,
            viewport.top_px,
            viewport.width_px,
            viewport.height_px,
        ]
        .map(|v| f32_of_i32(v.max(0)));
        let [_, _, width, height] = viewport;
        let viewport = (width > 0.0 && height > 0.0).then_some(viewport);
        self.draw(pass, view.time, viewport, view.place);
    }
}

/// `Fog_SetupFrame`: `glFogf (GL_FOG_DENSITY, Fog_GetDensity () / 64.0)` (REND-10.4).
const REND_FOG_DENSITY_SCALE: f32 = 64.0;

/// `model.depth.w` for a model lit by its lightmaps: below any given light (H2-22.14).
const LIGHTMAPPED: f32 = -1.0;

/// Each placement at its [`MODEL_STRIDE`]: its matrix column by column, then its depth bias,
/// its alpha, 1 when the alpha is the entity's own, and its given light or [`LIGHTMAPPED`].
fn model_bytes(placements: &[ModelPlacement]) -> Vec<u8> {
    let stride = usize::try_from(MODEL_STRIDE).unwrap_or(256);
    let mut bytes = vec![0; placements.len().saturating_mul(stride)];
    for (chunk, placement) in bytes.chunks_mut(stride).zip(placements) {
        let floats: Vec<u8> = placement
            .matrix
            .iter()
            .flatten()
            .copied()
            .chain([
                placement.depth.bias(),
                placement.alpha.unwrap_or(1.0),
                if placement.alpha.is_some() { 1.0 } else { 0.0 },
                placement.light.unwrap_or(LIGHTMAPPED),
            ])
            .flat_map(f32::to_ne_bytes)
            .collect();
        for (b, f) in chunk.iter_mut().zip(floats) {
            *b = f;
        }
    }
    bytes
}

impl ModelIndex {
    /// The dynamic offset of the model's matrix.
    fn matrix_offset(self) -> u32 {
        u64::try_from(self.get())
            .ok()
            .and_then(|m| m.checked_mul(MODEL_STRIDE))
            .and_then(|offset| u32::try_from(offset).ok())
            .unwrap_or(0)
    }
}

/// `vertices` as the alias pipeline reads them: position, skin coordinates, shade and alpha.
fn alias_bytes(vertices: &[AliasVertex]) -> Vec<u8> {
    vertices
        .iter()
        .flat_map(|v| {
            let [x, y, z] = v.position;
            let [s, t] = v.texture;
            let [r, g, b] = v.shade;
            [x, y, z, s, t, r, g, b, v.alpha]
        })
        .flat_map(f32::to_ne_bytes)
        .collect()
}

/// `vertices` as the 2D pipelines read them: position, texture coordinates and colour.
fn flat_bytes(vertices: &[FlatVertex]) -> Vec<u8> {
    vertices
        .iter()
        .flat_map(|v| {
            let [x, y] = v.position;
            let [s, t] = v.texture;
            let [r, g, b, a] = v.color;
            [x, y, s, t, r, g, b, a]
        })
        .flat_map(f32::to_ne_bytes)
        .collect()
}

/// The size a buffer of `size` bytes, or none yet, grows to for `needed` bytes; `None` when it
/// holds them already. A buffer is never smaller than one vertex of `vertex` bytes.
fn grown(size: Option<u64>, needed: u64, vertex: u64) -> Option<u64> {
    let needed = needed.max(vertex);
    size.is_none_or(|size| size < needed).then_some(needed)
}

/// REND-1.11: `glDepthFunc (GL_LEQUAL)`, so of two surfaces at one depth the later drawn,
/// an entity's over the world's, is seen.
const DEPTH_COMPARE: wgpu::CompareFunction = wgpu::CompareFunction::LessEqual;

/// The depth state of a `pass`: tested and written, except that the particles do not write
/// (`glDepthMask (GL_FALSE)`) and the 2D layer is not tested (`glDisable (GL_DEPTH_TEST)`
/// in `GL_Set2D`); a decal is biased toward the eye (REND-11.2).
fn depth_stencil(format: TextureFormat, pass: Pass) -> wgpu::DepthStencilState {
    let (write, compare, bias) = match pass {
        Pass::Opaque | Pass::Blended => (true, DEPTH_COMPARE, wgpu::DepthBiasState::default()),
        Pass::BlendedNoDepthWrite | Pass::Translucent | Pass::Added => {
            (false, DEPTH_COMPARE, wgpu::DepthBiasState::default())
        }
        Pass::Flat => (
            false,
            wgpu::CompareFunction::Always,
            wgpu::DepthBiasState::default(),
        ),
        Pass::Decal => (true, DEPTH_COMPARE, DECAL_BIAS),
        Pass::Inverted => (true, DEPTH_COMPARE, wgpu::DepthBiasState::default()),
    };
    wgpu::DepthStencilState {
        format,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias,
    }
}

impl Pass {
    /// `glBlendFunc (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)` where a pass blends.
    const fn blend(self) -> Option<wgpu::BlendState> {
        match self {
            Pass::Opaque | Pass::Decal => None,
            Pass::Blended | Pass::BlendedNoDepthWrite | Pass::Translucent | Pass::Flat => {
                Some(wgpu::BlendState::ALPHA_BLENDING)
            }
            Pass::Inverted => {
                let inverted = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                };
                Some(wgpu::BlendState {
                    color: inverted,
                    alpha: inverted,
                })
            }
            Pass::Added => {
                let added = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                };
                Some(wgpu::BlendState {
                    color: added,
                    alpha: added,
                })
            }
        }
    }

    /// REND-1.10: GLQuake's `glCullFace (GL_FRONT)` with `GL_CULL_FACE` on and GL's
    /// counter-clockwise front face: only the side a face is seen from the front is drawn. The
    /// 2D layer is not culled (`glDisable (GL_CULL_FACE)` in `GL_Set2D`), nor are sprites and
    /// particles, which face the eye either way.
    fn primitive(self) -> wgpu::PrimitiveState {
        let cull = match self {
            Pass::Opaque | Pass::Blended | Pass::Translucent => Some(wgpu::Face::Front),
            Pass::BlendedNoDepthWrite | Pass::Flat | Pass::Decal | Pass::Inverted | Pass::Added => {
                None
            }
        };
        wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: cull,
            ..wgpu::PrimitiveState::default()
        }
    }
}

/// Which of the texture managers' kinds a texture is, which says how each look filters it
/// (REND-13.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filtered {
    /// `TEXPREF_MIPMAP`, a mipmapped texture: the world's, and GLQuake's skins (REND-4.3).
    Mipmapped,
    /// Neither mipmapped nor fixed: QuakeSpasm's skins, pictures, sprites and skybox, and
    /// GLQuake's pictures and sprites.
    Plain,
    /// The sky's two layers: QuakeSpasm's flagless, GLQuake's and uHexen2's "`GL_LINEAR`"
    /// (`R_InitSky`).
    Sky,
    /// `conchars`: QuakeSpasm's "`TEXPREF_NEAREST`" and uHexen2's "`TEX_NEAREST`", GLQuake's as
    /// any picture.
    Characters,
}

impl Filtered {
    /// How `look` filters an alias model's skin: QuakeSpasm loads it "`TEXPREF_PAD`", not
    /// mipmapped; GLQuake mipmaps it (REND-4.3, REND-13.18), as uHexen2 does, "`tex_mode =
    /// TEX_DEFAULT | TEX_MIPMAP;`" (H2-28.2).
    const fn skin(look: Look) -> Self {
        match look {
            Look::QuakeSpasm => Self::Plain,
            Look::GlQuake | Look::Hexen2 => Self::Mipmapped,
        }
    }
}

impl Surfaces {
    /// The sampler of a `kind` texture in `look`, its coordinates addressed by `address`
    /// (REND-13.16 to REND-13.18): a mipmapped one in the texture mode, with the anisotropy
    /// when every filter is linear; a plain one magnified and minified by the mode's
    /// magnification filter, as `TexMgr_SetFilterModes` and `GL_Upload32` set it; the sky's
    /// and the characters' as the look fixes them.
    fn sampler(
        self,
        look: Look,
        kind: Filtered,
        address: wgpu::AddressMode,
    ) -> wgpu::SamplerDescriptor<'static> {
        use wgpu::{FilterMode, MipmapFilterMode};
        let mag = self.mode.magnify();
        let (mag, min, mip) = match (look, kind) {
            (_, Filtered::Mipmapped) => {
                let (min, mip) = self.mode.minify();
                (mag, min, mip)
            }
            (_, Filtered::Plain)
            | (Look::QuakeSpasm, Filtered::Sky)
            | (Look::GlQuake, Filtered::Characters) => (mag, mag, None),
            // H2-28.2: uHexen2's sky layers "`TEX_LINEAR`" as GLQuake's, its characters
            // "`TEX_ALPHA|TEX_NEAREST`".
            (Look::GlQuake | Look::Hexen2, Filtered::Sky) => {
                (FilterMode::Linear, FilterMode::Linear, None)
            }
            (Look::QuakeSpasm | Look::Hexen2, Filtered::Characters) => {
                (FilterMode::Nearest, FilterMode::Nearest, None)
            }
        };
        // wgpu takes an anisotropy only with every filter linear; GL takes it with any.
        let anisotropy = match (mag, min, mip) {
            (FilterMode::Linear, FilterMode::Linear, Some(MipmapFilterMode::Linear)) => {
                self.anisotropy.clamp()
            }
            _ => 1,
        };
        let defaults = wgpu::SamplerDescriptor::default();
        wgpu::SamplerDescriptor {
            label: Some("qs-render texture"),
            address_mode_u: address,
            address_mode_v: address,
            mag_filter: mag,
            min_filter: min,
            mipmap_filter: mip.unwrap_or(MipmapFilterMode::Nearest),
            lod_max_clamp: mip.map_or(FIRST_LEVEL_ONLY, |_| defaults.lod_max_clamp),
            anisotropy_clamp: anisotropy,
            ..defaults
        }
    }
}

/// A sampler filtering with `filter`, its coordinates addressed by `address`.
fn sampler(device: &Device, filter: wgpu::FilterMode, address: wgpu::AddressMode) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("qs-render"),
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: filter,
        min_filter: filter,
        ..wgpu::SamplerDescriptor::default()
    })
}

/// The skybox's faces as one texture of six layers, a black texel each with no skybox
/// (REND-8.2).
fn upload_skybox(device: &Device, queue: &Queue, skybox: Option<&Skybox>) -> wgpu::TextureView {
    let [width, height] = skybox.map_or([1, 1], Skybox::size);
    let data = skybox.map_or_else(
        || [0, 0, 0, CHANNEL_MAX].repeat(usize::try_from(SKY_FACES).unwrap_or(0)),
        Skybox::layers,
    );
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("qs-render skybox"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: SKY_FACES,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &data,
        )
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
}

impl Image {
    /// This image as a texture's view, with no mipmaps.
    fn upload(&self, device: &Device, queue: &Queue) -> wgpu::TextureView {
        upload_levels(device, queue, core::slice::from_ref(self))
    }

    /// Writes this image over `texture`'s texels from `at`; nothing when it reaches past the
    /// texture's edge or its texels are not its width by its height.
    fn write(&self, queue: &Queue, texture: &wgpu::Texture, [x, y]: [u32; 2]) {
        let size = texture.size();
        let texels = u64::from(self.width)
            .checked_mul(u64::from(self.height))
            .and_then(|n| n.checked_mul(u64::try_from(RGBA_BYTES).ok()?))
            .and_then(|n| usize::try_from(n).ok());
        if x.saturating_add(self.width) > size.width
            || y.saturating_add(self.height) > size.height
            || texels != Some(self.rgba.len())
        {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..texture.as_image_copy()
            },
            &self.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: u32::try_from(RGBA_BYTES)
                    .ok()
                    .map(|bytes| self.width.saturating_mul(bytes)),
                rows_per_image: Some(self.height),
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// The mip levels `levels`, largest first, as one texture's view.
fn upload_levels(device: &Device, queue: &Queue, levels: &[Image]) -> wgpu::TextureView {
    upload_texture(device, queue, levels, wgpu::TextureUsages::TEXTURE_BINDING)
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// The mip levels `levels`, largest first, as one texture used as `usage` says.
fn upload_texture(
    device: &Device,
    queue: &Queue,
    levels: &[Image],
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    let first = levels.first();
    let data: Vec<u8> = levels.iter().flat_map(|l| l.rgba.iter().copied()).collect();
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("qs-render"),
            size: wgpu::Extent3d {
                width: first.map_or(1, |l| l.width),
                height: first.map_or(1, |l| l.height),
                depth_or_array_layers: 1,
            },
            mip_level_count: u32::try_from(levels.len()).unwrap_or(1).max(1),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        &data,
    )
}

/// The fog over the frame, `Fog_GetColor` and `Fog_GetDensity` (REND-10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// The colour, each channel 0 to 1.
    pub color: [f32; 3],
    /// The density before the division by 64; 0 for none.
    pub density: f32,
}

impl Default for Fog {
    /// REND-10.1: no fog, grey.
    fn default() -> Self {
        Self {
            color: [REND_FOG_DEFAULT_GRAY; RGB],
            density: 0.0,
        }
    }
}

/// `DEFAULT_GRAY` (REND-10.1).
const REND_FOG_DEFAULT_GRAY: f32 = 0.3;

/// What one frame of the map view is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The matrix from map coordinates to clip space.
    pub clip_from_world: [[f32; 4]; 4],
    /// The eye's position, which the sky is seen from (REND-2.3).
    pub eye: Vec3,
    /// Seconds since the map started, which moving textures follow (REND-2).
    pub time: f32,
    /// The fog (REND-10).
    pub fog: Fog,
    /// `r_wateralpha` (REND-9.1).
    pub water_alpha: f32,
    /// The fog's share of the sky, `skyfog` (REND-8.1).
    pub skyfog: f32,
    /// The 2D layer's width and height in its units, `vid.width` and `vid.height` (HUD-1).
    pub screen: [f32; 2],
    /// QuakeSpasm's `gamma` over every fragment, 1 for none (REND-13.14).
    pub gamma: f32,
    /// QuakeSpasm's `contrast` every fragment is multiplied by first, 1 for none
    /// (REND-13.14).
    pub contrast: f32,
    /// `r_litwater`: whether a liquid with a lightmap is drawn darkened by it (REND-2.7).
    pub water: LitWater,
    /// Where in the viewport the 3D view is drawn.
    pub place: ViewPlace,
    /// The rows of the window it is drawn on (VIEW-6.9).
    pub rows: Rows,
}

/// Where in a viewport a 3D view is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ViewPlace {
    #[default]
    Whole,
    /// In a rectangle of the 2D layer (VIEW-6.4), which becomes the viewport.
    Vrect(ViewRect),
    /// In these shares of the viewport. The view's matrix puts it there, and nothing is drawn
    /// beside them (FTEMAT-11.3).
    Part(Rect),
}

impl ViewPlace {
    /// The viewport that the view is drawn with in `whole`.
    fn viewport(self, whole: [f32; 4]) -> [f32; 4] {
        match self {
            Self::Whole | Self::Part(_) => whole,
            Self::Vrect(rect) => rect.within(whole),
        }
    }

    /// The part of the viewport that it is, in shares of it.
    pub(crate) fn share(self) -> Rect {
        match self {
            Self::Whole => Rect {
                corner: [0.0; 2],
                size: [1.0; 2],
            },
            Self::Vrect(rect) => {
                let [width, height] = rect.screen.map(f32_of_i32);
                let [x, y, across, down] = rect.vrect.map(f32_of_i32);
                Rect {
                    corner: [x / width, y / height],
                    size: [across / width, down / height],
                }
            }
            Self::Part(rect) => rect,
        }
    }
}

/// `r_refdef.vrect` on its 2D layer, which `R_SetupGL` turns into the 3D view's viewport
/// (VIEW-6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewRect {
    /// `x`, `y`, `width` and `height` in the 2D layer's units, `y` down from the top.
    pub vrect: [i32; 4],
    /// The 2D layer's `vid.width` and `vid.height`.
    pub screen: [i32; 2],
    /// Whose `R_SetupGL` places it.
    pub setup: ViewSetup,
}

/// Whose `R_SetupGL` turns the view rectangle into a viewport (VIEW-6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewSetup {
    /// GLQuake's, which scales it to the window and widens each side not at the window's
    /// edge by a pixel, "`// fudge around because of frac screen scale`".
    GlQuake,
    /// QuakeSpasm's, "`glViewport (glx + r_refdef.vrect.x, gly + glheight - r_refdef.vrect.y -
    /// r_refdef.vrect.height, r_refdef.vrect.width / scale, r_refdef.vrect.height / scale)`",
    /// `r_scale` 1.
    QuakeSpasm,
}

impl ViewRect {
    /// The viewport, in pixels, the 3D view is drawn in within `viewport`, the pixels its 2D
    /// layer covers (VIEW-6.6).
    #[must_use]
    pub fn within(&self, viewport: [f32; 4]) -> [f32; 4] {
        let [left, top, glwidth, glheight] = viewport;
        let [x, y, width, height] = self.vrect.map(i64::from);
        let [vid_width, vid_height] = self.screen.map(i64::from);
        let pixels = |extent: f32| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spec VIEW-6.6: the window's size in C's int glwidth and glheight"
            )]
            let n = extent as i64;
            n
        };
        let (glwidth_px, glheight_px) = (pixels(glwidth), pixels(glheight));
        // C's `int` products and quotients, toward zero.
        let scale = |n: i64, gl: i64, vid: i64| n.saturating_mul(gl).checked_div(vid).unwrap_or(0);
        let across = |n: i64| scale(n, glwidth_px, vid_width);
        let down = |n: i64| scale(n, glheight_px, vid_height);
        let [x, y, w, h] = match self.setup {
            ViewSetup::GlQuake => {
                let mut x1 = across(x);
                let mut x2 = across(x.saturating_add(width));
                // GL's y up from the bottom.
                let mut y1 = down(vid_height.saturating_sub(y));
                let y2 = down(vid_height.saturating_sub(y.saturating_add(height)));
                if x1 > 0 {
                    x1 = x1.saturating_sub(1);
                }
                if x2 < glwidth_px {
                    x2 = x2.saturating_add(1);
                }
                // "`if (y2 < 0) y2--;`" never holds.
                if y1 < glheight_px {
                    y1 = y1.saturating_add(1);
                }
                [
                    x1,
                    glheight_px.saturating_sub(y1),
                    x2.saturating_sub(x1),
                    y1.saturating_sub(y2),
                ]
            }
            ViewSetup::QuakeSpasm => [across(x), down(y), across(width), down(height)],
        };
        [
            left + f32_of_i64(x),
            top + f32_of_i64(y),
            f32_of_i64(w),
            f32_of_i64(h),
        ]
    }
}

impl View {
    /// A view through `clip_from_world` from `eye` at `time`, with no fog, opaque water and
    /// a 2D layer of GLQuake's default 640 by 480 (`-conwidth`).
    #[must_use]
    pub fn new(clip_from_world: [[f32; 4]; 4], eye: Vec3, time: f32) -> Self {
        Self {
            clip_from_world,
            eye,
            time,
            fog: Fog::default(),
            water_alpha: REND_WATERALPHA,
            skyfog: REND_SKYFOG,
            screen: [CONWIDTH, CONWIDTH * CONSOLE_ASPECT],
            gamma: 1.0,
            contrast: 1.0,
            water: LitWater::Lit,
            place: ViewPlace::Whole,
            rows: Rows::All,
        }
    }
}

/// `r_wateralpha`'s default (REND-9.1).
const REND_WATERALPHA: f32 = 1.0;
/// `r_skyfog`'s default (REND-8.1).
pub(crate) const REND_SKYFOG: f32 = 0.5;
/// `vid.conwidth = 640` when `-conwidth` is not given; `vid.conheight = vid.conwidth*3 / 4`.
const CONWIDTH: f32 = 640.0;

/// One frame of the map view, set before egui's render pass and drawn inside it from the
/// [`MapRenderer`] in egui's callback resources.
#[derive(Clone)]
pub struct MapCallback {
    /// What it is drawn with.
    pub view: View,
    /// The alias models it shows.
    pub models: ModelFrame,
    /// The view model (REND-4.11).
    pub weapon: ModelFrame,
    /// The sprites (REND-11).
    pub sprites: SpriteFrame,
    /// The particles (PART-3.2), and the texture both views draw theirs with.
    pub particles: ParticleFrame,
    /// The 2D layer: the view blend, then the status bar and the centre print.
    pub flat: FlatFrame,
    /// Each of the mesh's models' placements, the world's first; `None` for one not drawn.
    pub placements: Vec<Option<ModelPlacement>>,
    /// The faces' lightmaps made again for this frame's light styles and dynamic lights
    /// (REND-5.5, REND-5.7).
    pub lightmap: Vec<LightmapPatch>,
    /// The translated skin of each player drawn this frame (REND-4.13).
    pub player_skins: Vec<PlayerSkin>,
    /// The second of `lcd_x`'s two views (VIEW-6.8), none for one view.
    pub second: Option<SecondView>,
    /// What the game's programs draw over the view (FTEMAT-10).
    pub painted: Arc<PaintFrame>,
}

/// The second of two views (VIEW-6.8, VIEW-6.9): what it is drawn with, and the sprites and
/// particles facing its eye.
#[derive(Clone)]
pub struct SecondView {
    /// What it is drawn with, on the odd rows.
    pub view: View,
    /// The sprites (REND-11).
    pub sprites: SpriteFrame,
    /// The particles (PART-3.2).
    pub particles: Vec<ParticleVertex>,
}

impl MapCallback {
    /// Has `painted` drawn with the map, which is seen as that says.
    pub fn show(&mut self, painted: Arc<PaintFrame>) {
        match &painted.seen {
            MapSeen::ByClient => {}
            MapSeen::Nothing => {
                self.placements.fill(None);
                self.models = ModelFrame::default();
                self.weapon = ModelFrame::default();
                self.sprites = SpriteFrame::default();
                self.particles.vertices.clear();
                self.second = None;
                self.flat.draws.drain(..self.flat.on_view);
                self.flat.on_view = 0;
            }
            MapSeen::From(view) => view.show(&mut self.view),
        }
        self.painted = painted;
    }
}

impl CallbackTrait for MapCallback {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(renderer) = resources.get_mut::<MapRenderer>() {
            self.set(renderer, device, queue);
        }
        Vec::new()
    }

    fn paint(
        &self,
        info: epaint::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<MapRenderer>() {
            renderer.draw_in(&info, pass, &self.view);
        }
    }
}

impl MapCallback {
    /// Gives `renderer` this frame: its view, models, sprites, particles, 2D layer, placements,
    /// lightmaps and player skins.
    fn set(&self, renderer: &mut MapRenderer, device: &Device, queue: &Queue) {
        renderer.set_view(queue, &self.view);
        renderer.set_models(device, queue, &self.models);
        renderer.set_weapon(device, queue, &self.weapon);
        renderer.first.set_sprites(device, queue, &self.sprites);
        renderer
            .first
            .set_particles(device, queue, &self.particles.vertices);
        renderer.particle_texture = self.particles.texture;
        renderer.views = match &self.second {
            Some(second) => {
                renderer.write_view(queue, &renderer.second, &second.view);
                renderer.second.set_sprites(device, queue, &second.sprites);
                renderer
                    .second
                    .set_particles(device, queue, &second.particles);
                Views::Two
            }
            None => Views::One,
        };
        renderer.set_flat(device, queue, &self.flat);
        renderer.painted.set(device, queue, &self.painted);
        if !self.placements.is_empty() {
            renderer.set_placements(queue, &self.placements);
        }
        for patch in &self.lightmap {
            renderer.set_lightmap(queue, patch);
        }
        for skin in &self.player_skins {
            renderer.set_player_skin(device, queue, skin);
        }
    }
}

/// The running game's renderer when the game is drawn inside the IDE's window (ADR-0028), kept
/// in egui's callback resources beside the map view's [`MapRenderer`] and the map editor's
/// [`EditorRenderer`], so each keeps its own.
pub struct GameRenderer(pub MapRenderer);

/// One frame of the running game drawn inside the IDE's window: a [`MapCallback`] drawn from
/// the [`GameRenderer`] in egui's callback resources.
#[derive(Clone)]
pub struct GameCallback(pub MapCallback);

impl CallbackTrait for GameCallback {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(renderer) = resources.get_mut::<GameRenderer>() {
            self.0.set(&mut renderer.0, device, queue);
        }
        Vec::new()
    }

    fn paint(
        &self,
        info: epaint::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<GameRenderer>() {
            renderer.0.draw_in(&info, pass, &self.0.view);
        }
    }
}

/// The map editor's renderer (P7-13), kept in egui's callback resources beside the map view's
/// [`MapRenderer`], so the editor's 3D view and a BSP open in the map view each keep their own.
pub struct EditorRenderer(pub MapRenderer);

/// One frame of the map editor's 3D view: the world alone, drawn from the [`EditorRenderer`]
/// in egui's callback resources under the editor's own lines.
#[derive(Clone)]
pub struct EditorCallback {
    /// What it is drawn with.
    pub view: View,
}

impl CallbackTrait for EditorCallback {
    fn prepare(
        &self,
        _device: &Device,
        queue: &Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(EditorRenderer(renderer)) = resources.get_mut::<EditorRenderer>() {
            renderer.set_view(queue, &self.view);
        }
        Vec::new()
    }

    fn paint(
        &self,
        info: epaint::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(EditorRenderer(renderer)) = resources.get::<EditorRenderer>() {
            renderer.draw_in(&info, pass, &self.view);
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a viewport's pixels, far below f32's exact range"
)]
const fn f32_of_i32(value: i32) -> f32 {
    value as f32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a viewport's pixels, far below f32's exact range"
)]
const fn f32_of_i64(value: i64) -> f32 {
    value as f32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a skybox face's pixels, far below f32's exact range"
)]
const fn f32_of_u32(value: u32) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        reason = "test code: a failed unwrap or index is a failed test; the image's pixels are small, exact numbers"
    )]

    use std::sync::Arc;

    use qs_units::Vec3;

    use egui_wgpu::wgpu;
    use egui_wgpu::wgpu::naga::front::wgsl;
    use egui_wgpu::wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

    use qs_bsp::{SURF_DRAWSKY, SURF_DRAWTURB};

    use super::{
        ALIAS_VERTEX_BYTES, AliasDraw, Assets, DEPTH_COMPARE, EntityPass, Filtered, FlatBlend,
        FlatDraw, FlatFrame, FlatVertex, Fog, MapCallback, MapRenderer, ModelDepth, ModelFrame,
        ModelPlacement, PLAYER_SKINS, Pass, Rows, SecondView, SpriteDraw, SpriteFrame, SpritePass,
        TextureUpload, View, ZFIX_BIAS, alias_bytes, depth_stencil, grown, model_bytes,
    };
    use crate::alias::AliasVertex;
    use crate::camera::Camera;
    use crate::hexen2::SkinBlend;
    use crate::look::Look;
    use crate::mesh::tests::{MapSpec, bsp, palette, samples};
    use crate::mesh::{Image, LightmapPatch, Liquids, LitWater, MeshBuilder, Placement};
    use crate::particles::{ParticleFrame, ParticleVertex};
    use crate::picture::tests::{TgaSpec, solid, tga};
    use crate::skybox::Skybox;
    use crate::sprite::SpriteVertex;
    use crate::surfaces::{Anisotropy, AnisotropyChange, Surfaces, TextureMode};
    use crate::{LightStyles, MapMesh, StyleLerp};
    use egui_wgpu::CallbackTrait as _;

    const FORMATS: (wgpu::TextureFormat, wgpu::TextureFormat) = (
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Depth32Float,
    );

    /// A headless device, and a renderer of the test map on it, lit by 50 as the lightmap
    /// tests read it.
    fn renderer() -> (egui_wgpu::RenderState, MapRenderer, MapMesh) {
        renderer_of(&MapSpec::default(), &[50], &Assets::default())
    }

    /// A headless device, and a renderer of the test map `spec` lit by `lighting` on it, with
    /// `assets`.
    fn renderer_of(
        spec: &MapSpec,
        lighting: &[u8],
        assets: &Assets<'_>,
    ) -> (egui_wgpu::RenderState, MapRenderer, MapMesh) {
        let state = egui_kittest::wgpu::create_render_state(
            egui_kittest::wgpu::default_wgpu_setup(),
            egui_wgpu::RendererOptions::default(),
        );
        let lighting = samples(lighting);
        let mesh = MapMesh::build(&bsp(spec, &lighting), &palette(), Look::GlQuake).unwrap();
        let renderer = MapRenderer::new(&state.device, &state.queue, FORMATS, &mesh, assets);
        (state, renderer, mesh)
    }

    /// The test face wound so its front, which GLQuake culls (REND-1.10), is below: seen
    /// from above.
    fn seen_from_above() -> MapSpec {
        MapSpec {
            surfedges: vec![-4, -3, -2, -1],
            ..MapSpec::default()
        }
    }

    /// The renderer of the test map at full light, seen from above, for the offscreen images.
    fn bright() -> (egui_wgpu::RenderState, MapRenderer, MapMesh) {
        renderer_of(&seen_from_above(), &[255], &Assets::default())
    }

    /// The side of the offscreen image: 64 pixels, whose rows are 256 bytes, the copy
    /// alignment.
    const SIDE: u32 = 64;

    /// A view from 40 above the test face's middle looking straight down, so the face fills
    /// the middle of the image: the pixel at (32, 32) is the face's (32, 16).
    fn looking_down() -> View {
        View::new(
            Camera::clip_from_view(Vec3::new(32.0, 16.0, 40.0), [90.0, 0.0, 0.0], 90.0, 1.0),
            Vec3::new(32.0, 16.0, 40.0),
            0.0,
        )
    }

    /// A frame with nothing but the world, looking down at it.
    fn frame() -> MapCallback {
        MapCallback {
            view: looking_down(),
            models: ModelFrame::default(),
            weapon: ModelFrame::default(),
            sprites: SpriteFrame::default(),
            particles: ParticleFrame::default(),
            flat: FlatFrame::default(),
            placements: Vec::new(),
            lightmap: Vec::new(),
            player_skins: Vec::new(),
            second: None,
            painted: Arc::default(),
        }
    }

    /// Draws `callback` offscreen over `clear` and returns the image's pixels, four bytes
    /// each, row by row.
    fn render(
        state: &egui_wgpu::RenderState,
        renderer: MapRenderer,
        callback: &MapCallback,
        clear: wgpu::Color,
    ) -> Vec<u8> {
        let mut resources = egui_wgpu::CallbackResources::default();
        resources.insert(renderer);
        let texture = |format, usage| {
            state.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let colour = texture(
            FORMATS.0,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let depth = texture(FORMATS.1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let colour_view = colour.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mut encoder = state.device.create_command_encoder(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [SIDE, SIDE],
            pixels_per_point: 1.0,
        };
        callback.prepare(
            &state.device,
            &state.queue,
            &screen,
            &mut encoder,
            &mut resources,
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let renderer = resources.get::<MapRenderer>().unwrap();
            let side = f32::from(u16::try_from(SIDE).unwrap());
            renderer.draw(
                &mut pass,
                callback.view.time,
                Some([0.0, 0.0, side, side]),
                callback.view.rect,
            );
        }
        let bytes = u64::from(SIDE) * u64::from(SIDE) * 4;
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            colour.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE * 4),
                    rows_per_image: Some(SIDE),
                },
            },
            colour.size(),
        );
        state.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        state
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        buffer.slice(..).get_mapped_range().unwrap().to_vec()
    }

    /// The pixel at `(x, y)` of an image `render` returned.
    fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 4] {
        let at = usize::try_from((y * SIDE + x) * 4).unwrap();
        image[at..at + 4].try_into().unwrap()
    }

    /// Whether each channel of `a` is within `by` of `b`'s.
    fn near(a: [u8; 4], b: [u8; 4], by: u8) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= by)
    }

    const BLACK: wgpu::Color = wgpu::Color::BLACK;
    /// The test face's colour: texture index 7 through the test palette, full bright.
    const FACE: [u8; 4] = [7, 14, 21, 255];

    /// `v` as a byte, rounded.
    fn byte(v: f32) -> u8 {
        u8::try_from(v.round() as i32).unwrap()
    }

    // spec REND-1.7: the face is drawn where the view sees it, its texture times its light
    #[test]
    fn the_world_is_drawn_where_the_view_sees_it() {
        let (state, renderer, _) = bright();
        let image = render(&state, renderer, &frame(), BLACK);
        assert_eq!(pixel(&image, 32, 32), FACE);
        // The view spans x -8 to 72 and y -24 to 56: the face's corner (0, 0) is 8 units from
        // the view's left edge and 24 from its top, 6 and 19 pixels; beyond it is the clear.
        assert_eq!(pixel(&image, 2, 2), [0, 0, 0, 255]);
    }

    // spec REND-13.26: the world shader discards a texel whose alpha is below 0.666, which
    // only a fence texture's 255 is
    #[test]
    fn a_fence_texture_is_alpha_tested() {
        let drawn = |pixel_index: u8| {
            let state = egui_kittest::wgpu::create_render_state(
                egui_kittest::wgpu::default_wgpu_setup(),
                egui_wgpu::RendererOptions::default(),
            );
            let lighting = samples(&[255]);
            let mut map = bsp(&seen_from_above(), &lighting);
            let pixels = vec![pixel_index; 256];
            if let Some(Some(texture)) = map.textures.first_mut() {
                texture.name = b"{grate".to_vec();
                texture.pixels = Box::leak(pixels.into_boxed_slice());
            }
            let mesh = MapMesh::build(&map, &palette(), Look::QuakeSpasm).unwrap();
            let renderer = MapRenderer::new(
                &state.device,
                &state.queue,
                FORMATS,
                &mesh,
                &Assets::default(),
            );
            let image = render(&state, renderer, &frame(), BLACK);
            pixel(&image, 32, 32)
        };
        assert_eq!(drawn(255), [0, 0, 0, 255], "the clear colour");
        assert_ne!(drawn(7), [0, 0, 0, 255]);
        let module = wgsl::parse_str(SHADER).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        assert!(SHADER.contains("if colour.a < FENCE_ALPHA_TEST {"));
    }

    // spec VIEW-6.9: with two views the first is drawn on the even rows and the second, with
    // its own sprites and particles, on the odd rows
    #[test]
    fn two_views_take_alternate_rows() {
        let eye = Vec3::new(32.0, 16.0, 40.0);
        let looking_up = View::new(
            Camera::clip_from_view(eye, [-90.0, 0.0, 0.0], 90.0, 1.0),
            eye,
            0.0,
        );
        let stereo = |first: View, second: View| {
            let (state, renderer, _) = bright();
            let mut callback = MapCallback {
                view: View {
                    rows: Rows::Even,
                    ..first
                },
                ..frame()
            };
            callback.second = Some(SecondView {
                view: View {
                    rows: Rows::Odd,
                    ..second
                },
                sprites: SpriteFrame::default(),
                particles: Vec::new(),
            });
            render(&state, renderer, &callback, BLACK)
        };
        let clear = [0, 0, 0, 255];
        let image = stereo(looking_down(), looking_up);
        for y in 30..34 {
            let expected = if y % 2 == 0 { FACE } else { clear };
            assert_eq!(pixel(&image, 32, y), expected, "row {y}");
        }
        let image = stereo(looking_up, looking_down());
        for y in 30..34 {
            let expected = if y % 2 == 0 { clear } else { FACE };
            assert_eq!(pixel(&image, 32, y), expected, "row {y}");
        }
        // The second view's particles are its own, on its rows.
        let (state, renderer, _) = bright();
        let mut callback = MapCallback {
            view: View {
                rows: Rows::Even,
                ..looking_down()
            },
            ..frame()
        };
        let corner = |x: f32, y: f32| ParticleVertex {
            position: [x, y, 20.0],
            texture: [0.1875, 0.1875],
            color: [0.0, 1.0, 0.0, 1.0],
        };
        callback.second = Some(SecondView {
            view: View {
                rows: Rows::Odd,
                ..looking_down()
            },
            sprites: SpriteFrame::default(),
            particles: vec![
                corner(-50.0, -50.0),
                corner(200.0, -50.0),
                corner(-50.0, 200.0),
            ],
        });
        let image = render(&state, renderer, &callback, BLACK);
        assert_eq!(pixel(&image, 32, 32), FACE, "the first view's row");
        assert_eq!(
            pixel(&image, 32, 33),
            [0, 255, 0, 255],
            "the second's particle"
        );
        // One view draws every row.
        let (state, renderer, _) = bright();
        let image = render(&state, renderer, &frame(), BLACK);
        assert_eq!(pixel(&image, 32, 33), FACE);
    }

    // spec REND-13.14: each fragment is multiplied by the contrast, held to the frame's 0 to 1
    // first, then raised to the gamma; at 1 and 1 it is left as it is
    #[test]
    fn contrast_and_gamma_correct_each_fragment() {
        let corrected = |contrast: f32, gamma: f32| {
            let (state, renderer, _) = bright();
            let mut callback = frame();
            callback.view.contrast = contrast;
            callback.view.gamma = gamma;
            pixel(&render(&state, renderer, &callback, BLACK), 32, 32)
        };
        assert_eq!(corrected(1.0, 1.0), FACE);
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1);
        let doubled = corrected(2.0, 1.0);
        assert!(near(doubled, [14, 28, 42, 255]), "{doubled:?}");
        // Gamma 0.5 of 21/255 is sqrt(21/255) of 255, 73.
        let raised = corrected(1.0, 0.5);
        assert!(near(raised, [42, 60, 73, 255]), "{raised:?}");
    }

    // spec REND-1.16: a model's uniform is its matrix and then its depth bias, 1/1024 behind
    // or 0 as drawn
    #[test]
    fn a_models_uniform_carries_its_depth_bias() {
        let bias = |depth| {
            let bytes = model_bytes(&[ModelPlacement {
                depth,
                ..ModelPlacement::WORLD
            }]);
            f32::from_ne_bytes(bytes[64..68].try_into().unwrap())
        };
        assert_eq!(ZFIX_BIAS.to_bits(), (1.0_f32 / 1024.0).to_bits());
        assert_eq!(bias(ModelDepth::Behind).to_bits(), ZFIX_BIAS.to_bits());
        assert_eq!(bias(ModelDepth::AsDrawn).to_bits(), 0.0_f32.to_bits());
        let bytes = model_bytes(&[ModelPlacement::WORLD]);
        assert_eq!(f32::from_ne_bytes(bytes[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_ne_bytes(bytes[60..64].try_into().unwrap()), 1.0);
        // spec H2-22.14: then the given light, or below 0 for the lightmaps.
        let light = |light| {
            let bytes = model_bytes(&[ModelPlacement {
                light,
                ..ModelPlacement::WORLD
            }]);
            f32::from_ne_bytes(bytes[76..80].try_into().unwrap())
        };
        assert_eq!(light(Some(0.5)), 0.5);
        assert_eq!(light(Some(0.0)), 0.0);
        assert!(light(None) < 0.0);
    }

    // spec REND-1.16: of a brush entity's face flush with the world's, the entity's is seen as
    // GLQuake draws it (REND-1.11) and the world's with Ironwail's z-fix
    #[test]
    fn the_zfix_draws_a_flush_entity_behind_the_world() {
        let state = egui_kittest::wgpu::create_render_state(
            egui_kittest::wgpu::default_wgpu_setup(),
            egui_wgpu::RendererOptions::default(),
        );
        let (bright, dim) = (samples(&[255]), samples(&[50]));
        let palette = palette();
        let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
        builder
            .add(&bsp(&seen_from_above(), &bright), &[Placement::WORLD])
            .unwrap();
        builder
            .add(&bsp(&seen_from_above(), &dim), &[Placement::WORLD])
            .unwrap();
        let mesh = builder.finish();
        let seen = |depth| {
            let renderer = MapRenderer::new(
                &state.device,
                &state.queue,
                FORMATS,
                &mesh,
                &Assets::default(),
            );
            let callback = MapCallback {
                placements: vec![
                    Some(ModelPlacement::WORLD),
                    Some(ModelPlacement {
                        depth,
                        ..ModelPlacement::WORLD
                    }),
                ],
                ..frame()
            };
            pixel(&render(&state, renderer, &callback, BLACK), 32, 32)
        };
        assert_eq!(seen(ModelDepth::Behind), FACE, "the world's, at full light");
        assert_ne!(seen(ModelDepth::AsDrawn), FACE, "the entity's, dimmer");
    }

    // spec REND-14.2: a brush entity with an alpha below 1 is blended over what is behind it,
    // after the opaque world; its water takes its alpha in place of the water's
    #[test]
    fn a_brush_entity_is_blended_by_its_alpha() {
        let state = egui_kittest::wgpu::create_render_state(
            egui_kittest::wgpu::default_wgpu_setup(),
            egui_wgpu::RendererOptions::default(),
        );
        let palette = palette();
        let seen = |spec: &MapSpec, alpha: Option<f32>| {
            let lighting = samples(&[255]);
            let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
            builder
                .add(&bsp(spec, &lighting), &[Placement::WORLD, Placement::WORLD])
                .unwrap();
            let mesh = builder.finish();
            let renderer = MapRenderer::new(
                &state.device,
                &state.queue,
                FORMATS,
                &mesh,
                &Assets::default(),
            );
            let callback = MapCallback {
                placements: vec![
                    None,
                    Some(ModelPlacement {
                        alpha,
                        ..ModelPlacement::WORLD
                    }),
                ],
                ..frame()
            };
            pixel(&render(&state, renderer, &callback, BLACK), 32, 32)
        };
        let lit = seen_from_above();
        assert_eq!(seen(&lit, None), FACE);
        assert!(
            near(seen(&lit, Some(0.5)), [4, 7, 11, 255], 1),
            "{:?}",
            seen(&lit, Some(0.5))
        );
        let water = MapSpec {
            flags: SURF_DRAWTURB | qs_bsp::SURF_DRAWTILED,
            ..seen_from_above()
        };
        assert_eq!(seen(&water, None), FACE, "the water's alpha, 1");
        assert!(
            near(seen(&water, Some(0.5)), [4, 7, 11, 255], 1),
            "{:?}",
            seen(&water, Some(0.5))
        );
    }

    // spec H2-22.14: a Hexen II brush entity's given light takes its lightmap's place, the
    // texture times it, whatever the lightmap holds
    #[test]
    fn a_given_light_replaces_the_lightmap() {
        let state = egui_kittest::wgpu::create_render_state(
            egui_kittest::wgpu::default_wgpu_setup(),
            egui_wgpu::RendererOptions::default(),
        );
        let palette = palette();
        let seen = |sample: u8, light: Option<f32>| {
            let lighting = samples(&[sample]);
            let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
            builder
                .add(
                    &bsp(&seen_from_above(), &lighting),
                    &[Placement::WORLD, Placement::WORLD],
                )
                .unwrap();
            let mesh = builder.finish();
            let renderer = MapRenderer::new(
                &state.device,
                &state.queue,
                FORMATS,
                &mesh,
                &Assets::default(),
            );
            let callback = MapCallback {
                placements: vec![
                    None,
                    Some(ModelPlacement {
                        light,
                        ..ModelPlacement::WORLD
                    }),
                ],
                ..frame()
            };
            pixel(&render(&state, renderer, &callback, BLACK), 32, 32)
        };
        let dark = seen(0, None);
        let full = seen(0, Some(1.0));
        assert_ne!(dark, full);
        assert_eq!(seen(255, Some(1.0)), full);
        assert_eq!(seen(255, Some(0.0)), seen(0, Some(0.0)));
        let half = seen(0, Some(0.5));
        assert!(half[2] > dark[2] && half[2] < full[2], "{half:?} {full:?}");
    }

    // spec REND-2.7: lit water is drawn darkened by its lightmap, and at its texture's colour
    // with r_litwater 0
    #[test]
    fn lit_water_is_darkened_by_its_lightmap() {
        let state = egui_kittest::wgpu::create_render_state(
            egui_kittest::wgpu::default_wgpu_setup(),
            egui_wgpu::RendererOptions::default(),
        );
        let lighting = samples(&[51]);
        let water = MapSpec {
            flags: SURF_DRAWTURB,
            ..seen_from_above()
        };
        let palette = palette();
        let seen = |lit| {
            let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
            builder
                .add(&bsp(&water, &lighting), &[Placement::WORLD])
                .unwrap();
            let mesh = builder.finish();
            let renderer = MapRenderer::new(
                &state.device,
                &state.queue,
                FORMATS,
                &mesh,
                &Assets::default(),
            );
            let mut callback = frame();
            callback.view.water = lit;
            pixel(&render(&state, renderer, &callback, BLACK), 32, 32)
        };
        assert_eq!(seen(LitWater::Unlit), FACE);
        // The sample 51 at style 256 is the texel `51*256 >> 7`, 102, two fifths (REND-1.13).
        assert!(
            near(seen(LitWater::Lit), [3, 6, 8, 255], 1),
            "{:?}",
            seen(LitWater::Lit)
        );
    }

    // spec REND-4.13: a player skin is uploaded when its key is not the one its slot holds;
    // a slot past the renderer's is ignored
    // spec QW-25.6: a QuakeWorld texture's new upload is uploaded again
    #[test]
    fn player_skins_are_uploaded_when_their_key_changes() {
        let (state, mut renderer, _) = renderer();
        let image = std::sync::Arc::new(Image {
            width: 1,
            height: 1,
            rgba: vec![9; 4],
        });
        let skin = |slot, colors| super::PlayerSkin {
            slot: super::PlayerSlot::new(slot),
            key: super::SkinKey {
                model: 1,
                skin: 0,
                colors,
                upload: None,
                glow: None,
                class: None,
            },
            image: image.clone(),
            levels: super::SkinLevels::Mipmapped,
        };
        assert_eq!(renderer.player_keys[3], None);
        renderer.set_player_skin(&state.device, &state.queue, &skin(3, 0x40));
        assert_eq!(renderer.player_keys[3].map(|k| k.colors), Some(0x40));
        renderer.set_player_skin(&state.device, &state.queue, &skin(3, 0x50));
        assert_eq!(renderer.player_keys[3].map(|k| k.colors), Some(0x50));
        renderer.set_player_skin(&state.device, &state.queue, &skin(PLAYER_SKINS, 0x40));
        assert!(renderer.player_keys.iter().filter(|k| k.is_some()).count() == 1);
        let mut texture = skin(3, 0x50);
        texture.key.upload = Some(TextureUpload::new(7));
        texture.levels = super::SkinLevels::Single;
        renderer.set_player_skin(&state.device, &state.queue, &texture);
        assert_eq!(
            renderer.player_keys[3].and_then(|k| k.upload),
            Some(TextureUpload::new(7))
        );
        // REND-13.23: another skin's glow is bound again.
        let mut glowing = skin(3, 0x50);
        glowing.key.glow = Some(0);
        renderer.set_player_skin(&state.device, &state.queue, &glowing);
        assert_eq!(renderer.player_keys[3].and_then(|k| k.glow), Some(0));
    }

    /// The colour of each quadrant of the test skybox's `dn` face, left to right, top to
    /// bottom.
    const QUADRANTS: [[u8; 4]; 4] = [
        [200, 0, 0, 255],
        [0, 200, 0, 255],
        [0, 0, 200, 255],
        [200, 200, 0, 255],
    ];

    /// A skybox whose faces are each one grey, `rt` 10, `bk` 20, `lf` 30, `ft` 40 and `up` 50,
    /// but `dn`, 64 by 64 in [`QUADRANTS`].
    fn skybox() -> Skybox {
        let mut dn = Vec::new();
        for y in 0..64 {
            for x in 0..64 {
                dn.extend(QUADRANTS[usize::from(y >= 32) * 2 + usize::from(x >= 32)]);
            }
        }
        let read = move |name: &str| match name {
            "gfx/env/tdn.tga" => Some(tga(&TgaSpec {
                width: 64,
                height: 64,
                rgba: dn.clone(),
                top_down: true,
            })),
            _ => {
                let side = ["rt", "bk", "lf", "ft", "up"]
                    .iter()
                    .position(|side| name == format!("gfx/env/t{side}.tga"))?;
                let grey = u8::try_from(side + 1).unwrap() * 10;
                Some(solid([64, 64], [grey, grey, grey, 255]))
            }
        };
        Skybox::load("t", &read).unwrap()
    }

    /// The test face as sky, seen from above, drawn with `skybox`'s faces.
    fn sky_frame(skybox: &Skybox, view: View) -> Vec<u8> {
        let spec = MapSpec {
            flags: SURF_DRAWSKY,
            ..seen_from_above()
        };
        let assets = Assets {
            skybox: Some(skybox),
            ..Assets::default()
        };
        let (state, renderer, _) = renderer_of(&spec, &[255], &assets);
        let callback = MapCallback { view, ..frame() };
        render(&state, renderer, &callback, BLACK)
    }

    // spec REND-8.3: looking down, the sky face shows the `dn` face, its `vec_to_st` s from
    // -y and t from x. The view's up is +x and its right -y (`AngleVectors` at pitch 90), 1.25
    // units a pixel at 40 below: pixel (20, 25) is world (40.75, 31), s -0.375 and t 0.22, the
    // top left quadrant; pixel (44, 40) is (22, 1), s 0.375 and t -0.25, the bottom right
    #[test]
    fn the_sky_shows_the_skybox_face_it_looks_through() {
        let image = sky_frame(&skybox(), looking_down());
        assert_eq!(pixel(&image, 20, 25), QUADRANTS[0]);
        assert_eq!(pixel(&image, 44, 40), QUADRANTS[3]);
        assert_eq!(pixel(&image, 2, 2), [0, 0, 0, 255], "no sky face there");
    }

    // spec REND-8.3: the face is the direction's largest axis, through `skytexorder`: +x `rt`,
    // -x `lf`, +y `bk`, -y `ft`; each view looks at the sky face's middle from 60 away and
    // 40 above, so the horizontal axis is the largest
    #[test]
    fn each_direction_shows_its_skybox_face() {
        let skybox = skybox();
        for ([dx, dy], yaw, grey) in [
            ([-1.0, 0.0], 0.0, 10),
            ([1.0, 0.0], 180.0, 30),
            ([0.0, -1.0], 90.0, 20),
            ([0.0, 1.0], 270.0, 40),
        ] {
            let eye = Vec3::new(32.0 + 60.0 * dx, 16.0 + 60.0 * dy, 40.0);
            let pitch = (40.0_f32 / 60.0).atan().to_degrees();
            let view = View::new(
                Camera::clip_from_view(eye, [pitch, yaw, 0.0], 90.0, 1.0),
                eye,
                0.0,
            );
            let image = sky_frame(&skybox, view);
            assert_eq!(pixel(&image, 32, 32), [grey, grey, grey, 255], "yaw {yaw}");
        }
    }

    // spec REND-8.1: with fog, `skyfog` of the fog's colour over the skybox; 1 is all fog
    #[test]
    fn the_fog_covers_the_skybox_by_its_share() {
        let skybox = skybox();
        let fogged = |skyfog: f32| {
            let mut view = looking_down();
            view.fog = Fog {
                color: [1.0, 1.0, 1.0],
                density: 0.001,
            };
            view.skyfog = skyfog;
            pixel(&sky_frame(&skybox, view), 20, 25)
        };
        assert_eq!(fogged(0.0), QUADRANTS[0]);
        assert!(
            near(fogged(0.5), [227, 128, 128, 255], 1),
            "{:?}",
            fogged(0.5)
        );
        assert_eq!(fogged(1.0), [255, 255, 255, 255]);
    }

    // spec REND-10.4: a fragment's colour is mixed toward the fog colour by
    // `1 - exp (-((density / 64) * z)^2)` of its distance from the eye
    #[test]
    fn fog_mixes_the_face_toward_the_fog_colour_by_distance() {
        let fogged = |density: f32| {
            let (state, renderer, _) = bright();
            let mut callback = frame();
            callback.view.fog = Fog {
                color: [0.3, 0.6, 0.9],
                density,
            };
            let image = render(&state, renderer, &callback, BLACK);
            pixel(&image, 32, 32)
        };
        assert_eq!(fogged(0.0), FACE);
        // Density 64 at 40 units: `1 - exp (-1600)`, all fog.
        let all = fogged(64.0);
        assert!(near(all, [77, 153, 230, 255], 1), "{all:?}");
        // Density 1 at 40 units: `1 - exp (-(40/64)^2)` = 0.323 of the way.
        let mixed = fogged(1.0);
        let mix = 1.0 - (-(40.0_f32 / 64.0).powi(2)).exp();
        let expect = |face: f32, fog: f32| byte(face + (fog - face) * mix);
        let want = [
            expect(7.0, 76.5),
            expect(14.0, 153.0),
            expect(21.0, 229.5),
            255,
        ];
        assert!(near(mixed, want, 2), "{mixed:?} vs {want:?}");
    }

    // spec REND-9.1: water is blended over the scene with the water alpha, 1 by default
    #[test]
    fn water_blends_by_the_water_alpha() {
        let water = |alpha: f32| {
            let spec = MapSpec {
                flags: SURF_DRAWTURB,
                ..seen_from_above()
            };
            let (state, renderer, _) = renderer_of(&spec, &[255], &Assets::default());
            let mut callback = frame();
            callback.view.water_alpha = alpha;
            let image = render(&state, renderer, &callback, wgpu::Color::WHITE);
            pixel(&image, 32, 32)
        };
        // Turbulent water samples its texture at warped coordinates: the one texel colour.
        assert_eq!(water(1.0), FACE);
        let half = water(0.5);
        assert!(near(half, [131, 134, 138, 255], 2), "{half:?}");
    }

    // spec H2-22.14: a Hexen II liquid not marked translucent is drawn at its full alpha
    // whatever the water alpha, one marked blended at it
    #[test]
    fn hexen2_liquids_blend_by_their_name() {
        let water = |name: &'static [u8]| {
            let spec = MapSpec {
                flags: SURF_DRAWTURB,
                name,
                ..seen_from_above()
            };
            let lighting = samples(&[255]);
            let palette = palette();
            let mut builder =
                MeshBuilder::new(&palette, Look::GlQuake).with_liquids(Liquids::Hexen2);
            builder
                .add(&bsp(&spec, &lighting), &[Placement::WORLD])
                .unwrap();
            let mesh = builder.finish();
            let state = egui_kittest::wgpu::create_render_state(
                egui_kittest::wgpu::default_wgpu_setup(),
                egui_wgpu::RendererOptions::default(),
            );
            let renderer = MapRenderer::new(
                &state.device,
                &state.queue,
                FORMATS,
                &mesh,
                &Assets::default(),
            );
            let mut callback = frame();
            callback.view.water_alpha = 0.5;
            let image = render(&state, renderer, &callback, wgpu::Color::WHITE);
            pixel(&image, 32, 32)
        };
        assert_eq!(water(b"*lava1"), FACE);
        let half = water(b"*rtex078");
        assert!(near(half, [131, 134, 138, 255], 2), "{half:?}");
    }

    // spec REND-11.2: a sprite's quad is drawn with its frame image, transparent texels cut
    // by the alpha test
    #[test]
    fn sprites_are_alpha_tested() {
        // A 4 by 1 frame: red twice, then transparent twice.
        let frames = [Image {
            width: 4,
            height: 1,
            rgba: vec![255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0],
        }];
        let assets = Assets {
            frames: &frames,
            ..Assets::default()
        };
        let (state, renderer, _) = renderer_of(&seen_from_above(), &[255], &assets);
        let mut callback = frame();
        // A quad 20 above the face, from x 0 to 64 and y 0 to 32, textured along x.
        let corner = |x: f32, y: f32, s: f32, t: f32| SpriteVertex {
            position: [x, y, 20.0],
            texture: [s, t],
            alpha: 1.0,
        };
        let quad = [
            corner(0.0, 0.0, 0.0, 1.0),
            corner(0.0, 32.0, 0.0, 0.0),
            corner(64.0, 32.0, 1.0, 0.0),
            corner(64.0, 0.0, 1.0, 1.0),
        ];
        callback.sprites = SpriteFrame {
            vertices: vec![quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]],
            draws: vec![SpriteDraw {
                image: 0,
                first: 0,
                count: 6,
                pass: SpritePass::Opaque,
            }],
            glows: Vec::new(),
        };
        let out = render(&state, renderer, &callback, BLACK);
        // Looking down with the view's up along +x, x runs up the image: 20 below the eye the
        // view spans 20 units each way, so x 24 is 13 pixels below the middle, at the second
        // red texel's centre, and x 40 is 13 above it, at the first transparent texel's,
        // where the face shows.
        assert_eq!(pixel(&out, 32, 45), [255, 0, 0, 255]);
        assert_eq!(pixel(&out, 32, 19), FACE);
    }

    // spec H2-22.4: a Hexen II sprite is blended by its texels' alpha, uncut, times its
    // vertices' alpha, r_wateralpha for a DRF_TRANSLUCENT one
    #[test]
    fn hexen2_sprites_are_blended() {
        // A 4 by 1 frame: red, red at alpha 0.4 (below Quake's alpha test), then transparent
        // twice.
        let frames = [Image {
            width: 4,
            height: 1,
            rgba: vec![255, 0, 0, 255, 255, 0, 0, 102, 0, 255, 0, 0, 0, 255, 0, 0],
        }];
        let assets = Assets {
            frames: &frames,
            ..Assets::default()
        };
        let draw = |pass: SpritePass, alpha: f32| {
            let (state, renderer, _) = renderer_of(&seen_from_above(), &[255], &assets);
            let mut callback = frame();
            let corner = |x: f32, y: f32, s: f32, t: f32| SpriteVertex {
                position: [x, y, 20.0],
                texture: [s, t],
                alpha,
            };
            let quad = [
                corner(0.0, 0.0, 0.0, 1.0),
                corner(0.0, 32.0, 0.0, 0.0),
                corner(64.0, 32.0, 1.0, 0.0),
                corner(64.0, 0.0, 1.0, 1.0),
            ];
            callback.sprites = SpriteFrame {
                vertices: vec![quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]],
                draws: vec![SpriteDraw {
                    image: 0,
                    first: 0,
                    count: 6,
                    pass,
                }],
                glows: Vec::new(),
            };
            render(&state, renderer, &callback, BLACK)
        };
        // x 24 is the second texel's centre; x 56 the last transparent one's, away from the
        // filtered edge of the others.
        let quake = draw(SpritePass::Opaque, 1.0);
        assert_eq!(pixel(&quake, 32, 45), FACE);
        let blended = draw(SpritePass::Blended, 1.0);
        let second = pixel(&blended, 32, 45);
        assert!(second[0] > FACE[0] && second[1] < FACE[1], "{second:?}");
        assert_eq!(pixel(&blended, 32, 13), FACE);
        let translucent = draw(SpritePass::Blended, 0.5);
        let half = pixel(&translucent, 32, 45);
        assert!(half[0] > FACE[0] && half[0] < second[0], "{half:?}");
        assert_eq!(pixel(&translucent, 32, 13), FACE);
    }

    // spec PART-3.2: a particle's triangle is drawn in its colour through the particle
    // texture, blended
    #[test]
    fn particles_are_drawn_in_their_colour() {
        let (state, renderer, _) = bright();
        let mut callback = frame();
        let corner = |x: f32, y: f32| ParticleVertex {
            position: [x, y, 20.0],
            // Inside the dot: texel (1, 1) of 8.
            texture: [0.1875, 0.1875],
            color: [0.0, 1.0, 0.0, 1.0],
        };
        callback.particles.vertices = vec![
            corner(-50.0, -50.0),
            corner(200.0, -50.0),
            corner(-50.0, 200.0),
        ];
        let out = render(&state, renderer, &callback, BLACK);
        assert_eq!(pixel(&out, 32, 32), [0, 255, 0, 255]);
    }

    // spec H2-22.11: a glow's triangles are added over what is drawn, untextured, writing no
    // depth
    #[test]
    fn hexen2_glows_add_their_colour() {
        let (state, renderer, _) = bright();
        let mut callback = frame();
        let corner = |x: f32, y: f32| crate::GlowVertex {
            position: [x, y, 20.0],
            color: [0.0, 0.5, 0.0],
        };
        let triangle = [
            corner(-50.0, -50.0),
            corner(200.0, -50.0),
            corner(-50.0, 200.0),
        ];
        callback.sprites.glows = triangle.to_vec();
        let once = render(&state, renderer, &callback, BLACK);
        let [r, g, b, _] = pixel(&once, 32, 32);
        assert_eq!((r, b), (FACE[0], FACE[2]));
        assert!((141..=142).contains(&g), "{g}");
        // Two over each other add twice, to the most a channel holds.
        callback.sprites.glows = [triangle, triangle].concat();
        let (state, renderer, _) = bright();
        let twice = render(&state, renderer, &callback, BLACK);
        assert_eq!(pixel(&twice, 32, 32), [FACE[0], 255, FACE[2], 255]);
    }

    // spec REND-4.11: the view model is drawn in the nearest 0.3 of the depth range, so it
    // is seen through a wall an alias model is hidden by
    #[test]
    fn the_view_model_is_drawn_over_the_walls() {
        let skin = [Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        }];
        let assets = Assets {
            skins: &skin,
            skin_splits: &[],
            conchars: None,
            ..Assets::default()
        };
        // A triangle 10 below the face, behind it from the eye.
        let corner = |x: f32, y: f32| AliasVertex {
            position: [x, y, -10.0],
            texture: [0.5, 0.5],
            shade: [1.0; 3],
            alpha: 1.0,
        };
        // Wound as a Quake face is, so the front culled by REND-1.10 is away from the eye.
        let model = ModelFrame {
            vertices: vec![
                corner(-50.0, -50.0),
                corner(-50.0, 200.0),
                corner(200.0, -50.0),
            ],
            draws: vec![AliasDraw {
                skin: 0,
                first: 0,
                count: 3,
                pass: EntityPass::Opaque,
                blend: SkinBlend::Entity,
            }],
        };
        let (state, renderer, _) = renderer_of(&seen_from_above(), &[255], &assets);
        let mut callback = frame();
        callback.models = model.clone();
        let hidden = render(&state, renderer, &callback, BLACK);
        assert_eq!(pixel(&hidden, 32, 32), FACE, "an entity behind the face");
        let (state, renderer, _) = renderer_of(&seen_from_above(), &[255], &assets);
        let mut callback = frame();
        callback.weapon = model;
        let shown = render(&state, renderer, &callback, BLACK);
        assert_eq!(
            pixel(&shown, 32, 32),
            [255, 255, 255, 255],
            "the view model"
        );
    }

    // spec HUD-1.1: the 2D layer is drawn in its own units from the top left over the view,
    // `glOrtho (0, vid.width, vid.height, 0, ...)`
    // spec VIEW-4.6: the view blend is blended over the frame by its alpha
    #[test]
    fn the_flat_layer_covers_the_view_in_screen_units() {
        let (state, renderer, _) = bright();
        let mut callback = frame();
        let corner = |x: f32, y: f32, color| FlatVertex {
            position: [x, y],
            texture: [0.5, 0.5],
            color,
        };
        let red = [1.0, 0.0, 0.0, 1.0];
        let blue = [0.0, 0.0, 1.0, 0.5];
        // A fill over the top-left quarter, and a half blue blend over the whole layer.
        let quad = |w: f32, h: f32, color| {
            [
                corner(0.0, 0.0, color),
                corner(w, 0.0, color),
                corner(w, h, color),
                corner(0.0, 0.0, color),
                corner(w, h, color),
                corner(0.0, h, color),
            ]
        };
        let mut vertices = quad(320.0, 240.0, red).to_vec();
        vertices.extend(quad(640.0, 480.0, blue));
        callback.flat = FlatFrame {
            vertices,
            draws: vec![
                FlatDraw {
                    pic: None,
                    blend: FlatBlend::AlphaTest,
                    first: 0,
                    count: 6,
                },
                FlatDraw {
                    pic: None,
                    blend: FlatBlend::Blended,
                    first: 6,
                    count: 6,
                },
            ],
            on_view: 0,
            net_graph: None,
        };
        let out = render(&state, renderer, &callback, BLACK);
        // Top left: red, then half blue over it.
        let top_left = pixel(&out, 16, 16);
        assert!(near(top_left, [128, 0, 128, 255], 1), "{top_left:?}");
        // Bottom right, off the face: the clear, then half blue.
        let bottom_right = pixel(&out, 60, 60);
        assert!(near(bottom_right, [0, 0, 128, 255], 1), "{bottom_right:?}");
        // Over the face: the face, then half blue.
        let over = pixel(&out, 40, 40);
        assert!(near(over, [4, 7, 138, 255], 2), "{over:?}");
    }

    // spec QW-17.2: the net graph's texture is the texels the frame gives it, written over the
    // picture before the layer is drawn; a frame with none, or with more texels than it
    // holds, leaves it as it was
    #[test]
    fn the_net_graph_texture_is_written_each_frame() {
        let solid = |rgba: [u8; 4]| Image {
            width: 2,
            height: 2,
            rgba: rgba.repeat(4),
        };
        let blue = [solid([0, 0, 255, 255])];
        let assets = Assets {
            pics: &blue,
            net_graph: Some(0),
            ..Assets::default()
        };
        let corner = |x: f32, y: f32| FlatVertex {
            position: [x, y],
            texture: [x / 640.0, y / 480.0],
            color: [1.0; 4],
        };
        let flat = |net_graph| FlatFrame {
            vertices: vec![
                corner(0.0, 0.0),
                corner(640.0, 0.0),
                corner(640.0, 480.0),
                corner(0.0, 0.0),
                corner(640.0, 480.0),
                corner(0.0, 480.0),
            ],
            draws: vec![FlatDraw {
                pic: Some(0),
                blend: FlatBlend::AlphaTest,
                first: 0,
                count: 6,
            }],
            on_view: 0,
            net_graph,
        };
        for (net_graph, expected) in [
            (Some(solid([255, 0, 0, 255])), [255, 0, 0, 255]),
            (None, [0, 0, 255, 255]),
            (
                Some(Image {
                    width: 3,
                    height: 3,
                    rgba: [255, 0, 0, 255].repeat(9),
                }),
                [0, 0, 255, 255],
            ),
        ] {
            let (state, renderer, _) = renderer_of(&seen_from_above(), &[255], &assets);
            let mut callback = frame();
            callback.flat = flat(net_graph.clone());
            let out = render(&state, renderer, &callback, BLACK);
            assert_eq!(pixel(&out, 32, 32), expected, "{net_graph:?}");
        }
    }

    /// The renderer's lightmap texels, read back from the GPU, first row.
    fn lightmap_row(state: &egui_wgpu::RenderState, renderer: &MapRenderer) -> Vec<u8> {
        let size = renderer.lightmap.size();
        let row = u64::from(size.width) * 4;
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: row,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = state.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            renderer.lightmap.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(u32::try_from(row).unwrap()),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d { height: 1, ..size },
        );
        state.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        state
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        buffer.slice(..).get_mapped_range().unwrap().to_vec()
    }

    // spec REND-5.5: a lightmap made again for new styles is written over the one drawn
    #[test]
    fn a_new_lightmap_is_written_over_the_old() {
        let (state, renderer, mut mesh) = renderer();
        assert_eq!(&lightmap_row(&state, &renderer)[4..8], [100, 100, 100, 255]);
        let off = LightStyles::at(|s| (s == 0).then_some(b"a".as_slice()), 0.0, StyleLerp::Off);
        for patch in mesh.relight(&off) {
            renderer.set_lightmap(&state.queue, &patch);
        }
        assert_eq!(&lightmap_row(&state, &renderer)[4..8], [0, 0, 0, 255]);
    }

    // spec REND-5.7: a patch is written where it sits; one reaching past the lightmap's
    // right or bottom edge, or with fewer texels than its size, is not written
    #[test]
    fn only_patches_that_fit_are_written() {
        let (state, renderer, _) = renderer();
        let size = renderer.lightmap.size();
        let patch = |x: u32, y: u32, width: u32, height: u32| LightmapPatch {
            at: [x, y],
            image: Image {
                width,
                height,
                rgba: vec![7; usize::try_from(width * height * 4).unwrap()],
            },
        };
        let before = lightmap_row(&state, &renderer);
        renderer.set_lightmap(&state.queue, &patch(size.width, 0, 1, 1));
        renderer.set_lightmap(&state.queue, &patch(0, 0, size.width + 1, 1));
        renderer.set_lightmap(&state.queue, &patch(0, size.height, 1, 1));
        renderer.set_lightmap(&state.queue, &patch(0, 0, 1, size.height + 1));
        let mut short = patch(0, 0, 2, 1);
        short.image.rgba.truncate(4);
        renderer.set_lightmap(&state.queue, &short);
        assert_eq!(lightmap_row(&state, &renderer), before);
        renderer.set_lightmap(&state.queue, &patch(1, 0, 1, 1));
        let after = lightmap_row(&state, &renderer);
        assert_eq!(after[..4], before[..4]);
        assert_eq!(after[4..8], [7, 7, 7, 7]);
        assert_eq!(after[8..], before[8..]);
    }

    // spec REND-5.5: the paint callback writes the lightmap it carries before drawing
    #[test]
    fn the_callback_writes_its_lightmap() {
        let (state, renderer, mut mesh) = renderer();
        let off = LightStyles::at(|s| (s == 0).then_some(b"a".as_slice()), 0.0, StyleLerp::Off);
        let lightmap = mesh.relight(&off);
        let mut resources = egui_wgpu::CallbackResources::default();
        resources.insert(renderer);
        let callback = MapCallback {
            view: View::new([[0.0; 4]; 4], Vec3::ZERO, 0.0),
            models: ModelFrame::default(),
            weapon: ModelFrame::default(),
            sprites: SpriteFrame::default(),
            particles: ParticleFrame::default(),
            flat: FlatFrame::default(),
            placements: Vec::new(),
            lightmap,
            player_skins: Vec::new(),
            second: None,
            painted: Arc::default(),
        };
        let mut encoder = state.device.create_command_encoder(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [1, 1],
            pixels_per_point: 1.0,
        };
        let commands = callback.prepare(
            &state.device,
            &state.queue,
            &screen,
            &mut encoder,
            &mut resources,
        );
        assert!(commands.is_empty());
        state.queue.submit([encoder.finish()]);
        let renderer = resources.get::<MapRenderer>().unwrap();
        assert_eq!(&lightmap_row(&state, renderer)[4..8], [0, 0, 0, 255]);
    }

    // spec REND-1.11: a fragment at the depth already there passes, GL_LEQUAL
    #[test]
    fn depth_ties_go_to_the_later_surface() {
        assert_eq!(DEPTH_COMPARE, wgpu::CompareFunction::LessEqual);
    }

    // spec REND-14.2: an entity in the alpha pass is culled as an opaque one, blended, and
    // writes no depth
    #[test]
    fn the_alpha_pass_culls_blends_and_keeps_the_depth() {
        let pass = Pass::Translucent;
        assert_eq!(pass.primitive().cull_mode, Some(wgpu::Face::Front));
        assert_eq!(pass.blend(), Some(wgpu::BlendState::ALPHA_BLENDING));
        let depth = depth_stencil(wgpu::TextureFormat::Depth32Float, pass);
        assert_eq!(depth.depth_write_enabled, Some(false));
        assert_eq!(depth.depth_compare, Some(DEPTH_COMPARE));
    }

    // spec REND-1.10: only a face's front is drawn: GL's counter-clockwise front, front culled
    #[test]
    fn faces_are_culled_as_glquake_culls_them() {
        let state = Pass::Opaque.primitive();
        assert_eq!(state.front_face, wgpu::FrontFace::Ccw);
        assert_eq!(state.cull_mode, Some(wgpu::Face::Front));
        assert_eq!(state.topology, wgpu::PrimitiveTopology::TriangleList);
        // `GL_Set2D` turns culling off; sprites and particles face the eye either way.
        for pass in [
            Pass::Flat,
            Pass::Decal,
            Pass::BlendedNoDepthWrite,
            Pass::Inverted,
        ] {
            assert_eq!(pass.primitive().cull_mode, None);
        }
    }
    // spec H2-22.7: EF_SPECIAL_TRANS blends "glBlendFunc_fp (GL_ONE_MINUS_SRC_ALPHA,
    // GL_SRC_ALPHA)", writing depth as Hexen II's translucent alias models do; a skin with its own
    // alpha blends as usual, writing depth too
    #[test]
    fn hexen2s_alias_blends() {
        let inverted = Pass::Inverted.blend().unwrap().color;
        assert_eq!(inverted.src_factor, wgpu::BlendFactor::OneMinusSrcAlpha);
        assert_eq!(inverted.dst_factor, wgpu::BlendFactor::SrcAlpha);
        let format = wgpu::TextureFormat::Depth32Float;
        assert_eq!(
            depth_stencil(format, Pass::Inverted).depth_write_enabled,
            Some(true)
        );
        assert_eq!(
            depth_stencil(format, Pass::Blended).depth_write_enabled,
            Some(true)
        );
    }

    #[test]
    fn alias_vertices_are_nine_floats_in_order() {
        let vertex = AliasVertex {
            position: [1.0, 2.0, 3.0],
            texture: [4.0, 5.0],
            shade: [6.0, 7.0, 8.0],
            alpha: 9.0,
        };
        let bytes = alias_bytes(&[vertex, vertex]);
        assert_eq!(u64::try_from(bytes.len()).unwrap(), 2 * ALIAS_VERTEX_BYTES);
        let floats: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_ne_bytes(*b))
            .take(9)
            .collect();
        assert_eq!(floats, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    }

    #[test]
    fn the_alias_buffer_grows_only_when_it_must() {
        let vertex = ALIAS_VERTEX_BYTES;
        assert_eq!(grown(None, 0, vertex), Some(ALIAS_VERTEX_BYTES));
        assert_eq!(grown(None, 100, vertex), Some(100));
        assert_eq!(grown(Some(100), 100, vertex), None);
        assert_eq!(grown(Some(100), 50, vertex), None);
        assert_eq!(grown(Some(100), 101, vertex), Some(101));
    }

    const SHADER: &str = include_str!("shader.wgsl");

    // spec REND-1.7: the surface is its texture's colour times the lightmap's light, in a
    // shader every backend accepts
    // spec REND-6.4: each channel by the lightmap's own channel
    // spec REND-13.19: the light is multiplied by the look's scale, 2 with overbright
    // spec REND-13.24: the glow is added over the lit texture, then the sum clamped
    #[test]
    fn the_shader_validates_and_darkens_the_texture_by_the_light() {
        let module = wgsl::parse_str(SHADER).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        assert!(SHADER.contains(
            "let light = textureSample(lightmap, lightmap_sampler, input.light).rgb * view.look.x;"
        ));
        assert!(SHADER.contains("clamp(colour.rgb * light + glow, "));
    }

    // spec REND-4.8: an alias model's skin is multiplied by its vertex's shade
    // spec REND-13.24: and its glow added over it
    #[test]
    fn the_shader_modulates_a_skin_by_its_shade() {
        let module = wgsl::parse_str(SHADER).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        assert!(SHADER.contains("clamp(colour.rgb * input.shade + glow, "));
    }

    // spec REND-2.2: water ripples by 8 sin of `t*0.125 + realtime`, over 64
    // spec REND-2.3: the solid layer scrolls at 8 a second in the right half, the alpha layer
    // at 16 in the left half over it
    // spec REND-2.5: both are computed for each pixel
    #[test]
    fn the_shader_moves_water_and_sky() {
        let module = wgsl::parse_str(SHADER).unwrap();
        let entries: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(
            entries,
            [
                "vertex",
                "lit_vertex",
                "fragment",
                "turbulent",
                "liquid",
                "sky",
                "alias_vertex",
                "alias_fragment",
                "alias_texture_fragment",
                "alias_inverted_fragment",
                "sprite_vertex",
                "sprite_fragment",
                "sprite_blended_fragment",
                "particle_vertex",
                "particle_fragment",
                "glow_vertex",
                "glow_fragment",
                "flat_vertex",
                "flat_fragment",
                "blend_fragment"
            ]
        );
        for constant in [
            "const TURB_AMPLITUDE: f32 = 8.0;",
            "const TURB_FREQUENCY: f32 = 0.125;",
            "const TURB_TILE: f32 = 64.0;",
            "const SKY_FLATTEN: f32 = 3.0;",
            "const SKY_RADIUS: f32 = 378.0;",
            "const SKY_TILE: f32 = 128.0;",
            "const SKY_SOLID_SPEED: f32 = 8.0;",
            "const SKY_ALPHA_SPEED: f32 = 16.0;",
            "const SKY_SCROLL_WRAP: f32 = 128.0;",
        ] {
            assert!(SHADER.contains(constant), "{constant}");
        }
        assert!(
            SHADER.contains(
                "(st.x + TURB_AMPLITUDE * sin(st.y * TURB_FREQUENCY + time)) / TURB_TILE"
            )
        );
        assert!(SHADER.contains("mix(solid.rgb, alpha.rgb, alpha.a)"));
        assert!(SHADER.contains("sky_st(flat, time * SKY_SOLID_SPEED)"));
        assert!(SHADER.contains(
            "textureSample(second, surface_sampler, sky_st(flat, time * SKY_ALPHA_SPEED))"
        ));
    }

    /// The anisotropy `value` gives, 1 when it is written back instead, which the filters'
    /// tests then see.
    fn taken(value: f32) -> Anisotropy {
        match Anisotropy::change(value) {
            AnisotropyChange::Take(anisotropy) => anisotropy,
            AnisotropyChange::Write(_) => Anisotropy::default(),
        }
    }

    /// The (mag, min, mip) filters, the most level and the anisotropy of `kind` in `look` with
    /// `surfaces`.
    fn filters(
        surfaces: Surfaces,
        look: Look,
        kind: Filtered,
    ) -> (
        (wgpu::FilterMode, wgpu::FilterMode, wgpu::MipmapFilterMode),
        f32,
        u16,
    ) {
        let d = surfaces.sampler(look, kind, wgpu::AddressMode::Repeat);
        (
            (d.mag_filter, d.min_filter, d.mipmap_filter),
            d.lod_max_clamp,
            d.anisotropy_clamp,
        )
    }

    // spec REND-13.16: QuakeSpasm's world textures blend their two nearest mip levels, linear in
    // each, and take the anisotropy
    // spec REND-3.3: GLQuake's are linear within the nearest mip level, repeating
    #[test]
    fn world_textures_filter_in_the_looks_mode() {
        use egui_wgpu::wgpu::{AddressMode, FilterMode, MipmapFilterMode};
        let four = taken(4.0);
        let quakespasm = Surfaces {
            anisotropy: four,
            ..Look::QuakeSpasm.surfaces()
        };
        assert_eq!(
            filters(quakespasm, Look::QuakeSpasm, Filtered::Mipmapped),
            (
                (
                    FilterMode::Linear,
                    FilterMode::Linear,
                    MipmapFilterMode::Linear
                ),
                32.0,
                4
            )
        );
        let glquake = Look::GlQuake.surfaces();
        assert_eq!(
            filters(glquake, Look::GlQuake, Filtered::Mipmapped),
            (
                (
                    FilterMode::Linear,
                    FilterMode::Linear,
                    MipmapFilterMode::Nearest
                ),
                32.0,
                1
            )
        );
        let world = glquake.sampler(Look::GlQuake, Filtered::Mipmapped, AddressMode::Repeat);
        assert_eq!(
            (world.address_mode_u, world.address_mode_v),
            (AddressMode::Repeat, AddressMode::Repeat)
        );
    }

    // spec REND-13.16: each mode's filters: GL_NEAREST takes the first level alone, nearest;
    // GL_NEAREST_MIPMAP_LINEAR magnifies nearest and blends the levels; the anisotropy is
    // dropped unless every filter is linear
    #[test]
    fn each_texture_mode_sets_its_filters() {
        use egui_wgpu::wgpu::{FilterMode, MipmapFilterMode};
        let at = |mode| Surfaces {
            mode,
            anisotropy: taken(8.0),
            ..Surfaces::default()
        };
        let world = |mode| filters(at(mode), Look::QuakeSpasm, Filtered::Mipmapped);
        let (n, l) = (FilterMode::Nearest, FilterMode::Linear);
        let (mn, ml) = (MipmapFilterMode::Nearest, MipmapFilterMode::Linear);
        assert_eq!(world(TextureMode::Nearest), ((n, n, mn), 0.0, 1));
        assert_eq!(
            world(TextureMode::NearestMipmapNearest),
            ((n, n, mn), 32.0, 1)
        );
        assert_eq!(
            world(TextureMode::NearestMipmapLinear),
            ((n, n, ml), 32.0, 1)
        );
        assert_eq!(world(TextureMode::Linear), ((l, l, mn), 0.0, 1));
        assert_eq!(
            world(TextureMode::LinearMipmapNearest),
            ((l, l, mn), 32.0, 1)
        );
        assert_eq!(
            world(TextureMode::LinearMipmapLinear),
            ((l, l, ml), 32.0, 8)
        );
    }

    // spec REND-13.18: a plain texture is magnified and minified by the mode's magnification
    // filter with no mip levels in both looks; QuakeSpasm's skins are plain and its sky
    // follows the mode, where GLQuake mipmaps its skins and keeps its sky linear; QuakeSpasm's
    // characters are nearest, GLQuake's plain
    #[test]
    fn each_kind_of_texture_filters_as_its_look_says() {
        use egui_wgpu::wgpu::{FilterMode, MipmapFilterMode};
        let (n, l, mn) = (
            FilterMode::Nearest,
            FilterMode::Linear,
            MipmapFilterMode::Nearest,
        );
        let nearest = Surfaces {
            mode: TextureMode::NearestMipmapLinear,
            ..Surfaces::default()
        };
        for look in [Look::QuakeSpasm, Look::GlQuake] {
            assert_eq!(
                filters(nearest, look, Filtered::Plain),
                ((n, n, mn), 0.0, 1)
            );
        }
        assert_eq!(
            filters(nearest, Look::QuakeSpasm, Filtered::Sky),
            ((n, n, mn), 0.0, 1)
        );
        assert_eq!(
            filters(nearest, Look::GlQuake, Filtered::Sky),
            ((l, l, mn), 0.0, 1)
        );
        assert_eq!(
            filters(Surfaces::default(), Look::QuakeSpasm, Filtered::Characters),
            ((n, n, mn), 0.0, 1)
        );
        assert_eq!(
            filters(Surfaces::default(), Look::GlQuake, Filtered::Characters),
            ((l, l, mn), 0.0, 1)
        );
        assert_eq!(Filtered::skin(Look::QuakeSpasm), Filtered::Plain);
        assert_eq!(Filtered::skin(Look::GlQuake), Filtered::Mipmapped);
    }

    // spec H2-28.2: uHexen2 mipmaps a skin, filters the sky's layers linearly and its
    // characters nearest
    #[test]
    fn uhexen2_filters_skins_sky_and_characters() {
        use egui_wgpu::wgpu::{AddressMode, FilterMode, MipmapFilterMode};
        let surfaces = Look::Hexen2.surfaces();
        let filter = |kind| {
            let sampler = surfaces.sampler(Look::Hexen2, kind, AddressMode::Repeat);
            (
                sampler.mag_filter,
                sampler.min_filter,
                sampler.mipmap_filter,
            )
        };
        assert_eq!(Filtered::skin(Look::Hexen2), Filtered::Mipmapped);
        let (l, n) = (FilterMode::Linear, FilterMode::Nearest);
        assert_eq!(filter(Filtered::Sky), (l, l, MipmapFilterMode::Nearest));
        assert_eq!(
            filter(Filtered::Characters),
            (n, n, MipmapFilterMode::Nearest)
        );
        assert_eq!(
            filter(Filtered::Mipmapped),
            (l, l, MipmapFilterMode::Nearest)
        );
    }

    // Every number in the shader's code is a named constant: none is written after the
    // constants but in a comment.
    #[test]
    fn the_shader_names_its_numbers() {
        let code = SHADER.split("struct View").nth(1).unwrap();
        for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
            assert!(
                !line.chars().any(|c| c.is_ascii_digit())
                    || line.contains("@location")
                    || line.contains("@binding")
                    || line.contains("@group")
                    || line.contains("vec2<f32>")
                    || line.contains("vec3<f32>")
                    || line.contains("vec4<f32>")
                    || line.contains("mat4x4<f32>"),
                "a number in: {line}"
            );
        }
    }
}
