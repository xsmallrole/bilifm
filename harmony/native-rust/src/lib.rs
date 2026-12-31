use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, Once};

use bilifm_lib::bili::api::BiliClient;
use bilifm_lib::db::Database;
use bilifm_lib::server::{bind_with_fallback, run_server_supervisor_with_initial, AppState};
use bilifm_lib::sync::{spawn_periodic_sync, SyncManager};
use tokio::sync::watch;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

struct ServerHandle {
    state: Arc<AppState>,
    shutdown_tx: watch::Sender<bool>,
}

static SERVER_HANDLE: Mutex<Option<ServerHandle>> = Mutex::new(None);
static TRACING_INIT: Once = Once::new();

fn init_tracing() {
    TRACING_INIT.call_once(|| {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(
                EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| EnvFilter::new("info,bilifm_lib=info")),
            )
            .with_ansi(false)
            .try_init();
    });
}

fn write_error(err_buf: *mut c_char, err_buf_len: usize, msg: &str) {
    if err_buf.is_null() || err_buf_len == 0 {
        return;
    }
    let bytes = msg.as_bytes();
    let copy_len = bytes.len().min(err_buf_len.saturating_sub(1));
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), err_buf as *mut u8, copy_len);
        *err_buf.add(copy_len) = 0;
    }
}

fn start_server_inner(db_path: PathBuf) -> Result<u16, String> {
    init_tracing();

    let mut guard = SERVER_HANDLE
        .lock()
        .map_err(|_| "server handle mutex poisoned".to_string())?;

    if let Some(existing) = guard.as_ref() {
        let port = existing.state.port();
        if port > 0 {
            return Ok(port);
        }
    }

    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create db directory {}: {e}", parent.display()))?;
    }

    info!("opening HarmonyOS SQLite database at {}", db_path.display());
    let db = Arc::new(Database::open(&db_path).map_err(|e| format!("db open failed: {e}"))?);
    let initial_settings = db.get_settings().unwrap_or_default();
    let bili = BiliClient::new();
    let sync = Arc::new(SyncManager::new());
    let state = AppState::new(db.clone(), bili.clone(), sync.clone());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u16, String>>(1);

    let state_thread = state.clone();
    std::thread::Builder::new()
        .name("bilifm-ohos-rt".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("tokio runtime build failed: {e}")));
                    return;
                }
            };

            rt.block_on(async move {
                let bound = bind_with_fallback(
                    initial_settings.lan_enabled,
                    initial_settings.preferred_port,
                )
                .await;

                let (listener, actual_port) = match bound {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("failed to bind HTTP port: {e}")));
                        return;
                    }
                };

                state_thread
                    .actual_port
                    .store(actual_port, std::sync::atomic::Ordering::SeqCst);

                let _ = ready_tx.send(Ok(actual_port));

                // Fetch buvid3/buvid4 in background
                {
                    let db_c = db.clone();
                    let bili_c = bili.clone();
                    let sync_c = sync.clone();
                    tokio::spawn(async move {
                        sync_c.ensure_buvid(&db_c, &bili_c).await;
                    });
                }

                // Start periodic 15-minute background history sync
                spawn_periodic_sync(db.clone(), bili.clone(), sync.clone());

                if let Err(e) = run_server_supervisor_with_initial(
                    state_thread,
                    Some((listener, actual_port, initial_settings.lan_enabled)),
                    shutdown_rx,
                )
                .await
                {
                    error!("BiliFM server supervisor exited with error: {e}");
                }
            });
        })
        .map_err(|e| format!("failed to spawn server thread: {e}"))?;

    let actual_port = ready_rx
        .recv()
        .map_err(|_| "server thread exited before binding port".to_string())??;

    *guard = Some(ServerHandle { state, shutdown_tx });
    Ok(actual_port)
}

#[no_mangle]
pub extern "C" fn bilifm_ohos_start_server(
    db_path: *const c_char,
    err_buf: *mut c_char,
    err_buf_len: usize,
) -> i32 {
    if db_path.is_null() {
        write_error(err_buf, err_buf_len, "db_path is null");
        return -1;
    }

    let path_str = match unsafe { CStr::from_ptr(db_path) }.to_str() {
        Ok(s) if !s.trim().is_empty() => s.trim(),
        _ => {
            write_error(err_buf, err_buf_len, "db_path is not valid UTF-8 or empty");
            return -1;
        }
    };

    match start_server_inner(PathBuf::from(path_str)) {
        Ok(port) => port as i32,
        Err(msg) => {
            write_error(err_buf, err_buf_len, &msg);
            -1
        }
    }
}

#[no_mangle]
pub extern "C" fn bilifm_ohos_get_port() -> i32 {
    if let Ok(guard) = SERVER_HANDLE.lock() {
        if let Some(handle) = guard.as_ref() {
            return handle.state.port() as i32;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn bilifm_ohos_stop_server() {
    if let Ok(mut guard) = SERVER_HANDLE.lock() {
        if let Some(handle) = guard.take() {
            let _ = handle.shutdown_tx.send(true);
        }
    }
}
