// SPDX-License-Identifier: GPL-3.0-or-later

//! The passes of materials on the GPU: a pipeline for each way of mixing, made when it is first
//! needed (FTEMAT-8).

use std::collections::HashMap;

use egui_wgpu::wgpu;
use wgpu::{Device, TextureFormat};

use super::{ALIAS_VERTEX_BYTES, AliasDraw, Filtered};
use crate::hexen2::SkinBlend;
use crate::images::Reading;
use crate::look::Look;
use crate::material::{
    AlphaTest, Blend, DepthTest, DepthWrite, Factor, Filter, Hidden, PassState, Wrap,
};
use crate::surfaces::Surfaces;

/// What the pipelines are made with, and those that are made.
pub(super) struct MaterialPipelines {
    pub(super) shader: wgpu::ShaderModule,
    pub(super) layout: wgpu::PipelineLayout,
    pub(super) format: TextureFormat,
    pub(super) depth: TextureFormat,
    pub(super) made: HashMap<PassState, wgpu::RenderPipeline>,
}

impl MaterialPipelines {
    /// Makes the pipelines that `draws` need and that are not made yet.
    pub(super) fn prepare(&mut self, device: &Device, draws: &[AliasDraw]) {
        for draw in draws {
            if let SkinBlend::Pass(state) = draw.blend
                && !self.made.contains_key(&state)
            {
                let pipeline = self.pipeline(device, state);
                self.made.insert(state, pipeline);
            }
        }
    }

    pub(super) fn of(&self, state: PassState) -> Option<&wgpu::RenderPipeline> {
        self.made.get(&state)
    }

    fn pipeline(&self, device: &Device, state: PassState) -> wgpu::RenderPipeline {
        let vertex = wgpu::VertexBufferLayout {
            array_stride: ALIAS_VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x2,
                2 => Float32x3,
                3 => Float32
            ],
        };
        let constants = [
            ("material_test", state.test.in_shader()),
            ("material_fog", state.fog_in_shader()),
        ];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qs-render material"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("alias_vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(vertex)],
            },
            primitive: state.primitive(),
            depth_stencil: Some(state.depth_stencil(self.depth)),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("material_fragment"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..wgpu::PipelineCompilationOptions::default()
                },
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

impl AlphaTest {
    /// `material_test` of `shader.wgsl`.
    const fn in_shader(self) -> f64 {
        const NONE: f64 = 0.0;
        const NOT_CLEAR: f64 = 1.0;
        const BELOW_HALF: f64 = 2.0;
        const FROM_HALF: f64 = 3.0;
        match self {
            Self::All => NONE,
            Self::Above0 => NOT_CLEAR,
            Self::Below128 => BELOW_HALF,
            Self::From128 => FROM_HALF,
        }
    }
}

impl PassState {
    /// `material_fog` of `shader.wgsl`: what colour far away a pass goes to, so that it changes
    /// nothing of what is there, which is in fog already (FTEMAT-8.4).
    const fn fog_in_shader(self) -> f64 {
        const FOG: f64 = 0.0;
        const BLACK: f64 = 1.0;
        const WHITE: f64 = 2.0;
        const GRAY: f64 = 3.0;
        const FOG_BY_ALPHA: f64 = 4.0;
        match self.blend {
            Some(Blend::FILTER | Blend::FILTER_OF_SOURCE) => WHITE,
            Some(Blend::DOUBLED) => GRAY,
            Some(Blend::MULTIPLIED) => FOG_BY_ALPHA,
            Some(Blend {
                target: Factor::One | Factor::LessSourceColor,
                ..
            }) => BLACK,
            Some(_) | None => FOG,
        }
    }

    fn primitive(self) -> wgpu::PrimitiveState {
        wgpu::PrimitiveState {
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
            bias: wgpu::DepthBiasState {
                constant: self.nearer.steps(),
                slope_scale: self.nearer.slope(),
                clamp: 0.0,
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

impl Reading {
    /// The sampler that reads a skin so, which `look` and `surfaces` say for one as usual.
    pub(super) fn sampler(
        self,
        device: &Device,
        (look, surfaces): (Look, Surfaces),
    ) -> wgpu::Sampler {
        let address = match self.wrap {
            Wrap::Repeat => wgpu::AddressMode::Repeat,
            Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
        };
        let usual = surfaces.sampler(look, Filtered::skin(look), address);
        let said = |filter, between| wgpu::SamplerDescriptor {
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: between,
            ..usual.clone()
        };
        device.create_sampler(&match self.filter {
            Filter::Usual => usual,
            Filter::Linear => said(wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear),
            Filter::Nearest => said(wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest),
        })
    }
}
