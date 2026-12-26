//! Links `libxkbcommon` using the system's versioned soname.
//!
//! The `xkbcommon` crate used by iced/libcosmic on Wayland declares
//! `#[link(name = "xkbcommon")]`, which normally requires the
//! `libxkbcommon.so` symlink provided by the development package. Instead,
//! this script creates a linker script in OUT_DIR pointing to
//! `libxkbcommon.so.0`, which is present on every Wayland system.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is not set"));
    let lib_dir = out_dir.join("support-lib");
    fs::create_dir_all(&lib_dir).expect("failed to create link directory");

    for (link_name, soname) in [
        ("libxkbcommon.so", "libxkbcommon.so.0"),
        ("libxkbcommon-x11.so", "libxkbcommon-x11.so.0"),
    ] {
        let script = lib_dir.join(link_name);
        fs::write(&script, format!("INPUT({soname})\n"))
            .expect("failed to write linker script");
    }

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
}
