//! Print column list parsing.

use alloc::string::String;
use alloc::vec::Vec;

use crate::columns::{PrintColumn, PrintPath};
use crate::failure::DefinitionError;
use crate::value::{Object, Value};

const COLUMN_KEYS: &[&str] = &["name", "path"];

pub(super) fn parse_columns(
    object: &Object,
    context: &str,
) -> Result<Vec<PrintColumn>, DefinitionError> {
    let Some(raw) = object.get("print_columns") else {
        return Ok(Vec::new());
    };
    let Some(items) = raw.as_array() else {
        return Err(DefinitionError::new(
            context,
            "print_columns",
            "expected an array of tables",
        ));
    };
    let mut columns = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let base = alloc::format!("print_columns[{index}]");
        let column = parse_column(item, context, &base)?;
        if columns
            .iter()
            .any(|existing: &PrintColumn| existing.name == column.name)
        {
            return Err(DefinitionError::new(
                context,
                alloc::format!("{base}.name"),
                alloc::format!("duplicate column name `{}`", column.name),
            ));
        }
        columns.push(column);
    }

    Ok(columns)
}

fn parse_column(item: &Value, context: &str, base: &str) -> Result<PrintColumn, DefinitionError> {
    let Some(fields) = item.as_object() else {
        return Err(DefinitionError::new(context, base, "expected an object"));
    };
    for key in fields.keys() {
        if !COLUMN_KEYS.contains(&key.as_str()) {
            return Err(DefinitionError::new(
                context,
                alloc::format!("{base}.{key}"),
                "unknown field",
            ));
        }
    }
    let name = required(fields, context, base, "name")?;
    if name.is_empty() {
        return Err(DefinitionError::new(
            context,
            alloc::format!("{base}.name"),
            "column name must not be empty",
        ));
    }
    let path_text = required(fields, context, base, "path")?;
    let path = PrintPath::parse(path_text).map_err(|error| {
        DefinitionError::new(
            context,
            alloc::format!("{base}.path"),
            alloc::format!("invalid path: {}", error.message),
        )
    })?;

    Ok(PrintColumn::new(String::from(name), path))
}

fn required<'a>(
    fields: &'a Object,
    context: &str,
    base: &str,
    field: &str,
) -> Result<&'a str, DefinitionError> {
    let path = alloc::format!("{base}.{field}");
    let Some(raw) = fields.get(field) else {
        return Err(DefinitionError::new(context, path, "missing field"));
    };
    let Some(value) = raw.as_str() else {
        return Err(DefinitionError::new(context, path, "expected a string"));
    };

    Ok(value)
}
