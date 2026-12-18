// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! The smallest complete client: connect to the game, then print three field values once a second
//! for ten seconds.
//!
//! Against the game. Copy the passphrase from Options > Comms, FOIP, VR & Head Tracking
//! in the game:
//!     cargo run -p sc-telemetry-client --example quickstart -- <passphrase>
//!
//! Against the mock server, with no game running:
//!     cargo run -p sc-telemetry-client --example quickstart -- --mock

use std::time::Duration;

use sc_field_catalog::{field, format, Surface, NO_DATA};
use sc_telemetry_client::{stream, Passphrase};
use sc_telemetry_mock::{sample_frames, MockServer};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args().nth(1).unwrap_or_default();

    // With --mock, a fake game runs in this process. It stops when `mock` is dropped.
    let mock = if arg == "--mock" {
        Some(
            MockServer::builder()
                .frames(sample_frames(1000))
                .passphrase("mock")
                .start()
                .await,
        )
    } else {
        None
    };
    let (addr, pasted) = match &mock {
        Some(mock) => (mock.addr().to_string(), "mock".to_owned()),
        None => ("127.0.0.1:2942".to_owned(), arg),
    };

    // The task connects, streams frames and reconnects after a failure.
    let (senders, receivers) = stream::channels();
    let task = stream::spawn(
        stream::Dial {
            addr,
            passphrase: Passphrase::parse(&pasted)?,
            after_rejection: false,
            fast_until: None,
        },
        senders,
    );

    let mut tick = tokio::time::interval(Duration::from_secs(1));
    for _ in 0..10 {
        tick.tick().await;
        println!("status: {:?}", *receivers.status.borrow());
        if let Some(frame) = receivers.frames.borrow().as_ref() {
            for id in ["speed", "alt", "heart_rate"] {
                let def = field(id).expect("the id is in fields.toml");
                let text = def.read(frame).map_or(NO_DATA.to_owned(), |value| {
                    format(def, value, Surface::Title)
                });
                println!("  {:<8} {text}", def.label);
            }
        }
    }

    // Dropping the task doesn't stop it.
    task.abort();
    Ok(())
}
