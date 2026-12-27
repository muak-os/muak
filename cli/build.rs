use core::error::Error;
use std::path::PathBuf;

fn api_dir() -> Option<&'static str> {
    if PathBuf::from("../../api").exists() {
        Some("../../api")
    } else if PathBuf::from("../api").exists() {
        Some("../api")
    } else {
        None
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let Some(api_dir) = api_dir() else {
        return Ok(());
    };
    let proto_files: [&str; 0] = [];

    tonic_prost_build::configure()
        .build_server(false)
        .build_client(true)
        .compile_fds(protox::compile(proto_files, [api_dir])?)?;

    Ok(())
}
