//! The queue: download, check the signature, install, clean up.

use crate::{apps::{App, Kind, Source, APPS}, custom::Custom, net, sign};
use std::{ffi::OsStr, fs, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, time::{Duration, SystemTime}};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0},
    System::Threading::{GetExitCodeProcess, WaitForSingleObject},
    UI::{Shell::*, WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL}},
};

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Idle,
    Wait,
    Load(Option<u8>),
    Check,
    /// Waiting for the user to confirm this publisher.
    Ask(String),
    Install,
    Done,
    /// Short text for the row and details for the tooltip.
    Fail(&'static str, String),
}

/// Where an installer comes from.
pub enum Origin {
    Known(Source, Kind),
    Link(String),
    File(PathBuf),
}

/// One installer to run, built in or added by the user.
pub struct Job {
    pub origin: Origin,
    pub args: String,
    /// None: ask the user who may have signed it.
    pub publisher: Option<String>,
}

impl From<&App> for Job {
    fn from(a: &App) -> Self {
        Job { origin: Origin::Known(a.source, a.kind), args: a.args.into(), publisher: Some(a.publisher.into()) }
    }
}

impl From<&Custom> for Job {
    fn from(c: &Custom) -> Self {
        let origin = if c.is_link() { Origin::Link(c.source.clone()) } else { Origin::File(c.source.clone().into()) };
        Job { origin, args: c.args.clone(), publisher: c.publisher.clone() }
    }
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
/// `confirm` shows the user a publisher seen for the first time and waits for the answer.
pub fn run(jobs: &[(usize, Job)], execute: bool, report: impl Fn(usize, Status), confirm: impl Fn(usize, &str) -> bool) {
    let dir = temp_dir();
    for (i, job) in jobs {
        let i = *i;
        let result = one(job, &dir, execute, |s| report(i, s), |who| confirm(i, who));
        // Holds only what we downloaded, never a file the user pointed to.
        let _ = fs::remove_dir_all(&dir);
        let status = match result {
            Ok(()) => Status::Done,
            Err((short, detail)) => Status::Fail(short, detail),
        };
        report(i, status);
    }
}

/// Short text for the row and details for the tooltip.
pub type Fail = (&'static str, String);

fn one(job: &Job, dir: &Path, execute: bool, report: impl Fn(Status), confirm: impl Fn(&str) -> bool) -> Result<(), Fail> {
    let (path, kind) = match &job.origin {
        Origin::Known(source, kind) => {
            let path = dir.join(match kind { Kind::Msi => "setup.msi", Kind::Msix => "setup.msix", _ => "setup.exe" });
            fetch(dir, &path, &report, |agent| net::resolve(agent, *source))?;
            (path, *kind)
        }
        Origin::Link(url) => {
            let raw = dir.join("setup.tmp");
            fetch(dir, &raw, &report, |_| Ok(url.clone()))?;
            let kind = sniff(&raw)?;
            let path = dir.join(if kind == Kind::Msi { "setup.msi" } else { "setup.exe" });
            fs::rename(&raw, &path).map_err(|e| ("Download failed", e.to_string()))?;
            (path, kind)
        }
        Origin::File(path) => (path.clone(), sniff(path)?),
    };
    report(Status::Check);
    // The file stays locked against changes until the installer finishes.
    let (_lock, signer) = sign::verify(&path).map_err(|e| ("Signature rejected", e))?;
    match &job.publisher {
        Some(p) if *p != signer => return Err(("Signature rejected", format!("Different publisher: {signer}, expected {p}"))),
        None if !confirm(&signer) => return Err(("Cancelled", "You did not confirm the publisher".into())),
        _ => {}
    }
    if execute {
        report(Status::Install);
        launch(kind, &job.args, &path)?;
        if kind == Kind::Console {
            add_to_path().map_err(|e| ("Install failed", format!("Installed, but PATH was not updated: {e}")))?;
        }
    }
    Ok(())
}

/// A dropped connection should not fail the install: tries up to three times.
fn fetch(dir: &Path, path: &Path, report: &impl Fn(Status), link: impl Fn(&ureq::Agent) -> Result<String, String>) -> Result<(), Fail> {
    let fail = |e: String| ("Download failed", e);
    report(Status::Load(None));
    fs::create_dir_all(dir).map_err(|e| fail(e.to_string()))?;
    let agent = net::agent().map_err(fail)?;
    let get = || link(&agent).and_then(|url| net::download(&agent, &url, path, |p| report(Status::Load(p))));
    get().or_else(|_| {
        std::thread::sleep(Duration::from_secs(2));
        get()
    }).or_else(|_| {
        std::thread::sleep(Duration::from_secs(5));
        get()
    }).map_err(fail)
}

/// Tells an .exe from an .msi by content, because a link need not end in a file name.
fn sniff(path: &Path) -> Result<Kind, Fail> {
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(path).and_then(|f| f.take(8).read_to_end(&mut head)).map_err(|e| ("File not found", e.to_string()))?;
    if head.starts_with(b"MZ") {
        Ok(Kind::Exe)
    } else if head == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        Ok(Kind::Msi)
    } else {
        Err(("Not an installer", "This is not an .exe or .msi file. The link must lead to the file itself, not to a download page.".into()))
    }
}
fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn system() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("SystemRoot")?).join("System32"))
}

pub fn powershell() -> Option<PathBuf> {
    Some(system()?.join("WindowsPowerShell\\v1.0\\powershell.exe"))
}

fn launch(kind: Kind, params: &str, path: &Path) -> Result<(), Fail> {
    let fail = |e: &str| ("Install failed", e.to_string());
    let no_windows = || fail("Windows folder not found");
    let (file, args) = match kind {
        Kind::Msi => (system().ok_or_else(no_windows)?.join("msiexec.exe"), format!("/i \"{}\" {params}", path.display())),
        Kind::Msix => {
            let p = path.display().to_string().replace('\'', "''");
            (powershell().ok_or_else(no_windows)?,
             format!("-NoProfile -NonInteractive -Command \"try {{ Add-AppxPackage -Path '{p}' -ErrorAction Stop }} catch {{ exit 1 }}\""))
        }
        Kind::Exe | Kind::Console => (path.to_path_buf(), params.to_string()),
    };
    // A silent MSI does not ask for elevation. For an .exe, Windows asks when needed.
    let process = spawn(&file, &args, kind == Kind::Msi, matches!(kind, Kind::Msix | Kind::Console))?;
    exit_result(process.wait(30 * 60 * 1000).ok_or_else(|| fail("The installer did not finish within 30 minutes"))?)
}

pub struct Process(HANDLE);

impl Process {
    /// The exit code, or None if the process is still running after this many milliseconds.
    pub fn wait(&self, ms: u32) -> Option<u32> {
        let mut code = 0u32;
        // SAFETY: the handle is valid until drop.
        unsafe { (WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 && GetExitCodeProcess(self.0, &mut code) != 0).then_some(code) }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is closed only here.
        unsafe { CloseHandle(self.0); }
    }
}

/// Starts a program, as administrator if `elevated`.
pub fn spawn(file: &Path, args: &str, elevated: bool, hidden: bool) -> Result<Process, Fail> {
    let fail = |e: String| ("Install failed", e);
    let (file, args, verb) = (wide(file), wide(args), wide("runas"));
    // SAFETY: the strings outlive the call, and Process closes the handle.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.lpVerb = if elevated { verb.as_ptr() } else { std::ptr::null() };
        info.lpFile = file.as_ptr();
        info.lpParameters = args.as_ptr();
        info.nShow = if hidden { SW_HIDE } else { SW_SHOWNORMAL };
        if ShellExecuteExW(&mut info) == 0 {
            return Err(match GetLastError() {
                ERROR_CANCELLED => ("Cancelled", "Windows permission was not given".into()),
                e => fail(format!("Could not start the installer (code {e})")),
            });
        }
        if info.hProcess.is_null() {
            return Err(fail("The installer did not start".into()));
        }
        Ok(Process(info.hProcess))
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

/// Whether each program is already installed: first the built-in ones, then the user's own.
pub fn installed(custom: &[Custom]) -> Vec<bool> {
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
    }).chain(custom.iter().map(|c| names.contains(&c.name))).collect()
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
        assert!(launch(Kind::Console, "/c exit 3010", &cmd).is_ok());
        assert!(launch(Kind::Console, "/c exit 5", &cmd).unwrap_err().1.contains("code 5"));
        assert!(launch(Kind::Console, "", Path::new("C:\\no-such-file.exe")).is_err());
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
        let job = Job { origin: Origin::File(p.clone()), args: String::new(), publisher: None };
        let r = one(&job, &temp_dir(), true, |_| {}, |_| panic!("must not ask about an unsigned file"));
        fs::write(&p, b"<html>").unwrap();
        let page = one(&job, &temp_dir(), true, |_| {}, |_| true);
        assert!(p.exists(), "the user's own file must stay");
        fs::remove_file(&p).unwrap();
        assert_eq!(r.unwrap_err().0, "Signature rejected");
        assert_eq!(page.unwrap_err().0, "Not an installer");
    }

    /// rustup's own cargo.exe may be unsigned, so this uses a signed program that every Windows with Edge has.
    #[test]
    fn publisher_is_asked_once_and_then_pinned() {
        let Some(edge) = ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(std::env::var_os)
            .map(|d| PathBuf::from(d).join("Microsoft\\Edge\\Application\\msedge.exe")).find(|p| p.is_file()) else { return };
        let job = |publisher: Option<&str>| Job { origin: Origin::File(edge.clone()), args: String::new(), publisher: publisher.map(Into::into) };
        let asked = std::cell::RefCell::new(String::new());
        // execute is false: the program is only checked, never started.
        let r = one(&job(None), &temp_dir(), false, |_| {}, |who| { *asked.borrow_mut() = who.into(); false });
        assert_eq!(r.unwrap_err().0, "Cancelled");
        assert_eq!(*asked.borrow(), "Microsoft Corporation");
        assert!(one(&job(Some("Microsoft Corporation")), &temp_dir(), false, |_| {}, |_| panic!("already confirmed")).is_ok());
        assert_eq!(one(&job(Some("Someone Else")), &temp_dir(), false, |_| {}, |_| true).unwrap_err().0, "Signature rejected");
    }
}
