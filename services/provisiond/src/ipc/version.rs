//! HTTP handler for the server version.

use api::error::ApiError;
use api::version::Info;
use api_http::Body;
use hyper::{Response, StatusCode};

pub(super) fn get() -> Result<Response<Body>, ApiError> {
    let info = info_from(medium::version())?;

    api_http::json_response(StatusCode::OK, &info)
}

fn info_from(result: Result<String, medium::error::MediumError>) -> Result<Info, ApiError> {
    let version = result.map_err(|error| {
        ApiError::failed_precondition(format!("booted version unavailable: {error:#}"))
    })?;

    Ok(Info { version })
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn version_failure_is_a_failed_precondition() {
        // ARRANGE
        let failure: Result<String, medium::error::MediumError> =
            Err(medium::error::MediumError::Empty { path: "/x".into() });

        // ACT
        let error = info_from(failure).expect_err("missing version must fail");

        // ASSERT
        assert_eq!(error.code(), Code::FailedPrecondition);
        assert!(error.message().contains("booted version unavailable"));
    }

    #[test]
    fn version_success_builds_info() {
        // ARRANGE / ACT
        let info = info_from(Ok("v1.2.3".to_owned())).expect("version info");

        // ASSERT
        assert_eq!(info.version, "v1.2.3");
    }
}
