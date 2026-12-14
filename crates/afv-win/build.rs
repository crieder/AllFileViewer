//! Bettet das App-Icon ein: assets/app.rc mit rc.exe aus dem Windows SDK übersetzen.
//! Ohne Fremd-Crate; fehlt rc.exe, wird ohne Icon gebaut (mit Warnung).

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    println!("cargo:rerun-if-changed={}", assets.join("app.rc").display());
    println!("cargo:rerun-if-changed={}", assets.join("allfileviewer.ico").display());
    println!("cargo:rerun-if-changed={}", assets.join("app.manifest").display());
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe nicht gefunden, Build ohne Icon");
        return;
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.res");
    let ok = Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&out)
        .arg(assets.join("app.rc"))
        .current_dir(&assets)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else {
        println!("cargo:warning=rc.exe fehlgeschlagen, Build ohne Icon");
    }
}

fn find_rc() -> Option<PathBuf> {
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&base).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    versions.sort();
    versions.into_iter().rev().map(|v| v.join(r"x64\rc.exe")).find(|p| p.exists())
}
