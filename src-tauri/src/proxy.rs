use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use reqwest::header::{REFERER, USER_AGENT};
use reqwest::Client;
use tokio::sync::RwLock;
use tracing::{debug, warn};
use url::Url;

use crate::bili::api::{AudioStreamSet, AudioStreamVariant, BiliClient, DESKTOP_UA};
use crate::bili::wbi::WbiSigner;
use crate::db::Database;
use crate::error::{AppError, AppResult};

const AUDIO_URL_TTL: Duration = Duration::from_secs(30 * 60);
const UPSTREAM_HEADER_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct CachedAudioEntry {
    pub streams: AudioStreamSet,
    pub expires_at: Instant,
}

#[derive(Debug, Clone, Copy)]
pub struct ClientAudioCaps {
    pub flac: bool,
    pub dolby: bool,
    /// Upper quality ceiling requested by client: "dolby" | "hires" | "aac"
    pub max_tier: &'static str,
}

impl ClientAudioCaps {
    pub fn from_query(caps: Option<&str>, max_tier: Option<&str>, force_aac: bool) -> Self {
        let mut flac = false;
        let mut dolby = false;
        if let Some(raw) = caps {
            for token in raw.split(',') {
                match token.trim().to_ascii_lowercase().as_str() {
                    "flac" | "hires" => flac = true,
                    "dolby" | "ec-3" | "ec3" => dolby = true,
                    _ => {}
                }
            }
        }
        let resolved_tier = if force_aac {
            "aac"
        } else {
            match max_tier
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref()
            {
                Some("aac") => "aac",
                Some("hires") => "hires",
                _ => "dolby",
            }
        };
        Self {
            flac,
            dolby,
            max_tier: resolved_tier,
        }
    }
}

pub struct AudioProxy {
    stream_http: Client,
    cache: RwLock<HashMap<(String, i64), CachedAudioEntry>>,
}

impl AudioProxy {
    pub fn new() -> Self {
        // Streaming client: NO body read_timeout so AVPlayer/WKWebView backpressure pauses while
        // buffered audio plays never abort the HTTP Range stream mid-song. Header latency is
        // bounded separately via UPSTREAM_HEADER_TIMEOUT around `req.send()`.
        let stream_http = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .tcp_keepalive(Duration::from_secs(30))
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .expect("build streaming reqwest client");

        Self {
            stream_http,
            cache: RwLock::new(HashMap::new()),
        }
    }

    async fn get_cached(&self, bvid: &str, cid: i64) -> Option<CachedAudioEntry> {
        let guard = self.cache.read().await;
        let entry = guard.get(&(bvid.to_string(), cid))?;
        if Instant::now() < entry.expires_at {
            Some(entry.clone())
        } else {
            None
        }
    }

    async fn put_cached(&self, bvid: &str, cid: i64, entry: CachedAudioEntry) {
        let mut guard = self.cache.write().await;
        // Opportunistic prune of expired entries when cache grows
        if guard.len() > 256 {
            let now = Instant::now();
            guard.retain(|_, v| v.expires_at > now);
        }
        guard.insert((bvid.to_string(), cid), entry);
    }

    pub async fn evict(&self, bvid: &str, cid: i64) {
        let mut guard = self.cache.write().await;
        guard.remove(&(bvid.to_string(), cid));
    }

    /// Resolves all available audio stream variants from memory cache or Bilibili WBI playurl API.
    /// Automatically marks track as `unavailable` in SQLite when Bilibili reports permanent Gone error.
    pub async fn resolve_audio(
        &self,
        bvid: &str,
        cid: i64,
        db: &Database,
        bili: &BiliClient,
        wbi: &WbiSigner,
        force_refresh: bool,
    ) -> AppResult<(CachedAudioEntry, bool)> {
        if !force_refresh {
            if let Some(hit) = self.get_cached(bvid, cid).await {
                return Ok((hit, true));
            }
        }

        let cookie_header = db.format_cookie_header()?;
        let streams = match bili.fetch_audio_playurl(wbi, &cookie_header, bvid, cid).await {
            Ok(set) => set,
            Err(AppError::Gone(reason)) => {
                warn!(bvid, cid, %reason, "marking track as unavailable");
                let _ = db.mark_track_unavailable(bvid, cid, &reason);
                return Err(AppError::Gone(reason));
            }
            Err(e) => return Err(e),
        };

        let entry = CachedAudioEntry {
            streams,
            expires_at: Instant::now() + AUDIO_URL_TTL,
        };
        self.put_cached(bvid, cid, entry.clone()).await;
        Ok((entry, false))
    }

    pub async fn prefetch(
        &self,
        bvid: &str,
        cid: i64,
        caps: ClientAudioCaps,
        is_vip: bool,
        db: &Database,
        bili: &BiliClient,
        wbi: &WbiSigner,
    ) -> AppResult<AudioStreamVariant> {
        let hq_enabled = db.get_settings().map(|s| s.hq_audio_enabled).unwrap_or(true);
        let (entry, _) = self
            .resolve_audio(bvid, cid, db, bili, wbi, false)
            .await?;
        let chosen = entry
            .streams
            .select(hq_enabled, is_vip, caps.dolby, caps.flac, caps.max_tier)
            .clone();
        Ok(chosen)
    }

    async fn try_upstream_urls(
        &self,
        urls: &[String],
        range_header: Option<&str>,
    ) -> Result<reqwest::Response, String> {
        let mut last_err = String::from("no upstream URLs");

        for (idx, url) in urls.iter().enumerate() {
            let mut req = self
                .stream_http
                .get(url)
                .header(REFERER, "https://www.bilibili.com")
                .header(USER_AGENT, DESKTOP_UA);

            if let Some(range) = range_header {
                req = req.header(RANGE, range);
            }

            match tokio::time::timeout(UPSTREAM_HEADER_TIMEOUT, req.send()).await {
                Ok(Ok(resp)) => {
                    let status = resp.status();
                    if status.is_success() || status == StatusCode::PARTIAL_CONTENT {
                        debug!(candidate_idx = idx, status = %status, "audio CDN upstream connected");
                        return Ok(resp);
                    }
                    last_err = format!("upstream CDN returned HTTP {}", status.as_u16());
                    warn!(candidate_idx = idx, %last_err, "trying next CDN backup URL");
                }
                Ok(Err(e)) => {
                    last_err = format!("upstream CDN request error: {e}");
                    warn!(candidate_idx = idx, %last_err, "trying next CDN backup URL");
                }
                Err(_) => {
                    last_err = "upstream CDN header timeout".to_string();
                    warn!(candidate_idx = idx, %last_err, "trying next CDN backup URL");
                }
            }
        }

        Err(last_err)
    }

    /// Streams audio directly from Bilibili CDN without buffering in memory.
    /// Full HTTP Range passthrough + automatic backupUrl failover + single playurl cache refresh
    /// + VIP-gated ordered fallback chain: Dolby -> Hi-Res -> Standard AAC.
    pub async fn stream_audio(
        &self,
        bvid: &str,
        cid: i64,
        range_header: Option<&str>,
        caps: ClientAudioCaps,
        is_vip: bool,
        db: &Database,
        bili: &BiliClient,
        wbi: &WbiSigner,
    ) -> AppResult<Response> {
        let hq_enabled = db.get_settings().map(|s| s.hq_audio_enabled).unwrap_or(true);
        let (entry, from_cache) = self
            .resolve_audio(bvid, cid, db, bili, wbi, false)
            .await?;

        let primary_variant = entry
            .streams
            .select(hq_enabled, is_vip, caps.dolby, caps.flac, caps.max_tier)
            .clone();

        let (upstream, active_variant) =
            match self.try_upstream_urls(&primary_variant.urls, range_header).await {
                Ok(resp) => (resp, primary_variant),
                Err(first_err) => {
                    // Refresh playurl once if we started from cached URLs, then walk the full fallback chain
                    let active_set = if from_cache {
                        warn!(bvid, cid, %first_err, "cached audio URL failed, refreshing playurl");
                        self.evict(bvid, cid).await;
                        let (fresh, _) = self
                            .resolve_audio(bvid, cid, db, bili, wbi, true)
                            .await?;
                        fresh.streams
                    } else {
                        entry.streams
                    };

                    let chain: Vec<AudioStreamVariant> = active_set
                        .fallback_chain(hq_enabled, is_vip, caps.dolby, caps.flac, caps.max_tier)
                        .into_iter()
                        .cloned()
                        .collect();

                    let start_idx = if !from_cache && chain.len() > 1 { 1 } else { 0 };
                    let mut connected: Option<(reqwest::Response, AudioStreamVariant)> = None;
                    let mut last_err = first_err;

                    for variant in chain.into_iter().skip(start_idx) {
                        match self.try_upstream_urls(&variant.urls, range_header).await {
                            Ok(resp) => {
                                connected = Some((resp, variant));
                                break;
                            }
                            Err(e) => {
                                warn!(
                                    bvid,
                                    cid,
                                    quality = variant.quality,
                                    %e,
                                    "audio variant CDN failed, stepping down fallback chain"
                                );
                                last_err = e;
                            }
                        }
                    }

                    connected.ok_or_else(|| {
                        AppError::Internal(format!("all audio fallback variants failed: {last_err}"))
                    })?
                }
            };

        let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
        let mut builder = Response::builder().status(status);

        // Content-Type
        let content_type = upstream
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty() && *s != "application/octet-stream")
            .unwrap_or(if active_variant.mime_type.is_empty() {
                "audio/mp4"
            } else {
                &active_variant.mime_type
            });
        builder = builder.header(CONTENT_TYPE, content_type);

        // Expose resolved quality metadata headers
        if let Ok(hv) = HeaderValue::from_str(active_variant.quality) {
            builder = builder.header("X-BiliFM-Quality", hv);
        }
        if let Ok(hv) = HeaderValue::from_str(&active_variant.audio_id.to_string()) {
            builder = builder.header("X-BiliFM-Audio-Id", hv);
        }
        if !active_variant.codecs.is_empty() {
            if let Ok(hv) = HeaderValue::from_str(&active_variant.codecs) {
                builder = builder.header("X-BiliFM-Codecs", hv);
            }
        }

        // Content-Length
        if let Some(len) = upstream.headers().get(CONTENT_LENGTH) {
            builder = builder.header(CONTENT_LENGTH, len.clone());
        }

        // Content-Range
        if let Some(cr) = upstream.headers().get(CONTENT_RANGE) {
            builder = builder.header(CONTENT_RANGE, cr.clone());
        }

        // Always advertise Range support for WKWebView / WebView2 / mobile seeking
        builder = builder.header(ACCEPT_RANGES, HeaderValue::from_static("bytes"));

        let body = Body::from_stream(upstream.bytes_stream());
        builder
            .body(body)
            .map_err(|e| AppError::Internal(format!("build audio response failed: {e}")))
    }

    /// Proxies Bilibili cover images with strict *.hdslb.com whitelist and 24h Cache-Control.
    pub async fn proxy_cover(&self, raw_url: &str) -> AppResult<Response> {
        let parsed = Url::parse(raw_url.trim())
            .map_err(|_| AppError::BadRequest("invalid cover url".into()))?;

        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(AppError::BadRequest("cover url must be http or https".into()));
        }

        let host = parsed
            .host_str()
            .ok_or_else(|| AppError::BadRequest("cover url missing host".into()))?
            .to_ascii_lowercase();

        if !(host == "hdslb.com" || host.ends_with(".hdslb.com")) {
            return Err(AppError::BadRequest(format!(
                "cover host not allowed: {host}"
            )));
        }

        let upstream = self
            .stream_http
            .get(parsed.as_str())
            .header(REFERER, "https://www.bilibili.com")
            .header(USER_AGENT, DESKTOP_UA)
            .send()
            .await?;

        if !upstream.status().is_success() {
            return Err(AppError::NotFound(format!(
                "cover upstream returned {}",
                upstream.status().as_u16()
            )));
        }

        let content_type = upstream
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
            .unwrap_or("image/jpeg")
            .to_string();

        let mut builder = Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, content_type)
            .header(
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            );

        if let Some(len) = upstream.headers().get(CONTENT_LENGTH) {
            builder = builder.header(CONTENT_LENGTH, len.clone());
        }

        let body = Body::from_stream(upstream.bytes_stream());
        builder
            .body(body)
            .map_err(|e| AppError::Internal(format!("build cover response failed: {e}")))
    }
}
