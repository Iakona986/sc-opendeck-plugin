// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

use std::path::PathBuf;

const PROTO_FILES: [&str; 2] = [
    "sc/game/telemetry/v1/api.proto",
    "sc/game/telemetry/v1/types.proto",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The schemas ship inside this crate, at <crate>/proto, so a git dependency on the SDK
    // builds without any other checkout.
    let proto_root = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    )
    .join("proto");

    let protos: Vec<PathBuf> = PROTO_FILES.iter().map(|p| proto_root.join(p)).collect();
    for proto in &protos {
        println!("cargo:rerun-if-changed={}", proto.display());
    }

    let build_server = std::env::var_os("CARGO_FEATURE_SERVER").is_some();

    tonic_prost_build::configure()
        .build_server(build_server)
        .compile_protos(&protos, &[proto_root])?;

    Ok(())
}
