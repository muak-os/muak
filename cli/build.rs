use core::error::Error;
use std::path::PathBuf;

fn api_dir() -> Result<&'static str, Box<dyn Error>> {
    if PathBuf::from("../../api").exists() {
        Ok("../../api")
    } else if PathBuf::from("../api").exists() {
        Ok("../api")
    } else {
        Err("Could not find api directory. Expected at ../../api or ../api".into())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let api_dir = api_dir()?;

    println!("cargo:rerun-if-changed={api_dir}/vm.proto");

    tonic_prost_build::configure()
        .build_server(false)
        .build_client(true)
        .compile_fds(protox::compile([format!("{api_dir}/vm.proto")], [api_dir])?)?;

    Ok(())
}
