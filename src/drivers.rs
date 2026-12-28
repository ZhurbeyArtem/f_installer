//! Drivers: asks Windows Update what this PC needs and installs what the user picks.
//!
//! Windows Update matches drivers to the hardware itself, and Windows checks their signatures.
//! PowerShell is used because Windows Update has only a COM interface.

use crate::install::{self, Fail, Status};
use serde_json::Value;
use std::{fs, io::{BufRead, BufReader, Read}, os::windows::process::CommandExt, process::{Command, Stdio}, sync::mpsc, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

#[derive(Clone, Debug, PartialEq)]
pub struct Driver {
    /// Windows Update's own id, always a GUID.
    pub id: String,
    pub name: String,
    pub note: String,
    /// Full title, for the tooltip.
    pub title: String,
    /// The device does not have any driver now.
    pub missing: bool,
    /// Firmware is offered but never ticked in advance: a failed update can break the device.
    pub firmware: bool,
}

/// A device without a driver for which Windows Update has nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Unknown { pub name: String, pub hardware: String }

#[derive(Clone, Debug, PartialEq)]
pub struct Report { pub pc: String, pub windows: String, pub drivers: Vec<Driver>, pub unknown: Vec<Unknown> }

const SCAN: &str = r"
$ErrorActionPreference = 'Stop';
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false;
try {
  $c = Get-CimInstance Win32_ComputerSystem;
  $o = Get-CimInstance Win32_OperatingSystem;
  $bad = @(Get-CimInstance Win32_PnPEntity | Where-Object { 1, 18, 28 -contains $_.ConfigManagerErrorCode } | ForEach-Object {
    @{ name = [string]$_.Name; ids = @(@($_.HardwareID) + @($_.CompatibleID) | Where-Object { $_ }) } });
  $s = (New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher();
  $s.ServerSelection = 2;
  $r = $s.Search('IsInstalled=0 and IsHidden=0 and Type=''Driver''');
  if (2, 3 -notcontains $r.ResultCode) { throw ('Windows Update search ended with result ' + $r.ResultCode) };
  $u = @($r.Updates | ForEach-Object {
    @{ id = $_.Identity.UpdateID; title = [string]$_.Title; name = [string]$_.DriverModel; provider = [string]$_.DriverProvider;
       class = [string]$_.DriverClass; hw = [string]$_.DriverHardwareID; size = [long]$_.MaxDownloadSize;
       date = $_.DriverVerDate.ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) } });
  $out = @{ pc = ($c.Manufacturer.Trim() + ' ' + $c.Model.Trim()); windows = ($o.Caption + ' (' + $o.BuildNumber + ')'); bad = $bad; updates = $u };
} catch {
  $out = @{ error = [string]$_.Exception.Message; code = ('0x{0:X8}' -f $_.Exception.GetBaseException().HResult) };
};
ConvertTo-Json $out -Depth 5 -Compress
";

/// IDS and PIPE are filled in by `install`. Each line sent is: id, state and detail, split by tabs.
/// The pipe belongs to the elevated process, so other programs can read the progress but not change it.
const INSTALL: &str = r"
$ErrorActionPreference = 'Stop';
$pipe = New-Object IO.Pipes.NamedPipeServerStream('PIPE', [IO.Pipes.PipeDirection]::Out);
if (-not $pipe.WaitForConnectionAsync().Wait(30000)) { exit 2 };
$w = New-Object IO.StreamWriter $pipe;
$w.AutoFlush = $true;
function Send($id, $state, $detail) { $w.WriteLine($id + [char]9 + $state + [char]9 + ([string]$detail -replace '\s+', ' ')) };
try {
  $session = New-Object -ComObject Microsoft.Update.Session;
  $s = $session.CreateUpdateSearcher();
  $s.ServerSelection = 2;
  $found = @($s.Search('IsInstalled=0 and IsHidden=0 and Type=''Driver''').Updates);
} catch { Send '*' 'fail' $_.Exception.Message; exit 1 };
foreach ($id in @(IDS)) {
  $err = $null; $restart = '';
  try {
    $u = $found | Where-Object { $_.Identity.UpdateID -eq $id } | Select-Object -First 1;
    if (-not $u) { throw 'Windows Update no longer offers this driver. Scan again.' };
    if (-not $u.EulaAccepted) { $u.AcceptEula() };
    $list = New-Object -ComObject Microsoft.Update.UpdateColl;
    [void]$list.Add($u);
    if (-not $u.IsDownloaded) {
      Send $id 'load' '';
      $d = $session.CreateUpdateDownloader();
      $d.Updates = $list;
      $r = $d.Download();
      if ($r.ResultCode -ne 2) { throw ('Download failed, code 0x{0:X8}' -f $r.GetUpdateResult(0).HResult) };
    };
    Send $id 'install' '';
    $i = $session.CreateUpdateInstaller();
    $i.Updates = $list;
    $r = $i.Install();
    if ($r.ResultCode -ne 2) { throw ('Windows could not install it, code 0x{0:X8}' -f $r.GetUpdateResult(0).HResult) };
    if ($r.RebootRequired) { $restart = 'restart' };
  } catch { $err = $_.Exception.Message };
  if ($err) { Send $id 'fail' $err } else { Send $id 'done' $restart };
};
$w.Dispose()
";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// PowerShell arguments for a script. The scripts have no double quotes, so none need escaping.
fn arguments(script: &str) -> String {
    debug_assert!(!script.contains('"'));
    format!("-NoProfile -NonInteractive -Command \"{}\"", script.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Takes from several seconds to a few minutes.
pub fn scan() -> Result<Report, String> {
    let exe = install::powershell().ok_or("Windows folder not found.")?;
    let mut child = Command::new(exe).raw_arg(arguments(SCAN)).creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("Could not start PowerShell: {e}"))?;
    let mut out = child.stdout.take().ok_or("Could not read from PowerShell.")?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    let bytes = rx.recv_timeout(Duration::from_secs(10 * 60));
    if bytes.is_err() { let _ = child.kill(); }
    let _ = child.wait();
    parse(&String::from_utf8_lossy(&bytes.map_err(|_| "Windows Update did not answer within 10 minutes.")?))
}

fn parse(json: &str) -> Result<Report, String> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}').trim()).map_err(|_| "Windows did not return a list of drivers.")?;
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().trim().to_string();
    if v.get("error").is_some() {
        return Err(format!("{} ({})", text(&v, "error"), text(&v, "code")));
    }
    let list = |key: &str| v[key].as_array().cloned().unwrap_or_default();
    let updates = list("updates");
    let fits = |device: &Value, update: &Value| {
        let hw = text(update, "hw");
        !hw.is_empty() && device["ids"].as_array().is_some_and(|ids| ids.iter().filter_map(Value::as_str).any(|i| i.eq_ignore_ascii_case(&hw)))
    };
    let (bad, mut drivers) = (list("bad"), Vec::new());
    for u in &updates {
        let id = text(u, "id");
        // The id goes into a script that runs as administrator, so nothing but a GUID may pass.
        if !is_guid(&id) { continue; }
        let (title, name) = (text(u, "title"), text(u, "name"));
        let note = [text(u, "provider"), text(u, "date"), size(u["size"].as_u64().unwrap_or(0))];
        drivers.push(Driver {
            id,
            name: if name.is_empty() { title.clone() } else { name },
            note: note.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
            title,
            missing: bad.iter().any(|d| fits(d, u)),
            firmware: text(u, "class").eq_ignore_ascii_case("firmware"),
        });
    }
    drivers.sort_by_key(|d| (!d.missing, d.firmware, d.name.to_lowercase()));
    let unknown = bad.iter().filter(|d| !updates.iter().any(|u| fits(d, u))).map(|d| {
        let name = text(d, "name");
        Unknown {
            name: if name.is_empty() { "Unknown device".into() } else { name },
            hardware: d["ids"][0].as_str().unwrap_or_default().into(),
        }
    }).collect();
    Ok(Report { pc: text(&v, "pc"), windows: text(&v, "windows"), drivers, unknown })
}

fn size(bytes: u64) -> String {
    match bytes {
        0 => String::new(),
        b if b < 1_000_000 => format!("{} KB", b.div_ceil(1000)),
        b => format!("{:.1} MB", b as f64 / 1e6),
    }
}

fn is_guid(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// Installs the drivers with one permission request for all of them. Returns true if a restart is needed.
/// `report` gets positions in `ids`.
pub fn install(ids: &[String], report: impl Fn(usize, Status)) -> bool {
    run(ids, true, report)
}

fn run(ids: &[String], elevated: bool, report: impl Fn(usize, Status)) -> bool {
    let mut open = vec![true; ids.len()];
    let mut restart = false;
    let result = follow(ids, elevated, |id, state, detail| {
        for i in (0..ids.len()).filter(|&i| id == "*" || ids[i].eq_ignore_ascii_case(id)) {
            let status = match state {
                "load" => Status::Load(None),
                "install" => Status::Install,
                "done" => Status::Done,
                _ => Status::Fail("Install failed", detail.into()),
            };
            if matches!(status, Status::Done | Status::Fail(..)) { open[i] = false; }
            restart |= detail == "restart";
            report(i, status);
        }
    });
    // Whatever went wrong, no row may stay unfinished.
    let (short, detail) = result.err().unwrap_or(("Install failed", "The install stopped before this driver".into()));
    for i in (0..ids.len()).filter(|&i| open[i]) { report(i, Status::Fail(short, detail.clone())); }
    restart
}

fn follow(ids: &[String], elevated: bool, mut each: impl FnMut(&str, &str, &str)) -> Result<(), Fail> {
    let fail = |e: &str| ("Install failed", e.to_string());
    if !ids.iter().all(|i| is_guid(i)) { return Err(fail("Wrong driver id")); }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let name = format!("f_installer-{}-{nanos}", std::process::id());
    let list = ids.iter().map(|i| format!("'{i}'")).collect::<Vec<_>>().join(", ");
    let script = INSTALL.replace("PIPE", &name).replace("@(IDS)", &format!("@({list})"));
    let exe = install::powershell().ok_or_else(|| fail("Windows folder not found"))?;
    let process = install::spawn(&exe, &arguments(&script), elevated, true)?;

    let start = Instant::now();
    let pipe = loop {
        match fs::File::open(format!(r"\\.\pipe\{name}")) {
            Ok(f) => break f,
            Err(_) if process.wait(100).is_some() => return Err(fail("Windows PowerShell stopped at once. It may be blocked on this PC.")),
            Err(_) if start.elapsed() > Duration::from_secs(60) => return Err(fail("Windows PowerShell did not answer")),
            Err(_) => {}
        }
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut lines = BufReader::new(pipe);
        let mut line = Vec::new();
        while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if tx.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() { break; }
            line.clear();
        }
    });
    loop {
        match rx.recv_timeout(Duration::from_secs(30 * 60)) {
            Ok(line) => {
                let mut parts = line.splitn(3, '\t');
                let mut next = || parts.next().unwrap_or_default();
                each(next(), next(), next());
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(fail("The driver did not install within 30 minutes")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const ID: &str = "00000000-0000-0000-0000-00000000000a";

    #[test]
    fn report_is_parsed() {
        let json = r#"{"pc":"Acme X1","windows":"Windows 11 (26300)",
            "bad":[{"name":"","ids":["ACPI\\INT33D5","*INT33D5"]},{"name":"SM Bus Controller","ids":["PCI\\VEN_8086&DEV_06A3"]}],
            "updates":[
                {"id":"00000000-0000-0000-0000-000000000001","title":"BIOS","name":"BIOS","class":"Firmware","hw":"uefi\\res","size":0,"provider":"Acme","date":"2026-01-02"},
                {"id":"00000000-0000-0000-0000-000000000002","title":"T","name":"HID","class":"OtherHardware","hw":"acpi\\int33d5","size":45495,"provider":"Intel","date":"2016-10-27"},
                {"id":"'; calc; '","title":"T","name":"Bad id","class":"","hw":"","size":1,"provider":"","date":""}]}"#;
        let r = parse(json).unwrap();
        assert_eq!(r.drivers.iter().map(|d| (d.name.as_str(), d.missing, d.firmware)).collect::<Vec<_>>(), [("HID", true, false), ("BIOS", false, true)]);
        assert_eq!(r.drivers[0].note, "Intel · 2016-10-27 · 46 KB");
        assert_eq!(r.unknown, [Unknown { name: "SM Bus Controller".into(), hardware: "PCI\\VEN_8086&DEV_06A3".into() }]);
        assert_eq!(parse(r#"{"error":"No network","code":"0x8024402C"}"#).unwrap_err(), "No network (0x8024402C)");
        assert!(parse("").is_err());
    }

    #[test]
    fn only_guids_reach_the_script() {
        assert!(is_guid(ID));
        let seen = RefCell::new(Vec::new());
        run(&["'; calc; '".into()], false, |i, s| seen.borrow_mut().push((i, s)));
        assert_eq!(*seen.borrow(), [(0, Status::Fail("Install failed", "Wrong driver id".into()))]);
    }

    /// Runs the real install script, without elevation and with an id that does not exist, so nothing is installed.
    #[test]
    #[ignore = "needs the internet and Windows Update"]
    fn install_script_reports_through_the_pipe() {
        let seen = RefCell::new(Vec::new());
        let restart = run(&[ID.into()], false, |i, s| seen.borrow_mut().push((i, s)));
        assert!(!restart);
        assert!(matches!(&seen.borrow()[..], [(0, Status::Fail(_, d))] if d.contains("no longer offers")), "{:?}", seen.borrow());
    }
}
