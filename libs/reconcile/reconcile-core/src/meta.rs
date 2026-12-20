//! Resource metadata, identity, cardinality and runtime resource model.

use serde_json::Value;

use crate::name::Name;

macro_rules! counter_newtype {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
            /// Wraps a raw value.
            #[must_use = "the value must be stored or used"]
            pub const fn new(value: u64) -> Self {
                Self(value)
            }

            /// Returns the raw value.
            #[must_use = "callers need the raw value"]
            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl From<u64> for $name {
            fn from(value: u64) -> Self {
                Self::new(value)
            }
        }

        impl From<$name> for u64 {
            fn from(value: $name) -> Self {
                value.get()
            }
        }
    };
}

counter_newtype!(
    Timestamp,
    "Milliseconds since the Unix epoch supplied by the caller."
);

counter_newtype!(Uid, "Stable resource identifier allocated by the store.");

counter_newtype!(
    Generation,
    "Spec generation incremented only on actual spec change."
);

counter_newtype!(
    ResourceVersion,
    "Store version incremented on every committed write."
);

impl Generation {
    /// Returns the next generation, saturating at the maximum.
    #[must_use = "the next generation must be stored or used"]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl ResourceVersion {
    /// Returns the next version, saturating at the maximum.
    #[must_use = "the next version must be stored or used"]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Metadata attached to every resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// Stable identifier assigned by the store.
    pub uid: Uid,
    /// Spec generation.
    pub generation: Generation,
    /// Store version of the last write.
    pub resource_version: ResourceVersion,
    /// Generation described by the last status write.
    pub observed_generation: Generation,
    /// Deletion timestamp once deletion starts.
    pub deletion_timestamp: Option<Timestamp>,
    /// Finalizers that must run before removal.
    pub finalizers: Vec<String>,
    /// Creation timestamp.
    pub created_at: Timestamp,
    /// Last update timestamp.
    pub updated_at: Timestamp,
}

impl Meta {
    /// Builds metadata for a newly created resource.
    #[must_use = "the metadata must be stored or used"]
    pub const fn new(uid: Uid, created_at: Timestamp) -> Self {
        Self {
            uid,
            generation: Generation::new(1),
            resource_version: ResourceVersion::new(1),
            observed_generation: Generation::new(0),
            deletion_timestamp: None,
            finalizers: Vec::new(),
            created_at,
            updated_at: created_at,
        }
    }
}

/// Fully qualified runtime identity of a resource.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceKey {
    /// API version of the kind.
    pub api_version: String,
    /// Kind of the resource.
    pub kind: String,
    /// Validated resource name.
    pub name: Name,
}

impl ResourceKey {
    /// Builds a resource key from its parts.
    #[must_use = "the key must be stored or used"]
    pub fn new<A: Into<String>, K: Into<String>>(api_version: A, kind: K, name: Name) -> Self {
        Self {
            api_version: api_version.into(),
            kind: kind.into(),
            name,
        }
    }
}

/// Shared input document for apply codecs, API parsing and store apply.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceDocument {
    /// API version of the kind.
    pub api_version: String,
    /// Kind of the resource.
    pub kind: String,
    /// Validated resource name.
    pub name: Name,
    /// Resource spec value.
    pub spec: Value,
}

/// Runtime resource object with metadata, spec and optional status.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    /// Resource metadata.
    pub meta: Meta,
    /// Normalized spec value.
    pub spec: Value,
    /// Status value for kinds with a status subresource.
    pub status: Option<Value>,
}

impl Resource {
    /// Builds a resource from its parts.
    #[must_use = "the resource must be stored or used"]
    pub const fn new(meta: Meta, spec: Value, status: Option<Value>) -> Self {
        Self { meta, spec, status }
    }
}

/// How many documents of a kind a resource file may declare.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cardinality {
    /// Any number of documents written as an array of tables.
    #[default]
    Many,
    /// At most one document written as a single table.
    Single,
}

impl Cardinality {
    /// Parses a cardinality keyword.
    #[must_use = "callers need the parsed value"]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "many" => Some(Self::Many),
            "single" => Some(Self::Single),
            _ => None,
        }
    }

    /// Returns the serialized keyword.
    #[must_use = "callers need the keyword"]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Many => "many",
            Self::Single => "single",
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn counters_increment_and_convert() {
        // ARRANGE
        let uid = Uid::new(7);
        let generation = Generation::new(3);
        let version = ResourceVersion::new(9);
        let timestamp = Timestamp::new(100);

        // ACT
        let next_generation = generation.next();
        let next_version = version.next();

        // ASSERT
        assert_eq!(uid.get(), 7);
        assert_eq!(next_generation.get(), 4);
        assert_eq!(next_version.get(), 10);
        assert_eq!(u64::from(timestamp), 100);
        assert_eq!(Timestamp::from(5), Timestamp::new(5));
    }

    #[test]
    fn meta_defaults_for_new_resource() {
        // ARRANGE
        let key = ResourceKey::new(
            "network.reconcile.dev/v1alpha1",
            "Link",
            Name::new("link0").unwrap(),
        );

        // ACT
        let meta = Meta::new(Uid::new(1), Timestamp::new(55));
        let resource = Resource::new(meta.clone(), json!({}), Some(json!({})));

        // ASSERT
        assert_eq!(meta.generation, Generation::new(1));
        assert_eq!(meta.observed_generation, Generation::new(0));
        assert!(meta.deletion_timestamp.is_none());
        assert_eq!(meta.finalizers.len(), 0);
        assert_eq!(meta.created_at, meta.updated_at);
        assert_eq!(key.kind, "Link");
        assert_eq!(resource.meta.uid, Uid::new(1));
        assert_eq!(resource.spec, json!({}));
        assert_eq!(resource.status, Some(json!({})));
    }

    #[test]
    fn resource_document_holds_identity_and_spec() {
        // ARRANGE
        let name = Name::new("link0").unwrap();
        let spec = json!({"type": "dummy", "mtu": 1500_i64});

        // ACT
        let document = ResourceDocument {
            api_version: String::from("network.reconcile.dev/v1alpha1"),
            kind: String::from("Link"),
            name: name.clone(),
            spec: spec.clone(),
        };

        // ASSERT
        assert_eq!(document.api_version, "network.reconcile.dev/v1alpha1");
        assert_eq!(document.kind, "Link");
        assert_eq!(document.name, name);
        assert_eq!(document.spec, spec);
    }

    #[test]
    fn cardinality_parses_keywords() {
        // ARRANGE
        let many = "many";
        let single = "single";
        let other = "one";

        // ACT
        let parsed_many = Cardinality::parse(many);
        let parsed_single = Cardinality::parse(single);
        let parsed_other = Cardinality::parse(other);

        // ASSERT
        assert_eq!(parsed_many, Some(Cardinality::Many));
        assert_eq!(parsed_single, Some(Cardinality::Single));
        assert_eq!(parsed_other, None);
        assert_eq!(Cardinality::default().as_str(), "many");
    }
}
