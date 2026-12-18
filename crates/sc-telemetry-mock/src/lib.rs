// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! A fake Star Citizen telemetry service for tests.
//!
//! [`MockServer`] runs `GameTelemetryService` in your test process, on a free loopback port. Your
//! client connects to [`MockServer::addr`] as it connects to the game. The server can:
//!
//! - send a list of frames, or replay a capture file ([`capture`]);
//! - require a passphrase, as the game does;
//! - return a list of triggerable actions and a result for each triggered action;
//! - simulate failures: end or abort the stream, hang, corrupt frames, and fail calls.
//!
//! The server stops when you drop the [`MockServer`].
//!
//! ```no_run
//! # async fn example() {
//! use std::time::Duration;
//! use sc_telemetry_mock::{sample_frames, MockServer};
//!
//! let mock = MockServer::builder()
//!     .frames(sample_frames(100))
//!     .interval(Duration::from_millis(50))
//!     .passphrase("test-passphrase")
//!     .actions([("v_toggle_landing_system", "spaceship_general")])
//!     .start()
//!     .await;
//! let addr = mock.addr();
//! // Connect to `addr` with the passphrase "test-passphrase".
//! # }
//! ```

pub mod capture;
mod corrupt;
mod state;

use std::{
    collections::BTreeSet,
    net::SocketAddr,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use sc_telemetry_proto::v1::{
    game_telemetry_service_server::{GameTelemetryService, GameTelemetryServiceServer},
    ActorFrame, ActorVitals, ListTriggerableActionsRequest, ListTriggerableActionsResponse,
    TelemetryStreamRequest, TelemetryStreamResponse, TriggerGameActionRequest,
    TriggerGameActionResponse, TriggerGameActionStatus, TriggerableAction,
};
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::{transport::Server, Code, Request, Response, Status};

use crate::{corrupt::CorruptingService, state::MockState};

pub use crate::state::{AfterFrames, Behaviour, Counters, ListActions, Triggers};

/// A running fake of the game's `GameTelemetryService` on a free loopback port.
///
/// Make one with [`MockServer::builder`]. Dropping it tells the server to stop but does not
/// wait; call [`MockServer::shutdown`] to wait until the port is closed.
pub struct MockServer {
    addr: SocketAddr,
    state: Arc<MockState>,
    shutdown: Option<oneshot::Sender<()>>,
    serving: Option<JoinHandle<()>>,
}

impl MockServer {
    /// Returns a builder with the [`Behaviour`] defaults: no frames, a 20 ms interval,
    /// [`AfterFrames::Freeze`], no actions, every trigger `Ok`, and no passphrase.
    pub fn builder() -> MockServerBuilder {
        MockServerBuilder::default()
    }

    /// The loopback address and port that the server listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The server address as an `http://` URI, for a tonic client to connect to.
    pub fn uri(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Returns a copy of what the server observed so far.
    pub fn counters(&self) -> Counters {
        self.state.counters()
    }

    /// Changes the behaviour of the running server.
    ///
    /// Calls that start after the change use it. An open stream keeps its frames, interval and
    /// after-frames behaviour, but ends with `UNAUTHENTICATED` before its next frame if its
    /// passphrase is no longer accepted.
    pub fn reconfigure(&self, edit: impl FnOnce(&mut Behaviour)) {
        self.state.update_behaviour(edit);
    }

    /// Waits for `count` `ListTriggerableActions` calls; returns their times, panics on timeout.
    pub async fn wait_for_list_actions_calls(
        &self,
        count: usize,
        timeout: Duration,
    ) -> Vec<Instant> {
        self.wait_for(
            timeout,
            &format!("{count} ListTriggerableActions calls"),
            |c| c.list_actions_calls.len() >= count,
        )
        .await
        .list_actions_calls
    }

    /// Waits for `count` `TriggerGameAction` calls; returns their action names, panics on timeout.
    pub async fn wait_for_trigger_calls(&self, count: usize, timeout: Duration) -> Vec<String> {
        self.wait_for(timeout, &format!("{count} TriggerGameAction calls"), |c| {
            c.trigger_calls.len() >= count
        })
        .await
        .trigger_calls
    }

    /// Waits until at least `count` `TelemetryStream` calls have arrived; returns the counters,
    /// panics on timeout.
    pub async fn wait_for_stream_opens(&self, count: usize, timeout: Duration) -> Counters {
        self.wait_for(timeout, &format!("{count} stream opens"), |c| {
            c.stream_opens >= count
        })
        .await
    }

    /// Waits until at least `count` frames have gone out on all streams; returns the counters,
    /// panics on timeout.
    pub async fn wait_for_frames_sent(&self, count: usize, timeout: Duration) -> Counters {
        self.wait_for(timeout, &format!("{count} frames sent"), |c| {
            c.frames_sent >= count
        })
        .await
    }

    async fn wait_for(
        &self,
        timeout: Duration,
        what: &str,
        ready: impl Fn(&Counters) -> bool,
    ) -> Counters {
        let deadline = Instant::now() + timeout;
        loop {
            let counters = self.state.counters();
            if ready(&counters) {
                return counters;
            }
            assert!(
                Instant::now() < deadline,
                "mock never saw {what} within {timeout:?}; counters: {counters:?}"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Stops serving and waits for the server task, so the port is closed on return.
    pub async fn shutdown(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(serving) = self.serving.take() {
            let _ = serving.await;
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
    }
}

/// Sets up the [`Behaviour`] of a [`MockServer`] before it starts. Each method replaces the
/// setting it names; the last call wins.
#[derive(Debug, Default)]
pub struct MockServerBuilder {
    behaviour: Behaviour,
}

impl MockServerBuilder {
    /// Sets the frames that each `TelemetryStream` call sends, in order. Defaults to no frames.
    pub fn frames(mut self, frames: impl IntoIterator<Item = TelemetryStreamResponse>) -> Self {
        self.behaviour.frames = frames.into_iter().collect();
        self
    }

    /// Replays a capture file recorded from a live game; panics if the file cannot be read.
    pub fn replay_file(self, path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        let frames = capture::read_file(path)
            .unwrap_or_else(|error| panic!("reading the capture at {}: {error}", path.display()));
        self.frames(frames)
    }

    /// Gap between frames. Defaults to 20 ms, the backend's own default cadence.
    pub fn interval(mut self, interval: Duration) -> Self {
        self.behaviour.interval = interval;
        self
    }

    /// Sets what a stream does after the last frame. Defaults to [`AfterFrames::Freeze`].
    pub fn after_frames(mut self, after_frames: AfterFrames) -> Self {
        self.behaviour.after_frames = after_frames;
        self
    }

    /// After the last frame, sends that frame again at every interval until the client
    /// disconnects. This is the default. With no frames, the stream ends with `OK`.
    pub fn freeze(self) -> Self {
        self.after_frames(AfterFrames::Freeze)
    }

    /// After the last frame, ends the stream with status `OK`.
    pub fn end_stream(self) -> Self {
        self.after_frames(AfterFrames::EndStream)
    }

    /// After the last frame, ends the stream with `UNAVAILABLE` and the message
    /// "mock server dropped the stream".
    pub fn abort(self) -> Self {
        self.after_frames(AfterFrames::Abort {
            code: Code::Unavailable,
            message: "mock server dropped the stream".to_owned(),
        })
    }

    /// After the last frame, keeps the stream open and sends nothing until the client disconnects.
    pub fn hang(self) -> Self {
        self.after_frames(AfterFrames::Hang)
    }

    /// Corrupts the stream messages at these zero-based indices on each stream.
    ///
    /// The gRPC message header stays valid and every payload byte becomes `0xFF`, so the client
    /// fails to decode the `TelemetryStreamResponse`. Each corrupted message counts in
    /// `frames_sent` and `frames_corrupted`.
    pub fn corrupt_frames(mut self, indices: impl IntoIterator<Item = usize>) -> Self {
        self.behaviour.corrupt_frames = indices.into_iter().collect::<BTreeSet<_>>();
        self
    }

    /// Makes every `ListTriggerableActions` call return these `(action_name, category)` pairs,
    /// with `holdable` set to `false`.
    pub fn actions<'a>(mut self, actions: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        self.behaviour.list_actions = ListActions::Ok(triggerable_actions(actions));
        self
    }

    /// Sets how `ListTriggerableActions` answers. Defaults to an empty action list.
    pub fn list_actions(mut self, list_actions: ListActions) -> Self {
        self.behaviour.list_actions = list_actions;
        self
    }

    /// Makes every `ListTriggerableActions` call fail with `code` and `message`.
    pub fn fail_list_actions(self, code: Code, message: impl Into<String>) -> Self {
        self.list_actions(ListActions::Fail {
            code,
            message: message.into(),
        })
    }

    /// Makes the first `calls_ok` `ListTriggerableActions` calls return `actions`, as
    /// [`actions`](Self::actions) does. Later calls fail with `UNAVAILABLE`, as when the game exits.
    pub fn fail_list_actions_after<'a>(
        self,
        calls_ok: usize,
        actions: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        self.list_actions(ListActions::OkThenFail {
            calls_ok,
            actions: triggerable_actions(actions),
            code: Code::Unavailable,
            message: "mock server is no longer the game".to_owned(),
        })
    }

    /// Sets the status that `TriggerGameAction` returns for an action with no status of its own.
    /// Defaults to `TriggerGameActionStatus::Ok`.
    pub fn trigger_status(mut self, status: TriggerGameActionStatus) -> Self {
        self.behaviour.triggers.default = status;
        self
    }

    /// Sets the status that `TriggerGameAction` returns for `action_name`. It overrides
    /// [`trigger_status`](Self::trigger_status) for that action.
    pub fn trigger_status_for(
        mut self,
        action_name: impl Into<String>,
        status: TriggerGameActionStatus,
    ) -> Self {
        self.behaviour
            .triggers
            .per_action
            .insert(action_name.into(), status);
        self
    }

    /// Refuses every call that does not send `authorization: Bearer <passphrase>`.
    pub fn passphrase(mut self, passphrase: impl Into<String>) -> Self {
        self.behaviour.passphrase = Some(passphrase.into());
        self
    }

    /// Makes every `TriggerGameAction` call fail with `code` and `message`. It overrides the
    /// trigger statuses. The server still records each call in the counters.
    pub fn fail_trigger(mut self, code: Code, message: impl Into<String>) -> Self {
        self.behaviour.triggers.error = Some((code, message.into()));
        self
    }

    /// Binds a free port on `127.0.0.1` and starts serving in a background task.
    ///
    /// Must be called inside a Tokio runtime. Panics if the port cannot be bound.
    pub async fn start(self) -> MockServer {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind an ephemeral loopback port");
        let addr = listener.local_addr().expect("read back the bound address");

        let state = Arc::new(MockState::new(self.behaviour));
        let service = GameTelemetryServiceServer::new(MockTelemetryService {
            state: Arc::clone(&state),
        });
        let service = CorruptingService::new(service, Arc::clone(&state));

        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let serving = tokio::spawn(async move {
            let result = Server::builder()
                .add_service(service)
                .serve_with_incoming_shutdown(TcpListenerStream::new(listener), async {
                    let _ = shutdown_rx.await;
                })
                .await;
            if let Err(error) = result {
                panic!("mock telemetry server stopped with an error: {error}");
            }
        });

        MockServer {
            addr,
            state,
            shutdown: Some(shutdown_tx),
            serving: Some(serving),
        }
    }
}

struct MockTelemetryService {
    state: Arc<MockState>,
}

#[tonic::async_trait]
impl GameTelemetryService for MockTelemetryService {
    type TelemetryStreamStream = ReceiverStream<Result<TelemetryStreamResponse, Status>>;

    async fn telemetry_stream(
        &self,
        request: Request<TelemetryStreamRequest>,
    ) -> Result<Response<Self::TelemetryStreamStream>, Status> {
        self.state.record_stream_open();
        let authorization = authorization(&request);

        let (tx, rx) = mpsc::channel(1);
        let state = Arc::clone(&self.state);

        tokio::spawn(async move {
            let behaviour = state.behaviour();
            let mut interval = tokio::time::interval(behaviour.interval);
            // Like the game: the stream opens, then ends before a frame, or when the passphrase changes.
            let refused = || !state.admits(authorization.as_deref());
            if refused() {
                let _ = tx.send(Err(unauthenticated())).await;
                return;
            }

            for frame in &behaviour.frames {
                interval.tick().await;
                if refused() {
                    let _ = tx.send(Err(unauthenticated())).await;
                    return;
                }
                if tx.send(Ok(frame.clone())).await.is_err() {
                    return;
                }
                state.record_frame_sent();
            }

            match behaviour.after_frames {
                AfterFrames::Freeze => {
                    let Some(last) = behaviour.frames.last() else {
                        return;
                    };
                    loop {
                        interval.tick().await;
                        if refused() {
                            let _ = tx.send(Err(unauthenticated())).await;
                            return;
                        }
                        if tx.send(Ok(last.clone())).await.is_err() {
                            return;
                        }
                        state.record_frame_sent();
                    }
                }
                AfterFrames::EndStream => {}
                AfterFrames::Abort { code, message } => {
                    let _ = tx.send(Err(Status::new(code, message))).await;
                }
                AfterFrames::Hang => {
                    // Holds `tx` so the stream stays open until the client disconnects.
                    tx.closed().await;
                }
            }
        });

        Ok(Response::new(ReceiverStream::new(rx)))
    }

    async fn trigger_game_action(
        &self,
        request: Request<TriggerGameActionRequest>,
    ) -> Result<Response<TriggerGameActionResponse>, Status> {
        if !self.state.admits(authorization(&request).as_deref()) {
            return Err(unauthenticated());
        }
        let request = request.into_inner();
        let status = self
            .state
            .on_trigger(&request.action_name, request.hold_ms)
            .map_err(|(code, message)| Status::new(code, message))?;

        Ok(Response::new(TriggerGameActionResponse {
            status: status.into(),
            message: String::new(),
        }))
    }

    async fn list_triggerable_actions(
        &self,
        request: Request<ListTriggerableActionsRequest>,
    ) -> Result<Response<ListTriggerableActionsResponse>, Status> {
        if !self.state.admits(authorization(&request).as_deref()) {
            return Err(unauthenticated());
        }
        let Some(actions) = self
            .state
            .on_list_actions()
            .map_err(|(code, message)| Status::new(code, message))?
        else {
            return std::future::pending().await;
        };
        Ok(Response::new(ListTriggerableActionsResponse { actions }))
    }
}

fn authorization<T>(request: &Request<T>) -> Option<String> {
    request
        .metadata()
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn unauthenticated() -> Status {
    Status::unauthenticated(
        "Missing or wrong telemetry passphrase. Send 'authorization: Bearer <passphrase>'",
    )
}

fn triggerable_actions<'a>(
    actions: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<TriggerableAction> {
    actions
        .into_iter()
        .map(|(action_name, category)| TriggerableAction {
            action_name: action_name.to_owned(),
            category: category.to_owned(),
            holdable: false,
        })
        .collect()
}

/// `count` distinct frames with non-empty payloads; `heart_rate` carries the sequence number.
pub fn sample_frames(count: usize) -> Vec<TelemetryStreamResponse> {
    (0..count)
        .map(|index| TelemetryStreamResponse {
            actor: Some(ActorFrame {
                vitals: Some(ActorVitals {
                    #[allow(clippy::cast_precision_loss)]
                    heart_rate: 60.0 + index as f32,
                    ..ActorVitals::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        })
        .collect()
}

/// Returns the `heart_rate` of a frame, or `None` if the frame has no actor or no vitals.
/// For a frame from [`sample_frames`], the value is `60.0` plus the frame index.
pub fn sample_frame_heart_rate(frame: &TelemetryStreamResponse) -> Option<f32> {
    Some(frame.actor.as_ref()?.vitals.as_ref()?.heart_rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::game_telemetry_service_client::GameTelemetryServiceClient;

    #[tokio::test]
    async fn a_capture_file_replays_frame_for_frame() {
        let recorded = sample_frames(4);
        let path = std::env::temp_dir().join(format!(
            "sc-telemetry-mock-replay-{}.pb",
            std::process::id()
        ));
        capture::write_file(&path, &recorded).expect("write the capture");

        let mock = MockServer::builder()
            .replay_file(&path)
            .interval(Duration::from_millis(1))
            .end_stream()
            .start()
            .await;

        let mut client = GameTelemetryServiceClient::connect(mock.uri())
            .await
            .expect("dial the mock");
        let mut stream = client
            .telemetry_stream(TelemetryStreamRequest {})
            .await
            .expect("open the stream")
            .into_inner();

        let mut replayed = Vec::new();
        while let Some(frame) = stream.message().await.expect("no stream error") {
            replayed.push(frame);
        }

        assert_eq!(
            replayed, recorded,
            "the mock replayed something other than the capture"
        );
        std::fs::remove_file(&path).expect("clean up");
    }

    #[test]
    fn sample_frames_are_distinguishable_and_non_empty() {
        let frames = sample_frames(3);
        let rates: Vec<_> = frames.iter().filter_map(sample_frame_heart_rate).collect();
        assert_eq!(rates, vec![60.0, 61.0, 62.0]);

        for frame in &frames {
            assert!(
                !prost::Message::encode_to_vec(frame).is_empty(),
                "an empty payload cannot be corrupted, which breaks the corrupt-frame test"
            );
        }
    }
}
