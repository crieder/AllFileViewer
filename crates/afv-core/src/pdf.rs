//! Schlanke PDFium-Anbindung: die DLL wird zur Laufzeit geladen, nur bei PDFs.
//!
//! PDFium ist nicht threadsicher. Alle Aufrufe laufen auf einem einzigen Thread;
//! `Pdfium` und `Document` sind deshalb nicht `Send`.

use crate::lang::t;
use crate::tr;
use std::ffi::{CString, c_char, c_int, c_uint, c_ulong, c_void};

use crate::select::TextLayer;
use std::fs::File;
use std::marker::PhantomData;
use std::path::Path;

type Doc = *mut c_void;
type Page = *mut c_void;
type Bitmap = *mut c_void;
type TextPage = *mut c_void;
type Search = *mut c_void;
type Form = *mut c_void;

#[repr(C)]
struct FileAccess {
    file_len: c_ulong,
    get_block: unsafe extern "C" fn(*mut c_void, c_ulong, *mut u8, c_ulong) -> c_int,
    param: *mut c_void,
}

/// FS_RECTF: PDF-Koordinaten, y nach oben.
#[repr(C)]
#[derive(Default)]
struct RectF {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[repr(C)]
#[derive(Default)]
struct SizeF {
    width: f32,
    height: f32,
}

const BITMAP_BGRA: c_int = 4;
const RENDER_ANNOT: c_int = 0x01;

macro_rules! api {
    ($($name:ident : fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Api { $($name: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)* }
        impl Api {
            unsafe fn load(lib: &Library) -> Result<Api, String> {
                Ok(Api { $($name: unsafe { std::mem::transmute(lib.sym(stringify!($name))?) },)* })
            }
        }
    };
}

api! {
    FPDF_InitLibrary: fn();
    FPDF_LoadCustomDocument: fn(*mut FileAccess, *const c_char) -> Doc;
    FPDF_CloseDocument: fn(Doc);
    FPDF_GetLastError: fn() -> c_ulong;
    FPDF_GetPageCount: fn(Doc) -> c_int;
    FPDF_GetPageSizeByIndexF: fn(Doc, c_int, *mut SizeF) -> c_int;
    FPDF_LoadPage: fn(Doc, c_int) -> Page;
    FPDF_ClosePage: fn(Page);
    FPDF_RenderPageBitmap: fn(Bitmap, Page, c_int, c_int, c_int, c_int, c_int, c_int);
    FPDFBitmap_CreateEx: fn(c_int, c_int, c_int, *mut c_void, c_int) -> Bitmap;
    FPDFBitmap_FillRect: fn(Bitmap, c_int, c_int, c_int, c_int, c_ulong) -> c_int;
    FPDFBitmap_Destroy: fn(Bitmap);
    FPDF_GetFormType: fn(Doc) -> c_int;
    FPDFDOC_InitFormFillEnvironment: fn(Doc, *mut c_void) -> Form;
    FPDFDOC_ExitFormFillEnvironment: fn(Form);
    FORM_OnAfterLoadPage: fn(Page, Form);
    FORM_OnBeforeClosePage: fn(Page, Form);
    FPDF_FFLDraw: fn(Form, Bitmap, Page, c_int, c_int, c_int, c_int, c_int, c_int);
    FPDF_GetMetaText: fn(Doc, *const c_char, *mut c_void, c_ulong) -> c_ulong;
    FPDFText_LoadPage: fn(Page) -> TextPage;
    FPDFText_ClosePage: fn(TextPage);
    FPDFText_FindStart: fn(TextPage, *const u16, c_ulong, c_int) -> Search;
    FPDFText_FindNext: fn(Search) -> c_int;
    FPDFText_GetSchResultIndex: fn(Search) -> c_int;
    FPDFText_GetSchCount: fn(Search) -> c_int;
    FPDFText_FindClose: fn(Search);
    FPDFText_CountRects: fn(TextPage, c_int, c_int) -> c_int;
    FPDFText_GetRect: fn(TextPage, c_int, *mut f64, *mut f64, *mut f64, *mut f64) -> c_int;
    FPDFText_CountChars: fn(TextPage) -> c_int;
    FPDFText_GetUnicode: fn(TextPage, c_int) -> c_uint;
    FPDFText_IsGenerated: fn(TextPage, c_int) -> c_int;
    FPDFText_GetLooseCharBox: fn(TextPage, c_int, *mut RectF) -> c_int;
}

/// `FPDF_FORMFILLINFO` (Version 1): PDFium zeichnet Formularfelder, auch das sichtbare Feld einer
/// Signatur, nur über eine Formularumgebung. AFV füllt nichts aus, die Rückrufe tun nichts.
/// Als Zeigerfeld: Version, dann die Rückrufe in der Reihenfolge von `fpdf_formfill.h`; der Rest bleibt leer.
fn form_info() -> Box<[usize; 48]> {
    type P = *mut c_void;
    #[repr(C)]
    struct SystemTime([u16; 8]);
    unsafe extern "C" fn invalidate(_: P, _: Page, _: f64, _: f64, _: f64, _: f64) {}
    unsafe extern "C" fn set_int(_: P, _: c_int) {}
    unsafe extern "C" fn set_timer(_: P, _: c_int, _: P) -> c_int {
        0
    }
    unsafe extern "C" fn local_time(_: P) -> SystemTime {
        SystemTime([0; 8])
    }
    unsafe extern "C" fn get_page(_: P, _: Doc, _: c_int) -> Page {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn current_page(_: P, _: Doc) -> Page {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn rotation(_: P, _: Page) -> c_int {
        0
    }
    unsafe extern "C" fn named_action(_: P, _: *const c_char) {}
    let mut i = Box::new([0usize; 48]);
    i[0] = 1;
    i[2] = invalidate as *const () as usize; // FFI_Invalidate
    i[4] = set_int as *const () as usize; // FFI_SetCursor
    i[5] = set_timer as *const () as usize; // FFI_SetTimer
    i[6] = set_int as *const () as usize; // FFI_KillTimer
    i[7] = local_time as *const () as usize; // FFI_GetLocalTime
    i[9] = get_page as *const () as usize; // FFI_GetPage
    i[10] = current_page as *const () as usize; // FFI_GetCurrentPage
    i[11] = rotation as *const () as usize; // FFI_GetRotation
    i[12] = named_action as *const () as usize; // FFI_ExecuteNamedAction
    i
}

/// Fundstelle einer Textsuche. Rechtecke in Punkt, Ursprung links oben.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: usize,
    /// Zeichenindex des Treffers auf der Seite.
    pub index: i32,
    pub rects: Vec<[f32; 4]>,
}

/// Trefferrechteck (PDF-Koordinaten, y nach oben) in Seitenkoordinaten (y nach unten).
/// PDFium liefert enge Glyphenkästen, die Ober- und Unterlängen sowie den Rand des letzten
/// Zeichens anschneiden: um einen Teil der Zeilenhöhe erweitern.
fn padded(l: f64, t: f64, r: f64, b: f64, page_h: f64) -> [f32; 4] {
    let h = (t - b).abs();
    let (px, py) = (h * 0.12, h * 0.18);
    [(l - px) as f32, (page_h - t - py) as f32, (r - l + 2.0 * px) as f32, (h + 2.0 * py) as f32]
}

/// Geladene PDFium-Bibliothek.
pub struct Pdfium {
    api: Api,
    _lib: Library,
    _not_send: PhantomData<*mut ()>,
}

impl Pdfium {
    /// Lädt `pdfium.dll` (bzw. `libpdfium.so`/`.dylib`) aus dem angegebenen Ordner.
    pub fn load(dir: &Path) -> Result<Pdfium, String> {
        let name = if cfg!(windows) {
            "pdfium.dll"
        } else if cfg!(target_os = "macos") {
            "libpdfium.dylib"
        } else {
            "libpdfium.so"
        };
        let lib = Library::open(&dir.join(name))?;
        let api = unsafe { Api::load(&lib)? };
        unsafe { (api.FPDF_InitLibrary)() };
        Ok(Pdfium { api, _lib: lib, _not_send: PhantomData })
    }

    /// Öffnet ein PDF. Die Datei wird blockweise gelesen, nicht komplett geladen.
    pub fn open<'a>(&'a self, path: &Path) -> Result<Document<'a>, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        let len = c_ulong::try_from(len).map_err(|_| t("PDF größer als 4 GB", "PDF larger than 4 GB").to_string())?;
        let mut reader = Box::new(file);
        let mut access = FileAccess {
            file_len: len,
            get_block: get_block,
            param: (&mut *reader as *mut File).cast(),
        };
        let empty = CString::default();
        let doc = unsafe { (self.api.FPDF_LoadCustomDocument)(&mut access, empty.as_ptr()) };
        if doc.is_null() {
            let code = unsafe { (self.api.FPDF_GetLastError)() };
            return Err(match code {
                2 => t("Datei nicht gefunden oder nicht lesbar", "File not found or not readable").into(),
                3 => t("Kein gültiges PDF", "Not a valid PDF").into(),
                4 => t("PDF ist kennwortgeschützt", "PDF is password-protected").into(),
                5 => t("PDF-Sicherheitsschema wird nicht unterstützt", "PDF security scheme is not supported").into(),
                _ => tr!("PDF kann nicht geöffnet werden (Fehler {code})", "PDF cannot be opened (error {code})"),
            });
        }
        let count = unsafe { (self.api.FPDF_GetPageCount)(doc) }.max(0);
        let mut sizes = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mut s = SizeF::default();
            unsafe { (self.api.FPDF_GetPageSizeByIndexF)(doc, i, &mut s) };
            sizes.push((s.width.max(1.0), s.height.max(1.0)));
        }
        // Nur PDFs mit Formular brauchen die Umgebung (0 = keines).
        let mut form_info = form_info();
        let form = unsafe {
            if (self.api.FPDF_GetFormType)(doc) == 0 { std::ptr::null_mut() } else { (self.api.FPDFDOC_InitFormFillEnvironment)(doc, form_info.as_mut_ptr().cast()) }
        };
        Ok(Document { pdf: self, doc, form, sizes, _form_info: form_info, _reader: reader })
    }
}

/// Offenes PDF. Seitengrößen in Punkt (1/72 Zoll).
pub struct Document<'a> {
    pdf: &'a Pdfium,
    doc: Doc,
    /// Formularumgebung, null ohne Formular.
    form: Form,
    pub sizes: Vec<(f32, f32)>,
    /// PDFium behält den Zeiger darauf bis zum Schließen.
    _form_info: Box<[usize; 48]>,
    _reader: Box<File>,
}

impl Document<'_> {
    /// Rendert eine Seite in ein BGRA-Bild (vormultipliziert, deckend weiß hinterlegt).
    pub fn render(&self, page: usize, width: u32, height: u32) -> Result<Vec<u8>, String> {
        let api = &self.pdf.api;
        let (w, h) = (width.max(1) as c_int, height.max(1) as c_int);
        let stride = w as usize * 4;
        let mut buf = vec![0u8; stride * h as usize];
        unsafe {
            let p = (api.FPDF_LoadPage)(self.doc, page as c_int);
            if p.is_null() {
                return Err(tr!("Seite {} kann nicht geladen werden", "Page {} cannot be loaded", page + 1));
            }
            let bmp = (api.FPDFBitmap_CreateEx)(w, h, BITMAP_BGRA, buf.as_mut_ptr().cast(), stride as c_int);
            if bmp.is_null() {
                (api.FPDF_ClosePage)(p);
                return Err(t("Zu wenig Speicher für die Seite", "Not enough memory for the page").into());
            }
            (api.FPDFBitmap_FillRect)(bmp, 0, 0, w, h, 0xFFFF_FFFF);
            (api.FPDF_RenderPageBitmap)(bmp, p, 0, 0, w, h, 0, RENDER_ANNOT);
            // Formularfelder (Signatur, Text, Kästchen) lässt FPDF_RenderPageBitmap aus.
            if !self.form.is_null() {
                (api.FORM_OnAfterLoadPage)(p, self.form);
                (api.FPDF_FFLDraw)(self.form, bmp, p, 0, 0, w, h, 0, RENDER_ANNOT);
                (api.FORM_OnBeforeClosePage)(p, self.form);
            }
            (api.FPDFBitmap_Destroy)(bmp);
            (api.FPDF_ClosePage)(p);
        }
        Ok(buf)
    }
}

impl Document<'_> {
    /// Metadaten wie „Title“ oder „Author“.
    pub fn meta(&self, tag: &str) -> Option<String> {
        let api = &self.pdf.api;
        let tag = CString::new(tag).ok()?;
        unsafe {
            let len = (api.FPDF_GetMetaText)(self.doc, tag.as_ptr(), std::ptr::null_mut(), 0) as usize;
            if len <= 2 {
                return None;
            }
            let mut buf = vec![0u16; len / 2];
            (api.FPDF_GetMetaText)(self.doc, tag.as_ptr(), buf.as_mut_ptr().cast(), len as c_ulong);
            let s = String::from_utf16_lossy(&buf[..buf.len() - 1]);
            let s = s.trim().to_string();
            (!s.is_empty()).then_some(s)
        }
    }

    /// Alle Treffer einer Seite (Groß-/Kleinschreibung egal).
    fn page_hits(&self, page: usize, query: &[u16]) -> Vec<Hit> {
        let api = &self.pdf.api;
        let mut hits = Vec::new();
        unsafe {
            let p = (api.FPDF_LoadPage)(self.doc, page as c_int);
            if p.is_null() {
                return hits;
            }
            let ph = self.sizes[page].1 as f64;
            let tp = (api.FPDFText_LoadPage)(p);
            if !tp.is_null() {
                let sh = (api.FPDFText_FindStart)(tp, query.as_ptr(), 0, 0);
                if !sh.is_null() {
                    while (api.FPDFText_FindNext)(sh) != 0 {
                        let index = (api.FPDFText_GetSchResultIndex)(sh);
                        let count = (api.FPDFText_GetSchCount)(sh);
                        let n = (api.FPDFText_CountRects)(tp, index, count);
                        let mut rects = Vec::new();
                        for r in 0..n.max(0) {
                            let (mut l, mut t, mut rr, mut b) = (0.0, 0.0, 0.0, 0.0);
                            if (api.FPDFText_GetRect)(tp, r, &mut l, &mut t, &mut rr, &mut b) != 0 {
                                rects.push(padded(l, t, rr, b, ph));
                            }
                        }
                        hits.push(Hit { page, index, rects });
                    }
                    (api.FPDFText_FindClose)(sh);
                }
                (api.FPDFText_ClosePage)(tp);
            }
            (api.FPDF_ClosePage)(p);
        }
        hits
    }

    /// Textebene einer Seite: jedes Zeichen mit seinem Kasten (Zeilenhöhe) in Punkt.
    /// Von PDFium erzeugte Zeichen (Zeilenwechsel, Leerzeichen) haben keine Lage.
    pub fn text_layer(&self, page: usize) -> TextLayer {
        let api = &self.pdf.api;
        let mut out = TextLayer::default();
        let Some(&(_, ph)) = self.sizes.get(page) else { return out };
        unsafe {
            let p = (api.FPDF_LoadPage)(self.doc, page as c_int);
            if p.is_null() {
                return out;
            }
            let tp = (api.FPDFText_LoadPage)(p);
            if !tp.is_null() {
                let n = (api.FPDFText_CountChars)(tp).max(0);
                for i in 0..n {
                    let c = char::from_u32((api.FPDFText_GetUnicode)(tp, i)).unwrap_or('\u{FFFD}');
                    let mut r = RectF::default();
                    let b = if (api.FPDFText_IsGenerated)(tp, i) == 0 && (api.FPDFText_GetLooseCharBox)(tp, i, &mut r) != 0 {
                        [r.left, ph - r.top, r.right - r.left, r.top - r.bottom]
                    } else {
                        [0.0; 4]
                    };
                    out.push(c, b);
                }
                (api.FPDFText_ClosePage)(tp);
            }
            (api.FPDF_ClosePage)(p);
        }
        out
    }

    /// Nächster (bzw. voriger) Treffer nach Seite `page` und Zeichenindex `index`
    /// (`index = -1`: ab Seitenanfang). Sucht einmal rundum durch das Dokument.
    pub fn find(&self, query: &str, page: usize, index: i32, forward: bool) -> Option<Hit> {
        let q: Vec<u16> = query.encode_utf16().chain(Some(0)).collect();
        if q.len() <= 1 || self.sizes.is_empty() {
            return None;
        }
        let n = self.sizes.len();
        let page = page.min(n - 1);
        for step in 0..=n {
            let p = if forward { (page + step) % n } else { (page + n - step % n) % n };
            let hits = self.page_hits(p, &q);
            let pick = match (step, forward) {
                (0, true) => hits.into_iter().find(|h| h.index > index),
                (0, false) => hits.into_iter().filter(|h| index < 0 || h.index < index).last(),
                (_, true) if step == n => hits.into_iter().find(|h| h.index <= index),
                (_, true) => hits.into_iter().next(),
                (_, false) if step == n => hits.into_iter().filter(|h| h.index >= index).last(),
                (_, false) => hits.into_iter().last(),
            };
            if pick.is_some() {
                return pick;
            }
        }
        None
    }
}

impl Drop for Document<'_> {
    fn drop(&mut self) {
        unsafe {
            if !self.form.is_null() {
                (self.pdf.api.FPDFDOC_ExitFormFillEnvironment)(self.form);
            }
            (self.pdf.api.FPDF_CloseDocument)(self.doc);
        }
    }
}

unsafe extern "C" fn get_block(param: *mut c_void, pos: c_ulong, buf: *mut u8, size: c_ulong) -> c_int {
    let file = unsafe { &*(param as *const File) };
    let out = unsafe { std::slice::from_raw_parts_mut(buf, size as usize) };
    read_exact_at(file, out, pos as u64).is_ok() as c_int
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut pos: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_read(buf, pos)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                buf = &mut buf[n..];
                pos += n as u64;
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], pos: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, pos)
}

// ---------------------------------------------------------------------------
// Minimaler DLL-Lader ohne Fremd-Crate.

struct Library(*mut c_void);

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
        pub fn GetProcAddress(lib: *mut c_void, name: *const u8) -> *mut c_void;
        pub fn FreeLibrary(lib: *mut c_void) -> i32;
    }
}

#[cfg(unix)]
mod sys {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        pub fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn dlclose(lib: *mut c_void) -> c_int;
    }
}

impl Library {
    #[cfg(windows)]
    fn open(path: &Path) -> Result<Library, String> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let h = unsafe { sys::LoadLibraryW(wide.as_ptr()) };
        if h.is_null() {
            return Err(tr!("{} fehlt oder lässt sich nicht laden", "{} is missing or cannot be loaded", path.display()));
        }
        Ok(Library(h))
    }

    #[cfg(unix)]
    fn open(path: &Path) -> Result<Library, String> {
        use std::os::unix::ffi::OsStrExt;
        let c = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let h = unsafe { sys::dlopen(c.as_ptr(), 2 /* RTLD_NOW */) };
        if h.is_null() {
            return Err(tr!("{} fehlt oder lässt sich nicht laden", "{} is missing or cannot be loaded", path.display()));
        }
        Ok(Library(h))
    }

    fn sym(&self, name: &str) -> Result<*mut c_void, String> {
        let c = CString::new(name).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let p = unsafe { sys::GetProcAddress(self.0, c.as_ptr().cast()) };
        #[cfg(unix)]
        let p = unsafe { sys::dlsym(self.0, c.as_ptr()) };
        if p.is_null() { Err(tr!("PDFium-Funktion {name} fehlt", "PDFium function {name} is missing")) } else { Ok(p) }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            sys::FreeLibrary(self.0);
        }
        #[cfg(unix)]
        unsafe {
            sys::dlclose(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sichtbares Signaturfeld (rot) auf leerer Seite: muss im Bild stehen. Braucht `vendor/pdfium`
    /// (holt tools/build.ps1).
    #[test]
    fn signature_field_is_drawn() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium/bin");
        if !dir.join("pdfium.dll").exists() {
            eprintln!("ohne pdfium.dll übersprungen");
            return;
        }
        let ap = "1 0 0 rg 0 0 50 20 re f";
        let objs = [
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R]/SigFlags 3>>>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Annots[4 0 R]>>".to_string(),
            "<</Type/Annot/Subtype/Widget/FT/Sig/T(Signatur)/F 132/Rect[10 10 60 30]/P 3 0 R/AP<</N 5 0 R>>>>".to_string(),
            format!("<</Type/XObject/Subtype/Form/BBox[0 0 50 20]/Length {}>>stream\n{ap}\nendstream", ap.len()),
        ];
        let mut pdf = String::from("%PDF-1.7\n");
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(pdf.len());
            pdf += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let xref = pdf.len();
        pdf += "xref\n0 6\n0000000000 65535 f \n";
        for o in offs {
            pdf += &format!("{o:010} 00000 n \n");
        }
        pdf += &format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n");
        let file = std::env::temp_dir().join(format!("afv-signatur-{}.pdf", std::process::id()));
        std::fs::write(&file, pdf).unwrap();
        let lib = Pdfium::load(&dir).unwrap();
        let doc = lib.open(&file).unwrap();
        // Zweimal: Die Formularumgebung muss mehrere Seitenaufrufe aushalten.
        for _ in 0..2 {
            let img = doc.render(0, 100, 100).unwrap();
            let at = |x: usize, y: usize| <[u8; 3]>::try_from(&img[(y * 100 + x) * 4..][..3]).unwrap();
            assert_eq!(at(35, 80), [0, 0, 255]);
            assert_eq!(at(35, 20), [255, 255, 255]);
        }
        drop(doc);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn hit_rect_padded() {
        // Zeile 10 pt hoch, Seite 100 pt: oben bei 80 pt → y = 20 pt (minus Rand).
        let r = padded(10.0, 80.0, 30.0, 70.0, 100.0);
        for (a, b) in r.iter().zip([8.8, 18.2, 22.4, 13.6]) {
            assert!((a - b).abs() < 1e-4, "{r:?}");
        }
    }
}
