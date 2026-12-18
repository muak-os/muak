//! Scalar default value expressions for generated code.

use serde_json::Value;

use crate::error::{CodegenError, Location};
use crate::literal;

/// Renders an integer default expression.
pub(crate) fn integer_expression(
    kind: &str,
    value: &Value,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    if let Some(signed) = value.as_i64() {
        return Ok(literal::integer(signed));
    }
    if let Some(unsigned) = value.as_u64() {
        let signed = i64::try_from(unsigned).map_err(|_error| {
            CodegenError::unsupported(
                kind,
                location,
                format!("default integer `{unsigned}` exceeds the i64 range"),
            )
        })?;

        return Ok(literal::integer(signed));
    }

    Err(CodegenError::unsupported(
        kind,
        location,
        "default value must be an integer",
    ))
}

/// Renders a float default expression.
pub(crate) fn number_expression(
    kind: &str,
    value: &Value,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let Some(float) = value.as_f64() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "default value must be a number",
        ));
    };
    if !float.is_finite() {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "default number must be finite",
        ));
    }

    Ok(literal::float(float))
}
