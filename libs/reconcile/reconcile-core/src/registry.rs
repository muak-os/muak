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
    #[must_use = "the registry must be stored or used"]
    pub const fn new(definitions: &'static [Definition]) -> Self {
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
            .find(|definition| definition.api_version == api_version && definition.kind == kind)
    }

    /// Looks up a definition by plural, singular, or short name.
    #[must_use = "the caller needs the definition"]
    pub fn by_name(&self, name: &str) -> Option<&'static Definition> {
        self.definitions.iter().find(|definition| {
            definition.plural == name
                || definition.singular == name
                || definition.short_names.contains(&name)
        })
    }

    /// Looks up a definition by plural name.
    #[must_use = "the caller needs the definition"]
    pub fn by_plural(&self, plural: &str) -> Option<&'static Definition> {
        self.definitions
            .iter()
            .find(|definition| definition.plural == plural)
    }
}
