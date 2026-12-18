//! Definition selector resolution.

use crate::error::CodegenError;
use crate::input::DefinitionDoc;

/// Selects definitions by kind, plural, singular, or short alias.
pub(crate) fn resolve<'a>(
    docs: &'a [DefinitionDoc],
    selector: Option<&str>,
) -> Result<Vec<&'a DefinitionDoc>, CodegenError> {
    let Some(needle) = selector else {
        return Ok(docs.iter().collect());
    };
    let matches: Vec<&DefinitionDoc> = docs
        .iter()
        .filter(|doc| matches_alias(doc, needle))
        .collect();
    match matches.len() {
        0 => Err(CodegenError::selector(
            needle,
            format!("unknown kind selector `{needle}`"),
        )),
        1 => Ok(matches),
        _ => {
            let kinds: Vec<String> = matches
                .iter()
                .map(|doc| format!("{}/{}", doc.definition.api_version, doc.definition.kind))
                .collect();
            Err(CodegenError::selector(
                needle,
                format!(
                    "ambiguous kind selector `{needle}` matches {}",
                    kinds.join(", ")
                ),
            ))
        }
    }
}

fn matches_alias(doc: &DefinitionDoc, needle: &str) -> bool {
    let definition = &doc.definition;

    definition.kind == needle
        || definition.plural == needle
        || definition.singular == needle
        || definition.short_names.iter().any(|alias| alias == needle)
}
