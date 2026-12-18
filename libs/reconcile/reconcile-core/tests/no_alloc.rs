//! Proves valid schema validation and column path evaluation are allocation free.

use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::alloc::System;
use std::sync::Mutex;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static GLOBAL: Counting = Counting;

struct Counting;

// SAFETY: every method forwards to the system allocator with the same layout it received, and the
// counter update is an atomic that cannot allocate or unwind.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the layout is passed through unchanged to the system allocator, which honours the
        // same contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from this allocator, which forwards them unchanged to
        // the system allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[cfg(test)]
mod tests {
    use reconcile_core::columns::PrintPath;
    use reconcile_core::definition::Definition;
    use reconcile_core::failure::ValidationErrors;
    use reconcile_core::schema::Schema;
    use serde_json::{Value, json};

    use super::*;

    static LOCK: Mutex<()> = Mutex::new(());

    fn name_schema_value() -> Value {
        json!({
            "type": "string",
            "minLength": 1,
            "maxLength": 15,
            "forbiddenCharacters": "/:",
            "forbidWhitespace": true,
            "not": {"enum": [".", ".."]}
        })
    }

    fn valid_schema() -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["type", "value"],
            "properties": {
                "type": {"type": "string", "enum": ["dummy"]},
                "value": name_schema_value(),
                "entries": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["name"],
                        "properties": {
                            "name": {"type": "string"},
                            "enabled": {"type": "boolean"},
                            "count": {"type": "integer"},
                            "ratio": {"type": "number"}
                        }
                    }
                },
                "mtu": {"type": "integer", "minimum": 576, "maximum": 0xFFFF},
                "ratio": {"type": "number", "minimum": 0, "maximum": 2.5},
                "mode": {"type": "number", "enum": [1.0], "const": 1},
                "enabled": {"type": "boolean"},
                "conditions": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "type": {"type": "string", "minLength": 1},
                            "status": {"type": "string"}
                        }
                    }
                }
            }
        })
    }

    fn valid_value() -> Value {
        json!({
            "type": "dummy",
            "value": "link0",
            "mtu": 1500,
            "ratio": 1.5,
            "mode": 1.0,
            "enabled": true,
            "entries": [
                {
                    "name": "first",
                    "enabled": true,
                    "count": 2,
                    "ratio": 1.5
                },
                {
                    "name": "second",
                    "enabled": false,
                    "count": 3,
                    "ratio": 2.5
                }
            ],
            "conditions": [{"type": "Ready", "status": "True"}]
        })
    }

    #[test]
    fn valid_validation_and_column_evaluation_do_not_allocate() {
        // ARRANGE
        let _guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let schema = Schema::parse(&valid_schema()).unwrap();
        let value = valid_value();
        let dotted = PrintPath::parse("value").unwrap();
        let selector = PrintPath::parse("conditions[type=Ready].status").unwrap();
        let bool_selector = PrintPath::parse("entries[enabled=true].name").unwrap();
        let false_selector = PrintPath::parse("entries[enabled=false].name").unwrap();
        let integer_selector = PrintPath::parse("entries[count=2].name").unwrap();
        let cross_integer_selector = PrintPath::parse("entries[count=2.0].name").unwrap();
        let unsigned_selector = PrintPath::parse("entries[count=3].name").unwrap();
        let float_selector = PrintPath::parse("entries[ratio=1.5].name").unwrap();
        let missing_path = PrintPath::parse("status.missing").unwrap();
        let expected_dotted = json!("link0");
        let expected_selector = json!("True");
        let expected_first = json!("first");
        let expected_second = json!("second");
        let mut errors = ValidationErrors::new();
        let probe = vec![0_u8; 1];
        drop(probe);
        assert!(ALLOCATIONS.load(Ordering::SeqCst) > 0);
        ALLOCATIONS.store(0, Ordering::SeqCst);

        // ACT
        schema.validate(&value, &mut errors);
        let dotted_value = dotted.evaluate(&value);
        let selector_value = selector.evaluate(&value);
        let bool_value = bool_selector.evaluate(&value);
        let false_value = false_selector.evaluate(&value);
        let integer_value = integer_selector.evaluate(&value);
        let cross_integer_value = cross_integer_selector.evaluate(&value);
        let unsigned_value = unsigned_selector.evaluate(&value);
        let float_value = float_selector.evaluate(&value);
        let missing_value = missing_path.evaluate(&value);

        // ASSERT
        assert!(errors.is_empty());
        assert_eq!(dotted_value, &expected_dotted);
        assert_eq!(selector_value, &expected_selector);
        assert_eq!(bool_value, &expected_first);
        assert_eq!(false_value, &expected_second);
        assert_eq!(integer_value, &expected_first);
        assert_eq!(cross_integer_value, &expected_first);
        assert_eq!(unsigned_value, &expected_second);
        assert_eq!(float_value, &expected_first);
        assert!(missing_value.is_null());
        assert_eq!(ALLOCATIONS.load(Ordering::SeqCst), 0);
    }

    fn valid_definition() -> Definition {
        let document = json!({
            "api_version": "muak.dev/v1",
            "definition": [{
                "api_version": "network.muak.dev/v1alpha1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "name_schema": name_schema_value(),
                "spec_schema": {"type": "object"}
            }]
        });

        Definition::parse_document(&document).unwrap().remove(0)
    }

    #[test]
    fn valid_name_validation_does_not_allocate() {
        // ARRANGE
        let _guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let definition = valid_definition();
        let probe = vec![0_u8; 1];
        drop(probe);
        assert!(ALLOCATIONS.load(Ordering::SeqCst) > 0);
        ALLOCATIONS.store(0, Ordering::SeqCst);

        // ACT
        let result = definition.validate_name("link0");

        // ASSERT
        result.unwrap();
        assert_eq!(ALLOCATIONS.load(Ordering::SeqCst), 0);
    }
}
