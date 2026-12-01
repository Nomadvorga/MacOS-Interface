//! Pictures for the compositor: app icons, name labels and the few shapes
//! the dock draws itself. Each is painted once, when it is needed, and then
//! belongs to the compositor; nothing here runs while the dock is on screen.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{w, Interface, Result};
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::{CompositionGraphicsDevice, CompositionSurfaceBrush, Compositor};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, ID2D1DeviceContext, ID2D1Factory1, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES1,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Device4, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Threading::{
    CreateEventW, RegisterWaitForSingleObject, INFINITE, WT_EXECUTEONLYONCE,
};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorInterop,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_numerics::{Matrix3x2, Vector2};

pub use crate::shade::Pixels;

pub struct Painter {
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    write: IDWriteFactory,
    device: ID3D11Device,
    pub software: bool,
}

/// The message that says the pictures are gone.
static LOST: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn lost(window: *mut c_void, _timed_out: bool) {
    let _ = PostMessageW(Some(HWND(window)), LOST.load(Ordering::Relaxed), WPARAM(0), LPARAM(0));
}

fn colour(red: f32, green: f32, blue: f32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: red, g: green, b: blue, a: alpha }
}

fn rounded(left: f32, top: f32, right: f32, bottom: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left, top, right, bottom }, radiusX: radius, radiusY: radius }
}

unsafe fn create_device(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    D3D11CreateDevice(
        None,
        driver,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )?;
    device.ok_or_else(windows::core::Error::from_win32)
}

impl Painter {
    /// `software` paints with the processor instead of the graphics card.
    /// Painting happens so rarely that speed does not matter; it is a way to
    /// keep the graphics driver out of this program's memory.
    pub unsafe fn new(compositor: &Compositor, software: bool) -> Result<Painter> {
        let device = match software {
            true => create_device(D3D_DRIVER_TYPE_WARP)?,
            false => match create_device(D3D_DRIVER_TYPE_HARDWARE) {
                Ok(device) => device,
                Err(_) => create_device(D3D_DRIVER_TYPE_WARP)?,
            },
        };
        let drawing: IDXGIDevice = device.cast()?;
        let direct2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let graphics = compositor
            .cast::<ICompositorInterop>()?
            .CreateGraphicsDevice(&direct2d.CreateDevice(&drawing)?)?;
        Ok(Painter {
            compositor: compositor.clone(),
            graphics,
            write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            device,
            software,
        })
    }

    /// Posts `message` to `hwnd` if the graphics card is reset or its driver
    /// replaced, which loses every picture painted so far. They must then
    /// be painted again by a new painter.
    pub unsafe fn tell_when_lost(&self, hwnd: HWND, message: u32) -> Result<()> {
        LOST.store(message, Ordering::Relaxed);
        let gone = CreateEventW(None, false, false, None)?;
        self.device.cast::<ID3D11Device4>()?.RegisterDeviceRemovedEvent(gone)?;
        let mut wait = HANDLE::default();
        RegisterWaitForSingleObject(
            &mut wait,
            gone,
            Some(lost),
            Some(hwnd.0 as *const c_void),
            INFINITE,
            WT_EXECUTEONLYONCE,
        )
    }

    /// A picture of the given size in pixels, painted by `paint`.
    unsafe fn picture(
        &self,
        width: f32,
        height: f32,
        paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
    ) -> Result<CompositionSurfaceBrush> {
        let surface = self.graphics.CreateDrawingSurface(
            Size { Width: width.ceil(), Height: height.ceil() },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let canvas: ICompositionDrawingSurfaceInterop = surface.cast()?;
        // The compositor keeps many small pictures on one sheet and says
        // where on the sheet this one starts.
        let mut start = POINT::default();
        let context: ID2D1DeviceContext = canvas.BeginDraw(None, &mut start)?;
        context.SetTransform(&Matrix3x2::translation(start.x as f32, start.y as f32));
        context.Clear(Some(&colour(0.0, 0.0, 0.0, 0.0)));
        let painted = paint(&context);
        canvas.EndDraw()?;
        painted?;
        self.compositor.CreateSurfaceBrushWithSurface(&surface)
    }

    /// `pixels` as a picture `side` pixels square.
    pub unsafe fn icon(&self, pixels: &Pixels, side: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let properties = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let bitmap = context.CreateBitmap(
                D2D_SIZE_U { width: pixels.width, height: pixels.height },
                Some(pixels.data.as_ptr() as *const c_void),
                pixels.width * 4,
                &properties,
            )?;
            let whole = D2D_RECT_F { left: 0.0, top: 0.0, right: side, bottom: side };
            context.DrawBitmap(&bitmap, Some(&whole), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
            Ok(())
        })
    }

    /// The tile that opens the Start menu: the Windows mark on blue glass.
    pub unsafe fn start(&self, side: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let inset = side * 0.07;
            let plate = rounded(inset, inset, side - inset, side - inset, (side - 2.0 * inset) * 0.225);
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: colour(0.38, 0.72, 1.0, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: colour(0.02, 0.36, 0.90, 1.0) },
            ];
            let target: &ID2D1RenderTarget = context;
            let fade = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let blue = context.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: 0.0, Y: inset },
                    endPoint: Vector2 { X: 0.0, Y: side - inset },
                },
                None,
                &fade,
            )?;
            context.FillRoundedRectangle(&plate, &blue);

            let white = context.CreateSolidColorBrush(&colour(1.0, 1.0, 1.0, 0.96), None)?;
            let mark = side * 0.42;
            let pane = mark * 0.47;
            let origin = (side - mark) / 2.0;
            for (across, down) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let left = origin + across * (mark - pane);
                let top = origin + down * (mark - pane);
                context.FillRectangle(
                    &D2D_RECT_F { left, top, right: left + pane, bottom: top + pane },
                    &white,
                );
            }
            Ok(())
        })
    }

    /// The small dot under a running app.
    pub unsafe fn dot(&self, side: f32, dark: bool) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let shade = if dark { 1.0 } else { 0.0 };
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.75), None)?;
            let half = side / 2.0;
            context.FillEllipse(
                &D2D1_ELLIPSE { point: Vector2 { X: half, Y: half }, radiusX: half, radiusY: half },
                &ink,
            );
            Ok(())
        })
    }

    /// The Windows mark in one colour, for the menu bar.
    pub unsafe fn mark(&self, side: f32, shade: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?;
            let pane = (side * 0.46).round();
            for (across, down) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let left = across * (side - pane);
                let top = down * (side - pane);
                context.FillRectangle(&D2D_RECT_F { left, top, right: left + pane, bottom: top + pane }, &ink);
            }
            Ok(())
        })
    }

    /// Two little switches, the Mac's sign for its Control Centre.
    pub unsafe fn switches(&self, side: f32, shade: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?;
            let tall = (side * 0.36).round();
            let stroke = (side * 0.09).max(1.0);
            let half = stroke / 2.0;
            for (top, knob_right) in [(side * 0.08, false), (side * 0.56, true)] {
                let body = rounded(half, top + half, side - half, top + tall - half, tall / 2.0);
                context.DrawRoundedRectangle(&body, &ink, stroke, None);
                let radius = tall / 2.0 - stroke * 1.4;
                let x = if knob_right { side - tall / 2.0 } else { tall / 2.0 };
                context.FillEllipse(
                    &D2D1_ELLIPSE { point: Vector2 { X: x, Y: top + tall / 2.0 }, radiusX: radius, radiusY: radius },
                    &ink,
                );
            }
            Ok(())
        })
    }

    /// A line of text on nothing, and its size.
    pub unsafe fn words(
        &self,
        text: &str,
        size: f32,
        bold: bool,
        shade: f32,
    ) -> Result<(CompositionSurfaceBrush, f32, f32)> {
        let format = self.write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_MEDIUM },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        let layout = self.write.CreateTextLayout(&text, &format, 4000.0, size * 3.0)?;
        let mut written = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut written)?;
        let (width, height) = (written.width.ceil().max(1.0), written.height.ceil().max(1.0));
        let brush = self.picture(width, height, |context| {
            context.DrawTextLayout(
                Vector2 { X: 0.0, Y: 0.0 },
                &layout,
                &context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            Ok(())
        })?;
        Ok((brush, width, height))
    }

    /// A line of text at most `wide` pixels long, cut short with an
    /// ellipsis if it is longer, and its size.
    pub unsafe fn fitted(
        &self,
        text: &str,
        size: f32,
        wide: f32,
        shade: f32,
    ) -> Result<(CompositionSurfaceBrush, f32, f32)> {
        let format = self.write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        let layout = self.write.CreateTextLayout(&text, &format, wide.max(1.0), size * 3.0)?;
        let cut = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
        layout.SetTrimming(&cut, &self.write.CreateEllipsisTrimmingSign(&format)?)?;
        let mut written = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut written)?;
        let (width, height) = (written.width.ceil().clamp(1.0, wide.max(1.0)), written.height.ceil().max(1.0));
        let brush = self.picture(width, height, |context| {
            context.DrawTextLayout(
                Vector2 { X: 0.0, Y: 0.0 },
                &layout,
                &context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            Ok(())
        })?;
        Ok((brush, width, height))
    }

    /// A cross on a disc: the button that closes a window.
    pub unsafe fn cross(&self, side: f32, shade: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let half = side / 2.0;
            let disc = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.22), None)?;
            context.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: half, Y: half }, radiusX: half, radiusY: half }, &disc);
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?;
            let arm = side * 0.2;
            let stroke = (side * 0.1).max(1.0);
            for turn in [-1.0, 1.0] {
                context.DrawLine(
                    Vector2 { X: half - arm, Y: half - arm * turn },
                    Vector2 { X: half + arm, Y: half + arm * turn },
                    &ink,
                    stroke,
                    None,
                );
            }
            Ok(())
        })
    }

    /// A few letters in a rounded frame, as the Mac shows the keyboard's
    /// language, and the frame's size.
    pub unsafe fn framed(&self, text: &str, height: f32, shade: f32) -> Result<(CompositionSurfaceBrush, f32, f32)> {
        let format = self.write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            height * 0.66,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        let layout = self.write.CreateTextLayout(&text, &format, 400.0, height)?;
        let mut written = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut written)?;
        let stroke = (height / 14.0).max(1.0);
        let width = (written.width + height * 0.56).ceil().max(height);
        let brush = self.picture(width, height, |context| {
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?;
            let half = stroke / 2.0;
            let frame = rounded(half, half, width - half, height - half, height * 0.26);
            context.DrawRoundedRectangle(&frame, &ink, stroke, None);
            context.DrawTextLayout(
                Vector2 { X: ((width - written.width) / 2.0).round(), Y: ((height - written.height) / 2.0).floor() },
                &layout,
                &ink,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            Ok(())
        })?;
        Ok((brush, width, height))
    }

    /// A bell, the sign for notifications.
    pub unsafe fn bell(&self, side: f32, shade: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?;
            let stroke = (side * 0.09).max(1.0);
            let middle = side / 2.0;
            // The body: a dome on a short skirt, then the rim and clapper.
            let (left, right) = (side * 0.22, side * 0.78);
            let (top, bottom) = (side * 0.10, side * 0.72);
            let dome = rounded(left, top, right, bottom + side * 0.3, (right - left) / 2.0);
            context.PushAxisAlignedClip(
                &D2D_RECT_F { left: 0.0, top: 0.0, right: side, bottom },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            context.DrawRoundedRectangle(&dome, &ink, stroke, None);
            context.PopAxisAlignedClip();
            context.DrawLine(
                Vector2 { X: side * 0.10, Y: bottom },
                Vector2 { X: side * 0.90, Y: bottom },
                &ink,
                stroke,
                None,
            );
            let clapper = side * 0.10;
            context.FillEllipse(
                &D2D1_ELLIPSE { point: Vector2 { X: middle, Y: side * 0.88 }, radiusX: clapper, radiusY: clapper },
                &ink,
            );
            Ok(())
        })
    }

    /// A name on a small rounded plate, and the plate's size.
    pub unsafe fn label(
        &self,
        text: &str,
        height: f32,
        scale: f32,
        dark: bool,
    ) -> Result<(CompositionSurfaceBrush, f32, f32)> {
        let format = self.write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.0 * scale,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        let layout = self.write.CreateTextLayout(&text, &format, 2000.0, height)?;
        let mut written = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut written)?;

        let margin = (11.0 * scale).round();
        let width = (written.width + 2.0 * margin).ceil();
        let brush = self.picture(width, height, |context| {
            let (plate, edge, ink) = match dark {
                true => (colour(0.17, 0.17, 0.18, 0.90), colour(1.0, 1.0, 1.0, 0.16), colour(1.0, 1.0, 1.0, 0.95)),
                false => (colour(0.96, 0.96, 0.97, 0.92), colour(0.0, 0.0, 0.0, 0.10), colour(0.0, 0.0, 0.0, 0.85)),
            };
            let radius = (8.0 * scale).min(height / 2.0);
            let half = scale / 2.0;
            let shape = rounded(half, half, width - half, height - half, radius);
            context.FillRoundedRectangle(&shape, &context.CreateSolidColorBrush(&plate, None)?);
            context.DrawRoundedRectangle(&shape, &context.CreateSolidColorBrush(&edge, None)?, scale, None);
            context.DrawTextLayout(
                Vector2 { X: margin, Y: ((height - written.height) / 2.0).floor() },
                &layout,
                &context.CreateSolidColorBrush(&ink, None)?,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            Ok(())
        })?;
        Ok((brush, width, height))
    }

    /// Launchpad's tile: nine coloured squares on a dark plate.
    pub unsafe fn launchpad(&self, side: f32) -> Result<CompositionSurfaceBrush> {
        const COLOURS: [(f32, f32, f32); 9] = [
            (1.00, 0.27, 0.23),
            (1.00, 0.62, 0.04),
            (1.00, 0.84, 0.04),
            (0.19, 0.82, 0.35),
            (0.39, 0.82, 1.00),
            (0.04, 0.52, 1.00),
            (0.37, 0.36, 0.90),
            (0.75, 0.35, 0.95),
            (1.00, 0.22, 0.37),
        ];
        self.picture(side, side, |context| {
            let inset = side * 0.07;
            let plate = rounded(inset, inset, side - inset, side - inset, (side - 2.0 * inset) * 0.225);
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: colour(0.40, 0.42, 0.47, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: colour(0.15, 0.16, 0.19, 1.0) },
            ];
            let target: &ID2D1RenderTarget = context;
            let fade = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let grey = context.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: 0.0, Y: inset },
                    endPoint: Vector2 { X: 0.0, Y: side - inset },
                },
                None,
                &fade,
            )?;
            context.FillRoundedRectangle(&plate, &grey);

            let grid = side * 0.54;
            let gap = grid * 0.11;
            let pane = (grid - 2.0 * gap) / 3.0;
            let origin = (side - grid) / 2.0;
            for (index, (red, green, blue)) in COLOURS.into_iter().enumerate() {
                let left = origin + (index % 3) as f32 * (pane + gap);
                let top = origin + (index / 3) as f32 * (pane + gap);
                let ink = context.CreateSolidColorBrush(&colour(red, green, blue, 1.0), None)?;
                context.FillRoundedRectangle(&rounded(left, top, left + pane, top + pane, pane * 0.3), &ink);
            }
            Ok(())
        })
    }

    /// A rounded frame in the Mac's blue, to be stretched by its middle
    /// around whatever is chosen. `radius` is that of its inner edge.
    pub unsafe fn outline(&self, radius: f32, stroke: f32) -> Result<CompositionSurfaceBrush> {
        let side = 2.0 * (radius + stroke) + 2.0;
        self.picture(side, side, |context| {
            let ink = context.CreateSolidColorBrush(&colour(0.04, 0.52, 1.0, 1.0), None)?;
            let half = stroke / 2.0;
            let frame = rounded(half, half, side - half, side - half, radius + half);
            context.DrawRoundedRectangle(&frame, &ink, stroke, None);
            Ok(())
        })
    }

    /// A magnifying glass, the sign for searching.
    pub unsafe fn magnifier(&self, side: f32, shade: f32) -> Result<CompositionSurfaceBrush> {
        self.picture(side, side, |context| {
            let ink = context.CreateSolidColorBrush(&colour(shade, shade, shade, 0.92), None)?;
            let stroke = (side * 0.11).max(1.0);
            let radius = side * 0.31;
            let middle = stroke / 2.0 + radius;
            context.DrawEllipse(
                &D2D1_ELLIPSE { point: Vector2 { X: middle, Y: middle }, radiusX: radius, radiusY: radius },
                &ink,
                stroke,
                None,
            );
            let from = middle + radius * 0.74;
            context.DrawLine(
                Vector2 { X: from, Y: from },
                Vector2 { X: side - stroke / 2.0, Y: side - stroke / 2.0 },
                &ink,
                stroke * 1.15,
                None,
            );
            Ok(())
        })
    }
}
