use core::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=../../../api/reconcile.proto");

    tonic_prost_build::configure()
        .build_server(true)
        .build_client(true)
        .compile_fds(protox::compile(
            ["../../../api/reconcile.proto"],
            ["../../../api"],
        )?)?;

    Ok(())
}
