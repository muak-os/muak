#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    #[test]
    fn runtime_sources_have_no_concrete_kind_logic() {
        // ARRANGE
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = source_files(&root);

        // ACT
        let violations = files
            .iter()
            .flat_map(|file| kind_violations(file))
            .collect::<Vec<_>>();

        // ASSERT
        assert_ne!(files.len(), 0);
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn runtime_sources_follow_house_rules() {
        // ARRANGE
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = source_files(&root);

        // ACT
        let violations = files
            .iter()
            .flat_map(|file| house_violations(file))
            .collect::<Vec<_>>();

        // ASSERT
        assert!(violations.is_empty(), "{violations:?}");
    }

    fn kind_violations(file: &Path) -> Vec<String> {
        let content = std::fs::read_to_string(file).unwrap().to_lowercase();
        let forbidden = ["link", "vm", "volume", "networkd"];

        forbidden
            .iter()
            .filter(|token| contains_word(&content, token))
            .map(|token| format!("{} contains `{token}`", file.display()))
            .collect()
    }

    fn house_violations(file: &Path) -> Vec<String> {
        let content = std::fs::read_to_string(file).unwrap();
        let markers = ["#[allow", "#[expect", "\u{2014}", "unsafe {", "unsafe fn"];
        let marker_hits = markers
            .iter()
            .filter(|marker| content.contains(**marker))
            .map(|marker| format!("{} contains `{marker}`", file.display()));
        let comment_hits = content
            .lines()
            .map(str::trim_start)
            .filter(|trimmed| is_plain_comment(trimmed))
            .map(|trimmed| format!("{} has plain comment: {trimmed}", file.display()));

        marker_hits.chain(comment_hits).collect()
    }

    fn is_plain_comment(trimmed: &str) -> bool {
        trimmed.starts_with("//")
            && !trimmed.starts_with("///")
            && !trimmed.starts_with("//!")
            && !matches!(trimmed, "// ARRANGE" | "// ACT" | "// ASSERT")
    }

    fn source_files(root: &Path) -> Vec<PathBuf> {
        let mut pending = vec![root.to_path_buf()];
        let mut files = Vec::new();
        while let Some(directory) = pending.pop() {
            extend_from_directory(&directory, &mut pending, &mut files);
        }
        files.sort();

        files
    }

    fn extend_from_directory(
        directory: &Path,
        pending: &mut Vec<PathBuf>,
        files: &mut Vec<PathBuf>,
    ) {
        for entry in std::fs::read_dir(directory).unwrap() {
            classify(entry.unwrap().path(), pending, files);
        }
    }

    fn classify(path: PathBuf, pending: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>) {
        if path.is_dir() {
            pending.push(path);
            return;
        }
        push_source(path, files);
    }

    fn push_source(path: PathBuf, files: &mut Vec<PathBuf>) {
        if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }

    fn contains_word(content: &str, word: &str) -> bool {
        content
            .split(|character: char| !character.is_ascii_alphanumeric())
            .any(|token| token == word)
    }
}
