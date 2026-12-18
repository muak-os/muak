//! Schema path helpers for codegen failures.

/// Joins a schema path and segment with a dot.
pub(crate) fn join(base: &str, segment: &str) -> String {
    if base.is_empty() {
        String::from(segment)
    } else {
        format!("{base}.{segment}")
    }
}

/// Builds a property schema path.
pub(crate) fn property(base: &str, name: &str) -> String {
    join(base, &format!("properties.{name}"))
}

/// Builds an array item schema path.
pub(crate) fn items(base: &str) -> String {
    join(base, "items")
}

/// Builds an array index path.
pub(crate) fn index(base: &str, index: usize) -> String {
    if base.is_empty() {
        format!("[{index}]")
    } else {
        format!("{base}[{index}]")
    }
}

/// Builds an enum value schema path.
pub(crate) fn enum_value(base: &str, index: usize) -> String {
    join(base, &format!("enum[{index}]"))
}
