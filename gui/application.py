"""Aplicación Adwaita."""

from __future__ import annotations

from pathlib import Path

from udev_rule_generator import (
    APP_ID,
    APP_NAME,
    APP_SUMMARY,
    ISSUE_URL,
    PROJECT_URL,
    __version__,
)
from udev_rule_generator.i18n import tr

from .gi_compat import Adw, Gdk, Gio, GLib, Gtk
from .style import STYLESHEET


class Application(Adw.Application):
    """Aplicación principal de la GUI."""

    def __init__(self) -> None:
        super().__init__(
            application_id=APP_ID,
            flags=Gio.ApplicationFlags.DEFAULT_FLAGS,
        )
        self.window = None
        self.activated = False
        self._css_provider = None
        self._about_dialog = None

    def do_startup(self) -> None:  # noqa: N802 (API de GObject)
        Adw.Application.do_startup(self)
        # Con el display ya abierto se puede comprobar OpenGL real; si falla,
        # se usa Cairo antes de crear la primera ventana.
        from .renderer import check_gl_and_fall_back

        check_gl_and_fall_back(Gdk.Display.get_default())
        self._install_css()
        self._add_actions()

    def _install_css(self) -> None:
        display = Gdk.Display.get_default()
        if display is None:
            return
        try:
            provider = Gtk.CssProvider()
            provider.load_from_data(STYLESHEET)
            Gtk.StyleContext.add_provider_for_display(
                display,
                provider,
                Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION,
            )
            self._css_provider = provider
        except Exception:
            # El CSS es cosmético: si falla, la aplicación sigue siendo usable.
            self._css_provider = None

        icon_theme = Gtk.IconTheme.get_for_display(display)
        icon_theme.add_search_path(str(Path(__file__).parent / "data" / "icons"))

    def _add_actions(self) -> None:
        actions = (
            ("refresh", self._on_refresh),
            ("export", self._on_export),
            ("import", self._on_import),
            ("hidden", self._on_hidden),
            ("test", self._on_test),
            ("emoji", self._on_emoji),
            ("clear", self._on_clear),
            ("about", self._on_about),
            ("show", self._on_show),
            ("quit", self._on_quit),
        )
        for name, callback in actions:
            action = Gio.SimpleAction.new(name, None)
            action.connect("activate", callback)
            self.add_action(action)

        self.set_accels_for_action("app.refresh", ["<Primary>r"])
        self.set_accels_for_action("app.quit", ["<Primary>q"])

    def do_activate(self) -> None:  # noqa: N802 (API de GObject)
        self.activated = True
        if self.window is None:
            from .window import MainWindow

            self.window = MainWindow(application=self)
            self.window.connect("destroy", self._on_window_destroyed)
        # Al lanzar `flatpak run` de nuevo, GApplication activa esta instancia
        # en lugar de crear otra.  Intentamos traer la ventana existente al
        # frente, también si estaba minimizada.
        GLib.idle_add(self._present_window)

    def _present_window(self) -> bool:
        if self.window is not None:
            self.window.set_visible(True)
            self.window.unminimize()
            self.window.present()
        return False

    def _on_window_destroyed(self, _window) -> None:
        self.window = None

    def _on_refresh(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.refresh(silent=True)

    def _on_export(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.export_backup()

    def _on_import(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.import_backup()

    def _on_hidden(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.show_hidden_devices()

    def _on_test(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.show_rules_test()

    def _on_emoji(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.show_emoji_catalog()

    def _on_clear(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.clear_all_data()

    def _on_show(self, _action, _parameter) -> None:
        if self.window is not None:
            self.window.present()

    def _on_about(self, _action, _parameter) -> None:
        window = self.window or self.get_active_window()
        if window is None:
            return
        try:
            details = {
                "application_name": tr(APP_NAME),
                "application_icon": APP_ID,
                "developer_name": "Nicolás (nicobm)",
                "version": __version__,
                "developers": ["Nicolás (nicobm)"],
                "copyright": "© 2026 Nicolás",
                "issue_url": ISSUE_URL,
                "comments": tr(APP_SUMMARY),
            }
            license_type = getattr(Gtk.License, "MIT_X11", None)
            if license_type is not None:
                details["license_type"] = license_type
            dialog = Adw.AboutDialog(**details)
            dialog.connect("closed", self._on_about_closed)
            self._about_dialog = dialog
            dialog.present(window)
        except Exception:
            # Si libadwaita no puede crear el AboutDialog, mostramos lo
            # esencial en un diálogo normal.
            body = f"{tr(APP_SUMMARY)}\n\n{__version__}\n{PROJECT_URL}"
            fallback = Adw.AlertDialog(heading=tr(APP_NAME), body=body)
            fallback.add_response("close", tr("Cerrar"))
            fallback.present(window)

    def _on_about_closed(self, _dialog) -> None:
        self._about_dialog = None

    def shutdown(self) -> None:
        """Cierra la ventana y limpia los hilos antes de salir."""
        if self.window is not None:
            self.window.shutdown()
        self.quit()

    def do_shutdown(self) -> None:  # noqa: N802 (API de GObject)
        if self.window is not None:
            self.window.shutdown()
        Adw.Application.do_shutdown(self)

    def _on_quit(self, _action, _parameter) -> None:
        self.shutdown()
