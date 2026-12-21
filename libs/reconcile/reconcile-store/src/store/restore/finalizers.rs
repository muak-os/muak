//! Finalizer list structural validation for snapshot entries.

use alloc::collections::BTreeSet;

use serde_json::{Map, Value};

use super::invalid;
use crate::failure::StoreError;
use crate::types::MAX_FINALIZERS;

pub(super) fn parse(object: &Map<String, Value>, context: &str) -> Result<Vec<String>, StoreError> {
    let value = object
        .get("finalizers")
        .ok_or_else(|| invalid(context, "missing field `finalizers`"))?;
    let items = value
        .as_array()
        .ok_or_else(|| invalid(context, "field `finalizers` must be an array"))?;
    if items.len() > MAX_FINALIZERS {
        return Err(invalid(
            context,
            format!("field `finalizers` has more than {MAX_FINALIZERS} entries"),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut result = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let text = item.as_str().ok_or_else(|| {
            invalid(
                context,
                format!("field `finalizers[{index}]` must be a string"),
            )
        })?;
        if text.is_empty() {
            return Err(invalid(
                context,
                format!("field `finalizers[{index}]` must be non-empty"),
            ));
        }
        if !seen.insert(text) {
            return Err(invalid(
                context,
                format!("field `finalizers[{index}]` is a duplicate"),
            ));
        }
        result.push(String::from(text));
    }

    Ok(result)
}
