//! Validation rules for link specs.

use core::any::Any;

use reconcile_core::definition::{ValidationContext, ValidationError, ValidationErrors};
use reconcile_core::text::{FieldPath, Reason};

use crate::LinkSpec;

const MIN_MTU: u32 = 576;
const MAX_MTU: u32 = 0xFFFF;
const MAX_IFNAME_LEN: usize = 15;

/// Validates a link spec against the resource name.
///
/// # Errors
///
/// Returns every field failure found in the spec and name.
pub fn link(
    spec: &(dyn Any + Send + Sync),
    context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    let Some(spec) = spec.downcast_ref::<LinkSpec>() else {
        return Err(ValidationErrors::from(ValidationError::new(
            FieldPath::new("spec"),
            Reason::new("TypeMismatch"),
        )));
    };
    let mut errors = ValidationErrors::new();
    validate_name(context.name.as_str(), &mut errors);
    validate_mtu(spec.mtu, &mut errors);

    errors.finish()
}

/// Appends an `OutOfRange` failure when `mtu` is present and outside the allowed range.
pub(crate) fn validate_mtu(mtu: Option<u32>, errors: &mut ValidationErrors) {
    let Some(mtu) = mtu else {
        return;
    };
    if !(MIN_MTU..=MAX_MTU).contains(&mtu) {
        errors.push(ValidationError::new(
            FieldPath::new("mtu"),
            Reason::new("OutOfRange"),
        ));
    }
}

fn validate_name(name: &str, errors: &mut ValidationErrors) {
    if !is_interface_name(name) {
        errors.push(ValidationError::new(
            FieldPath::new("name"),
            Reason::new("InvalidInterfaceName"),
        ));
    }
}

fn is_interface_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_IFNAME_LEN
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains(':')
        && !name
            .bytes()
            .any(|byte| byte == 0x0B || byte.is_ascii_whitespace())
}

#[cfg(test)]
mod tests {
    use reconcile_core::definition::{ValidationContext, ValidationErrors};
    use reconcile_core::key::Name;

    use super::link;
    use crate::{LinkSpec, LinkType};

    fn context(name: &str) -> ValidationContext {
        ValidationContext::new(Name::new(name).unwrap())
    }

    fn spec(mtu: Option<u32>) -> LinkSpec {
        LinkSpec {
            type_: LinkType::Dummy,
            up: true,
            mtu,
        }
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
    fn valid_dummy_link_passes() {
        // ARRANGE
        let spec = spec(Some(1500));
        let base = context("muak-dummy0");
        let boundary_name = "a".repeat(15);
        let boundary = context(&boundary_name);

        // ACT
        let result = link(&spec, &base);
        let boundary_result = link(&spec, &boundary);

        // ASSERT
        assert_eq!(result, Ok(()));
        assert_eq!(boundary_result, Ok(()));
    }

    #[test]
    fn boundary_mtus_pass() {
        // ARRANGE
        let context = context("eth0");

        // ACT
        let low = link(&spec(Some(576)), &context);
        let high = link(&spec(Some(0xFFFF)), &context);

        // ASSERT
        assert_eq!(low, Ok(()));
        assert_eq!(high, Ok(()));
    }

    #[test]
    fn invalid_names_are_rejected() {
        // ARRANGE
        let spec = spec(None);
        let long = "a".repeat(16);
        let cases = [
            long.as_str(),
            ".",
            "..",
            "eth/0",
            "eth:0",
            "eth 0",
            "eth\t0",
            "eth\x0B0",
        ];

        // ACT
        let failures: Vec<_> = cases
            .iter()
            .map(|name| link(&spec, &context(name)).expect_err("invalid name"))
            .map(|errors| rendered(&errors))
            .collect();

        // ASSERT
        for failure in failures {
            assert_eq!(
                failure,
                vec![(String::from("name"), String::from("InvalidInterfaceName"))]
            );
        }
    }

    #[test]
    fn invalid_mtus_are_rejected() {
        // ARRANGE
        let context = context("eth0");

        // ACT
        let low = link(&spec(Some(575)), &context).expect_err("below minimum");
        let high = link(&spec(Some(0x1_0000)), &context).expect_err("above maximum");

        // ASSERT
        assert_eq!(
            rendered(&low),
            vec![(String::from("mtu"), String::from("OutOfRange"))]
        );
        assert_eq!(
            rendered(&high),
            vec![(String::from("mtu"), String::from("OutOfRange"))]
        );
    }

    #[test]
    fn name_and_mtu_failures_are_collected() {
        // ARRANGE
        let spec = spec(Some(100));
        let context = context("eth/0");

        // ACT
        let errors = link(&spec, &context).expect_err("invalid spec");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![
                (String::from("name"), String::from("InvalidInterfaceName")),
                (String::from("mtu"), String::from("OutOfRange")),
            ]
        );
    }

    #[test]
    fn wrong_spec_type_is_rejected() {
        // ARRANGE
        let wrong = 0_u32;
        let context = context("eth0");

        // ACT
        let errors = link(&wrong, &context).expect_err("wrong type");

        // ASSERT
        assert_eq!(
            rendered(&errors),
            vec![(String::from("spec"), String::from("TypeMismatch"))]
        );
    }
}
