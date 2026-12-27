//! STEP und IFC über das Hilfsprogramm afv-cad.exe (im Ordner der Exe): eigener Prozess in einem
//! Job mit Speichergrenze, der mit dem Viewer endet, dazu ein Zeitlimit. Stürzt das Hilfsprogramm
//! bei einer fehlerhaften Datei ab, meldet der Viewer nur „nicht darstellbar“.

use afv_core::lang::t;
use afv_core::tr;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use afv_core::mesh::Mesh;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::WaitForSingleObject;

const HELPER: &str = "afv-cad.exe";
/// Höchstens so lange und so viel Speicher; große Baugruppen brauchen beides.
const TIMEOUT_MS: u32 = 90_000;
const MEMORY: usize = 3 << 30;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn load(path: &Path) -> Result<Mesh, String> {
    static N: AtomicU32 = AtomicU32::new(0);
    let exe = crate::shell::exe_dir().join(HELPER);
    if !exe.is_file() {
        return Err(tr!("{HELPER} fehlt im Programmordner", "{HELPER} is missing in the program folder"));
    }
    let out = std::env::temp_dir().join(format!("afv-cad-{}-{}.bin", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let result = run(&exe, path, &out);
    let _ = std::fs::remove_file(&out);
    result
}

fn run(exe: &Path, path: &Path, out: &Path) -> Result<Mesh, String> {
    let mut child = Command::new(exe)
        .arg(path)
        .arg(out)
        .env(afv_core::lang::ENV, if afv_core::lang::english() { "en" } else { "de" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| tr!("{HELPER} startet nicht: {e}", "{HELPER} does not start: {e}"))?;
    let process = HANDLE(child.as_raw_handle());
    // Job: Speichergrenze, und der Prozess endet spätestens mit dem Job (auch wenn der Viewer endet).
    let job = unsafe { CreateJobObjectW(None, None) }.ok();
    if let Some(job) = job {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        info.ProcessMemoryLimit = MEMORY;
        unsafe {
            let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            let _ = AssignProcessToJobObject(job, process);
        }
    }
    let finished = unsafe { WaitForSingleObject(process, TIMEOUT_MS) } == WAIT_OBJECT_0;
    if !finished {
        let _ = child.kill();
    }
    let status = child.wait().ok();
    if let Some(job) = job {
        unsafe {
            let _ = CloseHandle(job);
        }
    }
    let mut msg = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut msg);
    }
    match status {
        _ if !finished => Err(t("Nicht darstellbar: Die Zerlegung dauert zu lange", "Cannot be displayed: tessellation takes too long").into()),
        Some(s) if s.success() => afv_core::mesh::read_tris(&std::fs::read(out).map_err(|e| e.to_string())?),
        _ if !msg.trim().is_empty() => Err(tr!("Nicht darstellbar: {}", "Cannot be displayed: {}", msg.trim().trim_start_matches("Nicht darstellbar: "))),
        _ => Err(t("Nicht darstellbar: Die Datei ließ sich nicht zerlegen", "Cannot be displayed: the file could not be tessellated").into()),
    }
}
