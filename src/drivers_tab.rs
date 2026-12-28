//! The Drivers tab.

use crate::{action, drivers::{self, Report}, install::Status, paint_row, RowView, BLUE, INK, LINE, MUTED, RED};
use eframe::egui::*;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone)]
enum Scan { New, Busy, Failed(String), Ready(Report) }

struct Shared { scan: Scan, status: Vec<Status>, running: bool, restart: bool }

pub struct Tab { shared: Arc<Mutex<Shared>>, picked: Vec<bool> }

impl Tab {
    pub fn new() -> Self {
        Tab { shared: Arc::new(Mutex::new(Shared { scan: Scan::New, status: Vec::new(), running: false, restart: false })), picked: Vec::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Shared> { self.shared.lock().unwrap() }

    pub fn running(&self) -> bool { self.lock().running }

    fn scan(&mut self, ctx: &Context) {
        self.picked.clear();
        {
            let mut s = self.lock();
            s.scan = Scan::Busy;
            s.status.clear();
        }
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = drivers::scan();
            let mut s = shared.lock().unwrap();
            s.scan = match result {
                Ok(r) => { s.status = vec![Status::Idle; r.drivers.len()]; Scan::Ready(r) }
                Err(e) => Scan::Failed(e),
            };
            drop(s);
            ctx.request_repaint();
        });
    }

    fn start(&self, report: &Report, rows: Vec<usize>, ctx: &Context) {
        {
            let mut s = self.lock();
            for &i in &rows { s.status[i] = Status::Wait; }
            s.running = true;
        }
        let ids: Vec<String> = rows.iter().map(|&i| report.drivers[i].id.clone()).collect();
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let restart = drivers::install(&ids, |i, st| {
                shared.lock().unwrap().status[rows[i]] = st;
                ctx.request_repaint();
            });
            let mut s = shared.lock().unwrap();
            s.restart |= restart;
            s.running = false;
            drop(s);
            ctx.request_repaint();
        });
    }

    /// `blocked`: programs are being installed now.
    pub fn draw(&mut self, ui: &mut Ui, blocked: bool) {
        if matches!(self.lock().scan, Scan::New) { self.scan(ui.ctx()); }
        let (scan, status, running, restart) = { let s = self.lock(); (s.scan.clone(), s.status.clone(), s.running, s.restart) };
        let full = ui.max_rect();
        let p = ui.painter().clone();
        let list = Rect::from_min_max(full.min + vec2(16.0, 84.0), full.max - vec2(16.0, 112.0));
        p.rect(list, 8.0, Color32::WHITE, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);

        let report = match scan {
            Scan::Ready(r) => r,
            other => {
                let failed = if let Scan::Failed(e) = &other { Some(e) } else { None };
                ui.allocate_new_ui(UiBuilder::new().max_rect(list.shrink2(vec2(24.0, 0.0))), |ui| ui.vertical_centered(|ui| {
                    ui.add_space(list.height() / 2.0 - 60.0);
                    let (title, text) = match failed {
                        Some(e) => ("Could not check for drivers", e.as_str()),
                        None => {
                            ui.add(Spinner::new().size(28.0).color(BLUE));
                            ui.add_space(8.0);
                            ("Looking for drivers…", "Windows Update is checking your hardware. This can take a few minutes.")
                        }
                    };
                    ui.label(RichText::new(title).size(16.0).color(INK));
                    ui.add_space(4.0);
                    ui.label(RichText::new(text).size(13.0).color(MUTED));
                }));
                if action(ui, if failed.is_some() { "Try again" } else { "Checking…" }, failed.is_some()) { self.scan(ui.ctx()); }
                return;
            }
        };
        if self.picked.len() != report.drivers.len() {
            self.picked = report.drivers.iter().map(|d| !d.firmware).collect();
        }

        let mut job = text::LayoutJob::simple_singleline(format!("{} · {}", report.pc, report.windows), FontId::proportional(13.0), MUTED);
        job.wrap = text::TextWrapping::truncate_at_width(full.width() - 40.0);
        p.galley(full.min + vec2(20.0, 56.0), ui.fonts(|f| f.layout_job(job)), MUTED);

        // After an install the rows stay as they are until the next scan.
        let ended = !running && status.iter().any(|s| *s != Status::Idle);
        let total = report.drivers.len() + report.unknown.len();
        if total == 0 {
            p.text(list.center(), Align2::CENTER_CENTER, "Windows Update has no new drivers for this PC.", FontId::proportional(15.0), MUTED);
        }
        ui.allocate_new_ui(UiBuilder::new().max_rect(list.shrink(1.0)), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.visuals_mut().clip_rect_margin = 0.0;
            ui.spacing_mut().scroll = style::ScrollStyle { bar_width: 6.0, ..style::ScrollStyle::solid() };
            ScrollArea::vertical().id_salt("drivers").auto_shrink(false).show(ui, |ui| {
                let h = (list.height() - 2.0) / 8.5;
                for i in 0..total {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    let ends = (i == 0, i + 1 == total);
                    if let Some(d) = report.drivers.get(i) {
                        let r = paint_row(ui, row, Id::new(("driver", &d.id)), RowView {
                            icon: "chip", name: &d.name, note: d.note.clone(), idle: if d.missing { "No driver now" } else if d.firmware { "Firmware" } else { "" },
                            status: &status[i], on: self.picked[i], locked: running || ended, checkbox: true, ends, margin: 14.0,
                        });
                        if r.clicked() { self.picked[i] = !self.picked[i]; }
                        if !matches!(status[i], Status::Fail(..)) { r.on_hover_text(&d.title); }
                    } else {
                        let u = &report.unknown[i - report.drivers.len()];
                        let r = paint_row(ui, row, Id::new(("unknown", i)), RowView {
                            icon: "chip", name: &u.name, note: u.hardware.clone(), idle: "Not found",
                            status: &Status::Idle, on: false, locked: true, checkbox: false, ends, margin: 14.0,
                        });
                        r.on_hover_text(format!("This device has no driver, and Windows Update does not offer one.\nLook on the website of the PC maker.\n{}", u.hardware));
                    }
                }
            });
        });

        let picked: Vec<usize> = (0..self.picked.len()).filter(|&i| self.picked[i]).collect();
        let failed: Vec<usize> = picked.iter().copied().filter(|&i| matches!(status[i], Status::Fail(..))).collect();
        let (n, ok) = (picked.len(), picked.iter().filter(|&&i| status[i] == Status::Done).count());
        let retry = ended && !failed.is_empty();
        let after = if restart { " Restart Windows to finish." } else { "" };
        let summary = if running { format!("Installed: {ok} of {n}. Do not turn off the PC.") }
            else if retry { format!("Installed: {ok} of {n}. Hover over an error to see why.{}", if restart { " Restart needed." } else { "" }) }
            else if ended { format!("All installed: {ok} of {n}.{after}") }
            else if blocked { "Wait until the programs are installed.".into() }
            else if restart { after.trim().into() }
            else if n == 0 { "Nothing selected".into() }
            else { format!("Selected: {n}") };
        p.text(pos2(full.left() + 20.0, list.bottom() + 24.0), Align2::LEFT_CENTER, summary, FontId::proportional(14.0), if retry { RED } else { INK });

        let (label, on) = if running { ("Installing…", false) }
            else if retry { ("Retry", !blocked) }
            else if ended || report.drivers.is_empty() { ("Scan again", true) }
            else { ("Install", n > 0 && !blocked) };
        if action(ui, label, on) {
            if retry { self.start(&report, failed, ui.ctx()); }
            else if ended || report.drivers.is_empty() { self.scan(ui.ctx()); }
            else { self.start(&report, picked, ui.ctx()); }
        }
    }

    #[cfg(feature = "demo")]
    pub fn demo(&mut self, stage: &str) {
        let driver = |id: &str, name: &str, note: &str, missing, firmware| drivers::Driver { id: id.into(), name: name.into(), note: note.into(), title: name.into(), missing, firmware };
        let report = Report {
            pc: "Contoso Laptop 15".into(), windows: "Microsoft Windows 11 Home (26300)".into(),
            drivers: vec![
                driver("1", "Intel(R) HID Event Filter", "Intel · 2016-10-27 · 46 KB", true, false),
                driver("2", "Intel(R) Wireless-AC 9462", "Intel · 2026-04-13 · 24.5 MB", false, false),
                driver("3", "Intel(R) Xeon(R) E3 - 1200/1500 v5/6th Gen Intel(R) Core(TM) PCIe Controller (x16) - 1901", "INTEL · 2016-10-03 · 60 KB", false, false),
                driver("4", "System Firmware 1.20", "Contoso · 2026-05-01 · 12.0 MB", false, true),
            ],
            unknown: vec![drivers::Unknown { name: "SM Bus Controller".into(), hardware: "PCI\\VEN_8086&DEV_06A3&SUBSYS_00000000&REV_00".into() }],
        };
        let mut s = self.shared.lock().unwrap();
        s.status = vec![Status::Idle; 4];
        s.scan = Scan::Ready(report);
        match stage {
            "drivers-run" => { s.running = true; s.status[..3].clone_from_slice(&[Status::Done, Status::Load(None), Status::Wait]); }
            "drivers-error" => { s.restart = true; s.status[..3].clone_from_slice(&[Status::Done, Status::Fail("Install failed", "demo".into()), Status::Done]); }
            "drivers-done" => { s.restart = true; s.status[..3].fill(Status::Done); }
            "drivers-scan" => s.scan = Scan::Busy,
            "drivers-failed" => s.scan = Scan::Failed("No connection to the update service. (0x8024402C)".into()),
            _ => {}
        }
    }
}
