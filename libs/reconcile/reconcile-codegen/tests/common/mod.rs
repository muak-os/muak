//! Shared definition fixtures and expected generated output.

#![cfg(test)]

/// Definition fixture matching the network Link contract.
pub(crate) const LINK_DEFINITION: &str = r#"api_version = "muak.dev/v1"

[[definition]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
short_names = ["ln"]
status = true
conditions = true
cardinality = "many"

[definition.name_schema]
type = "string"
minLength = 1
maxLength = 15
forbiddenCharacters = "/:"
forbidWhitespace = true
not = { enum = [".", ".."] }

[definition.spec_schema]
type = "object"
additionalProperties = false
required = ["type"]

[definition.spec_schema.properties.type]
type = "string"
enum = ["dummy"]

[definition.spec_schema.properties.up]
type = "boolean"
default = false

[definition.spec_schema.properties.mtu]
type = "integer"
minimum = 576
maximum = 65535

[definition.status_schema]
type = "object"
additionalProperties = false

[definition.status_schema.properties.ready]
type = "boolean"

[definition.status_schema.properties.exists]
type = "boolean"

[definition.status_schema.properties.admin]
type = "boolean"

[definition.status_schema.properties.mtu]
type = "integer"

[[definition.print_columns]]
name = "Ready"
path = "status.ready"

[[definition.print_columns]]
name = "Admin"
path = "status.admin"
"#;

/// Definition fixture covering nested types, defaults, and additional properties.
pub(crate) const WIDGET_DEFINITION: &str = r#"api_version = "muak.dev/v1"

[[definition]]
api_version = "example.muak.dev/v1"
kind = "Widget"
plural = "widgets"
singular = "widget"
short_names = ["wd"]
status = true
cardinality = "many"

[definition.spec_schema]
type = "object"
additionalProperties = true
required = ["name"]

[definition.spec_schema.properties.name]
type = "string"

[definition.spec_schema.properties.mode]
type = "string"
enum = ["fast", "slow"]
default = "slow"

[definition.spec_schema.properties.retries]
type = "integer"
default = 3

[definition.spec_schema.properties.ratio]
type = "number"
default = 1.5

[definition.spec_schema.properties.tags]
type = "array"
items = { type = "string" }
default = ["a", "b"]

[definition.spec_schema.properties.nested]
type = "object"
additionalProperties = false
properties = { enabled = { type = "boolean", default = true }, label = { type = "string" } }

[definition.spec_schema.properties.settings]
type = "object"
additionalProperties = false
default = { enabled = true, labels = ["x"] }
properties = { enabled = { type = "boolean", default = true }, labels = { type = "array", items = { type = "string" } } }

[definition.spec_schema.properties.items]
type = "array"
items = { type = "object", additionalProperties = false, required = ["id"], properties = { id = { type = "integer" }, tags = { type = "array", items = { type = "array", items = { type = "string" } } } } }

[definition.status_schema]
type = "object"
additionalProperties = false
properties = { state = { type = "string", enum = ["ok", "bad"] } }
"#;

/// Definition fixture with Link and Thing for selector coverage.
pub(crate) const MULTI_DEFINITION: &str = r#"api_version = "muak.dev/v1"

[[definition]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
short_names = ["ln"]
status = true
conditions = true

[definition.spec_schema]
type = "object"
additionalProperties = false
required = ["type"]

[definition.spec_schema.properties.type]
type = "string"
enum = ["dummy"]

[definition.status_schema]
type = "object"
additionalProperties = false
properties = { ready = { type = "boolean" } }

[[definition]]
api_version = "example.muak.dev/v1"
kind = "Thing"
plural = "things"
singular = "thing"
short_names = ["th"]

[definition.spec_schema]
type = "object"
additionalProperties = false
properties = { count = { type = "integer" } }
"#;

/// Definition fixture with two kinds sharing a short alias.
pub(crate) const AMBIGUOUS_DEFINITION: &str = r#"api_version = "muak.dev/v1"

[[definition]]
api_version = "example.muak.dev/v1"
kind = "Alpha"
plural = "alphas"
singular = "alpha"
short_names = ["dup"]

[definition.spec_schema]
type = "object"

[[definition]]
api_version = "example.muak.dev/v1"
kind = "Beta"
plural = "betas"
singular = "beta"
short_names = ["dup"]

[definition.spec_schema]
type = "object"
"#;

/// Definition fixture with camelCase, kebab-case, and uppercase schema names.
pub(crate) const NORMALIZED_DEFINITION: &str = r#"api_version = "muak.dev/v1"

[[definition]]
api_version = "example.muak.dev/v1"
kind = "Thing"
plural = "things"
singular = "thing"

[definition.spec_schema]
type = "object"
additionalProperties = false
properties = { camelCase = { type = "string" }, "kebab-case" = { type = "integer" }, UPPER_NAME = { type = "boolean" }, type = { type = "string", enum = ["fast-mode", "UPPER_VALUE"] } }
"#;

/// Expected generated output for the Link fixture.
pub(crate) const LINK_GENERATED: &str = include_str!("../fixtures/link.generated.rs");

/// Expected generated output for the Widget fixture.
pub(crate) const WIDGET_GENERATED: &str = include_str!("../fixtures/widget.generated.rs");

/// Expected generated output for the normalized identifier fixture.
pub(crate) const NORMALIZED_GENERATED: &str = include_str!("../fixtures/normalized.generated.rs");
