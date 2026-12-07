//! Generación y validación de reglas udev.
//!
//! Port de `core/rules.py`.

use regex::Regex;
use sha1::{Digest, Sha1};
use unicode_normalization::UnicodeNormalization;

use crate::devices::Joystick;
use crate::tr;

fn hex_re() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[0-9a-f]{4}$").expect("regex válida"))
}

fn filename_re() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[0-9]{2}-[A-Za-z0-9._+-]+\.rules$").expect("regex válida"))
}

/// La única acción es habilitar el dispositivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RuleAction {
    #[default]
    Allow,
}

impl RuleAction {
    pub fn value(&self) -> &'static str {
        "allow"
    }

    pub fn label(&self) -> String {
        tr!("Habilitar")
    }

    pub fn description(&self) -> String {
        tr!(
            "Da permisos de lectura/escritura al usuario de la sesión (MODE 0660 y TAG uaccess) y marca el dispositivo como joystick."
        )
    }
}

/// Una regla lista para previsualizar o instalar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleSpec {
    pub filename: String,
    pub content: String,
    pub action: RuleAction,
    pub title: String,
    pub trigger: String,
}

impl RuleSpec {
    pub fn target(&self) -> String {
        format!("{}/{}", crate::RULES_DIR, self.filename)
    }
}

/// Valida el nombre de un archivo de reglas antes de escribir como root.
pub fn validate_rule_filename(filename: &str) -> Result<(), String> {
    if filename.contains('/') || filename.contains('\\') || filename.starts_with('.') {
        return Err(tr!(
            "Nombre de regla no válido: {filename!r}",
            "filename" => filename
        ));
    }
    if !filename_re().is_match(filename) {
        return Err(tr!(
            "El nombre de regla debe tener la forma 10-nombre.rules: {filename!r}",
            "filename" => filename
        ));
    }
    Ok(())
}

/// Convierte un nombre de dispositivo en un fragmento de archivo seguro.
pub fn slugify(text: &str, max_length: usize) -> String {
    let normalized: String = text
        .nfd()
        .filter(|character| {
            use unicode_normalization::char::is_combining_mark;
            !is_combining_mark(*character)
        })
        .collect();
    let mut slug = String::with_capacity(normalized.len());
    let mut pending_dash = false;
    for character in normalized.to_lowercase().chars() {
        let is_allowed = character.is_ascii_lowercase() || character.is_ascii_digit();
        if is_allowed {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(character);
        } else {
            pending_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    let mut slug = if slug.len() > max_length {
        slug[..max_length].trim_end_matches('-').to_string()
    } else {
        slug
    };
    if slug.is_empty() {
        slug = "gamepad".to_string();
    }
    slug
}

/// Nombre estable y descriptivo para la regla generada.
pub fn rule_filename(device: &Joystick, _action: RuleAction) -> String {
    let hardware = if !device.vendor_id.is_empty() && !device.product_id.is_empty() {
        format!("{}-{}", device.vendor_id, device.product_id)
    } else {
        let digest = Sha1::digest(device.key.as_bytes());
        hex(&digest)[..8].to_string()
    };
    format!(
        "10-udev-rule-generator-gamepad-{hardware}-{}.rules",
        slugify(&device.display_name(), 42)
    )
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn rule_title(device: &Joystick, _action: RuleAction) -> String {
    format!("{}: {}", tr!("Habilitar"), device.display_name())
}

/// Escapa un valor para una comparación `ATTRS{name}=="..."`.
fn escape_rule_value(value: &str) -> Result<String, String> {
    if value.contains('\n') || value.contains('\r') {
        return Err(tr!("El nombre del dispositivo contiene saltos de línea."));
    }
    if value.contains('"') {
        return Err(tr!(
            "El nombre del dispositivo contiene una comilla doble (\") y no se puede escribir de forma segura en una regla udev."
        ));
    }
    Ok(value.replace('\\', "\\\\"))
}

/// Evita que un nombre con saltos de línea inyecte reglas o comentarios.
fn comment_value(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}

fn require_ids(device: &Joystick) -> Result<(), String> {
    for (label, value) in [("VID", &device.vendor_id), ("PID", &device.product_id)] {
        if !value.is_empty() && !hex_re().is_match(value) {
            return Err(tr!(
                "El {label} detectado no es hexadecimal: {value!r}",
                "label" => label,
                "value" => value.as_str()
            ));
        }
    }
    Ok(())
}

/// Encabezado mínimo: origen, línea en blanco y nombre del dispositivo.
fn header(device: &Joystick) -> Vec<String> {
    vec![
        tr!(
            "# Generado por udev-rule-generator {version}",
            "version" => crate::__VERSION
        ),
        String::new(),
        tr!(
            "# Dispositivo: {name}",
            "name" => comment_value(&device.display_name())
        ),
    ]
}

fn allow_usb_line(device: &Joystick) -> String {
    format!(
        "ACTION!=\"remove\", SUBSYSTEM==\"usb\", ATTRS{{idVendor}}==\"{}\", ATTRS{{idProduct}}==\"{}\", MODE=\"0660\", TAG+=\"uaccess\"",
        device.vendor_id, device.product_id
    )
}

fn allow_input_line(device: &Joystick) -> Result<String, String> {
    let matching = if !device.primary_input_name().is_empty() {
        format!(
            "SUBSYSTEMS==\"input\", ATTRS{{name}}==\"{}\"",
            escape_rule_value(device.primary_input_name())?
        )
    } else if !device.vendor_id.is_empty() && !device.product_id.is_empty() {
        if device.is_bluetooth() {
            format!(
                "SUBSYSTEMS==\"input\", KERNELS==\"*{}:{}*\"",
                device.vendor_id.to_uppercase(),
                device.product_id.to_uppercase()
            )
        } else {
            format!(
                "SUBSYSTEMS==\"input\", ATTRS{{idVendor}}==\"{}\", ATTRS{{idProduct}}==\"{}\"",
                device.vendor_id, device.product_id
            )
        }
    } else {
        return Err(tr!(
            "No se pudo obtener el nombre del dispositivo ni su VID/PID; no se puede generar una regla de permiso fiable."
        ));
    };
    Ok(format!(
        "ACTION!=\"remove\", {matching}, ENV{{ID_INPUT_JOYSTICK}}=\"1\", MODE=\"0660\", TAG+=\"uaccess\""
    ))
}

fn allow_hidraw_line(device: &Joystick) -> Option<String> {
    if device.vendor_id.is_empty() || device.product_id.is_empty() {
        return None;
    }
    if device.is_usb() || device.bus.is_empty() {
        return Some(format!(
            "ACTION!=\"remove\", SUBSYSTEM==\"hidraw\", ATTRS{{idVendor}}==\"{}\", ATTRS{{idProduct}}==\"{}\", MODE=\"0660\", TAG+=\"uaccess\"",
            device.vendor_id, device.product_id
        ));
    }
    Some(format!(
        "ACTION!=\"remove\", KERNEL==\"hidraw*\", SUBSYSTEM==\"hidraw\", KERNELS==\"*{}:{}*\", MODE=\"0660\", TAG+=\"uaccess\"",
        device.vendor_id.to_uppercase(),
        device.product_id.to_uppercase()
    ))
}

/// Construye la regla udev de habilitación para `device`.
pub fn build_rule(device: &Joystick, _action: RuleAction) -> Result<RuleSpec, String> {
    require_ids(device)?;
    let mut lines = header(device);

    let mut body: Vec<String> = Vec::new();
    if (device.is_usb() || device.bus.is_empty())
        && !device.vendor_id.is_empty()
        && !device.product_id.is_empty()
    {
        body.push(allow_usb_line(device));
    }
    body.push(allow_input_line(device)?);
    if let Some(hidraw) = allow_hidraw_line(device) {
        body.push(hidraw);
    }
    lines.extend(body);

    Ok(RuleSpec {
        filename: rule_filename(device, RuleAction::Allow),
        content: format!("{}\n", lines.join("\n")),
        action: RuleAction::Allow,
        title: rule_title(device, RuleAction::Allow),
        trigger: "change".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::make_joystick;

    #[test]
    fn slugify_matches_python() {
        assert_eq!(slugify("Xbox 360 Controller", 42), "xbox-360-controller");
        assert_eq!(slugify("  ¡Hola, Mundo!  ", 42), "hola-mundo");
        assert_eq!(slugify("", 42), "gamepad");
        assert_eq!(
            slugify("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 10),
            "aaaaaaaaaa"
        );
        assert_eq!(slugify("a-------------------------b", 42), "a-b");
    }

    #[test]
    fn builds_usb_rule() {
        let mut device = make_joystick("k", "Pad", "045e", "0b13", "usb");
        device.input_names = vec!["Microsoft X-Box pad".to_string()];
        let spec = build_rule(&device, RuleAction::Allow).expect("regla");
        assert_eq!(
            spec.filename,
            "10-udev-rule-generator-gamepad-045e-0b13-pad.rules"
        );
        assert!(spec
            .content
            .contains("# Generado por udev-rule-generator 1.19.0\n"));
        assert!(spec.content.contains("# Dispositivo: Pad\n"));
        assert!(spec.content.contains("SUBSYSTEM==\"usb\""));
        assert!(spec
            .content
            .contains("ATTRS{name}==\"Microsoft X-Box pad\""));
        assert!(spec.content.contains("SUBSYSTEM==\"hidraw\""));
        assert!(spec.content.ends_with('\n'));
    }

    #[test]
    fn bluetooth_rule_uses_kernels() {
        let mut device = make_joystick("k", "Pad", "054c", "09cc", "bluetooth");
        device.input_names = vec![];
        let spec = build_rule(&device, RuleAction::Allow).expect("regla");
        assert!(spec.content.contains("KERNELS==\"*054C:09CC*\""));
    }

    #[test]
    fn rejects_quotes_in_name() {
        let mut device = make_joystick("k", "Pa\"d", "045e", "0b13", "usb");
        device.input_names = vec!["Pa\"d".to_string()];
        assert!(build_rule(&device, RuleAction::Allow).is_err());
    }

    #[test]
    fn validates_filenames() {
        assert!(
            validate_rule_filename("10-udev-rule-generator-gamepad-045e-0b13-pad.rules").is_ok()
        );
        for name in [
            "",
            "../x.rules",
            "/etc/x.rules",
            ".hidden.rules",
            "1-x.rules",
            "10-x.txt",
            "10-ñ.rules",
        ] {
            assert!(validate_rule_filename(name).is_err(), "{name}");
        }
    }
}
