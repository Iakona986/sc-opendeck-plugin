// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Mutable mock behaviour and observation counters, shared between the handler and the test.

use std::{
    collections::{BTreeSet, HashMap},
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use sc_telemetry_proto::v1::{TelemetryStreamResponse, TriggerGameActionStatus, TriggerableAction};
use tonic::Code;

/// What a `TelemetryStream` call does after it sends every frame in [`Behaviour::frames`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterFrames {
    /// Sends the last frame again at every interval until the client disconnects.
    /// With no frames, the stream ends with status `OK`. This is the default.
    Freeze,
    /// Ends the stream with status `OK`.
    EndStream,
    /// Ends the stream with an error status.
    Abort {
        /// The gRPC status code that ends the stream.
        code: Code,
        /// The status message.
        message: String,
    },
    /// Keeps the stream open and sends nothing until the client disconnects.
    Hang,
}

/// How the server answers `ListTriggerableActions`.
#[derive(Clone, Debug)]
pub enum ListActions {
    /// Returns these actions on every call. The default is an empty list.
    Ok(Vec<TriggerableAction>),
    /// Fails every call with this status.
    Fail {
        /// The gRPC status code of the failure.
        code: Code,
        /// The status message.
        message: String,
    },
    /// Returns `actions` on the first `calls_ok` calls, then fails every later call.
    OkThenFail {
        /// The number of calls that succeed. The count includes every admitted call since the
        /// server started, also calls made before a [`MockServer::reconfigure`](crate::MockServer::reconfigure).
        calls_ok: usize,
        /// The actions that the successful calls return.
        actions: Vec<TriggerableAction>,
        /// The gRPC status code of the later calls.
        code: Code,
        /// The status message of the later calls.
        message: String,
    },
    /// Never answers.
    Hang,
}

/// How the server answers `TriggerGameAction`.
#[derive(Clone, Debug)]
pub struct Triggers {
    /// The status for an action that is not in `per_action`. Defaults to
    /// `TriggerGameActionStatus::Ok`.
    pub default: TriggerGameActionStatus,
    /// The status for each action name. An entry overrides `default`.
    pub per_action: HashMap<String, TriggerGameActionStatus>,
    /// When set, every call fails with this gRPC status code and message.
    /// It overrides `default` and `per_action`. Defaults to `None`.
    pub error: Option<(Code, String)>,
}

impl Default for Triggers {
    fn default() -> Self {
        Self {
            default: TriggerGameActionStatus::Ok,
            per_action: HashMap::new(),
            error: None,
        }
    }
}

/// Everything the mock server does. [`MockServerBuilder`](crate::MockServerBuilder) sets it
/// before the start, and [`MockServer::reconfigure`](crate::MockServer::reconfigure) changes it later.
///
/// A `TelemetryStream` call copies `frames`, `interval` and `after_frames` when it opens, so a
/// change to them applies to the next stream. The server reads `passphrase`, `list_actions` and
/// `triggers` on every call, and checks `passphrase` again before each frame.
#[derive(Clone, Debug)]
pub struct Behaviour {
    /// The frames that each `TelemetryStream` call sends, in order. Defaults to no frames.
    pub frames: Vec<TelemetryStreamResponse>,
    /// The gap between two frames on a stream. The first frame goes out at once.
    /// Defaults to 20 ms.
    pub interval: Duration,
    /// What a stream does after the last frame. Defaults to [`AfterFrames::Freeze`].
    pub after_frames: AfterFrames,
    /// Zero-based indices of the stream messages to corrupt on the wire. The count starts again
    /// on each stream. The client receives bytes that do not decode as a `TelemetryStreamResponse`.
    /// Defaults to no indices.
    pub corrupt_frames: BTreeSet<usize>,
    /// How `ListTriggerableActions` answers. Defaults to an empty action list.
    pub list_actions: ListActions,
    /// How `TriggerGameAction` answers. Defaults to [`Triggers::default`].
    pub triggers: Triggers,
    /// `None` accepts every call, like a game build without passphrases.
    pub passphrase: Option<String>,
}

impl Default for Behaviour {
    fn default() -> Self {
        Self {
            frames: Vec::new(),
            interval: Duration::from_millis(20),
            after_frames: AfterFrames::Freeze,
            corrupt_frames: BTreeSet::new(),
            list_actions: ListActions::Ok(Vec::new()),
            triggers: Triggers::default(),
            passphrase: None,
        }
    }
}

/// What the mock server observed since it started. [`MockServer::counters`](crate::MockServer::counters)
/// returns a copy.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    /// The time of each admitted `ListTriggerableActions` call, failed calls included.
    pub list_actions_calls: Vec<Instant>,
    /// The `action_name` of each admitted `TriggerGameAction` call, failed calls included.
    pub trigger_calls: Vec<String>,
    /// The `hold_ms` of each admitted `TriggerGameAction` call, in the same order as `trigger_calls`.
    pub trigger_holds: Vec<Option<u32>>,
    /// The number of `TelemetryStream` calls, calls refused for the passphrase included.
    pub stream_opens: usize,
    /// The number of frames sent on all streams, corrupted frames included.
    pub frames_sent: usize,
    /// The number of stream messages corrupted on the wire.
    pub frames_corrupted: usize,
    /// The number of calls refused with `UNAUTHENTICATED` because the passphrase was missing or wrong.
    /// A stream that ends because the passphrase changed counts once.
    pub rejected_calls: usize,
}

pub(crate) struct MockState {
    behaviour: Mutex<Behaviour>,
    counters: Mutex<Counters>,
}

impl MockState {
    pub(crate) fn new(behaviour: Behaviour) -> Self {
        Self {
            behaviour: Mutex::new(behaviour),
            counters: Mutex::new(Counters::default()),
        }
    }

    pub(crate) fn behaviour(&self) -> Behaviour {
        self.behaviour.lock().clone()
    }

    pub(crate) fn update_behaviour(&self, edit: impl FnOnce(&mut Behaviour)) {
        edit(&mut self.behaviour.lock());
    }

    pub(crate) fn counters(&self) -> Counters {
        self.counters.lock().clone()
    }

    pub(crate) fn corrupt_frames(&self) -> BTreeSet<usize> {
        self.behaviour.lock().corrupt_frames.clone()
    }

    /// `Ok(None)` means never answer.
    pub(crate) fn on_list_actions(&self) -> Result<Option<Vec<TriggerableAction>>, (Code, String)> {
        let call_index = {
            let mut counters = self.counters.lock();
            counters.list_actions_calls.push(Instant::now());
            counters.list_actions_calls.len() - 1
        };

        match self.behaviour.lock().list_actions.clone() {
            ListActions::Ok(actions) => Ok(Some(actions)),
            ListActions::Fail { code, message } => Err((code, message)),
            ListActions::Hang => Ok(None),
            ListActions::OkThenFail {
                calls_ok,
                actions,
                code,
                message,
            } => {
                if call_index < calls_ok {
                    Ok(Some(actions))
                } else {
                    Err((code, message))
                }
            }
        }
    }

    pub(crate) fn on_trigger(
        &self,
        action_name: &str,
        hold_ms: Option<u32>,
    ) -> Result<TriggerGameActionStatus, (Code, String)> {
        {
            let mut counters = self.counters.lock();
            counters.trigger_calls.push(action_name.to_owned());
            counters.trigger_holds.push(hold_ms);
        }

        let triggers = self.behaviour.lock().triggers.clone();
        if let Some(error) = triggers.error {
            return Err(error);
        }
        Ok(triggers
            .per_action
            .get(action_name)
            .copied()
            .unwrap_or(triggers.default))
    }

    /// Whether `authorization` carries the current passphrase; a refusal is counted.
    pub(crate) fn admits(&self, authorization: Option<&str>) -> bool {
        let admitted = match &self.behaviour.lock().passphrase {
            None => true,
            Some(passphrase) => {
                authorization.and_then(|value| value.strip_prefix("Bearer "))
                    == Some(passphrase.as_str())
            }
        };
        if !admitted {
            self.counters.lock().rejected_calls += 1;
        }
        admitted
    }

    pub(crate) fn record_stream_open(&self) {
        self.counters.lock().stream_opens += 1;
    }

    pub(crate) fn record_frame_sent(&self) {
        self.counters.lock().frames_sent += 1;
    }

    pub(crate) fn record_corrupted_frame(&self) {
        self.counters.lock().frames_corrupted += 1;
    }
}
