//! Conversion from resource view tables to terminal tables.

use tui::table::Table;

/// Converts a resource view table into a terminal table.
pub(crate) fn tui_table(table: &reconcile_view::Table) -> Table {
    let headers = table.headers.iter().map(String::as_str).collect::<Vec<_>>();
    let mut rendered = Table::new().header(&headers);
    for row in &table.rows {
        let cells = row.iter().map(String::as_str).collect::<Vec<_>>();
        rendered = rendered.row(&cells);
    }

    rendered
}

#[cfg(test)]
mod tests {
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use super::tui_table;

    fn rendered(table: &reconcile_view::Table) -> String {
        let mut screen = Ansi::new(Vec::new(), Size::default());
        tui_table(table)
            .render(&mut screen, Theme::plain())
            .unwrap();

        String::from_utf8(screen.into_inner()).unwrap()
    }

    #[test]
    fn converts_headers_and_rows() {
        // ARRANGE
        let table = reconcile_view::Table {
            headers: vec![String::from("FIELD"), String::from("VALUE")],
            rows: vec![vec![String::from("NAME"), String::from("link0")]],
        };

        // ACT
        let output = rendered(&table);

        // ASSERT
        assert!(output.contains("FIELD"));
        assert!(output.contains("VALUE"));
        assert!(output.contains("NAME"));
        assert!(output.contains("link0"));
    }
}
