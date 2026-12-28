//! Validaciones y búsquedas de texto sustituyendo expresiones regulares.

pub fn is_lower_hex4(value: &str) -> bool {
    value.len() == 4
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn is_hex_digit(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte) || (b'A'..=b'F').contains(&byte)
}

/// `^[0-9]+-[0-9.]+$`
pub fn is_usb_sysname(value: &str) -> bool {
    let Some((bus, rest)) = value.split_once('-') else {
        return false;
    };
    !bus.is_empty()
        && bus.bytes().all(|byte| byte.is_ascii_digit())
        && !rest.is_empty()
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
}

/// `^[0-9]+-[0-9.]+:[0-9]+\.[0-9]+$`
pub fn is_usb_interface(value: &str) -> bool {
    let Some((parent, interface)) = value.split_once(':') else {
        return false;
    };
    is_usb_sysname(parent) && is_dotted_number(interface)
}

fn is_dotted_number(value: &str) -> bool {
    let Some((left, right)) = value.split_once('.') else {
        return false;
    };
    !left.is_empty()
        && !right.is_empty()
        && left.bytes().all(|byte| byte.is_ascii_digit())
        && right.bytes().all(|byte| byte.is_ascii_digit())
}

/// Busca `(?:^|/)([0-9]+-[0-9.]+):[0-9]+\.[0-9]+(?:/|$)` y devuelve el
/// primer grupo.
pub fn usb_parent_from_path(path: &str) -> Option<String> {
    for segment in path.split('/') {
        if let Some((parent, interface)) = segment.split_once(':')
            && is_usb_sysname(parent)
            && is_dotted_number(interface)
        {
            return Some(parent.to_string());
        }
    }
    None
}

/// `(?:^|/)([0-9]+-[0-9.]+:[0-9]+\.[0-9]+)(?:/|$)`
pub fn usb_interface_from_path(path: &str) -> Option<String> {
    for segment in path.split('/') {
        if is_usb_interface(segment) {
            return Some(segment.to_string());
        }
    }
    None
}

/// `^[A-Za-z0-9_-]+$`
pub fn is_driver_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// `^js([0-9]+)$`
pub fn js_node_number(base: &str) -> Option<usize> {
    let rest = base.strip_prefix("js")?;
    if rest.is_empty() || !rest.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

/// Quita el prefijo `^\d+-` de un nombre.
pub fn strip_priority_prefix(name: &str) -> &str {
    let bytes = name.as_bytes();
    let digits = bytes.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits > 0 && bytes.get(digits) == Some(&b'-') {
        &name[digits + 1..]
    } else {
        name
    }
}

/// Detecta `(?:^|,\s*)(?:RUN(?:\{[^}]*\})?|PROGRAM|IMPORT(?:\{[^}]*\})?)\s*\+?=`.
pub fn has_executable_directive(line: &str) -> bool {
    let bytes = line.as_bytes();
    let keyword_at = |cursor: usize| -> bool {
        for keyword in ["RUN", "PROGRAM", "IMPORT"] {
            if !line[cursor..].starts_with(keyword) {
                continue;
            }
            let mut next = cursor + keyword.len();
            if keyword != "PROGRAM" && bytes.get(next) == Some(&b'{') {
                match line[next + 1..].find('}') {
                    Some(end) => next += 1 + end + 1,
                    None => continue,
                }
            }
            while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                next += 1;
            }
            if bytes.get(next) == Some(&b'+') {
                next += 1;
            }
            if bytes.get(next) == Some(&b'=') {
                return true;
            }
        }
        false
    };
    for position in 0..bytes.len() {
        if position == 0 && keyword_at(0) {
            return true;
        }
        if bytes[position] == b',' {
            let mut cursor = position + 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if keyword_at(cursor) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_executable_udev_directives() {
        for line in [
            "RUN+=\"/bin/sh\"",
            ",RUN+=\"x\"",
            ", RUN{program}+=\"x\"",
            "ACTION!=\"remove\", IMPORT{db}=\"x\"",
            "PROGRAM=\"x\"",
            "IMPORT=\"x\"",
            "IMPORT{program}=\"x\"",
        ] {
            assert!(has_executable_directive(line), "{line}");
        }
        for line in [
            "# RUN+=\"x\"",
            "ACTION!=\"remove\", TAG+=\"uaccess\"",
            "RUNNING=\"x\"",
            "PROGRAM{foo}=\"x\"",
            "IMPORTS=\"x\", KERNEL==\"y\"",
        ] {
            assert!(!has_executable_directive(line), "{line}");
        }
    }

    #[test]
    fn validates_paths_and_names() {
        assert!(is_usb_sysname("1-1.2"));
        assert!(is_usb_interface("1-1.2:1.0"));
        assert_eq!(
            usb_parent_from_path("/devices/usb1/1-1.2/1-1.2:1.0/input").as_deref(),
            Some("1-1.2")
        );
        assert_eq!(
            usb_interface_from_path("/devices/usb1/1-1.2/1-1.2:1.0").as_deref(),
            Some("1-1.2:1.0")
        );
        assert_eq!(js_node_number("js12"), Some(12));
        assert_eq!(js_node_number("event12"), None);
        assert_eq!(strip_priority_prefix("71-steam.rules"), "steam.rules");
    }
}
