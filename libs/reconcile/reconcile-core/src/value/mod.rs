//! Canonical codec-neutral dynamic value model.

mod compare;
mod convert;
mod number;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

pub(crate) use compare::compare_numbers;

/// Ordered map of object keys to values.
pub type Object = BTreeMap<String, Value>;

/// Canonical number preserving integer signedness and floating representation.
#[derive(Clone, Copy, Debug)]
pub enum Number {
    /// Signed integer.
    Signed(i64),
    /// Unsigned integer.
    Unsigned(u64),
    /// Finite floating point; non-finite values fail schema validation with `out of range`.
    Float(f64),
}

/// Canonical dynamic value independent of any wire codec.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Absent or null value.
    Null,
    /// Boolean value.
    Bool(bool),
    /// Numeric value.
    Number(Number),
    /// UTF-8 string value.
    String(String),
    /// Ordered list of values.
    Array(Vec<Value>),
    /// Deterministically ordered object.
    Object(Object),
}

impl Value {
    /// Builds a null value.
    #[must_use = "the value must be stored or used"]
    pub const fn null() -> Self {
        Self::Null
    }

    /// Builds a boolean value.
    #[must_use = "the value must be stored or used"]
    pub const fn boolean(value: bool) -> Self {
        Self::Bool(value)
    }

    /// Builds a signed integer value.
    #[must_use = "the value must be stored or used"]
    pub const fn signed(value: i64) -> Self {
        Self::Number(Number::Signed(value))
    }

    /// Builds an unsigned integer value.
    #[must_use = "the value must be stored or used"]
    pub const fn unsigned(value: u64) -> Self {
        Self::Number(Number::Unsigned(value))
    }

    /// Builds a floating point value.
    #[must_use = "the value must be stored or used"]
    pub const fn float(value: f64) -> Self {
        Self::Number(Number::Float(value))
    }

    /// Builds a string value.
    #[must_use = "the value must be stored or used"]
    pub fn string<S: Into<String>>(value: S) -> Self {
        Self::String(value.into())
    }

    /// Builds an array value.
    #[must_use = "the value must be stored or used"]
    pub const fn array(values: Vec<Self>) -> Self {
        Self::Array(values)
    }

    /// Builds an object value.
    #[must_use = "the value must be stored or used"]
    pub const fn object(map: Object) -> Self {
        Self::Object(map)
    }

    /// Returns whether the value is null.
    #[must_use = "callers need the kind answer"]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Returns whether the value is a boolean.
    #[must_use = "callers need the kind answer"]
    pub const fn is_bool(&self) -> bool {
        matches!(self, Self::Bool(_))
    }

    /// Returns whether the value is a number.
    #[must_use = "callers need the kind answer"]
    pub const fn is_number(&self) -> bool {
        matches!(self, Self::Number(_))
    }

    /// Returns whether the value is a string.
    #[must_use = "callers need the kind answer"]
    pub const fn is_string(&self) -> bool {
        matches!(self, Self::String(_))
    }

    /// Returns whether the value is an array.
    #[must_use = "callers need the kind answer"]
    pub const fn is_array(&self) -> bool {
        matches!(self, Self::Array(_))
    }

    /// Returns whether the value is an object.
    #[must_use = "callers need the kind answer"]
    pub const fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    /// Returns whether the value is a printable scalar.
    #[must_use = "callers need the shape answer"]
    pub const fn is_scalar(&self) -> bool {
        matches!(
            self,
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_)
        )
    }

    /// Returns the boolean contents.
    #[must_use = "callers need the contained value"]
    pub const fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(value) => Some(value),
            Self::Null | Self::Number(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => {
                None
            }
        }
    }

    /// Returns the number contents.
    #[must_use = "callers need the contained value"]
    pub const fn as_number(&self) -> Option<Number> {
        match *self {
            Self::Number(value) => Some(value),
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    /// Returns the number as a signed integer when representable.
    #[must_use = "callers need the contained value"]
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Number(value) => value.as_i64(),
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    /// Returns the number as an unsigned integer when representable.
    #[must_use = "callers need the contained value"]
    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Self::Number(value) => value.as_u64(),
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    /// Returns the string contents.
    #[must_use = "callers need the contained value"]
    pub fn as_str(&self) -> Option<&str> {
        match *self {
            Self::String(ref value) => Some(value),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    /// Returns the array contents.
    #[must_use = "callers need the contained value"]
    pub fn as_array(&self) -> Option<&[Self]> {
        match *self {
            Self::Array(ref items) => Some(items),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Object(_) => {
                None
            }
        }
    }

    /// Returns the array contents mutably.
    #[must_use = "callers need the contained value"]
    pub const fn as_array_mut(&mut self) -> Option<&mut Vec<Self>> {
        match *self {
            Self::Array(ref mut items) => Some(items),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Object(_) => {
                None
            }
        }
    }

    /// Returns the object contents.
    #[must_use = "callers need the contained value"]
    pub const fn as_object(&self) -> Option<&Object> {
        match *self {
            Self::Object(ref map) => Some(map),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Array(_) => None,
        }
    }

    /// Returns the object contents mutably.
    #[must_use = "callers need the contained value"]
    pub const fn as_object_mut(&mut self) -> Option<&mut Object> {
        match *self {
            Self::Object(ref mut map) => Some(map),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Array(_) => None,
        }
    }

    /// Returns an object entry by key.
    #[must_use = "callers need the entry"]
    pub fn get(&self, key: &str) -> Option<&Self> {
        let map = self.as_object()?;

        map.get(key)
    }

    /// Returns an object entry by key mutably.
    #[must_use = "callers need the entry"]
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Self> {
        let map = self.as_object_mut()?;

        map.get_mut(key)
    }

    /// Inserts an object entry, returning any previous value.
    pub fn insert(&mut self, key: String, value: Self) -> Option<Self> {
        let map = self.as_object_mut()?;

        map.insert(key, value)
    }

    /// Removes an object entry.
    pub fn remove(&mut self, key: &str) -> Option<Self> {
        let map = self.as_object_mut()?;

        map.remove(key)
    }

    /// Returns whether an object contains a key.
    #[must_use = "callers need the membership answer"]
    pub fn contains_key(&self, key: &str) -> bool {
        self.as_object().is_some_and(|map| map.contains_key(key))
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn constructors_and_accessors_round_trip() {
        // ARRANGE
        let mut map = Object::new();
        map.insert(String::from("b"), Value::signed(-2));
        map.insert(String::from("a"), Value::boolean(true));

        // ACT
        let value = Value::object(map);
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();

        // ASSERT
        assert_eq!(keys, vec!["a", "b"]);
        assert!(value.is_object());
        assert_eq!(value.get("a").and_then(Value::as_bool), Some(true));
        assert_eq!(value.get("b").and_then(Value::as_i64), Some(-2));
        assert_eq!(Value::unsigned(7).as_u64(), Some(7));
        assert_eq!(Value::signed(7).as_u64(), Some(7));
        assert_eq!(Value::float(1.5).as_number(), Some(Number::Float(1.5)));
        assert_eq!(Value::string("x").as_str(), Some("x"));
        assert_eq!(
            Value::array(vec![Value::Null])
                .as_array()
                .map(<[Value]>::len),
            Some(1)
        );
        assert!(Value::Null.is_null());
        assert!(Value::from(true).is_bool());
        assert!(Value::from(-1_i64).is_number());
        assert!(Value::from(1_u64).is_number());
        assert!(Value::from(1.5_f64).is_number());
        assert!(Value::from(String::from("s")).is_string());
        assert!(Value::from("s").is_string());
        assert!(Value::from(Object::new()).is_object());
        assert!(Value::from(vec![Value::Null]).is_array());
    }

    #[test]
    fn mutation_helpers_update_objects() {
        // ARRANGE
        let mut value = Value::Object(Object::new());

        // ACT
        let previous = value.insert(String::from("k"), Value::signed(1));
        let replaced = value.insert(String::from("k"), Value::signed(2));
        let removed = value.remove("k");

        // ASSERT
        assert!(previous.is_none());
        assert_eq!(replaced, Some(Value::signed(1)));
        assert_eq!(removed, Some(Value::signed(2)));
        assert_eq!(value, Value::object(Object::new()));
        assert!(value.get("k").is_none());
    }

    #[test]
    fn scalar_predicates_distinguish_shapes() {
        // ARRANGE
        let scalar = Value::string("s");
        let array = Value::Array(Vec::new());
        let null = Value::null();

        // ACT
        let scalar_answer = scalar.is_scalar();
        let array_answer = array.is_scalar();
        let null_answer = null.is_scalar();

        // ASSERT
        assert!(scalar_answer);
        assert!(!array_answer);
        assert!(null_answer);
        assert!(!Number::Float(f64::NAN).is_finite());
        assert!(Number::Signed(0).is_finite());
        assert_eq!(Number::Signed(1).as_i64(), Some(1));
        assert_eq!(Number::Unsigned(1).as_u64(), Some(1));
        assert_eq!(Number::Float(1.0).as_float(), Some(1.0_f64));
        assert_eq!(Number::Unsigned(u64::MAX).as_i64(), None);
        assert_eq!(Number::Signed(-1).as_u64(), None);
        assert!(Value::Null.is_null());
        assert!(!Value::Null.is_bool());
        assert!(!Value::Null.is_number());
        assert!(!Value::Null.is_string());
        assert!(!Value::Null.is_array());
        assert!(!Value::Null.is_object());
        assert_eq!(Value::Null.as_bool(), None);
        assert_eq!(Value::Null.as_number(), None);
        assert_eq!(Value::Null.as_i64(), None);
        assert_eq!(Value::Null.as_u64(), None);
        assert_eq!(Value::Null.as_str(), None);
        assert_eq!(Value::Null.as_array(), None);
        assert_eq!(Value::Null.as_object(), None);
        assert!(!scalar.contains_key("k"));
        assert!(Value::Null.get("k").is_none());
        assert!(Value::Null.get_mut("k").is_none());
        assert!(Value::Null.insert(String::from("k"), Value::Null).is_none());
        assert!(Value::Null.remove("k").is_none());
        let mut array_value = Value::Array(Vec::new());
        assert!(array_value.as_array_mut().is_some());
        let mut object_value = Value::Object(Object::new());
        assert!(object_value.as_object_mut().is_some());
        assert_eq!(Value::signed(1).as_u64(), Some(1));
        assert_eq!(Value::unsigned(1).as_i64(), Some(1));
    }

    #[test]
    fn number_equality_is_numeric_across_variants() {
        // ARRANGE
        let signed_one = Number::Signed(1);
        let unsigned_one = Number::Unsigned(1);
        let float_one = Number::Float(1.0);
        let two_53_plus_one = Number::Signed((1_i64 << 53) + 1);
        let two_53_float = Number::Float(9_007_199_254_740_992.0);

        // ACT
        let equal_pairs = [
            (signed_one, unsigned_one),
            (unsigned_one, float_one),
            (signed_one, float_one),
            (Number::Float(0.0), Number::Signed(0)),
            (Number::Signed(0), Number::Float(-0.0)),
            (Number::Float(0.0), Number::Float(-0.0)),
            (two_53_plus_one, two_53_plus_one),
        ];
        let unequal_pairs = [
            (Number::Float(1.5), Number::Signed(1)),
            (Number::Float(f64::NAN), Number::Float(f64::NAN)),
            (two_53_plus_one, two_53_float),
        ];

        // ASSERT
        assert!(equal_pairs.iter().all(|&(left, right)| left == right));
        assert!(unequal_pairs.iter().all(|&(left, right)| left != right));
        assert_eq!(Value::signed(1), Value::unsigned(1));
        assert_eq!(Value::unsigned(1), Value::float(1.0));
        assert_eq!(Value::float(0.0), Value::float(-0.0));
        assert_ne!(Value::float(f64::NAN), Value::float(f64::NAN));
    }
}
