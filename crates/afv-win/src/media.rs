//! Video und Audio über Media Foundation (Teil von Windows): erstes Bild bzw. Wellenform, danach
//! die Wiedergabe mit der Media Engine (Videobilder direkt in eine GPU-Textur).
//!
//! Die DLLs werden erst beim ersten Medium geladen, damit der Start nichts davon merkt.
//! Audio dekodiert ein eigener Thread; die Wellenform wächst dabei sichtbar mit.

use afv_core::lang::t;
use afv_core::tr;
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use afv_core::wave::{BLOCK, Wave};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BSTR, GUID, HRESULT, HSTRING, Interface, PCWSTR, implement, s, w};

use crate::gpu::{Bitmap, Gpu};

use crate::decode::{DocId, Output, Sink};

type Res<T> = Result<T, String>;

fn err(e: windows::core::Error) -> String {
    e.message().to_string()
}

struct Mf {
    attributes: unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT,
    media_type: unsafe extern "system" fn(*mut *mut c_void) -> HRESULT,
    reader: unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT,
    dxgi_manager: unsafe extern "system" fn(*mut u32, *mut *mut c_void) -> HRESULT,
}

fn mf() -> Res<&'static Mf> {
    static MF: OnceLock<Option<Mf>> = OnceLock::new();
    MF.get_or_init(|| unsafe {
        let plat = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let rw = LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let startup: unsafe extern "system" fn(u32, u32) -> HRESULT = std::mem::transmute(GetProcAddress(plat, s!("MFStartup"))?);
        startup(MF_VERSION, MFSTARTUP_FULL).ok().ok()?;
        Some(Mf {
            attributes: std::mem::transmute(GetProcAddress(plat, s!("MFCreateAttributes"))?),
            media_type: std::mem::transmute(GetProcAddress(plat, s!("MFCreateMediaType"))?),
            reader: std::mem::transmute(GetProcAddress(rw, s!("MFCreateSourceReaderFromURL"))?),
            dxgi_manager: std::mem::transmute(GetProcAddress(plat, s!("MFCreateDXGIDeviceManager"))?),
        })
    })
    .as_ref()
    .ok_or_else(|| t("Media Foundation fehlt (Windows N: „Media Feature Pack“ installieren)", "Media Foundation is missing (Windows N: install the “Media Feature Pack”)").into())
}

/// Leser für genau eine Spur (erste Video- bzw. Audiospur) im gewünschten Format.
fn reader(path: &Path, stream: MF_SOURCE_READER_CONSTANTS, major: &GUID, sub: &GUID) -> Res<IMFSourceReader> {
    let mf = mf()?;
    let video = stream == MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    unsafe {
        // Video: Farbraumwandlung in RGB32 durch den Leser.
        let attrs = if video {
            let mut raw = std::ptr::null_mut();
            (mf.attributes)(&mut raw, 1).ok().map_err(err)?;
            let a = IMFAttributes::from_raw(raw);
            a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).map_err(err)?;
            Some(a)
        } else {
            None
        };
        let url = HSTRING::from(path.as_os_str());
        let mut raw = std::ptr::null_mut();
        (mf.reader)(PCWSTR(url.as_ptr()), attrs.as_ref().map_or(std::ptr::null_mut(), |a| a.as_raw()), &mut raw).ok().map_err(err)?;
        let r = IMFSourceReader::from_raw(raw);
        let s = stream.0 as u32;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(err)?;
        r.SetStreamSelection(s, true).map_err(|_| if video { t("Keine Videospur", "No video track") } else { t("Keine Audiospur", "No audio track") }.to_string())?;
        let mut raw = std::ptr::null_mut();
        (mf.media_type)(&mut raw).ok().map_err(err)?;
        let mt = IMFMediaType::from_raw(raw);
        mt.SetGUID(&MF_MT_MAJOR_TYPE, major).map_err(err)?;
        mt.SetGUID(&MF_MT_SUBTYPE, sub).map_err(err)?;
        r.SetCurrentMediaType(s, None, &mt).map_err(|e| tr!("Format nicht lesbar: {}", "Format not readable: {}", err(e)))?;
        Ok(r)
    }
}

/// Spieldauer in Sekunden, wenn die Quelle sie kennt.
fn duration(r: &IMFSourceReader) -> Option<f64> {
    unsafe {
        let pv = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok()?;
        // VT_UI8 (21): Wert in 100 ns ab Byte 8; nichts freizugeben.
        let p = &pv as *const _ as *const u8;
        (*(p as *const u16) == 21).then(|| *(p.add(8) as *const u64) as f64 / 1e7)
    }
}

/// Spielzeit lesbar (m:ss bzw. h:mm:ss).
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

// ---------------------------------------------------------------------------
// Video

/// Erstes Bild als PBGRA (deckend) mit Angaben für die Dateiinformationen.
pub fn first_frame(path: &Path) -> Res<(u32, u32, Vec<u8>, Vec<(String, String)>)> {
    let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    let r = reader(path, vs, &MFMediaType_Video, &MFVideoFormat_RGB32)?;
    let s = vs.0 as u32;
    unsafe {
        for _ in 0..200 {
            let (mut flags, mut sample) = (0u32, None);
            r.ReadSample(s, 0, None, Some(&mut flags), None, Some(&mut sample)).map_err(err)?;
            if let Some(sample) = sample {
                let (w, h, out) = copy_frame(&r, s, &sample)?;
                let mut info = vec![(t("Abmessungen", "Dimensions").to_string(), format!("{w} × {h} px"))];
                if let Some(d) = duration(&r) {
                    info.push((t("Dauer", "Duration").into(), clock(d)));
                }
                return Ok((w, h, out, info));
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                break;
            }
        }
        Err(t("Kein Videobild lesbar", "No readable video frame").into())
    }
}

/// Bild aus dem Puffer holen; Größe und Schrittweite gelten erst jetzt (der Decoder legt sie
/// oft mit dem ersten Bild fest).
fn copy_frame(r: &IMFSourceReader, s: u32, sample: &IMFSample) -> Res<(u32, u32, Vec<u8>)> {
    unsafe {
        let mt = r.GetCurrentMediaType(s).map_err(err)?;
        let size = mt.GetUINT64(&MF_MT_FRAME_SIZE).map_err(err)?;
        let (fw, fh) = ((size >> 32) as u32, size as u32);
        if fw == 0 || fh == 0 || fw > 16384 || fh > 16384 {
            return Err(tr!("Ungültige Bildgröße {fw} × {fh}", "Invalid image size {fw} × {fh}"));
        }
        let stride = mt.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or(fw as i32 * 4);
        // Sichtbarer Ausschnitt (z. B. 1080 von 1088 Zeilen).
        let mut area = [0u8; 16];
        let (mut x0, mut y0, mut w, mut h) = (0, 0, fw, fh);
        if mt.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).is_ok() {
            let v = |o: usize| i16::from_le_bytes([area[o + 2], area[o + 3]]) as i32;
            let n = |o: usize| i32::from_le_bytes([area[o], area[o + 1], area[o + 2], area[o + 3]]);
            let (ax, ay, aw, ah) = (v(0), v(4), n(8), n(12));
            if ax >= 0 && ay >= 0 && aw > 0 && ah > 0 && ax + aw <= fw as i32 && ay + ah <= fh as i32 {
                (x0, y0, w, h) = (ax as u32, ay as u32, aw as u32, ah as u32);
            }
        }
        let buf = sample.ConvertToContiguousBuffer().map_err(err)?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
        buf.Lock(&mut p, None, Some(&mut len)).map_err(err)?;
        let pitch = stride.unsigned_abs() as usize;
        let need = pitch * (fh as usize - 1) + fw as usize * 4;
        let out = (pitch >= fw as usize * 4 && len as usize >= need).then(|| {
            let src = std::slice::from_raw_parts(p, len as usize);
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in y0..y0 + h {
                // Negative Schrittweite: unterste Zeile zuerst im Speicher.
                let row = if stride < 0 { fh - 1 - y } else { y } as usize;
                let o = row * pitch + x0 as usize * 4;
                out.extend_from_slice(&src[o..o + w as usize * 4]);
            }
            // RGB32 hat kein Alpha: deckend setzen.
            out.chunks_exact_mut(4).for_each(|px| px[3] = 255);
            out
        });
        let _ = buf.Unlock();
        Ok((w, h, out.ok_or(t("Videobild unvollständig", "Incomplete video frame"))?))
    }
}

// ---------------------------------------------------------------------------
// Audio

#[derive(Default)]
struct Shared {
    wave: Wave,
    /// Erwartete Blöcke laut Dauer: die Wellenform füllt sich von links.
    total: usize,
}

pub struct Audio {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Audio {
    /// Datei prüfen und im Hintergrund dekodieren; Angaben und Zwischenstände gehen an `sink`.
    pub fn start(path: &Path, doc: DocId, sink: Sink) -> Res<Audio> {
        // Fehlt der Codec, soll das als Fehler erscheinen, nicht als leere Wellenform.
        drop(reader(path, MF_SOURCE_READER_FIRST_AUDIO_STREAM, &MFMediaType_Audio, &MFAudioFormat_Float)?);
        let path = path.to_path_buf();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (sh, c) = (shared.clone(), cancel.clone());
        let spawned = std::thread::Builder::new().name("audio".into()).spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            if let Err(error) = decode(&path, &sh, &c, &sink, doc) {
                sink.send(Output::Failed { doc, error });
            }
            unsafe { CoUninitialize() };
        });
        spawned.map_err(|e| e.to_string())?;
        Ok(Audio { shared, cancel })
    }

    pub fn render(&self, w: u32, h: u32) -> Vec<u8> {
        let s = self.shared.lock().unwrap();
        s.wave.render(w, h, s.total)
    }
}

fn decode(path: &Path, shared: &Mutex<Shared>, cancel: &AtomicBool, sink: &Sink, doc: DocId) -> Res<()> {
    let st = MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    let r = reader(path, st, &MFMediaType_Audio, &MFAudioFormat_Float)?;
    let s = st.0 as u32;
    let (rate, channels) = unsafe {
        let mt = r.GetCurrentMediaType(s).map_err(err)?;
        (mt.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0), mt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(1))
    };
    let secs = duration(&r);
    {
        let mut sh = shared.lock().unwrap();
        sh.wave = Wave::new(channels);
        sh.total = secs.map_or(0, |d| (d * rate as f64 / BLOCK as f64).ceil() as usize);
    }
    let mut info = vec![(t("Abtastrate", "Sample rate").to_string(), afv_core::lang::decimal(format!("{} kHz", rate as f64 / 1000.0))), (t("Kanäle", "Channels").into(), channels.to_string())];
    if let Some(d) = secs {
        info.insert(0, (t("Dauer", "Duration").into(), clock(d)));
    }
    sink.send(Output::Info { doc, lines: info });
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let (mut flags, mut sample) = (0u32, None);
        unsafe { r.ReadSample(s, 0, None, Some(&mut flags), None, Some(&mut sample)).map_err(err)? };
        if let Some(sample) = sample {
            unsafe {
                let buf = sample.ConvertToContiguousBuffer().map_err(err)?;
                let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                buf.Lock(&mut p, None, Some(&mut len)).map_err(err)?;
                let data = std::slice::from_raw_parts(p as *const f32, len as usize / 4);
                shared.lock().unwrap().wave.push(data);
                let _ = buf.Unlock();
            }
        }
        if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
            break;
        }
        // Zwischenstand zeigen.
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            sink.send(Output::Refresh { doc });
        }
    }
    {
        let mut sh = shared.lock().unwrap();
        sh.wave.finish();
        sh.total = sh.wave.peaks.len();
    }
    sink.send(Output::Refresh { doc });
    Ok(())
}

// ---------------------------------------------------------------------------
// Wiedergabe

/// Allgemeine Meldung; der Text von Windows steht nur im Zeitprotokoll (`AFV_TIMING`).
pub fn failed() -> &'static str {
    t("Wiedergabe nicht möglich", "Can't play this file")
}

/// Gibt es ein Gerät für die Tonausgabe?
fn audio_device() -> bool {
    unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole)).is_ok() }
}

/// Zustand, den die Media Engine von ihrem eigenen Thread aus meldet.
#[derive(Default)]
struct Events {
    error: Mutex<Option<&'static str>>,
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    events: Arc<Events>,
    sink: Sink,
    doc: DocId,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _param1: usize, param2: u32) -> windows::core::Result<()> {
        let e = MF_MEDIA_ENGINE_EVENT(event as i32);
        if e == MF_MEDIA_ENGINE_EVENT_ERROR {
            let hr = HRESULT(param2 as i32);
            crate::timing::event(&format!("wiedergabe {:08x} {}", hr.0, windows::core::Error::from_hresult(hr).message()));
            let mute = matches!(hr, MF_E_CANNOT_CREATE_SINK | MF_E_NO_AUDIO_PLAYBACK_DEVICE) && !audio_device();
            *self.events.error.lock().unwrap() = Some(if mute { t("Wiedergabe nicht möglich: kein Audiogerät gefunden", "Can't play: no audio device found") } else { failed() });
        }
        // Fenster neu zeichnen lassen (Ende, erstes Bild, Fehler, Dauer bekannt).
        if matches!(e, MF_MEDIA_ENGINE_EVENT_ERROR | MF_MEDIA_ENGINE_EVENT_ENDED | MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA | MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY | MF_MEDIA_ENGINE_EVENT_PLAYING | MF_MEDIA_ENGINE_EVENT_PAUSE) {
            self.sink.send(Output::Media { doc: self.doc });
        }
        Ok(())
    }
}

/// Laufende Wiedergabe einer Datei; startet sofort. Ende der Lebenszeit beendet sie.
pub struct Player {
    engine: IMFMediaEngine,
    events: Arc<Events>,
    video: bool,
    /// Zieltextur der Videobilder und dieselbe als Direct2D-Bitmap.
    target: Option<(ID3D11Texture2D, Bitmap, u32, u32)>,
    /// Die Textur enthält ein Videobild (vorher bleibt das erste Bild aus `first_frame` stehen).
    shown: bool,
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}

impl Player {
    /// Video mit `device` (GPU des Fensters), Audio ohne.
    pub fn start(path: &Path, device: Option<&ID3D11Device>, doc: DocId, sink: Sink) -> Res<Player> {
        let mf = mf()?;
        let events = Arc::new(Events::default());
        unsafe {
            let mut raw = std::ptr::null_mut();
            (mf.attributes)(&mut raw, 3).ok().map_err(err)?;
            let attrs = IMFAttributes::from_raw(raw);
            let notify: IMFMediaEngineNotify = Notify { events: events.clone(), sink, doc }.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify).map_err(err)?;
            let flags = match device {
                Some(dev) => {
                    let (mut token, mut raw) = (0u32, std::ptr::null_mut());
                    (mf.dxgi_manager)(&mut token, &mut raw).ok().map_err(err)?;
                    let manager = IMFDXGIDeviceManager::from_raw(raw);
                    manager.ResetDevice(dev, token).map_err(|e| tr!("Videowiedergabe nicht möglich: {}", "Video playback not possible: {}", err(e)))?;
                    attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager).map_err(err)?;
                    attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32).map_err(err)?;
                    0
                }
                None => MF_MEDIA_ENGINE_AUDIOONLY.0 as u32,
            };
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let engine = factory.CreateInstance(flags, &attrs).map_err(err)?;
            engine.SetSource(&BSTR::from(path.to_string_lossy().as_ref())).map_err(err)?;
            engine.Play().map_err(err)?;
            Ok(Player { engine, events, video: device.is_some(), target: None, shown: false })
        }
    }

    /// Leertaste: anhalten bzw. weiterspielen.
    pub fn toggle(&self) {
        unsafe {
            let _ = if self.engine.IsPaused().as_bool() { self.engine.Play() } else { self.engine.Pause() };
        }
    }

    /// An die Stelle `secs` springen (auch nach dem Ende).
    pub fn seek(&self, secs: f64) {
        unsafe {
            let _ = self.engine.SetCurrentTime(secs);
        }
    }

    /// Wiedergabegeschwindigkeit (1 = normal).
    pub fn rate(&self) -> f64 {
        let r = unsafe { self.engine.GetPlaybackRate() };
        if r.is_finite() && r > 0.0 { r } else { 1.0 }
    }

    pub fn set_rate(&self, r: f64) {
        unsafe {
            let _ = self.engine.SetDefaultPlaybackRate(r);
            let _ = self.engine.SetPlaybackRate(r);
        }
    }

    pub fn ended(&self) -> bool {
        unsafe { self.engine.IsEnded().as_bool() }
    }

    pub fn playing(&self) -> bool {
        unsafe { !self.engine.IsPaused().as_bool() && !self.engine.IsEnded().as_bool() }
    }

    /// Aktuelle Stelle und Dauer in Sekunden (Dauer `None`, solange unbekannt).
    pub fn position(&self) -> (f64, Option<f64>) {
        unsafe {
            let d = self.engine.GetDuration();
            (self.engine.GetCurrentTime(), (d.is_finite() && d > 0.0).then_some(d))
        }
    }

    /// Meldung für die Statuszeile, wenn die Wiedergabe gescheitert ist.
    pub fn error(&self) -> Option<&'static str> {
        *self.events.error.lock().unwrap()
    }

    /// Videobild für dieses Bild holen (nur wenn ein neues da ist) und als Bitmap liefern.
    pub fn frame(&mut self, gpu: &Gpu) -> Option<Bitmap> {
        if !self.video {
            return None;
        }
        unsafe {
            let mut pts = 0i64;
            let fresh = (Interface::vtable(&self.engine).OnVideoStreamTick)(self.engine.as_raw(), &mut pts) == HRESULT(0);
            let (mut w, mut h) = (0u32, 0u32);
            if self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_err() || w == 0 || h == 0 {
                return None;
            }
            if self.target.as_ref().is_none_or(|t| (t.2, t.3) != (w, h)) {
                self.target = make_target(gpu, w, h).ok();
                self.shown = false;
                if self.target.is_none() {
                    return None;
                }
            }
            let (tex, bmp, _, _) = self.target.as_ref()?;
            if fresh {
                let r = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
                self.shown |= self.engine.TransferVideoFrame(tex, None, &r, None).is_ok();
            }
            self.shown.then(|| bmp.clone())
        }
    }
}

/// Textur in Videogröße, beschreibbar von der Media Engine, lesbar für Direct2D.
fn make_target(gpu: &Gpu, w: u32, h: u32) -> windows::core::Result<(ID3D11Texture2D, Bitmap, u32, u32)> {
    let desc = D3D11_TEXTURE2D_DESC {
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
    unsafe {
        let mut tex = None;
        gpu.d3d.CreateTexture2D(&desc, None, Some(&mut tex))?;
        let tex = tex.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
        let surface: IDXGISurface = tex.cast()?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bmp = gpu.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
        Ok((tex, bmp, w, h))
    }
}
