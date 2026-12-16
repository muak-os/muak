//! Name validation and key equality and ordering tests.

#[cfg(test)]
mod tests {
    use reconcile_core::key::{Key, Kind, Name, NameError};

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
        let left = Key::new(Kind::new("Link"), Name::new("muak-dummy0").unwrap());
        let right = Key::new(Kind::new("Link"), Name::new("muak-dummy0").unwrap());

        // ACT
        let equal = left == right;

        // ASSERT
        assert!(equal);
    }

    #[test]
    fn keys_order_by_kind_then_name() {
        // ARRANGE
        let make =
            |kind: &'static str, name: &str| Key::new(Kind::new(kind), Name::new(name).unwrap());
        let base = make("Kind", "name");
        let later_kind = make("Later", "name");
        let later_name = make("Kind", "other");
        let later_kind_lower_name = make("Later", "aaa");

        // ACT
        let kind_order = base.cmp(&later_kind);
        let name_order = base.cmp(&later_name);
        let kind_dominates = base.cmp(&later_kind_lower_name);

        // ASSERT
        assert!(kind_order.is_lt());
        assert!(name_order.is_lt());
        assert!(kind_dominates.is_lt());
    }
}
