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

fn pt(x: f32, y: f32) -> windows_numerics::Vector2 {
    windows_numerics::Vector2 { x, y }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Schrift einer Beschriftung: Größe in Pixeln (schon skaliert), halbfett, Symbolschrift
/// (Segoe MDL2 Assets), Ausrichtung, Umbruch (sonst einzeilig mit „…“ am Ende).
#[derive(Clone, Copy, PartialEq)]
pub struct Font {
    pub px: f32,
    pub bold: bool,
    pub icons: bool,
    pub align: Align,
    pub wrap: bool,
}

impl Font {
    pub const fn new(px: f32) -> Font {
        Font { px, bold: false, icons: false, align: Align::Left, wrap: false }
    }
    pub const fn bold(self) -> Font {
        Font { bold: true, ..self }
    }
    pub const fn icons(self) -> Font {
        Font { icons: true, ..self }
    }
    pub const fn center(self) -> Font {
        Font { align: Align::Center, ..self }
    }
    pub const fn right(self) -> Font {
        Font { align: Align::Right, ..self }
    }
    pub const fn wrap(self) -> Font {
        Font { wrap: true, ..self }
    }
}

/// Logo (Blende): sechs Lamellen um die Mitte, Außenradius 89,5, je Farbe und Pfad (Spitze, Ecke am
/// Bogen, Bogenende) relativ zur Mitte; die Fugen sind ausgespart. Dazu der Funke in der Mitte. Maße wie in
/// assets/logo.svg.
const BLADES: [(u32, [(f32, f32); 3]); 6] = [
    (0xff9a3c, [(5.0, -34.0), (88.38, 14.14), (60.44, -66.01)]),
    (0xffd23f, [(31.94, -12.67), (31.94, 83.6), (87.39, 19.34)]),
    (0x3ddc84, [(26.94, 21.33), (-56.43, 69.47), (26.94, 85.35)]),
    (0x22c3e6, [(-5.0, 34.0), (-88.38, -14.14), (-60.44, 66.01)]),
    (0x9a86ff, [(-31.94, 12.67), (-31.94, -83.6), (-87.39, -19.34)]),
    (0xf266c8, [(-26.94, -21.33), (56.43, -69.47), (-26.94, -85.35)]),
];

pub const fn hex(c: u32) -> Rgb {
    Rgb(((c >> 16) & 0xff) as f32 / 255.0, ((c >> 8) & 0xff) as f32 / 255.0, (c & 0xff) as f32 / 255.0)
}

/// Design-Tokens, gemeinsam für Fenster, Menü und Hilfe: dunkel (Standard) oder hell (Menü ›
/// Einstellungen › Darstellung). Funktionen statt Konstanten, damit das Umschalten sofort wirkt.
#[allow(non_snake_case)]
pub mod theme {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{Rgb, hex};

    static LIGHT: AtomicBool = AtomicBool::new(false);

    /// Helle Darstellung ein- oder ausschalten.
    pub fn set_light(on: bool) {
        LIGHT.store(on, Ordering::Relaxed);
    }

    pub fn is_light() -> bool {
        LIGHT.load(Ordering::Relaxed)
    }

    macro_rules! shade {
        ($($(#[$doc:meta])* $name:ident = $dark:literal, $light:literal;)*) => {
            $($(#[$doc])* #[inline] pub fn $name() -> Rgb { hex(if is_light() { $light } else { $dark }) })*
        };
    }

    shade! {
        BG = 0x080d22, 0xffffff;
        SURFACE = 0x141d42, 0xf4f5fa;
        TEXT = 0xeef1ff, 0x0d1430;
        /// Kürzel, Zähler, Ruhetext.
        MUTED = 0xa9b0d6, 0x4a5275;
        /// Hover, Tastenkappen, Trenner.
        HOVER = 0x2a2f4a, 0xe6e8f2;
        /// Rahmen um Menü und Tastenkappen, Oberkante der Statuszeile.
        LINE = 0x3a3f5c, 0xd9dcea;
        ACCENT = 0x9a86ff, 0x5b45d6;
        ON_ACCENT = 0x0d1430, 0xffffff;
        WARN = 0xffb547, 0x9a5b00;
        /// Löschen.
        DANGER = 0xff8a90, 0xb3261e;
        /// Mouse-Over-Informationen.
        TIP = 0x202a58, 0xffffff;
        /// Rand der Eingabefelder.
        FIELD = 0x7880ad, 0x7b82a3;
        /// Gedrückte Knöpfe: neutral und Hauptknopf (dessen Schrift wird weiß).
        PRESS = 0x48506f, 0xd5d6da;
        /// Gedrückt auf der Startkarte: dort ist die Ruhefläche schon grau.
        CARD_PRESS = 0x48506f, 0xc1c3cd;
        ACCENT_PRESS = 0x5a3fe0, 0x3a288f;
        /// Fläche hinter Seiten und Bildern; hell grau wie bei Apple Vorschau, damit weiße Seiten abheben.
        CANVAS = 0x080d22, 0xe9ebf2;
        /// Feine Kanten und Flächen mit wenig Deckkraft (hell auf dunkel, dunkel auf hell).
        EDGE = 0xffffff, 0x0d1430;
    }

    /// Kante weißer Seiten (Text, Code, PDF) in der hellen Darstellung.
    pub fn page_edge() -> Option<Rgb> {
        is_light().then(|| hex(0xd4d8e6))
    }

    /// Rahmenfarbe für DWM (COLORREF 0x00BBGGRR) passend zu LINE.
    pub fn line_colorref() -> u32 {
        if is_light() { 0x00ea_dcd9 } else { 0x005c_3f3a }
    }
}

/// Art eines Knopfs, bestimmt sein Aussehen beim Drücken.
#[derive(Clone, Copy, PartialEq)]
pub enum Face {
    /// Neutraler Knopf mit Fläche.
    Neutral,
    /// Neutraler Knopf auf der Startkarte.
    Card,
    /// Hauptknopf in der Akzentfarbe.
    Accent,
    /// Ohne eigene Fläche: Symbole, Text- und Linkknöpfe.
    Plain,
    /// Große Fläche, Listen- und Menüzeile: nur Farbe, kein Schatten.
    Row,
}

/// Sind die Animationen in Windows eingeschaltet?
pub fn animations() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut windows::core::BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool()
}

/// Farbe zwischen `a` und `b` (`k` = 0 … 1).
pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    Rgb(a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}

/// Schrift eines Hauptknopfs: gedrückt weiß.
pub fn accent_ink(k: f32) -> Rgb {
    mix(theme::ON_ACCENT(), Rgb(1.0, 1.0, 1.0), k)
}

pub struct Gpu {
    pub(crate) dc: ID2D1DeviceContext,
    swap: IDXGISwapChain1,
    brush: ID2D1SolidColorBrush,
    /// Textformate (zentriert, linksbündig) für die Schriftgröße `text_px`.
    text: Option<(f32, IDWriteTextFormat, IDWriteTextFormat)>,
    text_px: f32,
    dwrite: Option<IDWriteFactory>,
    /// Textformate von `label` (wenige Schriften, daher eine Liste).
    formats: Vec<(Font, IDWriteTextFormat)>,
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
        Self::on_device(d3d, hwnd, w, h)
    }

    /// Ausgabe für ein weiteres Fenster (Menü) auf einem vorhandenen Gerät, sonst auf einem neuen.
    pub fn for_window(d3d: Option<ID3D11Device>, hwnd: HWND, w: u32, h: u32) -> Result<Gpu> {
        match d3d {
            Some(d) => Self::on_device(d, hwnd, w, h),
            None => Self::new(hwnd, w, h),
        }
    }

    fn on_device(d3d: ID3D11Device, hwnd: HWND, w: u32, h: u32) -> Result<Gpu> {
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
            let mut gpu = Gpu { dc, swap, brush, text: None, text_px: 15.0, dwrite: None, formats: Vec::new(), target: None, max_bitmap, d3d };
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

    /// Rechteck mit runden Ecken.
    pub fn round(&self, r: D2D_RECT_F, radius: f32, color: Rgb, alpha: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&color.d2d(alpha));
            self.dc.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    /// Gerade Linie.
    pub fn line(&self, a: [f32; 2], b: [f32; 2], color: Rgb, width: f32) {
        unsafe {
            self.brush.SetColor(&color.d2d(1.0));
            self.dc.DrawLine(pt(a[0], a[1]), pt(b[0], b[1]), &self.brush, width, None);
        }
    }

    /// Rahmen mit runden Ecken (Linie innerhalb des Rechtecks).
    pub fn round_line(&self, r: D2D_RECT_F, radius: f32, color: Rgb, alpha: f32, width: f32) {
        let h = width / 2.0;
        let rr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: r.left + h, top: r.top + h, right: r.right - h, bottom: r.bottom - h }, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&color.d2d(alpha));
            self.dc.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    /// Gedrückten Zustand (`k` = 0 … 1) über die Ruhefläche eines Knopfs legen; `u` = Skalierung.
    pub fn press(&self, r: D2D_RECT_F, radius: f32, face: Face, k: f32, u: f32) {
        if k <= 0.0 {
            return;
        }
        match face {
            Face::Neutral | Face::Row => self.round(r, radius, theme::PRESS(), k),
            Face::Card => self.round(r, radius, theme::CARD_PRESS(), k),
            Face::Accent => self.round(r, radius, theme::ACCENT_PRESS(), k),
            Face::Plain => self.round(r, radius, hex(0x7f7f7f), 0.22 * k),
        }
        if matches!(face, Face::Neutral | Face::Card | Face::Accent) {
            self.inset(r, radius, if theme::is_light() { 0.35 } else { 0.5 } * k, u);
        }
    }

    /// Innenschatten 0 2px 4px: oben kräftig, an den Seiten schwach, der Rundung folgend.
    fn inset(&self, r: D2D_RECT_F, radius: f32, alpha: f32, u: f32) {
        let black = Rgb(0.0, 0.0, 0.0);
        for (i, a) in [0.80, 0.52, 0.28, 0.10].into_iter().enumerate() {
            // Einzug der Zeile durch die runde Ecke.
            let d = (radius - (i as f32 + 0.5) * u).max(0.0);
            let x = radius - (radius * radius - d * d).max(0.0).sqrt();
            self.fill(rect(r.left + x, r.top + i as f32 * u, r.right - r.left - 2.0 * x, u), black, alpha * a);
        }
        let (top, h) = (r.top + radius.max(4.0 * u), r.bottom - r.top - radius.max(4.0 * u) - radius);
        for (i, a) in [0.30, 0.10].into_iter().enumerate().filter(|_| h > 0.0) {
            self.fill(rect(r.left + i as f32 * u, top, u, h), black, alpha * a);
            self.fill(rect(r.right - (i as f32 + 1.0) * u, top, u, h), black, alpha * a);
        }
    }

    /// Zeichnen auf ein Rechteck beschränken (bis `unclip`).
    pub fn clip(&self, r: D2D_RECT_F) {
        unsafe { self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn unclip(&self) {
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    fn dwrite(&mut self) -> Option<IDWriteFactory> {
        if self.dwrite.is_none() {
            self.dwrite = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok() };
        }
        self.dwrite.clone()
    }

    fn format(&mut self, f: Font) -> Option<IDWriteTextFormat> {
        if let Some((_, t)) = self.formats.iter().find(|(k, _)| *k == f) {
            return Some(t.clone());
        }
        let dw = self.dwrite()?;
        let t = unsafe {
            let family = if f.icons { w!("Segoe MDL2 Assets") } else { w!("Segoe UI") };
            let weight = if f.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let t = dw.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, f.px, w!("de-at")).ok()?;
            let _ = t.SetTextAlignment(match f.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if f.wrap {
                let _ = t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            } else {
                let _ = t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                // „…“ am Ende, wenn der Platz nicht reicht.
                if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&t) {
                    let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                    let _ = t.SetTrimming(&trim, &sign);
                }
            }
            t
        };
        if self.formats.len() >= 32 {
            self.formats.clear();
        }
        self.formats.push((f, t.clone()));
        Some(t)
    }

    /// Beschriftung im Rechteck; einzeilig senkrecht mittig, mit Umbruch oben beginnend.
    pub fn label(&mut self, s: &str, r: D2D_RECT_F, color: Rgb, alpha: f32, f: Font) {
        let Some(fmt) = self.format(f) else { return };
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&color.d2d(alpha));
            self.dc.DrawText(&wide, &fmt, &r, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Breite einer einzeiligen Beschriftung bzw. Höhe eines umbrochenen Textes bei Breite `w`.
    pub fn measure(&mut self, s: &str, f: Font, w: f32) -> (f32, f32) {
        // Aufgerundet: genau gemessene Breite als Kasten kürzt sonst durch Rundung mit „…“.
        let (aw, h) = self.advance(s, f, w);
        (aw.ceil() + 1.0, h)
    }

    /// Genaue Breite und Höhe (zum Aneinandersetzen, etwa der Wortmarke).
    pub fn advance(&mut self, s: &str, f: Font, w: f32) -> (f32, f32) {
        let (Some(fmt), Some(dw)) = (self.format(f), self.dwrite()) else { return (0.0, 0.0) };
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        let ok = unsafe { dw.CreateTextLayout(&wide, &fmt, if f.wrap { w } else { 100_000.0 }, 100_000.0).and_then(|l| l.GetMetrics(&mut m)) };
        if ok.is_err() {
            return (0.0, 0.0);
        }
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    /// Logo (Blende mit Funke) um (cx, cy); `s` = Pixel je Einheit (Rahmen 232 Einheiten).
    /// Die Fugen bleiben durchsichtig; `tile` = mit Kachel wie das App-Symbol.
    pub fn logo(&self, cx: f32, cy: f32, s: f32, alpha: f32, tile: bool) {
        let Ok(factory) = (unsafe { self.dc.GetFactory() }) else { return };
        let path = |build: &dyn Fn(&ID2D1GeometrySink)| -> Option<ID2D1PathGeometry> {
            unsafe {
                let g = factory.CreatePathGeometry().ok()?;
                let sink = g.Open().ok()?;
                build(&sink);
                sink.Close().ok()?;
                Some(g)
            }
        };
        let p = |x: f32, y: f32| pt(cx + x * s, cy + y * s);
        unsafe {
            if tile {
                // Kachel 232 × 232 mit Radius 52 und senkrechtem Verlauf, feiner heller Rand, darin der dunkle
                // Kreis (Radius 96).
                let r = rect(cx - 116.0 * s, cy - 116.0 * s, 232.0 * s, 232.0 * s);
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: hex(0x18215a).d2d(alpha) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: hex(0x080d22).d2d(alpha) },
                ];
                let brush = self
                    .dc
                    .CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)
                    .and_then(|c| self.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(cx, r.top), endPoint: pt(cx, r.bottom) }, None, &c));
                let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 52.0 * s, radiusY: 52.0 * s };
                match brush {
                    Ok(b) => self.dc.FillRoundedRectangle(&rr, &b),
                    Err(_) => self.round(r, 52.0 * s, hex(0x111a48), alpha),
                }
                self.round_line(r, 52.0 * s, Rgb(1.0, 1.0, 1.0), 0.10 * alpha, 2.0 * s);
                self.brush.SetColor(&hex(0x0d1430).d2d(alpha));
                self.dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: 96.0 * s, radiusY: 96.0 * s }, &self.brush);
            }
            let a = alpha;
            // Nur Flächen: Die Fugen sind in der Form ausgespart (Design 2026.12.22), jede Lamellenkante ist
            // eine Gerade bis zum Bogen. So bleiben die Kanten bei jeder Größe glatt.
            for (color, q) in BLADES {
                let Some(g) = path(&|k| {
                    k.BeginFigure(p(q[0].0, q[0].1), D2D1_FIGURE_BEGIN_FILLED);
                    k.AddLine(p(q[1].0, q[1].1));
                    k.AddArc(&D2D1_ARC_SEGMENT {
                        point: p(q[2].0, q[2].1),
                        size: D2D_SIZE_F { width: 89.5 * s, height: 89.5 * s },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    k.EndFigure(D2D1_FIGURE_END_CLOSED);
                }) else {
                    continue;
                };
                self.brush.SetColor(&hex(color).d2d(a));
                self.dc.FillGeometry(&g, &self.brush, None);
            }
            let star = path(&|k| {
                k.BeginFigure(p(0.0, -20.0), D2D1_FIGURE_BEGIN_FILLED);
                for (c, e) in [((3.0, -3.0), (20.0, 0.0)), ((3.0, 3.0), (0.0, 20.0)), ((-3.0, 3.0), (-20.0, 0.0)), ((-3.0, -3.0), (0.0, -20.0))] {
                    k.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: p(c.0, c.1), point2: p(e.0, e.1) });
                }
                k.EndFigure(D2D1_FIGURE_END_CLOSED);
            });
            if let Some(g) = star {
                let star_alpha = if alpha >= 0.5 { alpha.max(0.95) } else { alpha };
                self.brush.SetColor(&Rgb(1.0, 1.0, 1.0).d2d(star_alpha));
                self.dc.FillGeometry(&g, &self.brush, None);
            }
        }
    }

    /// Verlauf in einer Farbe über `r`: Stopps (Position 0…1, Deckkraft). `radial` = Mitte und Radien
    /// als Anteil von `r` (sonst linear von links nach rechts).
    pub fn gradient(&self, r: D2D_RECT_F, color: Rgb, stops: &[(f32, f32)], radial: Option<[f32; 4]>) {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let stops: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|&(p, a)| D2D1_GRADIENT_STOP { position: p, color: color.d2d(a) }).collect();
        unsafe {
            let Ok(coll) = self.dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            ) else {
                return;
            };
            match radial {
                Some([cx, cy, rx, ry]) => {
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: pt(r.left + w * cx, r.top + h * cy),
                        gradientOriginOffset: pt(0.0, 0.0),
                        radiusX: w * rx,
                        radiusY: h * ry,
                    };
                    if let Ok(b) = self.dc.CreateRadialGradientBrush(&props, None, &coll) {
                        self.dc.FillRectangle(&r, &b);
                    }
                }
                None => {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(r.left, r.top), endPoint: pt(r.right, r.top) };
                    if let Ok(b) = self.dc.CreateLinearGradientBrush(&props, None, &coll) {
                        self.dc.FillRectangle(&r, &b);
                    }
                }
            }
        }
    }

    /// Senkrechter Verlauf über `r`: Stopps (Position 0…1, Farbe, Deckkraft).
    pub fn vgradient(&self, r: D2D_RECT_F, stops: &[(f32, Rgb, f32)]) {
        self.linear(r, stops, pt(r.left, r.bottom));
    }

    /// Waagrechter Verlauf über gleichmäßig verteilte Farben.
    pub fn hgradient(&self, r: D2D_RECT_F, colors: &[u32]) {
        let last = (colors.len().max(2) - 1) as f32;
        let stops: Vec<(f32, Rgb, f32)> = colors.iter().enumerate().map(|(i, &c)| (i as f32 / last, hex(c), 1.0)).collect();
        self.linear(r, &stops, pt(r.right, r.top));
    }

    fn linear(&self, r: D2D_RECT_F, stops: &[(f32, Rgb, f32)], end: windows_numerics::Vector2) {
        let stops: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|&(p, c, a)| D2D1_GRADIENT_STOP { position: p, color: c.d2d(a) }).collect();
        unsafe {
            let brush = self
                .dc
                .CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)
                .and_then(|c| self.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(r.left, r.top), endPoint: end }, None, &c));
            if let Ok(b) = brush {
                self.dc.FillRectangle(&r, &b);
            }
        }
    }

    /// Absatz aus Stichwort (halbfett, `colors.0`) und Nachsatz (`colors.1`), umbrochen nur zwischen
    /// Wörtern (nie am Bindestrich), Zeilenabstand `line`, höchstens `lines` Zeilen (sonst „…“).
    /// Gibt die Höhe zurück; zeichnet nur bei `draw`.
    #[allow(clippy::too_many_arguments)]
    pub fn rich(&mut self, head: &str, rest: &str, r: D2D_RECT_F, colors: (Rgb, Rgb), px: f32, line: f32, lines: u32, draw: bool) -> f32 {
        let (Some(fmt), Some(dw)) = (self.format(Font::new(px).wrap()), self.dwrite()) else { return 0.0 };
        let nb = |s: &str| s.replace('-', "\u{2011}");
        let head: Vec<u16> = nb(head).encode_utf16().collect();
        let wide: Vec<u16> = head.iter().copied().chain(nb(rest).encode_utf16()).collect();
        let w = r.right - r.left;
        unsafe {
            let Ok(layout) = dw.CreateTextLayout(&wide, &fmt, w, line * lines as f32 + 1.0) else { return 0.0 };
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WHOLE_WORD);
            let _ = layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.75);
            if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&layout) {
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_WORD, delimiter: 0, delimiterCount: 0 };
                let _ = layout.SetTrimming(&trim, &sign);
            }
            let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_RANGE { startPosition: 0, length: head.len() as u32 });
            let mut m = DWRITE_TEXT_METRICS::default();
            let h = if layout.GetMetrics(&mut m).is_ok() { (m.lineCount.min(lines) as f32) * line } else { line };
            if draw {
                if let Ok(second) = self.dc.CreateSolidColorBrush(&colors.1.d2d(1.0), None) {
                    let _ = layout.SetDrawingEffect(&second, DWRITE_TEXT_RANGE { startPosition: head.len() as u32, length: (wide.len() - head.len()) as u32 });
                }
                self.brush.SetColor(&colors.0.d2d(1.0));
                self.dc.DrawTextLayout(pt(r.left, r.top), &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
            h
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
