//! The queue: download, check the signature, install, clean up.

use crate::{apps::{App, Kind, APPS}, net, sign};
use std::{ffi::OsStr, fs, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, time::{Duration, SystemTime}};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_OBJECT_0},
    System::Threading::{GetExitCodeProcess, WaitForSingleObject},
    UI::{Shell::*, WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL}},
};

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Idle,
    Wait,
    Load(Option<u8>),
    Check,
    Install,
    Done,
    /// Short text for the row and details for the tooltip.
    Fail(&'static str, String),
}

const PREFIX: &str = "f_installer-";

pub fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("{PREFIX}{}", std::process::id()))
}

/// Removes leftovers of runs interrupted more than a day ago.
pub fn clean_stale() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else { return };
    for e in entries.flatten() {
        let ours = e.file_name().to_str().and_then(|n| n.strip_prefix(PREFIX)).is_some_and(|n| n.parse::<u32>().is_ok());
        let old = e.metadata().and_then(|m| m.modified()).ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d > Duration::from_secs(86_400));
        if ours && old {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Handles the chosen programs one by one. One failure does not stop the rest.
pub fn run(ids: &[usize], execute: bool, report: impl Fn(usize, Status)) {
    let dir = temp_dir();
    for &i in ids {
        let status = match one(&APPS[i], &dir, execute, |s| report(i, s)) {
            Ok(()) => Status::Done,
            Err((short, detail)) => Status::Fail(short, detail),
        };
        report(i, status);
    }
    let _ = fs::remove_dir_all(&dir);
}

type Fail = (&'static str, String);

fn one(app: &App, dir: &Path, execute: bool, report: impl Fn(Status)) -> Result<(), Fail> {
    let load = |e: String| ("Download failed", e);
    report(Status::Load(None));
    fs::create_dir_all(dir).map_err(|e| load(e.to_string()))?;
    let agent = net::agent().map_err(load)?;
    let path = dir.join(format!("{}.{}", app.id, match app.kind { Kind::Msi => "msi", Kind::Msix => "msix", _ => "exe" }));
    // A dropped connection should not fail the install: try up to three times.
    let fetch = || net::resolve(&agent, app.source)
        .and_then(|url| net::download(&agent, &url, &path, |p| report(Status::Load(p))));
    let fetched = fetch().or_else(|_| {
        std::thread::sleep(Duration::from_secs(2));
        fetch()
    }).or_else(|_| {
        std::thread::sleep(Duration::from_secs(5));
        fetch()
    });
    let result = fetched.map_err(load).and_then(|()| {
        report(Status::Check);
        // The file stays locked against changes until the installer finishes.
        let _lock = sign::verify(&path, app.publisher).map_err(|e| ("Signature rejected", e))?;
        if execute {
            report(Status::Install);
            launch(app, &path)?;
            if app.kind == Kind::Console {
                add_to_path().map_err(|e| ("Install failed", format!("Installed, but PATH was not updated: {e}")))?;
            }
        }
        Ok(())
    });
    let _ = fs::remove_file(&path);
    result
}

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn launch(app: &App, path: &Path) -> Result<(), Fail> {
    let fail = |e: String| ("Install failed", e);
    let root = std::env::var_os("SystemRoot").ok_or_else(|| fail("Windows folder not found".into()))?;
    let system = PathBuf::from(root).join("System32");
    let (file, args) = match app.kind {
        Kind::Msi => (system.join("msiexec.exe"), format!("/i \"{}\" {}", path.display(), app.args)),
        Kind::Msix => {
            let p = path.display().to_string().replace('\'', "''");
            (system.join("WindowsPowerShell\\v1.0\\powershell.exe"),
             format!("-NoProfile -NonInteractive -Command \"try {{ Add-AppxPackage -Path '{p}' -ErrorAction Stop }} catch {{ exit 1 }}\""))
        }
        Kind::Exe | Kind::Console => (path.to_path_buf(), app.args.to_string()),
    };
    let (file, args, verb) = (wide(file), wide(args), wide("runas"));
    // SAFETY: the strings outlive the call, and we close the process handle ourselves.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        // A silent MSI does not ask for elevation. For an .exe, Windows asks when needed.
        info.lpVerb = if app.kind == Kind::Msi { verb.as_ptr() } else { std::ptr::null() };
        info.lpFile = file.as_ptr();
        info.lpParameters = args.as_ptr();
        info.nShow = if matches!(app.kind, Kind::Msix | Kind::Console) { SW_HIDE } else { SW_SHOWNORMAL };
        if ShellExecuteExW(&mut info) == 0 {
            return Err(match GetLastError() {
                ERROR_CANCELLED => ("Cancelled", "Windows permission was not given".into()),
                e => fail(format!("Could not start the installer (code {e})")),
            });
        }
        if info.hProcess.is_null() {
            return Err(fail("The installer did not start".into()));
        }
        let waited = WaitForSingleObject(info.hProcess, 30 * 60 * 1000);
        let mut code = 0u32;
        let got = GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 || got == 0 {
            return Err(fail("The installer did not finish within 30 minutes".into()));
        }
        exit_result(code)
    }
}

fn exit_result(code: u32) -> Result<(), Fail> {
    match code {
        // 3010 and 1641: installed, restart required.
        0 | 3010 | 1641 => Ok(()),
        1602 => Err(("Cancelled", "The install was cancelled".into())),
        1618 => Err(("Install failed", "Another install is in progress. Wait for it to finish, then retry.".into())),
        c => Err(("Install failed", format!("The installer returned code {c}"))),
    }
}

/// The folder where Claude Code puts claude.exe.
fn local_bin() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".local\\bin"))
}

/// Claude Code does not add its folder to PATH, so without this the terminal cannot find it.
fn add_to_path() -> Result<(), String> {
    use winreg::{enums::*, RegKey, RegValue};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
    let dir = local_bin().ok_or("user folder not found")?.display().to_string();
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE).map_err(|e| e.to_string())?;
    // A read error must not be taken for an empty PATH, or we would erase the existing one.
    let old: String = match key.get_value("Path") {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let Some(new) = joined_path(&old, &dir) else { return Ok(()) };
    let bytes = wide(&new).iter().flat_map(|c| c.to_le_bytes()).collect();
    key.set_raw_value("Path", &RegValue { bytes, vtype: REG_EXPAND_SZ }).map_err(|e| e.to_string())?;
    let what = wide("Environment");
    // SAFETY: the string lives until the synchronous call returns.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 3000, std::ptr::null_mut()); }
    Ok(())
}

/// None if the folder is already in PATH.
fn joined_path(old: &str, dir: &str) -> Option<String> {
    let same = |p: &str| {
        let p = p.trim_end_matches('\\');
        p.eq_ignore_ascii_case(dir) || p.eq_ignore_ascii_case("%USERPROFILE%\\.local\\bin")
    };
    if old.split(';').any(same) { return None; }
    let old = old.trim_end_matches(';');
    Some(if old.is_empty() { dir.into() } else { format!("{old};{dir}") })
}

/// Whether each program is already installed.
pub fn installed() -> Vec<bool> {
    use winreg::{enums::*, RegKey};
    const KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    let mut names = Vec::new();
    for (hive, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, KEY_WOW64_64KEY)] {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(KEY, KEY_READ | view) else { continue };
        for k in root.enum_keys().flatten() {
            if let Ok(n) = root.open_subkey(&k).and_then(|s| s.get_value::<String, _>("DisplayName")) {
                names.push(n);
            }
        }
    }
    // Claude for Windows is an MSIX package, Claude Code is just a file in the user folder.
    const PACKAGES: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";
    let msix = RegKey::predef(HKEY_CURRENT_USER).open_subkey(PACKAGES)
        .is_ok_and(|k| k.enum_keys().flatten().any(|n| n.starts_with("Claude_") && n.ends_with("__pzs8sxrjxfjjc")));
    let code = local_bin().is_some_and(|d| d.join("claude.exe").is_file());
    APPS.iter().map(|a| match a.id {
        "claude" if msix => true,
        "claude-code" if code => true,
        _ => names.iter().any(|n| matches(a.display, n)),
    }).collect()
}

/// "Name*" matches by prefix, anything else must match exactly.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(p) => name.starts_with(p),
        None => name == pattern,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes() {
        assert!(exit_result(0).is_ok() && exit_result(3010).is_ok());
        assert_eq!(exit_result(1602).unwrap_err().0, "Cancelled");
        assert!(exit_result(1603).is_err());
    }

    #[test]
    fn path_keeps_existing_entries() {
        let d = "C:\\Users\\me\\.local\\bin";
        assert_eq!(joined_path("%USERPROFILE%\\x;C:\\y;", d).unwrap(), format!("%USERPROFILE%\\x;C:\\y;{d}"));
        assert_eq!(joined_path("", d).unwrap(), d);
        assert!(joined_path("C:\\y;c:\\users\\me\\.local\\bin\\", d).is_none());
    }

    #[test]
    fn launch_waits_and_reads_exit_code() {
        let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32\\cmd.exe");
        let app = |args| App { args, kind: Kind::Console, ..APPS[0] };
        assert!(launch(&app("/c exit 3010"), &cmd).is_ok());
        assert!(launch(&app("/c exit 5"), &cmd).unwrap_err().1.contains("code 5"));
        assert!(launch(&app(""), Path::new("C:\\no-such-file.exe")).is_err());
    }

    #[test]
    fn display_names() {
        assert!(matches("WinRAR*", "WinRAR 7.30 (x64)"));
        assert!(!matches("Epic Games Launcher", "Epic Games Launcher Prerequisites (x64)"));
    }

    #[test]
    fn unsigned_file_is_rejected() {
        let p = std::env::temp_dir().join(format!("unsigned-{}.exe", std::process::id()));
        fs::write(&p, b"MZ not signed").unwrap();
        let r = sign::verify(&p, "Mozilla Corporation");
        fs::remove_file(&p).unwrap();
        assert!(r.is_err());
    }
}
