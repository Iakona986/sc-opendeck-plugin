// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! The Star Citizen telemetry schemas, compiled to Rust.
//!
//! The build script compiles `proto/sc/game/telemetry/v1/api.proto` and `types.proto` with
//! `tonic`. Module [`v1`] contains the message types and the gRPC client
//! `v1::game_telemetry_service_client::GameTelemetryServiceClient`.
//!
//! Most clients use `sc-telemetry-client` instead of the generated client: it sends the passphrase,
//! streams frames and reconnects. Use this crate directly to read frame fields, for example
//! [`v1::TelemetryStreamResponse`], the message of one telemetry frame.
//!
//! The `server` feature adds the generated server code. Only `sc-telemetry-mock` needs it.
//!
//! The build script runs `protoc`, which must be on your `PATH`.

/// Package `sc.game.telemetry.v1`: the telemetry service and its messages. See the comments in the
/// `.proto` files for the meaning of each field.
pub mod v1 {
    tonic::include_proto!("sc.game.telemetry.v1");
}
