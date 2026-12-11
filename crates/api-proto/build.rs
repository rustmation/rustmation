// Compiles proto/ with protox (pure Rust), so no `protoc` install is needed.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto_root = "../../proto";
    println!("cargo:rerun-if-changed={proto_root}");
    let fds = protox::compile(
        [
            "rustmation/v1/assistant.proto",
            "rustmation/v1/auth.proto",
            "rustmation/v1/credential.proto",
            "rustmation/v1/flow.proto",
            "rustmation/v1/plugin.proto",
            "rustmation/v1/run.proto",
            "rustmation/v1/system.proto",
            "rustmation/v1/team.proto",
            "rustmation/v1/version.proto",
            "rustmation/v1/workflow_endpoint.proto",
        ],
        [proto_root],
    )?;
    tonic_prost_build::configure().compile_fds(fds)?;
    Ok(())
}
