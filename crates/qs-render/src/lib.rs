// SPDX-License-Identifier: GPL-3.0-or-later

//! The wgpu renderer (P5-05, MAP-17): a BSP's world surfaces with their textures and
//! lightmaps, as GLQuake draws them (`docs/spec/render.md`), drawn inside egui's render pass
//! through a paint callback, so the map view and the preview host share one renderer
//! (ADR-0003).
//!
//! [`MapMesh::build`] turns a [`qs_bsp::Bsp`] into vertices, indices, textures and a lightmap
//! atlas on the CPU; [`MapRenderer`] uploads it and draws it; [`MapCallback`] draws it from
//! egui; [`Camera`] gives the matrix it is drawn with.
//!
//! Implements `docs/spec/render.md` REND-1 to REND-6.

/// A vector's components.
const AXES: usize = 3;
/// A texel's bytes, red, green, blue and alpha.
const RGBA_BYTES: usize = 4;
/// A colour channel's most, an opaque alpha.
const CHANNEL_MAX: u8 = 255;
/// A colour's channels, red, green and blue.
const RGB: usize = 3;
/// A turn in degrees.
const FULL_TURN: f32 = 360.0;

mod alias;
mod anorm_dots;
mod camera;
mod flat;
mod fonts;
mod gpu;
mod hexen2;
mod images;
pub use hexen2::{
    ClassKey, Facing, GlowSetting, GlowVertex, Glows, ModelGame, SkinBlend, SkinUpload, Stretch,
    Turn,
};
pub use images::{GameFiles, GameImages, Levels, PaintImage};
mod look;
mod material;
mod md5;
mod mesh;
mod offscreen;
mod painter;
mod particles;
mod pick;
mod picture;
mod play;
mod replace;
mod skybox;
mod sprite;
mod styles;
mod surfaces;

pub use alias::{AliasEntity, AliasError, AliasKind, AliasLight, AliasModel, AliasVertex, Shading};
pub use camera::{Camera, Degrees};
pub use flat::{FlatFace, Shade};
pub use gpu::{
    AliasDraw, Assets, EditorCallback, EditorRenderer, EntityPass, FlatBlend, FlatDraw, FlatFrame,
    FlatVertex, Fog, GameCallback, GameRenderer, MapCallback, MapRenderer, ModelDepth, ModelFrame,
    ModelPlacement, PlayerSkin, PlayerSlot, Rows, SecondView, SkinKey, SkinLevels, SpriteDraw,
    SpriteFrame, SpritePass, View, ViewPlace, ViewRect, ViewSetup,
};
pub use look::{CONWIDTH, Canvases, FovAdapt, Look};
pub use material::{
    Alpha, AlphaFrom, AlphaTest, Blend, Channels, ColorFrom, Deform, DepthTest, DepthWrite,
    Dialect, Factor, Filter, Hidden, ImageUse, Images, Kind, Made, Material, MaterialFiles, Moved,
    Pass, PlaceFrom, ReadFile, Setting, Shape, Sort, Source, Usual, Wave, Wrap,
};
pub use md5::Md5Model;
pub use mesh::{
    Animation, Batch, Extras, GAMMA, GlowingColours, Image, LightmapPatch, Lightmaps, Liquid,
    Liquids, LitWater, MapMesh, MeshBuilder, MeshError, ModelIndex, Palette, Placement, Surface,
    TextureIndex, Vertex, frame,
};
pub use offscreen::{GpuHeld, Offscreen, OffscreenError, Pixels};
pub use painter::{
    DrawnView, Layer, Nearer, PaintDraw, PaintFrame, PaintRequest, PaintState, PaintVertex,
    Painter, map_scene,
};
pub use particles::{ParticleFrame, ParticleVertex};
pub use pick::Hit;
pub use picture::PictureFormat;
pub use play::{FogState, ModelLayer, Pics, Play, PlayError, PlayerColors, ReadPixels, Stamps};
pub use replace::TextureFiles;
pub use skybox::{SkyKeys, Skybox};
pub use sprite::{Eye, SpriteEntity, SpriteError, SpriteModel, SpriteVertex};
pub use styles::{LightStyles, MAX_LIGHTSTYLES, StyleLerp};
pub use surfaces::{
    ANISOTROPY, Anisotropy, AnisotropyChange, Fullbrights, ModeChange, Overbright, SurfaceEffect,
    SurfaceSettings, Surfaces, TEXTURE_MODE, TEXTURE_MODE_DEFAULT, TextureMode,
};
