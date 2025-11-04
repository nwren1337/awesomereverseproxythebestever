use ferrite_server::HttpServer;
use std::net::SocketAddr;
use tracing_log::log::info;
use tracing_subscriber::{EnvFilter, fmt::time::UtcTime};

pub fn init_logging() {
    // RUST_LOG="info,ferrited=debug,hyper=warn" to control levels
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .event_format(
            tracing_subscriber::fmt::format()
                .compact()
                .with_timer(UtcTime::rfc_3339())
                .with_target(true)
                .with_level(true),
        )
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE) // emit span close w/ timings
        .init();
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_logging();
    ferrite_obsv::init_metrics();
    // start server...
    info!("Initializing webserver");
    let addr: SocketAddr = "127.0.0.1:8080".parse()?;
    let server = HttpServer::new(addr);
    server.run().await?;
    Ok(())
}
