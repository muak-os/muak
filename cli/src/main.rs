//! Muak CLI binary entry point.

use std::io;

use clap::Parser as _;
use muakctl::cli::Cli;
use muakctl::commands;
use tui::console::Console;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let console = Console::detect(cli.output.into());
    let Err(error) = commands::run(cli, &console).await else {
        return;
    };

    if error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .any(|cause| cause.kind() == io::ErrorKind::BrokenPipe)
    {
        return;
    }

    handle_error(&error, &console);
    std::process::exit(muakctl::exit_code(&error));
}

// Handles and displays errors with user-friendly messages.
fn handle_error(error: &anyhow::Error, console: &Console) {
    drop(match error.downcast_ref::<tonic::Status>() {
        Some(status) => console.error(status_message(status)),
        None => console.error(&format!("{error:#}")),
    });
}

// Maps a gRPC status to a user-facing message.
fn status_message(status: &tonic::Status) -> &str {
    match status.code() {
        tonic::Code::FailedPrecondition if status.message() == "Server not installed" => {
            "Server not installed. Run 'muakctl install --config <path>' to set up."
        }
        tonic::Code::Unauthenticated => {
            "Authentication required. Run 'muakctl auth' to access this resource on the server."
        }
        tonic::Code::PermissionDenied => {
            "Permission denied. You don't have access to this resource."
        }
        tonic::Code::Unavailable => "Server unavailable. Check if the server is running.",
        tonic::Code::DeadlineExceeded => "Request timed out.",
        tonic::Code::Ok
        | tonic::Code::Cancelled
        | tonic::Code::Unknown
        | tonic::Code::InvalidArgument
        | tonic::Code::NotFound
        | tonic::Code::AlreadyExists
        | tonic::Code::ResourceExhausted
        | tonic::Code::FailedPrecondition
        | tonic::Code::Aborted
        | tonic::Code::OutOfRange
        | tonic::Code::Unimplemented
        | tonic::Code::Internal
        | tonic::Code::DataLoss => status.message(),
    }
}
