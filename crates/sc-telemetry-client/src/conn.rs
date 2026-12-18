// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Dialling the game's client-hosted gRPC server.

use std::time::Duration;

use tonic::transport::Endpoint;

use crate::{Bearer, ClientError, Link, Passphrase};

/// How long [`connect`] waits for the TCP connection before it fails with [`ClientError::Connect`].
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Opens a channel to the game at `addr` and attaches the passphrase to every call on it.
///
/// `addr` is `host:port` (for example `127.0.0.1:2942`) or a full `http://` or `https://` URI;
/// without a scheme, `http://` is used. Returns [`ClientError::InvalidEndpoint`] when `addr` is not
/// a valid URI, and [`ClientError::Connect`] when no connection opens within [`CONNECT_TIMEOUT`].
/// This function makes no RPC, so it does not check the passphrase.
///
/// Socket-up means connected; never wait for a frame, which a game on the main menu may not send.
pub async fn connect(addr: &str, passphrase: Option<&Passphrase>) -> Result<Link, ClientError> {
    let endpoint = Endpoint::from_shared(endpoint_uri(addr))
        .map_err(|source| ClientError::InvalidEndpoint {
            addr: addr.to_owned(),
            source,
        })?
        .connect_timeout(CONNECT_TIMEOUT);

    let channel = endpoint
        .connect()
        .await
        .map_err(|source| ClientError::Connect {
            addr: addr.to_owned(),
            timeout: CONNECT_TIMEOUT,
            source,
        })?;
    Ok(Link::new(channel, Bearer::new(passphrase)))
}

fn endpoint_uri(addr: &str) -> String {
    if addr.starts_with("http://") || addr.starts_with("https://") {
        addr.to_owned()
    } else {
        format!("http://{addr}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_uri_adds_a_scheme_only_when_missing() {
        assert_eq!(endpoint_uri("127.0.0.1:2942"), "http://127.0.0.1:2942");
        assert_eq!(endpoint_uri("http://host:1"), "http://host:1");
        assert_eq!(endpoint_uri("https://host:1"), "https://host:1");
    }

    #[test]
    fn connect_timeout_is_five_seconds() {
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(5));
    }
}
