//! Finds current links and downloads over HTTPS only.

use crate::apps::Source;
use std::{fs::File, io::{Read, Write}, path::Path, sync::Arc, time::Duration};

pub fn agent() -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    Ok(ureq::AgentBuilder::new()
        .https_only(true)
        .tls_connector(Arc::new(tls))
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .user_agent("f_installer/1.0")
        .build())
}

fn page(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let mut body = Vec::new();
    agent.get(url).call().map_err(|e| e.to_string())?
        .into_reader().take(8 << 20).read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Returns a direct link to the latest stable 64-bit version.
pub fn resolve(agent: &ureq::Agent, source: Source) -> Result<String, String> {
    match source {
        Source::Direct(url) => Ok(url.into()),
        Source::Nvidia => nvidia_link(&page(agent, "https://www.nvidia.com/en-us/software/nvidia-app/")?),
        Source::WinRar => winrar_link(&page(agent, "https://www.win-rar.com/download.html?&L=0")?),
        Source::LibreOffice => libre_link(&page(agent, "https://download.documentfoundation.org/libreoffice/stable/")?),
        Source::Node => node_link(&page(agent, "https://nodejs.org/dist/index.json")?),
        Source::Python => python_link(&page(agent, "https://www.python.org/downloads/windows/")?),
        Source::Git => git_link(&page(agent, "https://api.github.com/repos/git-for-windows/git/releases/latest")?),
        Source::ClaudeCode => claude_code_link(&page(agent, "https://downloads.claude.ai/claude-code-releases/latest")?),
    }
    .map_err(|e| format!("Could not find the link: {e}"))
}

fn tokens(html: &str) -> impl Iterator<Item = &str> {
    html.split(['"', '\'', ' ', '<', '>', '\\'])
}

fn nvidia_link(html: &str) -> Result<String, String> {
    tokens(html)
        .find(|t| t.starts_with("https://us.download.nvidia.com/nvapp/client/") && t.ends_with("_x64.exe"))
        .map(Into::into)
        .ok_or_else(|| "the NVIDIA page has changed".into())
}

fn winrar_link(html: &str) -> Result<String, String> {
    let files: Vec<&str> = tokens(html).filter(|t| t.contains("/winrar-x64-") && t.ends_with(".exe")).collect();
    let name = |t: &str| t.rsplit("winrar-x64-").next().unwrap_or("").trim_end_matches(".exe").to_string();
    // A file name without a language code is the English version.
    let newest = files.iter().filter_map(|t| name(t).parse::<u32>().ok()).max()
        .ok_or("the WinRAR page has changed")?;
    let link = files.iter().find(|t| name(t) == newest.to_string()).unwrap();
    if link.starts_with("https://www.win-rar.com/") {
        Ok(link.to_string())
    } else if link.starts_with('/') && !link.starts_with("//") {
        Ok(format!("https://www.win-rar.com{link}"))
    } else {
        Err("unexpected WinRAR address".into())
    }
}

fn libre_link(html: &str) -> Result<String, String> {
    let v = tokens(html)
        .filter_map(|t| version(t.strip_suffix('/')?))
        .max()
        .ok_or("the LibreOffice page has changed")?;
    let v = format!("{}.{}.{}", v[0], v[1], v[2]);
    Ok(format!("https://download.documentfoundation.org/libreoffice/stable/{v}/win/x86_64/LibreOffice_{v}_Win_x86-64.msi"))
}

/// Exactly three numbers separated by dots. Betas such as 3.16.0a3 are skipped.
fn version(s: &str) -> Option<[u32; 3]> {
    let n: Vec<u32> = s.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    n.try_into().ok()
}

/// The latest LTS version: regular releases have lts set to false.
fn node_link(json: &str) -> Result<String, String> {
    let v = json.split("\"version\":\"v").skip(1)
        .filter(|r| r.contains("\"lts\":\""))
        .filter_map(|r| version(r.split('"').next()?))
        .max()
        .ok_or("the Node.js version list has changed")?;
    let v = format!("{}.{}.{}", v[0], v[1], v[2]);
    Ok(format!("https://nodejs.org/dist/v{v}/node-v{v}-x64.msi"))
}

fn python_link(html: &str) -> Result<String, String> {
    let v = tokens(html)
        .filter_map(|t| t.strip_prefix("https://www.python.org/ftp/python/")?.split_once("/python-")?.1.strip_suffix("-amd64.exe"))
        .filter_map(version)
        .max()
        .ok_or("the Python page has changed")?;
    let v = format!("{}.{}.{}", v[0], v[1], v[2]);
    Ok(format!("https://www.python.org/ftp/python/{v}/python-{v}-amd64.exe"))
}

fn git_link(json: &str) -> Result<String, String> {
    tokens(json)
        .find(|t| t.starts_with("https://github.com/git-for-windows/git/releases/download/") && t.contains("/Git-") && t.ends_with("-64-bit.exe"))
        .map(Into::into)
        .ok_or_else(|| "the Git release list has changed".into())
}

fn claude_code_link(text: &str) -> Result<String, String> {
    let v = text.trim();
    version(v).ok_or("unexpected answer about the Claude Code version")?;
    Ok(format!("https://downloads.claude.ai/claude-code-releases/{v}/win32-x64/claude.exe"))
}

pub fn download(agent: &ureq::Agent, url: &str, to: &Path, mut progress: impl FnMut(Option<u8>)) -> Result<(), String> {
    let resp = agent.get(url).call().map_err(|e| e.to_string())?;
    if !resp.get_url().starts_with("https://") {
        return Err("The server redirected to an insecure address".into());
    }
    let total: Option<u64> = resp.header("Content-Length").and_then(|v| v.parse().ok());
    let mut reader = resp.into_reader();
    let mut file = File::create(to).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 256 * 1024];
    let (mut done, mut shown) = (0u64, None);
    // Once all bytes are in, do not wait for the server to close the connection.
    while total != Some(done) {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        let pct = total.filter(|t| *t > 0).map(|t| (done * 100 / t).min(100) as u8);
        if pct != shown {
            shown = pct;
            progress(pct);
        }
    }
    if done == 0 || total.is_some_and(|t| t != done) {
        return Err("The file was not fully downloaded".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_skips_arm() {
        let h = r#"<a href="https://us.download.nvidia.com/nvapp/client/1/arm64/N_arm64.exe"><a href="https://us.download.nvidia.com/nvapp/client/1/x64/N_x64.exe">"#;
        assert!(nvidia_link(h).unwrap().ends_with("/x64/N_x64.exe"));
        assert!(nvidia_link(r#""https://evil.example/N_x64.exe""#).is_err());
    }

    #[test]
    fn winrar_takes_newest_english() {
        let base = r#""/f/winrar-x64-730.exe" "https://www.win-rar.com/f/winrar-x64-723uk.exe""#;
        assert_eq!(winrar_link(base).unwrap(), "https://www.win-rar.com/f/winrar-x64-730.exe");
        let both = format!(r#"{base} "https://www.win-rar.com/f/winrar-x64-730uk.exe""#);
        assert!(winrar_link(&both).unwrap().ends_with("winrar-x64-730.exe"));
        assert!(winrar_link(r#""https://evil.example/winrar-x64-900.exe""#).is_err());
    }

    #[test]
    fn node_takes_lts_and_python_skips_beta() {
        let j = r#"[{"version":"v27.1.0","lts":false},{"version":"v26.15.1","lts":"Lithium"},{"version":"v24.9.0","lts":"Krypton"}]"#;
        assert_eq!(node_link(j).unwrap(), "https://nodejs.org/dist/v26.15.1/node-v26.15.1-x64.msi");
        let b = "https://www.python.org/ftp/python";
        let h = format!(r#""{b}/3.16.0/python-3.16.0a3-amd64.exe" "{b}/3.9.9/python-3.9.9-amd64.exe" "{b}/3.15.3/python-3.15.3-amd64.exe""#);
        assert!(python_link(&h).unwrap().ends_with("python-3.15.3-amd64.exe"));
        assert!(claude_code_link("<html>").is_err());
    }

    #[test]
    fn libre_takes_highest_numerically() {
        let h = r#"<a href="26.8.4/">26.8.4/</a><a href="26.8.10/">x</a><a href="25.8.7/">x</a>"#;
        assert!(libre_link(h).unwrap().ends_with("LibreOffice_26.8.10_Win_x86-64.msi"));
    }
}
