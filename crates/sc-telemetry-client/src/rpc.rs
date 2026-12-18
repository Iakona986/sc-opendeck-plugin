// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! The two unary RPCs; each takes `&Link` so the caller can drop the channel when the stream dies.

use std::future::Future;
use std::time::Duration;

use crate::{ClientError, Link};
use sc_telemetry_proto::v1::{
    game_telemetry_service_client::GameTelemetryServiceClient, ListTriggerableActionsRequest,
    TriggerGameActionRequest, TriggerGameActionStatus, TriggerableAction,
};

/// The largest message, in bytes, that the client accepts from the game.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// How long a unary RPC waits for the game's answer before it fails with `DEADLINE_EXCEEDED`.
pub const RPC_TIMEOUT: Duration = Duration::from_secs(5);

/// A service client on `link` that rejects messages larger than [`MAX_MESSAGE_BYTES`].
pub fn service_client(link: &Link) -> GameTelemetryServiceClient<Link> {
    GameTelemetryServiceClient::new(link.clone()).max_decoding_message_size(MAX_MESSAGE_BYTES)
}

/// Runs a unary call, and fails it with `DEADLINE_EXCEEDED` after [`RPC_TIMEOUT`].
pub async fn with_rpc_timeout<T>(
    call: impl Future<Output = Result<T, tonic::Status>>,
) -> Result<T, tonic::Status> {
    tokio::time::timeout(RPC_TIMEOUT, call)
        .await
        .unwrap_or_else(|_| Err(tonic::Status::deadline_exceeded("the game did not answer")))
}

/// Asks the game for its allowlist: the actions that [`trigger_game_action`] can fire.
///
/// Returns [`ClientError::Unauthenticated`] when the game rejects the passphrase, and
/// [`ClientError::Rpc`] for any other gRPC failure.
pub async fn list_triggerable_actions(link: &Link) -> Result<Vec<TriggerableAction>, ClientError> {
    let mut client = service_client(link);
    let response =
        with_rpc_timeout(client.list_triggerable_actions(ListTriggerableActionsRequest {})).await?;
    Ok(response.into_inner().actions)
}

/// Fire one allowlisted action; `hold_ms` (holdable actions only, game-clamped) releases it that long after.
///
/// `hold_ms` is in milliseconds; `Some(0)` is the same as `None`. The returned status tells whether
/// the game fired the action. Returns [`ClientError::Unauthenticated`] when the game rejects the
/// passphrase, and [`ClientError::Rpc`] for any other gRPC failure.
pub async fn trigger_game_action(
    link: &Link,
    action_name: &str,
    hold_ms: Option<u32>,
) -> Result<TriggerGameActionStatus, ClientError> {
    let mut client = service_client(link);
    let response = with_rpc_timeout(client.trigger_game_action(TriggerGameActionRequest {
        action_name: action_name.to_owned(),
        hold_ms: hold_ms.filter(|ms| *ms > 0),
    }))
    .await?;

    Ok(response.into_inner().status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn an_unanswered_call_fails_with_deadline_exceeded() {
        let started = tokio::time::Instant::now();
        let err = with_rpc_timeout(std::future::pending::<Result<(), tonic::Status>>())
            .await
            .expect_err("a call that never answers must fail");
        assert_eq!(err.code(), tonic::Code::DeadlineExceeded);
        assert_eq!(started.elapsed(), RPC_TIMEOUT);
    }
}
