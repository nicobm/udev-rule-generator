#!/usr/bin/env python3
"""Compila e instala el Flatpak de udev-rule-generator.

Uso:
  python3 build.py
  python3 build.py --debug

Si flatpak-builder está en el sistema, usa ese binario.  Si no está pero
toolbox sí, el script se re-ejecuta dentro del toolbox
"udev-rule-generator" e instala ahí lo que falte con dnf.  Si no hay ni
flatpak-builder ni toolbox, muestra cómo instalarlo con el gestor de
paquetes de la distribución o con distrobox, y sale.

El manifiesto usa org.gnome.Platform/Sdk 51 (GTK4 + libadwaita) y los
binarios de Rust que compila este script antes de llamar a flatpak-builder.
Si la instalación del sistema
tiene un remoto Flathub, el runtime y el SDK se instalan ahí para no
duplicarlos en la instalación del usuario.  El resultado se exporta a repo/
y se instala desde un remoto local deshabilitado, igual que en los otros
proyectos del autor.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
SELF = Path(__file__).resolve()

APP_ID = "io.github.nicobm.UdevRuleGenerator"
MANIFEST = f"{APP_ID}.yml"
RUNTIME_VERSION = "51"
RUNTIME_REF = (
    "org.gnome.Platform"
    f"//{RUNTIME_VERSION}"
)
SDK_REF = f"org.gnome.Sdk//{RUNTIME_VERSION}"
LOCAL_REMOTE = "udev-rule-generator-local"
TOOLBOX_NAME = (
    os.environ.get("UDEV_RULE_GENERATOR_TOOLBOX") or "udev-rule-generator"
)
INSTALL_HINT = (
    "  flatpak install -y flathub "
    f"{RUNTIME_REF} {SDK_REF}"
)

HELP_TEXT = """\
# Compila e instala el Flatpak de udev-rule-generator.
#
# Uso:
#   python3 build.py
#   python3 build.py --debug
#
# Si flatpak-builder está en el sistema, usa ese binario.  Si no está pero
# toolbox sí, el script se re-ejecuta dentro del toolbox
# "udev-rule-generator" e instala ahí lo que falte con dnf.  Si no hay ni
# flatpak-builder ni toolbox, muestra cómo instalarlo con el gestor de
# paquetes o con distrobox, y sale.
#
# El manifiesto usa org.gnome.Platform/Sdk 51 (GTK4 + libadwaita)
# y no necesita dependencias Python externas.  Si la instalación del sistema
# tiene un remoto Flathub, el runtime y el SDK se instalan ahí para no
# duplicarlos en la instalación del usuario.  El resultado se exporta a repo/
# y se instala desde un remoto local deshabilitado, igual que en los otros
# proyectos del autor.
"""


def in_toolbox() -> bool:
    return (
        os.environ.get("UDEV_RULE_GENERATOR_IN_TOOLBOX", "0") == "1"
        or Path("/run/.toolboxenv").is_file()
    )


def in_container() -> bool:
    return (
        Path("/run/.containerenv").is_file()
        or Path("/.dockerenv").is_file()
    )


def print_install_hint() -> None:
    """Explica cómo conseguir flatpak-builder sin toolbox."""
    print("Falta flatpak o flatpak-builder.", file=sys.stderr)
    print("", file=sys.stderr)
    print(
        "Instalalo de una de estas dos maneras y volvé a ejecutar "
        "python3 build.py:",
        file=sys.stderr,
    )
    print("", file=sys.stderr)
    print(
        "  1) Nativamente con el gestor de paquetes de tu distribución:",
        file=sys.stderr,
    )
    managers = (
        ("rpm-ostree", "sudo rpm-ostree install flatpak flatpak-builder"),
        ("dnf", "sudo dnf install flatpak flatpak-builder"),
        ("apt", "sudo apt install flatpak flatpak-builder"),
        ("pacman", "sudo pacman -S flatpak flatpak-builder"),
        ("zypper", "sudo zypper install flatpak flatpak-builder"),
    )
    printed = False
    for manager, command in managers:
        if shutil.which(manager):
            print(f"     {command}", file=sys.stderr)
            printed = True
    if not printed:
        print(
            "     Instalá los paquetes 'flatpak' y 'flatpak-builder'.",
            file=sys.stderr,
        )
    print("", file=sys.stderr)
    print("  2) Con distrobox:", file=sys.stderr)
    print(
        "     Instalá distrobox: "
        "https://github.com/89luca89/distrobox#installation",
        file=sys.stderr,
    )
    print(
        "     distrobox create --name udev-rule-generator "
        "--image fedora:latest",
        file=sys.stderr,
    )
    print(
        "     distrobox enter udev-rule-generator -- sudo dnf install -y "
        "flatpak flatpak-builder cargo rust gcc pkgconf-pkg-config "
        "gtk4-devel libadwaita-devel",
        file=sys.stderr,
    )
    print(
        "     distrobox enter udev-rule-generator -- python3 build.py",
        file=sys.stderr,
    )


def toolbox_has_container(name: str) -> bool:
    try:
        result = subprocess.run(
            ["toolbox", "list", "--containers"],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            check=False,
        )
    except OSError:
        return False
    if result.returncode != 0:
        return False
    for line in result.stdout.splitlines():
        fields = line.split()
        if len(fields) >= 2 and fields[1] == name:
            return True
    return False


def run_checked(args: list[str]) -> None:
    subprocess.run(args, check=True)


def ensure_rust_toolchain() -> bool:
    """Instala cargo y las cabeceras GTK en el toolbox si faltan."""
    needed = not shutil.which("cargo") or not shutil.which("pkg-config")
    if not needed:
        probe = subprocess.run(
            ["pkg-config", "--exists", "gtk4", "libadwaita-1"],
            check=False,
        )
        needed = probe.returncode != 0
    if not needed:
        return True
    if not ((in_toolbox() or in_container()) and shutil.which("dnf")):
        print(
            "Falta el toolchain de Rust (cargo) o las cabeceras de GTK4.\n"
            "  sudo dnf install cargo rust gcc pkgconf-pkg-config "
            "gtk4-devel libadwaita-devel",
            file=sys.stderr,
        )
        return False
    print("Instalando cargo y las dependencias de compilación en el toolbox...")
    command = [
        "dnf",
        "install",
        "-y",
        "cargo",
        "rust",
        "gcc",
        "pkgconf-pkg-config",
        "gtk4-devel",
        "libadwaita-devel",
    ]
    if os.geteuid() != 0:
        command = ["sudo", *command]
    run_checked(command)
    return shutil.which("cargo") is not None


def build_rust(debug: bool) -> None:
    """Compila el workspace y deja los binarios en ``build-bin/``."""
    profile = "debug" if debug else "release"
    print(f"Compilando el port de Rust ({profile})...")
    args = ["cargo", "build", "--workspace"]
    if not debug:
        args.append("--release")
    run_checked(args)

    output = SCRIPT_DIR / "build-bin"
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True, exist_ok=True)
    for name in ("udev-rule-generator", "udev-rule-generator-gui"):
        source = SCRIPT_DIR / "target" / profile / name
        if not source.is_file():
            raise SystemExit(f"error: falta el binario {source}")
        shutil.copy2(source, output / name)


def run_ok(args: list[str]) -> bool:
    return subprocess.run(args, check=False).returncode == 0


def flatpak_ref_installed(ref: str) -> bool:
    return run_ok_silent(["flatpak", "info", ref])


def run_ok_silent(args: list[str]) -> bool:
    return (
        subprocess.run(
            args,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        ).returncode
        == 0
    )


def flatpak_has_remote(scope: str, name: str) -> bool:
    args = ["flatpak", "remotes", scope, "--show-disabled", "--columns=name"]
    result = subprocess.run(
        args,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        args = ["flatpak", "remotes", scope, "--columns=name"]
        result = subprocess.run(
            args,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            check=False,
        )
        if result.returncode != 0:
            return False
    return any(line.strip() == name for line in result.stdout.splitlines())


def install_flatpak_ref(ref: str) -> bool:
    if flatpak_ref_installed(ref):
        return True

    # Si Flathub existe en la instalación del sistema, las dependencias van
    # ahí para no duplicar runtime y SDK en la instalación del usuario.
    if flatpak_has_remote("--system", "flathub"):
        print(f"Instalando {ref} desde flathub (sistema)...")
        return run_ok(
            ["flatpak", "install", "-y", "--system", "flathub", ref]
        )

    for remote in ("flathub", "flathub-verified_floss", "flathub-floss", "fedora"):
        if flatpak_has_remote("--user", remote):
            print(f"Instalando {ref} desde {remote} (usuario)...")
            if run_ok(["flatpak", "install", "-y", "--user", remote, ref]):
                return True

    for remote in ("flathub", "flathub-verified_floss", "flathub-floss", "fedora"):
        if flatpak_has_remote("--system", remote):
            print(f"Instalando {ref} desde {remote} (sistema)...")
            if run_ok(
                ["flatpak", "install", "-y", "--system", remote, ref]
            ):
                return True

    if not flatpak_has_remote("--user", "flathub"):
        print("Agregando el remoto Flathub (usuario)...")
        run_ok(
            [
                "flatpak",
                "remote-add",
                "--if-not-exists",
                "--user",
                "flathub",
                "https://flathub.org/repo/flathub.flatpakrepo",
            ]
        )
    print(f"Instalando {ref} desde flathub (usuario)...")
    return run_ok(["flatpak", "install", "-y", "--user", "flathub", ref])


def choose_builder() -> str | None:
    """Elige dónde compilar.

    - "host": hay flatpak-builder en el sistema.
    - "container": ya estamos dentro de un toolbox/contenedor.
    - "toolbox": no hay flatpak-builder pero sí toolbox.
    - None: no hay ninguno de los dos; hay que explicar cómo instalar.
    """
    if shutil.which("flatpak-builder"):
        return "host"
    if in_toolbox() or in_container():
        return "container"
    if shutil.which("toolbox"):
        return "toolbox"
    return None


def main(argv: list[str]) -> int:
    choice = choose_builder()
    if choice == "toolbox":
        if not toolbox_has_container(TOOLBOX_NAME):
            print(f"Creando el toolbox {TOOLBOX_NAME}...")
            run_checked(
                ["toolbox", "--assumeyes", "create", "--container", TOOLBOX_NAME]
            )
        print(f"Entrando al toolbox {TOOLBOX_NAME}...")
        env = os.environ.copy()
        env["UDEV_RULE_GENERATOR_IN_TOOLBOX"] = "1"
        os.execvpe(
            "toolbox",
            [
                "toolbox",
                "run",
                "--container",
                TOOLBOX_NAME,
                "--",
                "env",
                "UDEV_RULE_GENERATOR_IN_TOOLBOX=1",
                str(SELF),
                *argv,
            ],
            env,
        )
    elif choice is None:
        print_install_hint()
        return 1

    # 2. Dentro del toolbox (o de un contenedor donde se ejecute el script),
    #    instalar flatpak y flatpak-builder si faltan.
    if (in_toolbox() or in_container()) and shutil.which("dnf"):
        if not shutil.which("flatpak") or not shutil.which("flatpak-builder"):
            print("Instalando flatpak y flatpak-builder en el contenedor...")
            command = ["dnf", "install", "-y", "flatpak", "flatpak-builder"]
            if os.geteuid() != 0:
                command = ["sudo", *command]
            run_checked(command)

    if not shutil.which("flatpak"):
        print_install_hint()
        return 1
    if not shutil.which("flatpak-builder"):
        print_install_hint()
        return 1

    os.chdir(SCRIPT_DIR)

    with_debug = False
    for argument in argv:
        if argument == "--debug":
            with_debug = True
        elif argument in ("-h", "--help"):
            print(HELP_TEXT, end="")
            return 0

    # 3. Runtime y SDK de GNOME 51.
    if not install_flatpak_ref(RUNTIME_REF):
        print(f"error: no se pudo instalar {RUNTIME_REF}", file=sys.stderr)
        print(INSTALL_HINT, file=sys.stderr)
        return 1
    if not install_flatpak_ref(SDK_REF):
        print(f"error: no se pudo instalar {SDK_REF}", file=sys.stderr)
        print(INSTALL_HINT, file=sys.stderr)
        return 1

    # 4. Compilar el Rust y el Flatpak.
    if not ensure_rust_toolchain():
        return 1
    build_rust(with_debug)

    shutil.rmtree("build-dir", ignore_errors=True)
    print(f"Compilando {APP_ID} (puede tardar unos minutos)...")
    run_checked(
        [
            "flatpak-builder",
            "--user",
            "--force-clean",
            "--disable-rofiles-fuse",
            f"--repo={SCRIPT_DIR / 'repo'}",
            "build-dir",
            MANIFEST,
        ]
    )

    # 5. Exportar e instalar desde un remoto local deshabilitado.
    repo_uri = (SCRIPT_DIR / "repo").as_uri()

    if flatpak_has_remote("--user", LOCAL_REMOTE):
        run_checked(
            [
                "flatpak",
                "remote-modify",
                "--user",
                "--no-gpg-verify",
                "--no-use-for-deps",
                "--enumerate",
                "--enable",
                f"--url={repo_uri}",
                LOCAL_REMOTE,
            ]
        )
    else:
        run_checked(
            [
                "flatpak",
                "remote-add",
                "--user",
                "--no-gpg-verify",
                "--no-use-for-deps",
                LOCAL_REMOTE,
                repo_uri,
            ]
        )

    arch_result = subprocess.run(
        ["flatpak", "--default-arch"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        check=False,
    )
    arch = arch_result.stdout.strip() if arch_result.returncode == 0 else ""
    if not arch:
        arch_result = subprocess.run(
            ["uname", "-m"],
            stdout=subprocess.PIPE,
            text=True,
            check=True,
        )
        arch = arch_result.stdout.strip()
    app_ref = f"app/{APP_ID}/{arch}/master"
    print(f"Instalando {app_ref}...")
    run_checked(
        [
            "flatpak",
            "install",
            "--user",
            "--reinstall",
            "--noninteractive",
            LOCAL_REMOTE,
            app_ref,
        ]
    )

    if with_debug:
        debug_ref = f"runtime/{APP_ID}.Debug/{arch}/master"
        debug_installed = run_ok(
            [
                "flatpak",
                "install",
                "--user",
                "--reinstall",
                "--noninteractive",
                LOCAL_REMOTE,
                debug_ref,
            ]
        )
        if debug_installed:
            print(f"Runtime de depuración instalado: {debug_ref}")
        else:
            print(
                f"Aviso: no se encontró {debug_ref} "
                "(no es necesario para usar la app).",
                file=sys.stderr,
            )

    if not run_ok(
        ["flatpak", "remote-modify", "--user", "--disable", LOCAL_REMOTE]
    ):
        print(
            "Aviso: no se pudo deshabilitar "
            f"el remoto {LOCAL_REMOTE}.",
            file=sys.stderr,
        )

    print()
    print(f"Listo. Instalado {APP_ID}.")
    print(f"  GUI: flatpak run {APP_ID}")
    print(
        "  CLI: flatpak run --command="
        f"udev-rule-generator {APP_ID}"
    )
    print(f"       flatpak run --command=udev-rule-generator {APP_ID} --list")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main(sys.argv[1:]))
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.returncode)
    except KeyboardInterrupt:
        raise SystemExit(130)
