//! Muak CLI - Command-line interface for managing Muak Linux systems.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    muakctl::run().await
}
