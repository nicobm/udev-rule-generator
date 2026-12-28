//! JSON mínimo y ordenado, sin dependencias externas.
//!
//! Lee y escribe el mismo subconjunto que usa la aplicación: objetos con
//! orden de inserción, listas, cadenas, enteros, decimales, booleanos y nulo.
//! La salida con sangría coincide con `json.dumps(..., indent=2)` de Python y
//! con `serde_json::to_string_pretty`.

use std::fmt;

use crate::ordered::OrderedMap;

/// Mapa JSON que conserva el orden de inserción.
pub type Map = OrderedMap<String, Value>;

#[derive(Debug, Clone, PartialEq)]
pub enum Number {
    Int(i64),
    UInt(u64),
    Float(f64),
}

impl Number {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Number::Int(value) => Some(*value),
            Number::UInt(value) => i64::try_from(*value).ok(),
            Number::Float(_) => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Number::Int(value) => Some(*value as f64),
            Number::UInt(value) => Some(*value as f64),
            Number::Float(value) => Some(*value),
        }
    }

    fn write(&self, out: &mut String) {
        match self {
            Number::Int(value) => out.push_str(&value.to_string()),
            Number::UInt(value) => out.push_str(&value.to_string()),
            Number::Float(value) => {
                if value.is_finite() {
                    let mut text = format!("{value}");
                    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
                        text.push_str(".0");
                    }
                    out.push_str(&text);
                } else {
                    out.push_str("null");
                }
            }
        }
    }
}

impl fmt::Display for Number {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Number::Int(value) => write!(formatter, "{value}"),
            Number::UInt(value) => write!(formatter, "{value}"),
            Number::Float(value) => {
                if value.is_finite() {
                    let mut text = format!("{value}");
                    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
                        text.push_str(".0");
                    }
                    formatter.write_str(&text)
                } else {
                    formatter.write_str("null")
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Value>),
    Object(Map),
}

impl Value {
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(number) => number.as_i64(),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(number) => number.as_f64(),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object().and_then(|map| map.get(key))
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Value::Number(Number::Int(i64::from(value)))
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Number(Number::Int(value))
    }
}

impl From<u64> for Value {
    fn from(value: u64) -> Self {
        Value::Number(Number::UInt(value))
    }
}

impl From<usize> for Value {
    fn from(value: usize) -> Self {
        Value::Number(Number::UInt(value as u64))
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Number(Number::Float(value))
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(value.to_string())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(value)
    }
}

impl From<Vec<String>> for Value {
    fn from(value: Vec<String>) -> Self {
        Value::Array(value.into_iter().map(Value::String).collect())
    }
}

/// Analiza un documento JSON completo.
pub fn from_str(text: &str) -> Result<Value, String> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        index: 0,
    };
    parser.skip_whitespace();
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.index != parser.bytes.len() {
        return Err("datos extraños al final del JSON".to_string());
    }
    Ok(value)
}

/// Serializa con sangría de dos espacios y sin escapar Unicode.
pub fn to_string_pretty(value: &Value) -> Result<String, String> {
    let mut out = String::new();
    write_value(value, 0, &mut out);
    Ok(out)
}

/// Escapa una cadena como literal JSON (útil para generar código Rust).
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    write_string(text, &mut out);
    out
}

fn write_value(value: &Value, indent: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => number.write(out),
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                push_indent(indent + 2, out);
                write_value(item, indent + 2, out);
                if index + 1 != items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(indent, out);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            let len = map.len();
            for (index, (key, item)) in map.iter().enumerate() {
                push_indent(indent + 2, out);
                write_string(key, out);
                out.push_str(": ");
                write_value(item, indent + 2, out);
                if index + 1 != len {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(indent, out);
            out.push('}');
        }
    }
}

fn push_indent(spaces: usize, out: &mut String) {
    for _ in 0..spaces {
        out.push(' ');
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if (character as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.index).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.index += 1;
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        if self.peek() == Some(expected) {
            self.index += 1;
            Ok(())
        } else {
            Err(format!("se esperaba '{}'", expected as char))
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 128 {
            return Err("JSON demasiado anidado".to_string());
        }
        self.skip_whitespace();
        match self.peek() {
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(Value::Null)
            }
            Some(b't') => {
                self.literal(b"true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(Value::Bool(false))
            }
            Some(b'"') => Ok(Value::String(self.parse_string()?)),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(_) => Err("valor JSON no válido".to_string()),
            None => Err("fin inesperado del JSON".to_string()),
        }
    }

    fn literal(&mut self, text: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.index..self.index + text.len()) == Some(text) {
            self.index += text.len();
            Ok(())
        } else {
            Err("literal JSON no válido".to_string())
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut raw = Vec::new();
        loop {
            let byte = self.peek().ok_or("cadena sin cerrar")?;
            self.index += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = self.peek().ok_or("escape sin cerrar")?;
                    self.index += 1;
                    match escape {
                        b'"' => raw.push(b'"'),
                        b'\\' => raw.push(b'\\'),
                        b'/' => raw.push(b'/'),
                        b'b' => raw.push(0x08),
                        b'f' => raw.push(0x0c),
                        b'n' => raw.push(b'\n'),
                        b'r' => raw.push(b'\r'),
                        b't' => raw.push(b'\t'),
                        b'u' => {
                            let unit = self.parse_hex4()?;
                            let character = if (0xD800..=0xDBFF).contains(&unit) {
                                if self.bytes.get(self.index..self.index + 2) != Some(b"\\u") {
                                    return Err("par sustituto incompleto".to_string());
                                }
                                self.index += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("par sustituto no válido".to_string());
                                }
                                let code = 0x10000
                                    + ((u32::from(unit) - 0xD800) << 10)
                                    + (u32::from(low) - 0xDC00);
                                char::from_u32(code).ok_or("código Unicode no válido")?
                            } else if (0xDC00..=0xDFFF).contains(&unit) {
                                return Err("par sustituto no válido".to_string());
                            } else {
                                char::from_u32(u32::from(unit))
                                    .ok_or("código Unicode no válido")?
                            };
                            let mut buffer = [0u8; 4];
                            raw.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                        }
                        _ => return Err("escape JSON no válido".to_string()),
                    }
                }
                0..=0x1f => return Err("carácter de control sin escapar".to_string()),
                other => raw.push(other),
            }
        }
        String::from_utf8(raw).map_err(|_| "cadena UTF-8 no válida".to_string())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let bytes = self
            .bytes
            .get(self.index..self.index + 4)
            .ok_or("escape \\u incompleto")?;
        let text = std::str::from_utf8(bytes).map_err(|_| "escape \\u no válido".to_string())?;
        let value = u16::from_str_radix(text, 16).map_err(|_| "escape \\u no válido".to_string())?;
        self.index += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.index;
        if self.peek() == Some(b'-') {
            self.index += 1;
        }
        match self.peek() {
            Some(b'0') => self.index += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.index += 1;
                }
            }
            _ => return Err("número JSON no válido".to_string()),
        }
        let mut float = false;
        if self.peek() == Some(b'.') {
            float = true;
            self.index += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("número JSON no válido".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.index += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            float = true;
            self.index += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.index += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("número JSON no válido".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.index += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.index])
            .map_err(|_| "número JSON no válido".to_string())?;
        if float {
            let value = text
                .parse::<f64>()
                .map_err(|_| "número JSON no válido".to_string())?;
            Ok(Value::Number(Number::Float(value)))
        } else if text.starts_with('-') {
            let value = text
                .parse::<i64>()
                .map_err(|_| "número JSON no válido".to_string())?;
            Ok(Value::Number(Number::Int(value)))
        } else if let Ok(value) = text.parse::<i64>() {
            Ok(Value::Number(Number::Int(value)))
        } else {
            let value = text
                .parse::<u64>()
                .map_err(|_| "número JSON no válido".to_string())?;
            Ok(Value::Number(Number::UInt(value)))
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.expect(b'[')?;
        self.skip_whitespace();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.index += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.index += 1;
                }
                Some(b']') => {
                    self.index += 1;
                    break;
                }
                _ => return Err("lista JSON mal formada".to_string()),
            }
        }
        Ok(Value::Array(items))
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.expect(b'{')?;
        self.skip_whitespace();
        let mut map = Map::new();
        if self.peek() == Some(b'}') {
            self.index += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_whitespace();
            let key = self.parse_string()?;
            self.skip_whitespace();
            self.expect(b':')?;
            let value = self.parse_value(depth)?;
            map.insert(key, value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.index += 1;
                }
                Some(b'}') => {
                    self.index += 1;
                    break;
                }
                _ => return Err("objeto JSON mal formado".to_string()),
            }
        }
        Ok(Value::Object(map))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_ordered_json() {
        let mut map = Map::new();
        map.insert("b".into(), Value::from(1));
        map.insert("a".into(), Value::from("hola ñ"));
        map.insert(
            "lista".into(),
            Value::Array(vec![Value::from(true), Value::Null]),
        );
        let value = Value::Object(map);
        let text = to_string_pretty(&value).unwrap();
        assert!(text.starts_with("{\n  \"b\": 1,\n  \"a\": \"hola ñ\","));
        assert_eq!(from_str(&text).unwrap(), value);
    }

    #[test]
    fn parses_escapes_and_surrogates() {
        let value = from_str(r#"{"x":"a\n\u00f1\ud83c\udfae"}"#).unwrap();
        assert_eq!(value.get("x").unwrap().as_str().unwrap(), "a\nñ🎮");
        assert!(from_str("{").is_err());
        assert!(from_str("{} x").is_err());
    }
}
