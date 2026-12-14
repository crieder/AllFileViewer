//! Sortierung wie im Explorer: Ist der Ordner in einem Explorer-Fenster offen,
//! wird genau dessen Reihenfolge übernommen (Sortierspalte, Richtung, Gruppen).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IServiceProvider};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Shell::*;
use windows::core::Interface;

pub(crate) fn item_path(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let p = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const _));
        Some(p)
    }
}

/// Alle offenen Explorer-Ansichten (je Fenster bzw. Tab). Muss auf einem Thread mit COM laufen.
pub(crate) fn browsers() -> Vec<IShellBrowser> {
    let mut out = Vec::new();
    unsafe {
        let Ok(windows) = CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_LOCAL_SERVER) else { return out };
        for i in 0..windows.Count().unwrap_or(0) {
            let mut index = VARIANT::default();
            (*index.Anonymous.Anonymous).vt = VT_I4;
            (*index.Anonymous.Anonymous).Anonymous.lVal = i;
            let Ok(disp) = windows.Item(&index) else { continue };
            let Ok(sp) = disp.cast::<IServiceProvider>() else { continue };
            if let Ok(browser) = sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) {
                out.push(browser);
            }
        }
    }
    out
}

/// Reihenfolge der Dateien im Explorer-Fenster, das `folder` zeigt (falls offen).
/// Muss auf einem Thread mit COM laufen.
pub fn view_order(folder: &Path) -> Option<Vec<PathBuf>> {
    unsafe {
        for browser in browsers() {
            let Ok(view) = browser.QueryActiveShellView() else { continue };
            let Ok(fv) = view.cast::<IFolderView>() else { continue };
            let Ok(shown) = fv.GetFolder::<IShellItem>() else { continue };
            let Some(p) = item_path(&shown) else { continue };
            if !p.as_os_str().eq_ignore_ascii_case(folder.as_os_str()) {
                continue;
            }
            let items: IShellItemArray = fv.Items(_SVGIO(SVGIO_ALLVIEW.0 | SVGIO_FLAG_VIEWORDER.0)).ok()?;
            let n = items.GetCount().ok()?;
            let mut out = Vec::with_capacity(n as usize);
            for k in 0..n {
                if let Some(p) = items.GetItemAt(k).ok().as_ref().and_then(item_path) {
                    out.push(p);
                }
            }
            return Some(out);
        }
        None
    }
}
