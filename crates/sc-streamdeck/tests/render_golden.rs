use std::path::PathBuf;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use sc_streamdeck::render::gauge::{
    Area, Band, BarSize, BarsLook, Corners, Direction, Gauge, GaugeStyle, LabelPos, Layout,
    LineLook, ProgressLayout, ProgressLook, TextSize, Visual, BAR_BUCKETS, GRAPH_LEVELS,
};
use sc_streamdeck::render::{self, Document, KEY_SIZE};
use sc_streamdeck::style::{Face, FaceKind, Role, Shade, Theme};
use tiny_skia::{Color, Paint, Pixmap, Rect, Transform};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn assert_golden(name: &str, document: &Document, beneath: Option<&Pixmap>) {
    let rendered = document
        .png_bytes(beneath)
        .expect("the template renders and encodes");

    let path = golden_dir().join(format!("{name}.png"));
    if std::env::var_os("UPDATE_GOLDENS").is_some() || !path.exists() {
        std::fs::create_dir_all(golden_dir()).expect("the golden directory is writable");
        std::fs::write(&path, &rendered).expect("the golden is writable");
        assert!(
            std::env::var_os("UPDATE_GOLDENS").is_some(),
            "`{name}` had no golden; one has been written to {}, review it and commit it",
            path.display()
        );
        return;
    }

    let expected = std::fs::read(&path).expect("the golden is readable");
    if rendered == expected {
        return;
    }

    let drawn = document
        .rasterise(beneath)
        .expect("the template renders")
        .take();
    let stored = Pixmap::decode_png(&expected).expect("the golden is a PNG");
    let same_pixels = drawn == stored.take();

    panic!(
        "`{name}` differs from its golden: {} bytes rendered against {} stored, and the pixels are \
         {}. Rerun with UPDATE_GOLDENS=1 if the change was intended.",
        rendered.len(),
        expected.len(),
        if same_pixels {
            "IDENTICAL — this is an encoder setting change, not a visual one"
        } else {
            "DIFFERENT — this is a real rendering change, review the image before re-blessing"
        }
    );
}

fn art() -> Pixmap {
    let mut pixmap = Pixmap::new(KEY_SIZE, KEY_SIZE).expect("a 144×144 surface");
    for band in 0..12u8 {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(
            20 + band * 8,
            40 + band * 4,
            90 - band * 4,
            255,
        ));
        let rect = Rect::from_xywh(0.0, f32::from(band) * 12.0, 144.0, 12.0).expect("a valid band");
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }
    pixmap
}

#[test]
fn the_three_layouts_render_as_they_did() {
    let cases: Vec<(&str, Gauge<'_>)> = vec![
        ("number_nominal", Gauge::new("ALT", "1417")),
        (
            "number_warn",
            Gauge {
                band: Band::Warn,
                ..Gauge::new("EXT TMP", "62.5")
            },
        ),
        (
            "number_crit",
            Gauge {
                band: Band::Crit,
                ..Gauge::new("EXT TMP", "88.0")
            },
        ),
        (
            "number_absent",
            Gauge {
                band: Band::Absent,
                ..Gauge::new("H2 FUEL", "\u{2014}")
            },
        ),
        (
            "bar_empty",
            Gauge {
                bucket: Some(0),
                style: GaugeStyle::from_layout(Layout::Bar),
                ..Gauge::new("H2 FUEL", "")
            },
        ),
        (
            "bar_half",
            Gauge {
                bucket: Some(BAR_BUCKETS / 2),
                style: GaugeStyle::from_layout(Layout::Bar),
                ..Gauge::new("H2 FUEL", "")
            },
        ),
        (
            "bar_full",
            Gauge {
                bucket: Some(BAR_BUCKETS),
                style: GaugeStyle::from_layout(Layout::Bar),
                ..Gauge::new("H2 FUEL", "")
            },
        ),
        (
            "number_bar_nominal",
            Gauge {
                bucket: Some(15),
                style: GaugeStyle::from_layout(Layout::NumberBar),
                ..Gauge::new("H2 FUEL", "73")
            },
        ),
        (
            "number_bar_crit",
            Gauge {
                bucket: Some(2),
                band: Band::Crit,
                style: GaugeStyle::from_layout(Layout::NumberBar),
                ..Gauge::new("H2 FUEL", "9")
            },
        ),
        (
            "si_suffix",
            Gauge {
                ..Gauge::new("UEC", "1.23M")
            },
        ),
        (
            "enum_value",
            Gauge {
                ..Gauge::new("GEAR", "DEPLOYED")
            },
        ),
    ];

    for (name, gauge) in cases {
        assert_golden(name, &gauge.render(false), None);
    }
}

#[test]
fn overlong_values_render_and_stay_inside_the_key() {
    let digits = format!("{:.1}", f64::from(f32::MAX));
    assert!(digits.chars().count() >= 39, "{digits}");

    let cases: Vec<(&str, Gauge<'_>)> = vec![
        ("overflow_39_digits", Gauge::new("VSI", &digits)),
        (
            "overflow_long_name",
            Gauge::new("SHIP", "Constellation Andrmd"),
        ),
        (
            "overflow_with_bar",
            Gauge {
                bucket: Some(7),
                style: GaugeStyle::from_layout(Layout::NumberBar),
                ..Gauge::new("H2 FUEL", &digits)
            },
        ),
    ];

    for (name, gauge) in cases {
        let document = gauge.render(false);
        assert_golden(name, &document, None);
        assert_no_ink_at_the_edges(name, &document);
    }
}

#[test]
fn the_styled_visuals_render_as_blessed() {
    let series: Vec<Option<u8>> = (0..24u8)
        .map(|i| {
            let wave = [0u8, 3, 1, 6, 4, 9, 7][usize::from(i % 7)];
            let rise = u16::from(i) * u16::from(GRAPH_LEVELS) / 30;
            (i != 9).then_some((u8::try_from(rise).expect("small") + wave).min(GRAPH_LEVELS))
        })
        .collect();
    let dead = Face::from_settings(&serde_json::json!({}), true, FaceKind::Drawn);
    let with = |visual: Visual, edit: &dyn Fn(&mut GaugeStyle)| {
        let mut style = GaugeStyle::with_visual(visual);
        edit(&mut style);
        style
    };

    let cases: Vec<(&str, Gauge<'_>)> = vec![
        (
            "style_progress_segments",
            Gauge {
                bucket: Some(14),
                style: with(Visual::Progress, &|s| s.progress = ProgressLook::Segments),
                ..Gauge::new("SHIELDS", "70")
            },
        ),
        (
            "style_progress_vertical",
            Gauge {
                bucket: Some(9),
                style: with(Visual::Progress, &|s| {
                    s.direction = Direction::BottomToTop;
                    s.layout = ProgressLayout::Side;
                }),
                ..Gauge::new("QT FUEL", "45")
            },
        ),
        (
            "style_progress_fill",
            Gauge {
                bucket: Some(12),
                style: with(Visual::Progress, &|s| {
                    s.layout = ProgressLayout::Fill;
                    s.direction = Direction::BottomToTop;
                }),
                ..Gauge::new("H2 FUEL", "60")
            },
        ),
        (
            "style_ring",
            Gauge {
                bucket: Some(16),
                style: with(Visual::Ring, &|_| {}),
                ..Gauge::new("HEALTH", "80")
            },
        ),
        (
            "style_ring_ticks",
            Gauge {
                bucket: Some(5),
                band: Band::Crit,
                style: with(Visual::Ring, &|s| s.progress = ProgressLook::Segments),
                ..Gauge::new("OXYGEN", "25")
            },
        ),
        (
            "style_line_gradient",
            Gauge {
                style: with(Visual::Line, &|_| {}),
                history: &series,
                ..Gauge::new("SPEED", "214")
            },
        ),
        (
            "style_line_pixels",
            Gauge {
                style: with(Visual::Line, &|s| {
                    s.line = LineLook::Pixels;
                    s.value_show = false;
                    s.label_pos = LabelPos::Bottom;
                }),
                history: &series,
                ..Gauge::new("ALT", "1417")
            },
        ),
        (
            "style_bars",
            Gauge {
                style: with(Visual::Bars, &|s| s.graph_points = 12),
                history: &series[12..],
                ..Gauge::new("G LOAD", "3.2")
            },
        ),
        (
            "style_bars_segments",
            Gauge {
                style: with(Visual::Bars, &|s| {
                    s.bars = BarsLook::Segments;
                    s.graph_points = 10;
                    s.label_show = false;
                    s.area = Area::Off;
                }),
                history: &series[14..],
                ..Gauge::new("HEAT", "62")
            },
        ),
        (
            "style_big_number",
            Gauge {
                style: with(Visual::Plain, &|s| {
                    s.value_size = TextSize::Huge;
                    s.label_pos = LabelPos::Bottom;
                    s.label_size = TextSize::Small;
                }),
                ..Gauge::new("CREW", "247")
            },
        ),
        (
            "style_dead",
            Gauge {
                bucket: Some(15),
                style: GaugeStyle::from_layout(Layout::NumberBar),
                face: Some(&dead),
                ..Gauge::new("H2 FUEL", "73")
            },
        ),
    ];

    for (name, gauge) in cases {
        let document = gauge.render(false);
        assert_golden(name, &document, None);
    }
}

#[test]
fn every_readout_face_renders_as_blessed() {
    use sc_streamdeck::render::font::Face;
    for face in Face::ALL {
        let gauge = Gauge {
            bucket: Some(15),
            style: GaugeStyle {
                value_font: face,
                ..GaugeStyle::from_layout(Layout::NumberBar)
            },
            ..Gauge::new("H2 FUEL", "73.4")
        };
        let name = format!("font_{}", format!("{face:?}").to_lowercase());
        assert_golden(&name, &gauge.render(false), None);
        let suffixed = Gauge {
            style: GaugeStyle {
                value_font: face,
                ..GaugeStyle::default()
            },
            ..Gauge::new("UEC", "1.23M")
        };
        assert_golden(&format!("{name}_suffix"), &suffixed.render(false), None);
    }
}

#[test]
fn the_toggle_looks_render_as_blessed() {
    use sc_streamdeck::render::toggle::{Lit, Toggle, ToggleStyle};
    use sd_protocol::ImageSource;

    let alive = Face::from_settings(&serde_json::json!({}), false, FaceKind::Art);
    let dead = Face::from_settings(&serde_json::json!({}), true, FaceKind::Art);
    let mut art = Pixmap::new(KEY_SIZE, KEY_SIZE).expect("a surface");
    art.fill(Color::from_rgba8(14, 60, 52, 255));

    let cases = [
        (
            "toggle_solid_on",
            r#"{"toggle_style":"solid"}"#,
            Lit::On,
            "DEPLOYED",
            &alive,
            false,
        ),
        (
            "toggle_outline_moving",
            r#"{"toggle_style":"outline"}"#,
            Lit::Moving,
            "DEPLOYING",
            &alive,
            false,
        ),
        (
            "toggle_art_glow",
            r#"{"border":"glow","label_show":true}"#,
            Lit::On,
            "ON",
            &alive,
            true,
        ),
        (
            "toggle_outline_dead",
            r#"{"toggle_style":"outline"}"#,
            Lit::Off,
            "RETRACTED",
            &dead,
            false,
        ),
    ];
    for (name, settings, lit, word, face, with_art) in cases {
        let toggle = Toggle {
            header: "FLT",
            positions: None,
            label: "GEAR",
            word,
            lit,
            style: ToggleStyle::from_settings(&serde_json::from_str(settings).expect("json")),
            face,
            step: 4,
            reverse: false,
            veil: None,
            press: None,
            trace: None,
        };
        let image = toggle.compose(with_art.then_some(&art)).expect("composes");
        let ImageSource::Base64(uri) = image else {
            panic!("a composited toggle is a data URI");
        };
        let bytes = STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64");
        assert_golden_bytes(name, &bytes);
    }
}

#[test]
fn the_moving_animations_render_as_blessed() {
    use sc_streamdeck::render::toggle::{Lit, Toggle, ToggleStyle};
    use sd_protocol::ImageSource;

    let face = Face::from_settings(&serde_json::json!({}), false, FaceKind::Art);
    let mut art = Pixmap::new(KEY_SIZE, KEY_SIZE).expect("a surface");
    art.fill(Color::from_rgba8(14, 60, 52, 255));
    for motion in ["chase", "pulse", "blink", "steady"] {
        for (look, settings, with_art) in [
            (
                "outline",
                format!(r#"{{"toggle_style":"outline","transient_motion":"{motion}"}}"#),
                false,
            ),
            ("art", format!(r#"{{"transient_motion":"{motion}"}}"#), true),
        ] {
            for step in [0u8, 4, 8, 12] {
                let toggle = Toggle {
                    header: "FLT",
                    positions: None,
                    label: "GEAR",
                    word: "DEPLOYING",
                    lit: Lit::Moving,
                    style: ToggleStyle::from_settings(
                        &serde_json::from_str(&settings).expect("json"),
                    ),
                    face: &face,
                    step,
                    reverse: false,
                    veil: None,
                    press: None,
                    trace: None,
                };
                let ImageSource::Base64(uri) =
                    toggle.compose(with_art.then_some(&art)).expect("composes")
                else {
                    panic!("a composited toggle is a data URI");
                };
                let bytes = STANDARD
                    .decode(uri.trim_start_matches("data:image/png;base64,"))
                    .expect("base64");
                assert_golden_bytes(&format!("motion_{motion}_{look}_{step:02}"), &bytes);
            }
        }
    }
}

#[test]
fn the_game_key_faces_render_as_blessed() {
    use sc_streamdeck::keys::game::key::{picture, Effect, GameKeyStyle, Scene, Shown, View};
    use sc_streamdeck::keys::game::Watch;

    let style = GameKeyStyle::from_settings(&serde_json::json!({}));
    let face = Face::from_settings(&serde_json::json!({}), false, FaceKind::Drawn);
    let watch = Watch::default();
    let scene = |shown, view, demo, lap| Scene {
        shown,
        view,
        demo,
        lap,
        effect: Effect::Steady,
        effect_step: 0,
        low: false,
        breath: 0,
    };
    for (name, scene) in [
        ("game_in_game", scene(Shown::InGame, View::Emblem, false, 0)),
        (
            "game_loading",
            scene(Shown::Loading, View::Emblem, false, 8),
        ),
        ("game_menu", scene(Shown::Menu, View::Emblem, false, 0)),
        (
            "game_offline",
            scene(Shown::Offline, View::Emblem, false, 0),
        ),
        (
            "game_starting",
            scene(Shown::Starting, View::Emblem, false, 20),
        ),
        ("game_demo", scene(Shown::InGame, View::Emblem, true, 0)),
        (
            "game_fps_debug_off",
            scene(Shown::InGame, View::Fps, false, 0),
        ),
    ] {
        assert_golden(name, &picture(&style, &face, &scene, &watch).finish(), None);
    }
}

#[test]
fn the_trigger_stale_and_alignment_looks_render_as_blessed() {
    use sc_streamdeck::render::gauge::LabelAlign;
    use sc_streamdeck::render::trigger_face::{TriggerFace, TriggerStyle};
    use sd_protocol::ImageSource;

    let decode = |image: ImageSource| {
        let ImageSource::Base64(uri) = image else {
            panic!("a composited key is a data URI");
        };
        STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64")
    };

    let mut icon = Pixmap::new(KEY_SIZE, KEY_SIZE).expect("a surface");
    icon.fill(Color::from_rgba8(4, 6, 8, 255));
    let mut paint = Paint::default();
    paint.set_color_rgba8(225, 235, 245, 255);
    for (x, y, w, h) in [
        (40.0, 36.0, 64.0, 14.0),
        (65.0, 36.0, 14.0, 72.0),
        (40.0, 94.0, 64.0, 14.0),
    ] {
        let rect = Rect::from_xywh(x, y, w, h).expect("a valid rect");
        icon.fill_rect(rect, &paint, Transform::identity(), None);
    }

    let face = Face::from_settings(&serde_json::json!({}), false, FaceKind::Art);
    for (name, settings, press) in [
        ("trigger_art_framed", r#"{"border":"thin"}"#, None),
        ("trigger_glyph", r#"{"icon_style":"glyph"}"#, None),
        (
            "trigger_glyph_label",
            r#"{"icon_style":"glyph_label"}"#,
            None,
        ),
        ("trigger_label", r#"{"icon_style":"label"}"#, None),
        (
            "trigger_press_flash",
            r#"{"icon_style":"glyph","press_effect":"flash"}"#,
            Some(1),
        ),
        (
            "trigger_press_ripple",
            r#"{"icon_style":"glyph","press_effect":"ripple"}"#,
            Some(3),
        ),
        (
            "trigger_press_glow",
            r#"{"icon_style":"glyph","press_effect":"glow"}"#,
            Some(1),
        ),
        ("trigger_stale", "{}", None),
    ] {
        let trigger = TriggerFace {
            label: "LIGHTS",
            style: TriggerStyle::from_settings(
                &serde_json::from_str(settings).expect("json"),
                &Theme::default(),
                Shade::Role(Role::Accent),
            ),
            face: &face,
            press,
            veil: (name == "trigger_stale").then_some(render::stale::Veil::Stale),
        };
        assert_golden_bytes(
            name,
            &decode(trigger.compose(Some(&icon)).expect("composes")),
        );
    }

    let gauge = Gauge {
        bucket: Some(15),
        style: GaugeStyle::from_layout(Layout::NumberBar),
        ..Gauge::new("H2 FUEL", "73")
    };
    let stale = gauge
        .render(false)
        .png_image_finished(&[], true)
        .expect("renders");
    assert_golden_bytes("gauge_stale", &decode(stale));

    for (name, pos) in [
        ("label_top_edge", LabelPos::Top),
        ("label_bottom_edge", LabelPos::BottomEdge),
    ] {
        let pinned = Gauge {
            style: GaugeStyle {
                label_pos: pos,
                ..GaugeStyle::with_visual(Visual::Plain)
            },
            ..Gauge::new("ALT", "1417")
        };
        assert_golden(name, &pinned.render(false), None);
    }

    for (name, align) in [
        ("label_left", LabelAlign::Left),
        ("label_right", LabelAlign::Right),
    ] {
        let aligned = Gauge {
            style: GaugeStyle {
                label_align: Some(align),
                ..GaugeStyle::from_layout(Layout::NumberBar)
            },
            ..gauge.clone()
        };
        assert_golden(name, &aligned.render(false), None);
    }
}

#[test]
fn the_boost_phases_render_as_blessed() {
    use sc_streamdeck::keys::{boost, KeyInstance, BOOST};
    use sc_streamdeck::tick::{FlashPhase, RenderContext};
    use sc_telemetry_proto::v1::{
        TelemetryStreamResponse, VehicleFlight, VehicleFlightInstruments, VehicleFrame,
        VehicleState, VehicleThrusterBoost,
    };
    use sd_protocol::{ImageSource, Outbound};

    let frame =
        |output: f32, reserves: f32, engaged: bool, critical: bool| TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            boost: Some(VehicleThrusterBoost {
                                engaged,
                                output,
                                reserves,
                                critical,
                            }),
                            ..VehicleFlightInstruments::default()
                        }),
                        ..VehicleFlight::default()
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        };
    for (name, settings, f) in [
        ("boost_idle", "{}", frame(0.0, 1.0, false, false)),
        ("boost_recharge", "{}", frame(0.0, 0.6, false, true)),
        ("boost_spool", "{}", frame(0.45, 0.9, true, false)),
        ("boost_active", "{}", frame(1.0, 0.62, true, false)),
        ("boost_critical", "{}", frame(1.0, 0.12, true, true)),
        (
            "boost_ring_active",
            r#"{"visual":"ring"}"#,
            frame(1.0, 0.62, true, false),
        ),
        (
            "boost_ready",
            r#"{"idle_show":"ready","idle_label":"READY"}"#,
            frame(0.0, 1.0, false, false),
        ),
    ] {
        let key = KeyInstance::new(
            BOOST,
            "DEVICE0",
            serde_json::from_str(settings).expect("json"),
        );
        let ctx = RenderContext {
            frame: Some(&f),
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let update = boost::render("k", &key, &ctx, |_| false).expect("paints");
        let [Outbound::SetImage { payload, .. }] = &update.commands[..] else {
            panic!("one setImage");
        };
        let ImageSource::Base64(uri) = &payload.image else {
            panic!("a data URI");
        };
        let bytes = STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64");
        assert_golden_bytes(name, &bytes);
    }
}

#[test]
fn the_progress_layouts_and_styles_render_as_blessed() {
    let at =
        |layout: ProgressLayout, progress: ProgressLook, size: BarSize, corners: Corners| Gauge {
            bucket: Some(13),
            style: GaugeStyle {
                layout,
                progress,
                bar_size: size,
                corners,
                ..GaugeStyle::with_visual(Visual::Progress)
            },
            ..Gauge::new("SHIELDS", "65")
        };
    for (name, gauge) in [
        (
            "layout_under",
            at(
                ProgressLayout::Under,
                ProgressLook::Solid,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
        (
            "layout_over",
            at(
                ProgressLayout::Over,
                ProgressLook::Solid,
                BarSize::Thin,
                Corners::Round,
            ),
        ),
        (
            "layout_side",
            at(
                ProgressLayout::Side,
                ProgressLook::Segments,
                BarSize::Normal,
                Corners::Square,
            ),
        ),
        (
            "layout_edge",
            at(
                ProgressLayout::Edge,
                ProgressLook::Solid,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
        (
            "layout_frame",
            at(
                ProgressLayout::Frame,
                ProgressLook::Glow,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
        (
            "layout_frame_ticks",
            at(
                ProgressLayout::Frame,
                ProgressLook::Fine,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
        (
            "style_fine",
            at(
                ProgressLayout::Under,
                ProgressLook::Fine,
                BarSize::Normal,
                Corners::Square,
            ),
        ),
        (
            "style_gradient",
            at(
                ProgressLayout::Under,
                ProgressLook::Gradient,
                BarSize::Thick,
                Corners::Round,
            ),
        ),
        (
            "style_outline",
            at(
                ProgressLayout::Under,
                ProgressLook::Outline,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
        (
            "style_glow",
            at(
                ProgressLayout::Under,
                ProgressLook::Glow,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
        (
            "style_fill_gradient",
            at(
                ProgressLayout::Fill,
                ProgressLook::Gradient,
                BarSize::Normal,
                Corners::Round,
            ),
        ),
    ] {
        assert_golden(name, &gauge.render(false), None);
    }
    for (name, look) in [
        ("ring_gradient", ProgressLook::Gradient),
        ("ring_glow", ProgressLook::Glow),
        ("ring_outline", ProgressLook::Outline),
        ("ring_fine", ProgressLook::Fine),
    ] {
        let gauge = Gauge {
            bucket: Some(13),
            style: GaugeStyle {
                progress: look,
                ..GaugeStyle::with_visual(Visual::Ring)
            },
            ..Gauge::new("SHIELDS", "65")
        };
        assert_golden(name, &gauge.render(false), None);
    }
}

#[test]
fn blood_spatter_builds_up_as_the_value_falls() {
    let art = art();
    for (name, bucket) in [
        ("spatter_100", BAR_BUCKETS),
        ("spatter_75", 15),
        ("spatter_50", 10),
        ("spatter_25", 5),
        ("spatter_0", 0),
    ] {
        let gauge = Gauge {
            bucket: Some(bucket),
            style: GaugeStyle::from_settings(
                &serde_json::json!({ "visual": "spatter" }),
                Layout::Number,
            ),
            ..Gauge::new("HEALTH", "80")
        };
        assert_golden(name, &gauge.render(true), Some(&art));
    }
}

fn assert_golden_bytes(name: &str, rendered: &[u8]) {
    let path = golden_dir().join(format!("{name}.png"));
    if std::env::var_os("UPDATE_GOLDENS").is_some() || !path.exists() {
        std::fs::write(&path, rendered).expect("the golden is writable");
        assert!(
            std::env::var_os("UPDATE_GOLDENS").is_some(),
            "`{name}` had no golden; one has been written to {}, review it",
            path.display()
        );
        return;
    }
    let expected = std::fs::read(&path).expect("the golden is readable");
    assert!(
        rendered == expected.as_slice(),
        "`{name}` differs from its golden; rerun with UPDATE_GOLDENS=1 if intended"
    );
}

fn assert_no_ink_at_the_edges(name: &str, document: &Document) {
    const MARGIN: u32 = 16;

    let pixmap = document.rasterise(None).expect("the template renders");
    let base = pixmap.pixel(0, 0).expect("the canvas has a corner");

    for y in 0..KEY_SIZE {
        for x in (0..MARGIN).chain(KEY_SIZE - MARGIN..KEY_SIZE) {
            let pixel = pixmap.pixel(x, y).expect("inside the canvas");
            assert_eq!(
                pixel, base,
                "`{name}` drew something at ({x}, {y}) — a value escaped the key"
            );
        }
    }
}

#[test]
fn bundled_art_is_composited_beneath_the_readout() {
    let gauge = Gauge {
        bucket: Some(15),
        style: GaugeStyle::from_layout(Layout::NumberBar),
        ..Gauge::new("H2 FUEL", "73")
    };
    let document = gauge.render(true);
    let art = art();
    assert_golden("over_art", &document, Some(&art));

    let composited = document.rasterise(Some(&art)).expect("renders");
    assert_eq!(
        composited.pixel(2, 2),
        art.pixel(2, 2),
        "the readout painted over the art in a corner it does not occupy"
    );
}

#[test]
fn the_svg_path_emits_a_data_uri_that_parses_as_svg() {
    let document = Gauge::new("ALT", "1417").render(false);
    let svg = document.as_str().to_owned();

    let image = document
        .into_svg_image()
        .expect("a composed document is SVG");
    let sd_protocol::ImageSource::Base64(uri) = image else {
        panic!("the SVG path must produce a data URI");
    };

    let encoded = uri
        .strip_prefix("data:image/svg+xml;base64,")
        .unwrap_or_else(|| panic!("wrong media type: {uri:.40}"));
    let decoded = STANDARD.decode(encoded).expect("valid base64");
    let decoded = String::from_utf8(decoded).expect("SVG is text");

    assert_eq!(
        decoded, svg,
        "the data URI must carry the document verbatim"
    );
    let tree = render::parse_svg(&decoded).expect("the emitted data URI is valid SVG");
    assert_eq!(tree.size().width(), KEY_SIZE as f32);
    assert_eq!(tree.size().height(), KEY_SIZE as f32);
}

#[test]
fn the_svg_path_survives_a_value_that_is_markup() {
    let document = Gauge::new("SHIP", "</text><script/>").render(false);
    assert!(document.into_svg_image().is_ok());
}
