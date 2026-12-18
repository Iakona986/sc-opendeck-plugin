mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{
    expected_digest, expected_shown, field_of, gauge_registry, silent_logger, varying_frame,
    SlowSink, VARYING_FIELDS,
};
use sc_streamdeck::outbound::{self, Outbox};
use sc_streamdeck::tick::{RenderTick, TICK};
use tokio::time::Instant;

const KEYS: usize = 32;

const PASSES: u32 = 200;

const SINK_COST: Duration = Duration::from_millis(8);

#[tokio::test(start_paused = true)]
async fn every_key_converges_on_the_final_frame_when_the_writer_cannot_keep_up() {
    for field in VARYING_FIELDS {
        assert_ne!(
            expected_digest(field, &varying_frame(7)),
            expected_digest(field, &varying_frame(8)),
            "`{field}` does not change between frames; the test would be vacuous"
        );
    }

    let outbox = Arc::new(Outbox::new(0));
    let (sink, log) = SlowSink::new(SINK_COST);
    let writer = outbound::spawn(Arc::clone(&outbox), sink, silent_logger());

    let keys = gauge_registry(KEYS);
    for context in keys.keys() {
        outbox.register(context);
    }

    let mut tick = RenderTick::new();
    for pass in 0..PASSES {
        tick.pass(
            Some(&varying_frame(pass)),
            true,
            &keys,
            &outbox,
            Instant::now(),
        );
        assert!(
            outbox.depth() <= KEYS,
            "the map grew past one entry per key at pass {pass}: {}",
            outbox.depth()
        );
        tokio::time::sleep(TICK).await;
    }

    let drain_deadline = Instant::now() + SINK_COST * u32::try_from(KEYS + 8).expect("fits");
    while outbox.depth() > 0 {
        assert!(
            Instant::now() < drain_deadline,
            "{} payloads never drained",
            outbox.depth()
        );
        tokio::time::sleep(SINK_COST).await;
    }
    writer.abort();

    let final_frame = varying_frame(PASSES - 1);
    let showing = log.showing();
    for index in 0..KEYS {
        let context = format!("key-{index}");
        assert_eq!(
            showing.get(&context),
            Some(&expected_shown(field_of(index), &final_frame)),
            "`{context}` ({}) ended up showing the wrong value",
            field_of(index)
        );
        assert_eq!(
            outbox.sent_digest(&context),
            Some(expected_digest(field_of(index), &final_frame)),
            "`{context}` recorded a digest it never wrote"
        );
    }

    assert!(
        log.len() < KEYS * PASSES as usize / 2,
        "the sink kept up ({} writes); the test proved nothing about coalescing",
        log.len()
    );
}

#[tokio::test(start_paused = true)]
async fn a_key_that_stops_changing_is_still_left_showing_its_last_value() {
    let outbox = Arc::new(Outbox::new(0));
    let (sink, log) = SlowSink::new(Duration::from_millis(20));
    let writer = outbound::spawn(Arc::clone(&outbox), sink, silent_logger());

    let keys = gauge_registry(8);
    for context in keys.keys() {
        outbox.register(context);
    }

    let mut tick = RenderTick::new();
    for pass in 0..40 {
        tick.pass(
            Some(&varying_frame(pass)),
            true,
            &keys,
            &outbox,
            Instant::now(),
        );
        tokio::time::sleep(TICK).await;
    }

    let settled = varying_frame(39);
    for _ in 0..40 {
        tick.pass(Some(&settled), true, &keys, &outbox, Instant::now());
        tokio::time::sleep(TICK).await;
    }
    writer.abort();

    assert_eq!(outbox.depth(), 0, "the backlog never cleared");
    let showing = log.showing();
    for index in 0..8 {
        let context = format!("key-{index}");
        assert_eq!(
            showing.get(&context),
            Some(&expected_shown(field_of(index), &settled)),
            "`{context}` is stuck on a value the game left behind"
        );
    }
}
