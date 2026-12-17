//! Dynamic registry owning loaded definitions and resolving aliases.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::definition::Definition;
use crate::failure::RegistryError;

/// Owned definitions with uniqueness validation and alias lookup.
#[derive(Clone, Debug, PartialEq)]
pub struct Registry {
    definitions: Vec<Definition>,
}

impl Registry {
    /// Builds a registry, rejecting duplicate kinds and alias collisions.
    ///
    /// # Errors
    ///
    /// Returns [`RegistryError`] naming both conflicting definitions.
    pub fn from_definitions(definitions: Vec<Definition>) -> Result<Self, RegistryError> {
        check_own_aliases(&definitions)?;
        if let Some(error) = find_pair_conflict(&definitions) {
            return Err(error);
        }

        Ok(Self { definitions })
    }

    /// Looks up the globally unique kind.
    #[must_use = "callers need the definition"]
    pub fn by_kind(&self, kind: &str) -> Option<&Definition> {
        self.definitions
            .iter()
            .find(|definition| definition.kind == kind)
    }

    /// Looks up a definition by exact API version and kind.
    #[must_use = "callers need the definition"]
    pub fn by_api_kind(&self, api_version: &str, kind: &str) -> Option<&Definition> {
        self.definitions
            .iter()
            .find(|definition| definition.api_version == api_version && definition.kind == kind)
    }

    /// Looks up a definition by plural, singular or short name under an API version.
    #[must_use = "callers need the definition"]
    pub fn by_collection(&self, api_version: &str, collection: &str) -> Option<&Definition> {
        self.definitions.iter().find(|definition| {
            definition.api_version == api_version && has_alias(definition, collection)
        })
    }

    /// Looks up a definition by table alias with an optional API version filter.
    #[must_use = "callers need the definition"]
    pub fn by_table(&self, api_version: Option<&str>, table: &str) -> Option<&Definition> {
        self.definitions.iter().find(|definition| {
            api_version.is_none_or(|version| definition.api_version == version)
                && has_alias(definition, table)
        })
    }

    /// Returns definitions in load order.
    #[must_use = "callers need the definitions"]
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// Returns the number of definitions.
    #[must_use = "callers need the count"]
    pub const fn len(&self) -> usize {
        self.definitions.len()
    }

    /// Returns whether the registry holds no definitions.
    #[must_use = "callers need the emptiness answer"]
    pub const fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }
}

fn check_pair(
    current: &Definition,
    index: usize,
    prior: &Definition,
    prior_index: usize,
) -> Result<(), RegistryError> {
    if current.api_version == prior.api_version && current.kind == prior.kind {
        return Err(RegistryError::DuplicateApiVersionKind {
            api_version: String::from(&current.api_version),
            kind: String::from(&current.kind),
            first: identity(prior, prior_index),
            second: identity(current, index),
        });
    }
    if current.kind == prior.kind {
        return Err(RegistryError::DuplicateKind {
            kind: String::from(&current.kind),
            first: identity(prior, prior_index),
            second: identity(current, index),
        });
    }
    if current.api_version == prior.api_version
        && let Some(alias) = alias_collision(current, prior)
    {
        return Err(RegistryError::AliasConflict {
            api_version: String::from(&current.api_version),
            alias,
            first: identity(prior, prior_index),
            second: identity(current, index),
        });
    }

    Ok(())
}

fn find_pair_conflict(definitions: &[Definition]) -> Option<RegistryError> {
    for (index, current) in definitions.iter().enumerate() {
        let conflict = definitions
            .iter()
            .take(index)
            .enumerate()
            .find_map(|(prior_index, prior)| check_pair(current, index, prior, prior_index).err());
        if conflict.is_some() {
            return conflict;
        }
    }

    None
}

fn check_own_aliases(definitions: &[Definition]) -> Result<(), RegistryError> {
    for (index, definition) in definitions.iter().enumerate() {
        if let Some(error) = own_alias_conflict(definition, index) {
            return Err(error);
        }
    }

    Ok(())
}

fn own_alias_conflict(definition: &Definition, index: usize) -> Option<RegistryError> {
    let aliases: Vec<&str> = aliases(definition).collect();
    for (position, alias) in aliases.iter().enumerate() {
        if aliases.iter().take(position).any(|prior| prior == alias) {
            let id = identity(definition, index);
            return Some(RegistryError::AliasConflict {
                api_version: String::from(&definition.api_version),
                alias: String::from(*alias),
                first: id.clone(),
                second: id,
            });
        }
    }

    None
}

fn alias_collision(current: &Definition, prior: &Definition) -> Option<String> {
    for alias in aliases(current) {
        if aliases(prior).any(|existing| existing == alias) {
            return Some(String::from(alias));
        }
    }

    None
}

fn aliases(definition: &Definition) -> impl Iterator<Item = &str> {
    core::iter::once(definition.plural.as_str())
        .chain(core::iter::once(definition.singular.as_str()))
        .chain(definition.short_names.iter().map(String::as_str))
}

fn has_alias(definition: &Definition, alias: &str) -> bool {
    aliases(definition).any(|candidate| candidate == alias)
}

fn identity(definition: &Definition, index: usize) -> String {
    format!(
        "definition[{index}] {}/{}",
        definition.api_version, definition.kind
    )
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::Registry;
    use crate::definition::Definition;
    use crate::failure::RegistryError;
    use crate::value::{Object, Value};

    fn object(entries: &[(&str, Value)]) -> Value {
        let mut map = Object::new();
        for entry in entries {
            map.insert(String::from(entry.0), entry.1.clone());
        }

        Value::object(map)
    }

    fn definition(
        api_version: &str,
        kind: &str,
        plural: &str,
        singular: &str,
        short_names: &[&str],
    ) -> Definition {
        let short_names = Value::Array(
            short_names
                .iter()
                .map(|name| Value::string(*name))
                .collect(),
        );
        let entry = object(&[
            ("api_version", Value::string(api_version)),
            ("kind", Value::string(kind)),
            ("plural", Value::string(plural)),
            ("singular", Value::string(singular)),
            ("short_names", short_names),
            ("spec_schema", object(&[("type", Value::string("object"))])),
        ]);
        let document = object(&[
            ("api_version", Value::string("muak.dev/v1")),
            ("definition", Value::Array(vec![entry])),
        ]);

        Definition::parse_document(&document).unwrap().remove(0)
    }

    #[test]
    fn resolves_kinds_collections_and_tables() {
        // ARRANGE
        let link = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links",
            "link",
            &["ln"],
        );
        let device = definition(
            "example.muak.dev/v1",
            "Device",
            "devices",
            "device",
            &["dev"],
        );
        let registry = Registry::from_definitions(vec![link.clone(), device.clone()]).unwrap();

        // ACT
        let by_kind = registry.by_kind("Link");
        let by_api_kind = registry.by_api_kind("example.muak.dev/v1", "Device");
        let wrong_api = registry.by_api_kind("network.muak.dev/v1alpha1", "Device");
        let plural = registry.by_collection("network.muak.dev/v1alpha1", "links");
        let singular = registry.by_collection("network.muak.dev/v1alpha1", "link");
        let short = registry.by_collection("network.muak.dev/v1alpha1", "ln");
        let table = registry.by_table(Some("network.muak.dev/v1alpha1"), "ln");
        let unfiltered = registry.by_table(None, "dev");
        let missing = registry.by_collection("network.muak.dev/v1alpha1", "devices");

        // ASSERT
        assert_eq!(by_kind.unwrap().kind, "Link");
        assert_eq!(by_api_kind.unwrap().kind, "Device");
        assert!(wrong_api.is_none());
        assert_eq!(plural.unwrap().kind, "Link");
        assert_eq!(singular.unwrap().kind, "Link");
        assert_eq!(short.unwrap().kind, "Link");
        assert_eq!(table.unwrap().kind, "Link");
        assert_eq!(unfiltered.unwrap().kind, "Device");
        assert!(missing.is_none());
        assert_eq!(registry.len(), 2);
        assert!(!registry.is_empty());
        assert_eq!(registry.definitions(), &[link, device]);
    }

    #[test]
    fn empty_registry_returns_no_lookups() {
        // ARRANGE
        let registry = Registry::from_definitions(Vec::new()).unwrap();

        // ACT
        let kind = registry.by_kind("Link");
        let collection = registry.by_collection("network.muak.dev/v1alpha1", "links");
        let table = registry.by_table(None, "links");

        // ASSERT
        assert!(kind.is_none());
        assert!(collection.is_none());
        assert!(table.is_none());
        assert!(registry.is_empty());
    }

    #[test]
    fn rejects_duplicate_api_version_and_kind() {
        // ARRANGE
        let first = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links",
            "link",
            &["ln"],
        );
        let second = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links2",
            "link2",
            &["ln2"],
        );

        // ACT
        let error = Registry::from_definitions(vec![first, second]).unwrap_err();

        // ASSERT
        let RegistryError::DuplicateApiVersionKind {
            api_version,
            kind,
            first,
            second,
        } = error
        else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(api_version, "network.muak.dev/v1alpha1");
        assert_eq!(kind, "Link");
        assert!(first.contains("definition[0]"));
        assert!(second.contains("definition[1]"));
        assert!(second.contains("network.muak.dev/v1alpha1/Link"));
    }

    #[test]
    fn rejects_duplicate_kind_across_api_versions() {
        // ARRANGE
        let first = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links",
            "link",
            &["ln"],
        );
        let second = definition(
            "network.muak.dev/v2",
            "Link",
            "group2links",
            "group2link",
            &["g2"],
        );

        // ACT
        let error = Registry::from_definitions(vec![first, second]).unwrap_err();

        // ASSERT
        let RegistryError::DuplicateKind {
            kind,
            first,
            second,
        } = error
        else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(kind, "Link");
        assert!(first.contains("network.muak.dev/v1alpha1/Link"));
        assert!(second.contains("network.muak.dev/v2/Link"));
    }

    #[test]
    fn rejects_alias_collisions_inside_one_api_version() {
        // ARRANGE
        let first = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links",
            "link",
            &["ln"],
        );
        let clash_short = definition(
            "network.muak.dev/v1alpha1",
            "Device",
            "devices",
            "device",
            &["ln"],
        );
        let clash_plural = definition("network.muak.dev/v1alpha1", "Port", "links", "port", &[]);

        // ACT
        let short = Registry::from_definitions(vec![first.clone(), clash_short]).unwrap_err();
        let plural = Registry::from_definitions(vec![first, clash_plural]).unwrap_err();

        // ASSERT
        let RegistryError::AliasConflict {
            api_version,
            alias,
            first,
            second,
        } = short
        else {
            panic!("unexpected error: {short:?}");
        };
        assert_eq!(api_version, "network.muak.dev/v1alpha1");
        assert_eq!(alias, "ln");
        assert!(first.contains("definition[0]"));
        assert!(second.contains("definition[1]"));
        let RegistryError::AliasConflict { alias, .. } = plural else {
            panic!("unexpected error: {plural:?}");
        };
        assert_eq!(alias, "links");
    }

    #[test]
    fn allows_same_alias_under_different_api_versions() {
        // ARRANGE
        let first = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links",
            "link",
            &["ln"],
        );
        let second = definition("other.muak.dev/v1", "Device", "links", "device", &["ln"]);

        // ACT
        let registry = Registry::from_definitions(vec![first, second]).unwrap();
        let network = registry.by_collection("network.muak.dev/v1alpha1", "ln");
        let other = registry.by_collection("other.muak.dev/v1", "ln");
        let first_by_table = registry.by_table(None, "links");

        // ASSERT
        assert_eq!(network.unwrap().kind, "Link");
        assert_eq!(other.unwrap().kind, "Device");
        assert_eq!(first_by_table.unwrap().kind, "Link");
    }

    #[test]
    fn rejects_own_alias_duplicates_mutated_after_parse() {
        // ARRANGE
        let mut definition = definition(
            "network.muak.dev/v1alpha1",
            "Link",
            "links",
            "link",
            &["ln"],
        );
        definition.singular = String::from("links");

        // ACT
        let error = Registry::from_definitions(vec![definition]).unwrap_err();

        // ASSERT
        let RegistryError::AliasConflict {
            alias,
            first,
            second,
            ..
        } = error
        else {
            panic!("unexpected error: {error:?}");
        };
        assert_eq!(alias, "links");
        assert_eq!(first, second);
        assert!(first.contains("definition[0]"));
    }
}
