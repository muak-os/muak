//! Static registry of resource definitions.

use crate::definition::Definition;
use crate::key::{ApiVersion, Kind};

/// Static lookup table of resource definitions.
#[derive(Clone, Copy, Debug)]
pub struct Registry {
    definitions: &'static [Definition],
}

impl Registry {
    /// Builds a registry over a static slice of definitions.
    ///
    /// # Panics
    ///
    /// Panics when two definitions share a kind, or when a plural, singular, or short name is reused inside one definition or across definitions.
    #[must_use = "the registry must be stored or used"]
    pub const fn new(definitions: &'static [Definition]) -> Self {
        validate(definitions);

        Self { definitions }
    }

    /// Returns the definitions the registry was built from.
    #[must_use = "callers need the definitions"]
    pub const fn definitions(self) -> &'static [Definition] {
        self.definitions
    }

    /// Looks up a definition by API version and kind.
    #[must_use = "the caller needs the definition"]
    pub fn by_kind(&self, api_version: ApiVersion, kind: Kind) -> Option<&'static Definition> {
        self.definitions
            .iter()
            .find(|definition| definition.api_version() == api_version && definition.kind() == kind)
    }

    /// Looks up a definition by plural, singular, or short name.
    #[must_use = "the caller needs the definition"]
    pub fn by_name(&self, name: &str) -> Option<&'static Definition> {
        self.definitions.iter().find(|definition| {
            definition.plural() == name
                || definition.singular() == name
                || definition.short_names().contains(&name)
        })
    }

    /// Looks up a definition by plural name.
    #[must_use = "the caller needs the definition"]
    pub fn by_plural(&self, plural: &str) -> Option<&'static Definition> {
        self.definitions
            .iter()
            .find(|definition| definition.plural() == plural)
    }
}

const fn validate(definitions: &[Definition]) {
    let mut remaining = definitions;
    while let Some((current, rest)) = remaining.split_first() {
        validate_aliases_within(current);
        let mut others = rest;
        while let Some((other, tail)) = others.split_first() {
            validate_pair(current, other);
            others = tail;
        }
        remaining = rest;
    }
}

const fn validate_pair(current: &Definition, other: &Definition) {
    assert!(
        !bytes_eq(current.kind().as_str(), other.kind().as_str()),
        "duplicate kind in registry"
    );
    assert!(
        !aliases_conflict(current, other),
        "duplicate alias in registry"
    );
}

const fn validate_aliases_within(definition: &Definition) {
    assert!(
        !bytes_eq(definition.plural(), definition.singular()),
        "duplicate alias in registry"
    );
    assert!(
        !name_in_short_names(definition.plural(), definition.short_names()),
        "duplicate alias in registry"
    );
    assert!(
        !name_in_short_names(definition.singular(), definition.short_names()),
        "duplicate alias in registry"
    );
    assert!(
        !duplicate_short_names(definition.short_names()),
        "duplicate alias in registry"
    );
}

const fn aliases_conflict(left: &Definition, right: &Definition) -> bool {
    bytes_eq(left.plural(), right.plural())
        || bytes_eq(left.plural(), right.singular())
        || bytes_eq(left.singular(), right.plural())
        || bytes_eq(left.singular(), right.singular())
        || short_names_conflict(left.short_names(), right.short_names())
        || name_in_short_names(left.plural(), right.short_names())
        || name_in_short_names(left.singular(), right.short_names())
        || name_in_short_names(right.plural(), left.short_names())
        || name_in_short_names(right.singular(), left.short_names())
}

const fn short_names_conflict(left: &[&'static str], right: &[&'static str]) -> bool {
    let mut remaining = left;
    while let Some((name, tail)) = remaining.split_first() {
        if name_in_short_names(name, right) {
            return true;
        }
        remaining = tail;
    }

    false
}

const fn duplicate_short_names(short_names: &[&'static str]) -> bool {
    let mut remaining = short_names;
    while let Some((name, tail)) = remaining.split_first() {
        if name_in_short_names(name, tail) {
            return true;
        }
        remaining = tail;
    }

    false
}

const fn name_in_short_names(name: &str, short_names: &[&'static str]) -> bool {
    let mut remaining = short_names;
    while let Some((candidate, tail)) = remaining.split_first() {
        if bytes_eq(name, candidate) {
            return true;
        }
        remaining = tail;
    }

    false
}

const fn bytes_eq(left: &str, right: &str) -> bool {
    let mut left = left.as_bytes();
    let mut right = right.as_bytes();
    while let Some((left_byte, left_rest)) = left.split_first() {
        let Some((right_byte, right_rest)) = right.split_first() else {
            return false;
        };
        if *left_byte != *right_byte {
            return false;
        }
        left = left_rest;
        right = right_rest;
    }

    right.is_empty()
}
