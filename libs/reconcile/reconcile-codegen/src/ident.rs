//! Rust identifier derivation for generated code.

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
    "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "try",
    "type", "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield",
];

/// Converts a kind name into a Rust type identifier.
pub(crate) fn type_name(text: &str) -> String {
    finish_type(pascal_core(text), "Kind")
}

/// Converts a kind name into a Rust module identifier.
pub(crate) fn module_name(text: &str) -> String {
    finish_snake(snake_core(text), "kind")
}

/// Converts a schema property name into a Rust field identifier.
pub(crate) fn field_name(property: &str) -> String {
    finish_snake(snake_core(property), "__")
}

/// Converts a string enum value into a Rust variant identifier.
pub(crate) fn variant_name(value: &str) -> String {
    finish_type(pascal_core(value), "Variant")
}

/// Builds a nested type name from its owner and field name.
pub(crate) fn nested_hint(owner: &str, field: &str) -> String {
    let suffix = pascal_core(field);
    let candidate = if suffix.is_empty() {
        format!("{owner}Field")
    } else {
        format!("{owner}{suffix}")
    };
    finish_type(candidate, "Item")
}

/// Builds the serde default function name for a field.
pub(crate) fn default_fn_name(struct_name: &str, field: &str) -> String {
    format!("default_{}_{field}", snake_core(struct_name))
}

fn finish_type(mut candidate: String, fallback: &str) -> String {
    if candidate.is_empty() || candidate == "_" {
        return String::from(fallback);
    }
    if candidate.starts_with(|character: char| character.is_ascii_digit()) {
        candidate.insert_str(0, fallback);
    }
    if KEYWORDS.contains(&candidate.as_str()) {
        candidate.push_str("Type");
    }
    candidate
}

fn finish_snake(mut candidate: String, fallback: &str) -> String {
    if candidate.is_empty() || candidate == "_" {
        return String::from(fallback);
    }
    if candidate.starts_with(|character: char| character.is_ascii_digit()) {
        candidate.insert(0, '_');
    }
    if KEYWORDS.contains(&candidate.as_str()) {
        candidate.push('_');
    }
    candidate
}

fn pascal_core(text: &str) -> String {
    let mut result = String::new();
    for word in snake_core(text).split('_') {
        let mut characters = word.chars();
        if let Some(first) = characters.next() {
            result.push(first.to_ascii_uppercase());
            result.extend(characters);
        }
    }
    result
}

fn snake_core(text: &str) -> String {
    let mut result = String::new();
    let mut previous_lower_or_digit = false;
    let mut previous_uppercase = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if !character.is_ascii_alphanumeric() {
            push_separator(&mut result);
            previous_lower_or_digit = false;
            previous_uppercase = false;
        } else if character.is_ascii_uppercase() {
            let next_is_lower = characters.peek().is_some_and(char::is_ascii_lowercase);
            push_snake_uppercase(
                &mut result,
                character.to_ascii_lowercase(),
                next_is_lower,
                &mut previous_lower_or_digit,
                &mut previous_uppercase,
            );
        } else {
            result.push(character.to_ascii_lowercase());
            previous_lower_or_digit = true;
            previous_uppercase = false;
        }
    }
    result.trim_end_matches('_').to_owned()
}

fn push_snake_uppercase(
    result: &mut String,
    character: char,
    next_is_lower: bool,
    previous_lower_or_digit: &mut bool,
    previous_uppercase: &mut bool,
) {
    if *previous_lower_or_digit || (*previous_uppercase && next_is_lower) {
        push_separator(result);
    }
    result.push(character);
    *previous_lower_or_digit = false;
    *previous_uppercase = true;
}

fn push_separator(result: &mut String) {
    if !result.is_empty() && !result.ends_with('_') {
        result.push('_');
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn derives_type_module_field_and_variant_identifiers() {
        // ARRANGE
        let kind = "MyKind";
        let property = "type";
        let dashed = "foo-bar";
        let dotted = "-";
        let camel = "camelCase";
        let upper = "UPPER_NAME";
        let kind_upper = "UPPER";
        let keyword_kind = "self";
        let keyword_variant = "self";

        // ACT
        let rust_type = super::type_name(kind);
        let rust_module = super::module_name(kind);
        let rust_field = super::field_name(property);
        let dashed_name = super::field_name(dashed);
        let dotted_name = super::field_name(dotted);
        let camel_name = super::field_name(camel);
        let upper_name = super::field_name(upper);
        let upper_type = super::type_name(kind_upper);
        let keyword_type = super::type_name(keyword_kind);
        let keyword_variant_name = super::variant_name(keyword_variant);
        let variant = super::variant_name("dummy");
        let nested = super::nested_hint("LinkSpec", "nested_value");
        let default_fn = super::default_fn_name("LinkSpec", &rust_field);

        // ASSERT
        assert_eq!(rust_type, "MyKind");
        assert_eq!(rust_module, "my_kind");
        assert_eq!(rust_field, "type_");
        assert_eq!(dashed_name, "foo_bar");
        assert_eq!(dotted_name, "__");
        assert_eq!(camel_name, "camel_case");
        assert_eq!(upper_name, "upper_name");
        assert_eq!(upper_type, "Upper");
        assert_eq!(keyword_type, "SelfType");
        assert_eq!(keyword_variant_name, "SelfType");
        assert_eq!(variant, "Dummy");
        assert_eq!(nested, "LinkSpecNestedValue");
        assert_eq!(default_fn, "default_link_spec_type_");
    }

    #[test]
    fn derives_pascal_identifiers_from_mixed_schema_strings() {
        // ARRANGE
        let kebab = "foo-bar";
        let camel = "camelCase";
        let acronym = "HTTPStatus";
        let digits = "123kind";

        // ACT
        let kebab_type = super::type_name(kebab);
        let camel_variant = super::variant_name(camel);
        let acronym_type = super::type_name(acronym);
        let digit_type = super::type_name(digits);
        let digit_field = super::field_name(digits);
        let digit_variant = super::variant_name(digits);

        // ASSERT
        assert_eq!(kebab_type, "FooBar");
        assert_eq!(camel_variant, "CamelCase");
        assert_eq!(acronym_type, "HttpStatus");
        assert_eq!(digit_type, "Kind123kind");
        assert_eq!(digit_field, "_123kind");
        assert_eq!(digit_variant, "Variant123kind");
    }
}
