use std::sync::Arc;
use std::time::Duration;

use sc_streamdeck::deck::DeckHandle;
use sc_streamdeck::keys::trigger::{TriggerDispatcher, DEFAULT_WINDOW, WIDEN_MARGIN};
use sc_streamdeck::log::{LogLevel, Logger};
use sc_telemetry_client::connect;
use sc_telemetry_client::Link;
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::TriggerGameActionStatus;
use sd_protocol::Outbound;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

struct Harness {
    dispatcher: Arc<TriggerDispatcher>,
    deck: DeckHandle,
    commands: UnboundedReceiver<Outbound>,
    seen: Vec<Outbound>,
}

impl Harness {
    fn new() -> Self {
        let (out, commands) = unbounded_channel();
        let logger = Arc::new(Logger::new(out.clone()));
        logger.set_level(LogLevel::Debug);
        Self {
            dispatcher: Arc::new(TriggerDispatcher::new()),
            deck: DeckHandle::new(out, logger),
            commands,
            seen: Vec::new(),
        }
    }

    fn press(&self, channel: Option<Link>, action: &str, context: &str) {
        self.dispatcher.press(&self.deck, channel, action, context);
    }

    async fn next_feedback(&mut self) -> Outbound {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(!remaining.is_zero(), "no feedback within 5s");
            match tokio::time::timeout(remaining, self.commands.recv()).await {
                Ok(Some(command)) => {
                    self.seen.push(command.clone());
                    if !matches!(command, Outbound::LogMessage { .. }) {
                        return command;
                    }
                }
                Ok(None) => panic!("the command channel closed"),
                Err(_) => panic!("no feedback within 5s"),
            }
        }
    }

    async fn drain(&mut self) -> Vec<Outbound> {
        tokio::time::sleep(Duration::from_millis(150)).await;
        while let Ok(command) = self.commands.try_recv() {
            self.seen.push(command);
        }
        self.seen.clone()
    }

    fn logs(commands: &[Outbound]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                Outbound::LogMessage { payload } => Some(payload.message.clone()),
                _ => None,
            })
            .collect()
    }

    fn feedback(commands: &[Outbound]) -> Vec<Outbound> {
        commands
            .iter()
            .filter(|command| !matches!(command, Outbound::LogMessage { .. }))
            .cloned()
            .collect()
    }
}

async fn wait_for_trigger_calls(mock: &MockServer, count: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while mock.counters().trigger_calls.len() < count {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the mock never saw {count} trigger calls; saw {:?}",
            mock.counters().trigger_calls
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn mock_answering(status: TriggerGameActionStatus) -> (MockServer, Link) {
    let mock = MockServer::builder()
        .trigger_status(status)
        .actions([("v_lights", "lights_controller")])
        .start()
        .await;
    let channel = connect(&mock.addr().to_string(), None)
        .await
        .expect("connect to the mock");
    (mock, channel)
}

#[tokio::test]
async fn ok_shows_ok() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::Ok).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");

    assert_eq!(harness.next_feedback().await, Outbound::show_ok("key-1"));
    assert_eq!(mock.counters().trigger_calls, vec!["v_lights".to_owned()]);
}

#[tokio::test]
async fn map_inactive_shows_alert() {
    let (_mock, channel) = mock_answering(TriggerGameActionStatus::MapInactive).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");

    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));
}

#[tokio::test]
async fn rate_limited_is_silent() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::RateLimited).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");

    wait_for_trigger_calls(&mock, 1).await;
    let commands = harness.drain().await;
    assert_eq!(mock.counters().trigger_calls, vec!["v_lights".to_owned()]);
    assert!(
        Harness::feedback(&commands).is_empty(),
        "RATE_LIMITED must be a silent no-op, got {commands:?}"
    );
}

#[tokio::test]
async fn unknown_action_shows_alert_and_logs() {
    let (_mock, channel) = mock_answering(TriggerGameActionStatus::UnknownAction).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");
    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));

    let logs = Harness::logs(&harness.drain().await);
    assert!(
        logs.iter().any(|line| line.contains("UNKNOWN_ACTION")),
        "allowlist drift must be logged, got {logs:?}"
    );
}

#[tokio::test]
async fn failed_shows_alert() {
    let (_mock, channel) = mock_answering(TriggerGameActionStatus::Failed).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");

    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));
}

#[tokio::test]
async fn unspecified_shows_alert_and_logs() {
    let (_mock, channel) = mock_answering(TriggerGameActionStatus::Unspecified).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");
    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));

    let logs = Harness::logs(&harness.drain().await);
    assert!(
        logs.iter().any(|line| line.contains("UNSPECIFIED")),
        "an unset status must be logged, got {logs:?}"
    );
}

#[tokio::test]
async fn a_trigger_key_never_repaints_itself() {
    for status in [
        TriggerGameActionStatus::Ok,
        TriggerGameActionStatus::MapInactive,
        TriggerGameActionStatus::RateLimited,
        TriggerGameActionStatus::UnknownAction,
        TriggerGameActionStatus::Failed,
        TriggerGameActionStatus::Unspecified,
    ] {
        let (_mock, channel) = mock_answering(status).await;
        let mut harness = Harness::new();
        harness.press(Some(channel), "v_lights", "key-1");

        for command in harness.drain().await {
            assert!(
                matches!(
                    command,
                    Outbound::ShowOk { .. }
                        | Outbound::ShowAlert { .. }
                        | Outbound::LogMessage { .. }
                ),
                "{} produced {command:?}",
                status.as_str_name()
            );
        }
    }
}

#[tokio::test]
async fn duplicate_keys_share_one_call_and_both_get_the_result() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::Ok).await;
    let mut harness = Harness::new();

    harness.press(Some(channel.clone()), "v_lights", "key-1");
    harness.press(Some(channel), "v_lights", "key-2");

    let commands = harness.drain().await;
    assert_eq!(
        Harness::feedback(&commands),
        vec![Outbound::show_ok("key-1"), Outbound::show_ok("key-2")],
        "both keys must be told the same thing"
    );
    assert_eq!(
        mock.counters().trigger_calls,
        vec!["v_lights".to_owned()],
        "one press each, but only one RPC"
    );
}

#[tokio::test]
async fn a_press_past_the_window_calls_again() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::Ok).await;
    let mut harness = Harness::new();

    harness.press(Some(channel.clone()), "v_lights", "key-1");
    assert_eq!(harness.next_feedback().await, Outbound::show_ok("key-1"));

    tokio::time::sleep(DEFAULT_WINDOW + Duration::from_millis(50)).await;
    harness.press(Some(channel), "v_lights", "key-1");
    assert_eq!(harness.next_feedback().await, Outbound::show_ok("key-1"));

    assert_eq!(mock.counters().trigger_calls.len(), 2);
}

#[tokio::test]
async fn a_press_while_disconnected_reports_without_dialling() {
    let mock = MockServer::builder()
        .actions([("v_lights", "lights_controller")])
        .start()
        .await;
    let mut harness = Harness::new();

    harness.press(None, "v_lights", "key-1");

    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));
    let logs = Harness::logs(&harness.drain().await);
    assert!(
        logs.iter().any(|line| line.contains("not connected")),
        "the user needs a reason, got {logs:?}"
    );
    assert!(
        mock.counters().trigger_calls.is_empty(),
        "a disconnected press must not reach the game"
    );
    assert!(
        mock.counters().list_actions_calls.is_empty(),
        "a disconnected press must not dial"
    );
}

#[tokio::test]
async fn an_unconfigured_key_alerts_without_calling() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::Ok).await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "", "key-1");

    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));
    assert!(mock.counters().trigger_calls.is_empty());
}

#[tokio::test]
async fn a_dead_channel_reports_a_failed_call() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::Ok).await;
    mock.shutdown().await;
    let mut harness = Harness::new();

    harness.press(Some(channel), "v_lights", "key-1");

    assert_eq!(harness.next_feedback().await, Outbound::show_alert("key-1"));
    let logs = Harness::logs(&harness.drain().await);
    assert!(
        logs.iter().any(|line| line.contains("could not be sent")),
        "a failed call must say so, got {logs:?}"
    );
}

#[tokio::test]
async fn the_window_widens_when_a_press_outside_it_is_rate_limited() {
    let (mock, channel) = mock_answering(TriggerGameActionStatus::RateLimited).await;
    let mut harness = Harness::new();

    harness.press(Some(channel.clone()), "v_lights", "key-1");
    wait_for_trigger_calls(&mock, 1).await;
    assert_eq!(
        harness.dispatcher.window_for("v_lights"),
        DEFAULT_WINDOW,
        "the first press of a session is no evidence about the server's window"
    );

    let gap = DEFAULT_WINDOW + Duration::from_millis(50);
    tokio::time::sleep(gap).await;
    harness.press(Some(channel), "v_lights", "key-1");
    wait_for_trigger_calls(&mock, 2).await;
    tokio::time::sleep(Duration::from_millis(50)).await;

    let widened = harness.dispatcher.window_for("v_lights");
    assert!(
        widened >= gap + WIDEN_MARGIN,
        "a rate-limited press {gap:?} after the last one should widen past that gap, got {widened:?}"
    );
    assert!(
        Harness::feedback(&harness.drain().await).is_empty(),
        "widening must not make RATE_LIMITED noisy"
    );
}
