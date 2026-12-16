//! Unknown-field rejection for TOML spec tables.

use reconcile_core::definition::{ValidationError, ValidationErrors};
use reconcile_core::text::{FieldPath, Reason};

/// Appends one `unknown field` failure for every TOML key outside `known`.
pub fn reject_unknown_toml(table: &toml::Table, known: &[&str], errors: &mut ValidationErrors) {
    for key in table.keys() {
        if !known.contains(&key.as_str()) {
            reject(key, errors);
        }
    }
}

fn reject(key: &str, errors: &mut ValidationErrors) {
    errors.push(ValidationError::new(
        FieldPath::owned(key),
        Reason::new("unknown field"),
    ));
}
