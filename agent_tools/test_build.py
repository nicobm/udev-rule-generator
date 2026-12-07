#!/usr/bin/env python3
"""Pruebas nativas y locales (fuera de Flatpak) del port a Rust.

Compila el workspace, corre los tests unitarios y compara la CLI de Rust
contra las salidas grabadas del comportamiento esperado (`golden/cli.json`).

Las salidas se grabaron desde la implementación original antes de retirarla
del repositorio. Para volver a grabarlas hace falta la implementación
original en `python/` (ver `agent_tools/tests/`), que ya no está incluida.

Uso:
    python3 -m pytest agent_tools -q
    python3 agent_tools/test_build.py
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parents[1]
AGENT_TOOLS = Path(__file__).resolve().parent
RUST_BIN = ROOT / "target" / "debug" / "udev-rule-generator"
FIXTURE = AGENT_TOOLS / "fixtures" / "udevadm-export-db.txt"
GOLDEN = AGENT_TOOLS / "golden" / "cli.json"

# Solo se usa para volver a grabar (requiere la implementación original).
PYTHON_SRC = ROOT / "python"
RECORD = os.environ.get("RECORD_GOLDEN") == "1"

CLEAN_ENV = {
    "LC_ALL": "es_ES.UTF-8",
    "COLUMNS": "80",
    "NO_COLOR": "1",
}

RECORDED: dict[str, dict[str, Any]] = {}


def cargo_binary() -> str:
    found = shutil.which("cargo")
    if found:
        return found
    return str(Path.home() / ".cargo" / "bin" / "cargo")


def cargo(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [cargo_binary(), *args],
        cwd=ROOT,
        text=True,
        capture_output=True,
        check=False,
    )


def build_binary() -> None:
    """Compila siempre (incremental) para no probar un binario viejo."""
    result = cargo(
        "build",
        "-p",
        "udev-rule-generator",
        "-p",
        "udev-rule-generator-gui",
    )
    if result.returncode != 0:
        raise RuntimeError(result.stderr)


FAKE_SCRIPTS = {
    "udevadm": """\
        #!/bin/sh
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
        """,
    "pkexec": """\
        #!/bin/sh
        exit 0
        """,
    "lsusb": """\
        #!/bin/sh
        echo "Per-port power switching"
        """,
    "pgrep": """\
        #!/bin/sh
        exit 1
        """,
    "flatpak": """\
        #!/bin/sh
        exit 0
        """,
    "restorecon": """\
        #!/bin/sh
        exit 0
        """,
}


def _script_body(text: str) -> str:
    """Quita la indentación fija de los scripts falsos."""
    return (
        "\n".join(
            line[8:] if line.startswith(" " * 8) else line
            for line in text.splitlines()
        )
        + "\n"
    )


@pytest.fixture(scope="session", autouse=True)
def _build() -> None:
    build_binary()


@pytest.fixture(scope="session", autouse=True)
def _write_goldens() -> Any:
    yield
    if RECORD:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_text(
            json.dumps(RECORDED, indent=2, ensure_ascii=False, sort_keys=True)
            + "\n",
            encoding="utf-8",
        )


@pytest.fixture()
def env(tmp_path: Path) -> dict[str, str]:
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    for name, script in FAKE_SCRIPTS.items():
        path = bin_dir / name
        path.write_text(_script_body(script))
        path.chmod(0o755)
    config = tmp_path / "config"
    config.mkdir()
    rust_config = tmp_path / "config-rust"
    python_config = tmp_path / "config-python"
    rust_config.mkdir()
    python_config.mkdir()
    environment = {
        "PATH": f"{bin_dir}:/usr/bin:/bin",
        "HOME": str(tmp_path),
        "XDG_CONFIG_HOME": str(config),
        "XDG_CONFIG_HOME_RUST": str(rust_config),
        "XDG_CONFIG_HOME_PYTHON": str(python_config),
        "PYTHONPATH": str(PYTHON_SRC),
        "FAKE_UDEV_FIXTURE": str(FIXTURE),
        "PYTHONIOENCODING": "utf-8",
        **CLEAN_ENV,
    }
    for variable in (
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "DBUS_SESSION_BUS_ADDRESS",
        "XAUTHORITY",
    ):
        if variable in os.environ:
            environment[variable] = os.environ[variable]
    return environment


def _side_env(environment: dict[str, str], side: str) -> dict[str, str]:
    result = dict(environment)
    result["XDG_CONFIG_HOME"] = environment[f"XDG_CONFIG_HOME_{side}"]
    return result


def wipe_config(environment: dict[str, str], side: str) -> None:
    config = Path(environment[f"XDG_CONFIG_HOME_{side}"])
    shutil.rmtree(config, ignore_errors=True)
    config.mkdir(parents=True)


def run_rust(
    args: list[str], environment: dict[str, str]
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(RUST_BIN), *args],
        cwd=ROOT,
        env=_side_env(environment, "RUST"),
        text=True,
        capture_output=True,
        timeout=90,
    )


def run_python(
    args: list[str], environment: dict[str, str]
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-m", "core", *args],
        cwd=PYTHON_SRC,
        env=_side_env(environment, "PYTHON"),
        text=True,
        capture_output=True,
        timeout=90,
    )


def normalize_output(text: str) -> str:
    """Normaliza marcas de tiempo para comparar salidas JSON."""
    lines = []
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith('"updated_at"'):
            indent = line[: len(line) - len(line.lstrip())]
            lines.append(f'{indent}"updated_at": "<ts>",')
            continue
        lines.append(line)
    return "\n".join(lines)


def load_goldens() -> dict[str, dict[str, Any]]:
    if RECORD or not GOLDEN.is_file():
        return {}
    return json.loads(GOLDEN.read_text(encoding="utf-8"))


@pytest.fixture()
def golden(request: pytest.FixtureRequest) -> Any:
    """Ejecuta un comando y lo compara con la salida grabada."""
    counter = [0]
    goldens = load_goldens()

    def check(
        args: list[str],
        environment: dict[str, str],
        *,
        json_output: bool = False,
    ) -> subprocess.CompletedProcess[str]:
        key = f"{request.node.name}::{counter[0]}"
        counter[0] += 1
        if RECORD:
            result = run_python(args, environment)
            RECORDED[key] = {
                "argv": args,
                "rc": result.returncode,
                "stdout": (
                    normalize_output(result.stdout)
                    if json_output
                    else result.stdout
                ),
                "stderr": normalize_output(result.stderr),
            }
            return result
        result = run_rust(args, environment)
        expected = goldens.get(key)
        assert expected is not None, (
            f"falta la salida grabada para {key}; "
            "volvé a grabarlas con RECORD_GOLDEN=1"
        )
        output = (
            normalize_output(result.stdout) if json_output else result.stdout
        )
        assert result.returncode == expected["rc"], (
            f"código de salida distinto para {args}:\n"
            f"rust={result.returncode} esperado={expected['rc']}\n"
            f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}"
        )
        assert output == expected["stdout"], (
            f"stdout distinto para {args}:\n--- rust ---\n{output}\n"
            f"--- esperado ---\n{expected['stdout']}"
        )
        assert normalize_output(result.stderr) == expected["stderr"], (
            f"stderr distinto para {args}:\n--- rust ---\n{result.stderr}\n"
            f"--- esperado ---\n{expected['stderr']}"
        )
        return result

    return check


def test_cargo_workspace_tests() -> None:
    result = cargo("test", "--workspace")
    assert result.returncode == 0, result.stdout + result.stderr


def _load_build_module() -> Any:
    import importlib.util

    spec = importlib.util.spec_from_file_location(
        "urcg_build", ROOT / "build.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize(
    "binaries,toolbox,container,expected",
    [
        ({"flatpak-builder"}, False, False, "host"),
        ({"flatpak-builder"}, True, False, "host"),
        ({"toolbox"}, False, False, "toolbox"),
        ({"dnf", "apt"}, False, False, None),
        (set(), False, True, "container"),
    ],
)
def test_build_choice(
    monkeypatch: pytest.MonkeyPatch,
    binaries: set[str],
    toolbox: bool,
    container: bool,
    expected: str | None,
) -> None:
    """flatpak-builder > toolbox > contenedor > mensaje de instalación."""
    build = _load_build_module()
    monkeypatch.setattr(
        build.shutil,
        "which",
        lambda name: f"/usr/bin/{name}" if name in binaries else None,
    )
    monkeypatch.setattr(build, "in_toolbox", lambda: toolbox)
    monkeypatch.setattr(build, "in_container", lambda: container)
    assert build.choose_builder() == expected


def test_build_hint_mentions_distrobox(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    build = _load_build_module()
    monkeypatch.setattr(build.shutil, "which", lambda name: None)
    assert build.main([]) == 1
    captured = capsys.readouterr()
    assert "distrobox" in captured.err
    assert "flatpak-builder" in captured.err


def test_version(golden: Any, env: dict[str, str]) -> None:
    golden(["--version"], env)


def test_help_spanish(golden: Any, env: dict[str, str]) -> None:
    golden(["--help"], env)


def test_help_english(golden: Any, env: dict[str, str]) -> None:
    golden(["--help"], dict(env, LC_ALL="en_US.UTF-8"))


def test_no_arguments_non_interactive(golden: Any, env: dict[str, str]) -> None:
    golden([], env)


def test_list(golden: Any, env: dict[str, str]) -> None:
    golden(["--list"], env)


def test_list_json(golden: Any, env: dict[str, str]) -> None:
    golden(["--list", "--json"], env, json_output=True)


def test_known_empty(golden: Any, env: dict[str, str]) -> None:
    golden(["--known"], env)


def test_known_json_empty(golden: Any, env: dict[str, str]) -> None:
    golden(["--known", "--json"], env, json_output=True)


def test_installed_empty(golden: Any, env: dict[str, str]) -> None:
    golden(["--installed"], env)


def test_device_dry_run(golden: Any, env: dict[str, str]) -> None:
    golden(["--device", "1", "--dry-run"], env)


def test_device_by_vid_pid_dry_run(golden: Any, env: dict[str, str]) -> None:
    golden(["--device", "045e:0b12", "--dry-run"], env)


def test_device_unknown(golden: Any, env: dict[str, str]) -> None:
    golden(["--device", "no-existe", "--dry-run"], env)


def test_device_install_with_fake_pkexec(
    golden: Any, env: dict[str, str]
) -> None:
    golden(["--device", "1", "--yes"], env)
    golden(["--known"], env)
    golden(["--known", "--json"], env, json_output=True)


def test_alias_flow(golden: Any, env: dict[str, str]) -> None:
    golden(["--alias", "045e:0b12", "Joystick rojo"], env)
    golden(["--known"], env)
    golden(["--unalias", "Joystick rojo"], env)
    golden(["--known", "--json"], env, json_output=True)


def test_known_actions_dry_run(golden: Any, env: dict[str, str]) -> None:
    golden(["--device", "1", "--yes"], env)
    golden(["--disable-known", "1", "--dry-run"], env)
    golden(["--hide-known", "1", "--dry-run"], env)
    golden(["--enable-known", "1", "--dry-run"], env)


def test_known_disable_enable(golden: Any, env: dict[str, str]) -> None:
    golden(["--device", "1", "--yes"], env)
    golden(["--disable-known", "1", "--yes"], env)
    golden(["--known"], env)
    golden(["--enable-known", "1", "--yes"], env)
    golden(["--known"], env)


def test_hide_and_unhide(golden: Any, env: dict[str, str]) -> None:
    golden(["--device", "1", "--yes"], env)
    golden(["--hide-known", "1", "--yes"], env)
    golden(["--known"], env)
    golden(["--unhide-known", "1", "--yes"], env)
    golden(["--known"], env)


def test_export_and_import(
    golden: Any, env: dict[str, str], tmp_path: Path
) -> None:
    golden(["--device", "1", "--yes"], env)
    archive = tmp_path / "backup.tar.gz"
    golden(["--export", str(archive)], env)
    assert archive.is_file() and archive.stat().st_size > 0
    wipe_config(env, "PYTHON" if RECORD else "RUST")
    golden(["--import", str(archive), "--yes"], env)
    golden(["--known", "--json"], env, json_output=True)


def test_conflicts(golden: Any, env: dict[str, str]) -> None:
    golden(["--gui", "--list"], env)
    golden(["--export", "x.tar.gz", "--list"], env)
    golden(["--alias", "a", "b", "--unalias", "a"], env)
    golden(["--enable-known", "a", "--disable-known", "b"], env)


def test_unknown_option(golden: Any, env: dict[str, str]) -> None:
    golden(["--nope"], env)


def test_remove_missing_rule(golden: Any, env: dict[str, str]) -> None:
    golden(["--remove", "10-no-existe.rules", "--yes"], env)


def test_presets_invalid_selection(golden: Any, env: dict[str, str]) -> None:
    golden(["--presets", "nope", "--yes"], env)


def test_presets_missing_archive(golden: Any, env: dict[str, str]) -> None:
    """Sin los ZIP incluidos, el error es el esperado."""
    golden(["--presets", "steam", "--dry-run"], env)


def test_import_invalid_archive(
    golden: Any, env: dict[str, str], tmp_path: Path
) -> None:
    broken = tmp_path / "roto.tar.gz"
    broken.write_bytes(b"esto no es un tar.gz")
    golden(["--import", str(broken), "--yes"], env)


def test_gui_starts(env: dict[str, str]) -> None:
    """La GUI abre y se queda viva; no debe haber panic en stderr."""
    if RECORD:
        pytest.skip("las capturas no se graban")
    if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        pytest.skip("sin display gráfico")
    gui = ROOT / "target" / "debug" / "udev-rule-generator-gui"
    if not gui.is_file():
        result = cargo("build", "-p", "udev-rule-generator-gui")
        assert result.returncode == 0, result.stderr
    environment = _side_env(env, "RUST")
    try:
        completed = subprocess.run(
            [str(gui)],
            cwd=ROOT,
            env=environment,
            text=True,
            capture_output=True,
            timeout=4,
        )
        assert completed.returncode == 0, completed.stderr
        assert "panicked" not in completed.stderr
    except subprocess.TimeoutExpired as expired:
        stderr = expired.stderr or ""
        if isinstance(stderr, bytes):
            stderr = stderr.decode(errors="replace")
        assert "panicked" not in stderr


def test_gui_screenshot(env: dict[str, str], tmp_path: Path) -> None:
    """Toma una captura real de la ventana principal con mandos falsos."""
    if RECORD:
        pytest.skip("las capturas no se graban")
    if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        pytest.skip("sin display gráfico")
    shot = tmp_path / "gui.png"
    environment = _side_env(env, "RUST")
    environment["UDEV_RULE_GENERATOR_GUI_SCREENSHOT"] = str(shot)
    completed = subprocess.run(
        [str(ROOT / "target" / "debug" / "udev-rule-generator-gui")],
        cwd=ROOT,
        env=environment,
        text=True,
        capture_output=True,
        timeout=30,
    )
    assert completed.returncode == 0, completed.stderr
    assert shot.is_file(), completed.stderr
    assert shot.stat().st_size > 10_000


def test_cli_gui_launches_gui(env: dict[str, str], tmp_path: Path) -> None:
    """`--gui` lanza el binario de la GUI que está al lado de la CLI."""
    if RECORD:
        pytest.skip("las capturas no se graban")
    if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        pytest.skip("sin display gráfico")
    shot = tmp_path / "gui-cli.png"
    environment = _side_env(env, "RUST")
    environment["UDEV_RULE_GENERATOR_GUI_SCREENSHOT"] = str(shot)
    completed = subprocess.run(
        [str(RUST_BIN), "--gui"],
        cwd=ROOT,
        env=environment,
        text=True,
        capture_output=True,
        timeout=30,
    )
    assert completed.returncode == 0, completed.stderr
    assert shot.is_file()


@pytest.mark.parametrize("dialog", ["hidden", "installed", "test", "emoji"])
def test_gui_dialogs(env: dict[str, str], tmp_path: Path, dialog: str) -> None:
    """Cada diálogo abre y cierra sin errores críticos de GTK/libadwaita."""
    if RECORD:
        pytest.skip("las capturas no se graban")
    if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        pytest.skip("sin display gráfico")
    shot = tmp_path / f"{dialog}.png"
    environment = _side_env(env, "RUST")
    environment["UDEV_RULE_GENERATOR_GUI_SCREENSHOT"] = str(shot)
    environment["UDEV_RULE_GENERATOR_GUI_OPEN"] = dialog
    completed = subprocess.run(
        [str(ROOT / "target" / "debug" / "udev-rule-generator-gui")],
        cwd=ROOT,
        env=environment,
        text=True,
        capture_output=True,
        timeout=30,
    )
    assert completed.returncode == 0, completed.stderr
    assert "CRITICAL" not in completed.stderr
    assert shot.is_file()


def test_helper_binary_installs_and_removes(tmp_path: Path) -> None:
    """El mismo binario atiende --helper: instala y elimina sin shell."""
    binary = ROOT / "target" / "debug" / "udev-rule-generator"
    source = tmp_path / "10-test.rules"
    source.write_text('ACTION!="remove"\n')
    rules = tmp_path / "rules"
    install = subprocess.run(
        [
            str(binary),
            "--helper",
            str(rules),
            "change",
            "install",
            str(source),
            "10-test.rules",
        ],
        text=True,
        capture_output=True,
        timeout=60,
    )
    assert install.returncode == 0, install.stderr
    installed = rules / "10-test.rules"
    assert installed.is_file()
    assert installed.read_text() == 'ACTION!="remove"\n'
    remove = subprocess.run(
        [
            str(binary),
            "--helper",
            str(rules),
            "change",
            "remove",
            "10-test.rules",
        ],
        text=True,
        capture_output=True,
        timeout=60,
    )
    assert remove.returncode == 0, remove.stderr
    assert not installed.exists()


def test_helper_binary_rejects_unknown_action() -> None:
    binary = ROOT / "target" / "debug" / "udev-rule-generator"
    result = subprocess.run(
        [str(binary), "--helper", "/tmp", "change", "otra"],
        text=True,
        capture_output=True,
        timeout=60,
    )
    assert result.returncode == 2


def test_helper_binary_requires_arguments() -> None:
    binary = ROOT / "target" / "debug" / "udev-rule-generator"
    result = subprocess.run(
        [str(binary), "--helper"],
        text=True,
        capture_output=True,
        timeout=60,
    )
    assert result.returncode == 2


def test_json_devices_roundtrip(golden: Any, env: dict[str, str]) -> None:
    """El devices.json que escribe la app es el que espera leer."""
    golden(["--device", "1", "--yes"], env)
    if not RECORD:
        config = Path(env["XDG_CONFIG_HOME_RUST"]) / "udev-rule-generator" / "devices.json"
        assert config.is_file()
        data = json.loads(config.read_text(encoding="utf-8"))
        assert data["version"] == 1
        assert data["devices"]
    golden(["--known", "--json"], env, json_output=True)


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__, "-q"]))
