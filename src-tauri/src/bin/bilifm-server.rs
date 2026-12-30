use std::path::PathBuf;
use std::sync::Arc;

use bilifm_lib::bili::api::BiliClient;
use bilifm_lib::db::Database;
use bilifm_lib::server::{run_server_supervisor, AppState};
use bilifm_lib::sync::{spawn_periodic_sync, SyncManager};
use tokio::sync::watch;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,bilifm=debug,bilifm_lib=debug")),
        )
        .init();

    let db_path = std::env::var("BILIFM_DB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data/bilifm.db"));

    info!("opening SQLite database at {}", db_path.display());
    let db = Arc::new(Database::open(&db_path)?);
    let bili = BiliClient::new();
    let sync = Arc::new(SyncManager::new());

    // Fetch buvid3/buvid4 on startup in background
    {
        let db_clone = db.clone();
        let bili_clone = bili.clone();
        let sync_clone = sync.clone();
        tokio::spawn(async move {
            sync_clone.ensure_buvid(&db_clone, &bili_clone).await;
        });
    }

    // Start 15-minute background history sync loop
    spawn_periodic_sync(db.clone(), bili.clone(), sync.clone());

    let state = AppState::new(db, bili, sync);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            info!("Ctrl-C received, shutting down...");
            let _ = shutdown_tx.send(true);
        }
    });

    run_server_supervisor(state, shutdown_rx).await?;
    Ok(())
}
