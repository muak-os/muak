//! Name validation and key equality and ordering tests.

#[cfg(test)]
mod tests {
    use reconcile_core::key::{Key, Kind, Name, NameError, Namespace};

    #[test]
    fn valid_name_is_accepted() {
        // ARRANGE
        let value = "muak-dummy0";

        // ACT
        let name = Name::new(value).unwrap();

        // ASSERT
        assert_eq!(name.as_str(), value);
    }

    #[test]
    fn empty_name_is_rejected() {
        // ARRANGE
        let value = "";

        // ACT
        let result = Name::new(value);

        // ASSERT
        assert_eq!(result, Err(NameError::Empty));
    }

    #[test]
    fn maximum_length_name_is_accepted() {
        // ARRANGE
        let value = "a".repeat(63);

        // ACT
        let name = Name::new(&value).unwrap();

        // ASSERT
        assert_eq!(name.as_str(), value);
    }

    #[test]
    fn overlength_name_is_rejected() {
        // ARRANGE
        let value = "a".repeat(64);

        // ACT
        let result = Name::new(&value);

        // ASSERT
        assert_eq!(result, Err(NameError::TooLong));
    }

    #[test]
    fn multibyte_name_length_is_counted_in_bytes() {
        // ARRANGE
        let accepted = "é".repeat(31);
        let rejected = "é".repeat(32);

        // ACT
        let accepted_name = Name::new(&accepted);
        let rejected_name = Name::new(&rejected);

        // ASSERT
        assert_eq!(
            accepted_name.map(|name| name.as_str().to_owned()),
            Ok(accepted)
        );
        assert_eq!(rejected_name, Err(NameError::TooLong));
    }

    #[test]
    fn equal_keys_compare_equal() {
        // ARRANGE
        let left = Key::new(
            Namespace::new("default"),
            Kind::new("Link"),
            Name::new("muak-dummy0").unwrap(),
        );
        let right = Key::new(
            Namespace::new("default"),
            Kind::new("Link"),
            Name::new("muak-dummy0").unwrap(),
        );

        // ACT
        let equal = left == right;

        // ASSERT
        assert!(equal);
    }

    #[test]
    fn keys_order_by_namespace_then_kind_then_name() {
        // ARRANGE
        let make = |namespace: &'static str, kind: &'static str, name: &str| {
            Key::new(
                Namespace::new(namespace),
                Kind::new(kind),
                Name::new(name).unwrap(),
            )
        };
        let base = make("alpha", "Kind", "name");
        let later_namespace = make("beta", "Kind", "name");
        let later_kind = make("alpha", "Later", "name");
        let later_name = make("alpha", "Kind", "other");

        // ACT
        let namespace_order = base.cmp(&later_namespace);
        let kind_order = base.cmp(&later_kind);
        let name_order = base.cmp(&later_name);

        // ASSERT
        assert!(namespace_order.is_lt());
        assert!(kind_order.is_lt());
        assert!(name_order.is_lt());
    }
}
