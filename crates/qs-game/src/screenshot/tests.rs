// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap is a failed test"
)]

use eframe::egui::{self, Color32, ColorImage, TextureId, TextureOptions};
use eframe::egui::PaintCallbackInfo;
use eframe::egui_wgpu::{self, CallbackResources, wgpu};
use qs_render::Offscreen;

use super::{Drawer, Frame};

fn frame(width: u32, height: u32) -> Frame {
    let pixels = usize::try_from(width * height).unwrap();
    Frame {
        width,
        height,
        rgba: [10, 20, 30, 255].repeat(pixels),
    }
}

// spec BRIDGE-4.9: a screenshot is a PNG in base64, at the size drawn or the size asked
#[test]
fn a_frame_encodes_as_a_png_at_the_size_asked() {
    let (png, width, height) = frame(4, 2).encode(None).unwrap();
    assert_eq!((width, height), (4, 2));
    assert!(png.starts_with("iVBORw0KGgo"), "the PNG signature: {png}");
    let (_, width, height) = frame(4, 2).encode(Some((8, 6))).unwrap();
    assert_eq!((width, height), (8, 6));
    let short = Frame {
        width: 4,
        height: 2,
        rgba: vec![0; 3],
    };
    assert!(short.encode(None).is_err());
}

/// A paint callback that draws nothing.
struct Nothing;

impl egui_wgpu::CallbackTrait for Nothing {
    fn paint(
        &self,
        _info: PaintCallbackInfo,
        _render_pass: &mut wgpu::RenderPass<'static>,
        _callback_resources: &CallbackResources,
    ) {
    }
}

// No spec statement: L-167: a screenshot drawn on the window's own device leaves the window's
// egui textures as they are: its own context's font atlas does not replace the window's, whose
// text would be drawn from it and whose next update would be written past its edge
#[test]
fn a_screenshot_leaves_the_windows_textures_alone() {
    let window = Offscreen::new(wgpu::TextureFormat::Depth32Float).unwrap();
    let state = window.state().clone();
    let atlas = egui::epaint::ImageDelta::full(
        ColorImage::new([4, 4], vec![Color32::WHITE; 16]),
        TextureOptions::NEAREST,
    );
    state.renderer.write().update_texture(
        &state.device,
        &state.queue,
        TextureId::Managed(0),
        &atlas,
    );
    let mut drawer = Drawer::new(Offscreen::from_state(
        state.clone(),
        wgpu::TextureFormat::Depth32Float,
    ));
    let frame = drawer.draw(Nothing, [8, 8]).unwrap();
    assert_eq!((frame.width, frame.height), (8, 8));
    let renderer = state.renderer.read();
    let kept = renderer
        .texture(&TextureId::Managed(0))
        .and_then(|texture| texture.texture.as_ref())
        .unwrap();
    assert_eq!((kept.width(), kept.height()), (4, 4), "the window's atlas");
}
