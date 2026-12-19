//! Vistas de la aplicación (widgets de libcosmic).

use cosmic::iced::{Alignment, Color, Length};
use cosmic::widget::{self, tooltip::Position};
use cosmic::Element;

use udev_rule_generator_core::devices::Joystick;
use udev_rule_generator_core::installed::InstalledRule;
use udev_rule_generator_core::known::KnownDevice;
use udev_rule_generator_core::power::{find_usb_power, usb_sysname_from_devpaths};
use udev_rule_generator_core::presets::presets;
use udev_rule_generator_core::tr;
use udev_rule_generator_core::userconfig::device_identity;
use udev_rule_generator_core::{
    APP_NAME, APP_SUMMARY, GAME_DEVICES_URL, ISSUE_URL, JOYSTICK_BLACKLIST_URL, STEAM_DEVICES_URL,
};

use crate::app::{App, ContextPage, Dialog, Message};
use crate::logic::{
    has_hardware_id, icon_name, ignored_entries, js_nodes_label, normalize_color, preset_by_id,
    COLORS, ICONS, PRESET_BLACKLIST, PRESET_GDU, PRESET_STEAM,
};

macro_rules! embedded {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../data/gui/icons/hicolor/scalable/actions/",
            $name,
            ".svg"
        ))
    };
}

/// Iconos propios de la aplicación, incluidos en el binario.
fn embedded_icon(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "controller-symbolic" => embedded!("controller-symbolic"),
        "gamepad-symbolic" => embedded!("gamepad-symbolic"),
        "face-cool-symbolic" => embedded!("face-cool-symbolic"),
        "joystick-symbolic" => embedded!("joystick-symbolic"),
        "nintendo-switch-symbolic" => embedded!("nintendo-switch-symbolic"),
        "playstation-symbolic" => embedded!("playstation-symbolic"),
        "xbox-symbolic" => embedded!("xbox-symbolic"),
        "steam-symbolic" => embedded!("steam-symbolic"),
        "dpad-symbolic" => embedded!("dpad-symbolic"),
        "open-menu-symbolic" => embedded!("open-menu-symbolic"),
        "window-minimize-symbolic" => embedded!("window-minimize-symbolic"),
        "window-maximize-symbolic" => embedded!("window-maximize-symbolic"),
        "window-restore-symbolic" => embedded!("window-restore-symbolic"),
        "window-close-symbolic" => embedded!("window-close-symbolic"),
        "document-edit-symbolic" => embedded!("document-edit-symbolic"),
        "system-shutdown-symbolic" => embedded!("system-shutdown-symbolic"),
        "system-reboot-symbolic" => embedded!("system-reboot-symbolic"),
        "view-conceal-symbolic" => embedded!("view-conceal-symbolic"),
        "view-reveal-symbolic" => embedded!("view-reveal-symbolic"),
        "folder-open-symbolic" => embedded!("folder-open-symbolic"),
        "user-trash-symbolic" => embedded!("user-trash-symbolic"),
        _ => return None,
    })
}

pub(crate) fn icon_handle(name: &str) -> widget::icon::Handle {
    if let Some(bytes) = embedded_icon(name) {
        return widget::icon::from_svg_bytes(bytes).symbolic(true);
    }
    let named = widget::icon::from_name(name.to_string());
    if named.clone().path().is_some() {
        return named.into();
    }
    if let Some(path) = crate::system_theme::find_icon_path(name) {
        return widget::icon::from_path(path).symbolic(name.ends_with("-symbolic"));
    }
    named.into()
}

fn themed_icon(name: &str, size: u16) -> widget::icon::Icon {
    widget::icon::icon(icon_handle(name)).size(size)
}

fn color_of(id: &str) -> Color {
    let (r, g, b) = match id {
        "red" => (0xef, 0x29, 0x29),
        "green" => (0x8a, 0xe2, 0x34),
        "yellow" => (0xfc, 0xe9, 0x4f),
        "blue" => (0x72, 0x9f, 0xcf),
        "magenta" => (0xad, 0x7f, 0xa8),
        "cyan" => (0x34, 0xe2, 0xe2),
        "orange" => (0xff, 0xa3, 0x48),
        "pink" => (0xf7, 0x8f, 0xb3),
        "gray" => (0x9a, 0x99, 0x96),
        _ => (0xee, 0xee, 0xec),
    };
    Color::from_rgb8(r, g, b)
}

fn swatch<'a>(color: Color, size: f32, selected: bool) -> Element<'a, Message> {
    widget::container(widget::space::horizontal().width(Length::Fixed(size)))
        .height(Length::Fixed(size))
        .class(cosmic::theme::Container::custom(move |theme| {
            let accent: Color = theme.cosmic().accent_color().into();
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(color)),
                border: cosmic::iced::Border {
                    radius: 7.0.into(),
                    width: if selected { 2.0 } else { 1.0 },
                    color: if selected {
                        accent
                    } else {
                        Color::from_rgba(0.0, 0.0, 0.0, 0.25)
                    },
                },
                ..Default::default()
            }
        }))
        .into()
}

fn tip<'a>(content: impl Into<Element<'a, Message>>, text: String) -> Element<'a, Message> {
    widget::tooltip(content, widget::text::caption(text), Position::Bottom).into()
}

fn icon_button<'a>(
    name: &str,
    tooltip: String,
    message: Option<Message>,
) -> Element<'a, Message> {
    tip(
        widget::button::icon(icon_handle(name)).on_press_maybe(message),
        tooltip,
    )
}

fn badge<'a>(text: String) -> Element<'a, Message> {
    widget::container(widget::text::caption(text))
        .padding([2, 8])
        .class(cosmic::theme::Container::custom(|theme| {
            let success: Color = theme.cosmic().success_color().into();
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(Color { a: 0.2, ..success })),
                border: cosmic::iced::Border {
                    radius: 10.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }))
        .into()
}

fn title_block<'a>(title: String, subtitle: String) -> Element<'a, Message> {
    widget::column::with_capacity(2)
        .push(widget::text::body(title))
        .push(widget::text::caption(subtitle))
        .width(Length::Fill)
        .into()
}

impl App {
    fn title_of(&self, id: &str, fallback: String) -> String {
        let alias = self.state.store.alias_for(id);
        if alias.is_empty() {
            fallback
        } else {
            alias
        }
    }

    fn section_header<'a>(
        &self,
        title: String,
        description: String,
        control: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let space = cosmic::theme::spacing();
        let mut header = widget::row::with_capacity(2)
            .push(widget::text::heading(title).width(Length::Fill))
            .align_y(Alignment::Center);
        if let Some(control) = control {
            header = header.push(control);
        }
        widget::column::with_capacity(2)
            .spacing(space.space_xxs)
            .push(header)
            .push(widget::text::caption(description))
            .into()
    }

    pub fn view_main_content(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let busy = self.busy;
        let master = widget::toggler(self.state.all_on())
            .on_toggle_maybe((!busy).then_some(Message::MasterToggled));

        let mut devices = widget::list_column();
        let mut entries = 0usize;
        let connected_ids: std::collections::HashSet<String> =
            self.state.connected.iter().map(device_identity).collect();
        let ignorable_ids: std::collections::HashSet<String> = self
            .state
            .connected
            .iter()
            .filter(|device| device.is_ignorable())
            .map(device_identity)
            .collect();
        let mut shown = std::collections::HashSet::new();
        for record in self.state.store.devices() {
            if record.action != "allow" || record.hidden {
                continue;
            }
            if record.ignorable || ignorable_ids.contains(&record.id) {
                continue;
            }
            if !has_hardware_id(&record.vendor_id, &record.product_id) {
                continue;
            }
            let connected = self
                .state
                .connected
                .iter()
                .find(|device| device_identity(device) == record.id);
            shown.insert(record.id.clone());
            entries += 1;
            devices = devices.add(self.known_row(&record, connected));
        }
        for device in &self.state.connected {
            let identity = device_identity(device);
            if shown.contains(&identity) || device.is_ignorable() {
                continue;
            }
            if !has_hardware_id(&device.vendor_id, &device.product_id) {
                continue;
            }
            entries += 1;
            devices = devices.add(self.unknown_row(device));
        }
        let _ = connected_ids;
        if entries == 0 {
            devices = devices.add(title_block(
                tr!("No hay dispositivos guardados"),
                tr!("Conectá un mando para crear su primera regla."),
            ));
        }

        let mut content = widget::column::with_capacity(4)
            .spacing(space.space_l)
            .padding(space.space_s)
            .width(Length::Fill)
            .push(
                widget::column::with_capacity(2)
                    .spacing(space.space_xs)
                    .push(self.section_header(
                        tr!("Gestionar dispositivos"),
                        tr!("Activá o desactivá las reglas guardadas.  Los mandos conectados llevan una etiqueta verde."),
                        Some(tip(master, tr!("Poner todos los interruptores en ON o en OFF"))),
                    ))
                    .push(devices),
            );

        let ignored = self.ignored_section();
        if let Some(ignored) = ignored {
            content = content.push(ignored);
        }
        content = content.push(self.external_section());

        let scroll = widget::scrollable(
            widget::container(content)
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .height(Length::Fill);
        widget::toaster(&self.toasts, scroll)
    }

    fn known_row<'a>(
        &'a self,
        record: &KnownDevice,
        connected: Option<&Joystick>,
    ) -> Element<'a, Message> {
        let space = cosmic::theme::spacing();
        let title = self.title_of(&record.id, record.name.clone());
        let status = if connected.is_some() {
            tr!("Conectado")
        } else {
            tr!("Guardado · desconectado")
        };
        let rule_state = if record.active {
            tr!("Habilitada")
        } else {
            tr!("Deshabilitada")
        };
        let subtitle = format!(
            "{} · {} · {} · {}",
            record.bus_label(),
            record.identifier(),
            status,
            rule_state
        );
        let mut row = widget::row::with_capacity(8)
            .spacing(space.space_xs)
            .align_y(Alignment::Center)
            .push(self.icon_picker_button(&record.id))
            .push(title_block(title, subtitle));
        row = row.push(icon_button(
            "document-edit-symbolic",
            tr!("Editar alias"),
            Some(Message::ShowDialog(Dialog::Alias {
                id: record.id.clone(),
                name: record.name.clone(),
                input: self.state.store.alias_for(&record.id),
            })),
        ));
        if let Some(button) = self.connection_button(
            &record.vendor_id,
            &record.product_id,
            &record.serial,
            connected
                .map(|device| usb_sysname_from_devpaths(&device.devpaths))
                .unwrap_or_else(|| record.usb_path.clone()),
            &record.name,
        ) {
            row = row.push(button);
        }
        row = row.push(icon_button(
            "view-conceal-symbolic",
            tr!("Ocultar este dispositivo"),
            Some(Message::ShowDialog(Dialog::Hide(record.clone()))),
        ));
        if let Some(device) = connected {
            let label = if device.js_devices.is_empty() {
                tr!("Conectado")
            } else {
                format!("{} · {}", tr!("Conectado"), js_nodes_label(device))
            };
            row = row.push(badge(label));
        }
        let active = self
            .state
            .pending
            .known
            .get(&record.id)
            .copied()
            .unwrap_or(record.active);
        let id = record.id.clone();
        row.push(
            widget::toggler(active)
                .on_toggle_maybe((!self.busy).then(|| move |value| Message::KnownToggled(id.clone(), value))),
        )
        .into()
    }

    fn unknown_row<'a>(&'a self, device: &Joystick) -> Element<'a, Message> {
        let space = cosmic::theme::spacing();
        let identity = device_identity(device);
        let subtitle = format!(
            "{} · {} · {}",
            device.bus_label(),
            device.identifier(),
            tr!("Conectado · sin regla guardada")
        );
        let title = self.title_of(&identity, device.display_name());
        let mut row = widget::row::with_capacity(8)
            .spacing(space.space_xs)
            .align_y(Alignment::Center)
            .push(self.icon_picker_button(&identity))
            .push(title_block(title, subtitle));
        row = row.push(icon_button(
            "document-edit-symbolic",
            tr!("Editar alias"),
            Some(Message::ShowDialog(Dialog::Alias {
                id: identity.clone(),
                name: device.display_name(),
                input: self.state.store.alias_for(&identity),
            })),
        ));
        if let Some(button) = self.connection_button(
            &device.vendor_id,
            &device.product_id,
            &device.serial,
            usb_sysname_from_devpaths(&device.devpaths),
            &device.display_name(),
        ) {
            row = row.push(button);
        }
        row = row.push(icon_button(
            "view-conceal-symbolic",
            tr!("Ocultar este dispositivo"),
            Some(Message::ShowDialog(Dialog::Hide(KnownDevice::from_connected(
                device,
            )))),
        ));
        row = row.push(badge(tr!("Conectado")));
        let active = self.state.pending.unknown.contains_key(&identity);
        row.push(
            widget::toggler(active)
                .on_toggle_maybe((!self.busy).then(|| move |value| Message::UnknownToggled(identity.clone(), value))),
        )
        .into()
    }

    fn connection_button<'a>(
        &'a self,
        vendor_id: &str,
        product_id: &str,
        serial: &str,
        usb_path: String,
        name: &str,
    ) -> Option<Element<'a, Message>> {
        let usb = find_usb_power(
            &self.state.usb,
            vendor_id,
            product_id,
            serial,
            &usb_path,
            true,
        )?;
        let (icon, tooltip) = if usb.authorized {
            ("system-shutdown-symbolic", tr!("Desconectar este dispositivo"))
        } else {
            ("system-reboot-symbolic", tr!("Conectar este dispositivo"))
        };
        Some(icon_button(
            icon,
            tooltip,
            Some(Message::ShowDialog(Dialog::Connection {
                sysname: usb.sysname.clone(),
                authorized: usb.authorized,
                name: name.to_string(),
            })),
        ))
    }

    fn icon_picker_button<'a>(&'a self, id: &str) -> Element<'a, Message> {
        let icon_id = self.state.store.icon_for(id);
        let color = normalize_color(&self.state.store.color_for(id));
        let inner = widget::container(
            themed_icon(&icon_name(&icon_id), 18).class(cosmic::theme::Svg::custom(|_| {
                cosmic::iced::widget::svg::Style {
                    color: Some(Color::from_rgb8(0x1c, 0x1c, 0x1c)),
                }
            })),
        )
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(34.0))
        .center_x(Length::Fixed(34.0))
        .center_y(Length::Fixed(34.0))
        .class(cosmic::theme::Container::custom(move |_| {
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(color_of(&color))),
                border: cosmic::iced::Border {
                    radius: 9.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }));
        tip(
            widget::button::custom(inner)
                .padding(0)
                .class(cosmic::theme::Button::Transparent)
                .on_press(Message::ShowPage(ContextPage::IconPicker(id.to_string()))),
            tr!("Elegir icono"),
        )
    }

    fn ignored_section(&self) -> Option<Element<'_, Message>> {
        let items = ignored_entries(
            &self.state.store.devices(),
            &self.state.connected,
            &self.state.pending.ignored,
        );
        if items.is_empty() {
            return None;
        }
        let space = cosmic::theme::spacing();
        let mut list = widget::list_column();
        for (device, record, ignored) in items {
            let identity = device_identity(&device);
            let subtitle = format!(
                "{} · {} · {}",
                device.bus_label(),
                device.identifier(),
                if ignored {
                    tr!("Deshabilitado")
                } else {
                    tr!("Habilitado")
                }
            );
            let mut row = widget::row::with_capacity(4)
                .spacing(space.space_xs)
                .align_y(Alignment::Center)
                .push(title_block(device.display_name(), subtitle));
            row = row.push(icon_button(
                "document-edit-symbolic",
                tr!("Editar alias"),
                Some(Message::ShowDialog(Dialog::Alias {
                    id: identity.clone(),
                    name: device.display_name(),
                    input: self.state.store.alias_for(&identity),
                })),
            ));
            let hidden_record =
                record.unwrap_or_else(|| KnownDevice::from_connected(&device));
            row = row.push(icon_button(
                "view-conceal-symbolic",
                tr!("Ocultar este dispositivo"),
                Some(Message::ShowDialog(Dialog::Hide(hidden_record))),
            ));
            if ignored {
                row = row.push(tip(
                    widget::text::caption(tr!("Ignorado")),
                    tr!("El driver HID está desvinculado y el nodo js está liberado."),
                ));
            }
            let tooltip = if ignored {
                tr!("Volver a habilitar y recuperar el nodo js")
            } else {
                tr!("Deshabilitar y liberar el nodo js")
            };
            let toggle = widget::toggler(ignored).on_toggle_maybe(
                (!self.busy).then(|| move |value| Message::IgnoredToggled(identity.clone(), value)),
            );
            list = list.add(row.push(tip(toggle, tooltip)));
        }
        Some(
            widget::column::with_capacity(2)
                .spacing(space.space_xs)
                .push(self.section_header(
                    tr!("Ignorados"),
                    tr!("Dispositivos que el kernel expone como joystick pero udev no reconoce como tales. Prendé su interruptor para deshabilitarlos y liberar el nodo js."),
                    None,
                ))
                .push(list)
                .into(),
        )
    }

    fn external_section(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let rows = [
            (
                PRESET_STEAM,
                tr!(
                    "Añade las reglas udev de Valve para usar Steam Input y SteamVR. · {url} (MIT)",
                    "url" => STEAM_DEVICES_URL
                ),
            ),
            (
                PRESET_GDU,
                tr!(
                    "Añade las reglas udev del repositorio de Fabian Bornschein fabiscafe/game-devices-udev (MIT) · {url}",
                    "url" => GAME_DEVICES_URL
                ),
            ),
            (
                PRESET_BLACKLIST,
                tr!(
                    "Evita que teclados, ratones, tabletas y controladores de LED que el kernel expone como joysticks aparezcan como mandos. Dominio público · {url}",
                    "url" => JOYSTICK_BLACKLIST_URL
                ),
            ),
        ];
        let mut list = widget::list_column();
        for (id, description) in rows {
            let preset = preset_by_id(id);
            let title = if preset.title.is_empty() {
                id.to_string()
            } else {
                preset.title.clone()
            };
            let available = id != PRESET_STEAM || self.state.uinput;
            let subtitle = if id == PRESET_STEAM && !self.state.uinput {
                tr!("uinput no está activo. Para habilitar estas reglas udev, activá el módulo uinput en tu sistema operativo.")
            } else {
                description
            };
            let (count, total) = self
                .state
                .preset_counts
                .get(id)
                .copied()
                .unwrap_or((0, 0));
            let counts = if total == 1 {
                tr!("{count} de {total} archivo instalado", "count" => count, "total" => total)
            } else {
                tr!("{count} de {total} archivos instalados", "count" => count, "total" => total)
            };
            let active = self.state.preset_active(id);
            let preset_id = id.to_string();
            let toggle_id = id.to_string();
            let row = widget::row::with_capacity(4)
                .spacing(space.space_xs)
                .align_y(Alignment::Center)
                .push(
                    widget::column::with_capacity(3)
                        .push(widget::text::body(title))
                        .push(widget::text::caption(subtitle))
                        .push(widget::text::caption(counts))
                        .width(Length::Fill),
                )
                .push(icon_button(
                    "folder-open-symbolic",
                    tr!("Elegir un ZIP o TAR.GZ de reglas"),
                    (!self.busy).then(|| Message::PresetPick(preset_id)),
                ))
                .push(widget::toggler(active).on_toggle_maybe(
                    (!self.busy && available)
                        .then(|| move |value| Message::PresetToggled(toggle_id.clone(), value)),
                ));
            list = list.add(row);
        }
        let _ = presets;
        widget::column::with_capacity(2)
            .spacing(space.space_xs)
            .push(self.section_header(
                tr!("Reglas externas"),
                tr!("Reglas de terceros para mejorar mandos en Steam/SteamVR u ocultar falsos joysticks. Usá el interruptor para las incluidas o la carpeta para tu propio ZIP/TAR.GZ."),
                None,
            ))
            .push(list)
            .into()
    }

    pub fn view_footer(&self) -> Option<Element<'_, Message>> {
        if !self.state.has_pending() && !self.busy {
            return None;
        }
        let space = cosmic::theme::spacing();
        let label = if self.busy {
            self.busy_message.clone()
        } else {
            tr!("Cambios pendientes")
        };
        let apply = widget::button::suggested(tr!("Aplicar cambios"))
            .on_press_maybe((!self.busy).then_some(Message::Apply));
        Some(
            widget::row::with_capacity(2)
                .spacing(space.space_s)
                .padding(space.space_s)
                .align_y(Alignment::Center)
                .push(widget::text::body(label).width(Length::Fill))
                .push(apply)
                .into(),
        )
    }

    pub fn view_dialog(&self) -> Option<Element<'_, Message>> {
        let dialog = self.dialog.as_ref()?;
        let cancel = || widget::button::standard(tr!("Cancelar")).on_press(Message::DialogCancel);
        let element = match dialog {
            Dialog::Alert { heading, body } => widget::dialog()
                .title(heading.clone())
                .body(body.clone())
                .primary_action(
                    widget::button::suggested(tr!("Cerrar")).on_press(Message::DialogCancel),
                ),
            Dialog::Alias { name, input, .. } => widget::dialog()
                .title(tr!("Alias del dispositivo"))
                .body(tr!("Dejá el campo vacío para quitar el alias."))
                .control(
                    widget::text_input(name.clone(), input.clone())
                        .on_input(Message::AliasInput)
                        .on_submit(|_| Message::DialogConfirm),
                )
                .primary_action(
                    widget::button::suggested(tr!("Guardar")).on_press(Message::DialogConfirm),
                )
                .secondary_action(cancel()),
            Dialog::Hide(record) => widget::dialog()
                .title(tr!("¿Ocultar «{name}»?", "name" => record.name.clone()))
                .body(tr!("El dispositivo dejará de aparecer en la lista. Si su regla está activa, también se eliminará. Podés restaurarlo desde «Dispositivos ocultos»."))
                .primary_action(
                    widget::button::destructive(tr!("Ocultar")).on_press(Message::DialogConfirm),
                )
                .secondary_action(cancel()),
            Dialog::Connection {
                authorized, name, ..
            } => {
                let (title, body, label) = if *authorized {
                    (
                        tr!("¿Desconectar «{name}»?", "name" => name.clone()),
                        tr!("El dispositivo se desconectará del sistema."),
                        tr!("Desconectar"),
                    )
                } else {
                    (
                        tr!("¿Conectar «{name}»?", "name" => name.clone()),
                        tr!("El dispositivo se volverá a conectar al sistema."),
                        tr!("Conectar"),
                    )
                };
                widget::dialog()
                    .title(title)
                    .body(body)
                    .primary_action(widget::button::standard(label).on_press(Message::DialogConfirm))
                    .secondary_action(cancel())
            }
            Dialog::RemoveRule(rule) => widget::dialog()
                .title(tr!("¿Eliminar la regla?"))
                .body(tr!(
                    "Se eliminará /etc/udev/rules.d/{filename} y se recargará udev.  Esta acción necesita autenticación de administrador.",
                    "filename" => rule.filename.clone()
                ))
                .primary_action(
                    widget::button::destructive(tr!("Eliminar")).on_press(Message::DialogConfirm),
                )
                .secondary_action(cancel()),
            Dialog::ClearAll => widget::dialog()
                .title(tr!("¿Eliminar todos los datos?"))
                .body(tr!("Se eliminarán los dispositivos guardados, sus alias, las reglas generadas y el estado de los dispositivos ocultos. Las reglas de steam-devices y game-devices-udev no se modifican. Esta acción no se puede deshacer."))
                .primary_action(
                    widget::button::destructive(tr!("Eliminar todos los datos"))
                        .on_press(Message::DialogConfirm),
                )
                .secondary_action(cancel()),
        };
        Some(element.into())
    }

    pub fn view_context_drawer(&self) -> widget::ContextDrawer<'_, Message> {
        if !self.core.show_context() {
            return widget::context_drawer_disabled();
        }
        let Some(page) = self.page.as_ref() else {
            return widget::context_drawer_disabled();
        };
        let (title, content) = match page {
            ContextPage::Menu => (tr!("Menú principal"), self.menu_page()),
            ContextPage::About => (tr!("Acerca de"), self.about_page()),
            ContextPage::Hidden => (tr!("Dispositivos ocultos"), self.hidden_page()),
            ContextPage::Installed => (tr!("Reglas instaladas"), self.installed_page()),
            ContextPage::RulesTest => (tr!("Test de reglas"), self.rules_test_page()),
            ContextPage::DeviceTest => (tr!("Probar botones"), self.device_test_page()),
            ContextPage::IconPicker(id) => (tr!("Elegir icono"), self.icon_page(id)),
        };
        widget::context_drawer(content, Message::CloseContext).title(title)
    }

    fn menu_page(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let entry = |label: String, message: Message| {
            widget::button::text(label)
                .on_press(message)
                .width(Length::Fill)
        };
        widget::column::with_capacity(8)
            .spacing(space.space_xs)
            .push(entry(tr!("Exportar"), Message::ExportPick))
            .push(entry(tr!("Importar"), Message::ImportPick))
            .push(entry(
                tr!("Dispositivos ocultos"),
                Message::ShowPage(ContextPage::Hidden),
            ))
            .push(entry(
                tr!("Reglas instaladas"),
                Message::ShowPage(ContextPage::Installed),
            ))
            .push(entry(
                tr!("Test de reglas"),
                Message::ShowPage(ContextPage::RulesTest),
            ))
            .push(entry(tr!("Acerca de"), Message::ShowPage(ContextPage::About)))
            .push(
                widget::button::destructive(tr!("Eliminar todos los datos"))
                    .on_press(Message::ShowDialog(Dialog::ClearAll))
                    .width(Length::Fill),
            )
            .into()
    }

    fn about_page(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        widget::column::with_capacity(6)
            .spacing(space.space_xs)
            .push(widget::text::title3(tr!(APP_NAME)))
            .push(widget::text::body(udev_rule_generator_core::__VERSION))
            .push(widget::text::body(tr!(APP_SUMMARY)))
            .push(widget::text::caption("© 2026 Nicolás (nicobm)"))
            .push(widget::text::caption(ISSUE_URL))
            .into()
    }

    fn hidden_page(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let hidden: Vec<KnownDevice> = self
            .state
            .store
            .devices()
            .into_iter()
            .filter(|device| device.hidden)
            .collect();
        if hidden.is_empty() {
            return widget::text::body(tr!("No hay dispositivos ocultos")).into();
        }
        let mut list = widget::list_column();
        for device in hidden {
            let state = if device.active {
                tr!("Activa")
            } else {
                tr!("Desactivada")
            };
            let title = self.title_of(&device.id, device.name.clone());
            let subtitle = format!("{} · {} · {}", device.bus_label(), device.identifier(), state);
            list = list.add(
                widget::row::with_capacity(2)
                    .spacing(space.space_xs)
                    .align_y(Alignment::Center)
                    .push(title_block(title, subtitle))
                    .push(icon_button(
                        "view-reveal-symbolic",
                        tr!("Mostrar de nuevo"),
                        Some(Message::Unhide(device.id.clone())),
                    )),
            );
        }
        widget::column::with_capacity(2)
            .spacing(space.space_xs)
            .push(widget::text::caption(tr!(
                "Dispositivos que no se muestran en la ventana principal."
            )))
            .push(list)
            .into()
    }

    fn installed_page(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let rules: &Vec<InstalledRule> = &self.state.installed;
        if rules.is_empty() {
            return widget::text::body(tr!("No hay reglas administradas. Cuando instales una regla desde esta aplicación va a aparecer acá, con la opción de eliminarla.")).into();
        }
        let mut list = widget::list_column();
        for rule in rules {
            let kind = if rule.kind == "generated" {
                tr!("generada")
            } else {
                tr!("preconfigurada")
            };
            let mut subtitle = format!("{} · {}", rule.title, kind);
            if !rule.source.is_empty() {
                subtitle = format!("{subtitle} · {}", rule.source);
            }
            list = list.add(
                widget::row::with_capacity(2)
                    .spacing(space.space_xs)
                    .align_y(Alignment::Center)
                    .push(title_block(rule.filename.clone(), subtitle))
                    .push(icon_button(
                        "user-trash-symbolic",
                        tr!("Eliminar {filename}", "filename" => rule.filename.clone()),
                        Some(Message::ShowDialog(Dialog::RemoveRule(rule.clone()))),
                    )),
            );
        }
        widget::column::with_capacity(2)
            .spacing(space.space_xs)
            .push(widget::text::caption(tr!(
                "Podés eliminar una regla y udev se recargará automáticamente."
            )))
            .push(list)
            .into()
    }

    fn rules_test_page(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let Some(results) = self.rules_test.as_ref() else {
            return widget::text::body(tr!("Probando reglas…")).into();
        };
        if results.is_empty() {
            return widget::text::body(tr!("No hay mandos conectados para probar.")).into();
        }
        let mut list = widget::list_column();
        for (device, properties, error) in results.iter() {
            let identity = device_identity(device);
            let display_name = self.title_of(&identity, device.display_name());
            let subtitle = if let Some(error) = error {
                error.clone()
            } else {
                let properties = properties.clone().unwrap_or_default();
                let tags = properties
                    .get("CURRENT_TAGS")
                    .or_else(|| properties.get("TAGS"))
                    .cloned()
                    .unwrap_or_default();
                let has_uaccess = tags.split(':').any(|tag| tag == "uaccess");
                let id_joystick = matches!(
                    properties
                        .get("ID_INPUT_JOYSTICK")
                        .map(|value| value.to_lowercase())
                        .as_deref(),
                    Some("1") | Some("true") | Some("yes")
                );
                let rule_state = match self.state.store.get(&identity) {
                    None => tr!("Sin regla guardada"),
                    Some(record) if record.active => tr!("Regla activa"),
                    Some(_) => tr!("Regla desactivada"),
                };
                let node = device
                    .js_devices
                    .first()
                    .or_else(|| device.event_devices.first())
                    .map(|node| node.rsplit('/').next().unwrap_or("").to_string())
                    .unwrap_or_else(|| tr!("sin nodo"));
                let yes_no = |value: bool| if value { tr!("sí") } else { tr!("no") };
                [
                    device.bus_label(),
                    device.identifier(),
                    node,
                    tr!("ID_INPUT_JOYSTICK: {value}", "value" => yes_no(id_joystick)),
                    tr!("uaccess: {value}", "value" => yes_no(has_uaccess)),
                    rule_state,
                ]
                .join(" · ")
            };
            let button = widget::button::standard(tr!("Probar botones")).on_press_maybe(
                (!device.event_devices.is_empty()).then(|| Message::OpenDeviceTest(device.clone())),
            );
            list = list.add(
                widget::row::with_capacity(2)
                    .spacing(space.space_xs)
                    .align_y(Alignment::Center)
                    .push(title_block(display_name, subtitle))
                    .push(button),
            );
        }
        widget::column::with_capacity(2)
            .spacing(space.space_xs)
            .push(widget::text::caption(tr!(
                "Comprobación de las reglas udev de los mandos conectados."
            )))
            .push(list)
            .into()
    }

    fn device_test_page(&self) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let Some(test) = self.device_test.as_ref() else {
            return widget::text::body("").into();
        };
        let log: Vec<Element<'_, Message>> = test
            .lines
            .iter()
            .rev()
            .map(|line| widget::text::monotext(line.clone()).into())
            .collect();
        widget::column::with_capacity(4)
            .spacing(space.space_xs)
            .push(widget::text::heading(test.name.clone()))
            .push(widget::text::body(test.status.clone()))
            .push(widget::text::caption(test.axes.clone()))
            .push(widget::column::with_children(log))
            .into()
    }

    fn icon_page(&self, id: &str) -> Element<'_, Message> {
        let space = cosmic::theme::spacing();
        let current_icon = self.state.store.icon_for(id);
        let current_color = normalize_color(&self.state.store.color_for(id));
        let mut icons: Vec<Element<'_, Message>> = Vec::new();
        for (choice_id, choice_icon) in ICONS {
            let selected = *choice_id == current_icon;
            icons.push(tip(
                widget::button::custom(themed_icon(choice_icon, 20))
                    .padding(8)
                    .class(if selected {
                        cosmic::theme::Button::Suggested
                    } else {
                        cosmic::theme::Button::Icon
                    })
                    .on_press(Message::SetIcon(id.to_string(), (*choice_id).to_string())),
                (*choice_id).to_string(),
            ));
        }
        let mut colors: Vec<Element<'_, Message>> = Vec::new();
        for choice in COLORS {
            colors.push(tip(
                widget::button::custom(swatch(color_of(choice), 26.0, *choice == current_color))
                    .padding(2)
                    .class(cosmic::theme::Button::Transparent)
                    .on_press(Message::SetColor(id.to_string(), (*choice).to_string())),
                (*choice).to_string(),
            ));
        }
        widget::column::with_capacity(2)
            .spacing(space.space_m)
            .push(widget::flex_row(icons))
            .push(widget::flex_row(colors))
            .into()
    }
}
