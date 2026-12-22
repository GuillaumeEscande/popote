//! `popote-api`: serve a snapshot over HTTP. Every option can be given as an
//! environment variable.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use popote_api::limit::{Limiter, Network};
use popote_api::store::Store;
use popote_api::{App, router};
use tokio::sync::Semaphore;

#[derive(Parser)]
#[command(version, about = "API web de Popote")]
struct Args {
    /// Base créée par `popote export`
    #[arg(long, env = "POPOTE_DB", default_value = "/data/popote.db")]
    db: PathBuf,
    #[arg(long, env = "POPOTE_LISTEN", default_value = "0.0.0.0:8080")]
    listen: SocketAddr,
    /// Requêtes traitées en même temps, une connexion à la base chacune
    #[arg(long, env = "POPOTE_WORKERS", default_value_t = 4)]
    workers: usize,
    /// Cache de chaque connexion, en Kio
    #[arg(long, env = "POPOTE_CACHE_KIB", default_value_t = 8192)]
    cache_kib: u32,
    /// Jetons rendus par minute à chaque adresse IP (0 : pas de limite).
    /// Une requête coûte 1 jeton, une recherche 2, un lancer de dé 5
    #[arg(long, env = "POPOTE_RATE_PER_MINUTE", default_value_t = 240)]
    rate_per_minute: u32,
    /// Jetons disponibles d'un coup
    #[arg(long, env = "POPOTE_RATE_BURST", default_value_t = 120)]
    rate_burst: u32,
    /// Proxys dont on croit l'en-tête X-Forwarded-For
    #[arg(
        long,
        env = "POPOTE_TRUSTED_PROXIES",
        value_delimiter = ',',
        default_value = "127.0.0.0/8,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,::1/128,fc00::/7"
    )]
    trusted_proxies: Vec<Network>,
    /// Application web compilée (`web/dist`), servie à la racine
    #[arg(long, env = "POPOTE_WEB")]
    web: Option<PathBuf>,
    /// Interroge une API déjà lancée et sort en erreur si elle ne répond pas
    #[arg(long)]
    healthcheck: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.healthcheck {
        return healthcheck(args.listen.port());
    }
    tracing_subscriber::fmt()
        // No colour codes in `docker logs`.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    ensure!(args.workers > 0, "POPOTE_WORKERS doit être positif");
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(args.workers + 2)
        .enable_all()
        .build()?
        .block_on(serve(args))
}

async fn serve(args: Args) -> Result<()> {
    let web = args.web.filter(|d| {
        let ok = d.join("index.html").is_file();
        if !ok {
            tracing::warn!("pas d'application web dans {}", d.display());
        }
        ok
    });
    let store = Arc::new(Store::open(args.db, args.cache_kib));
    tokio::spawn(store.clone().watch(Duration::from_secs(5)));
    let app = Arc::new(App {
        store,
        limiter: Limiter::new(args.rate_burst, args.rate_per_minute),
        trusted: args.trusted_proxies,
        gate: Arc::new(Semaphore::new(args.workers)),
        max_wait: Duration::from_secs(3),
        max_work: Duration::from_secs(3),
        web,
    });
    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("écouter sur {}", args.listen))?;
    tracing::info!(
        "popote-api {} sur http://{}",
        env!("CARGO_PKG_VERSION"),
        args.listen
    );
    axum::serve(
        listener,
        router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop())
    .await?;
    Ok(())
}

/// Ctrl-C, or `docker stop`.
async fn stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => return,
                _ = tokio::signal::ctrl_c() => return,
            }
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// The image has neither shell nor curl: the program checks itself.
fn healthcheck(port: u16) -> Result<()> {
    let timeout = Duration::from_secs(3);
    let mut s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout)?;
    s.set_read_timeout(Some(timeout))?;
    s.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut answer = String::new();
    s.read_to_string(&mut answer)?;
    ensure!(answer.starts_with("HTTP/1.1 200"), "API indisponible");
    Ok(())
}
