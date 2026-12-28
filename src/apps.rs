//! The list of programs. To add one, add an entry to APPS and a glyph to icon().

use eframe::egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind};

#[derive(Clone, Copy)]
pub enum Source {
    /// A fixed address that always leads to the latest version.
    Direct(&'static str),
    Nvidia,
    WinRar,
    LibreOffice,
    Node,
    Python,
    Git,
    ClaudeCode,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Exe,
    Msi,
    Msix,
    /// A console program, run without a window.
    Console,
}

pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub source: Source,
    pub kind: Kind,
    /// Silent install arguments.
    pub args: &'static str,
    /// Organization in the digital signature. If it differs, the file is not run.
    pub publisher: &'static str,
    /// Name in the Windows list of installed programs, "*" matches by prefix.
    pub display: &'static str,
}

const MSI: &str = "/qn /norestart";
const INNO: &str = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-";

#[rustfmt::skip]
pub const APPS: &[App] = &[
    App { id: "discord", name: "Discord", note: "discord.com", kind: Kind::Exe, args: "-s", publisher: "Discord Inc.", display: "Discord",
        source: Source::Direct("https://discord.com/api/downloads/distributions/app/installers/latest?channel=stable&platform=win&arch=x64") },
    App { id: "steam", name: "Steam", note: "store.steampowered.com", kind: Kind::Exe, args: "/S", publisher: "Valve Corp.", display: "Steam",
        source: Source::Direct("https://cdn.cloudflare.steamstatic.com/client/installer/SteamSetup.exe") },
    App { id: "nvidia", name: "NVIDIA App", note: "nvidia.com, replaces GeForce Experience", kind: Kind::Exe, args: "-s -noreboot -noeula -nofinish -nosplash", publisher: "NVIDIA Corporation", display: "NVIDIA App*",
        source: Source::Nvidia },
    App { id: "winrar", name: "WinRAR", note: "win-rar.com", kind: Kind::Exe, args: "/S", publisher: "win.rar GmbH", display: "WinRAR*",
        source: Source::WinRar },
    App { id: "chrome", name: "Google Chrome", note: "google.com/chrome", kind: Kind::Msi, args: MSI, publisher: "Google LLC", display: "Google Chrome",
        source: Source::Direct("https://dl.google.com/dl/chrome/install/googlechromestandaloneenterprise64.msi") },
    App { id: "firefox", name: "Mozilla Firefox", note: "firefox.com", kind: Kind::Exe, args: "/S", publisher: "Mozilla Corporation", display: "Mozilla Firefox*",
        source: Source::Direct("https://download.mozilla.org/?product=firefox-latest-ssl&os=win64&lang=en-US") },
    App { id: "telegram", name: "Telegram Desktop", note: "desktop.telegram.org", kind: Kind::Exe, args: INNO, publisher: "Telegram FZ-LLC", display: "Telegram Desktop*",
        source: Source::Direct("https://telegram.org/dl/desktop/win64") },
    App { id: "epic", name: "Epic Games Launcher", note: "epicgames.com", kind: Kind::Msi, args: MSI, publisher: "Epic Games Inc.", display: "Epic Games Launcher",
        source: Source::Direct("https://launcher-public-service-prod06.ol.epicgames.com/launcher/api/installer/download/EpicGamesLauncherInstaller.msi") },
    App { id: "libre", name: "LibreOffice", note: "libreoffice.org", kind: Kind::Msi, args: MSI, publisher: "The Document Foundation", display: "LibreOffice*",
        source: Source::LibreOffice },
    App { id: "node", name: "Node.js", note: "nodejs.org, includes npm", kind: Kind::Msi, args: MSI, publisher: "OpenJS Foundation", display: "Node.js",
        source: Source::Node },
    App { id: "python", name: "Python", note: "python.org", kind: Kind::Exe, args: "/quiet InstallAllUsers=0 InstallLauncherAllUsers=0 PrependPath=1", publisher: "Python Software Foundation", display: "Python 3.*",
        source: Source::Python },
    App { id: "git", name: "Git", note: "git-scm.com", kind: Kind::Exe, args: INNO, publisher: "Johannes Schindelin", display: "Git",
        source: Source::Git },
    App { id: "claude-code", name: "Claude Code", note: "claude.com, for the terminal", kind: Kind::Console, args: "install", publisher: "Anthropic, PBC", display: "Claude Code",
        source: Source::ClaudeCode },
    App { id: "claude", name: "Claude", note: "claude.com, desktop app", kind: Kind::Msix, args: "", publisher: "Anthropic, PBC", display: "Claude",
        source: Source::Direct("https://claude.ai/api/desktop/win32/x64/msix/latest/redirect") },
];

/// A simple 24×24 outline glyph, `o` is its top left corner.
pub fn icon(p: &Painter, id: &str, o: Pos2) {
    let s = Stroke::new(1.6_f32, Color32::from_rgb(0x3d, 0x3d, 0x3d));
    let at = |x: f32, y: f32| o + vec2(x, y);
    let line = |pts: &[(f32, f32)]| { p.line(pts.iter().map(|&(x, y)| at(x, y)).collect(), s); };
    let rect = |x: f32, y: f32, w: f32, h: f32, r: u8| {
        p.rect_stroke(Rect::from_min_size(at(x, y), vec2(w, h)), CornerRadius::same(r), s, StrokeKind::Middle);
    };
    let ring = |x: f32, y: f32, r: f32| { p.circle_stroke(at(x, y), r, s); };
    match id {
        "discord" => line(&[(4., 5.), (20., 5.), (20., 16.), (10., 16.), (5., 20.), (5., 16.), (4., 16.), (4., 5.)]),
        "steam" => {
            rect(3., 7., 18., 11., 5);
            line(&[(8., 10.5), (8., 14.5)]);
            line(&[(6., 12.5), (10., 12.5)]);
            p.circle_filled(at(16., 12.5), 1.3, s.color);
        }
        "nvidia" | "chip" => {
            rect(7., 7., 10., 10., 0);
            for k in [10., 14.] {
                line(&[(k, 3.), (k, 7.)]);
                line(&[(k, 17.), (k, 21.)]);
                line(&[(3., k), (7., k)]);
                line(&[(17., k), (21., k)]);
            }
        }
        "winrar" => {
            rect(4., 4., 16., 5., 0);
            line(&[(5.5, 9.), (5.5, 20.), (18.5, 20.), (18.5, 9.)]);
            line(&[(10., 13.), (14., 13.)]);
        }
        "chrome" => {
            ring(12., 12., 9.);
            line(&[(3., 12.), (21., 12.)]);
            let arc: Vec<Pos2> = (0..=32).map(|i| {
                let a = i as f32 / 32.0 * std::f32::consts::TAU;
                pos2(o.x + 12. + 4. * a.cos(), o.y + 12. + 9. * a.sin())
            }).collect();
            p.line(arc, s);
        }
        "firefox" => {
            ring(12., 12., 9.);
            line(&[(15.5, 8.5), (13.5, 13.5), (8.5, 15.5), (10.5, 10.5), (15.5, 8.5)]);
        }
        "telegram" => line(&[(21., 4.), (3., 11.), (9., 13.5), (18., 7.), (11., 15.), (17., 20.), (21., 4.)]),
        "epic" => {
            line(&[(5., 8.), (19., 8.), (20., 20.), (4., 20.), (5., 8.)]);
            line(&[(9., 8.), (9., 6.), (10., 4.), (12., 3.2), (14., 4.), (15., 6.), (15., 8.)]);
        }
        "libre" => {
            line(&[(6., 3.), (14., 3.), (18., 7.), (18., 21.), (6., 21.), (6., 3.)]);
            line(&[(14., 3.), (14., 7.), (18., 7.)]);
            line(&[(9., 12.), (15., 12.)]);
            line(&[(9., 16.), (15., 16.)]);
        }
        "node" => line(&[(12., 3.), (20., 7.5), (20., 16.5), (12., 21.), (4., 16.5), (4., 7.5), (12., 3.)]),
        "python" => {
            line(&[(8., 7.), (3., 12.), (8., 17.)]);
            line(&[(16., 7.), (21., 12.), (16., 17.)]);
            line(&[(13.5, 5.), (10.5, 19.)]);
        }
        "git" => {
            ring(7., 5.5, 2.2);
            ring(7., 18.5, 2.2);
            ring(17., 8.5, 2.2);
            line(&[(7., 7.7), (7., 16.3)]);
            line(&[(17., 10.7), (16., 13.), (7., 14.5)]);
        }
        "claude-code" => {
            rect(3., 4., 18., 16., 2);
            line(&[(7., 9.), (10., 12.), (7., 15.)]);
            line(&[(12.5, 15.), (17., 15.)]);
        }
        "claude" => {
            for i in 0..4 {
                let v = vec2((i as f32 * std::f32::consts::FRAC_PI_4).cos(), (i as f32 * std::f32::consts::FRAC_PI_4).sin()) * 8.5;
                p.line_segment([at(12., 12.) - v, at(12., 12.) + v], s);
            }
        }
        // Programs added by the user: a box.
        _ => {
            line(&[(12., 3.), (20., 7.), (20., 17.), (12., 21.), (4., 17.), (4., 7.), (12., 3.)]);
            line(&[(4., 7.), (12., 11.), (20., 7.)]);
            line(&[(12., 11.), (12., 21.)]);
        }
    }
}
