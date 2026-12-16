//! Shared fixtures for the reconcile-store integration tests.

#![cfg(test)]

use core::any::Any;

use reconcile_core::definition::{
    Definition, ValidationContext, ValidationError, ValidationErrors,
};
use reconcile_core::impl_any_resource;
use reconcile_core::key::{ApiVersion, DEFAULT_NAMESPACE, Key, Kind, Name};
use reconcile_core::meta::{Meta, Timestamp, Uid};
use reconcile_core::registry::Registry;
use reconcile_core::resource::Resource;
use reconcile_core::text::{FieldPath, Reason};

/// API version the test kind is registered under.
pub const API_VERSION: ApiVersion = ApiVersion::new("muak.dev/v1");

/// Kind used by the test fixtures.
pub const KIND: Kind = Kind::new("Test");

/// Static definition of the test kind.
pub const TEST_DEFINITION: Definition =
    Definition::for_resource::<TestResource>(API_VERSION, KIND, "tests", "test", validate)
        .with_short_names(&["ts"])
        .with_status();

/// Kind used by the no-status test fixtures.
pub const NO_STATUS_KIND: Kind = Kind::new("NoStatus");

/// Static definition of the no-status kind.
pub const NO_STATUS_DEFINITION: Definition = Definition::for_resource::<NoStatusResource>(
    API_VERSION,
    NO_STATUS_KIND,
    "nostatuses",
    "nostatus",
    accept,
);

/// Kind used by the multi-failure test fixtures.
pub const PAIR_KIND: Kind = Kind::new("Pair");

/// Static definition of the multi-failure kind.
pub const PAIR_DEFINITION: Definition = Definition::for_resource::<PairResource>(
    API_VERSION,
    PAIR_KIND,
    "pairs",
    "pair",
    validate_pair,
)
.with_short_names(&["pr"]);

/// Definitions backing the test registry.
pub static DEFINITIONS: [Definition; 3] = [TEST_DEFINITION, NO_STATUS_DEFINITION, PAIR_DEFINITION];

/// Spec of the test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestSpec {
    /// Arbitrary value rejected when zero.
    pub value: u32,
}

/// Status of the test resource.
#[derive(Clone, Debug, Default)]
pub struct TestStatus {
    /// Whether the resource is ready.
    pub ready: bool,
}

/// Concrete test resource kind.
#[derive(Clone)]
pub struct TestResource {
    /// Resource metadata.
    pub meta: Meta,
    /// Desired state.
    pub spec: TestSpec,
    /// Observed state.
    pub status: TestStatus,
}

impl Resource for TestResource {
    const KIND: Kind = KIND;

    type Spec = TestSpec;
    type Status = TestStatus;

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

impl_any_resource!(TestResource);

/// Spec of the no-status test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoStatusSpec {
    /// Arbitrary value.
    pub value: u32,
}

/// Status of the no-status test resource.
#[derive(Clone, Debug, Default)]
pub struct NoStatusStatus {
    /// Whether the resource is ready.
    pub ready: bool,
}

/// Concrete no-status test resource kind.
#[derive(Clone)]
pub struct NoStatusResource {
    /// Resource metadata.
    pub meta: Meta,
    /// Desired state.
    pub spec: NoStatusSpec,
    /// Observed state.
    pub status: NoStatusStatus,
}

impl Resource for NoStatusResource {
    const KIND: Kind = NO_STATUS_KIND;

    type Spec = NoStatusSpec;
    type Status = NoStatusStatus;

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

impl_any_resource!(NoStatusResource);

/// Spec of the multi-failure test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairSpec {
    /// Arbitrary value rejected with two failures when zero.
    pub value: u32,
}

/// Concrete multi-failure test resource kind.
#[derive(Clone)]
pub struct PairResource {
    /// Resource metadata.
    pub meta: Meta,
    /// Desired state.
    pub spec: PairSpec,
    /// Observed state.
    pub status: (),
}

impl Resource for PairResource {
    const KIND: Kind = PAIR_KIND;

    type Spec = PairSpec;
    type Status = ();

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

impl_any_resource!(PairResource);

/// Builds a registry over the test definitions.
#[must_use = "the registry must be used"]
pub fn registry() -> Registry {
    Registry::new(&DEFINITIONS)
}

/// Builds the key of the named test resource.
///
/// # Panics
///
/// Panics when `name` is empty or longer than the maximum name length.
#[must_use = "the key must be used"]
pub fn key(name: &str) -> Key {
    Key::new(DEFAULT_NAMESPACE, KIND, Name::new(name).unwrap())
}

/// Builds the key of the named no-status resource.
///
/// # Panics
///
/// Panics when `name` is empty or longer than the maximum name length.
#[must_use = "the key must be used"]
pub fn no_status_key(name: &str) -> Key {
    Key::new(DEFAULT_NAMESPACE, NO_STATUS_KIND, Name::new(name).unwrap())
}

/// Builds the key of the named multi-failure resource.
///
/// # Panics
///
/// Panics when `name` is empty or longer than the maximum name length.
#[must_use = "the key must be used"]
pub fn pair_key(name: &str) -> Key {
    Key::new(DEFAULT_NAMESPACE, PAIR_KIND, Name::new(name).unwrap())
}

/// Builds a timestamp from milliseconds since boot.
#[must_use = "the timestamp must be used"]
pub const fn now(milliseconds: u64) -> Timestamp {
    Timestamp::new(milliseconds)
}

/// Builds a sample test resource.
#[must_use = "the resource must be used"]
pub fn sample() -> TestResource {
    let meta = Meta::new(key("sample"), Uid::new(7), now(10));

    TestResource::new(meta, TestSpec { value: 42 }, TestStatus { ready: true })
}

/// Rejects a zero value with the `Zero` reason.
///
/// # Errors
///
/// Returns [`ValidationErrors`] when the spec is the wrong type or its value is zero.
pub fn validate(
    spec: &(dyn Any + Send + Sync),
    _context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    let spec = spec
        .downcast_ref::<TestSpec>()
        .ok_or_else(|| ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch")))?;
    let mut errors = ValidationErrors::new();
    if spec.value == 0 {
        errors.push(ValidationError::new(
            FieldPath::new("value"),
            Reason::new("Zero"),
        ));
    }

    errors.finish()
}

/// Accepts every spec of the no-status kind.
///
/// # Errors
///
/// Returns [`ValidationErrors`] when the spec is the wrong type.
pub fn accept(
    spec: &(dyn Any + Send + Sync),
    _context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    spec.downcast_ref::<NoStatusSpec>()
        .map(|_spec| ())
        .ok_or_else(|| {
            ValidationErrors::from(ValidationError::new(
                FieldPath::new("spec"),
                Reason::new("TypeMismatch"),
            ))
        })
}

/// Rejects a zero value with two distinct failures.
///
/// # Errors
///
/// Returns [`ValidationErrors`] when the spec is the wrong type or its value is zero.
pub fn validate_pair(
    spec: &(dyn Any + Send + Sync),
    _context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    let spec = spec
        .downcast_ref::<PairSpec>()
        .ok_or_else(|| ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch")))?;
    let mut errors = ValidationErrors::new();
    if spec.value == 0 {
        errors.push(ValidationError::new(
            FieldPath::new("value"),
            Reason::new("Zero"),
        ));
        errors.push(ValidationError::new(
            FieldPath::new("value"),
            Reason::new("MustBePositive"),
        ));
    }

    errors.finish()
}
