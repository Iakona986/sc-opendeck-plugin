// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

use sc_telemetry_proto::v1::{TelemetryStreamResponse, TriggerGameActionStatus};

#[test]
fn stream_response_sections_default_to_none() {
    let TelemetryStreamResponse {
        header,
        vehicle,
        weapons,
        events,
        actor,
        force_feedback,
        turret,
        game,
    } = TelemetryStreamResponse::default();

    assert!(header.is_none(), "header should default to None");
    assert!(vehicle.is_none(), "vehicle should default to None");
    assert!(weapons.is_none(), "weapons should default to None");
    assert!(events.is_none(), "events should default to None");
    assert!(actor.is_none(), "actor should default to None");
    assert!(
        force_feedback.is_none(),
        "force_feedback should default to None"
    );
    assert!(turret.is_none(), "turret should default to None");
    assert!(game.is_none(), "game should default to None");
}

#[test]
fn trigger_game_action_status_discriminants_are_stable() {
    let expected = [
        (
            TriggerGameActionStatus::Unspecified,
            0,
            "TRIGGER_GAME_ACTION_STATUS_UNSPECIFIED",
        ),
        (
            TriggerGameActionStatus::Ok,
            1,
            "TRIGGER_GAME_ACTION_STATUS_OK",
        ),
        (
            TriggerGameActionStatus::UnknownAction,
            2,
            "TRIGGER_GAME_ACTION_STATUS_UNKNOWN_ACTION",
        ),
        (
            TriggerGameActionStatus::MapInactive,
            3,
            "TRIGGER_GAME_ACTION_STATUS_MAP_INACTIVE",
        ),
        (
            TriggerGameActionStatus::RateLimited,
            4,
            "TRIGGER_GAME_ACTION_STATUS_RATE_LIMITED",
        ),
        (
            TriggerGameActionStatus::Failed,
            5,
            "TRIGGER_GAME_ACTION_STATUS_FAILED",
        ),
        (
            TriggerGameActionStatus::HoldNotAllowed,
            6,
            "TRIGGER_GAME_ACTION_STATUS_HOLD_NOT_ALLOWED",
        ),
        (
            TriggerGameActionStatus::Filtered,
            7,
            "TRIGGER_GAME_ACTION_STATUS_FILTERED",
        ),
    ];

    for (variant, value, name) in expected {
        assert_eq!(
            variant as i32, value,
            "{name} moved off discriminant {value}"
        );
        let decoded = TriggerGameActionStatus::try_from(value)
            .unwrap_or_else(|_| panic!("{value} should decode to {name}"));
        assert_eq!(decoded, variant, "{value} decoded to the wrong variant");
        assert_eq!(variant.as_str_name(), name, "proto name changed");
    }

    assert!(
        TriggerGameActionStatus::try_from(8).is_err(),
        "a ninth TriggerGameActionStatus was added — the plugin's status handling needs updating"
    );

    let covered = |status: TriggerGameActionStatus| match status {
        TriggerGameActionStatus::Unspecified
        | TriggerGameActionStatus::Ok
        | TriggerGameActionStatus::UnknownAction
        | TriggerGameActionStatus::MapInactive
        | TriggerGameActionStatus::RateLimited
        | TriggerGameActionStatus::Failed
        | TriggerGameActionStatus::HoldNotAllowed
        | TriggerGameActionStatus::Filtered => true,
    };
    assert!(covered(TriggerGameActionStatus::Ok));
}
