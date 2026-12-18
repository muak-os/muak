//! Internal schema node representation.

use serde_json::{Number, Value};

/// Supported schema value type names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SchemaType {
    /// Boolean schema type.
    Boolean,
    /// Integer schema type.
    Integer,
    /// Number schema type.
    Number,
    /// String schema type.
    String,
    /// Array schema type.
    Array,
    /// Object schema type.
    Object,
}

impl SchemaType {
    /// Returns the schema keyword spelling.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Array => "array",
            Self::Object => "object",
        }
    }

    /// Returns the deterministic type mismatch reason.
    pub(crate) const fn expected_reason(self) -> &'static str {
        match self {
            Self::Boolean => "expected a boolean",
            Self::Integer => "expected an integer",
            Self::Number => "expected a number",
            Self::String => "expected a string",
            Self::Array => "expected an array",
            Self::Object => "expected an object",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Node {
    pub(super) kind: Option<SchemaType>,
    pub(super) properties: Vec<(String, usize)>,
    pub(super) required: Vec<String>,
    pub(super) additional_properties: bool,
    pub(super) items: Option<usize>,
    pub(super) min_items: Option<usize>,
    pub(super) max_items: Option<usize>,
    pub(super) min_length: Option<usize>,
    pub(super) max_length: Option<usize>,
    pub(super) forbidden_characters: Option<String>,
    pub(super) forbid_whitespace: bool,
    pub(super) enum_values: Option<Vec<Value>>,
    pub(super) const_value: Option<Value>,
    pub(super) default: Option<Value>,
    pub(super) not: Option<usize>,
    pub(super) minimum: Option<Number>,
    pub(super) maximum: Option<Number>,
}

impl Node {
    pub(super) fn insert_property(&mut self, name: String, index: usize) {
        if let Some(existing) = self.properties.iter_mut().find(|entry| entry.0 == name) {
            existing.1 = index;
            return;
        }
        self.properties.push((name, index));
        self.properties.sort_by(|left, right| left.0.cmp(&right.0));
    }

    pub(super) fn property(&self, name: &str) -> Option<usize> {
        let position = self
            .properties
            .binary_search_by(|entry| entry.0.as_str().cmp(name))
            .ok()?;
        self.properties.get(position).map(|entry| entry.1)
    }

    pub(super) fn has_property(&self, name: &str) -> bool {
        self.property(name).is_some()
    }
}
