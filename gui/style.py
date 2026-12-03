"""Hoja de estilos de la GUI.

Va embebida para que la aplicación se distribuya solo como código Python.
"""

STYLESHEET = """
/* Ajustes mínimos: la app usa los estilos de libadwaita/GNOME. */

.uinput-error .subtitle,
.uinput-error label.subtitle {
  color: @error_color;
}

/* El nombre anterior se muestra muy tenue como placeholder al crear un alias. */
.alias-entry placeholder {
  opacity: 0.3;
}

/* Insignias de las filas de joysticks, al estilo de Pika Backup. */
.device-badge {
  min-height: 18px;
  padding: 2px 9px;
  border-radius: 999px;
  background-color: alpha(@window_fg_color, 0.08);
  font-size: 0.78em;
}

.device-badge-connected {
  background-color: alpha(@success_color, 0.18);
  color: @success_color;
}

.device-badge-disabled {
  background-color: alpha(@warning_color, 0.18);
  color: @warning_color;
}

.device-badge-disconnected {
  background-color: alpha(@window_fg_color, 0.08);
  color: alpha(@window_fg_color, 0.62);
}

.device-icon-button {
  min-width: 34px;
  min-height: 34px;
  padding: 0;
  border-radius: 9px;
}

.device-drag-handle {
  border-radius: 8px;
}

.device-dragging-card {
  background-color: @window_bg_color;
  border: 2px solid @accent_color;
  border-radius: 12px;
}

.device-reorder-card {
  background-color: @window_bg_color;
  border-radius: 12px;
}

/* Keep target rows visually neutral while a card is being dragged. */
.drag-in-progress row:hover,
.drag-in-progress row:active,
.drag-in-progress row:focus,
.drag-in-progress row:focus-visible {
  background-image: none;
  outline: none;
  box-shadow: none;
}

.device-card {
  min-height: 72px;
}

/* El selector de archivo de las reglas externas aparece al pasar el
   puntero por la tarjeta, o al enfocarlo con el teclado. */
.preset-zip-button {
  opacity: 0;
  transition: opacity 120ms ease;
}

.device-card:hover .preset-zip-button,
.preset-zip-button:focus,
.preset-zip-button:focus-visible {
  opacity: 1;
}

/* Las tarjetas son clickeables, pero no cambian al pasar el puntero. */
list.boxed-list-separate > row.device-card:not(.expander):not(:selected).activatable:hover,
list.boxed-list-separate > row.device-card:not(.expander):not(:selected).activatable:active,
list.boxed-list-separate > row.device-card:not(.expander):not(:selected).activatable.has-open-popup,
list.boxed-list > row.device-card:not(:selected).activatable:hover,
list.boxed-list > row.device-card:not(:selected).activatable:active,
list.boxed-list > row.device-card:not(:selected).activatable.has-open-popup {
  background-color: var(--card-bg-color);
  background-image: none;
}

.device-icon-color {
  min-width: 34px;
  min-height: 34px;
  border-radius: 9px;
  box-shadow: inset 0 0 0 1px alpha(@window_fg_color, 0.12);
}

.device-icon-selected {
  background-color: alpha(@accent_bg_color, 0.18);
  color: @accent_color;
}

.device-color-swatch {
  min-width: 26px;
  min-height: 26px;
  padding: 0;
  border-radius: 7px;
  box-shadow: inset 0 0 0 1px alpha(@window_fg_color, 0.12);
}

.device-color-selected {
  box-shadow: inset 0 0 0 2px @accent_color;
}

/* Light GNOME Terminal palette colors. */
.device-color-red {
  background-color: #ef2929;
  color: #1c1c1c;
}
.device-color-green {
  background-color: #8ae234;
  color: #1c1c1c;
}
.device-color-yellow {
  background-color: #fce94f;
  color: #1c1c1c;
}
.device-color-blue {
  background-color: #729fcf;
  color: #1c1c1c;
}
.device-color-magenta {
  background-color: #ad7fa8;
  color: #1c1c1c;
}
.device-color-cyan {
  background-color: #34e2e2;
  color: #1c1c1c;
}
.device-color-orange {
  background-color: #ffa348;
  color: #1c1c1c;
}
.device-color-pink {
  background-color: #f78fb3;
  color: #1c1c1c;
}
.device-color-gray {
  background-color: #9a9996;
  color: #1c1c1c;
}
.device-color-white {
  background-color: #eeeeec;
  color: #1c1c1c;
}
"""
