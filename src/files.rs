//! The standard Windows dialogs for opening and saving a file.

use std::{path::PathBuf, sync::mpsc, thread};
use windows_sys::Win32::UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::GetActiveWindow};

#[derive(Clone, Copy, PartialEq)]
pub enum Pick { Installer, Import, Export }

/// Shows the dialog in its own thread so that the window keeps drawing.
/// Sends None if the user cancels.
pub fn pick(what: Pick, done: impl FnOnce() + Send + 'static) -> mpsc::Receiver<Option<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    // SAFETY: the call has no preconditions. The handle is only passed on as the dialog's owner.
    let owner = unsafe { GetActiveWindow() } as usize;
    thread::spawn(move || {
        let _ = tx.send(show(what, owner));
        done();
    });
    rx
}

fn show(what: Pick, owner: usize) -> Option<PathBuf> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // Pairs of label and pattern, each ending in a zero. wide() adds the last one.
    let filter = wide(match what {
        Pick::Installer => "Installers (*.exe, *.msi)\0*.exe;*.msi\0",
        _ => "f_installer list (*.json)\0*.json\0",
    });
    let ext = wide("json");
    let mut name = [0u16; 4096];
    if what == Pick::Export {
        let s = wide("f_installer-programs.json");
        name[..s.len()].copy_from_slice(&s);
    }
    // SAFETY: every buffer outlives the call, and the sizes given match them.
    let ok = unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner as _;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = name.as_mut_ptr();
        o.nMaxFile = name.len() as u32;
        o.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
        if what == Pick::Export {
            o.lpstrDefExt = ext.as_ptr();
            o.Flags |= OFN_OVERWRITEPROMPT;
            GetSaveFileNameW(&mut o)
        } else {
            o.Flags |= OFN_FILEMUSTEXIST;
            GetOpenFileNameW(&mut o)
        }
    };
    let len = name.iter().position(|c| *c == 0)?;
    (ok != 0).then(|| {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&name[..len]).into()
    })
}
