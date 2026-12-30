use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::RANGE;
use axum::http::{HeaderMap, Method};
use axum::middleware;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{watch, Notify};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::{error, info, warn};

use crate::bili::api::BiliClient;
use crate::bili::wbi::WbiSigner;
use crate::db::{hash_pin, Database};
use crate::error::{AppError, AppResult};
use crate::models::{
    AuthStatusResponse, BlockAuthorRequest, BlockAuthorResponse, BlockedAuthor,
    DiscoverRefreshResponse, FavFolder, FeedbackRequest, FeedbackResponse, ImportFavRequest,
    ImportResultResponse, ImportVideoRequest, PrefetchRequest, PrefetchResponse, QrCodeResponse,
    QrPollResponse, SettingsResponse, SyncStatusResponse, SyncTriggerResponse, Track,
    UpdateSettingsRequest,
};
use crate::pin::{ensure_pin_secret, is_authorized, pin_auth_middleware, verify_pin_handler};
use crate::proxy::{AudioProxy, ClientAudioCaps};
use crate::static_files::serve_static_asset;
use crate::sync::SyncManager;

const MAX_PORT_SCAN: u16 = 100;

pub struct AppState {
    pub db: Arc<Database>,
    pub bili: BiliClient,
    pub wbi: Arc<WbiSigner>,
    pub proxy: Arc<AudioProxy>,
    pub sync: Arc<SyncManager>,
    pub pin_secret: String,
    pub actual_port: AtomicU16,
    pub rebind_notify: Notify,
}

impl AppState {
    pub fn new(db: Arc<Database>, bili: BiliClient, sync: Arc<SyncManager>) -> Arc<Self> {
        let pin_secret = ensure_pin_secret(&db).unwrap_or_else(|_| "bilifm-fallback-secret".into());
        Arc::new(Self {
            db,
            bili,
            wbi: Arc::new(WbiSigner::new()),
            proxy: Arc::new(AudioProxy::new()),
            sync,
            pin_secret,
            actual_port: AtomicU16::new(0),
            rebind_notify: Notify::new(),
        })
    }

    pub fn port(&self) -> u16 {
        self.actual_port.load(Ordering::SeqCst)
    }
}

pub fn discover_lan_urls(port: u16) -> Vec<String> {
    let mut ips = BTreeSet::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if iface.is_loopback() {
                continue;
            }
            if let IpAddr::V4(v4) = iface.ip() {
                if v4.is_link_local() {
                    continue;
                }
                ips.insert(v4.to_string());
            }
        }
    }
    ips.into_iter()
        .map(|ip| format!("http://{ip}:{port}"))
        .collect()
}

pub async fn bind_with_fallback(
    lan_enabled: bool,
    preferred_port: u16,
) -> std::io::Result<(TcpListener, u16)> {
    let host = if lan_enabled { "0.0.0.0" } else { "127.0.0.1" };
    let mut last_err = None;

    for offset in 0..=MAX_PORT_SCAN {
        let Some(port) = preferred_port.checked_add(offset) else {
            break;
        };
        let addr = format!("{host}:{port}");
        match TcpListener::bind(&addr).await {
            Ok(listener) => {
                let bound_port = listener.local_addr()?.port();
                return Ok((listener, bound_port));
            }
            Err(e) => {
                warn!("port {addr} unavailable ({e}), trying next...");
                last_err = Some(e);
            }
        }
    }

    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::AddrInUse, "no available port in range")
    }))
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS])
        .allow_headers(Any);

    Router::new()
        .route("/api/health", get(health_check))
        // Auth
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/pin", post(verify_pin_handler))
        .route("/api/auth/qrcode", post(auth_qrcode))
        .route("/api/auth/poll", get(auth_poll))
        .route("/api/auth/logout", post(auth_logout))
        // Sync & Import
        .route("/api/sync/trigger", post(sync_trigger))
        .route("/api/sync/status", get(sync_status))
        .route("/api/import/video", post(import_video))
        .route("/api/bili/fav-folders", get(list_fav_folders))
        .route("/api/import/fav", post(import_fav))
        // Radio & Tracks
        .route("/api/radio/next", get(radio_next))
        .route("/api/radio/prefetch", post(radio_prefetch))
        .route("/api/discover/refresh", post(discover_refresh))
        .route("/api/tracks/{id}/feedback", post(track_feedback))
        .route("/api/tracks/{id}/expand-pages", post(track_expand_pages))
        // Streaming & Cover Proxy
        .route("/api/stream/{bvid}/{cid}", get(stream_audio))
        .route("/api/cover", get(proxy_cover))
        // Blocked Authors
        .route("/api/authors/blocked", get(list_blocked_authors))
        .route(
            "/api/authors/{mid}/block",
            post(block_author).delete(unblock_author),
        )
        // Settings
        .route("/api/settings", get(get_settings).put(update_settings))
        .fallback(serve_static_asset)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            pin_auth_middleware,
        ))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Runs the Axum HTTP server inside a hot-rebind supervisor loop.
/// Automatically falls back to the next free port when preferred_port is occupied,
/// and smoothly rebinds when LAN toggle or preferred_port changes in settings.
pub async fn run_server_supervisor(
    state: Arc<AppState>,
    shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    run_server_supervisor_with_initial(state, None, shutdown_rx).await
}

/// Same as `run_server_supervisor`, but accepts an already-bound initial `(TcpListener, port, lan_enabled)`
/// so Tauri desktop startup knows `actual_port` immediately before opening the WebView window.
pub async fn run_server_supervisor_with_initial(
    state: Arc<AppState>,
    mut initial: Option<(TcpListener, u16, bool)>,
    shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let (listener, bound_port, lan_enabled) = if let Some(prebound) = initial.take() {
            prebound
        } else {
            let settings = state.db.get_settings().unwrap_or_default();
            let (l, p) = bind_with_fallback(settings.lan_enabled, settings.preferred_port).await?;
            (l, p, settings.lan_enabled)
        };
        state.actual_port.store(bound_port, Ordering::SeqCst);

        let bind_host = if lan_enabled { "0.0.0.0" } else { "127.0.0.1" };
        info!("BiliFM server listening on http://{bind_host}:{bound_port}");
        if lan_enabled {
            for url in discover_lan_urls(bound_port) {
                info!("  LAN / Tailscale URL: {url}");
            }
        }

        let router = build_router(state.clone());
        let state_for_signal = state.clone();
        let mut shutdown_clone = shutdown_rx.clone();

        let rebind_requested = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rebind_flag = rebind_requested.clone();

        let server = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = state_for_signal.rebind_notify.notified() => {
                    rebind_flag.store(true, Ordering::SeqCst);
                    info!("rebind requested, restarting HTTP listener...");
                }
                _ = shutdown_clone.changed() => {
                    info!("shutdown signal received, stopping HTTP listener...");
                }
            }
        });

        if let Err(e) = server.await {
            error!("HTTP server error: {e}");
        }

        if *shutdown_rx.borrow() {
            break;
        }
        if rebind_requested.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(80)).await;
            continue;
        }
        break;
    }

    Ok(())
}

// ---- Handlers ----

async fn health_check(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "port": state.port(),
    }))
}

async fn auth_status(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> AppResult<Json<AuthStatusResponse>> {
    let pin_required = !is_authorized(&state, addr.ip(), &headers)?;
    let has_cookies = state.db.has_auth_cookies()?;

    if !has_cookies {
        state.sync.set_vip(false);
        return Ok(Json(AuthStatusResponse {
            logged_in: false,
            is_vip: false,
            mid: None,
            uname: None,
            face: None,
            cookie_expired: false,
            pin_required,
        }));
    }

    let cookie_header = state.db.format_cookie_header()?;
    match state.bili.fetch_nav(&cookie_header).await {
        Ok(nav) => {
            if nav.code == -101 || !nav.is_login {
                state.sync.set_cookie_expired(true);
                state.sync.set_vip(false);
                Ok(Json(AuthStatusResponse {
                    logged_in: false,
                    is_vip: false,
                    mid: None,
                    uname: None,
                    face: None,
                    cookie_expired: true,
                    pin_required,
                }))
            } else {
                state.sync.set_cookie_expired(false);
                state.sync.set_vip(nav.is_vip);
                Ok(Json(AuthStatusResponse {
                    logged_in: true,
                    is_vip: nav.is_vip,
                    mid: nav.mid,
                    uname: nav.uname,
                    face: nav.face,
                    cookie_expired: false,
                    pin_required,
                }))
            }
        }
        Err(e) => {
            warn!("nav check failed: {e}");
            Ok(Json(AuthStatusResponse {
                logged_in: !state.sync.is_cookie_expired(),
                is_vip: state.sync.is_vip(),
                mid: state
                    .db
                    .get_cookies()?
                    .get("DedeUserID")
                    .and_then(|s| s.parse().ok()),
                uname: None,
                face: None,
                cookie_expired: state.sync.is_cookie_expired(),
                pin_required,
            }))
        }
    }
}

async fn auth_qrcode(State(state): State<Arc<AppState>>) -> AppResult<Json<QrCodeResponse>> {
    let (url, qrcode_key) = state.bili.generate_qrcode().await?;
    Ok(Json(QrCodeResponse { url, qrcode_key }))
}

#[derive(Deserialize)]
struct PollQuery {
    qrcode_key: String,
}

async fn auth_poll(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PollQuery>,
) -> AppResult<Json<QrPollResponse>> {
    if q.qrcode_key.trim().is_empty() {
        return Err(AppError::BadRequest("qrcode_key is required".into()));
    }

    let (code, message, cookies) = state.bili.poll_qrcode(q.qrcode_key.trim()).await?;

    let status = match code {
        0 => {
            if !cookies.is_empty() {
                state.db.merge_cookies(&cookies)?;
            }
            state.sync.set_cookie_expired(false);
            state.sync.reset_vip();

            // Kick off buvid fetch + VIP probe + initial history sync in the background
            let db = state.db.clone();
            let bili = state.bili.clone();
            let sync = state.sync.clone();
            tokio::spawn(async move {
                sync.ensure_buvid(&db, &bili).await;
                let _ = sync.ensure_vip_status(&db, &bili).await;
                if let Err(e) = sync.sync_history(&db, &bili).await {
                    warn!("post-login initial history sync failed: {e}");
                }
            });
            "confirmed"
        }
        86101 => "waiting",
        86090 => "scanned",
        86038 => "expired",
        _ => "unknown",
    };

    Ok(Json(QrPollResponse {
        code,
        status: status.to_string(),
        message,
    }))
}

async fn auth_logout(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    state.db.clear_auth_cookies()?;
    state.sync.set_cookie_expired(false);
    state.sync.reset_vip();
    Ok(Json(json!({ "ok": true })))
}

async fn sync_trigger(State(state): State<Arc<AppState>>) -> AppResult<Json<SyncTriggerResponse>> {
    let res = state.sync.sync_history(&state.db, &state.bili).await?;
    Ok(Json(res))
}

async fn sync_status(State(state): State<Arc<AppState>>) -> AppResult<Json<SyncStatusResponse>> {
    let status = state.sync.status(&state.db)?;
    Ok(Json(status))
}

async fn import_video(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ImportVideoRequest>,
) -> AppResult<Json<ImportResultResponse>> {
    if req.input.trim().is_empty() {
        return Err(AppError::BadRequest("input is required".into()));
    }
    let res = state.sync.import_video(&state.db, &state.bili, &req).await?;
    Ok(Json(res))
}

async fn list_fav_folders(State(state): State<Arc<AppState>>) -> AppResult<Json<Vec<FavFolder>>> {
    if !state.db.has_auth_cookies()? {
        return Err(AppError::Unauthorized("not logged in to Bilibili".into()));
    }
    let cookies = state.db.get_cookies()?;
    let cookie_header = state.db.format_cookie_header()?;

    let mid = match cookies.get("DedeUserID").and_then(|s| s.parse::<i64>().ok()) {
        Some(m) if m > 0 => m,
        _ => {
            let nav = state.bili.fetch_nav(&cookie_header).await?;
            nav.mid
                .ok_or_else(|| AppError::Unauthorized("unable to resolve Bilibili user mid".into()))?
        }
    };

    let folders = state.bili.fetch_fav_folders(&cookie_header, mid).await?;
    Ok(Json(folders))
}

async fn import_fav(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ImportFavRequest>,
) -> AppResult<Json<ImportResultResponse>> {
    let res = state.sync.import_fav(&state.db, &state.bili, &req).await?;
    Ok(Json(res))
}

#[derive(Deserialize)]
struct RadioNextQuery {
    #[serde(default = "default_channel")]
    channel: String,
    exclude: Option<i64>,
}

fn default_channel() -> String {
    "personal".to_string()
}

async fn discover_refresh(
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<DiscoverRefreshResponse>> {
    let res = state
        .sync
        .refresh_discover(&state.db, &state.bili, None)
        .await?;
    Ok(Json(res))
}

async fn radio_next(
    State(state): State<Arc<AppState>>,
    Query(q): Query<RadioNextQuery>,
) -> AppResult<Json<Option<Track>>> {
    if q.channel == "discover" {
        let ready = state.db.count_discover_ready()?;
        let min_needed = if q.exclude.is_some() { 2 } else { 1 };
        if ready < min_needed {
            if let Err(e) = state
                .sync
                .refresh_discover(&state.db, &state.bili, Some(min_needed))
                .await
            {
                if ready == 0 {
                    return Err(e);
                }
                warn!("discover sync refresh failed (falling back to existing pool): {e}");
            }
        } else if ready <= 5 && !state.sync.is_discovering() {
            let db = state.db.clone();
            let bili = state.bili.clone();
            let sync = state.sync.clone();
            tokio::spawn(async move {
                if let Err(e) = sync.refresh_discover(&db, &bili, Some(6)).await {
                    warn!("background discover top-up failed: {e}");
                }
            });
        }
    }
    let track = state.db.pick_next_track(&q.channel, q.exclude)?;
    Ok(Json(track))
}

async fn radio_prefetch(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PrefetchRequest>,
) -> AppResult<Json<PrefetchResponse>> {
    if req.bvid.trim().is_empty() || req.cid <= 0 {
        return Err(AppError::BadRequest("valid bvid and cid are required".into()));
    }
    let caps = ClientAudioCaps::from_query(
        req.caps.as_deref(),
        req.max_tier.as_deref(),
        req.force_aac,
    );
    let is_vip = state.sync.ensure_vip_status(&state.db, &state.bili).await;
    let variant = state
        .proxy
        .prefetch(
            req.bvid.trim(),
            req.cid,
            caps,
            is_vip,
            &state.db,
            &state.bili,
            &state.wbi,
        )
        .await?;
    Ok(Json(PrefetchResponse {
        ok: true,
        quality: variant.quality.to_string(),
        audio_id: variant.audio_id,
        codecs: variant.codecs,
        mime_type: variant.mime_type,
        bandwidth: variant.bandwidth,
    }))
}

#[derive(Deserialize)]
struct StreamQuery {
    #[serde(default)]
    caps: Option<String>,
    #[serde(default)]
    max_tier: Option<String>,
    #[serde(default)]
    force_aac: bool,
}

async fn stream_audio(
    State(state): State<Arc<AppState>>,
    Path((bvid, cid)): Path<(String, i64)>,
    Query(q): Query<StreamQuery>,
    headers: HeaderMap,
) -> AppResult<Response> {
    if bvid.trim().is_empty() || cid <= 0 {
        return Err(AppError::BadRequest("valid bvid and cid are required".into()));
    }
    let range_header = headers.get(RANGE).and_then(|v| v.to_str().ok());
    let caps = ClientAudioCaps::from_query(
        q.caps.as_deref(),
        q.max_tier.as_deref(),
        q.force_aac,
    );
    let is_vip = state.sync.ensure_vip_status(&state.db, &state.bili).await;
    state
        .proxy
        .stream_audio(
            bvid.trim(),
            cid,
            range_header,
            caps,
            is_vip,
            &state.db,
            &state.bili,
            &state.wbi,
        )
        .await
}

#[derive(Deserialize)]
struct CoverQuery {
    url: String,
}

async fn proxy_cover(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CoverQuery>,
) -> AppResult<Response> {
    state.proxy.proxy_cover(&q.url).await
}

async fn track_feedback(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Json(req): Json<FeedbackRequest>,
) -> AppResult<Json<FeedbackResponse>> {
    let track = state.db.apply_feedback(id, &req.event, req.played_sec)?;
    Ok(Json(FeedbackResponse { track }))
}

async fn track_expand_pages(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> AppResult<Json<ImportResultResponse>> {
    let res = state
        .sync
        .expand_track_pages(&state.db, &state.bili, id)
        .await?;
    Ok(Json(res))
}

async fn list_blocked_authors(
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Vec<BlockedAuthor>>> {
    let list = state.db.list_blocked_authors()?;
    Ok(Json(list))
}

async fn block_author(
    State(state): State<Arc<AppState>>,
    Path(mid): Path<i64>,
    body: Option<Json<BlockAuthorRequest>>,
) -> AppResult<Json<BlockAuthorResponse>> {
    let author_name = body.map(|b| b.0.author_name).unwrap_or_default();
    let blocked_tracks = state.db.block_author(mid, &author_name)?;
    Ok(Json(BlockAuthorResponse {
        author_mid: mid,
        blocked_tracks,
    }))
}

#[derive(Deserialize)]
struct UnblockQuery {
    #[serde(default)]
    restore_tracks: bool,
}

async fn unblock_author(
    State(state): State<Arc<AppState>>,
    Path(mid): Path<i64>,
    Query(q): Query<UnblockQuery>,
) -> AppResult<Json<Value>> {
    let restored = state.db.unblock_author(mid, q.restore_tracks)?;
    Ok(Json(json!({
        "ok": true,
        "author_mid": mid,
        "restored_tracks": restored,
    })))
}

async fn get_settings(State(state): State<Arc<AppState>>) -> AppResult<Json<SettingsResponse>> {
    let settings = state.db.get_settings()?;
    let actual_port = state.port();
    let lan_urls = if settings.lan_enabled {
        discover_lan_urls(actual_port)
    } else {
        Vec::new()
    };

    Ok(Json(SettingsResponse {
        lan_enabled: settings.lan_enabled,
        preferred_port: settings.preferred_port,
        actual_port,
        lan_urls,
        has_pin: settings.pin_hash.is_some(),
        custom_deny_keywords: settings.custom_deny_keywords,
        custom_allow_keywords: settings.custom_allow_keywords,
        hq_audio_enabled: settings.hq_audio_enabled,
    }))
}

async fn update_settings(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateSettingsRequest>,
) -> AppResult<Json<SettingsResponse>> {
    let mut settings = state.db.get_settings()?;
    let mut need_rebind = false;

    if let Some(lan) = req.lan_enabled {
        if lan != settings.lan_enabled {
            settings.lan_enabled = lan;
            need_rebind = true;
        }
    }

    if let Some(port) = req.preferred_port {
        if port < 1024 {
            return Err(AppError::BadRequest("preferred_port must be >= 1024".into()));
        }
        if port != settings.preferred_port {
            settings.preferred_port = port;
            need_rebind = true;
        }
    }

    if let Some(pin) = req.pin {
        let trimmed = pin.trim();
        if trimmed.is_empty() {
            settings.pin_hash = None;
        } else {
            if !(4..=6).contains(&trimmed.len()) || !trimmed.chars().all(|c| c.is_ascii_digit()) {
                return Err(AppError::BadRequest(
                    "PIN must be 4 to 6 digits (or empty to clear)".into(),
                ));
            }
            settings.pin_hash = Some(hash_pin(trimmed));
        }
    }

    if let Some(deny) = req.custom_deny_keywords {
        settings.custom_deny_keywords = deny
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }

    if let Some(allow) = req.custom_allow_keywords {
        settings.custom_allow_keywords = allow
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }

    if let Some(hq_enabled) = req.hq_audio_enabled {
        settings.hq_audio_enabled = hq_enabled;
    }

    state.db.save_settings(&settings)?;

    let actual_port = state.port();
    let lan_urls = if settings.lan_enabled {
        discover_lan_urls(actual_port)
    } else {
        Vec::new()
    };

    if need_rebind {
        let state_clone = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            state_clone.rebind_notify.notify_one();
        });
    }

    Ok(Json(SettingsResponse {
        lan_enabled: settings.lan_enabled,
        preferred_port: settings.preferred_port,
        actual_port,
        lan_urls,
        has_pin: settings.pin_hash.is_some(),
        custom_deny_keywords: settings.custom_deny_keywords,
        custom_allow_keywords: settings.custom_allow_keywords,
        hq_audio_enabled: settings.hq_audio_enabled,
    }))
}
