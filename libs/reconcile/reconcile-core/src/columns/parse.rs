//! Print path parser.

use alloc::string::String;
use alloc::vec::Vec;
use core::iter::Peekable;
use core::str::Chars;

use super::{PrintPath, Selector, Step};
use crate::failure::PrintPathError;

pub(super) fn parse(raw: &str) -> Result<PrintPath, PrintPathError> {
    if raw.is_empty() {
        return Err(error(raw, "path is empty"));
    }
    let mut chars = raw.chars().peekable();
    let mut steps = Vec::new();
    loop {
        let key = parse_key(raw, &mut chars)?;
        let mut selectors = Vec::new();
        while chars.peek() == Some(&'[') {
            chars.next();
            selectors.push(parse_selector(raw, &mut chars)?);
        }
        steps.push(Step { key, selectors });
        let Some(next) = chars.next() else {
            break;
        };
        if next == '.' && chars.peek().is_none() {
            return Err(error(raw, "path ends with a dot"));
        }
        if next != '.' {
            return Err(error(raw, alloc::format!("unexpected character `{next}`")));
        }
    }

    Ok(PrintPath::from_parts(raw, steps))
}

fn parse_key(raw: &str, chars: &mut Peekable<Chars<'_>>) -> Result<String, PrintPathError> {
    let mut key = String::new();
    while let Some(&character) = chars.peek() {
        if character == '.' || character == '[' {
            break;
        }
        if character == ']' || character == '=' || character.is_whitespace() {
            return Err(error(
                raw,
                alloc::format!("invalid character `{character}` in key"),
            ));
        }
        key.push(character);
        chars.next();
    }
    if key.is_empty() {
        return Err(error(raw, "empty key segment"));
    }

    Ok(key)
}

fn parse_selector(raw: &str, chars: &mut Peekable<Chars<'_>>) -> Result<Selector, PrintPathError> {
    let mut content = String::new();
    let mut closed = false;
    for character in chars.by_ref() {
        match character {
            ']' => {
                closed = true;
                break;
            }
            '[' => return Err(error(raw, "nested selector brackets are not allowed")),
            _ => content.push(character),
        }
    }
    if !closed {
        return Err(error(raw, "unclosed selector"));
    }
    if content.is_empty() {
        return Err(error(raw, "empty selector"));
    }
    if content.chars().all(|character| character.is_ascii_digit()) {
        let index = content
            .parse::<usize>()
            .map_err(|_error| error(raw, "selector index is too large"))?;
        return Ok(Selector::Index(index));
    }
    let Some((field, value)) = content.split_once('=') else {
        return Err(error(raw, "selector must be an index or field=value"));
    };
    validate_token(raw, field, "selector field", false)?;
    validate_token(raw, value, "selector value", true)?;

    Ok(Selector::Match {
        field: String::from(field),
        value: String::from(value),
    })
}

fn validate_token(
    raw: &str,
    token: &str,
    label: &str,
    allow_dot: bool,
) -> Result<(), PrintPathError> {
    if token.is_empty() {
        return Err(error(raw, alloc::format!("empty {label}")));
    }
    for character in token.chars() {
        if character.is_whitespace()
            || character == '['
            || character == ']'
            || character == '='
            || (!allow_dot && character == '.')
        {
            return Err(error(
                raw,
                alloc::format!("invalid character `{character}` in {label}"),
            ));
        }
    }

    Ok(())
}

fn error(raw: &str, message: impl Into<String>) -> PrintPathError {
    PrintPathError::new(raw, message)
}
