//! 3D-Modelle mit Direct3D 11: Netz einmal in die GPU laden, je Bild in eine eigene Textur
//! zeichnen (Tiefenpuffer, beidseitiges Licht), die Direct2D dann wie ein Bild darstellt.
//!
//! Die Shader übersetzt `d3dcompiler_47.dll` (Teil von Windows) erst beim ersten Modell;
//! sie wird dynamisch geladen, damit der Start ohne Modell nichts davon merkt.

use afv_core::lang::t;
use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1};
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HRESULT, Interface, PCSTR, s, w};

use crate::gpu::{Gpu, Rgb};

/// Lage des Modells: Drehung um die Hochachse und Neigung (Bogenmaß), Zoom (1 = passt ins Fenster).
#[derive(Clone, Copy)]
pub struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Pose {
    fn default() -> Pose {
        // Negative Neigung: leicht von oben, z oben (Gebäude, Bauteile).
        Pose { yaw: 0.6, pitch: -0.45, zoom: 1.0 }
    }
}

const HLSL: &str = r#"
cbuffer C : register(b0) { row_major float4x4 mvp; row_major float4x4 rot; };
struct VI { float3 p : POSITION; float3 n : NORMAL; };
struct VO { float4 p : SV_POSITION; float3 n : NORMAL; };
VO vs(VI i) { VO o; o.p = mul(float4(i.p, 1), mvp); o.n = mul(float4(i.n, 0), rot).xyz; return o; }
float4 ps(VO i) : SV_TARGET {
    float3 n = normalize(i.n);
    float d = abs(dot(n, normalize(float3(-0.4, 0.6, -1))));
    float3 c = float3(0.70, 0.73, 0.82) * (0.22 + 0.78 * d) + pow(d, 24) * 0.25;
    return float4(c, 1);
}
"#;

/// Je Puffer höchstens so viele Bytes (D3D11 garantiert 128 MB je Ressource).
const CHUNK_BYTES: usize = 96 << 20;
const STRIDE: u32 = 24;

type D3DCompileFn = unsafe extern "system" fn(
    *const c_void,
    usize,
    PCSTR,
    *const c_void,
    *mut c_void,
    PCSTR,
    PCSTR,
    u32,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;

fn blob_bytes(b: &ID3DBlob) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec() }
}

fn compile(f: D3DCompileFn, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, String> {
    let (mut code, mut errs) = (std::ptr::null_mut(), std::ptr::null_mut());
    let hr = unsafe { f(HLSL.as_ptr().cast(), HLSL.len(), PCSTR::null(), std::ptr::null(), std::ptr::null_mut(), entry, target, 0, 0, &mut code, &mut errs) };
    let errs = (!errs.is_null()).then(|| unsafe { ID3DBlob::from_raw(errs) });
    if hr.is_err() || code.is_null() {
        let detail = errs.map(|b| String::from_utf8_lossy(&blob_bytes(&b)).trim_end_matches('\0').to_string()).unwrap_or_default();
        return Err(format!("Shader: {} {detail}", windows::core::Error::from_hresult(hr).message()));
    }
    Ok(blob_bytes(&unsafe { ID3DBlob::from_raw(code) }))
}

/// Übersetzte Shader (Vertex, Pixel), einmal je Programmlauf.
fn shaders() -> Result<&'static (Vec<u8>, Vec<u8>), String> {
    static S: OnceLock<Result<(Vec<u8>, Vec<u8>), String>> = OnceLock::new();
    S.get_or_init(|| {
        let f: D3DCompileFn = unsafe {
            let lib: HMODULE = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|_| t("d3dcompiler_47.dll fehlt", "d3dcompiler_47.dll is missing"))?;
            std::mem::transmute(GetProcAddress(lib, s!("D3DCompile")).ok_or(t("D3DCompile fehlt", "D3DCompile is missing"))?)
        };
        Ok((compile(f, s!("vs"), s!("vs_4_0"))?, compile(f, s!("ps"), s!("ps_4_0"))?))
    })
    .as_ref()
    .map_err(|e| e.clone())
}

struct Target {
    w: u32,
    h: u32,
    rtv: ID3D11RenderTargetView,
    dsv: ID3D11DepthStencilView,
    bitmap: ID2D1Bitmap1,
}

pub struct ModelGpu {
    buffers: Vec<(ID3D11Buffer, u32)>,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    cb: ID3D11Buffer,
    raster: ID3D11RasterizerState,
    target: Option<Target>,
}

fn res<T>(r: windows::core::Result<()>, v: Option<T>) -> Result<T, String> {
    r.map_err(|e| e.message().to_string())?;
    v.ok_or_else(|| t("Direct3D: kein Objekt", "Direct3D: no object").into())
}

impl ModelGpu {
    /// Netz (6 × f32 je Ecke) hochladen, Shader übersetzen.
    pub fn new(gpu: &Gpu, verts: &[f32]) -> Result<ModelGpu, String> {
        let dev = &gpu.d3d;
        let (vs_code, ps_code) = shaders()?;
        unsafe {
            let mut buffers = Vec::new();
            let per = CHUNK_BYTES / (STRIDE as usize * 3) * 3 * 6;
            for chunk in verts.chunks(per) {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: (chunk.len() * 4) as u32,
                    Usage: D3D11_USAGE_IMMUTABLE,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                    ..Default::default()
                };
                let init = D3D11_SUBRESOURCE_DATA { pSysMem: chunk.as_ptr().cast(), ..Default::default() };
                let mut b = None;
                let b = res(dev.CreateBuffer(&desc, Some(&init), Some(&mut b)), b)?;
                buffers.push((b, (chunk.len() / 6) as u32));
            }
            let mut vs = None;
            let vs = res(dev.CreateVertexShader(vs_code, None, Some(&mut vs)), vs)?;
            let mut ps = None;
            let ps = res(dev.CreatePixelShader(ps_code, None, Some(&mut ps)), ps)?;
            let elems = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("POSITION"),
                    Format: DXGI_FORMAT_R32G32B32_FLOAT,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    ..Default::default()
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("NORMAL"),
                    Format: DXGI_FORMAT_R32G32B32_FLOAT,
                    AlignedByteOffset: 12,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    ..Default::default()
                },
            ];
            let mut layout = None;
            let layout = res(dev.CreateInputLayout(&elems, vs_code, Some(&mut layout)), layout)?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: 128, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let mut cb = None;
            let cb = res(dev.CreateBuffer(&desc, None, Some(&mut cb)), cb)?;
            let rd = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() };
            let mut raster = None;
            let raster = res(dev.CreateRasterizerState(&rd, Some(&mut raster)), raster)?;
            Ok(ModelGpu { buffers, vs, ps, layout, cb, raster, target: None })
        }
    }

    /// In `w`×`h` Pixel zeichnen; das Ergebnis zeichnet Direct2D wie ein Bild.
    /// Vor `Gpu::begin` aufrufen (Direct3D und Direct2D teilen sich das Gerät).
    pub fn render(&mut self, gpu: &Gpu, w: u32, h: u32, pose: Pose, bg: Rgb) -> Result<&ID2D1Bitmap1, String> {
        let (w, h) = (w.clamp(1, gpu.max_bitmap()), h.clamp(1, gpu.max_bitmap()));
        if !self.target.as_ref().is_some_and(|t| t.w == w && t.h == h) {
            self.target = None;
            self.target = Some(make_target(gpu, w, h)?);
        }
        let t = self.target.as_ref().ok_or(t("Direct3D: kein Ziel", "Direct3D: no target"))?;
        let consts = matrices(pose, w as f32 / h as f32);
        unsafe {
            let ctx = gpu.d3d.GetImmediateContext().map_err(|e| e.message().to_string())?;
            ctx.UpdateSubresource(&self.cb, 0, None, consts.as_ptr().cast(), 0, 0);
            ctx.ClearRenderTargetView(&t.rtv, &[bg.0, bg.1, bg.2, 1.0]);
            ctx.ClearDepthStencilView(&t.dsv, D3D11_CLEAR_DEPTH.0, 1.0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(t.rtv.clone())]), &t.dsv);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            ctx.RSSetState(&self.raster);
            // Zustände, die Direct2D hinterlassen haben könnte, auf Standard.
            ctx.OMSetBlendState(None::<&ID3D11BlendState>, None, 0xffff_ffff);
            ctx.OMSetDepthStencilState(None::<&ID3D11DepthStencilState>, 0);
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetShader(&self.ps, None);
            for (b, n) in &self.buffers {
                let buf = Some(b.clone());
                ctx.IASetVertexBuffers(0, 1, Some(&buf), Some(&STRIDE), Some(&0));
                ctx.Draw(*n, 0);
            }
            ctx.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        }
        Ok(&t.bitmap)
    }
}

fn make_target(gpu: &Gpu, w: u32, h: u32) -> Result<Target, String> {
    let dev = &gpu.d3d;
    let e = |e: windows::core::Error| e.message().to_string();
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut color = None;
        let color = res(dev.CreateTexture2D(&desc, None, Some(&mut color)), color)?;
        desc.Format = DXGI_FORMAT_D24_UNORM_S8_UINT;
        desc.BindFlags = D3D11_BIND_DEPTH_STENCIL.0 as u32;
        let mut depth = None;
        let depth = res(dev.CreateTexture2D(&desc, None, Some(&mut depth)), depth)?;
        let mut rtv = None;
        let rtv = res(dev.CreateRenderTargetView(&color, None, Some(&mut rtv)), rtv)?;
        let mut dsv = None;
        let dsv = res(dev.CreateDepthStencilView(&depth, None, Some(&mut dsv)), dsv)?;
        let surface: IDXGISurface = color.cast().map_err(e)?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bitmap = gpu.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props)).map_err(e)?;
        Ok(Target { w, h, rtv, dsv, bitmap })
    }
}

type Mat = [[f32; 4]; 4];

fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut r = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

/// Konstanten für den Shader: MVP und Drehung (Zeilenvektoren, `row_major`).
fn matrices(p: Pose, aspect: f32) -> [f32; 32] {
    let rx = |a: f32| [[1.0, 0.0, 0.0, 0.0], [0.0, a.cos(), a.sin(), 0.0], [0.0, -a.sin(), a.cos(), 0.0], [0.0, 0.0, 0.0, 1.0]];
    let ry = |a: f32| [[a.cos(), 0.0, -a.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [a.sin(), 0.0, a.cos(), 0.0], [0.0, 0.0, 0.0, 1.0]];
    // STL/3MF: rechtshändig mit z oben; Direct3D: linkshändig mit y oben. y und z tauschen
    // (Spiegelung), sonst erschiene das Modell seitenverkehrt.
    let swap = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let rot = mul(&mul(&swap, &ry(p.yaw)), &rx(p.pitch));
    // Kamera so weit weg, dass die Einheitskugel bei Zoom 1 ganz zu sehen ist (Öffnung 40°).
    let f = 1.0 / 20f32.to_radians().tan();
    let dist = 1.05 / 20f32.to_radians().sin() * (1.0 / aspect).max(1.0) / p.zoom.max(0.05);
    let (zn, zf) = (0.01, dist + 4.0);
    let q = zf / (zf - zn);
    let view = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, dist, 1.0]];
    let proj = [[f / aspect, 0.0, 0.0, 0.0], [0.0, f, 0.0, 0.0], [0.0, 0.0, q, 1.0], [0.0, 0.0, -q * zn, 0.0]];
    let mvp = mul(&mul(&rot, &view), &proj);
    let mut out = [0.0; 32];
    for (i, row) in mvp.iter().chain(rot.iter()).enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bildschirm-y und Tiefe eines Modellpunkts (z oben) in der Startansicht.
    fn project(v: [f32; 3]) -> (f32, f32) {
        let m = matrices(Pose::default(), 1.0);
        let c = |j: usize| v[0] * m[j] + v[1] * m[4 + j] + v[2] * m[8 + j] + m[12 + j];
        (c(1) / c(3), c(3))
    }

    #[test]
    fn start_view_from_above() {
        // Boden (z = 0): Der nähere Rand liegt im Bild tiefer als der fernere, man sieht also von oben.
        let pts = [[1.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0]].map(project);
        let near = pts.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let far = pts.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert!(near.0 < far.0, "nah {near:?}, fern {far:?}");
        // Die Spitze (z = 1) liegt über dem Fußpunkt.
        assert!(project([0.0, 0.0, 1.0]).0 > project([0.0, 0.0, 0.0]).0);
    }
}
