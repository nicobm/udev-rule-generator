//! Native local tests for the Rust CLI/GUI against recorded golden outputs (`tools/golden/cli.json`).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools crate must live under repo root")
        .to_path_buf()
}

fn find_cargo() -> PathBuf {
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("cargo");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let candidate = PathBuf::from(home).join(".cargo/bin/cargo");
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("cargo")
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const FAKE_UDEVADM: &str = r#"#!/bin/sh
case "$1 $2" in
  "info --export-db")
    cat "$FAKE_UDEV_FIXTURE"
    exit 0
    ;;
  "info --attribute-walk")
    name=$(basename "$4")
    case "$name" in
      event30) echo 'ATTRS{name}=="Microsoft X-Box pad"' ;;
      event40) echo 'ATTRS{name}=="Sony Interactive Entertainment DualSense Wireless Controller"' ;;
    esac
    exit 0
    ;;
  "info --query=property")
    cat <<'EOF'
DEVPATH=/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/input/input30/event30
DEVNAME=/dev/input/event30
ID_INPUT=1
ID_INPUT_JOYSTICK=1
ID_BUS=usb
ID_VENDOR_ID=045e
ID_MODEL_ID=0b12
CURRENT_TAGS=:uaccess:seat:
EOF
    exit 0
    ;;
esac
exit 0
"#;

const FAKE_SCRIPTS: &[(&str, &str)] = &[
    ("udevadm", FAKE_UDEVADM),
    ("pkexec", "#!/bin/sh\nexit 0\n"),
    ("lsusb", "#!/bin/sh\necho \"Per-port power switching\"\n"),
    ("pgrep", "#!/bin/sh\nexit 1\n"),
    ("restorecon", "#!/bin/sh\nexit 0\n"),
];

fn make_test_env(tmp: &Path, fixture: &Path) -> BTreeMap<String, String> {
    let bin_dir = tmp.join("bin");
    let config_dir = tmp.join("config");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&config_dir).unwrap();

    for (name, body) in FAKE_SCRIPTS {
        let p = bin_dir.join(name);
        fs::write(&p, body).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let mut env_map = BTreeMap::new();
    env_map.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin_dir.display()));
    env_map.insert("HOME".into(), tmp.display().to_string());
    env_map.insert("XDG_CONFIG_HOME".into(), config_dir.display().to_string());
    env_map.insert("FAKE_UDEV_FIXTURE".into(), fixture.display().to_string());
    env_map.insert("LC_ALL".into(), "es_ES.UTF-8".into());
    env_map.insert("COLUMNS".into(), "80".into());
    env_map.insert("NO_COLOR".into(), "1".into());
    env_map.insert("UDEV_RULE_GENERATOR_NO_DOWNLOAD".into(), "1".into());
    env_map
}

fn normalize_json_output(text: &str) -> String {
    text.lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("\"updated_at\"") {
                let indent_len = line.len() - trimmed.len();
                let indent = &line[..indent_len];
                format!("{indent}\"updated_at\": \"<ts>\",")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_cli(
    bin: &Path,
    root: &Path,
    args: &[&str],
    env_map: &BTreeMap<String, String>,
) -> (i32, String, String) {
    let output = Command::new(bin)
        .args(args)
        .current_dir(root)
        .env_clear()
        .envs(env_map)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", bin.display()));
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn check_golden(
    goldens: &BTreeMap<String, Value>,
    key: &str,
    bin: &Path,
    root: &Path,
    args: &[&str],
    env_map: &BTreeMap<String, String>,
    json_output: bool,
) -> Result<(), String> {
    let expected = goldens
        .get(key)
        .ok_or_else(|| format!("missing golden key: {key}"))?;
    let (rc, stdout, stderr) = run_cli(bin, root, args, env_map);
    let exp_rc = expected["rc"].as_i64().unwrap() as i32;
    let exp_stdout = expected["stdout"].as_str().unwrap();
    let exp_stderr = expected["stderr"].as_str().unwrap();
    let actual_stdout = if json_output {
        normalize_json_output(&stdout)
    } else {
        stdout
    };
    let expected_stdout = if json_output {
        normalize_json_output(exp_stdout)
    } else {
        exp_stdout.to_string()
    };
    let actual_stderr = normalize_json_output(&stderr);
    let expected_stderr = normalize_json_output(exp_stderr);
    if rc != exp_rc {
        return Err(format!("{key}: rc {rc} != {exp_rc}\nstderr: {stderr}"));
    }
    if actual_stdout != expected_stdout {
        return Err(format!(
            "{key}: stdout mismatch\n--- expected ---\n{expected_stdout}\n--- actual ---\n{actual_stdout}"
        ));
    }
    if actual_stderr != expected_stderr {
        return Err(format!(
            "{key}: stderr mismatch\n--- expected ---\n{expected_stderr}\n--- actual ---\n{actual_stderr}"
        ));
    }
    Ok(())
}

fn main() -> ExitCode {
    let root = repo_root();
    let cargo = find_cargo();

    println!("Building udev-rule-generator and udev-rule-generator-gui...");
    let build = Command::new(&cargo)
        .args([
            "build",
            "-p",
            "udev-rule-generator",
            "-p",
            "udev-rule-generator-gui",
        ])
        .current_dir(&root)
        .status()
        .expect("failed to run cargo build");
    if !build.success() {
        return ExitCode::from(1);
    }

    println!("Running workspace unit tests...");
    let test = Command::new(&cargo)
        .args(["test", "--workspace", "--exclude", "udev-rule-generator-tools"])
        .current_dir(&root)
        .status()
        .expect("failed to run cargo test");
    if !test.success() {
        return ExitCode::from(1);
    }

    let cli_bin = root.join("target/debug/udev-rule-generator");
    let fixture = root.join("tools/fixtures/udevadm-export-db.txt");
    let golden_path = root.join("tools/golden/cli.json");
    let goldens: BTreeMap<String, Value> =
        serde_json::from_str(&fs::read_to_string(&golden_path).expect("read golden/cli.json"))
            .expect("parse golden/cli.json");

    let cases: &[(&str, &[&[&str]], bool)] = &[
        ("test_version", &[&["--version"]], false),
        ("test_help_spanish", &[&["--help"]], false),
        ("test_no_arguments_non_interactive", &[&[]], false),
        ("test_list", &[&["--list"]], false),
        ("test_list_json", &[&["--list", "--json"]], true),
        ("test_known_empty", &[&["--known"]], false),
        ("test_known_json_empty", &[&["--known", "--json"]], true),
        ("test_installed_empty", &[&["--installed"]], false),
        ("test_device_dry_run", &[&["--device", "1", "--dry-run"]], false),
        (
            "test_device_by_vid_pid_dry_run",
            &[&["--device", "045e:0b12", "--dry-run"]],
            false,
        ),
        (
            "test_device_unknown",
            &[&["--device", "no-existe", "--dry-run"]],
            false,
        ),
        (
            "test_alias_flow",
            &[
                &["--alias", "045e:0b12", "Joystick rojo"],
                &["--known"],
                &["--unalias", "Joystick rojo"],
                &["--known", "--json"],
            ],
            true,
        ),
        (
            "test_known_actions_dry_run",
            &[
                &["--device", "1", "--yes"],
                &["--disable-known", "1", "--dry-run"],
                &["--hide-known", "1", "--dry-run"],
                &["--enable-known", "1", "--dry-run"],
            ],
            false,
        ),
        (
            "test_known_disable_enable",
            &[
                &["--device", "1", "--yes"],
                &["--disable-known", "1", "--yes"],
                &["--known"],
                &["--enable-known", "1", "--yes"],
                &["--known"],
            ],
            false,
        ),
        (
            "test_hide_and_unhide",
            &[
                &["--device", "1", "--yes"],
                &["--hide-known", "1", "--yes"],
                &["--known"],
                &["--unhide-known", "1", "--yes"],
                &["--known"],
            ],
            false,
        ),
        (
            "test_conflicts",
            &[
                &["--gui", "--list"],
                &["--export", "x.tar.gz", "--list"],
                &["--alias", "a", "b", "--unalias", "a"],
                &["--enable-known", "a", "--disable-known", "b"],
            ],
            false,
        ),
        ("test_unknown_option", &[&["--nope"]], false),
        (
            "test_remove_missing_rule",
            &[&["--remove", "10-no-existe.rules", "--yes"]],
            false,
        ),
        (
            "test_presets_invalid_selection",
            &[&["--presets", "nope", "--yes"]],
            false,
        ),
        (
            "test_presets_missing_archive",
            &[&["--presets", "steam", "--dry-run"]],
            false,
        ),
    ];

    let mut passed = 0usize;
    for (name, steps, json_out) in cases {
        let tmp = TempDir::new("urg-test");
        let env_map = make_test_env(tmp.path(), &fixture);
        for (idx, argv) in steps.iter().enumerate() {
            let key = format!("{name}::{idx}");
            if let Err(err) = check_golden(&goldens, &key, &cli_bin, &root, argv, &env_map, *json_out) {
                eprintln!("FAIL {err}");
                return ExitCode::from(1);
            }
            passed += 1;
        }
    }

    // English help check
    {
        let tmp = TempDir::new("urg-en");
        let mut env_map = make_test_env(tmp.path(), &fixture);
        env_map.insert("LC_ALL".into(), "en_US.UTF-8".into());
        if let Err(err) = check_golden(
            &goldens,
            "test_help_english::0",
            &cli_bin,
            &root,
            &["--help"],
            &env_map,
            false,
        ) {
            eprintln!("FAIL {err}");
            return ExitCode::from(1);
        }
        passed += 1;
    }

    // Helper binary checks
    {
        let tmp = TempDir::new("urg-helper");
        let source = tmp.path().join("10-test.rules");
        fs::write(&source, "ACTION!=\"remove\"\n").unwrap();
        let rules = tmp.path().join("rules");
        let status = Command::new(&cli_bin)
            .args([
                "--helper",
                rules.to_str().unwrap(),
                "change",
                "install",
                source.to_str().unwrap(),
                "10-test.rules",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "--helper install failed");
        let installed = rules.join("10-test.rules");
        assert_eq!(fs::read_to_string(&installed).unwrap(), "ACTION!=\"remove\"\n");
        let status = Command::new(&cli_bin)
            .args([
                "--helper",
                rules.to_str().unwrap(),
                "change",
                "remove",
                "10-test.rules",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "--helper remove failed");
        assert!(!installed.exists());

        let bad_action = Command::new(&cli_bin)
            .args(["--helper", "/tmp", "change", "otra"])
            .output()
            .unwrap();
        assert_eq!(bad_action.status.code(), Some(2));
        let no_args = Command::new(&cli_bin).arg("--helper").output().unwrap();
        assert_eq!(no_args.status.code(), Some(2));
        passed += 3;
    }

    println!("ALL {passed} CHECKS PASSED");
    ExitCode::SUCCESS
}
