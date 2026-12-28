//! Rust for windows-gnu ships no libshlwapi.a, which a dependency of egui (webbrowser) asks for.
//! The functions themselves are in the windows_x86_64_gnu crate, so an empty archive is enough.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let out = std::env::var("OUT_DIR").unwrap();
        std::fs::write(format!("{out}/libshlwapi.a"), b"!<arch>\n").unwrap();
        println!("cargo:rustc-link-search=native={out}");
    }
}
