//! Field-level diffing of two system config documents.

use super::decode;
use crate::error::Result;

pub(super) fn changes(before: &str, after: &str) -> Result<Vec<(String, String, String)>> {
    let before = toml::Value::try_from(decode(before)?)?;
    let after = toml::Value::try_from(decode(after)?)?;
    let mut changes = Vec::new();
    diff_values(&mut changes, "", &before, &after);

    Ok(changes)
}

fn join_path(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

fn diff_values(
    changes: &mut Vec<(String, String, String)>,
    prefix: &str,
    before: &toml::Value,
    after: &toml::Value,
) {
    match (before.as_table(), after.as_table()) {
        (Some(before_table), Some(after_table)) => {
            for (key, before_value) in before_table {
                let path = join_path(prefix, key.as_str());
                match after_table.get(key.as_str()) {
                    Some(after_value) => diff_values(changes, &path, before_value, after_value),
                    None => changes.push((path, before_value.to_string(), String::new())),
                }
            }
            for (key, after_value) in after_table
                .iter()
                .filter(|entry| !before_table.contains_key(entry.0.as_str()))
            {
                changes.push((
                    join_path(prefix, key),
                    String::new(),
                    after_value.to_string(),
                ));
            }
        }
        _ => {
            if before != after {
                changes.push((prefix.to_owned(), before.to_string(), after.to_string()));
            }
        }
    }
}
