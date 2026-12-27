//! Integration tests for the `disks` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::provision::disks::{Info as DiskInfo, List};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::disks::{Action, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn disk(name: &str) -> DiskInfo {
        DiskInfo {
            name: name.to_owned(),
            path: format!("/dev/{name}"),
            size_bytes: 1024 * 1024 * 1024,
            model: "Model".to_owned(),
            removable: false,
            read_only: false,
            partitions: Vec::new(),
            serial: "Serial".to_owned(),
            wwid: "Wwid".to_owned(),
            bus_path: String::new(),
            subsystem: String::new(),
            rotational: true,
            cdrom: false,
            symlinks: Vec::new(),
            is_system: false,
        }
    }

    fn list_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/disks") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &List {
                    disks: vec![disk("sda")],
                },
            )),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn disk_list_and_show_use_http_inventory() {
        // ARRANGE
        let server = MockHttpServer::start(list_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let list_result = handle(&mut client, None, false, &console).await;
        let show_result = handle(
            &mut client,
            Some(Action::Show {
                id: "sda".to_owned(),
            }),
            false,
            &console,
        )
        .await;

        // ASSERT
        list_result.expect("list should succeed");
        show_result.expect("show should succeed");
        server.shutdown().await;
    }
}
