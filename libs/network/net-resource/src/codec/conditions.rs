//! JSON condition array encoding and decoding for link statuses.

use reconcile_core::bounded::InsertError;
use reconcile_core::condition::Set;
use reconcile_core::definition::ValidationErrors;
use serde_json::{Map, Value};

use super::{condition, failure, owned_failure};

pub(super) fn decode(object: &Map<String, Value>, errors: &mut ValidationErrors) -> Set {
    let mut set = Set::default();
    let Some(value) = object.get("conditions") else {
        return set;
    };
    let Some(items) = value.as_array() else {
        errors.push(failure("conditions", "expected an array"));
        return set;
    };
    for (index, item) in items.iter().enumerate() {
        let Some(decoded) = condition::decode(item, index, errors) else {
            continue;
        };
        match set.insert(decoded) {
            Ok(()) => {}
            Err(InsertError::Duplicate) => {
                errors.push(owned_failure(
                    format!("conditions[{index}].type"),
                    "duplicate condition type",
                ));
            }
            Err(InsertError::Full) => {
                errors.push(failure("conditions", "too many conditions"));
            }
        }
    }

    set
}

pub(super) fn encode(set: &Set) -> Vec<Value> {
    set.iter().map(condition::encode).collect()
}
