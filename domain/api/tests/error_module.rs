#[cfg(test)]
mod tests {
    use api::error::{Code, Error};

    #[test]
    fn error_module_exposes_error_types() {
        // ARRANGE
        let error = Error::new(Code::Internal, "failure");

        // ACT
        let code = error.code();

        // ASSERT
        assert_eq!(code, Code::Internal);
    }
}
