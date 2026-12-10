//! Link definition lookup tests.

#[cfg(test)]
mod tests {
    use net_resource::definition::{DEFINITIONS, LINK};
    use net_resource::model::{LinkSpec, LinkStatus};
    use reconcile_core::definition::ColumnValue;
    use reconcile_core::registry::Registry;

    #[test]
    fn registry_resolves_every_link_name() {
        // ARRANGE
        let registry = Registry::new(DEFINITIONS);

        // ACT
        let by_kind = registry.by_kind(LINK.api_version, LINK.kind);
        let by_plural = registry.by_name("links");
        let by_singular = registry.by_name("link");
        let by_short = registry.by_name("ln");

        // ASSERT
        assert_eq!(by_kind.map(|definition| definition.kind), Some(LINK.kind));
        assert_eq!(by_plural.map(|definition| definition.kind), Some(LINK.kind));
        assert_eq!(
            by_singular.map(|definition| definition.kind),
            Some(LINK.kind)
        );
        assert_eq!(by_short.map(|definition| definition.kind), Some(LINK.kind));
        assert_eq!(LINK.print_columns.len(), 2);
    }

    #[test]
    fn print_columns_read_the_ready_and_admin_flags() {
        // ARRANGE
        assert_eq!(LINK.print_columns.len(), 2);
        let status = LinkStatus::default();

        // ACT
        let ready = (LINK.print_columns[0].value)(&status);
        let admin = (LINK.print_columns[1].value)(&status);

        // ASSERT
        assert_eq!(ready, ColumnValue::Bool(false));
        assert_eq!(admin, ColumnValue::Bool(false));
    }

    #[test]
    fn print_columns_render_a_foreign_type_as_unknown() {
        // ARRANGE
        assert_eq!(LINK.print_columns.len(), 2);
        let foreign = LinkSpec::default();

        // ACT
        let ready = (LINK.print_columns[0].value)(&foreign);
        let admin = (LINK.print_columns[1].value)(&foreign);

        // ASSERT
        assert_eq!(ready, ColumnValue::Text("?"));
        assert_eq!(admin, ColumnValue::Text("?"));
    }
}
