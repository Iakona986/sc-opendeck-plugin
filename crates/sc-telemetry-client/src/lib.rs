// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! A client for the Star Citizen telemetry service.
//!
//! The game hosts `GameTelemetryService` on the player's computer, by default at `127.0.0.1:2942`.
//! Every call must send the passphrase that the player copies from
//! Options > Comms, FOIP, VR & Head Tracking in the game.
//!
//! - [`Passphrase::parse`] checks the text that the player pastes.
//! - [`stream::spawn`] starts a task that connects, streams frames and reconnects after a failure.
//!   It publishes the last frame, the [`ConnectionStatus`], the live [`Link`] and the list of
//!   triggerable actions on `tokio::sync::watch` channels ([`stream::Receivers`]).
//! - [`trigger_game_action`] triggers a game action that the player starts, over the [`Link`].
//!
//! ```no_run
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! use sc_telemetry_client::{stream, Passphrase};
//!
//! let (senders, mut receivers) = stream::channels();
//! let task = stream::spawn(
//!     stream::Dial {
//!         addr: "127.0.0.1:2942".to_owned(),
//!         passphrase: Passphrase::parse("<passphrase>")?,
//!         after_rejection: false,
//!         fast_until: None,
//!     },
//!     senders,
//! );
//!
//! while receivers.frames.changed().await.is_ok() {
//!     if let Some(frame) = receivers.frames.borrow_and_update().as_ref() {
//!         println!("frame {:?}", frame.header.as_ref().map(|h| h.sequence));
//!     }
//! }
//!
//! // Dropping the task doesn't stop it.
//! task.abort();
//! # Ok(())
//! # }
//! ```
//!
//! To format field values for display, use the `sc-field-catalog` crate. To test without the
//! game, use the `sc-telemetry-mock` crate.

mod auth;
mod backoff;
mod conn;
mod contract;
mod error;
mod rpc;

pub mod stream;

pub use auth::{Bearer, Link, Passphrase, PassphraseError, PASSPHRASE_HINT, PASSPHRASE_MAX};
pub use backoff::{
    backoff_base, backoff_delay, retry_delay, BACKOFF_JITTER, BACKOFF_MAX, BACKOFF_MIN,
    LAUNCH_RETRY_CAP,
};
pub use conn::{connect, CONNECT_TIMEOUT};
pub use contract::{ContractLatch, TrackedContract};
pub use error::ClientError;
pub use rpc::{
    list_triggerable_actions, service_client, trigger_game_action, with_rpc_timeout,
    MAX_MESSAGE_BYTES, RPC_TIMEOUT,
};
pub use stream::{
    channels, ActionsReceiver, ActionsSender, ChannelReceiver, ChannelSender, ConnectionStatus,
    ContractReceiver, ContractSender, Dial, FrameReceiver, FrameSender, GameTask, LifeEvent,
    LifeEvents, LifeReceiver, LifeSender, Receivers, Senders, StatusReceiver, StatusSender,
};
