//! Alphabetically ordered serialization for OCI model types.

use alloc::collections::BTreeMap;

use serde::ser::SerializeMap as _;
use serde::{Serialize, Serializer};

use super::{Annotations, Descriptor, Manifest, Platform};

impl Serialize for Manifest {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let fields = [
            self.annotations
                .as_ref()
                .map(|annotations| ("annotations", FieldValue::Annotations(annotations))),
            self.config
                .as_ref()
                .map(|config| ("config", FieldValue::Descriptor(config))),
            self.layers
                .as_deref()
                .map(|layers| ("layers", FieldValue::Descriptors(layers))),
            self.manifests
                .as_deref()
                .map(|manifests| ("manifests", FieldValue::Descriptors(manifests))),
            self.media_type
                .as_deref()
                .map(|media_type| ("mediaType", FieldValue::Str(media_type))),
            self.schema_version
                .map(|schema_version| ("schemaVersion", FieldValue::U32(schema_version))),
        ];

        serialize_fields(serializer, fields.into_iter().flatten(), &self.extra)
    }
}

impl Serialize for Descriptor {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let fields = [
            self.annotations
                .as_ref()
                .map(|annotations| ("annotations", FieldValue::Annotations(annotations))),
            Some(("digest", FieldValue::Str(&self.digest))),
            self.media_type
                .as_deref()
                .map(|media_type| ("mediaType", FieldValue::Str(media_type))),
            self.platform
                .as_ref()
                .map(|platform| ("platform", FieldValue::Platform(platform))),
            self.size.map(|size| ("size", FieldValue::U64(size))),
        ];

        serialize_fields(serializer, fields.into_iter().flatten(), &self.extra)
    }
}

impl Serialize for Platform {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let fields = [
            self.architecture
                .as_deref()
                .map(|architecture| ("architecture", FieldValue::Str(architecture))),
            self.os.as_deref().map(|os| ("os", FieldValue::Str(os))),
        ];

        serialize_fields(serializer, fields.into_iter().flatten(), &self.extra)
    }
}

enum FieldValue<'a> {
    Annotations(&'a Annotations),
    Descriptor(&'a Descriptor),
    Descriptors(&'a [Descriptor]),
    Platform(&'a Platform),
    Str(&'a str),
    U32(u32),
    U64(u64),
}

impl Serialize for FieldValue<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match *self {
            Self::Annotations(annotations) => annotations.serialize(serializer),
            Self::Descriptor(descriptor) => descriptor.serialize(serializer),
            Self::Descriptors(descriptors) => descriptors.serialize(serializer),
            Self::Platform(platform) => platform.serialize(serializer),
            Self::Str(value) => value.serialize(serializer),
            Self::U32(value) => value.serialize(serializer),
            Self::U64(value) => value.serialize(serializer),
        }
    }
}

fn serialize_fields<'a, S, I>(
    serializer: S,
    fields: I,
    extra: &'a BTreeMap<String, serde_json::Value>,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    I: IntoIterator<Item = (&'static str, FieldValue<'a>)>,
{
    let mut map = serializer.serialize_map(None)?;
    let mut extras = extra.iter().peekable();
    for (key, value) in fields {
        while let Some((extra_key, extra_value)) =
            extras.next_if(|&(extra_key, _)| extra_key.as_str() < key)
        {
            map.serialize_entry(extra_key, extra_value)?;
        }
        map.serialize_entry(key, &value)?;
    }
    for (key, value) in extras {
        map.serialize_entry(key, value)?;
    }
    map.end()
}
