// SPDX-License-Identifier: GPL-3.0-or-later

//! What a game's programs draw, on the GPU (FTEMAT-10.6): a pipeline for each way of mixing, made
//! when it is first needed, and each image kept while something draws it.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use egui_wgpu::wgpu;
use qc_vm::convert::float_to_uint;
use qs_sim::client_program::{Rect, Shape};
use wgpu::{Device, Queue, TextureFormat};

use super::{Grown, upload_levels};
use crate::RGBA_BYTES;
use crate::images::PaintImage;
use crate::material::{AlphaTest, Blend, DepthTest, DepthWrite, Factor, Filter, Hidden, Wrap};
use crate::mesh::Image;
use crate::painter::{Layer, PaintDraw, PaintFrame, PaintState};

/// The bytes of a corner: its place in clip space, its place on the image and its colour.
const VERTEX_BYTES: u64 = 40;

/// Which image it is: where it is in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ImageAddress(usize);

/// How an image is bound: which one, and how it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct BindKey {
    image: ImageAddress,
    filter: Filter,
    wrap: Wrap,
}

impl BindKey {
    fn of(draw: &PaintDraw) -> Self {
        Self {
            image: ImageAddress(Arc::as_ptr(&draw.image).addr()),
            filter: draw.filter,
            wrap: draw.wrap,
        }
    }
}

/// An image on the GPU, for as long as the one it was made of is in use. The weak reference keeps
/// its address from being given to another.
struct Held {
    of: Weak<PaintImage>,
    texture: wgpu::TextureView,
}

/// What the pipelines are made with.
pub(super) struct Making {
    pub(super) shader: wgpu::ShaderModule,
    pub(super) layout: wgpu::PipelineLayout,
    pub(super) textures: wgpu::BindGroupLayout,
    pub(super) format: TextureFormat,
    pub(super) depth: TextureFormat,
}

struct Run {
    draw: PaintDraw,
    key: BindKey,
}

/// What the programs have drawn of the frame.
pub(super) struct Painted {
    making: Making,
    pipelines: HashMap<PaintState, wgpu::RenderPipeline>,
    images: HashMap<ImageAddress, Held>,
    groups: HashMap<BindKey, wgpu::BindGroup>,
    vertices: Grown,
    runs: Vec<Run>,
}

impl Painted {
    pub(super) fn new(making: Making) -> Self {
        Self {
            making,
            pipelines: HashMap::new(),
            images: HashMap::new(),
            groups: HashMap::new(),
            vertices: Grown::new("qs-render painted vertices", VERTEX_BYTES),
            runs: Vec::new(),
        }
    }

    /// Sets what is drawn next.
    pub(super) fn set(&mut self, device: &Device, queue: &Queue, frame: &PaintFrame) {
        self.runs.clear();
        self.images.retain(|_, held| held.of.strong_count() > 0);
        let images = &self.images;
        self.groups.retain(|key, _| images.contains_key(&key.image));
        if frame.draws.is_empty() {
            return;
        }
        let bytes: Vec<u8> = frame
            .vertices
            .iter()
            .flat_map(|vertex| {
                let floats = vertex.clip.into_iter().chain(vertex.texture);
                floats.chain(vertex.color)
            })
            .flat_map(f32::to_ne_bytes)
            .collect();
        self.vertices.write(device, queue, &bytes);
        for draw in &frame.draws {
            self.pipelines
                .entry(draw.state)
                .or_insert_with(|| self.making.pipeline(device, draw.state));
            let key = BindKey::of(draw);
            let held = self.images.entry(key.image).or_insert_with(|| Held {
                of: Arc::downgrade(&draw.image),
                texture: upload(device, queue, &draw.image),
            });
            self.groups
                .entry(key)
                .or_insert_with(|| self.making.bind(device, &held.texture, key));
            self.runs.push(Run {
                draw: draw.clone(),
                key,
            });
        }
    }

    /// Has nothing drawn beside `part` of the viewport `whole`.
    pub(super) fn limit(pass: &mut wgpu::RenderPass<'_>, part: Option<&Rect>, whole: [f32; 4]) {
        let [x, y, width, height] = Rect::pixels(part, whole);
        pass.set_scissor_rect(x, y, width, height);
    }

    /// Draws `layer` in the pass's viewport, which is `whole` in pixels. After it nothing is drawn
    /// beside `part` of that.
    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        whole: [f32; 4],
        (layer, part): (Layer, Option<Rect>),
    ) {
        if let Some(slice) = self.vertices.slice() {
            pass.set_vertex_buffer(0, slice);
        }
        let mut clip = None;
        let runs = self.runs.iter().filter(|run| run.draw.layer == layer);
        for Run { draw, key } in runs {
            let (Some(pipeline), Some(group)) =
                (self.pipelines.get(&draw.state), self.groups.get(key))
            else {
                continue;
            };
            let [_, _, width, height] = Rect::pixels(draw.clip.as_ref(), whole);
            if width == 0 || height == 0 {
                continue;
            }
            if clip != Some(draw.clip) {
                Self::limit(pass, draw.clip.as_ref(), whole);
                clip = Some(draw.clip);
            }
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, group, &[]);
            pass.draw(draw.vertices.clone(), 0..1);
        }
        if clip.is_some() || part.is_some() {
            Self::limit(pass, part.as_ref(), whole);
        }
    }
}

/// The part of a viewport in whole pixels.
trait InPixels {
    /// `GLBE_Scissor`: the pixels of `part`, shares of `whole`, that are in `whole`: the left upper
    /// one, and how many across and down.
    fn pixels(part: Option<&Self>, whole: [f32; 4]) -> [u32; 4];
}

impl InPixels for Rect {
    fn pixels(part: Option<&Self>, whole: [f32; 4]) -> [u32; 4] {
        let [left, top, width, height] = whole;
        let (corner, size) = part.map_or(([0.0; 2], [1.0; 2]), |rect| (rect.corner, rect.size));
        let along = |start: f32, length: f32, from: f32, share: f32| {
            let first = (start + from * length).floor();
            let last = first + (share * length).ceil();
            let [first, last] = [first, last].map(|at| at.clamp(start, start + length));
            let [first, last] = [first, last].map(float_to_uint);
            [first, last.saturating_sub(first)]
        };
        let ([x, y], [across, down]) = (corner, size);
        let [x, across] = along(left, width, x, across);
        let [y, down] = along(top, height, y, down);
        [x, y, across, down]
    }
}

/// `image` on the GPU; one with no pixels is clear.
fn upload(device: &Device, queue: &Queue, image: &PaintImage) -> wgpu::TextureView {
    let has_pixels = image
        .largest()
        .is_some_and(|image| image.width > 0 && image.height > 0);
    if has_pixels {
        return upload_levels(device, queue, &image.levels);
    }
    let clear = Image {
        width: 1,
        height: 1,
        rgba: vec![0; RGBA_BYTES],
    };
    upload_levels(device, queue, &[clear])
}

impl Making {
    fn bind(&self, device: &Device, image: &wgpu::TextureView, key: BindKey) -> wgpu::BindGroup {
        let address = match key.wrap {
            Wrap::Repeat => wgpu::AddressMode::Repeat,
            Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
        };
        let (filter, between) = match key.filter {
            Filter::Usual | Filter::Linear => {
                (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear)
            }
            Filter::Nearest => (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest),
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("qs-render painted"),
            address_mode_u: address,
            address_mode_v: address,
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: between,
            ..wgpu::SamplerDescriptor::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qs-render painted image"),
            layout: &self.textures,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(image),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(image),
                },
            ],
        })
    }

    fn pipeline(&self, device: &Device, state: PaintState) -> wgpu::RenderPipeline {
        let vertex = wgpu::VertexBufferLayout {
            array_stride: VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x4],
        };
        let entry = match state.test {
            AlphaTest::All => "painted_fragment",
            AlphaTest::Above0 => "painted_above_0_fragment",
            AlphaTest::Below128 => "painted_below_128_fragment",
            AlphaTest::From128 => "painted_from_128_fragment",
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qs-render painted"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("painted_vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(vertex)],
            },
            primitive: state.primitive(),
            depth_stencil: Some(state.depth_stencil(self.depth)),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: state.blend.map(Blend::on_gpu),
                    write_mask: state.write_mask(),
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

impl PaintState {
    fn primitive(self) -> wgpu::PrimitiveState {
        wgpu::PrimitiveState {
            topology: match self.shape {
                Shape::Triangles => wgpu::PrimitiveTopology::TriangleList,
                Shape::Lines => wgpu::PrimitiveTopology::LineList,
            },
            cull_mode: match self.hidden {
                // Quake's triangles go round clockwise as they are seen.
                Hidden::Back => Some(wgpu::Face::Front),
                Hidden::Front => Some(wgpu::Face::Back),
                Hidden::Neither => None,
            },
            ..wgpu::PrimitiveState::default()
        }
    }

    fn depth_stencil(self, format: TextureFormat) -> wgpu::DepthStencilState {
        wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(match self.write {
                DepthWrite::Leaves => false,
                DepthWrite::Writes => true,
            }),
            depth_compare: Some(match self.depth {
                DepthTest::AsCloseOrCloser => wgpu::CompareFunction::LessEqual,
                DepthTest::Equal => wgpu::CompareFunction::Equal,
                DepthTest::Closer => wgpu::CompareFunction::Less,
                DepthTest::Further => wgpu::CompareFunction::Greater,
                DepthTest::Always => wgpu::CompareFunction::Always,
            }),
            stencil: wgpu::StencilState::default(),
            bias: match self.shape {
                Shape::Triangles => wgpu::DepthBiasState {
                    constant: self.nearer.steps(),
                    slope_scale: self.nearer.slope(),
                    clamp: 0.0,
                },
                // The GPU moves no lines.
                Shape::Lines => wgpu::DepthBiasState::default(),
            },
        }
    }

    /// The screen has no alpha of its own: what is on it is solid.
    fn write_mask(self) -> wgpu::ColorWrites {
        let [red, green, blue, _] = self.channels.0;
        let channels = [
            (red, wgpu::ColorWrites::RED),
            (green, wgpu::ColorWrites::GREEN),
            (blue, wgpu::ColorWrites::BLUE),
        ];
        let written = channels.into_iter().filter(|(is_written, _)| *is_written);
        written.fold(wgpu::ColorWrites::empty(), |mask, (_, channel)| {
            mask | channel
        })
    }
}

impl Blend {
    const fn on_gpu(self) -> wgpu::BlendState {
        let both = wgpu::BlendComponent {
            src_factor: self.source.on_gpu(),
            dst_factor: self.target.on_gpu(),
            operation: wgpu::BlendOperation::Add,
        };
        wgpu::BlendState {
            color: both,
            alpha: both,
        }
    }
}

impl Factor {
    const fn on_gpu(self) -> wgpu::BlendFactor {
        match self {
            Self::Zero => wgpu::BlendFactor::Zero,
            Self::One => wgpu::BlendFactor::One,
            Self::SourceColor => wgpu::BlendFactor::Src,
            Self::LessSourceColor => wgpu::BlendFactor::OneMinusSrc,
            Self::SourceAlpha => wgpu::BlendFactor::SrcAlpha,
            Self::LessSourceAlpha => wgpu::BlendFactor::OneMinusSrcAlpha,
            Self::TargetColor => wgpu::BlendFactor::Dst,
            Self::LessTargetColor => wgpu::BlendFactor::OneMinusDst,
            Self::TargetAlpha => wgpu::BlendFactor::DstAlpha,
            Self::LessTargetAlpha => wgpu::BlendFactor::OneMinusDstAlpha,
        }
    }
}
