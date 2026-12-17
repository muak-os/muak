//! TOML spec decoding for links.

use core::any::Any;

use reconcile_core::definition::{ValidationError, ValidationErrors};
use reconcile_core::text::{FieldPath, Reason};
use reconcile_toml::fields;

use crate::{LinkSpec, LinkType, rules};

pub(crate) fn decode(table: &toml::Table) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
    let mut errors = ValidationErrors::new();
    fields::reject_unknown_toml(table, &["type", "up", "mtu"], &mut errors);
    let type_ = decode_type(table, &mut errors);
    let up = decode_up(table, &mut errors);
    let mtu = decode_mtu(table, &mut errors);
    rules::validate_mtu(mtu, &mut errors);
    errors.finish()?;

    Ok(Box::new(LinkSpec { type_, up, mtu }))
}

fn decode_type(table: &toml::Table, errors: &mut ValidationErrors) -> LinkType {
    let Some(value) = table.get("type") else {
        errors.push(failure("type", "missing field"));
        return LinkType::Dummy;
    };
    let Some(value) = value.as_str() else {
        errors.push(failure("type", "expected a string"));
        return LinkType::Dummy;
    };

    if value == "dummy" {
        LinkType::Dummy
    } else {
        errors.push(failure("type", "unsupported type"));
        LinkType::Dummy
    }
}

fn decode_up(table: &toml::Table, errors: &mut ValidationErrors) -> bool {
    let Some(value) = table.get("up") else {
        return false;
    };
    let Some(up) = value.as_bool() else {
        errors.push(failure("up", "expected a boolean"));
        return false;
    };

    up
}

fn decode_mtu(table: &toml::Table, errors: &mut ValidationErrors) -> Option<u32> {
    let value = table.get("mtu")?;
    let Some(value) = value.as_integer() else {
        errors.push(failure("mtu", "expected an integer"));
        return None;
    };
    let Ok(mtu) = u32::try_from(value) else {
        errors.push(failure("mtu", "out of range"));
        return None;
    };

    Some(mtu)
}

const fn failure(field: &'static str, reason: &'static str) -> ValidationError {
    ValidationError::new(FieldPath::new(field), Reason::new(reason))
}

#[cfg(test)]
mod tests {
    use core::any::TypeId;

    use reconcile_core::definition::ValidationErrors;
    use reconcile_toml::specs::SpecDecoder as _;
    use toml::Table;

    use crate::{LinkDecoder, LinkSpec, LinkType};

    fn table(source: &str) -> Table {
        toml::from_str(source).unwrap()
    }

    fn rendered(errors: &ValidationErrors) -> Vec<(String, String)> {
        errors
            .iter()
            .map(|error| {
                (
                    error.field.as_str().to_owned(),
                    error.reason.as_str().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn decoder_type_id_matches_link_spec() {
        // ARRANGE
        let decoder = LinkDecoder;

        // ACT
        let type_id = decoder.type_id();

        // ASSERT
        assert_eq!(type_id, TypeId::of::<LinkSpec>());
    }

    #[test]
    fn decodes_full_spec() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = \"dummy\"\nup = true\nmtu = 1500");

        // ACT
        let spec = decoder.decode(&table).unwrap();

        // ASSERT
        assert_eq!(
            spec.downcast_ref::<LinkSpec>(),
            Some(&LinkSpec {
                type_: LinkType::Dummy,
                up: true,
                mtu: Some(1500),
            })
        );
    }

    #[test]
    fn decodes_defaults() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = \"dummy\"");

        // ACT
        let spec = decoder.decode(&table).unwrap();

        // ASSERT
        assert_eq!(
            spec.downcast_ref::<LinkSpec>(),
            Some(&LinkSpec {
                type_: LinkType::Dummy,
                up: false,
                mtu: None,
            })
        );
    }

    #[test]
    fn missing_type_is_rejected() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("up = true");

        // ACT
        let errors = decoder.decode(&table).expect_err("missing type");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![(String::from("type"), String::from("missing field"))]
        );
    }

    #[test]
    fn non_string_type_is_rejected() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = 1");

        // ACT
        let errors = decoder.decode(&table).expect_err("non string type");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![(String::from("type"), String::from("expected a string"))]
        );
    }

    #[test]
    fn unsupported_type_is_rejected() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = \"ethernet\"");

        // ACT
        let errors = decoder.decode(&table).expect_err("unsupported type");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![(String::from("type"), String::from("unsupported type"))]
        );
    }

    #[test]
    fn wrong_field_types_are_collected() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = \"dummy\"\nup = \"yes\"\nmtu = \"1500\"");

        // ACT
        let errors = decoder.decode(&table).expect_err("invalid fields");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![
                (String::from("up"), String::from("expected a boolean")),
                (String::from("mtu"), String::from("expected an integer")),
            ]
        );
    }

    #[test]
    fn negative_and_oversized_mtus_are_out_of_range() {
        // ARRANGE
        let decoder = LinkDecoder;
        let negative = table("type = \"dummy\"\nmtu = -1");
        let oversized = table("type = \"dummy\"\nmtu = 4294967296");

        // ACT
        let negative_errors = decoder.decode(&negative).expect_err("negative mtu");
        let oversized_errors = decoder.decode(&oversized).expect_err("oversized mtu");

        // ASSERT
        assert_eq!(
            rendered(&negative_errors),
            vec![(String::from("mtu"), String::from("out of range"))]
        );
        assert_eq!(
            rendered(&oversized_errors),
            vec![(String::from("mtu"), String::from("out of range"))]
        );
    }

    #[test]
    fn invalid_mtu_range_is_rejected() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = \"dummy\"\nmtu = 100");

        // ACT
        let errors = decoder.decode(&table).expect_err("invalid mtu range");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![(String::from("mtu"), String::from("OutOfRange"))]
        );
    }

    #[test]
    fn unknown_fields_are_rejected() {
        // ARRANGE
        let decoder = LinkDecoder;
        let table = table("type = \"dummy\"\nextra = true\nother = 2");

        // ACT
        let errors = decoder.decode(&table).expect_err("unknown fields");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![
                (String::from("extra"), String::from("unknown field")),
                (String::from("other"), String::from("unknown field")),
            ]
        );
    }
}
