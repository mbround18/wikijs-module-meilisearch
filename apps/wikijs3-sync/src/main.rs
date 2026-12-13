//! wikijs3-sync: receives Wiki.js 3 page webhooks and keeps a Meilisearch
//! index in step, with a full reconcile at startup and every
//! `REBUILD_INTERVAL_SECS`. It can also answer Wiki.js's search box from
//! that index (see `search_routes`), with `SEARCH_ENABLED` as the switch.

use clap::Parser;
use mbr_config::args::ListenArgs;
use mbr_config::{Exit, StartError, StartResult};
use mbr_health::{HealthChecks, Readiness};
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};
use mbr_server_layers::Hardening;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use wikijs_meili_core::SearchIndex;
use wikijs3_sync::gateway::WikiGateway;
use wikijs3_sync::index::{FILTERABLE, MeiliCandidates, MeiliSink};
use wikijs3_sync::search::SearchService;
use wikijs3_sync::search_routes::{self, SearchState};
use wikijs3_sync::sync::Syncer;
use wikijs3_sync::webhook::{self, WebhookState};
use wikijs3_sync::wiki::WikiClient;

/// Secrets are not flags: they come from `WIKI_API_KEY`, `MEILI_API_KEY` and
/// `WEBHOOK_TOKEN`, or their `_FILE` / `_BASE64` forms.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(flatten)]
    listen: ListenArgs,
    /// Base URL of Wiki.js 3, as this service reaches it.
    #[arg(long, env = "WIKI_URL")]
    wiki_url: String,
    /// Site to index; defaults to the one Wiki.js serves for WIKI_URL.
    #[arg(long, env = "WIKI_SITE_ID")]
    wiki_site_id: Option<String>,
    #[arg(long, env = "MEILI_HOST")]
    meili_host: String,
    #[arg(long, env = "MEILI_INDEX", default_value = "wiki_index")]
    meili_index: String,
    /// Seconds between full reconciles; 0 runs only the one at startup.
    #[arg(long, env = "REBUILD_INTERVAL_SECS", default_value_t = 3600)]
    rebuild_interval_secs: u64,
    /// Answer the search-box routes from Meilisearch. Off, they are passed
    /// straight to Wiki.js; read at startup.
    #[arg(long, env = "SEARCH_ENABLED", default_value_t = true, action = clap::ArgAction::Set)]
    search_enabled: bool,
}

const SYNCED: &str = "initial_sync";

#[tokio::main]
async fn main() -> Exit {
    let cli = Cli::parse();
    run(cli).await.into()
}

async fn run(cli: Cli) -> StartResult {
    let guard = mbr_telemetry::init(
        mbr_telemetry::TelemetryConfig::from_env("SYNC")
            .into_builder()
            .service_name(env!("CARGO_PKG_NAME"))
            .service_version(env!("CARGO_PKG_VERSION"))
            .finish(),
    );
    // The shared core logs through `log`; forward it into tracing.
    let _ = tracing_log::LogTracer::init();

    let wiki_key = mbr_config::env::secret("WIKI_API_KEY")?;
    let meili_key = mbr_config::env::secret("MEILI_API_KEY")?;
    let token = mbr_config::env::secret("WEBHOOK_TOKEN")?;

    let index = SearchIndex::new(
        cli.meili_host.clone(),
        secrecy::ExposeSecret::expose_secret(&meili_key).to_owned(),
        cli.meili_index.clone(),
    )
    .map_err(|e| StartError::dependency("meilisearch client", e))?;
    let index_err = |e| StartError::dependency(format!("meilisearch index {}", cli.meili_index), e);
    index
        .ensure_ready(tokio::time::sleep)
        .await
        .map_err(index_err)?;
    index.set_filterable(FILTERABLE).await.map_err(index_err)?;
    let index = Arc::new(index);

    let wiki = WikiClient::connect(&cli.wiki_url, wiki_key, cli.wiki_site_id.clone())
        .await
        .map_err(|e| {
            StartError::dependency(
                format!("wiki.js at {}", cli.wiki_url),
                std::io::Error::other(e),
            )
        })?;
    let site_id = wiki.site_id().to_owned();
    tracing::info!(%site_id, index = %cli.meili_index, "syncing Wiki.js site");

    let state = Arc::new(WebhookState {
        syncer: Syncer::new(wiki, MeiliSink(index.clone()), site_id.clone()),
        token,
    });
    let gateway = Arc::new(
        WikiGateway::new(&cli.wiki_url, site_id.clone())
            .map_err(|e| StartError::dependency("wiki.js client", std::io::Error::other(e)))?,
    );
    let search = Arc::new(SearchState {
        service: SearchService::new(MeiliCandidates(index), gateway.clone(), site_id),
        wiki: gateway,
        enabled: cli.search_enabled,
    });
    tracing::info!(enabled = cli.search_enabled, "search-box routes");

    let readiness = Readiness::flags(&[SYNCED]);
    tokio::spawn(rebuild_loop(
        state.clone(),
        readiness.clone(),
        Duration::from_secs(cli.rebuild_interval_secs),
    ));

    let router = Hardening::from_env()?
        .apply(webhook::router(state.clone()).merge(search_routes::router(search)));
    let opts = ServeOptions::from_env()?
        .health(HealthRoutes::new(
            HealthChecks::new().hard("readiness", readiness),
        ))
        .telemetry(guard);
    let addr = cli.listen.socket_addr();
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| StartError::dependency(format!("bind {addr}"), e))?;
    serve_with(listener, router, shutdown_signal(), opts).await?;
    Ok(())
}

/// Reconcile once at startup (ready after the first success), then on the
/// interval. Failures are logged and retried at the next tick.
async fn rebuild_loop(
    state: Arc<WebhookState<WikiClient, MeiliSink>>,
    readiness: Readiness,
    interval: Duration,
) {
    let retry = Duration::from_secs(10);
    loop {
        let wait = match state.syncer.rebuild().await {
            Ok(report) => {
                tracing::info!(
                    indexed = report.indexed,
                    removed = report.removed,
                    "rebuild done"
                );
                readiness.set(SYNCED, true);
                if interval.is_zero() {
                    return;
                }
                interval
            }
            Err(err) => {
                tracing::warn!(error = %err, "rebuild failed");
                if readiness.get(SYNCED) && !interval.is_zero() {
                    interval
                } else {
                    retry
                }
            }
        };
        tokio::time::sleep(wait).await;
    }
}
