//! The macOS presenter: a `CAMetalLayer` over the window's view.
//!
//! The canvas goes unscaled into a `BGRA8Unorm` texture that is kept between
//! frames, whole when its size changes and otherwise only its damaged
//! rectangles. Each frame one triangle covering the drawable reads, for every
//! window pixel, the canvas pixel [`super::source_pixel`] names, with alpha
//! set to one. A canvas pixel `0x00RRGGBB` lies in memory as the bytes
//! `B, G, R, 0` on a little-endian Mac, which is `BGRA8Unorm`'s layout, and
//! the shader passes the colour through unchanged, so the drawable gets the
//! bytes `softbuffer` would, with no conversion on the CPU.
//!
//! This is the only file in the crate that uses `unsafe`: every Metal and
//! Core Animation call goes through Objective-C. The calls are made on the
//! main thread, inside an autorelease pool per frame.

use super::{PresentFailed, damage_region};
use objc2::encode::{Encode, Encoding};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{msg_send, msg_send_id};
use objc2_foundation::{CGPoint, CGSize, MainThreadMarker, NSString};
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable, MTLGPUFamily, MTLLibrary, MTLLoadAction,
    MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLSize,
    MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};
use objc2_quartz_core::{CALayer, CAMetalDrawable, CAMetalLayer, CATransaction, kCAGravityTopLeft};
use sims_render::canvas::Rect as CanvasRect;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

// A canvas `u32` is `B, G, R, 0` in memory only on a little-endian machine.
const _: () = assert!(cfg!(target_endian = "little"));

/// The texture and drawable format: the canvas's bytes as they lie, with no
/// sRGB encoding on read or write.
const PIXEL_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

/// The shaders. The vertex stage draws one triangle over the whole target;
/// the fragment stage reads canvas pixel `(min(x / scale, w - 1),
/// min(y / scale, h - 1))` for target pixel `(x, y)` (a fragment's
/// `position` is the pixel's centre, so truncating it gives the pixel).
pub(in crate::app) const SHADER: &str = r"
#include <metal_stdlib>
using namespace metal;

struct Params {
    uint scale;
    uint width;
    uint height;
};

struct Corner {
    float4 position [[position]];
};

vertex Corner present_vertex(uint id [[vertex_id]]) {
    float2 at = float2(float((id << 1) & 2), float(id & 2));
    Corner corner;
    corner.position = float4(at * 2.0 - 1.0, 0.0, 1.0);
    return corner;
}

fragment float4 present_fragment(Corner in [[stage_in]],
                                 texture2d<float, access::read> canvas [[texture(0)]],
                                 constant Params &p [[buffer(0)]]) {
    uint2 at = uint2(in.position.xy);
    uint2 src = uint2(min(at.x / p.scale, p.width - 1), min(at.y / p.scale, p.height - 1));
    return float4(canvas.read(src).rgb, 1.0);
}
";

/// The fragment shader's `Params`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Params {
    scale: u32,
    width: u32,
    height: u32,
}

/// A `CGColorSpaceRef`, encoded as Objective-C expects it.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct ColorSpaceRef(*mut c_void);

// SAFETY: a `CGColorSpaceRef` is a pointer to the opaque `CGColorSpace`
// struct, which is what this encoding says.
unsafe impl Encode for ColorSpaceRef {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColorSpace", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
}

type Texture = ProtocolObject<dyn MTLTexture>;
type Commands = ProtocolObject<dyn MTLCommandBuffer>;

/// Whether `canvas` has pixels to draw; `blit_canvas` fills the window
/// black when it does not.
fn drawable_canvas(canvas: &sims_render::Canvas) -> bool {
    canvas.width > 0
        && canvas.height > 0
        && canvas.color.len() >= canvas.width.saturating_mul(canvas.height)
}

/// Why [`Gpu::new`] failed when the system has no Metal device at all.
pub(in crate::app) const NO_DEVICE: &str = "no Metal device";

/// The device, its queue and the compiled pipeline.
pub(in crate::app) struct Gpu {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// The canvas texture's storage: shared on Apple GPUs, the only ones
    /// whose textures may be shared on macOS; managed otherwise (Intel and
    /// discrete GPUs).
    storage: MTLStorageMode,
}

impl Gpu {
    /// The system's default device with the shaders compiled, or why not.
    pub(in crate::app) fn new() -> Result<Self, String> {
        // SAFETY: `MTLCreateSystemDefaultDevice` returns a +1 reference (or
        // null), which `from_raw` takes over.
        let device =
            unsafe { Retained::from_raw(MTLCreateSystemDefaultDevice()) }.ok_or(NO_DEVICE)?;
        let queue = device.newCommandQueue().ok_or("no command queue")?;
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(SHADER), None)
            .map_err(|e| format!("shader: {}", e.localizedDescription()))?;
        let vertex = library
            .newFunctionWithName(&NSString::from_str("present_vertex"))
            .ok_or("no vertex function")?;
        let fragment = library
            .newFunctionWithName(&NSString::from_str("present_fragment"))
            .ok_or("no fragment function")?;
        let descriptor = MTLRenderPipelineDescriptor::new();
        descriptor.setVertexFunction(Some(&vertex));
        descriptor.setFragmentFunction(Some(&fragment));
        // SAFETY: index 0 is in range of the colour attachments.
        unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) }
            .setPixelFormat(PIXEL_FORMAT);
        let pipeline = device
            .newRenderPipelineStateWithDescriptor_error(&descriptor)
            .map_err(|e| format!("pipeline: {}", e.localizedDescription()))?;
        let storage = if device.supportsFamily(MTLGPUFamily::Apple1) {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        };
        let gpu = Self {
            device,
            queue,
            pipeline,
            storage,
        };
        // A canvas texture is made only once the layer is in the window, so
        // check here, while falling back to `softbuffer` is still possible,
        // that one can be.
        gpu.canvas_texture(1, 1)
            .ok_or("cannot make a canvas texture")?;
        Ok(gpu)
    }

    fn texture(
        &self,
        width: usize,
        height: usize,
        usage: MTLTextureUsage,
        storage: MTLStorageMode,
    ) -> Option<Retained<Texture>> {
        // SAFETY: a 2D texture descriptor of a valid format; a zero size
        // makes `newTextureWithDescriptor` return nil, not fail.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                PIXEL_FORMAT,
                width,
                height,
                false,
            )
        };
        descriptor.setStorageMode(storage);
        descriptor.setUsage(usage);
        self.device.newTextureWithDescriptor(&descriptor)
    }

    /// A `width × height` texture for the canvas.
    pub(in crate::app) fn canvas_texture(
        &self,
        width: usize,
        height: usize,
    ) -> Option<CanvasTexture> {
        if width == 0 || height == 0 {
            return None;
        }
        let texture = self.texture(width, height, MTLTextureUsage::ShaderRead, self.storage)?;
        Some(CanvasTexture {
            texture,
            width,
            height,
        })
    }

    /// Commands that fill all of `target` from `canvas` at `scale`, or with
    /// black when there is no canvas; committed by the caller.
    fn draw(
        &self,
        target: &Texture,
        canvas: Option<&CanvasTexture>,
        scale: usize,
    ) -> Option<Retained<Commands>> {
        let commands = self.queue.commandBuffer()?;
        // SAFETY: `+new` on a plain descriptor class.
        let pass = unsafe { MTLRenderPassDescriptor::new() };
        // SAFETY: index 0 is in range of the colour attachments.
        let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(target));
        attachment.setStoreAction(MTLStoreAction::Store);
        if canvas.is_some() {
            // The triangle covers every pixel, so the old contents are not
            // needed.
            attachment.setLoadAction(MTLLoadAction::DontCare);
        } else {
            attachment.setLoadAction(MTLLoadAction::Clear);
            attachment.setClearColor(MTLClearColor {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
                alpha: 1.0,
            });
        }
        let encoder = commands.renderCommandEncoderWithDescriptor(&pass)?;
        if let Some(canvas) = canvas {
            let params = Params {
                scale: u32::try_from(scale.max(1)).unwrap_or(u32::MAX),
                width: u32::try_from(canvas.width).unwrap_or(u32::MAX),
                height: u32::try_from(canvas.height).unwrap_or(u32::MAX),
            };
            encoder.setRenderPipelineState(&self.pipeline);
            // SAFETY: the texture and the `Params` bytes are what the
            // fragment shader's `texture(0)` and `buffer(0)` take; Metal
            // copies the bytes before this returns.
            unsafe {
                encoder.setFragmentTexture_atIndex(Some(&canvas.texture), 0);
                encoder.setFragmentBytes_length_atIndex(
                    NonNull::from(&params).cast::<c_void>(),
                    size_of::<Params>(),
                    0,
                );
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
            }
        }
        encoder.endEncoding();
        Some(commands)
    }

    /// Whether [`Gpu::render_offscreen`] can read a target back: only with
    /// shared storage, which needs no blit to bring the pixels to the CPU.
    #[cfg(test)]
    pub(in crate::app) fn can_read_back(&self) -> bool {
        self.storage == MTLStorageMode::Shared
    }

    /// Draws `canvas` at `scale` into a `width × height` offscreen target and
    /// reads it back as `0xAARRGGBB` pixels, for tests, or says what failed.
    /// Needs [`Gpu::can_read_back`].
    #[cfg(test)]
    pub(in crate::app) fn render_offscreen(
        &self,
        canvas: Option<&CanvasTexture>,
        width: usize,
        height: usize,
        scale: usize,
    ) -> Result<Vec<u32>, &'static str> {
        if !self.can_read_back() {
            return Err("no shared storage to read the target back");
        }
        autoreleasepool(|_| {
            let target = self
                .texture(
                    width,
                    height,
                    MTLTextureUsage::RenderTarget,
                    MTLStorageMode::Shared,
                )
                .ok_or("no offscreen target")?;
            let commands = self
                .draw(&target, canvas, scale)
                .ok_or("no draw commands")?;
            commands.commit();
            // SAFETY: the buffer was committed, so waiting on it returns.
            unsafe { commands.waitUntilCompleted() };
            if commands.status() != MTLCommandBufferStatus::Completed {
                return Err("the draw failed");
            }
            let mut pixels = vec![0u32; width * height];
            // SAFETY: `pixels` holds `height` rows of `width` 4-byte pixels
            // (the pointer is the whole slice's), the whole shared-storage
            // target the GPU has finished with.
            unsafe {
                target.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                    NonNull::from(pixels.as_mut_slice()).cast::<c_void>(),
                    width * size_of::<u32>(),
                    region((0, 0, width, height)),
                    0,
                );
            }
            Ok(pixels)
        })
    }
}

/// The canvas texture and its size.
pub(in crate::app) struct CanvasTexture {
    texture: Retained<Texture>,
    width: usize,
    height: usize,
}

impl CanvasTexture {
    /// Copies the canvas rectangle `(x, y, w, h)` into the same place in
    /// the texture, straight from the canvas's rows; `canvas` must be the
    /// texture's size, and no GPU work may be reading the texture.
    pub(in crate::app) fn write(
        &self,
        canvas: &sims_render::Canvas,
        (x, y, w, h): (usize, usize, usize, usize),
    ) {
        assert_eq!(
            (canvas.width, canvas.height),
            (self.width, self.height),
            "canvas and texture sizes differ"
        );
        assert!(
            w > 0 && h > 0 && x + w <= self.width && y + h <= self.height,
            "region outside the canvas"
        );
        assert!(drawable_canvas(canvas), "canvas has too few pixels");
        // The rest of the canvas from the region's first pixel: the pointer
        // must be derived from all the pixels Metal reads, not from one.
        let start = &canvas.color[y * canvas.width + x..];
        // SAFETY: `(x, y, w, h)` lies within the `canvas.width ×
        // canvas.height` canvas, and `canvas.color` holds all its pixels (the
        // asserts above), so Metal reads `h` rows of `w` pixels,
        // `canvas.width` pixels apart, all inside `start`. The texture is
        // that size, so the region lies within it too.
        unsafe {
            self.texture
                .replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                    region((x, y, w, h)),
                    0,
                    NonNull::from(start).cast::<c_void>(),
                    canvas.width * size_of::<u32>(),
                );
        }
    }
}

fn region((x, y, w, h): (usize, usize, usize, usize)) -> MTLRegion {
    MTLRegion {
        origin: MTLOrigin { x, y, z: 0 },
        size: MTLSize {
            width: w,
            height: h,
            depth: 1,
        },
    }
}

pub(super) struct MetalPresenter {
    /// Keeps the window, and so the view the layer sits in, alive.
    _window: Rc<Window>,
    gpu: Gpu,
    /// The view's own layer, which `layer` is a sublayer of.
    root: Retained<CALayer>,
    layer: Retained<CAMetalLayer>,
    /// The layer's colour space, held until the layer is gone (null if
    /// Core Graphics gave none).
    color_space: ColorSpaceRef,
    texture: Option<CanvasTexture>,
    /// Whether the texture holds the last canvas uploaded, so damaged
    /// rectangles may be copied into it alone.
    texture_current: bool,
    /// The drawable size last set on the layer.
    drawable_size: Option<(u32, u32)>,
    occluded: bool,
}

impl MetalPresenter {
    /// Sets up Metal for `window`, or says why it cannot. Nothing is added
    /// to the window unless everything else succeeded.
    pub(super) fn new(window: &Rc<Window>) -> Result<Self, String> {
        MainThreadMarker::new().ok_or("not on the main thread")?;
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err("not an AppKit window".into());
        };
        let gpu = Gpu::new()?;
        // SAFETY: `ns_view` is the window's live `NSView` (the handle's
        // contract), and we are on the main thread. `-setWantsLayer:` makes
        // it layer-backed, so `-layer` returns its layer.
        let root: Option<Retained<CALayer>> = unsafe {
            let view: &AnyObject = handle.ns_view.cast().as_ref();
            let () = msg_send![view, setWantsLayer: true];
            msg_send_id![view, layer]
        };
        let root = root.ok_or("the view has no layer")?;
        // SAFETY: `+new` on a Core Animation class, on the main thread.
        let layer = unsafe { CAMetalLayer::new() };
        // SAFETY: plain property setters on a new layer. The colour space is
        // created here and released only after the layer is removed (`Drop`).
        let color_space = unsafe {
            layer.setDevice(Some(&gpu.device));
            layer.setPixelFormat(PIXEL_FORMAT);
            layer.setFramebufferOnly(true);
            // Presenting does not wait for the display's refresh: the redraw
            // pacer already paces frames, and `softbuffer` did not wait either.
            layer.setDisplaySyncEnabled(false);
            // The colour space `softbuffer` tags its images with, so the
            // window server colour-matches the drawable as it did them.
            let space = ColorSpaceRef(CGColorSpaceCreateDeviceRGB());
            if !space.0.is_null() {
                let () = msg_send![&layer, setColorspace: space];
            }
            layer.setOpaque(true);
            // As `softbuffer`'s layer: top-left origin, and a drawable that
            // lags a resize is pinned to the top-left corner, not stretched.
            layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
            layer.setGeometryFlipped(true);
            layer.setContentsGravity(kCAGravityTopLeft);
            space
        };
        root.addSublayer(&layer);
        let mut presenter = Self {
            _window: Rc::clone(window),
            gpu,
            root,
            layer,
            color_space,
            texture: None,
            texture_current: false,
            drawable_size: None,
            occluded: false,
        };
        presenter.sync_layer(None);
        Ok(presenter)
    }

    pub(super) fn invalidate(&mut self) {
        self.texture_current = false;
        self.drawable_size = None;
    }

    pub(super) fn set_occluded(&mut self, occluded: bool) {
        self.occluded = occluded;
    }

    /// Fits the layer to the view's layer, and the drawable to `pixels`
    /// (the window's physical size), without Core Animation's implicit
    /// animations.
    fn sync_layer(&mut self, pixels: Option<(u32, u32)>) {
        let bounds = self.root.bounds();
        let scale = self.root.contentsScale();
        let resize = self.layer.frame() != bounds || self.layer.contentsScale() != scale;
        let drawable = pixels.filter(|&p| self.drawable_size != Some(p));
        if !resize && drawable.is_none() {
            return;
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if resize {
            self.layer.setFrame(bounds);
            self.layer.setContentsScale(scale);
        }
        if let Some((w, h)) = drawable {
            // SAFETY: a plain property setter.
            unsafe {
                self.layer
                    .setDrawableSize(CGSize::new(f64::from(w), f64::from(h)));
            }
            self.drawable_size = Some((w, h));
        }
        CATransaction::commit();
    }

    /// Presents `canvas` at `scale` into a window of physical `size`.
    pub(super) fn present(
        &mut self,
        size: winit::dpi::PhysicalSize<u32>,
        canvas: &sims_render::Canvas,
        scale: usize,
        damage: Option<&[CanvasRect]>,
    ) -> Result<(), PresentFailed> {
        let presented = autoreleasepool(|_| self.present_in_pool(size, canvas, scale, damage));
        if presented.is_err() {
            // Whatever reached the texture, the next frame rewrites it whole.
            self.texture_current = false;
        }
        presented
    }

    fn present_in_pool(
        &mut self,
        size: winit::dpi::PhysicalSize<u32>,
        canvas: &sims_render::Canvas,
        scale: usize,
        damage: Option<&[CanvasRect]>,
    ) -> Result<(), PresentFailed> {
        if size.width == 0 || size.height == 0 {
            return Err(PresentFailed);
        }
        self.sync_layer(Some((size.width, size.height)));
        let drawn = drawable_canvas(canvas);
        if drawn {
            self.upload(canvas, damage)?;
        }
        if self.occluded {
            // Hidden: the texture is current, and the window is drawn whole
            // when it is shown again (`Presenter::set_occluded`).
            return Ok(());
        }
        // SAFETY: a plain method on the layer; it may return nil.
        let drawable = unsafe { self.layer.nextDrawable() }.ok_or(PresentFailed)?;
        // SAFETY: the drawable's texture is valid while the drawable lives.
        let target = unsafe { drawable.texture() };
        let canvas_texture = if drawn { self.texture.as_ref() } else { None };
        let commands = self
            .gpu
            .draw(&target, canvas_texture, scale)
            .ok_or(PresentFailed)?;
        let drawable: &ProtocolObject<dyn MTLDrawable> = ProtocolObject::from_ref(&*drawable);
        commands.presentDrawable(drawable);
        commands.commit();
        // Waiting here (the GPU's part is one triangle) means the texture is
        // free to write when the next frame comes, and a frame the GPU could
        // not draw fails now, so the redraw retries it, rather than leaving
        // an idle window showing the frame before.
        // SAFETY: the buffer was committed, so waiting on it returns.
        unsafe { commands.waitUntilCompleted() };
        if commands.status() != MTLCommandBufferStatus::Completed {
            return Err(PresentFailed);
        }
        Ok(())
    }

    /// Copies the canvas into the texture: only `damage` when the texture
    /// already holds the previous canvas at this size, otherwise all of it.
    fn upload(
        &mut self,
        canvas: &sims_render::Canvas,
        damage: Option<&[CanvasRect]>,
    ) -> Result<(), PresentFailed> {
        let (cw, ch) = (canvas.width, canvas.height);
        let texture = match self.texture.take() {
            Some(texture) if (texture.width, texture.height) == (cw, ch) => texture,
            _ => {
                self.texture_current = false;
                self.gpu.canvas_texture(cw, ch).ok_or(PresentFailed)?
            }
        };
        match damage {
            Some(rects) if self.texture_current => {
                for &rect in rects {
                    if let Some(region) = damage_region(rect, cw, ch) {
                        texture.write(canvas, region);
                    }
                }
            }
            _ => texture.write(canvas, (0, 0, cw, ch)),
        }
        self.texture = Some(texture);
        self.texture_current = true;
        Ok(())
    }
}

impl Drop for MetalPresenter {
    fn drop(&mut self) {
        // Every frame's commands were waited for in `present`, so no GPU
        // work still refers to the layer or the texture.
        self.layer.removeFromSuperlayer();
        if !self.color_space.0.is_null() {
            // SAFETY: the layer is told to drop the colour space, and then
            // the +1 reference `new` created is released, once.
            unsafe {
                let () = msg_send![&self.layer, setColorspace: ColorSpaceRef(std::ptr::null_mut())];
                CGColorSpaceRelease(self.color_space.0);
            }
        }
    }
}
