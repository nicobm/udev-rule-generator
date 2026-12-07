//! Detección de idioma y traducciones español/inglés.
//!
//! Port de `core/i18n.py`.  La app está escrita en español: si el locale del
//! sistema es `en_US`/`en_GB` se muestra en inglés; cualquier variante de
//! español se queda en español y el resto de los idiomas usa inglés.

use std::env;
use std::fmt::Write as _;
use std::sync::RwLock;

mod data {
    include!("i18n_data.rs");
}

/// Idioma actual de la interfaz.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    Es,
    En,
}

static LANGUAGE: RwLock<Option<Language>> = RwLock::new(None);

fn system_locale() -> String {
    for variable in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(value) = env::var(variable) {
            let value = value.trim();
            if !value.is_empty() {
                return value.to_string();
            }
        }
    }
    String::new()
}

/// Detecta el idioma de la interfaz a partir de un locale.
pub fn detect_language(locale: Option<&str>) -> Language {
    let value = match locale {
        Some(value) => value.to_string(),
        None => system_locale(),
    };
    let value = value.trim();
    if value.is_empty() {
        return Language::En;
    }
    let base = value.split('.').next().unwrap_or("");
    for candidate in base.split(':') {
        let candidate = candidate.trim().to_lowercase();
        if candidate.is_empty() {
            continue;
        }
        let normalized = candidate.replace('-', "_");
        if normalized == "en_us" || normalized == "en_gb" {
            return Language::En;
        }
        if normalized == "es" || normalized.starts_with("es_") {
            return Language::Es;
        }
    }
    Language::En
}

/// Idioma activo (se detecta la primera vez que se consulta).
pub fn language() -> Language {
    if let Ok(language) = LANGUAGE.read() {
        if let Some(language) = *language {
            return language;
        }
    }
    let detected = detect_language(None);
    if let Ok(mut language) = LANGUAGE.write() {
        *language = Some(detected);
    }
    detected
}

/// Fija el idioma (usado por los tests y por la GUI al arrancar).
pub fn set_language(language: Language) {
    if let Ok(mut current) = LANGUAGE.write() {
        *current = Some(language);
    }
}

pub fn is_english() -> bool {
    language() == Language::En
}

/// Argumento de una traducción con formato.
#[derive(Clone, Debug)]
pub enum Arg<'a> {
    Text(std::borrow::Cow<'a, str>),
    Int(i64),
    Float(f64),
}

impl<'a> From<&'a str> for Arg<'a> {
    fn from(value: &'a str) -> Self {
        Arg::Text(value.into())
    }
}

impl<'a> From<&'a String> for Arg<'a> {
    fn from(value: &'a String) -> Self {
        Arg::Text(value.as_str().into())
    }
}

impl From<String> for Arg<'static> {
    fn from(value: String) -> Self {
        Arg::Text(value.into())
    }
}

macro_rules! int_arg {
    ($($ty:ty),* $(,)?) => {
        $(
            impl From<$ty> for Arg<'static> {
                fn from(value: $ty) -> Self {
                    Arg::Int(value as i64)
                }
            }
        )*
    };
}

int_arg!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl From<f64> for Arg<'static> {
    fn from(value: f64) -> Self {
        Arg::Float(value)
    }
}

impl From<f32> for Arg<'static> {
    fn from(value: f32) -> Self {
        Arg::Float(value as f64)
    }
}

impl From<bool> for Arg<'static> {
    fn from(value: bool) -> Self {
        Arg::Text(if value { "True" } else { "False" }.into())
    }
}

/// `repr()` de Python para una cadena.
pub fn python_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(value.len() + 2);
    out.push(quote);
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `format(value, "g")` de Python: seis cifras significativas sin ceros.
pub fn format_general(value: f64) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "nan".to_string()
        } else if value > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let exponent = value.abs().log10().floor() as i32;
    let mut out = if !(-4..6).contains(&exponent) {
        let formatted = format!("{:.5e}", value);
        // Python: 1e+06, 1.5e-07 (exponente con dos dígitos como mínimo).
        let (mantissa, exp) = formatted.split_once('e').unwrap_or((&formatted, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exp: i32 = exp.parse().unwrap_or(0);
        format!(
            "{mantissa}e{}{:02}",
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        )
    } else {
        let decimals = (5 - exponent).max(0) as usize;
        let mut text = format!("{value:.decimals$}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        text
    };
    if out == "-0" {
        out = "-0".to_string();
    }
    out
}

fn format_arg(arg: &Arg<'_>, spec: Option<&str>, repr: bool) -> String {
    if repr {
        return match arg {
            Arg::Text(text) => python_repr(text),
            Arg::Int(value) => value.to_string(),
            Arg::Float(value) => format_python_float(*value),
        };
    }
    match arg {
        Arg::Text(text) => text.to_string(),
        Arg::Int(value) => match spec {
            Some("x") => format!("{:x}", value),
            Some("X") => format!("{:X}", value),
            Some("d") | None => value.to_string(),
            Some(other) => format_python_int(*value, other),
        },
        Arg::Float(value) => match spec {
            Some("g") | None => format_general(*value),
            Some(other) => format_general_with(*value, other),
        },
    }
}

fn format_python_int(value: i64, spec: &str) -> String {
    if let Some(width) = spec.strip_prefix('0').and_then(|w| w.parse::<usize>().ok()) {
        return format!("{value:0width$}");
    }
    value.to_string()
}

fn format_general_with(value: f64, spec: &str) -> String {
    // Los únicos formatos usados por la app son `g`; cualquier otro se
    // resuelve con la representación general para no romper el mensaje.
    let _ = spec;
    format_general(value)
}

fn format_python_float(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e16 {
        format!("{value:.1}")
    } else {
        let text = format!("{value}");
        text
    }
}

/// Traduce y aplica el formato con nombre al estilo de `str.format`.
pub fn tr(text: &str, args: &[(&str, Arg<'_>)]) -> String {
    let translated = if language() == Language::En {
        match data::EN.binary_search_by(|(key, _)| key.cmp(&text)) {
            Ok(index) => data::EN[index].1,
            Err(_) => text,
        }
    } else {
        text
    };
    if args.is_empty() || !translated.contains('{') {
        return translated.to_string();
    }
    let mut out = String::with_capacity(translated.len() + 16);
    let mut rest = translated;
    let mut failed = false;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            failed = true;
            break;
        };
        let field = &after[..end];
        rest = &after[end + 1..];
        let (name, conversion, spec) = split_field(field);
        let Some((_, value)) = args.iter().find(|(key, _)| *key == name) else {
            failed = true;
            break;
        };
        out.push_str(&format_arg(value, spec, conversion == Some('r')));
    }
    if failed {
        return translated.to_string();
    }
    out.push_str(rest);
    out
}

fn split_field(field: &str) -> (&str, Option<char>, Option<&str>) {
    let (before_spec, spec) = match field.find(':') {
        Some(index) => (&field[..index], Some(&field[index + 1..])),
        None => (field, None),
    };
    let (name, conversion) = match before_spec.find('!') {
        Some(index) => {
            let mut chars = before_spec[index + 1..].chars();
            (&before_spec[..index], chars.next())
        }
        None => (before_spec, None),
    };
    (name, conversion, spec)
}

/// `tr!` sin argumentos.
#[macro_export]
macro_rules! tr {
    ($text:expr) => {
        $crate::i18n::tr($text, &[])
    };
    ($text:expr, $($key:literal => $value:expr),+ $(,)?) => {{
        let args: &[(&str, $crate::i18n::Arg<'_>)] =
            &[$(($key, $crate::i18n::Arg::from($value))),+];
        $crate::i18n::tr($text, args)
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_locales() {
        assert_eq!(detect_language(Some("en_US.UTF-8")), Language::En);
        assert_eq!(detect_language(Some("en_GB")), Language::En);
        assert_eq!(detect_language(Some("es_AR.UTF-8")), Language::Es);
        assert_eq!(detect_language(Some("es")), Language::Es);
        assert_eq!(detect_language(Some("fr_FR.UTF-8")), Language::En);
        assert_eq!(detect_language(Some("")), Language::En);
        assert_eq!(detect_language(Some("es_AR:fr_FR")), Language::Es);
    }

    #[test]
    fn repr_matches_python() {
        assert_eq!(python_repr("hola"), "'hola'");
        assert_eq!(python_repr("a'b"), "\"a'b\"");
        assert_eq!(python_repr("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(python_repr("a\nb"), "'a\\nb'");
    }

    #[test]
    fn general_format_matches_python() {
        assert_eq!(format_general(60.0), "60");
        assert_eq!(format_general(1.5), "1.5");
        assert_eq!(format_general(0.0001), "0.0001");
    }
}
