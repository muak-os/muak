# Generated fixture round-trip checks

The generated fixture files compile as standalone Rust modules and round-trip with `serde_json`.

```rust
# #[path = "../tests/fixtures/link.generated.rs"]
# pub mod link_generated;
use link_generated::link::{LinkSpec, LinkSpecType};

fn main() {
    let minimal = serde_json::json!({"type": "dummy"});
    let expected = serde_json::json!({"type": "dummy", "up": false});
    let spec: LinkSpec = serde_json::from_value(minimal).unwrap();
    let text = serde_json::to_string(&spec).unwrap();
    assert_eq!(spec.type_, LinkSpecType::Dummy);
    assert!(!spec.up);
    assert_eq!(spec.mtu, None);
    assert_eq!(text, "{\"type\":\"dummy\",\"up\":false}");
    let serialized = serde_json::to_value(&spec).unwrap();
    let roundtrip: LinkSpec = serde_json::from_value(serialized.clone()).unwrap();
    assert_eq!(serialized, expected);
    assert_eq!(roundtrip, spec);
    assert_eq!(link_generated::link::KIND, "Link");
}
```

```rust
# #[path = "../tests/fixtures/link.generated.rs"]
# pub mod link_generated;
use link_generated::link::{LinkConditionStatus, LinkStatus};

fn main() {
    let status_json = serde_json::json!({
        "ready": true,
        "mtu": 1500_i64,
        "conditions": [{
            "type": "Ready",
            "status": "Unknown",
            "reason": "Pending",
            "message": "waiting",
            "observed_generation": 3_i64,
            "last_transition_time": 1_700_000_000_i64
        }]
    });
    let status: LinkStatus = serde_json::from_value(status_json.clone()).unwrap();
    let condition = &status.conditions[0];
    assert_eq!(status.ready, Some(true));
    assert_eq!(status.exists, None);
    assert_eq!(status.admin, None);
    assert_eq!(status.mtu, Some(1500_i64));
    assert_eq!(condition.type_, "Ready");
    assert_eq!(condition.status, LinkConditionStatus::Unknown);
    assert_eq!(condition.reason, "Pending");
    assert_eq!(condition.message, "waiting");
    assert_eq!(condition.observed_generation, 3_i64);
    assert_eq!(condition.last_transition_time, 1_700_000_000_i64);
    let serialized = serde_json::to_value(&status).unwrap();
    let roundtrip: LinkStatus = serde_json::from_value(serialized.clone()).unwrap();
    assert_eq!(serialized, status_json);
    assert_eq!(roundtrip, status);
    for (variant, expected) in [
        (LinkConditionStatus::True, "\"True\""),
        (LinkConditionStatus::False, "\"False\""),
        (LinkConditionStatus::Unknown, "\"Unknown\""),
    ] {
        let encoded = serde_json::to_string(&variant).unwrap();
        assert_eq!(encoded, expected);
        let decoded: LinkConditionStatus = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, variant);
    }
}
```

```rust
# #[path = "../tests/fixtures/widget.generated.rs"]
# pub mod widget_generated;
use widget_generated::widget::{WidgetSpec, WidgetSpecMode};

fn main() {
    let minimal = serde_json::json!({"name": "w"});
    let rich = serde_json::json!({
        "name": "w",
        "mode": "fast",
        "retries": 5_i64,
        "ratio": 2.5_f64,
        "tags": ["x"],
        "nested": {"enabled": false, "label": "n"},
        "settings": {"enabled": false, "labels": ["y"]},
        "items": [{"id": 1_i64, "tags": [["a"]]}],
        "custom": {"scalar": 1_i64, "list": [true, null]}
    });
    let strict_unknown = serde_json::json!({
        "name": "w",
        "nested": {"enabled": true, "ghost": 1_i64}
    });
    let defaults: WidgetSpec = serde_json::from_value(minimal).unwrap();
    let spec: WidgetSpec = serde_json::from_value(rich.clone()).unwrap();
    let strict_error = serde_json::from_value::<WidgetSpec>(strict_unknown).unwrap_err();
    let extra_allowed: WidgetSpec =
        serde_json::from_value(serde_json::json!({"name": "w", "ghost": 1_i64})).unwrap();
    assert_eq!(defaults.name, "w");
    assert_eq!(defaults.mode, WidgetSpecMode::Slow);
    assert_eq!(defaults.retries, 3_i64);
    assert_eq!(defaults.ratio, 1.5_f64);
    assert_eq!(defaults.tags, vec![String::from("a"), String::from("b")]);
    assert_eq!(defaults.nested, None);
    assert_eq!(defaults.items, None);
    assert!(defaults.settings.enabled);
    assert_eq!(defaults.settings.labels, Some(vec![String::from("x")]));
    assert!(defaults.extra.is_empty());
    assert_eq!(spec.mode, WidgetSpecMode::Fast);
    assert_eq!(spec.retries, 5_i64);
    assert_eq!(spec.ratio, 2.5_f64);
    assert_eq!(spec.tags, vec![String::from("x")]);
    let nested = spec.nested.as_ref().unwrap();
    assert!(!nested.enabled);
    assert_eq!(nested.label.as_deref(), Some("n"));
    assert!(!spec.settings.enabled);
    assert_eq!(spec.settings.labels, Some(vec![String::from("y")]));
    assert_eq!(spec.items.as_ref().unwrap()[0].id, 1_i64);
    assert_eq!(
        spec.items.as_ref().unwrap()[0].tags,
        Some(vec![vec![String::from("a")]])
    );
    assert_eq!(spec.extra.get("custom"), rich.get("custom"));
    let serialized = serde_json::to_value(&spec).unwrap();
    let roundtrip: WidgetSpec = serde_json::from_value(serialized.clone()).unwrap();
    assert_eq!(serialized, rich);
    assert_eq!(roundtrip, spec);
    assert!(strict_error.to_string().contains("unknown field"));
    assert_eq!(
        extra_allowed.extra.get("ghost"),
        Some(&serde_json::Value::from(1_i64))
    );
    assert_eq!(widget_generated::widget::KIND, "Widget");
}
```

```rust
# #[path = "../tests/fixtures/normalized.generated.rs"]
# pub mod normalized_generated;
use normalized_generated::thing::{ThingSpec, ThingSpecType};

fn main() {
    let wire = serde_json::json!({
        "camelCase": "x",
        "kebab-case": 7_i64,
        "UPPER_NAME": true,
        "type": "UPPER_VALUE"
    });
    let spec: ThingSpec = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(spec.camel_case.as_deref(), Some("x"));
    assert_eq!(spec.kebab_case, Some(7_i64));
    assert_eq!(spec.upper_name, Some(true));
    assert_eq!(spec.type_, Some(ThingSpecType::UpperValue));
    let serialized = serde_json::to_value(&spec).unwrap();
    let roundtrip: ThingSpec = serde_json::from_value(serialized.clone()).unwrap();
    assert_eq!(serialized, wire);
    assert_eq!(roundtrip, spec);
    assert_eq!(normalized_generated::thing::KIND, "Thing");
}
```
