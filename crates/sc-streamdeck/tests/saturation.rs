mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{
    expected_digest, expected_shown, field_of, gauge_registry, silent_logger, varying_frame,
    SlowSink, VARYING_FIELDS,
};
use sc_streamdeck::outbound::{self, DrainClass, KeyUpdate, Outbox, DEFAULT_MAX_EMIT_RATE};
use sc_streamdeck::tick::{RenderTick, TICK};
use sc_telemetry_client::ConnectionStatus;
use sc_telemetry_mock::MockServer;
use sd_protocol::Outbound;
use tokio::time::Instant;

const KEYS: usize = 64;

const ANNUNCIATORS: usize = 10;

const FRAMES: usize = if cfg!(debug_assertions) { 1_600 } else { 3_500 };

const BASELINE: Duration = Duration::from_millis(if cfg!(debug_assertions) { 500 } else { 1_000 });

const SETTLE: Duration = Duration::from_millis(600);

const RUN_LIMIT: Duration = Duration::from_secs(if cfg!(debug_assertions) { 120 } else { 40 });

const _: () = assert!(
    FRAMES as u128 > BASELINE.as_millis() * 2,
    "FRAMES must give the render phase a real window after BASELINE"
);

#[ignore = "a 78 s stress test; run with --ignored before packaging"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thousand_frames_a_second_saturates_without_desyncing_or_skewing() {
    for field in VARYING_FIELDS {
        assert_ne!(
            expected_digest(field, &varying_frame(7)),
            expected_digest(field, &varying_frame(8)),
            "`{field}` does not change between frames; the saturation test would pass vacuously"
        );
    }

    let mock = MockServer::builder()
        .frames((0..FRAMES).map(|round| varying_frame(u32::try_from(round).expect("fits"))))
        .interval(Duration::from_millis(1))
        .freeze()
        .actions([("v_lights", "vehicle")])
        .start()
        .await;

    let (senders, receivers) = sc_telemetry_client::channels();
    let game = sc_telemetry_client::stream::spawn(
        sc_telemetry_client::Dial {
            addr: mock.addr().to_string(),
            passphrase: None,
            after_rejection: false,
            fast_until: None,
        },
        senders,
    );
    let mut status = receivers.status.clone();
    tokio::time::timeout(Duration::from_secs(10), async {
        while *status.borrow_and_update() != ConnectionStatus::Connected {
            status
                .changed()
                .await
                .expect("the game task keeps its sender");
        }
    })
    .await
    .expect("the mock accepts a connection");

    let outbox = Arc::new(Outbox::new(DEFAULT_MAX_EMIT_RATE));
    let (sink, log) = SlowSink::new(Duration::ZERO);
    let writer = outbound::spawn(Arc::clone(&outbox), sink, silent_logger());

    let mut keys = std::collections::HashMap::new();
    let mut frames = receivers.frames.clone();
    let mut tick = RenderTick::new();
    let mut interval = RenderTick::interval();
    let started = Instant::now();
    let cpu_at_start = cpu_time();
    let mut flash_enqueues: Vec<Instant> = Vec::new();
    let mut baseline: Option<(Duration, Option<Duration>)> = None;
    let mut render_started = started;
    let mut cpu_at_render_start = cpu_at_start;
    let mut replay_done_at: Option<Instant> = None;
    let mut repaints = 0usize;
    let final_frame = varying_frame(u32::try_from(FRAMES - 1).expect("fits"));
    let mut saw_final = false;

    loop {
        interval.tick().await;
        let now = Instant::now();
        assert!(
            now.duration_since(started) < RUN_LIMIT,
            "the run never finished; {} payloads still queued",
            outbox.depth()
        );

        if baseline.is_some() && replay_done_at.is_none() {
            let phase = tick.phase();
            flash_enqueues.push(now);
            let art = if phase.major { "major_on" } else { "major_off" };
            for index in 0..ANNUNCIATORS {
                let context = annunciator(index);
                outbox.enqueue_if_changed(
                    &context,
                    KeyUpdate::new(
                        DrainClass::Flash,
                        art,
                        vec![Outbound::set_title(&context, art)],
                    ),
                );
            }
        }

        {
            let frame = frames.borrow_and_update();
            saw_final |= frame.as_ref() == Some(&final_frame);
            let outcome = tick.pass(frame.as_ref(), true, &keys, &outbox, now);
            if baseline.is_some() {
                repaints += outcome.enqueued;
            }
        }

        assert!(
            outbox.depth() <= KEYS + ANNUNCIATORS,
            "the map grew past one entry per live key: {}",
            outbox.depth()
        );

        if baseline.is_none() {
            if now.duration_since(started) < BASELINE {
                continue;
            }
            baseline = Some((
                now.duration_since(started),
                cpu_time()
                    .zip(cpu_at_start)
                    .map(|(after, before)| after.saturating_sub(before)),
            ));
            keys = gauge_registry(KEYS);
            for context in keys.keys() {
                outbox.register(context);
            }
            for index in 0..ANNUNCIATORS {
                outbox.register(&annunciator(index));
            }
            render_started = now;
            cpu_at_render_start = cpu_time();
            continue;
        }

        match replay_done_at {
            None => {
                if saw_final {
                    replay_done_at = Some(now);
                }
            }
            Some(done) => {
                if now.duration_since(done) >= SETTLE && outbox.depth() == 0 {
                    break;
                }
            }
        }
    }

    let cpu = cpu_time()
        .zip(cpu_at_render_start)
        .map(|(after, before)| after.saturating_sub(before));
    let (baseline_wall, baseline_cpu) = baseline.expect("the baseline phase always completes");
    let replay_done = replay_done_at.expect("the loop only exits after the replay ends");
    let driving = replay_done.duration_since(render_started);
    writer.abort();
    game.abort();

    let written = log.all();
    let under_load = written
        .iter()
        .filter(|write| write.at >= render_started && write.at <= replay_done)
        .count();
    #[allow(clippy::cast_precision_loss)]
    let rate = under_load as f64 / driving.as_secs_f64();
    assert!(
        rate <= f64::from(DEFAULT_MAX_EMIT_RATE) * 1.05,
        "the deck was fed at {rate:.0} msg/sec, past the {DEFAULT_MAX_EMIT_RATE} msg/sec valve"
    );

    assert!(
        rate > f64::from(DEFAULT_MAX_EMIT_RATE) * 0.7,
        "only {rate:.0} msg/sec went out; the run never actually saturated"
    );

    let showing = log.showing();
    for index in 0..KEYS {
        let context = format!("key-{index}");
        assert_eq!(
            outbox.sent_digest(&context),
            Some(expected_digest(field_of(index), &final_frame)),
            "`{context}` ({}) desynced under saturation",
            field_of(index)
        );
        assert_eq!(
            showing.get(&context),
            Some(&expected_shown(field_of(index), &final_frame)),
            "`{context}` ({}) shows an image that does not match its digest",
            field_of(index)
        );
    }

    let mut worst = Duration::ZERO;
    let mut worst_context = String::new();
    for index in 0..ANNUNCIATORS {
        let context = annunciator(index);
        for write in log.for_context(&context) {
            let queued = flash_enqueues
                .iter()
                .rev()
                .find(|at| **at <= write.at)
                .copied()
                .expect("a flash payload cannot be written before it is queued");
            let delay = write.at.duration_since(queued);
            if delay > worst {
                worst = delay;
                worst_context = context.clone();
            }
        }
    }
    let skew_bound = TICK;
    assert!(
        worst < skew_bound,
        "`{worst_context}` blinked {worst:?} late — past {skew_bound:?}, so the warning keys \
         are visibly out of step"
    );
    assert!(
        log.for_context(&annunciator(0)).len() > 10,
        "the flash class produced almost no traffic; the skew bound proves nothing"
    );

    let rendering_wall = Instant::now().duration_since(render_started);
    if let (Some(cpu), Some(baseline_cpu)) = (cpu, baseline_cpu) {
        let total = cpu.as_secs_f64() / rendering_wall.as_secs_f64();
        let floor = baseline_cpu.as_secs_f64() / baseline_wall.as_secs_f64();
        let marginal = (total - floor).max(0.0);

        let per_repaint =
            Duration::from_secs_f64(marginal * rendering_wall.as_secs_f64() / repaints as f64);

        let budget = if cfg!(debug_assertions) {
            Duration::from_micros(2_000)
        } else {
            Duration::from_micros(700)
        };
        let enforced = perf_budgets_enforced();

        println!(
            "saturation: {} frames at {} msg/sec, {} writes, skew {worst:?}\n  \
             CPU: {:.1} % of one core total, {:.1} % streaming alone, {:.1} % added by rendering \
             ({} keys) over {rendering_wall:?}\n  \
             {repaints} repaints, {per_repaint:?} of CPU each (budget {budget:?}, {})",
            mock.counters().frames_sent,
            rate.round(),
            written.len(),
            total * 100.0,
            floor * 100.0,
            marginal * 100.0,
            KEYS + ANNUNCIATORS,
            if enforced {
                "enforced"
            } else {
                "not enforced — set SC_PERF_ASSERTS=1"
            },
        );

        if enforced {
            assert!(
                per_repaint <= budget,
                "each of {repaints} repaints cost {per_repaint:?} of CPU (budget {budget:?}); \
                 rendering {} keys added {:.1} % of one core, total {:.1} % against a {:.1} % \
                 streaming floor",
                KEYS + ANNUNCIATORS,
                marginal * 100.0,
                total * 100.0,
                floor * 100.0,
            );
        } else if per_repaint > budget {
            println!(
                "saturation: OVER BUDGET — {per_repaint:?} per repaint against {budget:?}. On a \
                 quiet machine this is a regression; re-run with SC_PERF_ASSERTS=1 to find out."
            );
        }
    }

    mock.shutdown().await;
}

fn annunciator(index: usize) -> String {
    format!("ann-{index}")
}

fn perf_budgets_enforced() -> bool {
    std::env::var("SC_PERF_ASSERTS")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

#[cfg(target_os = "linux")]
fn cpu_time() -> Option<Duration> {
    const USER_HZ: f64 = 100.0;

    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after_name = stat.rsplit_once(") ")?.1;
    let fields: Vec<&str> = after_name.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some(Duration::from_secs_f64((utime + stime) / USER_HZ))
}

#[cfg(not(target_os = "linux"))]
fn cpu_time() -> Option<Duration> {
    None
}
