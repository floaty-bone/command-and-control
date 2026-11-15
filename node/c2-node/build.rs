//! Compiles the schema in `proto/` into Rust types. `protox` parses the `.proto` files in Rust, so
//! no `protoc` binary is needed; `prost-build` turns the result into code under `OUT_DIR`.

const PROTO_ROOT: &str = "../../proto";
const FILES: &[&str] = &[
    "c2/v1alpha/common.proto",
    "c2/v1alpha/source.proto",
    "c2/v1alpha/entity.proto",
    "c2/v1alpha/task.proto",
    "c2/v1alpha/alert.proto",
    "c2/v1alpha/api.proto",
    "c2/v1alpha/zone.proto",
    "c2/v1alpha/security.proto",
    "c2/v1alpha/peer.proto",
    "c2/v1alpha/planner.proto",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let files: Vec<String> = FILES.iter().map(|f| format!("{PROTO_ROOT}/{f}")).collect();
    for f in &files {
        println!("cargo:rerun-if-changed={f}");
    }
    let descriptors = protox::compile(FILES, [PROTO_ROOT])?;
    prost_build::Config::new().compile_fds(descriptors)?;
    Ok(())
}
