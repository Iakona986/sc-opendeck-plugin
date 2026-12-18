use futures_util::{SinkExt, StreamExt};
use sd_protocol::{connect, ConnectError, Inbound, Outbound, PluginArgs};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

const UUID: &str = "9ebe431ce57b058358cd831ed1c36d3b";

fn args_for(port: u16) -> PluginArgs {
    PluginArgs {
        port,
        plugin_uuid: UUID.to_owned(),
        register_event: "registerPlugin".to_owned(),
        info: r#"{"application":{"platform":"windows"}}"#.to_owned(),
    }
}

#[tokio::test]
async fn connect_registers_before_anything_else_and_then_carries_traffic() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("local_addr").port();

    let app = tokio::spawn(async move {
        let (stream, _addr) = listener.accept().await.expect("accept");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("websocket handshake");

        let first = socket.next().await.expect("a frame").expect("readable");
        let first = first.into_text().expect("text frame").to_string();

        socket
            .send(Message::text(
                json!({
                    "action": "com.cloudimperiumgames.stardeck.trigger",
                    "context": "ctx",
                    "device": "dev",
                    "event": "willAppear",
                    "payload": { "controller": "Keypad", "settings": {}, "state": 0 }
                })
                .to_string(),
            ))
            .await
            .expect("send willAppear");

        let second = socket.next().await.expect("a frame").expect("readable");
        let second = second.into_text().expect("text frame").to_string();
        (first, second)
    });

    let (mut sink, mut stream) = connect(&args_for(port)).await.expect("connect");

    let frame = stream.next().await.expect("a frame").expect("readable");
    let text = frame.into_text().expect("text frame").to_string();
    let event: Inbound = serde_json::from_str(&text).expect("parses");
    assert_eq!(event.context(), Some("ctx"));

    sink.send(Message::text(
        Outbound::set_state("ctx", 1).to_json().expect("serialises"),
    ))
    .await
    .expect("send setState");

    let (registration, reply) = app.await.expect("mock app finished");
    assert_eq!(
        registration,
        format!(r#"{{"event":"registerPlugin","uuid":"{UUID}"}}"#),
        "registration must be the first frame on the socket"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&reply).expect("valid JSON"),
        json!({ "event": "setState", "context": "ctx", "payload": { "state": 1 } })
    );
}

#[tokio::test]
async fn a_refused_port_is_an_error_not_a_panic() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("local_addr").port();
    drop(listener);

    let err = connect(&args_for(port))
        .await
        .expect_err("nothing listening");
    assert!(matches!(err, ConnectError::Connect { .. }), "got {err}");
    assert!(
        err.to_string().contains(&format!("ws://127.0.0.1:{port}")),
        "the error should name the url: {err}"
    );
}
