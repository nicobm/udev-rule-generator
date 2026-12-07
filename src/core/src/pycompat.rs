//! Detalles de compatibilidad con Python que usan los datos persistidos.

use serde_json::Value;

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
    let seconds = unsafe { libc::time(std::ptr::null_mut()) };
    let mut time = libc::tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    let result = unsafe { libc::gmtime_r(&seconds, &mut time) };
    if result.is_null() {
        return "1970-01-01T00:00:00+00:00".to_string();
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        time.tm_year + 1900,
        time.tm_mon + 1,
        time.tm_mday,
        time.tm_hour,
        time.tm_min,
        time.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn python_strings() {
        assert_eq!(py_str(&json!("hola")), "hola");
        assert_eq!(py_str(&json!(12)), "12");
        assert_eq!(py_str(&json!(true)), "True");
        assert_eq!(py_str(&Value::Null), "None");
        assert_eq!(py_repr(&json!("a'b")), "\"a'b\"");
        assert!(py_truthy(&json!([1])));
        assert!(!py_truthy(&json!("")));
    }

    #[test]
    fn iso_timestamp_shape() {
        let text = now_iso();
        assert_eq!(text.len(), 25);
        assert!(text.ends_with("+00:00"));
    }
}
