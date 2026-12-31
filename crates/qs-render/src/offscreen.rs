// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawing with no window (P3-05): a wgpu device with no surface, and egui's frames drawn into a
//! texture with a depth buffer, as a window with `depth_buffer: 32` draws them, then read back
//! as RGBA. The headless preview host's `screenshot` and the GPU tests draw with it.

use egui_wgpu::{RenderState, RendererOptions, ScreenDescriptor, wgpu};
use epaint::ClippedPrimitive;
use epaint::textures::TexturesDelta;

use crate::RGBA_BYTES;

/// Why a frame could not be drawn offscreen.
#[derive(Debug)]
pub enum OffscreenError {
    /// No adapter or device: a machine with no GPU and no software renderer.
    Device(String),
    /// The GPU did not finish the frame.
    Poll(String),
    /// The drawn frame could not be read back.
    ReadBack(String),
}

impl std::fmt::Display for OffscreenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Device(why) => write!(f, "no GPU device to draw with: {why}"),
            Self::Poll(why) => write!(f, "the GPU did not finish the frame: {why}"),
            Self::ReadBack(why) => write!(f, "the frame could not be read back: {why}"),
        }
    }
}

impl std::error::Error for OffscreenError {}

/// A drawn frame: its size in pixels and its pixels, RGBA, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// Four bytes a pixel.
    pub rgba: Vec<u8>,
}

/// How many GPU resources of each kind that a frame is drawn with are held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuHeld {
    /// The views of textures, each of which holds its texture. wgpu-hal 30.0.2 counts no texture that
    /// its Vulkan backend makes, and yet takes one off when it frees it (`create_texture` and
    /// `destroy_texture` in vulkan/device.rs), so the textures themselves are no count.
    pub texture_views: isize,
    /// The buffers.
    pub buffers: isize,
    /// The bind groups.
    pub bind_groups: isize,
}

/// The buffers that [`Offscreen::settle`] makes at once: more than twice what is held while a map
/// loads, so that no table of them grows again. A table grows when over half full, and a map change
/// on LibreQuake holds between 1,792 and 3,584.
const SETTLING_BUFFERS: usize = 8192;

/// The bytes of each, the least that a copy may write.
const SETTLING_BYTES: u64 = wgpu::COPY_BUFFER_ALIGNMENT;

/// A wgpu device with no window, and egui's renderer on it.
pub struct Offscreen {
    state: RenderState,
    depth: wgpu::TextureFormat,
    /// The colour and depth targets of the last size drawn, kept for the next frame of that
    /// size, as a swapchain keeps its images.
    targets: Option<Targets>,
}

/// One size's colour and depth targets, and their views.
struct Targets {
    size: [u32; 2],
    target: wgpu::Texture,
    target_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

impl std::fmt::Debug for Offscreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Offscreen")
            .field("target", &self.state.target_format)
            .field("depth", &self.depth)
            .finish_non_exhaustive()
    }
}

impl Offscreen {
    /// A device with no surface, the first adapter wgpu offers, a target of `Rgba8Unorm` (what
    /// egui's setup picks with no surface) and a depth buffer of `depth`; egui draws with
    /// [`RendererOptions::PREDICTABLE`], no dithering, so a frame is the same each time.
    ///
    /// # Errors
    ///
    /// [`OffscreenError::Device`] when there is no adapter or device.
    pub fn new(depth: wgpu::TextureFormat) -> Result<Self, OffscreenError> {
        let setup = egui_wgpu::WgpuSetup::CreateNew(
            egui_wgpu::WgpuSetupCreateNew::without_display_handle(),
        );
        let instance = pollster::block_on(setup.new_instance());
        let configuration = egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..egui_wgpu::WgpuConfiguration::default()
        };
        let options = RendererOptions {
            depth_stencil_format: Some(depth),
            ..RendererOptions::PREDICTABLE
        };
        let state = pollster::block_on(RenderState::create(
            &configuration,
            &instance,
            None,
            options,
        ))
        .map_err(|error| OffscreenError::Device(error.to_string()))?;
        Ok(Self {
            state,
            depth,
            targets: None,
        })
    }

    /// Draws with a render state made elsewhere, whose egui renderer was made with a depth
    /// buffer of `depth`.
    #[must_use]
    pub const fn from_state(state: RenderState, depth: wgpu::TextureFormat) -> Self {
        Self {
            state,
            depth,
            targets: None,
        }
    }

    /// The GPU resources this device holds, those that were dropped and are not freed yet included
    /// (TEST-13): none of it is in the heap. wgpu counts them only with its `counters` feature, and
    /// says 0 of each without it.
    #[must_use]
    pub fn held(&self) -> GpuHeld {
        let counters = self.state.device.get_internal_counters().hal;
        GpuHeld {
            texture_views: counters.texture_views.read(),
            buffers: counters.buffers.read(),
            bind_groups: counters.bind_groups.read(),
        }
    }

    /// Brings the device's own tables of buffers to a size that no map outgrows, for a benchmark
    /// that counts the heap (TEST-13).
    ///
    /// On Vulkan, gpu-allocator keeps a hash table of the parts of each block of memory. The table
    /// hashes with a random seed and never shrinks, so without this it doubles once, by 324 KiB,
    /// in a round of a soak that differs from run to run. The newest block is the one filled, and
    /// a map may add one, so a soak settles after each round that it does not count.
    ///
    /// # Errors
    ///
    /// [`OffscreenError::Poll`] when the device is lost.
    pub fn settle(&self) -> Result<(), OffscreenError> {
        let mut buffers: Vec<_> = core::iter::repeat_with(|| {
            // The memory that the queue's writes take theirs from.
            Some(self.state.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("qs-render settling"),
                size: SETTLING_BYTES,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }))
        })
        .take(SETTLING_BUFFERS)
        .collect();
        // Every other one first: two free parts side by side become one, and the table of free
        // parts has to grow too.
        for buffer in buffers.iter_mut().step_by(2) {
            *buffer = None;
        }
        self.finish()?;
        drop(buffers);
        self.finish()
    }

    /// The device, its queue, the target format and egui's renderer, whose callback resources
    /// a paint callback's renderer goes in.
    #[must_use]
    pub const fn state(&self) -> &RenderState {
        &self.state
    }

    /// Takes egui's texture changes: each set or freed texture.
    pub fn update_textures(&mut self, delta: &mut TexturesDelta) {
        let mut renderer = self.state.renderer.write();
        let (device, queue) = (&self.state.device, &self.state.queue);
        // Each texture is set or freed on its own, so the map's order does not matter.
        #[expect(clippy::iter_over_hash_type, reason = "each texture is set on its own")]
        for (id, images) in delta.set.drain() {
            for image in images {
                renderer.update_texture(device, queue, id, &image);
            }
        }
        #[expect(
            clippy::iter_over_hash_type,
            reason = "each texture is freed on its own"
        )]
        for id in delta.free.drain() {
            renderer.free_texture(&id);
        }
    }

    /// Draws `primitives`, egui's tessellated frame with its paint callbacks, into a texture of
    /// `screen`'s size cleared to transparent, with a depth buffer cleared to 1, and reads it
    /// back.
    ///
    /// # Errors
    ///
    /// [`OffscreenError::Poll`] or [`OffscreenError::ReadBack`] when the GPU fails the frame.
    pub fn render(
        &mut self,
        primitives: &[ClippedPrimitive],
        screen: &ScreenDescriptor,
    ) -> Result<Pixels, OffscreenError> {
        let [width, height] = screen.size_in_pixels;
        let target = self.draw(primitives, screen);
        self.read_back(&target, width, height)
    }

    /// Draws `primitives` as [`Offscreen::render`] does and submits the work, not waiting for
    /// the GPU: a run of frames drawn back to back, finished by [`Offscreen::finish`].
    pub fn submit(&mut self, primitives: &[ClippedPrimitive], screen: &ScreenDescriptor) {
        drop(self.draw(primitives, screen));
    }

    /// Waits for the GPU to finish every frame submitted, as `glFinish ()` does.
    ///
    /// # Errors
    ///
    /// [`OffscreenError::Poll`] when the GPU does not finish.
    pub fn finish(&self) -> Result<(), OffscreenError> {
        self.state
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(drop)
            .map_err(|error| OffscreenError::Poll(error.to_string()))
    }

    /// Frees what the device still holds of resources already dropped, without waiting for the
    /// GPU. A buffer or texture written through the queue is held by that pending write until a
    /// submission, and a dropped one is freed only when its device is polled after the GPU is
    /// done with it; a device with no window submits and polls only when a frame is drawn, so a
    /// map renderer replaced on each level change would otherwise stay in GPU memory. An empty
    /// submission sends the pending writes; one still on the GPU is freed by a later call.
    ///
    /// # Errors
    ///
    /// [`OffscreenError::Poll`] when the device is lost.
    pub fn free_dropped(&self) -> Result<(), OffscreenError> {
        self.state.queue.submit(core::iter::empty());
        self.state
            .device
            .poll(wgpu::PollType::Poll)
            .map(drop)
            .map_err(|error| OffscreenError::Poll(error.to_string()))
    }

    /// The targets for a `width` by `height` frame, the colour texture and the two views: the
    /// last ones when they are that size, else new ones.
    fn targets(
        &mut self,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureView) {
        let targets = match self.targets.take() {
            Some(targets) if targets.size == [width, height] => targets,
            _ => {
                let state = &self.state;
                let extent = wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                };
                let texture = |format, usage| {
                    state.device.create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size: extent,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    })
                };
                let target = texture(
                    state.target_format,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                );
                let depth = texture(self.depth, wgpu::TextureUsages::RENDER_ATTACHMENT);
                Targets {
                    size: [width, height],
                    target_view: target.create_view(&Default::default()),
                    depth_view: depth.create_view(&Default::default()),
                    target,
                }
            }
        };
        let handles = (
            targets.target.clone(),
            targets.target_view.clone(),
            targets.depth_view.clone(),
        );
        self.targets = Some(targets);
        handles
    }

    /// Draws `primitives` into a new target of `screen`'s size and submits the work.
    fn draw(
        &mut self,
        primitives: &[ClippedPrimitive],
        screen: &ScreenDescriptor,
    ) -> wgpu::Texture {
        let [width, height] = screen.size_in_pixels;
        let (target, target_view, depth_view) = self.targets(width, height);
        let state = &self.state;
        let mut encoder = state.device.create_command_encoder(&Default::default());
        let mut renderer = state.renderer.write();
        let user = renderer.update_buffers(
            &state.device,
            &state.queue,
            &mut encoder,
            primitives,
            screen,
        );
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, primitives, screen);
        }
        drop(renderer);
        state
            .queue
            .submit(user.into_iter().chain([encoder.finish()]));
        target
    }

    /// `texture`'s pixels, its rows copied out of wgpu's padded rows.
    fn read_back(
        &self,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Pixels, OffscreenError> {
        let state = &self.state;
        let size_error = || OffscreenError::ReadBack(format!("a frame of {width} by {height}"));
        let unpadded = u32::try_from(RGBA_BYTES)
            .ok()
            .and_then(|bytes| width.checked_mul(bytes))
            .ok_or_else(size_error)?;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded
            .div_ceil(align)
            .checked_mul(align)
            .ok_or_else(size_error)?;
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(padded).saturating_mul(u64::from(height)),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = state.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        state.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        state
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| OffscreenError::Poll(error.to_string()))?;
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| OffscreenError::ReadBack(error.to_string()))?;
        let row = usize::try_from(padded).map_err(|_| size_error())?;
        let keep = usize::try_from(unpadded).map_err(|_| size_error())?;
        let mut rgba: Vec<u8> = data
            .chunks(row)
            .flat_map(|line| line.iter().take(keep).copied())
            .collect();
        to_rgba(state.target_format, &mut rgba);
        Ok(Pixels {
            width,
            height,
            rgba,
        })
    }
}

/// Puts the bytes of pixels of `format` in RGBA order: a window's surface on macOS is
/// `Bgra8Unorm`, whose red and blue swap places; RGBA formats stay as they are.
fn to_rgba(format: wgpu::TextureFormat, bytes: &mut [u8]) {
    if matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    ) {
        for pixel in bytes.as_chunks_mut::<RGBA_BYTES>().0 {
            pixel.swap(0, 2);
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        reason = "test code: a failed unwrap or index is a failed test; frames are a few pixels"
    )]

    use egui_wgpu::{ScreenDescriptor, wgpu};
    use epaint::textures::{TextureOptions, TexturesDelta};
    use epaint::{
        ClippedPrimitive, Color32, ColorImage, ImageDelta, Mesh, Pos2, Primitive, Rect, TextureId,
    };

    use super::{Offscreen, OffscreenError, to_rgba};

    /// A screen of `width` by `height` pixels at one pixel a point.
    const fn screen(width: u32, height: u32) -> ScreenDescriptor {
        ScreenDescriptor {
            pixels_per_point: 1.0,
            size_in_pixels: [width, height],
        }
    }

    /// The pixel at (`x`, `y`) of a frame `width` wide.
    fn at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let i = usize::try_from((y * width + x) * 4).unwrap();
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    // P3-05: a frame drawn with no window is the size asked, its rows read back without wgpu's
    // padding (a row of 3 pixels is padded to 256 bytes), egui's mesh drawn where it lies and
    // the rest the transparent clear
    #[test]
    fn a_frame_is_drawn_and_read_back_with_no_window() {
        let mut offscreen = Offscreen::new(wgpu::TextureFormat::Depth32Float).unwrap();
        let mut white = TexturesDelta::default();
        white
            .set
            .entry(TextureId::Managed(0))
            .or_default()
            .push(ImageDelta::full(
                ColorImage::new([1, 1], vec![Color32::WHITE]),
                TextureOptions::NEAREST,
            ));
        offscreen.update_textures(&mut white);
        assert!(white.set.is_empty(), "the delta is taken");
        let (width, height) = (3, 2);
        let mut mesh = Mesh::with_texture(TextureId::Managed(0));
        mesh.add_rect_with_uv(
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 2.0)),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::RED,
        );
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(3.0, 2.0));
        let primitives = [ClippedPrimitive {
            clip_rect: full,
            primitive: Primitive::Mesh(mesh),
        }];
        let pixels = offscreen
            .render(&primitives, &screen(width, height))
            .unwrap();
        assert_eq!((pixels.width, pixels.height), (width, height));
        assert_eq!(pixels.rgba.len(), 3 * 2 * 4, "no padding left in");
        for y in 0..height {
            assert_eq!(at(&pixels.rgba, width, 0, y), [255, 0, 0, 255], "row {y}");
            assert_eq!(at(&pixels.rgba, width, 2, y), [0, 0, 0, 0], "row {y}");
        }
        let empty = offscreen.render(&[], &screen(5, 1)).unwrap();
        assert!(empty.rgba.iter().all(|&byte| byte == 0));
        assert_eq!(empty.rgba.len(), 5 * 4);
        let mut free = TexturesDelta::default();
        free.free.insert(TextureId::Managed(0));
        offscreen.update_textures(&mut free);
        assert!(free.free.is_empty());
        assert!(format!("{offscreen:?}").contains("Depth32Float"));
    }

    // A buffer written through the queue and dropped is held by the queue's pending write, and
    // freed by `free_dropped` with no frame drawn or read back, as a level's map renderer is
    #[test]
    fn settling_leaves_nothing_held() {
        let offscreen = Offscreen::new(wgpu::TextureFormat::Depth32Float).unwrap();
        offscreen.finish().unwrap();
        let before = offscreen.held();
        offscreen.settle().unwrap();
        assert_eq!(offscreen.held(), before);
    }

    #[test]
    fn a_dropped_buffer_is_freed_with_no_frame() {
        let offscreen = Offscreen::new(wgpu::TextureFormat::Depth32Float).unwrap();
        let state = offscreen.state();
        let buffers = || offscreen.held().buffers;
        // The device's own setup writes are sent first, so only the test's buffer is counted.
        offscreen.free_dropped().unwrap();
        offscreen.finish().unwrap();
        let before = buffers();
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 1 << 20,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        state.queue.write_buffer(&buffer, 0, &[1; 256]);
        drop(buffer);
        offscreen.finish().unwrap();
        assert!(
            buffers() > before,
            "waiting frees nothing a pending write holds"
        );
        offscreen.free_dropped().unwrap();
        offscreen.finish().unwrap();
        assert_eq!(buffers(), before);
    }

    // P3-05: a BGRA target's pixels are read back in RGBA order; an RGBA target's are as they are
    #[test]
    fn pixels_come_back_in_rgba_order() {
        for format in [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ] {
            let mut bytes = [1, 2, 3, 4, 5, 6, 7, 8];
            to_rgba(format, &mut bytes);
            assert_eq!(bytes, [3, 2, 1, 4, 7, 6, 5, 8], "{format:?}");
        }
        let mut bytes = [1, 2, 3, 4];
        to_rgba(wgpu::TextureFormat::Rgba8Unorm, &mut bytes);
        assert_eq!(bytes, [1, 2, 3, 4]);
    }

    // No spec statement: each failure says what failed
    #[test]
    fn errors_say_what_failed() {
        let cases = [
            (OffscreenError::Device("x".to_owned()), "no GPU device"),
            (OffscreenError::Poll("x".to_owned()), "did not finish"),
            (OffscreenError::ReadBack("x".to_owned()), "read back"),
        ];
        for (error, words) in cases {
            assert!(error.to_string().contains(words), "{error}");
            assert!(error.to_string().ends_with(": x"), "{error}");
        }
    }
}
