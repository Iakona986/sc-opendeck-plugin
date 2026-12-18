//! Records live telemetry frames to a length-delimited protobuf file for the mock server to replay.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::net::IpAddr;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use clap::Parser;
use prost::Message as _;
use sc_streamdeck::settings::{DEFAULT_HOST, DEFAULT_PORT};
use sc_telemetry_client::{ClientError, Link, Passphrase};
use sc_telemetry_proto::v1::{
    game_telemetry_service_client::GameTelemetryServiceClient, TelemetryStreamRequest,
    TelemetryStreamResponse,
};

const PORT_SCAN: RangeInclusive<u16> = 2942..=2945;

const DEFAULT_FRAMES: u64 = 500;

const PROGRESS_EVERY: Duration = Duration::from_millis(250);

#[derive(Parser)]
#[command(
    name = "capture",
    about = "Record Star Citizen telemetry frames to a length-delimited protobuf file"
)]
struct Cli {
    /// `host:port` of the game's telemetry service.
    #[arg(long, default_value_t = default_addr())]
    addr: String,

    /// Where to write the capture.
    #[arg(long, short, value_name = "FILE")]
    out: PathBuf,

    /// Stop after this many frames.
    #[arg(long, value_name = "N", conflicts_with = "seconds")]
    frames: Option<u64>,

    /// Stop after this long.
    #[arg(long, value_name = "SECONDS", conflicts_with = "frames")]
    seconds: Option<f64>,

    /// Use `--addr` exactly as given instead of probing 2942-2945.
    #[arg(long)]
    no_scan: bool,

    /// The passphrase from the game's Options > Comms.
    #[arg(long, env = "SC_TELEMETRY_PASSPHRASE", hide_env_values = true)]
    passphrase: Option<String>,
}

#[derive(Clone, Copy, Debug)]
enum Limit {
    Frames(u64),
    Duration(Duration),
}

impl Limit {
    fn reached(self, frames: u64, elapsed: Duration) -> bool {
        match self {
            Limit::Frames(target) => frames >= target,
            Limit::Duration(target) => elapsed >= target,
        }
    }

    fn describe(self) -> String {
        match self {
            Limit::Frames(target) => format!("{target} frames"),
            Limit::Duration(target) => format!("{:.1} s", target.as_secs_f64()),
        }
    }
}

fn default_addr() -> String {
    format!("{DEFAULT_HOST}:{DEFAULT_PORT}")
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let limit = limit(&cli)?;

    let passphrase = Passphrase::parse(cli.passphrase.as_deref().unwrap_or_default())?;
    let (addr, channel) = resolve(&cli.addr, !cli.no_scan, passphrase.as_ref()).await?;
    eprintln!(
        "connected to {addr}; recording {} to {}",
        limit.describe(),
        cli.out.display()
    );

    let file = File::create(&cli.out).with_context(|| format!("creating {}", cli.out.display()))?;
    let mut out = BufWriter::new(file);

    let recorded = record(channel, &mut out, limit).await;
    out.flush()
        .with_context(|| format!("flushing {}", cli.out.display()))?;
    let frames = recorded?;

    eprintln!("wrote {frames} frames to {}", cli.out.display());
    Ok(())
}

fn limit(cli: &Cli) -> Result<Limit> {
    match (cli.frames, cli.seconds) {
        (Some(0), _) => bail!("--frames 0 would record nothing"),
        (Some(frames), _) => Ok(Limit::Frames(frames)),
        (_, Some(seconds)) if !(seconds.is_finite() && seconds > 0.0) => {
            bail!("--seconds {seconds} is not a positive duration")
        }
        (_, Some(seconds)) => Ok(Limit::Duration(Duration::from_secs_f64(seconds))),
        (None, None) => Ok(Limit::Frames(DEFAULT_FRAMES)),
    }
}

async fn resolve(
    addr: &str,
    scan: bool,
    passphrase: Option<&Passphrase>,
) -> Result<(String, Link)> {
    let candidates = candidates(addr, scan);

    for candidate in &candidates {
        match probe(candidate, passphrase).await {
            Ok(channel) => return Ok((candidate.clone(), channel)),
            // The game answered: probing further ports with the same passphrase only feeds its throttle.
            Err(ClientError::Unauthenticated) => bail!(
                "{candidate}: {}. Pass it with --passphrase or SC_TELEMETRY_PASSPHRASE.",
                sc_telemetry_client::PASSPHRASE_HINT
            ),
            Err(error) => eprintln!("{candidate}: {error}"),
        }
    }

    bail!(
        "no telemetry service answered on {}. The game hosts it only with \
         `server.game.telemetry.enabled = 1` in the user.cfg file in the game's installation folder.",
        candidates.join(", ")
    )
}

fn candidates(addr: &str, scan: bool) -> Vec<String> {
    let mut candidates = vec![addr.to_owned()];
    if !scan {
        return candidates;
    }

    match host_of(addr) {
        Some(host) if is_loopback(host) => {
            let given = port_of(addr);
            candidates.extend(
                PORT_SCAN
                    .filter(|port| Some(*port) != given)
                    .map(|port| format!("{host}:{port}")),
            );
        }
        _ => eprintln!("not scanning: {addr} is not loopback"),
    }
    candidates
}

async fn probe(addr: &str, passphrase: Option<&Passphrase>) -> Result<Link, ClientError> {
    let channel = sc_telemetry_client::connect(addr, passphrase).await?;
    sc_telemetry_client::list_triggerable_actions(&channel).await?;
    Ok(channel)
}

async fn record(channel: Link, out: &mut impl Write, limit: Limit) -> Result<u64> {
    let mut stream = GameTelemetryServiceClient::new(channel)
        .telemetry_stream(TelemetryStreamRequest {})
        .await
        .context("opening the telemetry stream")?
        .into_inner();

    let started = Instant::now();
    let mut frames = 0u64;
    let mut last_progress = started;

    while !limit.reached(frames, started.elapsed()) {
        let message = match limit {
            Limit::Frames(_) => stream.message().await,
            Limit::Duration(target) => {
                let Some(remaining) = target.checked_sub(started.elapsed()) else {
                    break;
                };
                match tokio::time::timeout(remaining, stream.message()).await {
                    Ok(message) => message,
                    Err(_elapsed) => break,
                }
            }
        };

        match message {
            Ok(Some(frame)) => {
                write_frame(out, &frame)?;
                frames += 1;
            }
            Ok(None) => {
                progress(frames, started.elapsed(), true);
                eprintln!("the game closed the stream after {frames} frames");
                return Ok(frames);
            }
            Err(status) => {
                progress(frames, started.elapsed(), true);
                return Err(anyhow::Error::new(status))
                    .context(format!("the stream failed after {frames} frames"));
            }
        }

        if last_progress.elapsed() >= PROGRESS_EVERY {
            progress(frames, started.elapsed(), false);
            out.flush().context("flushing the capture")?;
            last_progress = Instant::now();
        }
    }

    progress(frames, started.elapsed(), true);
    Ok(frames)
}

fn write_frame(out: &mut impl Write, frame: &TelemetryStreamResponse) -> Result<()> {
    out.write_all(&frame.encode_length_delimited_to_vec())
        .context("writing a frame to the capture")
}

fn progress(frames: u64, elapsed: Duration, last: bool) {
    let seconds = elapsed.as_secs_f64();
    #[allow(clippy::cast_precision_loss)] // a capture is thousands of frames, not quadrillions
    let rate = if seconds > 0.0 {
        frames as f64 / seconds
    } else {
        0.0
    };
    eprint!("\rcaptured {frames} frames in {seconds:.1} s ({rate:.1}/s)");
    if last {
        eprintln!();
    }
    let _ = std::io::stderr().flush();
}

fn host_of(addr: &str) -> Option<&str> {
    if let Some(rest) = addr.strip_prefix('[') {
        return rest.split_once(']').map(|(host, _)| host);
    }
    addr.rsplit_once(':').map(|(host, _)| host)
}

fn port_of(addr: &str) -> Option<u16> {
    addr.rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    #[test]
    fn the_cli_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn the_default_address_is_the_one_the_game_binds() {
        let cli = Cli::parse_from(["capture", "--out", "session.pb"]);
        assert_eq!(cli.addr, "127.0.0.1:2942");
        assert!(!cli.no_scan);
        assert!(matches!(
            limit(&cli).expect("a default"),
            Limit::Frames(DEFAULT_FRAMES)
        ));
    }

    #[test]
    fn frames_and_seconds_are_mutually_exclusive() {
        assert!(Cli::try_parse_from([
            "capture",
            "--out",
            "x.pb",
            "--frames",
            "10",
            "--seconds",
            "1"
        ])
        .is_err());

        let by_frames = Cli::parse_from(["capture", "--out", "x.pb", "--frames", "10"]);
        assert!(matches!(limit(&by_frames), Ok(Limit::Frames(10))));

        let by_time = Cli::parse_from(["capture", "--out", "x.pb", "--seconds", "2.5"]);
        match limit(&by_time) {
            Ok(Limit::Duration(target)) => assert_eq!(target, Duration::from_millis(2500)),
            other => panic!("expected a duration limit, got {other:?}"),
        }
    }

    #[test]
    fn a_limit_that_would_record_nothing_is_refused() {
        for argv in [
            vec!["capture", "--out", "x.pb", "--frames", "0"],
            vec!["capture", "--out", "x.pb", "--seconds", "0"],
            vec!["capture", "--out", "x.pb", "--seconds=-3"],
            vec!["capture", "--out", "x.pb", "--seconds", "nan"],
        ] {
            let refused = match Cli::try_parse_from(argv.clone()) {
                Ok(cli) => limit(&cli).is_err(),
                Err(_) => true,
            };
            assert!(refused, "{argv:?} should be refused");
        }
    }

    #[test]
    fn a_limit_knows_when_it_is_reached() {
        assert!(!Limit::Frames(3).reached(2, Duration::ZERO));
        assert!(Limit::Frames(3).reached(3, Duration::ZERO));
        assert!(!Limit::Duration(Duration::from_secs(2)).reached(999, Duration::from_secs(1)));
        assert!(Limit::Duration(Duration::from_secs(2)).reached(0, Duration::from_secs(2)));
    }

    #[test]
    fn an_address_splits_into_a_host_and_a_port() {
        assert_eq!(host_of("127.0.0.1:2942"), Some("127.0.0.1"));
        assert_eq!(port_of("127.0.0.1:2942"), Some(2942));
        assert_eq!(host_of("[::1]:2942"), Some("::1"));
        assert_eq!(host_of("game.lan:2942"), Some("game.lan"));
        assert_eq!(host_of("2942"), None);
    }

    #[test]
    fn only_loopback_is_scanned() {
        assert!(is_loopback("127.0.0.1"));
        assert!(is_loopback("localhost"));
        assert!(is_loopback("::1"));
        assert!(!is_loopback("192.168.1.20"));
        assert!(!is_loopback("game.lan"));

        assert_eq!(candidates("192.168.1.20:2942", true), ["192.168.1.20:2942"]);
        assert_eq!(candidates("127.0.0.1:2942", false), ["127.0.0.1:2942"]);
    }

    #[test]
    fn the_scan_tries_the_given_address_first_and_lists_each_port_once() {
        assert_eq!(
            candidates("127.0.0.1:2944", true),
            [
                "127.0.0.1:2944",
                "127.0.0.1:2942",
                "127.0.0.1:2943",
                "127.0.0.1:2945"
            ]
        );
        assert_eq!(
            candidates("127.0.0.1:2942", true),
            [
                "127.0.0.1:2942",
                "127.0.0.1:2943",
                "127.0.0.1:2944",
                "127.0.0.1:2945"
            ]
        );
        assert_eq!(candidates("localhost:9000", true).len(), 5);
    }

    #[tokio::test]
    async fn the_recorder_writes_what_the_service_streamed() {
        let streamed = sc_telemetry_mock::sample_frames(6);
        let mock = sc_telemetry_mock::MockServer::builder()
            .frames(streamed.clone())
            .interval(Duration::from_millis(1))
            .end_stream()
            .actions([("v_lights", "lights_controller")])
            .start()
            .await;

        let addr = mock.addr().to_string();
        let (chosen, channel) = resolve(&addr, false, None).await.expect("the mock answers");
        assert_eq!(chosen, addr);

        let mut buffer = Vec::new();
        let frames = record(channel, &mut buffer, Limit::Frames(6))
            .await
            .expect("the stream carried six frames");
        assert_eq!(frames, 6);

        assert_eq!(
            sc_telemetry_mock::capture::read(&mut buffer.as_slice()).expect("a valid capture"),
            streamed
        );
    }

    #[tokio::test]
    async fn a_listener_that_is_not_the_game_is_rejected() {
        let squatter = sc_telemetry_mock::MockServer::builder()
            .fail_list_actions(tonic::Code::Unimplemented, "not the game")
            .start()
            .await;

        let error = resolve(&squatter.addr().to_string(), false, None)
            .await
            .expect_err("a listener that fails the probe is not a capture source");
        assert!(
            error.to_string().contains("no telemetry service answered"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_stream_that_ends_early_still_yields_its_frames() {
        let mock = sc_telemetry_mock::MockServer::builder()
            .frames(sc_telemetry_mock::sample_frames(3))
            .interval(Duration::from_millis(1))
            .end_stream()
            .start()
            .await;

        let (_, channel) = resolve(&mock.addr().to_string(), false, None)
            .await
            .expect("the mock answers");

        let mut buffer = Vec::new();
        let frames = record(channel, &mut buffer, Limit::Frames(1000))
            .await
            .expect("an ended stream is not an error");
        assert_eq!(frames, 3);
        assert_eq!(
            sc_telemetry_mock::capture::read(&mut buffer.as_slice())
                .expect("a valid capture")
                .len(),
            3
        );
    }

    #[tokio::test]
    async fn a_duration_limit_stops_a_silent_stream() {
        let mock = sc_telemetry_mock::MockServer::builder()
            .frames(sc_telemetry_mock::sample_frames(1))
            .interval(Duration::from_millis(1))
            .hang()
            .start()
            .await;

        let (_, channel) = resolve(&mock.addr().to_string(), false, None)
            .await
            .expect("the mock answers");

        let started = Instant::now();
        let mut buffer = Vec::new();
        let frames = record(
            channel,
            &mut buffer,
            Limit::Duration(Duration::from_millis(300)),
        )
        .await
        .expect("a deadline is not a failure");
        assert_eq!(frames, 1, "the one frame before the silence");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the deadline did not interrupt the read"
        );
    }

    #[test]
    fn what_this_tool_writes_is_what_the_mock_replays() {
        let frames = sc_telemetry_mock::sample_frames(3);

        let mut buffer = Vec::new();
        for frame in &frames {
            write_frame(&mut buffer, frame).expect("writing to a Vec cannot fail");
        }

        let read = sc_telemetry_mock::capture::read(&mut buffer.as_slice())
            .expect("the mock reads what the recorder wrote");
        assert_eq!(read, frames);
    }
}
