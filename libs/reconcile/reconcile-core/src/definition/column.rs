//! Rendering and construction for print column types.

use core::any::Any;

use super::{ColumnValue, PrintColumn};

impl core::fmt::Display for ColumnValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::Bool(value) => write!(f, "{value}"),
            Self::Number(value) => write!(f, "{value}"),
            Self::Text(ref value) => write!(f, "{value}"),
        }
    }
}

impl PrintColumn {
    /// Builds a print column from its parts.
    #[must_use = "the column must be stored in a definition"]
    pub const fn new(
        name: &'static str,
        value: fn(&(dyn Any + Send + Sync), &(dyn Any + Send + Sync)) -> ColumnValue,
    ) -> Self {
        Self { name, value }
    }
}
