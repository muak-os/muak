//! Muak CLI entry point.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    muakctl::run().await
}
