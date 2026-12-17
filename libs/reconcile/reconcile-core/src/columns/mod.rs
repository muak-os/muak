//! Declarative printer columns and resource path evaluation.

mod eval;
mod parse;

use alloc::string::String;
use alloc::vec::Vec;

use crate::failure::PrintPathError;
use crate::value::Value;

/// One named declarative printer column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintColumn {
    /// Column header name.
    pub name: String,
    /// Parsed path evaluated against the full resource value.
    pub path: PrintPath,
}

impl PrintColumn {
    /// Builds a printer column from its parts.
    #[must_use = "the column must be stored in the definition"]
    pub const fn new(name: String, path: PrintPath) -> Self {
        Self { name, path }
    }

    /// Evaluates the column against a resource value, returning null when missing.
    #[must_use = "the caller needs the column value"]
    pub fn evaluate<'a>(&self, resource: &'a Value) -> &'a Value {
        self.path.evaluate(resource)
    }
}

/// Parsed path selecting a scalar value from a resource document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintPath {
    raw: String,
    steps: Vec<Step>,
}

impl PrintPath {
    /// Parses a print path, validating its grammar at definition load.
    ///
    /// # Errors
    ///
    /// Returns [`PrintPathError`] when the path is empty or malformed.
    pub fn parse(raw: &str) -> Result<Self, PrintPathError> {
        parse::parse(raw)
    }

    /// Returns the original path text.
    #[must_use = "callers need the path text"]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Evaluates the path against a resource value, returning null when missing or non-scalar.
    #[must_use = "the caller needs the column value"]
    pub fn evaluate<'a>(&self, root: &'a Value) -> &'a Value {
        eval::evaluate(self, root)
    }

    fn from_parts(raw: &str, steps: Vec<Step>) -> Self {
        Self {
            raw: String::from(raw),
            steps,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    key: String,
    selectors: Vec<Selector>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Selector {
    Index(usize),
    Match { field: String, value: String },
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::value::Object;

    fn sample() -> Value {
        let mut ready = Object::new();
        ready.insert(String::from("type"), Value::string("Ready"));
        ready.insert(String::from("status"), Value::string("True"));
        let mut not_ready = Object::new();
        not_ready.insert(String::from("type"), Value::string("Ready"));
        not_ready.insert(String::from("status"), Value::string("False"));
        let mut status = Object::new();
        status.insert(String::from("ready"), Value::boolean(true));
        status.insert(String::from("admin"), Value::boolean(false));
        status.insert(
            String::from("conditions"),
            Value::array(vec![Value::object(ready), Value::object(not_ready)]),
        );
        let mut root = Object::new();
        root.insert(String::from("status"), Value::object(status));
        root.insert(
            String::from("items"),
            Value::array(vec![Value::signed(3), Value::string("two")]),
        );

        Value::object(root)
    }

    #[test]
    fn evaluates_dotted_keys_and_selectors() {
        // ARRANGE
        let resource = sample();
        let ready = PrintPath::parse("status.conditions[type=Ready].status").unwrap();
        let first = PrintPath::parse("status.conditions[1].type").unwrap();
        let admin = PrintColumn::new(
            String::from("Admin"),
            PrintPath::parse("status.admin").unwrap(),
        );

        // ACT
        let ready_value = ready.evaluate(&resource).clone();
        let first_value = first.evaluate(&resource).clone();
        let admin_value = admin.evaluate(&resource).clone();

        // ASSERT
        assert_eq!(ready_value, Value::string("True"));
        assert_eq!(first_value, Value::string("Ready"));
        assert_eq!(admin_value, Value::boolean(false));
        assert_eq!(ready.as_str(), "status.conditions[type=Ready].status");
    }

    #[test]
    fn first_predicate_match_wins_regardless_of_duplicates() {
        // ARRANGE
        let resource = sample();
        let path = PrintPath::parse("status.conditions[type=Ready].status").unwrap();

        // ACT
        let value = path.evaluate(&resource).clone();

        // ASSERT
        assert_eq!(value, Value::string("True"));
        assert_eq!(
            PrintPath::parse("status.conditions[status=False].type")
                .unwrap()
                .evaluate(&resource),
            &Value::string("Ready")
        );
    }

    #[test]
    fn missing_or_non_scalar_paths_evaluate_to_null() {
        // ARRANGE
        let resource = sample();
        let missing_key = PrintPath::parse("status.missing").unwrap();
        let missing_selector = PrintPath::parse("status.conditions[type=Missing].status").unwrap();
        let out_of_range = PrintPath::parse("status.conditions[9].status").unwrap();
        let non_scalar = PrintPath::parse("status.conditions").unwrap();
        let through_scalar = PrintPath::parse("status.ready.value").unwrap();

        // ACT
        let results = [
            missing_key.evaluate(&resource),
            missing_selector.evaluate(&resource),
            out_of_range.evaluate(&resource),
            non_scalar.evaluate(&resource),
            through_scalar.evaluate(&resource),
        ];

        // ASSERT
        assert!(results.iter().all(|value| value.is_null()));
    }

    #[test]
    fn matches_bool_number_and_null_predicates() {
        // ARRANGE
        let mut first = Object::new();
        first.insert(String::from("key"), Value::string("first"));
        first.insert(String::from("enabled"), Value::boolean(true));
        first.insert(String::from("count"), Value::signed(2));
        first.insert(String::from("nothing"), Value::Null);
        let mut second = Object::new();
        second.insert(String::from("key"), Value::string("second"));
        second.insert(String::from("enabled"), Value::boolean(false));
        second.insert(String::from("count"), Value::float(1.5));
        let mut root = Object::new();
        root.insert(
            String::from("entries"),
            Value::array(vec![Value::object(first), Value::object(second)]),
        );
        let resource = Value::object(root);
        let bool_path = PrintPath::parse("entries[enabled=true].key").unwrap();
        let number_path = PrintPath::parse("entries[count=1.5].key").unwrap();
        let cross_number_path = PrintPath::parse("entries[count=2.0].key").unwrap();
        let null_path = PrintPath::parse("entries[nothing=null].key").unwrap();
        let miss_path = PrintPath::parse("entries[enabled=false].key").unwrap();

        // ACT
        let bool_value = bool_path.evaluate(&resource).clone();
        let number_value = number_path.evaluate(&resource).clone();
        let cross_number_value = cross_number_path.evaluate(&resource).clone();
        let null_value = null_path.evaluate(&resource).clone();
        let miss_value = miss_path.evaluate(&resource).clone();

        // ASSERT
        assert_eq!(bool_value, Value::string("first"));
        assert_eq!(number_value, Value::string("second"));
        assert_eq!(cross_number_value, Value::string("first"));
        assert_eq!(null_value, Value::string("first"));
        assert_eq!(miss_value, Value::string("second"));
    }

    #[test]
    fn supports_multiple_selectors_and_missing_arrays() {
        // ARRANGE
        let mut leaf = Object::new();
        leaf.insert(String::from("name"), Value::string("leaf"));
        let mut root = Object::new();
        root.insert(
            String::from("matrix"),
            Value::array(vec![Value::array(vec![Value::object(leaf)])]),
        );
        root.insert(String::from("scalar"), Value::string("value"));
        let resource = Value::object(root);

        // ACT
        let leaf_value = PrintPath::parse("matrix[0][name=leaf].name")
            .unwrap()
            .evaluate(&resource)
            .clone();
        let missing_array = PrintPath::parse("scalar[0]")
            .unwrap()
            .evaluate(&resource)
            .clone();

        // ASSERT
        assert_eq!(leaf_value, Value::string("leaf"));
        assert!(missing_array.is_null());
    }

    #[test]
    fn rejects_invalid_paths() {
        // ARRANGE
        let invalid = [
            "",
            ".status",
            "status.",
            "status..ready",
            "status[",
            "status[]",
            "status[abc]",
            "status[=x]",
            "status[type=]",
            "status[-1]",
            "status[type Re]",
            "status[type=a=b]",
        ];

        // ACT
        let results: Vec<bool> = invalid
            .iter()
            .map(|path| PrintPath::parse(path).is_err())
            .collect();

        // ASSERT
        assert_eq!(results, vec![true; 12]);
        PrintPath::parse("status.conditions[0][type=Ready].status").unwrap();
    }
}
