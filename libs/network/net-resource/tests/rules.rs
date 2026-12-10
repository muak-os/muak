//! Link validation tests.

#[cfg(test)]
mod tests {
    use net_resource::model::{LinkKind, LinkSpec};
    use net_resource::rules;
    use reconcile_core::definition::{ValidationContext, ValidationError};
    use reconcile_core::key::{DEFAULT_NAMESPACE, Name};
    use reconcile_core::text::{FieldPath, Reason};

    fn context(name: &str) -> ValidationContext {
        ValidationContext::new(DEFAULT_NAMESPACE, Name::new(name).unwrap())
    }

    fn spec(mtu: Option<u32>) -> LinkSpec {
        LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu,
        }
    }

    #[test]
    fn valid_dummy_link_is_accepted() {
        // ARRANGE
        let spec = spec(Some(1500));
        let context = context("muak-dummy0");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn invalid_interface_name_is_rejected() {
        // ARRANGE
        let spec = spec(Some(1500));
        let context = context("interface-name16");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(
            result,
            Err(ValidationError::new(
                FieldPath::new("name"),
                Reason::new("InvalidInterfaceName"),
            ))
        );
    }

    #[test]
    fn mtu_below_the_minimum_is_rejected() {
        // ARRANGE
        let spec = spec(Some(575));
        let context = context("muak-dummy0");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(result, Err(out_of_range()));
    }

    #[test]
    fn mtu_above_the_maximum_is_rejected() {
        // ARRANGE
        let spec = spec(Some(0x1_0000));
        let context = context("muak-dummy0");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(result, Err(out_of_range()));
    }

    #[test]
    fn mtu_lower_bound_is_accepted() {
        // ARRANGE
        let spec = spec(Some(576));
        let context = context("muak-dummy0");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn mtu_upper_bound_is_accepted() {
        // ARRANGE
        let spec = spec(Some(0xFFFF));
        let context = context("muak-dummy0");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn wrong_spec_type_is_rejected() {
        // ARRANGE
        let spec = 42_u32;
        let context = context("muak-dummy0");

        // ACT
        let result = rules::link(&spec, &context);

        // ASSERT
        assert_eq!(
            result,
            Err(ValidationError::new(
                FieldPath::new("spec"),
                Reason::new("TypeMismatch"),
            ))
        );
    }

    fn out_of_range() -> ValidationError {
        ValidationError::new(FieldPath::new("mtu"), Reason::new("OutOfRange"))
    }
}
