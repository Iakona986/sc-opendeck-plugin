// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

use std::time::Duration;

/// Everything this crate can fail with. `Connect` (nothing listening) and `Rpc` (not the game)
/// stay distinct: only the second tells the port scan to keep looking.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The address is not a valid endpoint URI.
    #[error("`{addr}` is not a usable telemetry endpoint: {source}")]
    InvalidEndpoint {
        /// The address as the caller gave it.
        addr: String,
        /// Why tonic refused the address.
        #[source]
        source: tonic::transport::Error,
    },

    /// No connection opened within the timeout. Usually nothing listens at `addr`.
    #[error("could not reach the game at `{addr}` within {}s: {source}", timeout.as_secs())]
    Connect {
        /// The address the client dialled.
        addr: String,
        /// How long the client waited: [`crate::CONNECT_TIMEOUT`].
        timeout: Duration,
        /// The transport failure.
        #[source]
        source: tonic::transport::Error,
    },

    /// The game rejected the passphrase (gRPC status `UNAUTHENTICATED`). The message is
    /// [`crate::PASSPHRASE_HINT`].
    #[error("{}", crate::PASSPHRASE_HINT)]
    Unauthenticated,

    /// An RPC failed with any gRPC status other than `UNAUTHENTICATED`.
    #[error("telemetry RPC failed: {0}")]
    Rpc(tonic::Status),

    /// A stream frame failed to decode. The client drops the stream and reconnects.
    #[error("malformed telemetry frame, stream abandoned: {message}")]
    MalformedFrame {
        /// The decode error from prost.
        message: String,
    },
}

impl From<tonic::Status> for ClientError {
    fn from(status: tonic::Status) -> Self {
        if status.code() == tonic::Code::Unauthenticated {
            Self::Unauthenticated
        } else {
            Self::Rpc(status)
        }
    }
}
