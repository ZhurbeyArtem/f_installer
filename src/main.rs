#![windows_subsystem = "windows"]

mod apps;
mod install;
mod net;
mod sign;

use apps::APPS;
use eframe::egui::*;
use install::Status;
use std::sync::{Arc, Mutex};

const BG: Color32 = Color32::from_rgb(0xf3, 0xf3, 0xf3);
const INK: Color32 = Color32::from_rgb(0x1b, 0x1b, 0x1b);
const MUTED: Color32 = Color32::from_rgb(0x61, 0x61, 0x61);
const BLUE: Color32 = Color32::from_rgb(0x00, 0x5f, 0xb8);
const RED: Color32 = Color32::from_rgb(0xb3, 0x26, 0x1e);
const LINE: Color32 = Color32::from_rgb(0xe2, 0xe2, 0xe2);

#[derive(Clone, Copy, PartialEq)]
enum Phase { Pick, Run, End }

struct Shared { status: Vec<Status>, running: bool }

struct Window {
    shared: Arc<Mutex<Shared>>,
    phase: Phase,
    picked: Vec<bool>,
    installed: Vec<bool>,
    /// The row the list has already scrolled to.
    active: Option<usize>,
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--check") {
        std::process::exit(check(&args[1..]));
    }
    install::clean_stale();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([460.0, 690.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon()),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native("f_installer", options, Box::new(|cc| Ok(Box::new(Window::new(cc)))));
    let _ = std::fs::remove_dir_all(install::temp_dir());
    result
}

/// `--check [id...]`: downloads and checks signatures, but runs nothing.
fn check(ids: &[String]) -> i32 {
    let list: Vec<usize> = (0..APPS.len()).filter(|&i| ids.is_empty() || ids.iter().any(|a| a == APPS[i].id)).collect();
    let bad = std::cell::Cell::new(list.is_empty() as i32);
    install::run(&list, false, |i, s| match s {
        Status::Done => println!("{}: OK", APPS[i].id),
        Status::Fail(short, detail) => {
            bad.set(1);
            println!("{}: {short}: {detail}", APPS[i].id);
        }
        _ => {}
    });
    bad.get()
}

impl Window {
    fn new(cc: &eframe::CreationContext) -> Self {
        cc.egui_ctx.set_theme(Theme::Light);
        fonts(&cc.egui_ctx);
        #[allow(unused_mut)]
        let mut w = Window {
            shared: Arc::new(Mutex::new(Shared { status: vec![Status::Idle; APPS.len()], running: false })),
            phase: Phase::Pick,
            picked: vec![false; APPS.len()],
            installed: install::installed(),
            active: None,
        };
        #[cfg(feature = "demo")]
        w.demo();
        w
    }

    #[cfg(feature = "demo")]
    fn demo(&mut self) {
        let Some(stage) = std::env::args().skip_while(|a| a != "--demo").nth(1) else { return };
        self.installed = APPS.iter().map(|a| a.id == "chrome").collect();
        if stage == "empty" { return; }
        let mut s = self.shared.lock().unwrap();
        for (i, a) in APPS.iter().enumerate() {
            let v = match (a.id, stage.as_str()) {
                ("node" | "python" | "git", "tail") => Status::Done,
                ("claude-code", "tail") => Status::Install,
                ("claude", "tail") => Status::Wait,
                (_, "tail") => continue,
                ("discord", _) => Status::Done,
                ("steam", "run") => Status::Load(Some(62)),
                ("nvidia" | "telegram" | "epic", "run") => Status::Wait,
                ("epic", "error") => Status::Fail("Download failed", "demo".into()),
                ("steam" | "nvidia" | "telegram" | "epic", _) => Status::Done,
                _ => continue,
            };
            s.status[i] = v;
            self.picked[i] = true;
        }
        s.running = matches!(stage.as_str(), "run" | "tail");
        drop(s);
        self.phase = if matches!(stage.as_str(), "run" | "tail") { Phase::Run } else { Phase::End };
    }

    fn start(&mut self, ids: Vec<usize>, ctx: &Context) {
        {
            let mut s = self.shared.lock().unwrap();
            for &i in &ids { s.status[i] = Status::Wait; }
            s.running = true;
        }
        self.phase = Phase::Run;
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            install::run(&ids, true, |i, st| {
                shared.lock().unwrap().status[i] = st;
                ctx.request_repaint();
            });
            shared.lock().unwrap().running = false;
            ctx.request_repaint();
        });
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let (status, running) = { let s = self.shared.lock().unwrap(); (s.status.clone(), s.running) };
        if self.phase == Phase::Run && !running { self.phase = Phase::End; }
        CentralPanel::default().frame(Frame::NONE.fill(BG)).show(ctx, |ui| self.draw(ui, &status));
    }
}

impl Window {
    fn draw(&mut self, ui: &mut Ui, status: &[Status]) {
        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.text(full.min + vec2(20.0, 12.0), Align2::LEFT_TOP, "Choose programs", semi(26.0), INK);

        let list = Rect::from_min_max(full.min + vec2(16.0, 58.0), full.max - vec2(16.0, 112.0));
        p.rect(list, 8.0, Color32::WHITE, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        // Rows are sized so that the last visible one is cut in half, showing that the list scrolls.
        let h = (list.height() - 2.0) / 9.5;
        let active = status.iter().position(|s| matches!(s, Status::Load(_) | Status::Check | Status::Install));
        let follow = active != self.active && active.is_some();
        self.active = active;
        ui.allocate_new_ui(UiBuilder::new().max_rect(list.shrink(1.0)), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.visuals_mut().clip_rect_margin = 0.0;
            ui.spacing_mut().scroll = style::ScrollStyle { bar_width: 6.0, ..style::ScrollStyle::solid() };
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (i, state) in status.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    self.row(ui, i, row, state);
                    if follow && active == Some(i) { ui.scroll_to_rect(row, Some(Align::Center)); }
                }
            });
        });

        let picked: Vec<usize> = (0..APPS.len()).filter(|&i| self.picked[i]).collect();
        let failed: Vec<usize> = picked.iter().copied().filter(|&i| matches!(status[i], Status::Fail(..))).collect();
        let (n, ok) = (picked.len(), picked.iter().filter(|&&i| status[i] == Status::Done).count());
        let retry = self.phase == Phase::End && !failed.is_empty();
        let summary = match self.phase {
            Phase::Pick if n == 0 => "Nothing selected".into(),
            Phase::Pick => format!("Selected: {n}"),
            Phase::Run => format!("Installed: {ok} of {n}"),
            Phase::End if retry => format!("Installed: {ok} of {n}. Hover over an error to see why."),
            Phase::End => format!("All installed: {ok} of {n}"),
        };
        p.text(pos2(full.left() + 20.0, list.bottom() + 24.0), Align2::LEFT_CENTER, summary, FontId::proportional(14.0), if retry { RED } else { INK });

        let label = match self.phase {
            Phase::Pick => "Install",
            Phase::Run => "Installing…",
            Phase::End if retry => "Retry",
            Phase::End => "Done",
        };
        let on = self.phase == Phase::End || (self.phase == Phase::Pick && n > 0);
        let rect = Rect::from_min_size(pos2(full.left() + 16.0, full.bottom() - 62.0), vec2(full.width() - 32.0, 44.0));
        let r = ui.interact(rect, Id::new("go"), if on { Sense::click() } else { Sense::hover() });
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, label));
        let (fill, ink) = match (on, r.hovered()) {
            (false, _) => (Color32::from_rgb(0xd6, 0xd6, 0xd6), Color32::from_rgb(0x5a, 0x5a, 0x5a)),
            (true, true) => (Color32::from_rgb(0x1a, 0x6f, 0xc0), Color32::WHITE),
            (true, false) => (BLUE, Color32::WHITE),
        };
        p.rect_filled(rect, 6.0, fill);
        p.text(rect.center(), Align2::CENTER_CENTER, label, semi(15.0), ink);
        focus_ring(&p, &r, rect.expand(2.0));
        if on && r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            match self.phase {
                Phase::Pick => self.start(picked, ui.ctx()),
                _ if retry => self.start(failed, ui.ctx()),
                _ => {
                    self.shared.lock().unwrap().status.fill(Status::Idle);
                    self.picked.fill(false);
                    self.installed = install::installed();
                    self.phase = Phase::Pick;
                }
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, i: usize, row: Rect, status: &Status) {
        let app = &APPS[i];
        let locked = self.phase != Phase::Pick || self.installed[i];
        let r = ui.interact(row, Id::new(app.id), if locked { Sense::hover() } else { Sense::click() });
        if r.clicked() { self.picked[i] = !self.picked[i]; }
        let on = self.picked[i];
        r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, !locked, on, app.name));

        let p = ui.painter().clone();
        let bg = match status {
            Status::Fail(..) => Color32::from_rgb(0xfd, 0xec, 0xeb),
            _ if on => Color32::from_rgb(0xee, 0xf5, 0xfc),
            _ if !locked && r.hovered() => Color32::from_rgb(0xf7, 0xf7, 0xf7),
            _ => Color32::WHITE,
        };
        let c = |yes: bool| if yes { 7 } else { 0 };
        let (top, bottom) = (c(i == 0), c(i + 1 == APPS.len()));
        p.rect_filled(row, CornerRadius { nw: top, ne: top, sw: bottom, se: bottom }, bg);
        if bottom == 0 {
            p.hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0_f32, Color32::from_rgb(0xee, 0xee, 0xee)));
        }

        let box_ = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), vec2(20.0, 20.0));
        if on {
            p.rect_filled(box_, 4.0, if locked { Color32::from_rgb(0x9a, 0x9a, 0x9a) } else { BLUE });
            let o = box_.min;
            p.line(vec![o + vec2(5.0, 10.5), o + vec2(8.7, 14.0), o + vec2(15.0, 6.8)], Stroke::new(1.8_f32, Color32::WHITE));
        } else {
            let line = if locked { Color32::from_rgb(0xc4, 0xc4, 0xc4) } else { Color32::from_rgb(0x76, 0x76, 0x76) };
            p.rect(box_, 4.0, Color32::WHITE, Stroke::new(1.0_f32, line), StrokeKind::Inside);
        }
        apps::icon(&p, app.id, pos2(row.left() + 46.0, row.center().y - 12.0));

        let (text, ink) = match status {
            Status::Idle if self.installed[i] => ("Already installed".to_string(), MUTED),
            Status::Idle => (String::new(), MUTED),
            Status::Wait => ("Waiting".into(), MUTED),
            Status::Load(Some(n)) => (format!("Downloading {n}%"), BLUE),
            Status::Load(None) => ("Downloading…".into(), BLUE),
            Status::Check => ("Checking signature".into(), BLUE),
            Status::Install => ("Installing…".into(), BLUE),
            Status::Done => ("Done".into(), INK),
            Status::Fail(short, _) => (short.to_string(), RED),
        };
        let font = if matches!(status, Status::Done | Status::Fail(..)) { semi(13.0) } else { FontId::proportional(13.0) };
        // A long note gives way to the status.
        let note = if text.is_empty() { app.note } else { app.note.split(',').next().unwrap_or(app.note) };
        let x = row.left() + 82.0;
        p.text(pos2(x, row.center().y - 9.0), Align2::LEFT_CENTER, app.name, FontId::proportional(15.0), INK);
        p.text(pos2(x, row.center().y + 10.0), Align2::LEFT_CENTER, note, FontId::proportional(12.0), MUTED);
        p.text(pos2(row.right() - 14.0, row.center().y), Align2::RIGHT_CENTER, text, font, ink);

        let bar = match status {
            Status::Load(n) => n.unwrap_or(0) as f32 / 100.0,
            Status::Check | Status::Install => 1.0,
            _ => 0.0,
        };
        if bar > 0.0 {
            p.rect_filled(Rect::from_min_size(pos2(row.left(), row.bottom() - 3.0), vec2(row.width() * bar, 3.0)), 0.0, BLUE);
        }
        focus_ring(&p, &r, row.shrink(1.0));
        if let Status::Fail(_, detail) = status {
            r.on_hover_text(detail);
        } else if !locked {
            r.on_hover_cursor(CursorIcon::PointingHand);
        }
    }
}

fn focus_ring(p: &Painter, r: &Response, rect: Rect) {
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, Stroke::new(2.0_f32, INK), StrokeKind::Inside);
    }
}

fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

/// Uses Segoe UI from Windows itself. If it is missing, the built-in font stays.
fn fonts(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    let base = defs.families[&FontFamily::Proportional].clone();
    let dir = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    for (family, name, file) in [(FontFamily::Proportional, "segoe", "segoeui.ttf"), (FontFamily::Name("semi".into()), "segoe-semi", "seguisb.ttf")] {
        let mut list = base.clone();
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            defs.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            list.insert(0, name.into());
        }
        defs.families.insert(family, list);
    }
    ctx.set_fonts(defs);
}

/// Window icon: a white down arrow on a blue square.
fn icon() -> IconData {
    const N: i32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = ((8 - x).max(x - 55).max(0), (8 - y).max(y - 55).max(0));
            let inside = dx * dx + dy * dy <= 64;
            let c = (2 * x - N + 1).abs();
            let arrow = (c < 8 && (12..32).contains(&y)) || ((30..44).contains(&y) && c < 2 * (44 - y)) || (c < 32 && (48..53).contains(&y));
            let px: [u8; 4] = if !inside { [0; 4] } else if arrow { [255; 4] } else { [0, 0x5f, 0xb8, 255] };
            rgba.extend(px);
        }
    }
    IconData { rgba, width: N as u32, height: N as u32 }
}
