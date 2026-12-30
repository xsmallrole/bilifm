use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::RngCore;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::db::{hash_pin, Database};
use crate::error::{AppError, AppResult};
use crate::models::PinAuthRequest;
use crate::server::AppState;

pub const PIN_COOKIE_NAME: &str = "bilifm_pin";
const KV_PIN_SECRET: &str = "pin_session_secret";

pub fn ensure_pin_secret(db: &Database) -> AppResult<String> {
    if let Some(secret) = db.kv_get(KV_PIN_SECRET)? {
        if !secret.is_empty() {
            return Ok(secret);
        }
    }
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let secret = hex::encode(bytes);
    db.kv_set(KV_PIN_SECRET, &secret)?;
    Ok(secret)
}

pub fn compute_session_token(pin_hash: &str, secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(b":");
    hasher.update(pin_hash.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for hv in headers.get_all(COOKIE) {
        let Ok(raw) = hv.to_str() else { continue };
        for pair in raw.split(';') {
            if let Some((k, v)) = pair.trim().split_once('=') {
                if k.trim() == name {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// Returns true if the caller is permitted to access protected APIs.
/// Loopback callers (127.0.0.1 / ::1) always bypass PIN authentication.
pub fn is_authorized(state: &AppState, peer_ip: IpAddr, headers: &HeaderMap) -> AppResult<bool> {
    if peer_ip.is_loopback() {
        return Ok(true);
    }

    let settings = state.db.get_settings()?;
    let Some(pin_hash) = settings.pin_hash else {
        return Ok(true);
    };

    let expected = compute_session_token(&pin_hash, &state.pin_secret);
    Ok(extract_cookie(headers, PIN_COOKIE_NAME).as_deref() == Some(expected.as_str()))
}

pub async fn pin_auth_middleware(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }

    let path = req.uri().path();
    // Static frontend files & PIN login/status/health routes stay accessible
    if !path.starts_with("/api/")
        || path == "/api/health"
        || path == "/api/auth/pin"
        || path == "/api/auth/status"
    {
        return next.run(req).await;
    }

    match is_authorized(&state, addr.ip(), req.headers()) {
        Ok(true) => next.run(req).await,
        Ok(false) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "PIN authentication required",
                "code": "pin_required",
            })),
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

pub async fn verify_pin_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PinAuthRequest>,
) -> AppResult<Response> {
    let settings = state.db.get_settings()?;
    let Some(expected_hash) = settings.pin_hash else {
        return Ok(Json(json!({ "ok": true, "pin_required": false })).into_response());
    };

    let candidate_hash = hash_pin(req.pin.trim());
    if candidate_hash != expected_hash {
        return Err(AppError::Unauthorized("invalid PIN".into()));
    }

    let token = compute_session_token(&expected_hash, &state.pin_secret);
    let cookie_val = format!(
        "{PIN_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000"
    );

    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut().insert(
        SET_COOKIE,
        HeaderValue::from_str(&cookie_val)
            .map_err(|e| AppError::Internal(format!("invalid cookie header: {e}")))?,
    );
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cookie_value_cleanly() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("foo=bar; bilifm_pin=abc123; other=1"),
        );
        assert_eq!(
            extract_cookie(&headers, PIN_COOKIE_NAME).as_deref(),
            Some("abc123")
        );
    }

    #[test]
    fn token_changes_when_pin_changes() {
        let t1 = compute_session_token(&hash_pin("1234"), "secret");
        let t2 = compute_session_token(&hash_pin("5678"), "secret");
        assert_ne!(t1, t2);
    }
}
