//! Links `libxkbcommon` using the system's versioned soname.
//!
//! The `xkbcommon` crate used by iced/libcosmic on Wayland declares
//! `#[link(name = "xkbcommon")]`, which normally requires the
//! `libxkbcommon.so` symlink provided by the development package. Instead,
//! this script locates the runtime `libxkbcommon.so.0` and creates a linker
//! script in OUT_DIR pointing to its absolute path. It also checks the host
//! filesystem mounted at `/run/host`, so builds inside a toolbox/container
//! can use the runtime library from the host desktop.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SEARCH_DIRS: &[&str] = &[
    "/lib64",
    "/usr/lib64",
    "/lib",
    "/usr/lib",
    "/usr/local/lib64",
    "/usr/local/lib",
    "/usr/lib/x86_64-linux-gnu",
    "/lib/x86_64-linux-gnu",
    "/usr/lib/aarch64-linux-gnu",
    "/lib/aarch64-linux-gnu",
    "/run/host/lib64",
    "/run/host/usr/lib64",
    "/run/host/lib",
    "/run/host/usr/lib",
    "/run/host/usr/local/lib64",
    "/run/host/usr/local/lib",
    "/run/host/usr/lib/x86_64-linux-gnu",
    "/run/host/lib/x86_64-linux-gnu",
    "/run/host/usr/lib/aarch64-linux-gnu",
    "/run/host/lib/aarch64-linux-gnu",
];

fn find_library(soname: &str) -> Option<PathBuf> {
    for ldconfig in ["ldconfig", "/sbin/ldconfig", "/usr/sbin/ldconfig"] {
        let Ok(output) = Command::new(ldconfig).arg("-p").output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let listing = String::from_utf8_lossy(&output.stdout);
        for line in listing.lines() {
            let Some((_, path)) = line.split_once("=> ") else {
                continue;
            };
            let path = path.trim();
            if Path::new(path).file_name().and_then(|name| name.to_str()) == Some(soname)
                && Path::new(path).is_file()
            {
                return Some(PathBuf::from(path));
            }
        }
    }

    let mut dirs: Vec<PathBuf> = SEARCH_DIRS.iter().map(PathBuf::from).collect();
    if let Some(paths) = env::var_os("LD_LIBRARY_PATH") {
        dirs.extend(env::split_paths(&paths));
    }
    dirs.into_iter()
        .map(|dir| dir.join(soname))
        .find(|path| path.is_file())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=LD_LIBRARY_PATH");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is not set"));
    let lib_dir = out_dir.join("support-lib");
    fs::create_dir_all(&lib_dir).expect("failed to create link directory");

    for (link_name, soname, required) in [
        ("libxkbcommon.so", "libxkbcommon.so.0", true),
        ("libxkbcommon-x11.so", "libxkbcommon-x11.so.0", false),
    ] {
        let script = lib_dir.join(link_name);
        match find_library(soname) {
            Some(path) => {
                let path = path.display();
                fs::write(&script, format!("INPUT({path})\n"))
                    .expect("failed to write linker script");
            }
            None if required => {
                panic!(
                    "could not find {soname}; install the runtime package \
                     (for example `sudo dnf install libxkbcommon`) or expose it via LD_LIBRARY_PATH"
                );
            }
            None => {
                // Optional library: keep a fallback script so the linker fails
                // clearly only if a feature actually needs it.
                fs::write(&script, format!("INPUT({soname})\n"))
                    .expect("failed to write linker script");
            }
        }
    }

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
}
