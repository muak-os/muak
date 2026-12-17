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
    use reconcile_core::value::{Object, Value};

    use super::*;

    static LOCK: Mutex<()> = Mutex::new(());

    fn object(entries: &[(&str, Value)]) -> Value {
        let mut map = Object::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }

        Value::object(map)
    }

    fn string(value: &str) -> Value {
        Value::string(value)
    }

    fn name_schema_value() -> Value {
        object(&[
            ("type", string("string")),
            ("minLength", Value::unsigned(1)),
            ("maxLength", Value::unsigned(15)),
            ("forbiddenCharacters", string("/:")),
            ("forbidWhitespace", Value::boolean(true)),
            (
                "not",
                object(&[("enum", Value::Array(vec![string("."), string("..")]))]),
            ),
        ])
    }

    fn valid_schema() -> Value {
        let condition = object(&[
            ("type", string("string")),
            ("minLength", Value::unsigned(1)),
        ]);
        let condition_schema = object(&[
            ("type", string("object")),
            (
                "properties",
                object(&[
                    ("type", condition),
                    ("status", object(&[("type", string("string"))])),
                ]),
            ),
        ]);
        object(&[
            ("type", string("object")),
            ("additionalProperties", Value::boolean(false)),
            (
                "required",
                Value::Array(vec![string("type"), string("value")]),
            ),
            (
                "properties",
                object(&[
                    (
                        "type",
                        object(&[
                            ("type", string("string")),
                            ("enum", Value::Array(vec![string("dummy")])),
                        ]),
                    ),
                    ("value", name_schema_value()),
                    (
                        "entries",
                        object(&[
                            ("type", string("array")),
                            (
                                "items",
                                object(&[
                                    ("type", string("object")),
                                    ("additionalProperties", Value::boolean(false)),
                                    ("required", Value::Array(vec![string("name")])),
                                    (
                                        "properties",
                                        object(&[
                                            ("name", object(&[("type", string("string"))])),
                                            ("enabled", object(&[("type", string("boolean"))])),
                                            ("count", object(&[("type", string("integer"))])),
                                            ("ratio", object(&[("type", string("number"))])),
                                        ]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                    (
                        "mtu",
                        object(&[
                            ("type", string("integer")),
                            ("minimum", Value::signed(576)),
                            ("maximum", Value::signed(0xFFFF)),
                        ]),
                    ),
                    (
                        "ratio",
                        object(&[
                            ("type", string("number")),
                            ("minimum", Value::signed(0)),
                            ("maximum", Value::float(2.5)),
                        ]),
                    ),
                    ("enabled", object(&[("type", string("boolean"))])),
                    (
                        "conditions",
                        object(&[("type", string("array")), ("items", condition_schema)]),
                    ),
                ]),
            ),
        ])
    }

    fn valid_value() -> Value {
        object(&[
            ("type", string("dummy")),
            ("value", string("link0")),
            ("mtu", Value::signed(1500)),
            ("ratio", Value::float(1.5)),
            ("enabled", Value::boolean(true)),
            (
                "entries",
                Value::Array(vec![
                    object(&[
                        ("name", string("first")),
                        ("enabled", Value::boolean(true)),
                        ("count", Value::signed(2)),
                        ("ratio", Value::float(1.5)),
                    ]),
                    object(&[
                        ("name", string("second")),
                        ("enabled", Value::boolean(false)),
                        ("count", Value::unsigned(3)),
                        ("ratio", Value::float(2.5)),
                    ]),
                ]),
            ),
            (
                "conditions",
                Value::Array(vec![object(&[
                    ("type", string("Ready")),
                    ("status", string("True")),
                ])]),
            ),
        ])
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
        let expected_dotted = string("link0");
        let expected_selector = string("True");
        let expected_first = string("first");
        let expected_second = string("second");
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
        assert_eq!(ALLOCATIONS.load(Ordering::SeqCst), 0);
    }

    fn valid_definition() -> Definition {
        let entry = object(&[
            ("api_version", string("network.muak.dev/v1alpha1")),
            ("kind", string("Link")),
            ("plural", string("links")),
            ("singular", string("link")),
            ("name_schema", name_schema_value()),
            ("spec_schema", object(&[("type", string("object"))])),
        ]);
        let document = object(&[
            ("api_version", string("muak.dev/v1")),
            ("definition", Value::Array(vec![entry])),
        ]);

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
