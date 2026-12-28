#![windows_subsystem = "windows"]

mod apps;
mod custom;
mod drivers;
mod drivers_tab;
mod files;
mod install;
mod net;
mod sign;

use apps::APPS;
use custom::Custom;
use eframe::egui::*;
use files::Pick;
use install::{Job, Status};
use std::{path::PathBuf, sync::{mpsc, Arc, Mutex}};

const BG: Color32 = Color32::from_rgb(0xf3, 0xf3, 0xf3);
const INK: Color32 = Color32::from_rgb(0x1b, 0x1b, 0x1b);
const MUTED: Color32 = Color32::from_rgb(0x61, 0x61, 0x61);
const BLUE: Color32 = Color32::from_rgb(0x00, 0x5f, 0xb8);
const RED: Color32 = Color32::from_rgb(0xb3, 0x26, 0x1e);
const LINE: Color32 = Color32::from_rgb(0xe2, 0xe2, 0xe2);

#[derive(Clone, Copy, PartialEq)]
enum Phase { Pick, Run, End }

#[derive(Clone, Copy, PartialEq)]
enum Tab { Programs, Drivers }

struct Shared { status: Vec<Status>, running: bool }

/// What the user has typed in the "Add a program" dialog.
#[derive(Default)]
struct Form { name: String, source: String, args: String, error: String }

struct Window {
    tab: Tab,
    drivers: drivers_tab::Tab,
    shared: Arc<Mutex<Shared>>,
    phase: Phase,
    picked: Vec<bool>,
    installed: Vec<bool>,
    /// The row the list has already scrolled to.
    active: Option<usize>,
    /// Programs added by the user. Their rows follow the built-in ones.
    custom: Vec<Custom>,
    form: Option<Form>,
    /// A file dialog that is open now.
    picking: Option<(Pick, mpsc::Receiver<Option<PathBuf>>)>,
    /// Sends the answer about a publisher to the install thread.
    answer: Option<mpsc::Sender<bool>>,
    /// A one-time message shown in place of the summary.
    notice: String,
    /// A new row to scroll to.
    reveal: Option<usize>,
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--check") {
        std::process::exit(check(&args[1..]));
    }
    if args.first().is_some_and(|a| a == "--drivers") {
        std::process::exit(list_drivers());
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
    let jobs: Vec<(usize, Job)> = list.iter().map(|&i| (i, Job::from(&APPS[i]))).collect();
    install::run(&jobs, false, |i, s| match s {
        Status::Done => println!("{}: OK", APPS[i].id),
        Status::Fail(short, detail) => {
            bad.set(1);
            println!("{}: {short}: {detail}", APPS[i].id);
        }
        _ => {}
    }, |_, _| false);
    bad.get()
}

/// `--drivers`: shows what Windows Update offers for this PC, but installs nothing.
fn list_drivers() -> i32 {
    match drivers::scan() {
        Ok(r) => {
            println!("{}\n{}", r.pc, r.windows);
            for d in &r.drivers { println!("{}: {} ({})", if d.missing { "MISSING" } else { "UPDATE" }, d.name, d.note); }
            for u in &r.unknown { println!("NOT FOUND: {} ({})", u.name, u.hardware); }
            0
        }
        Err(e) => { println!("Failed: {e}"); 1 }
    }
}

impl Window {
    fn new(cc: &eframe::CreationContext) -> Self {
        cc.egui_ctx.set_theme(Theme::Light);
        fonts(&cc.egui_ctx);
        let mut w = Window {
            tab: Tab::Programs,
            drivers: drivers_tab::Tab::new(),
            shared: Arc::new(Mutex::new(Shared { status: Vec::new(), running: false })),
            phase: Phase::Pick,
            picked: Vec::new(),
            installed: Vec::new(),
            active: None,
            custom: custom::store().map(|p| custom::load(&p)).unwrap_or_default(),
            form: None,
            picking: None,
            answer: None,
            notice: String::new(),
            reveal: None,
        };
        w.reset();
        #[cfg(feature = "demo")]
        w.demo();
        w
    }

    /// Back to choosing, with nothing selected.
    fn reset(&mut self) {
        self.installed = install::installed(&self.custom);
        self.picked = vec![false; self.installed.len()];
        self.shared.lock().unwrap().status = vec![Status::Idle; self.installed.len()];
        self.phase = Phase::Pick;
    }

    /// Fits the rows to the list of custom programs, keeping what is selected.
    fn resize(&mut self) {
        let n = APPS.len() + self.custom.len();
        self.picked.resize(n, false);
        self.shared.lock().unwrap().status = vec![Status::Idle; n];
        self.installed = install::installed(&self.custom);
    }

    /// Replaces the list of custom programs, but only if it could be saved.
    fn store(&mut self, list: Vec<Custom>) -> Result<(), String> {
        custom::save(&custom::store().ok_or("User folder not found.")?, &list)?;
        self.custom = list;
        Ok(())
    }

    #[cfg(feature = "demo")]
    fn demo(&mut self) {
        let Some(stage) = std::env::args().skip_while(|a| a != "--demo").nth(1) else { return };
        if stage.starts_with("drivers") {
            self.tab = Tab::Drivers;
            self.drivers.demo(&stage);
            return;
        }
        self.custom.clear();
        self.resize();
        self.installed = APPS.iter().map(|a| a.id == "chrome").collect();
        if stage == "empty" { return; }
        if matches!(stage.as_str(), "add" | "custom" | "ask") {
            self.custom = vec![
                Custom::new("Notepad++", "https://github.com/notepad-plus-plus/npp.exe", "/S").unwrap(),
                Custom::new("A program with a very long name that cannot fit in its row", "C:\\Files\\setup.msi", "").unwrap(),
            ];
            self.resize();
            self.reveal = Some(APPS.len() + 1);
            self.picked[APPS.len()] = true;
            if stage == "add" {
                self.form = Some(Form { name: "7-Zip".into(), source: "http://7-zip.org/a.exe".into(), error: "Only secure https:// links are allowed.".into(), ..Default::default() });
            } else if stage == "ask" {
                self.phase = Phase::Run;
                let mut s = self.shared.lock().unwrap();
                s.running = true;
                s.status[APPS.len()] = Status::Ask("Notepad++".into());
            }
            return;
        }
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
        self.notice.clear();
        let jobs: Vec<(usize, Job)> = ids.iter().map(|&i| (i, match APPS.get(i) {
            Some(a) => a.into(),
            None => (&self.custom[i - APPS.len()]).into(),
        })).collect();
        let (tx, rx) = mpsc::channel();
        self.answer = Some(tx);
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let show = |i: usize, st| {
                shared.lock().unwrap().status[i] = st;
                ctx.request_repaint();
            };
            install::run(&jobs, true, show, |i, who| {
                show(i, Status::Ask(who.into()));
                rx.recv().unwrap_or(false)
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
        CentralPanel::default().frame(Frame::NONE.fill(BG)).show(ctx, |ui| {
            self.tabs(ui);
            match self.tab {
                Tab::Programs => self.draw(ui, &status),
                Tab::Drivers => self.drivers.draw(ui, running),
            }
        });
        self.picked_file();
        self.add_dialog(ctx);
        self.ask_dialog(ctx, &status);
    }
}

impl Window {
    fn tabs(&mut self, ui: &mut Ui) {
        let p = ui.painter().clone();
        let mut x = ui.max_rect().left() + 20.0;
        for (tab, name) in [(Tab::Programs, "Programs"), (Tab::Drivers, "Drivers")] {
            let on = self.tab == tab;
            let g = p.layout_no_wrap(name.into(), semi(22.0), if on { INK } else { MUTED });
            let rect = Rect::from_min_size(pos2(x, ui.max_rect().top() + 10.0), g.size() + vec2(0.0, 8.0));
            let r = ui.interact(rect, Id::new(name), Sense::click());
            r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, name));
            p.galley_with_override_text_color(rect.min, g, if on || r.hovered() { INK } else { MUTED });
            if on { p.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), rect.max), 1.5, BLUE); }
            focus_ring(&p, &r, rect.expand2(vec2(5.0, 1.0)));
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() { self.tab = tab; }
            x = rect.right() + 24.0;
        }
    }

    fn draw(&mut self, ui: &mut Ui, status: &[Status]) {
        let full = ui.max_rect();
        let p = ui.painter().clone();
        let list = Rect::from_min_max(full.min + vec2(16.0, 58.0), full.max - vec2(16.0, 112.0));
        p.rect(list, 8.0, Color32::WHITE, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        // Rows are sized so that the last visible one is cut in half, showing that the list scrolls.
        let h = (list.height() - 2.0) / 9.5;
        let active = status.iter().position(|s| matches!(s, Status::Load(_) | Status::Check | Status::Ask(_) | Status::Install));
        let follow = active != self.active && active.is_some();
        self.active = active;
        let reveal = self.reveal.take();
        let mut remove = None;
        ui.allocate_new_ui(UiBuilder::new().max_rect(list.shrink(1.0)), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.visuals_mut().clip_rect_margin = 0.0;
            ui.spacing_mut().scroll = style::ScrollStyle { bar_width: 6.0, ..style::ScrollStyle::solid() };
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (i, state) in status.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    if self.row(ui, i, row, state) { remove = Some(i - APPS.len()); }
                    if (follow && active == Some(i)) || reveal == Some(i) { ui.scroll_to_rect(row, Some(Align::Center)); }
                }
            });
        });

        if let Some(k) = remove {
            let mut list = self.custom.clone();
            list.remove(k);
            match self.store(list) {
                Ok(()) => { self.picked.remove(APPS.len() + k); self.resize(); }
                Err(e) => self.notice = e,
            }
            ui.ctx().request_repaint();
            return;
        }

        let picked: Vec<usize> = (0..self.picked.len()).filter(|&i| self.picked[i]).collect();
        let failed: Vec<usize> = picked.iter().copied().filter(|&i| matches!(status[i], Status::Fail(..))).collect();
        let (n, ok) = (picked.len(), picked.iter().filter(|&&i| status[i] == Status::Done).count());
        let retry = self.phase == Phase::End && !failed.is_empty();
        let blocked = self.drivers.running();
        let summary = match self.phase {
            Phase::Pick if blocked => "Wait until the drivers are installed.".into(),
            Phase::Pick if !self.notice.is_empty() => self.notice.clone(),
            Phase::Pick if n == 0 => "Nothing selected".into(),
            Phase::Pick => format!("Selected: {n}"),
            Phase::Run => format!("Installed: {ok} of {n}"),
            Phase::End if retry => format!("Installed: {ok} of {n}. Hover over an error to see why."),
            Phase::End => format!("All installed: {ok} of {n}"),
        };
        p.text(pos2(full.left() + 20.0, list.bottom() + 24.0), Align2::LEFT_CENTER, summary, FontId::proportional(14.0), if retry { RED } else { INK });

        if self.phase == Phase::Pick {
            let rect = Rect::from_min_max(pos2(full.right() - 146.0, list.bottom() + 8.0), pos2(full.right() - 16.0, list.bottom() + 40.0));
            let r = ui.put(rect, Button::new(RichText::new("+ Add program").size(14.0).color(BLUE)).fill(Color32::WHITE)
                .stroke(Stroke::new(1.0_f32, LINE)).corner_radius(6.0).min_size(rect.size()));
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.notice.clear();
                self.form = Some(Form::default());
            }
        }

        let label = match self.phase {
            Phase::Pick => "Install",
            Phase::Run => "Installing…",
            Phase::End if retry => "Retry",
            Phase::End => "Done",
        };
        let on = match self.phase {
            Phase::Pick => n > 0 && !blocked,
            Phase::Run => false,
            Phase::End => !(retry && blocked),
        };
        if action(ui, label, on) {
            match self.phase {
                Phase::Pick => self.start(picked, ui.ctx()),
                _ if retry => self.start(failed, ui.ctx()),
                _ => self.reset(),
            }
        }
    }

    /// Draws a row. Returns true if the user wants to remove this program.
    fn row(&mut self, ui: &mut Ui, i: usize, row: Rect, status: &Status) -> bool {
        let own = i.checked_sub(APPS.len()).map(|k| &self.custom[k]);
        let (id, key, name, note) = match own {
            Some(c) => ("custom", Id::new(("custom", &c.source)), c.name.clone(), c.note()),
            None => (APPS[i].id, Id::new(APPS[i].id), APPS[i].name.to_string(), APPS[i].note.to_string()),
        };
        let removable = own.is_some() && self.phase == Phase::Pick;
        let locked = self.phase != Phase::Pick || self.installed[i];
        let r = paint_row(ui, row, key, RowView {
            icon: id, name: &name, note, idle: if self.installed[i] { "Already installed" } else { "" },
            status, on: self.picked[i], locked, checkbox: true, ends: (i == 0, i + 1 == self.picked.len()),
            margin: if removable { 44.0 } else { 14.0 },
        });
        if r.clicked() {
            self.picked[i] = !self.picked[i];
            self.notice.clear();
        }

        if !removable { return false; }
        let p = ui.painter().clone();
        let cross = Rect::from_center_size(pos2(row.right() - 22.0, row.center().y), vec2(28.0, 28.0));
        let r = ui.interact(cross, key.with("remove"), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Remove {name}")));
        if r.hovered() { p.rect_filled(cross, 4.0, Color32::from_rgb(0xe8, 0xe8, 0xe8)); }
        let (c, d, s) = (cross.center(), 4.5, Stroke::new(1.4_f32, if r.hovered() { RED } else { MUTED }));
        p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
        p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
        focus_ring(&p, &r, cross);
        r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Remove from the list").clicked()
    }

    fn pick(&mut self, what: Pick, ctx: &Context) {
        let ctx = ctx.clone();
        self.picking = Some((what, files::pick(what, move || ctx.request_repaint())));
    }

    /// Handles the answer of a file dialog, if there is one.
    fn picked_file(&mut self) {
        let Some((what, rx)) = &self.picking else { return };
        let (what, path) = match rx.try_recv() {
            Ok(p) => (*what, p),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => (*what, None),
        };
        self.picking = None;
        let Some(path) = path else { return };
        let result = match what {
            Pick::Installer => {
                if let Some(f) = &mut self.form {
                    if f.name.trim().is_empty() {
                        f.name = path.file_stem().unwrap_or_default().to_string_lossy().chars().take(60).collect();
                    }
                    f.source = path.display().to_string();
                    f.error.clear();
                }
                return;
            }
            Pick::Export => custom::export(&path, &self.custom).map(|n| format!("Exported links: {n}")),
            Pick::Import => {
                let mut list = self.custom.clone();
                custom::import(&path, &mut list).and_then(|(added, skipped)| {
                    self.store(list)?;
                    self.resize();
                    if added > 0 { self.reveal = Some(self.picked.len() - 1); }
                    Ok(if skipped > 0 { format!("Added: {added}, skipped: {skipped}") } else { format!("Added: {added}") })
                })
            }
        };
        match result {
            Ok(text) => { self.notice = text; self.form = None; }
            Err(e) => if let Some(f) = &mut self.form { f.error = e },
        }
    }

    fn add_dialog(&mut self, ctx: &Context) {
        let Some(mut form) = self.form.take() else { return };
        let idle = self.picking.is_none();
        let can_export = self.custom.iter().any(Custom::is_link);
        let (mut open, mut add, mut pick) = (true, false, None);
        dialog(ctx, "add", |ui| {
            ui.label(RichText::new("Add a program").font(semi(20.0)));
            ui.add_space(8.0);
            field(ui, "Name", "Shown in the list", &mut form.name);
            field(ui, "Link or file", "https://… or a path to .exe or .msi", &mut form.source);
            if ui.add_enabled(idle, Link::new(RichText::new("Choose a file…").size(14.0).color(BLUE))).clicked() { pick = Some(Pick::Installer); }
            ui.add_space(6.0);
            field(ui, "Silent arguments (optional)", "For example /S", &mut form.args);
            ui.label(RichText::new("Leave empty to see the installer's own window.").size(13.0).color(MUTED));
            if !form.error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&form.error).size(14.0).color(RED));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                add = button(ui, "Add", true, idle);
                if button(ui, "Cancel", false, idle) { open = false; }
            });
            ui.add_space(6.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add_enabled(idle, Link::new(RichText::new("Import list…").size(14.0).color(BLUE))).clicked() { pick = Some(Pick::Import); }
                ui.add_space(12.0);
                if ui.add_enabled(idle && can_export, Link::new(RichText::new("Export list…").size(14.0).color(BLUE))).clicked() { pick = Some(Pick::Export); }
            });
        });
        if idle && ctx.input(|i| i.key_pressed(Key::Escape)) { open = false; }
        if let Some(what) = pick { self.pick(what, ctx); }
        if add {
            let result = Custom::new(&form.name, &form.source, &form.args).and_then(|c| {
                if self.custom.iter().any(|x| x.source == c.source) { return Err("This program is already in the list.".into()); }
                let mut list = self.custom.clone();
                list.push(c);
                self.store(list)
            });
            match result {
                Ok(()) => {
                    self.resize();
                    let last = self.picked.len() - 1;
                    self.picked[last] = !self.installed[last];
                    self.reveal = Some(last);
                    open = false;
                }
                Err(e) => form.error = e,
            }
        }
        if open { self.form = Some(form); } else { ctx.request_repaint(); }
    }

    /// Asks about a publisher seen for the first time.
    fn ask_dialog(&mut self, ctx: &Context, status: &[Status]) {
        let Some((i, who)) = status.iter().enumerate().find_map(|(i, s)| match s { Status::Ask(w) => Some((i, w)), _ => None }) else { return };
        let Some(c) = i.checked_sub(APPS.len()).and_then(|k| self.custom.get(k)) else { return };
        let mut answer = None;
        dialog(ctx, "ask", |ui| {
            ui.label(RichText::new("Do you trust this publisher?").font(semi(20.0)));
            ui.add_space(8.0);
            let args = if c.args.is_empty() { "none" } else { &c.args };
            for (label, value) in [("Program", c.name.as_str()), ("Signed by", who), ("From", &c.source), ("Arguments", args)] {
                ui.label(RichText::new(label).size(13.0).color(MUTED));
                ui.add(Label::new(RichText::new(value).size(15.0)).wrap());
                ui.add_space(4.0);
            }
            ui.add_space(4.0);
            ui.label(RichText::new("The signature is valid, but it does not prove that the program is safe. Continue only if you know this publisher.").size(14.0));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if button(ui, "Install", true, true) { answer = Some(true); }
                if button(ui, "Cancel", false, true) { answer = Some(false); }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) { answer = Some(false); }
        let Some(yes) = answer else { return };
        if yes {
            let mut list = self.custom.clone();
            list[i - APPS.len()].publisher = Some(who.clone());
            // If this cannot be saved, the only effect is the same question next time.
            let _ = self.store(list);
        }
        // Set here so that the dialog does not come back before the install thread reports.
        self.shared.lock().unwrap().status[i] = Status::Check;
        if let Some(tx) = &self.answer { let _ = tx.send(yes); }
        ctx.request_repaint();
    }
}

/// What a row of either list shows.
struct RowView<'a> {
    icon: &'a str,
    name: &'a str,
    note: String,
    /// Text on the right before anything happens.
    idle: &'a str,
    status: &'a Status,
    on: bool,
    locked: bool,
    checkbox: bool,
    /// Whether this is the first and the last row.
    ends: (bool, bool),
    /// Space to the right of the status.
    margin: f32,
}

fn paint_row(ui: &mut Ui, row: Rect, key: Id, v: RowView) -> Response {
    let (status, on, locked) = (v.status, v.on, v.locked);
    let r = ui.interact(row, key, if locked { Sense::hover() } else { Sense::click() });
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, !locked, on, v.name));

    let p = ui.painter().clone();
    let bg = match status {
        Status::Fail(..) => Color32::from_rgb(0xfd, 0xec, 0xeb),
        _ if on => Color32::from_rgb(0xee, 0xf5, 0xfc),
        _ if !locked && r.hovered() => Color32::from_rgb(0xf7, 0xf7, 0xf7),
        _ => Color32::WHITE,
    };
    let c = |yes: bool| if yes { 7 } else { 0 };
    let (top, bottom) = (c(v.ends.0), c(v.ends.1));
    p.rect_filled(row, CornerRadius { nw: top, ne: top, sw: bottom, se: bottom }, bg);
    if bottom == 0 {
        p.hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0_f32, Color32::from_rgb(0xee, 0xee, 0xee)));
    }

    let box_ = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), vec2(20.0, 20.0));
    if !v.checkbox {
        // Nothing to choose here.
    } else if on {
        p.rect_filled(box_, 4.0, if locked { Color32::from_rgb(0x9a, 0x9a, 0x9a) } else { BLUE });
        let o = box_.min;
        p.line(vec![o + vec2(5.0, 10.5), o + vec2(8.7, 14.0), o + vec2(15.0, 6.8)], Stroke::new(1.8_f32, Color32::WHITE));
    } else {
        let line = if locked { Color32::from_rgb(0xc4, 0xc4, 0xc4) } else { Color32::from_rgb(0x76, 0x76, 0x76) };
        p.rect(box_, 4.0, Color32::WHITE, Stroke::new(1.0_f32, line), StrokeKind::Inside);
    }
    apps::icon(&p, v.icon, pos2(row.left() + 46.0, row.center().y - 12.0));

    let (text, ink) = match status {
        Status::Idle => (v.idle.to_string(), MUTED),
        Status::Wait => ("Waiting".into(), MUTED),
        Status::Load(Some(n)) => (format!("Downloading {n}%"), BLUE),
        Status::Load(None) => ("Downloading…".into(), BLUE),
        Status::Check => ("Checking signature".into(), BLUE),
        Status::Ask(_) => ("Confirm publisher".into(), BLUE),
        Status::Install => ("Installing…".into(), BLUE),
        Status::Done => ("Done".into(), INK),
        Status::Fail(short, _) => (short.to_string(), RED),
    };
    let font = if matches!(status, Status::Done | Status::Fail(..)) { semi(13.0) } else { FontId::proportional(13.0) };
    // A long note gives way to the status.
    let note = if text.is_empty() { v.note } else { v.note.split(',').next().unwrap_or_default().to_string() };
    let x = row.left() + 82.0;
    let right = row.right() - v.margin;
    let left = p.text(pos2(right, row.center().y), Align2::RIGHT_CENTER, text, font, ink).left();
    for (y, text, size, color) in [(-9.0, v.name.to_string(), 15.0, INK), (10.0, note, 12.0, MUTED)] {
        let mut job = text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
        job.wrap = text::TextWrapping::truncate_at_width(left - 10.0 - x);
        let g = ui.fonts(|f| f.layout_job(job));
        p.galley(pos2(x, row.center().y + y - g.size().y / 2.0), g, color);
    }
    let bar = match status {
        Status::Load(n) => n.unwrap_or(0) as f32 / 100.0,
        Status::Check | Status::Ask(_) | Status::Install => 1.0,
        _ => 0.0,
    };
    if bar > 0.0 {
        p.rect_filled(Rect::from_min_size(pos2(row.left(), row.bottom() - 3.0), vec2(row.width() * bar, 3.0)), 0.0, BLUE);
    }
    focus_ring(&p, &r, row.shrink(1.0));
    if let Status::Fail(_, detail) = status {
        r.on_hover_text(detail)
    } else if !locked {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

/// The big button at the bottom. Returns true if it was clicked.
fn action(ui: &mut Ui, label: &str, on: bool) -> bool {
    let (full, p) = (ui.max_rect(), ui.painter().clone());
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
    on && r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn dialog(ctx: &Context, id: &str, content: impl FnOnce(&mut Ui)) {
    let frame = Frame::new().fill(Color32::WHITE).corner_radius(8.0).inner_margin(20.0).stroke(Stroke::new(1.0_f32, LINE));
    Modal::new(Id::new(id)).frame(frame).show(ctx, |ui| {
        ui.set_width(372.0);
        ui.visuals_mut().override_text_color = Some(INK);
        ui.visuals_mut().hyperlink_color = BLUE;
        content(ui);
    });
}

fn field(ui: &mut Ui, label: &str, hint: &str, value: &mut String) {
    let l = ui.label(RichText::new(label).size(14.0));
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.extreme_bg_color = Color32::WHITE;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x8a, 0x8a, 0x8a));
        v.selection.stroke = Stroke::new(2.0_f32, BLUE);
        ui.add(TextEdit::singleline(value).hint_text(RichText::new(hint).color(MUTED)).font(FontId::proportional(15.0))
            .margin(Margin::symmetric(8, 7)).desired_width(f32::INFINITY)).labelled_by(l.id);
    });
    ui.add_space(6.0);
}

fn button(ui: &mut Ui, label: &str, primary: bool, enabled: bool) -> bool {
    let (fill, ink) = if primary { (BLUE, Color32::WHITE) } else { (Color32::from_rgb(0xec, 0xec, 0xec), INK) };
    ui.add_enabled(enabled, Button::new(RichText::new(label).font(semi(14.0)).color(ink)).fill(fill).corner_radius(6.0).min_size(vec2(96.0, 36.0))).clicked()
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
