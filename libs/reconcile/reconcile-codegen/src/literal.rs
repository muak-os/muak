//! Rust literal rendering for generated code.

/// Renders a Rust string literal with escapes.
pub(crate) fn string(value: &str) -> String {
    let mut rendered = String::with_capacity(value.len().saturating_add(2));
    rendered.push('"');
    for character in value.chars() {
        match character {
            '\\' => rendered.push_str("\\\\"),
            '"' => rendered.push_str("\\\""),
            '\'' => rendered.push('\''),
            other => rendered.extend(other.escape_default()),
        }
    }
    rendered.push('"');

    rendered
}

/// Renders a Rust integer literal.
pub(crate) fn integer(value: i64) -> String {
    if value == i64::MIN {
        String::from("i64::MIN")
    } else {
        value.to_string()
    }
}

/// Renders a Rust float literal.
pub(crate) fn float(value: f64) -> String {
    let text = format!("{value:?}");
    if text.contains(['.', 'e', 'E']) {
        text
    } else {
        format!("{text}.0")
    }
}

#[cfg(test)]
mod tests {
    use super::{float, integer, string};

    #[test]
    fn escapes_strings_and_formats_numbers() {
        // ARRANGE
        let text = "a\"b\\c\n\t";

        // ACT
        let escaped = string(text);
        let signed = integer(-7);
        let minimum = integer(i64::MIN);
        let fractional = float(1.5);

        // ASSERT
        assert_eq!(escaped, "\"a\\\"b\\\\c\\n\\t\"");
        assert_eq!(signed, "-7");
        assert_eq!(minimum, "i64::MIN");
        assert_eq!(fractional, "1.5");
        assert_eq!(float(1.0), "1.0");
    }
}
