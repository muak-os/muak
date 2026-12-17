//! Startup document loading tests.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use reconciled::load_documents;
    use tempfile::TempDir;

    #[test]
    fn missing_file_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("resources.toml");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn empty_file_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn whitespace_only_file_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "  \n\t\n");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn api_version_without_tables_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "api_version = \"muak.dev/v1\"\n");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn malformed_toml_reports_the_codec_parse_error() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "api_version = \"muak.dev/v1\"\n[[link]\n");

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to parse"));
        assert!(rendered.contains(&path.display().to_string()));
        assert!(rendered.contains("parse error:"));
    }

    #[test]
    fn unknown_table_reports_the_codec_error_text() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(
            dir.path(),
            "api_version = \"muak.dev/v1\"\n[[link]]\nname = \"wan\"\n",
        );

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("unknown table link"));
        assert!(rendered.contains(&path.display().to_string()));
    }

    #[test]
    fn missing_api_version_is_rejected() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "[[link]]\nname = \"wan\"\n");

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("missing api_version"));
    }

    fn write_source(dir: &Path, source: &str) -> PathBuf {
        let path = dir.join("resources.toml");
        fs::write(&path, source).unwrap();

        path
    }
}
