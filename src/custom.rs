//! Programs added by the user: checking input, saving, importing and exporting.

use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq)]
pub struct Custom {
    pub name: String,
    /// An https:// link or a full path to a file on this computer.
    pub source: String,
    pub args: String,
    /// Set once the user confirms who signed the installer.
    pub publisher: Option<String>,
}

impl Custom {
    /// Checks and tidies what the user typed.
    pub fn new(name: &str, source: &str, args: &str) -> Result<Self, String> {
        let (name, args) = (name.trim(), args.trim());
        // "Copy as path" in Explorer wraps the path in quotes.
        let source = source.trim().trim_matches('"');
        if name.is_empty() { return Err("Enter a name.".into()); }
        if name.chars().count() > 60 { return Err("The name is too long.".into()); }
        if args.chars().count() > 500 { return Err("The arguments are too long.".into()); }
        if [name, source, args].iter().any(|s| s.chars().any(char::is_control)) {
            return Err("Line breaks and control characters are not allowed.".into());
        }
        let lower = source.to_ascii_lowercase();
        if source.is_empty() {
            return Err("Enter a link or choose a file.".into());
        } else if lower.starts_with("http://") {
            return Err("Only secure https:// links are allowed.".into());
        } else if let Some(rest) = lower.strip_prefix("https://") {
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            if !host.contains('.') || source.contains([' ', '"', '\\']) || source.len() > 2000 {
                return Err("This link does not look right.".into());
            }
        } else {
            if !Path::new(source).is_absolute() {
                return Err("Enter a link that starts with https:// or choose a file.".into());
            }
            if !lower.ends_with(".exe") && !lower.ends_with(".msi") {
                return Err("The file must be an .exe or .msi installer.".into());
            }
        }
        Ok(Custom { name: name.into(), source: source.into(), args: args.into(), publisher: None })
    }

    pub fn is_link(&self) -> bool {
        self.source.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    }

    /// The second line of the row.
    pub fn note(&self) -> String {
        let from = if self.is_link() {
            self.source[8..].split(['/', '?', '#']).next().unwrap_or("").to_string()
        } else {
            Path::new(&self.source).file_name().unwrap_or_default().to_string_lossy().into_owned()
        };
        format!("Custom, {from}")
    }
}

fn to_json(list: &[Custom]) -> String {
    let programs: Vec<Value> = list.iter().map(|c| json!({
        "name": c.name, "source": c.source, "args": c.args, "publisher": c.publisher,
    })).collect();
    serde_json::to_string_pretty(&json!({ "programs": programs })).unwrap_or_default()
}

/// Returns the valid entries and the number of entries that were not usable.
fn from_json(text: &str) -> Result<(Vec<Custom>, usize), String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "This is not an f_installer list.")?;
    let items = v["programs"].as_array().ok_or("This is not an f_installer list.")?;
    let list: Vec<Custom> = items.iter().filter_map(|i| {
        let mut c = Custom::new(i["name"].as_str()?, i["source"].as_str()?, i["args"].as_str().unwrap_or("")).ok()?;
        c.publisher = i["publisher"].as_str().map(Into::into);
        Some(c)
    }).collect();
    let bad = items.len() - list.len();
    Ok((list, bad))
}

pub fn store() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("f_installer\\programs.json"))
}

pub fn load(path: &Path) -> Vec<Custom> {
    let Ok(text) = fs::read_to_string(path) else { return Vec::new() };
    match from_json(&text) {
        Ok((list, 0)) => list,
        // Keep a copy of a damaged file, since the next save replaces it.
        other => {
            let _ = fs::copy(path, path.with_extension("broken.json"));
            other.map(|(list, _)| list).unwrap_or_default()
        }
    }
}

pub fn save(path: &Path, list: &[Custom]) -> Result<(), String> {
    let write = || {
        if let Some(dir) = path.parent() { fs::create_dir_all(dir)?; }
        let temp = path.with_extension("tmp");
        fs::write(&temp, to_json(list))?;
        fs::rename(&temp, path)
    };
    write().map_err(|e: std::io::Error| format!("Could not save the list: {e}"))
}

/// Writes links only: a path on this computer is useless to others and can reveal the user name.
/// Returns how many programs were written.
pub fn export(path: &Path, list: &[Custom]) -> Result<usize, String> {
    let links: Vec<Custom> = list.iter().filter(|c| c.is_link()).map(|c| Custom { publisher: None, ..c.clone() }).collect();
    fs::write(path, to_json(&links)).map_err(|e| format!("Could not export: {e}"))?;
    Ok(links.len())
}

/// Adds links from a file. Publishers in it are ignored, so the user confirms each one personally.
/// Returns the number of added and skipped programs.
pub fn import(path: &Path, list: &mut Vec<Custom>) -> Result<(usize, usize), String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > 1 << 20 {
        return Err("This is not an f_installer list.".into());
    }
    let text = fs::read_to_string(path).map_err(|_| "This is not an f_installer list.")?;
    let (found, mut skipped) = from_json(&text)?;
    let before = list.len();
    for c in found {
        if c.is_link() && !list.iter().any(|x| x.source == c.source) {
            list.push(Custom { publisher: None, ..c });
        } else {
            skipped += 1;
        }
    }
    Ok((list.len() - before, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("f-test-{}-{name}.json", std::process::id()))
    }

    #[test]
    fn input_is_checked() {
        assert!(Custom::new(" App ", " https://example.com/a.exe ", "").is_ok());
        assert_eq!(Custom::new("App", "\"C:\\My files\\a.msi\"", "").unwrap().source, "C:\\My files\\a.msi");
        for bad in ["", "http://example.com/a.exe", "https://", "https://example.com/a b.exe", "ftp://example.com/a.exe", "a.exe", "C:\\a.bat"] {
            assert!(Custom::new("App", bad, "").is_err(), "{bad}");
        }
        assert!(Custom::new("", "https://example.com/a.exe", "").is_err());
        assert!(Custom::new("App", "https://example.com/a.exe", "/S\n/x").is_err());
    }

    #[test]
    fn list_survives_restart() {
        let p = temp("store");
        let mut c = Custom::new("Приклад \"1\"", "https://example.com/a.exe", "/D=\"C:\\x\"").unwrap();
        c.publisher = Some("Example Inc.".into());
        save(&p, &[c.clone()]).unwrap();
        assert_eq!(load(&p), vec![c]);
        fs::remove_file(&p).unwrap();
        assert!(load(&p).is_empty());
    }

    #[test]
    fn damaged_list_is_kept_as_copy() {
        let p = temp("bad");
        fs::write(&p, "{oops").unwrap();
        assert!(load(&p).is_empty());
        let copy = p.with_extension("broken.json");
        assert_eq!(fs::read_to_string(&copy).unwrap(), "{oops");
        fs::remove_file(p).unwrap();
        fs::remove_file(copy).unwrap();
    }

    #[test]
    fn sharing_drops_trust_and_local_paths() {
        let p = temp("share");
        let mut link = Custom::new("Link", "https://example.com/a.exe", "/S").unwrap();
        link.publisher = Some("Example Inc.".into());
        let file = Custom::new("File", "C:\\Users\\me\\a.exe", "").unwrap();
        assert_eq!(export(&p, &[link.clone(), file.clone()]).unwrap(), 1);
        assert!(!fs::read_to_string(&p).unwrap().contains("Users"));

        // Even a hand-made file cannot bring its own trusted publisher or a local path.
        save(&p, &[link.clone(), file]).unwrap();
        let mut list = Vec::new();
        assert_eq!(import(&p, &mut list).unwrap(), (1, 1));
        assert_eq!(list[0].publisher, None);
        assert_eq!(import(&p, &mut list).unwrap(), (0, 2));
        fs::remove_file(&p).unwrap();
    }
}
