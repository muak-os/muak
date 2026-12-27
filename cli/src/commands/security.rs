use core::time::Duration;

use anyhow::Result;
use api::route::Method;
use api::security::{SecureBootDeviation, SecureBootState, State};
use api_http::client::Client;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Subcommand)]
pub enum Action {
    State,
}

/// Handles security subcommands.
pub(crate) async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::State => {
            let request = api_http::client::empty_request(Method::Get, "/v1/security")?;
            let state: State = client.call(request, REQUEST_TIMEOUT).await?;

            console.line(Role::Header, "Security State")?;

            for line in report(console, &state) {
                console.write(&format!("{line}\n"))?;
            }
        }
    }

    Ok(())
}

fn report(console: &Console, state: &State) -> Vec<String> {
    let status = firmware_status(console, state.secure_boot);
    let setup_mode = toggle(console, state.setup_mode, false);

    let mut lines = vec![
        format!("  Secure Boot: {status}"),
        format!("  Setup Mode:  {setup_mode}"),
    ];

    if let Some(warning) = deviation_warning(state.deviation) {
        let text = format!("  Warning: {warning}");
        lines.push(console.paint(&text, Role::Warn).to_string());
    }

    lines
}

fn firmware_status(console: &Console, value: SecureBootState) -> String {
    match value {
        SecureBootState::Enabled => console.paint("Enabled", Role::Positive).to_string(),
        SecureBootState::Disabled => console.paint("Disabled", Role::Negative).to_string(),
        SecureBootState::Pending => console
            .paint("Pending (firmware reboot required)", Role::Highlight)
            .to_string(),
        SecureBootState::Unspecified => console.paint("Unknown", Role::Negative).to_string(),
    }
}

fn toggle(console: &Console, value: bool, as_positive: bool) -> String {
    let text = if value { "Enabled" } else { "Disabled" };
    let role = if value == as_positive {
        Role::Positive
    } else {
        Role::Negative
    };

    console.paint(text, role).to_string()
}

const fn deviation_warning(deviation: SecureBootDeviation) -> Option<&'static str> {
    match deviation {
        SecureBootDeviation::ConfigEnabledNoKeys => {
            Some("config enables Secure Boot but no keys are enrolled")
        }
        SecureBootDeviation::KeysRemain => {
            Some("config disables Secure Boot but keys are still enrolled")
        }
        SecureBootDeviation::EnforcingWhileDisabled => {
            Some("config disables Secure Boot but firmware still enforces it")
        }
        SecureBootDeviation::None | SecureBootDeviation::Unspecified => None,
    }
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::glyphs::Glyphs;
    use tui::output::{Flags, Mode, Output};
    use tui::size::Size;
    use tui::style::Theme;

    use super::*;

    fn console() -> Console {
        let output = Output {
            mode: Mode::Plain,
            theme: Theme::plain(),
            glyphs: Glyphs::plain(),
            size: Size::new(80, 25),
            verbose: false,
        };

        Console::new(output, output)
    }

    fn response(
        secure_boot: SecureBootState,
        config_enabled: bool,
        deviation: SecureBootDeviation,
    ) -> State {
        State {
            secure_boot,
            setup_mode: true,
            config_enabled,
            deviation,
        }
    }

    fn state_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/security" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &response(SecureBootState::Enabled, true, SecureBootDeviation::None),
        ))
    }

    #[test]
    fn report_omits_config_when_firmware_matches_it() {
        // ARRANGE
        let console = console();
        let state = response(SecureBootState::Disabled, false, SecureBootDeviation::None);

        // ACT
        let lines = report(&console, &state);

        // ASSERT
        assert_eq!(lines, ["  Secure Boot: Disabled", "  Setup Mode:  Enabled"]);
    }

    #[test]
    fn report_warns_when_config_wants_secure_boot_without_keys() {
        // ARRANGE
        let console = console();
        let state = response(
            SecureBootState::Disabled,
            true,
            SecureBootDeviation::ConfigEnabledNoKeys,
        );

        // ACT
        let lines = report(&console, &state);

        // ASSERT
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines.last().map(String::as_str),
            Some("  Warning: config enables Secure Boot but no keys are enrolled")
        );
    }

    #[test]
    fn report_marks_pending_firmware_reboot() {
        // ARRANGE
        let console = console();
        let state = response(SecureBootState::Pending, true, SecureBootDeviation::None);

        // ACT
        let lines = report(&console, &state);

        // ASSERT
        assert_eq!(
            lines.first().map(String::as_str),
            Some("  Secure Boot: Pending (firmware reboot required)")
        );
    }

    #[tokio::test]
    async fn security_command_reads_typed_state() {
        // ARRANGE
        let server = MockHttpServer::start(state_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");

        // ACT
        let result = handle(
            &mut client,
            Action::State,
            &Console::detect(Flags::default()),
        )
        .await;

        // ASSERT
        result.expect("security state should succeed");
        server.shutdown().await;
    }
}
