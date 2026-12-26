#[cfg(test)]
mod tests {
    use api::error::{ApiError, Code};

    #[test]
    fn error_module_exposes_error_types() {
        // ARRANGE
        let error = ApiError::new(Code::Internal, "failure");

        // ACT
        let code = error.code();

        // ASSERT
        assert_eq!(code, Code::Internal);
    }
}
