//! Pins upstream preset ZIP URLs and SHA-256 checksums in `flatpak/io.github.nicobm.UdevRuleGenerator.yml`.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use regex::Regex;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const MAX_ARCHIVE_BYTES: usize = 50_000_000;
const USER_AGENT: &str = "udev-rule-generator-manifest";

struct Preset {
    id: &'static str,
    url: &'static str,
    zip_name: &'static str,
    prefix: &'static str,
    markers: &'static [&'static str],
}

const PRESETS: &[Preset] = &[
    Preset {
        id: "steam-devices",
        url: "https://github.com/ValveSoftware/steam-devices/archive/refs/tags/v1.0.0.61.zip",
        zip_name: "steam-devices.zip",
        prefix: "steam-devices",
        markers: &["steam-input.rules", "steam-vr.rules"],
    },
    Preset {
        id: "game-devices-udev",
        url: "https://codeberg.org/fabiscafe/game-devices-udev/archive/1.1.zip",
        zip_name: "game-devices-udev.zip",
        prefix: "game-devices-udev",
        markers: &["-gdu.rules", "uinput-dev-early-creation.rules"],
    },
    Preset {
        id: "joystick-blacklist",
        url: "https://github.com/denilsonsa/udev-joystick-blacklist/archive/1c5c9ccb69ea4ae42251aaa4c5a40a54766e6551.zip",
        zip_name: "udev-joystick-blacklist.zip",
        prefix: "udev-joystick-blacklist",
        markers: &["these-are-not-joysticks"],
    },
];

const ALLOWED_RUN_LINES: &[&str] = &[
    r#"KERNEL=="input*", ATTRS{name}=="Lic Pro Controller", RUN{program}+="/bin/sh -c 'udevadm test-builtin uaccess /sys/%p/../../hidraw/hidraw*'""#,
    r#"ACTION!="remove", KERNEL=="input*", ATTRS{name}=="Lic Pro Controller", RUN{program}+="/bin/sh -c 'udevadm test-builtin uaccess /sys/%p/../../hidraw/hidraw*'""#,
];

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "90",
            "--max-filesize",
            &MAX_ARCHIVE_BYTES.to_string(),
            "-A",
            USER_AGENT,
            url,
        ])
        .output()
        .map_err(|e| format!("failed to run curl: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "curl failed for {url}: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    if output.stdout.len() > MAX_ARCHIVE_BYTES {
        return Err(format!("file too large: {url}"));
    }
    Ok(output.stdout)
}

fn validate_archive(data: &[u8], preset: &Preset) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(data)).map_err(|_| format!("not a ZIP: {}", preset.zip_name))?;
    let exec_re = Regex::new(r"(?:^|,\s*)(?:RUN(?:\{[^}]*\})?|PROGRAM|IMPORT(?:\{[^}]*\})?)\s*\+?=")
        .unwrap();

    let mut rules_indices = Vec::new();
    let mut roots = HashSet::new();
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if let Some((root, _)) = name.split_once('/') {
            roots.insert(root.to_ascii_lowercase());
        }
        if name.ends_with(".rules") {
            let base = name.rsplit('/').next().unwrap_or(&name).to_ascii_lowercase();
            names.push(base);
            rules_indices.push(i);
        }
    }

    if rules_indices.is_empty() {
        return Err(format!("no .rules files in {}", preset.zip_name));
    }
    let prefix_lower = preset.prefix.to_ascii_lowercase();
    let matched_marker = preset.markers.iter().any(|m| {
        let ml = m.to_ascii_lowercase();
        names.iter().any(|n| n.contains(&ml))
    });
    let matched_prefix = names.iter().any(|n| n.starts_with(&prefix_lower))
        || roots.iter().any(|r| r.starts_with(&prefix_lower));
    if !matched_marker && !matched_prefix {
        return Err(format!("archive does not look like {}", preset.id));
    }

    for idx in rules_indices {
        let mut entry = archive.by_index(idx).map_err(|e| e.to_string())?;
        if entry.size() > 1_000_000 {
            return Err(format!("rule too large: {}", entry.name()));
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(|e| e.to_string())?;
        for line in text.lines() {
            let stripped = line.trim();
            if stripped.is_empty()
                || stripped.starts_with('#')
                || ALLOWED_RUN_LINES.contains(&stripped)
            {
                continue;
            }
            if exec_re.is_match(stripped) {
                return Err(format!("executable rule in {}: {stripped}", entry.name()));
            }
        }
    }
    Ok(())
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn main() -> ExitCode {
    let check_only = env::args().skip(1).any(|a| a == "--check");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools crate must live under repo root")
        .to_path_buf();
    let manifest_path = root.join("flatpak/io.github.nicobm.UdevRuleGenerator.yml");
    let original = match fs::read_to_string(&manifest_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading {}: {e}", manifest_path.display());
            return ExitCode::from(1);
        }
    };

    let mut updated = original.clone();
    for preset in PRESETS {
        let data = match fetch(preset.url) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        };
        if let Err(e) = validate_archive(&data, preset) {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
        let digest = sha256_hex(&data);
        let pattern = format!(
            r"(?m)(url:\s*{}\s*\n\s*sha256:\s*)[0-9a-f]{{64}}",
            regex::escape(preset.url)
        );
        let re = Regex::new(&pattern).unwrap();
        if !re.is_match(&updated) {
            eprintln!("error: could not locate {} entry in manifest", preset.id);
            return ExitCode::from(1);
        }
        updated = re.replace(&updated, format!("${{1}}{digest}")).into_owned();
    }

    if updated == original {
        println!(
            "{} is up to date ({} sources).",
            manifest_path.display(),
            PRESETS.len()
        );
        return ExitCode::SUCCESS;
    }
    if check_only {
        eprintln!(
            "{} differs from upstream; run without --check to update it.",
            manifest_path.display()
        );
        return ExitCode::from(1);
    }

    if let Err(e) = fs::write(&manifest_path, updated) {
        eprintln!("error writing {}: {e}", manifest_path.display());
        return ExitCode::from(1);
    }
    println!(
        "Updated {} ({} sources).",
        manifest_path.display(),
        PRESETS.len()
    );
    ExitCode::SUCCESS
}
