//! Shared fixtures for the API integration tests.

use core::any::{Any, TypeId};

use reconcile_api::api::StoreService;
use reconcile_api::specs::{JsonError, SpecJson, StatusJson};
use reconcile_api::wire::DocumentJson;
use reconcile_core::any::Factory;
use reconcile_core::definition::{Definition, ValidationContext, ValidationError};
use reconcile_core::impl_any_resource;
use reconcile_core::key::{ApiVersion, DEFAULT_NAMESPACE, Key, Kind, Name};
use reconcile_core::meta::{Meta, Timestamp};
use reconcile_core::registry::Registry;
use reconcile_core::resource::Resource;
use reconcile_core::text::{FieldPath, Reason};
use reconcile_store::document::Document;
use reconcile_store::in_memory::MemoryStore;
use serde_json::{Value, json};

pub const API_VERSION: ApiVersion = ApiVersion::new("muak.dev/v1");
pub const KIND: Kind = Kind::new("Test");
pub const FINALIZER: &str = "muak.dev/test";

pub const VALUE: FieldPath = FieldPath::new("value");
pub const SPEC: FieldPath = FieldPath::new("spec");
pub const STATUS: FieldPath = FieldPath::new("status");
pub const READY: FieldPath = FieldPath::new("ready");
pub const EXPECTED_INTEGER: Reason = Reason::new("ExpectedInteger");
pub const EXPECTED_BOOLEAN: Reason = Reason::new("ExpectedBoolean");
pub const TYPE_MISMATCH: Reason = Reason::new("TypeMismatch");

pub const TEST_DEFINITION: Definition = Definition {
    api_version: API_VERSION,
    kind: KIND,
    plural: "tests",
    singular: "test",
    short_names: &["ts"],
    spec_type: TypeId::of::<TestSpec>(),
    status_type: TypeId::of::<TestStatus>(),
    make: <TestResource as Factory>::make,
    set_spec: <TestResource as Factory>::set_spec,
    set_status: <TestResource as Factory>::set_status,
    validate,
    print_columns: &[],
    status: true,
    deprecated: false,
};

pub static DEFINITIONS: [Definition; 1] = [TEST_DEFINITION];
pub static TEST_SPEC_JSON: TestSpecJson = TestSpecJson;
pub static TEST_STATUS_JSON: TestStatusJson = TestStatusJson;
pub static SPECS: [&dyn SpecJson; 1] = [&TEST_SPEC_JSON];
pub static STATUSES: [&dyn StatusJson; 1] = [&TEST_STATUS_JSON];
pub static FINALIZERS: [&str; 1] = [FINALIZER];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestSpec {
    pub value: u32,
}

#[derive(Clone, Debug, Default)]
pub struct TestStatus {
    pub ready: bool,
}

#[derive(Clone)]
pub struct TestResource {
    pub meta: Meta,
    pub spec: TestSpec,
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

pub struct TestSpecJson;

pub struct TestStatusJson;

impl SpecJson for TestSpecJson {
    fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError> {
        let value = value
            .get(VALUE.as_str())
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| JsonError::new(VALUE, EXPECTED_INTEGER))?;

        Ok(Box::new(TestSpec { value }))
    }

    fn encode(&self, spec: &dyn Any) -> Result<Value, JsonError> {
        let spec = spec
            .downcast_ref::<TestSpec>()
            .ok_or_else(|| JsonError::new(SPEC, TYPE_MISMATCH))?;

        Ok(json!({ "value": spec.value }))
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<TestSpec>()
    }
}

impl StatusJson for TestStatusJson {
    fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError> {
        let ready = value
            .get(READY.as_str())
            .and_then(Value::as_bool)
            .ok_or_else(|| JsonError::new(READY, EXPECTED_BOOLEAN))?;

        Ok(Box::new(TestStatus { ready }))
    }

    fn encode(&self, status: &dyn Any) -> Result<Value, JsonError> {
        let status = status
            .downcast_ref::<TestStatus>()
            .ok_or_else(|| JsonError::new(STATUS, TYPE_MISMATCH))?;

        Ok(json!({ "ready": status.ready }))
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<TestStatus>()
    }
}

/// Returns the registry holding the test definition.
#[must_use = "the registry is needed to build a store"]
pub fn registry() -> Registry {
    Registry::new(&DEFINITIONS)
}

/// Returns an in-memory service over the test registry.
#[must_use = "the service is needed to exercise the API"]
pub fn service() -> StoreService<MemoryStore> {
    StoreService::new(MemoryStore::new(registry()))
}

/// Builds the key of a test resource in the default namespace.
///
/// # Panics
///
/// Panics when `name` is not a valid resource name.
#[must_use = "the key addresses a stored resource"]
pub fn key(name: &str) -> Key {
    Key::new(DEFAULT_NAMESPACE, KIND, Name::new(name).unwrap())
}

/// Returns the timestamp a write is stamped with.
#[must_use = "the timestamp is passed to the service"]
pub const fn now(milliseconds: u64) -> Timestamp {
    Timestamp::new(milliseconds)
}

/// Builds a stored document of the test kind.
///
/// # Panics
///
/// Panics when `name` is not a valid resource name.
#[must_use = "the document is passed to the service"]
pub fn document(name: &str, value: u32) -> Document {
    Document::new(
        API_VERSION,
        KIND,
        Name::new(name).unwrap(),
        TestSpec { value },
    )
}

/// Builds the JSON document for a test resource.
#[must_use = "the document is passed to the client"]
pub fn document_json(name: &str, value: u32) -> DocumentJson {
    DocumentJson {
        api_version: API_VERSION.as_str().to_owned(),
        kind: KIND.as_str().to_owned(),
        name: name.to_owned(),
        spec: json!({ "value": value }),
    }
}

/// Validates a test resource spec.
///
/// # Errors
///
/// Returns a validation error when the spec is not a [`TestSpec`] or its
/// value is zero.
pub fn validate(spec: &dyn Any, _context: &ValidationContext) -> Result<(), ValidationError> {
    let spec = spec
        .downcast_ref::<TestSpec>()
        .ok_or_else(|| ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch")))?;

    if spec.value == 0 {
        return Err(ValidationError::new(
            FieldPath::new("value"),
            Reason::new("Zero"),
        ));
    }

    Ok(())
}
