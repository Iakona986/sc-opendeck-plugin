mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use common::{game_faces, shows_game_face, FakeApp, GameFace, ANNUNCIATOR, STATUS};
use sc_streamdeck::keys::annunciator::{image_path, Phase, State, SYSTEMS};
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::{
    vehicle_annunciator::AnnunciatorState, ActorFrame, ActorVitals, TelemetryStreamResponse,
    VehicleAnnunciator, VehicleFrame, VehicleState,
};
use serde_json::{json, Value};

const STATUS_KEY: &str = "status-key";

const UNTIL_STALE: Duration = Duration::from_secs(9);

const AFTER_STALE: Duration = Duration::from_millis(1_500);

fn context_of(system: &str) -> String {
    format!("ann-{system}")
}

fn flashing_frames(count: usize) -> Vec<TelemetryStreamResponse> {
    let raw = AnnunciatorState::MajorFlashing as i32;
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
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    annunciators: Some(VehicleAnnunciator {
                        pwr: raw,
                        wpn: raw,
                        thr: raw,
                        shld: raw,
                        cool: raw,
                        qdrv: raw,
                        radr: raw,
                        prox: raw,
                        hit: raw,
                        misl: raw,
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        })
        .collect()
}

fn set_image(command: &Value) -> Option<(String, String)> {
    if command["event"] != "setImage" {
        return None;
    }
    Some((
        command["context"].as_str()?.to_owned(),
        command["payload"]["image"].as_str()?.to_owned(),
    ))
}

fn images_by_key(commands: &[Value]) -> BTreeMap<String, Vec<String>> {
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (context, image) in commands.iter().filter_map(set_image) {
        grouped.entry(context).or_default().push(image);
    }
    grouped
}

#[tokio::test]
async fn a_frozen_major_flashing_frame_emits_one_stale_frame_per_annunciator_and_then_stops() {
    let mock = MockServer::builder()
        .frames(flashing_frames(20))
        .interval(Duration::from_millis(50))
        .freeze()
        .actions([("v_lights", "vehicle")])
        .start()
        .await;

    let in_game = game_faces(GameFace::InGame, false);
    let stale_faces = game_faces(GameFace::Stale, false);
    let mut app = FakeApp::start().await;
    app.send_global_settings(&mock.addr().to_string(), "info")
        .await;
    app.will_appear(STATUS, STATUS_KEY, json!({})).await;
    for system in SYSTEMS {
        app.will_appear(
            ANNUNCIATOR,
            &context_of(system),
            json!({ "field_id": format!("ann_{system}") }),
        )
        .await;
    }

    app.wait_for(|command| shows_game_face(command, STATUS_KEY, &in_game))
        .await;

    let live = app.collect_for(UNTIL_STALE).await;
    assert!(
        live.iter()
            .any(|command| shows_game_face(command, STATUS_KEY, &stale_faces)),
        "the frozen frame never went stale, so nothing below was exercised"
    );

    let shown = images_by_key(&live);
    for system in SYSTEMS {
        let context = context_of(system);
        let images = shown
            .get(&context)
            .unwrap_or_else(|| panic!("{system} never painted"));

        let lit = image_path(system, State::FlashMajor, Phase::Lit);
        let dark = image_path(system, State::FlashMajor, Phase::Dark);
        let stale = image_path(system, State::FlashMajor, Phase::Stale);

        assert!(
            images.iter().filter(|image| **image == lit).count() > 3
                && images.iter().filter(|image| **image == dark).count() > 3,
            "{system} did not blink: {images:?}"
        );

        assert_eq!(
            images.iter().filter(|image| **image == stale).count(),
            1,
            "{system} emitted the stale frame more than once: {images:?}"
        );
        assert_eq!(
            images.last().map(String::as_str),
            Some(stale.as_str()),
            "{system} kept painting after going stale: {images:?}"
        );

        assert_ne!(stale, image_path(system, State::Warning, Phase::Steady));
        assert_ne!(stale, lit);
        assert_ne!(stale, dark);
    }

    let quiet = app.collect_for(AFTER_STALE).await;
    let noisy: BTreeSet<String> = quiet
        .iter()
        .filter_map(set_image)
        .map(|(context, _)| context)
        .filter(|context| context.starts_with("ann-"))
        .collect();
    assert!(
        noisy.is_empty(),
        "a stale annunciator kept emitting: {:?}",
        images_by_key(&quiet)
    );

    app.shutdown().await;
    mock.shutdown().await;
}

#[tokio::test]
async fn the_stale_art_on_disk_is_not_the_major_on_art() {
    let bundle = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sc_streamdeck::BUNDLE_DIR);
    let read = |relative: String| {
        std::fs::read(bundle.join(&relative))
            .unwrap_or_else(|error| panic!("{relative}: {error} — run `cargo xtask ann-art`"))
    };

    for system in SYSTEMS {
        let stale = read(image_path(system, State::FlashMajor, Phase::Stale));
        assert_ne!(
            stale,
            read(image_path(system, State::Warning, Phase::Steady)),
            "{system}: the stale frame is byte-identical to the `major_on` art"
        );
        assert_ne!(
            stale,
            read(image_path(system, State::FlashMajor, Phase::Lit)),
            "{system}: the stale frame is the lit half of the blink"
        );
    }
}
