//! Detalles de compatibilidad con Python que usan los datos persistidos.

use crate::json::Value;

/// `str(value)` de Python para un valor JSON.
pub fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(key, value)| {
                    format!("{}: {}", crate::i18n::python_repr(key), py_repr(value))
                })
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// `repr(value)` de Python para un valor JSON.
pub fn py_repr(value: &Value) -> String {
    match value {
        Value::String(text) => crate::i18n::python_repr(text),
        other => py_str(other),
    }
}

/// `bool(value)` de Python para un valor JSON.
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().map(|value| value != 0.0).unwrap_or(true),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `datetime.now(timezone.utc).isoformat(timespec="seconds")` de Python.
pub fn now_iso() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    iso_from_unix(seconds)
}

/// Convierte segundos Unix a `YYYY-MM-DDTHH:MM:SS+00:00` (calendario gregoriano).
fn iso_from_unix(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_strings() {
        assert_eq!(py_str(&Value::from("hola")), "hola");
        assert_eq!(py_str(&Value::from(12)), "12");
        assert_eq!(py_str(&Value::from(true)), "True");
        assert_eq!(py_str(&Value::Null), "None");
        assert_eq!(py_repr(&Value::from("a'b")), "\"a'b\"");
        assert!(py_truthy(&Value::Array(vec![Value::from(1)])));
        assert!(!py_truthy(&Value::from("")));
    }

    #[test]
    fn iso_known_dates() {
        assert_eq!(iso_from_unix(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso_from_unix(1_709_210_096), "2024-02-29T12:34:56+00:00");
    }

    #[test]
    fn iso_timestamp_shape() {
        let text = now_iso();
        assert_eq!(text.len(), 25);
        assert!(text.ends_with("+00:00"));
    }
}
