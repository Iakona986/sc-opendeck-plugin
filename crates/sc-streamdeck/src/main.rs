use std::sync::Arc;

use sc_streamdeck::{
    deck::{spawn_writer_for, DeckHandle, Plugin},
    log::Logger,
    outbound,
};
use sd_protocol::PluginArgs;
use tokio::sync::mpsc::{channel, unbounded_channel};

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let directive = std::env::var(sc_streamdeck::log::LOG_LEVEL_ENV)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "sc_telemetry_client=info,warn".to_owned());
    let filter = EnvFilter::try_new(&directive)
        .unwrap_or_else(|_| EnvFilter::new("sc_telemetry_client=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    let (args, extras) = PluginArgs::from_args_reporting_extras(std::env::args().skip(1))?;
    let opendeck = args
        .parse_info()
        .ok()
        .is_some_and(|info| sc_streamdeck::profiles::uses_opendeck_cli(&info.application.platform));
    let (sink, events) = sd_protocol::connect(&args).await?;

    let (out, queue) = unbounded_channel();
    let (render_tx, render_rx) = channel(outbound::RENDER_QUEUE_DEPTH);
    let writer = spawn_writer_for(sink, queue, render_rx, opendeck);
    let logger = Arc::new(Logger::new(out.clone()));
    let deck = DeckHandle::new(out, Arc::clone(&logger));

    logger.info(format!(
        "sc-streamdeck {} registered as {}",
        env!("CARGO_PKG_VERSION"),
        args.plugin_uuid
    ));
    if !extras.is_empty() {
        logger.warn(format!(
            "ignoring unrecognised launch arguments: {extras:?}"
        ));
    }
    match args.parse_info() {
        Ok(info) => logger.debug(|| {
            format!(
                "Stream Deck {} on {}, {} device(s) attached",
                info.application.version.as_deref().unwrap_or("?"),
                info.application.platform,
                info.devices.len()
            )
        }),
        Err(error) => logger.warn(format!("could not read the -info argument: {error}")),
    }

    let plugin = Plugin::new(args, deck);
    let coalescer = outbound::spawn(plugin.outbox(), render_tx, Arc::clone(&logger));

    plugin.request_global_settings();
    let result = plugin.run(events).await;

    coalescer.abort();
    writer.abort();
    result
}
