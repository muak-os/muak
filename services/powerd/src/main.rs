//! System power daemon for Muak.

mod ipc;

#[granola_service::service("powerd")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    let mut listeners = granola_service::socket::listeners()?;
    let listener = listeners.take("api")?;

    notifier.ready()?;

    api_http::server::serve_unix(
        listener,
        ipc::handle_request,
        granola_service::signal::shutdown(),
        |message| kmsg::error!("{message}"),
    )
    .await?;

    Ok(())
}
