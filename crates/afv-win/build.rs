//! Bettet App-Icon, Manifest und Versionsinfo ein: assets/app.rc mit rc.exe aus dem Windows SDK
//! übersetzen. Die Versionsinfo (Name im „Öffnen mit“-Dialog, Version in den Dateieigenschaften)
//! kommt aus Cargo.toml über das erzeugte version.h.
//! Ohne Fremd-Crate; fehlt rc.exe, wird ohne Icon gebaut (mit Warnung).

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    println!("cargo:rerun-if-changed={}", assets.join("app.rc").display());
    println!("cargo:rerun-if-changed={}", assets.join("allroundfileviewer.ico").display());
    println!("cargo:rerun-if-changed={}", assets.join("app.manifest").display());
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe nicht gefunden, Build ohne Icon");
        return;
    };
    let dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // 0.1.0-rc.2 -> 0,1,0,0 (Zahlenteil) und "0.1.0-rc.2" (Text)
    let ver = env!("CARGO_PKG_VERSION");
    let num: Vec<&str> = ver.split(['.', '-']).take(3).collect();
    let header = format!("#define AFV_VER_NUM {},0\n#define AFV_VER_STR \"{ver}\"\n", num.join(","));
    std::fs::write(dir.join("version.h"), header).unwrap();
    let out = dir.join("app.res");
    let ok = Command::new(rc)
        .args(["/nologo", "/i"])
        .arg(&dir)
        .arg("/fo")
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
