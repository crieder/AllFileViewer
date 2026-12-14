//! GPU-Ausgabe: Direct3D 11 + DXGI-Flip-Swapchain + Direct2D-DeviceContext.

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result, w};

pub type Bitmap = ID2D1Bitmap1;

#[derive(Clone, Copy)]
pub struct Rgb(pub f32, pub f32, pub f32);

impl Rgb {
    fn d2d(self, a: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0, g: self.1, b: self.2, a }
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

pub struct Gpu {
    pub(crate) dc: ID2D1DeviceContext,
    swap: IDXGISwapChain1,
    brush: ID2D1SolidColorBrush,
    /// Textformate (zentriert, linksbündig) für die Schriftgröße `text_px`.
    text: Option<(f32, IDWriteTextFormat, IDWriteTextFormat)>,
    text_px: f32,
    target: Option<ID2D1Bitmap1>,
    max_bitmap: u32,
    pub(crate) d3d: ID3D11Device,
}

fn create_d3d(kind: D3D_DRIVER_TYPE, flags: D3D11_CREATE_DEVICE_FLAG) -> Result<ID3D11Device> {
    let mut dev = None;
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
    }
    dev.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))
}

impl Gpu {
    pub fn new(hwnd: HWND, w: u32, h: u32) -> Result<Gpu> {
        // Mit Videounterstützung, damit die Media Engine Videobilder direkt in Texturen dekodiert.
        let none = D3D11_CREATE_DEVICE_FLAG(0);
        let d3d = create_d3d(D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
            .or_else(|_| create_d3d(D3D_DRIVER_TYPE_HARDWARE, none))
            .or_else(|_| create_d3d(D3D_DRIVER_TYPE_WARP, none))?;
        unsafe {
            // Die Media Engine nutzt das Gerät von ihren eigenen Threads aus.
            if let Ok(mt) = d3d.GetImmediateContext().and_then(|c| c.cast::<ID3D11Multithread>()) {
                let _ = mt.SetMultithreadProtected(true);
            }
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dev = factory.CreateDevice(&dxgi)?;
            let dc = dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let dxgi_factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap = dxgi_factory.CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None)?;
            // Alt+Enter von DXGI abschalten; Vollbild macht F11 selbst.
            let _ = dxgi_factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
            let brush = dc.CreateSolidColorBrush(&Rgb(1.0, 1.0, 1.0).d2d(1.0), None)?;
            let max_bitmap = dc.GetMaximumBitmapSize();
            let mut gpu = Gpu { dc, swap, brush, text: None, text_px: 15.0, target: None, max_bitmap, d3d };
            gpu.bind_target()?;
            Ok(gpu)
        }
    }

    fn bind_target(&mut self) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let target = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.dc.SetTarget(&target);
            self.target = Some(target);
        }
        Ok(())
    }

    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        unsafe {
            self.dc.SetTarget(None);
            self.target = None;
            self.swap.ResizeBuffers(0, w.max(1), h.max(1), DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        self.bind_target()
    }

    /// Größte Kantenlänge einer GPU-Bitmap.
    pub fn max_bitmap(&self) -> u32 {
        self.max_bitmap
    }

    /// BGRA-Pixel (vormultipliziert) als GPU-Bitmap.
    pub fn bitmap(&self, w: u32, h: u32, data: &[u8]) -> Result<Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(data.as_ptr().cast()), w * 4, &props) }
    }

    pub fn begin(&self, bg: Rgb) {
        unsafe {
            self.dc.BeginDraw();
            self.dc.Clear(Some(&bg.d2d(1.0)));
        }
    }

    /// Drehung in Vierteldrehungen um den Punkt (cx, cy) für alle folgenden Zeichnungen.
    pub fn rotate(&self, quarter: u8, cx: f32, cy: f32) {
        let (sin, cos) = match quarter % 4 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
        let m = windows_numerics::Matrix3x2 {
            m11: cos,
            m12: sin,
            m21: -sin,
            m22: cos,
            m31: cx - cx * cos + cy * sin,
            m32: cy - cx * sin - cy * cos,
        };
        unsafe { self.dc.SetTransform(&m) };
    }

    pub fn draw(&self, bmp: &Bitmap, dest: D2D_RECT_F, src: Option<D2D_RECT_F>, smooth: bool) {
        let mode = if smooth { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC } else { D2D1_INTERPOLATION_MODE_LINEAR };
        unsafe {
            self.dc.DrawBitmap(bmp, Some(&dest), 1.0, mode, src.as_ref().map(|r| r as *const _), None);
        }
    }

    pub fn fill(&self, r: D2D_RECT_F, color: Rgb, alpha: f32) {
        unsafe {
            self.brush.SetColor(&color.d2d(alpha));
            self.dc.FillRectangle(&r, &self.brush);
        }
    }

    /// Rahmen um ein Rechteck.
    pub fn outline(&self, r: D2D_RECT_F, color: Rgb, width: f32) {
        unsafe {
            self.brush.SetColor(&color.d2d(1.0));
            self.dc.DrawRectangle(&r, &self.brush, width, None);
        }
    }

    /// Schrift für Einblendungen an die Bildschirmskalierung anpassen (1 = 96 dpi).
    pub fn set_ui_scale(&mut self, k: f32) {
        self.text_px = 15.0 * k;
    }

    /// Text im Rechteck (Segoe UI), zentriert oder linksbündig oben.

    pub fn text(&mut self, s: &str, r: D2D_RECT_F, color: Rgb) {
        self.text_aligned(s, r, color, true);
    }

    pub fn text_left(&mut self, s: &str, r: D2D_RECT_F, color: Rgb) {
        self.text_aligned(s, r, color, false);
    }

    fn text_aligned(&mut self, s: &str, r: D2D_RECT_F, color: Rgb, center: bool) {
        if self.text.as_ref().is_none_or(|t| t.0 != self.text_px) {
            let px = self.text_px;
            self.text = unsafe {
                DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok().and_then(|f| {
                    let make = || {
                        f.CreateTextFormat(
                            w!("Segoe UI"),
                            None,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            px,
                            w!("de-at"),
                        )
                        .ok()
                    };
                    let (c, l) = (make()?, make()?);
                    let _ = c.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                    let _ = c.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    let _ = l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                    Some((px, c, l))
                })
            };
        }
        let Some((_, c, l)) = &self.text else { return };
        let fmt = if center { c } else { l };
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&color.d2d(1.0));
            self.dc.DrawText(&wide, fmt, &r, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Zeichnen abschließen und im VSync-Takt anzeigen. `Err` heißt: Gerät verloren.
    pub fn end(&self) -> Result<()> {
        unsafe {
            self.dc.SetTransform(&windows_numerics::Matrix3x2::identity());
            self.dc.EndDraw(None, None)?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}
